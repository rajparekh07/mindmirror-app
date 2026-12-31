//! Where the app is, where an update waits beside it, and swapping the two.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use rustix::fs::{Access, CWD, RenameFlags, access, renameat_with};
use rustix::io::Errno;

use crate::{APP, BUNDLE_ID, Blocked, Error, GO_ON, Updater};

/// An update's folder starts with this, then the process and a number.
const FOLDER: &str = ".mindmirror-update-";
/// In an update's folder once the app was replaced: what's left there can go.
const DONE: &str = "done";
/// Where the disk image is mounted, in the update's folder.
const MOUNT: &str = "image";
/// A folder nobody finished with is somebody else's work under way until it's this old.
const ABANDONED: Duration = Duration::from_secs(2 * 3600);

/// The bundle `exe` is in: `<name>.app/Contents/MacOS/<exe>`.
pub(crate) fn app_of(exe: &Path) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is = |path: &Path, name: &str| path.file_name().is_some_and(|n| n == name);
    (is(macos, "MacOS") && is(contents, "Contents") && app.extension().is_some_and(|e| e == "app"))
        .then(|| app.to_owned())
}

/// `~/Library/Caches/co.parekhs.mindmirror`.
pub(crate) fn caches() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    home.join("Library/Caches").join(BUNDLE_ID)
}

pub(crate) fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Whether the app at `app` can be swapped for another.
pub(crate) fn can_replace(app: &Path) -> Result<(), Blocked> {
    // macOS runs an app straight from Downloads out of a hidden read-only copy.
    let hidden = Component::Normal("AppTranslocation".as_ref());
    if app.components().any(|c| c == hidden) {
        return Err(Blocked::NotInApplications);
    }
    let folder = app.parent().ok_or(Blocked::NotInApplications)?;
    for path in [folder, app] {
        match access(path, Access::WRITE_OK) {
            Ok(()) => {}
            Err(Errno::ROFS) => return Err(Blocked::NotInApplications),
            Err(_) => return Err(Blocked::NoPermission),
        }
    }
    Ok(())
}

/// Swaps two apps in one step: at every moment there's a whole app at each place.
pub(crate) fn swap(a: &Path, b: &Path) -> io::Result<()> {
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE)?;
    Ok(())
}

/// Dates the app now, so macOS reads its name, version and icon again. Not part of what's signed.
pub(crate) fn freshen(app: &Path) {
    let _ = fs::File::open(app).and_then(|f| f.set_modified(SystemTime::now()));
}

pub(crate) fn io(e: io::Error) -> Error {
    if e.kind() == io::ErrorKind::StorageFull {
        Error::NoRoom
    } else {
        Error::Program(e.to_string())
    }
}

fn disk_of(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.dev())
}

/// One update's folder, which only this account can read. It's on the app's disk, since a swap
/// can't cross disks. Dropping it removes it.
#[derive(Debug)]
pub(crate) struct Job {
    dir: PathBuf,
    keep: bool,
}

impl Job {
    /// A new folder in `caches`, or beside `app` when `caches` is on another disk.
    pub fn new(app: &Path, caches: &Path) -> Result<Job, Error> {
        static N: AtomicU32 = AtomicU32::new(0);
        let beside = app.parent().unwrap_or(app);
        let made = fs::create_dir_all(caches).is_ok();
        let parent = if made && disk_of(caches) == disk_of(beside) {
            caches
        } else {
            beside
        };
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let name = format!(
            "{FOLDER}{}-{}-{}",
            std::process::id(),
            since.map_or(0, |d| d.as_nanos()),
            N.fetch_add(1, Ordering::Relaxed)
        );
        let dir = parent.join(name);
        // Fails when something is there already, a link included.
        fs::DirBuilder::new().mode(0o700).create(&dir).map_err(io)?;
        Ok(Job { dir, keep: false })
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// The new app in it, and after the swap the old one.
    pub fn app(&self) -> PathBuf {
        self.dir.join(APP)
    }

    /// Leaves everything where it is.
    pub fn keep(&mut self) {
        self.keep = true;
    }

    /// The app was replaced. The old one is still running from here, so the next launch removes it.
    pub fn done(&mut self) {
        self.keep = true;
        let _ = fs::write(self.dir.join(DONE), "");
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// A mounted disk image: read-only, and nowhere the Finder shows it. Dropping it lets go of it.
pub(crate) struct Mounted<'a> {
    up: &'a Updater,
    at: PathBuf,
}

impl<'a> Mounted<'a> {
    pub fn new(
        up: &'a Updater,
        image: &Path,
        dir: &Path,
        stop: &AtomicBool,
    ) -> Result<Mounted<'a>, Error> {
        let at = dir.join(MOUNT);
        fs::create_dir(&at).map_err(io)?;
        // Let go of it whatever happens, also when attaching was stopped halfway.
        let mounted = Mounted { up, at };
        let how = [
            "attach",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
        ];
        let args = how.iter().map(|a| a.as_ref());
        let args = args.chain([mounted.at.as_os_str(), image.as_os_str()]);
        let ran = up.tools.run(&up.tools.hdiutil, args, stop)?;
        if !ran.worked {
            return Err(ran.failed("hdiutil"));
        }
        Ok(mounted)
    }

    pub fn path(&self) -> &Path {
        &self.at
    }
}

impl Drop for Mounted<'_> {
    fn drop(&mut self) {
        detach(self.up, &self.at);
    }
}

/// Unmounts what's at `at`. Not stopped with the rest: it's how stopping cleans up.
fn detach(up: &Updater, at: &Path) {
    let how = ["detach", "-force"].map(std::ffi::OsStr::new);
    let args = how.into_iter().chain([at.as_os_str()]);
    let _ = up.tools.run(&up.tools.hdiutil, args, &GO_ON);
    let _ = fs::remove_dir(at);
}

/// Removes the folders finished or abandoned updates left, in both places they can be.
pub(crate) fn tidy(up: &Updater) {
    for parent in [Some(up.caches.as_path()), up.app.parent()] {
        let Some(entries) = parent.and_then(|p| fs::read_dir(p).ok()) else {
            continue;
        };
        for entry in entries.flatten() {
            let ours = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(FOLDER));
            let dir = entry.path();
            if !ours || !is_real_folder(&dir) || !(dir.join(DONE).exists() || is_old(&dir)) {
                continue;
            }
            let mount = dir.join(MOUNT);
            if mount.exists() {
                detach(up, &mount);
            }
            if let Err(e) = fs::remove_dir_all(&dir) {
                eprintln!("mindmirror: can't remove {}: {e}", dir.display());
            }
        }
    }
}

fn is_old(dir: &Path) -> bool {
    fs::metadata(dir)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > ABANDONED))
}
