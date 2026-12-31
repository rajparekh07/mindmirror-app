//! mm-update: how mindmirror replaces itself with a newer version.
//!
//! - [`Updater::look`] reads the small file published with the newest release and says whether
//!   it's newer than this app.
//! - [`Updater::get`] downloads that release's `mindmirror.dmg`, checks it, copies the app out of it
//!   beside this one and checks that too.
//! - [`Updater::install`] checks the copy once more, swaps it with the running app in one step, and
//!   checks it again where it now is. If that fails it swaps the old one back.
//!
//! **What is trusted.** Only Apple's signature on the app: the same Developer ID team, the same
//! bundle id, notarized by Apple ([`genuine`]). Nothing that comes over the network says what is
//! genuine, so whoever takes over the place releases are published can offer a download, and
//! mindmirror won't install it. There's no key of our own to keep or lose. The version is read from
//! the signed app itself, so an older release under a newer name is refused as well.
//!
//! **Where updates come from** is fixed when the app is built ([`source`]). No setting, file,
//! argument or environment variable changes it, and the programs this crate runs get an environment
//! of their own. Starting an update takes a press in the app's window: nothing here listens to
//! agents.
//!
//! It leans on programs every Mac has (`curl`, `codesign`, `spctl`, `hdiutil`, `ditto`, `plutil`),
//! each by its full path ([`tools`]). Everything here blocks: call it off the UI thread. No UI code
//! and no mindmirror crates.

mod genuine;
mod place;
mod source;
#[cfg(feature = "testing")]
pub mod testing;
mod tools;
mod version;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use place::Job;
pub use source::RELEASES;
use source::Source;
pub use tools::Tools;
pub use version::Version;

/// The app's bundle id, which an update must have too.
pub const BUNDLE_ID: &str = "co.parekhs.mindmirror";
/// The Apple Developer team that signs mindmirror.
pub const TEAM: &str = "H8LKKWMRXY";
/// The page people download mindmirror from.
pub const DOWNLOAD_PAGE: &str = "https://rajparekhinc.com/mindmirror/";
/// The app in its disk image, and what it's called once it's copied out.
const APP: &str = "mindmirror.app";
/// For what isn't given up halfway.
static GO_ON: AtomicBool = AtomicBool::new(false);

/// A newer version that can be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// The download's size in bytes.
    pub size: u64,
}

/// What a look for updates found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// This is the newest version.
    Newest,
    New(Offer),
    /// There's a newer version, for a newer macOS than this Mac has.
    NeedsMacos {
        version: Version,
        macos: String,
    },
}

/// Why this copy of the app can't be replaced where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// It runs from its disk image, or from the read-only place macOS runs a fresh download from.
    NotInApplications,
    /// This account may not change it.
    NoPermission,
}

/// Why this isn't an app that updates itself at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotOurs {
    /// It isn't running from `mindmirror.app` (`cargo run`).
    NoApp,
    /// Somebody built it themselves: mindmirror's team didn't sign it.
    OwnBuild,
}

/// Why an update didn't work. Whatever it says, the app is as it was, except after
/// [`Error::Broken`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The release couldn't be reached.
    Offline,
    /// What was published with the release can't be read.
    Unreadable(String),
    /// The download stopped early, or isn't the size it should be.
    Cut,
    /// The disk is full.
    NoRoom,
    /// The download isn't mindmirror as its team signed it, or isn't the version it was said to be.
    NotGenuine(String),
    /// It can't run on this Mac.
    WontRun(String),
    Blocked(Blocked),
    /// The new app couldn't take the old one's place.
    CantReplace(String),
    /// The new app failed its last check and the old one couldn't be put back.
    Broken(String),
    /// It was given up.
    Stopped,
    /// One of the Mac's own programs couldn't run or didn't finish.
    Program(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Offline => write!(f, "the release can't be reached"),
            Error::Unreadable(why) => write!(f, "the release can't be read: {why}"),
            Error::Cut => write!(f, "the download is cut short"),
            Error::NoRoom => write!(f, "the disk is full"),
            Error::NotGenuine(why) => write!(f, "the download isn't genuine: {why}"),
            Error::WontRun(why) => write!(f, "the download can't run here: {why}"),
            Error::Blocked(Blocked::NotInApplications) => {
                write!(f, "the app runs from a read-only place")
            }
            Error::Blocked(Blocked::NoPermission) => {
                write!(f, "this account can't change the app")
            }
            Error::CantReplace(why) => write!(f, "the app can't be replaced: {why}"),
            Error::Broken(why) => write!(f, "the old app can't be put back: {why}"),
            Error::Stopped => write!(f, "stopped"),
            Error::Program(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A checked update, copied out and waiting to be installed. Dropping it removes it.
#[derive(Debug)]
pub struct Ready {
    version: Version,
    job: Job,
}

impl Ready {
    pub fn version(&self) -> Version {
        self.version
    }
}

/// Updates one copy of the app.
pub struct Updater {
    source: Source,
    tools: Tools,
    /// The bundle to replace.
    app: PathBuf,
    /// The version that's running.
    running: Version,
    /// Where downloads go when it's on the app's own disk.
    caches: PathBuf,
    /// The processor the app must be built for, as Mach-O writes it.
    cpu: u32,
}

impl Updater {
    /// The updater for the app this process runs from, whose version is `running`.
    pub fn for_this_app(running: Version) -> Result<Updater, NotOurs> {
        let exe = std::env::current_exe().map_err(|_| NotOurs::NoApp)?;
        let app = place::app_of(&exe).ok_or(NotOurs::NoApp)?;
        let updater = Updater {
            source: Source::releases(),
            tools: Tools::of_this_mac(),
            app,
            running,
            caches: place::caches(),
            cpu: genuine::this_cpu(),
        };
        updater
            .is_ours()
            .then_some(updater)
            .ok_or(NotOurs::OwnBuild)
    }

    /// An updater for tests: a fake release at `address`, stand-in programs, and any app.
    #[cfg(feature = "testing")]
    pub fn for_tests(address: &str, tools: Tools, app: &Path, caches: &Path) -> Updater {
        Updater {
            source: Source::fake(address),
            tools,
            app: app.to_owned(),
            running: testing::RUNNING,
            caches: caches.to_owned(),
            cpu: genuine::ARM64,
        }
    }

    /// The running app was signed by mindmirror's team.
    fn is_ours(&self) -> bool {
        genuine::signed_by_team(self, &self.app)
    }

    /// Whether this copy can be replaced where it is.
    pub fn can_replace(&self) -> Result<(), Blocked> {
        place::can_replace(&self.app)
    }

    /// Whether there's a newer version. Sends nothing but the request.
    pub fn look(&self) -> Result<Look, Error> {
        let published = self.source.newest(self)?;
        if published.version <= self.running {
            return Ok(Look::Newest);
        }
        if !self.macos_is_at_least(&published.min_macos)? {
            return Ok(Look::NeedsMacos {
                version: published.version,
                macos: published.min_macos,
            });
        }
        Ok(Look::New(Offer {
            version: published.version,
            size: published.size,
        }))
    }

    /// Downloads and checks `offer`, telling `progress` how many bytes are here. Setting `stop`
    /// gives it up.
    pub fn get(
        &self,
        offer: &Offer,
        stop: &AtomicBool,
        progress: &dyn Fn(u64),
    ) -> Result<Ready, Error> {
        self.can_replace().map_err(Error::Blocked)?;
        let job = Job::new(&self.app, &self.caches)?;
        let image = job.path().join(source::IMAGE);
        self.source.download(self, offer, &image, stop, progress)?;
        self.unpack(offer.version, &image, job, stop)
    }

    /// Checks the disk image, copies the app out of it into `job` and checks that.
    fn unpack(
        &self,
        version: Version,
        image: &Path,
        job: Job,
        stop: &AtomicBool,
    ) -> Result<Ready, Error> {
        // The image's own signature first: nothing opens a file that somebody else made.
        genuine::check_image(self, image, stop)?;
        let app = job.app();
        {
            let mounted = place::Mounted::new(self, image, job.path(), stop)?;
            let inside = mounted.path().join(APP);
            if !place::is_real_folder(&inside) {
                return Err(Error::NotGenuine(format!("there's no {APP} in it")));
            }
            let args = [inside.as_os_str(), app.as_os_str()];
            let copied = self.tools.run(&self.tools.ditto, args, stop)?;
            if !copied.worked {
                return Err(copied.failed("ditto"));
            }
        }
        let _ = std::fs::remove_file(image);
        genuine::check_app(self, &app, version, stop)?;
        Ok(Ready { version, job })
    }

    /// Puts a checked update in the app's place. The old app stays aside until the next launch
    /// clears it away ([`Updater::tidy`]). Can't be stopped halfway.
    pub fn install(&self, ready: Ready) -> Result<(), Error> {
        self.can_replace().map_err(Error::Blocked)?;
        let Ready { version, mut job } = ready;
        let new = job.app();
        genuine::check_app(self, &new, version, &GO_ON)?;
        place::freshen(&new);
        place::swap(&new, &self.app).map_err(|e| Error::CantReplace(e.to_string()))?;
        // Somebody could have changed the copy between its check and the swap. In the app's own
        // place macOS keeps other programs from changing it, so this check settles it.
        if let Err(why) = genuine::check_app(self, &self.app, version, &GO_ON) {
            return match place::swap(&new, &self.app) {
                Ok(()) => Err(why),
                Err(e) => {
                    job.keep();
                    Err(Error::Broken(format!("{why}; {e}")))
                }
            };
        }
        job.done();
        Ok(())
    }

    /// Clears away what earlier updates left: the old app, or a download that was cut off.
    pub fn tidy(&self) {
        place::tidy(self);
    }

    fn macos_is_at_least(&self, least: &str) -> Result<bool, Error> {
        let ran = self
            .tools
            .run(&self.tools.sw_vers, ["-productVersion"], &GO_ON)?;
        version::macos_at_least(ran.out.trim(), least)
            .ok_or_else(|| Error::Program(format!("can't compare macOS {} and {least}", ran.out)))
    }
}

/// Checks a release before it's published, with the very checks the app makes: `folder` holds the
/// disk image and the file published beside it, and `newer_than` is the version people have now.
/// For `scripts/release-mac.sh`.
pub fn check_release(folder: &Path, newer_than: Version) -> Result<Version, Error> {
    check_release_with(
        folder,
        newer_than,
        Tools::of_this_mac(),
        genuine::this_cpu(),
    )
}

fn check_release_with(
    folder: &Path,
    newer_than: Version,
    tools: Tools,
    cpu: u32,
) -> Result<Version, Error> {
    let updater = Updater {
        source: Source::releases(),
        tools,
        app: folder.join(APP),
        running: newer_than,
        caches: std::env::temp_dir(),
        cpu,
    };
    let text = std::fs::read_to_string(folder.join(source::FACTS))
        .map_err(|e| Error::Unreadable(format!("{}: {e}", source::FACTS)))?;
    let published = source::Published::read(&text)?;
    if published.version <= newer_than {
        return Err(Error::Unreadable(format!(
            "{} isn't newer than {newer_than}, which people have already",
            published.version
        )));
    }
    let image = folder.join(source::IMAGE);
    source::check_size(&image, published.size)?;
    let job = Job::new(&updater.app, &updater.caches)?;
    let copy = job.path().join(source::IMAGE);
    std::fs::copy(&image, &copy).map_err(place::io)?;
    updater.unpack(published.version, &copy, job, &GO_ON)?;
    Ok(published.version)
}

/// [`check_release`] with stand-in programs, for tests.
#[cfg(feature = "testing")]
pub fn check_release_for_tests(
    folder: &Path,
    newer_than: Version,
    tools: Tools,
) -> Result<Version, Error> {
    check_release_with(folder, newer_than, tools, genuine::ARM64)
}
