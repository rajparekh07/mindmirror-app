//! Updates: looking for a newer mindmirror, saying so quietly, and installing it on one press.
//!
//! The window looks a few seconds after it opens and once a day, unless Settings say not to, and
//! when "Check for Updates…" is picked in the app menu. A look nobody asked for says nothing when it
//! finds nothing or can't reach anything, so mindmirror works offline without a word. A newer
//! version shows as a line under the notes list (under the page while the list is hidden, see
//! [`mod@view`]), never as a window.
//!
//! Update downloads and checks it (`mm_update` has what's checked), waits for a moment when
//! nothing would be lost ([`State::moment`]), swaps the app and starts it again on the same note
//! ([`reopen`]). The download, the checks and the swap run on a thread of their own ([`worker`]).
//!
//! Only a press in the window starts an update: none of the tools agents get reach this.

mod moment;
mod reopen;
mod view;
mod worker;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use mm_update::{Blocked, Error, Look, NotOurs, Offer, Version};
use rune::{Tx, Waker};

use crate::State;
use moment::Wait;
pub use view::{Place, line, section};
use worker::{Told, Worker};

/// Whether mindmirror updates itself here. Only the Mac app does: elsewhere there's no menu item, no
/// section in Settings and no line, because nothing ever looks.
pub const UPDATES: bool = cfg!(target_os = "macos");
/// How long after the window opens the first look is, so it never slows the start.
const FIRST_LOOK: Duration = Duration::from_secs(5);
/// How often the window looks after that.
const LOOK_EVERY: Duration = Duration::from_secs(24 * 3600);
/// While an update waits for its moment: how often the window sees whether it's there.
const TRY_EVERY: Duration = Duration::from_millis(500);

/// This app's version.
pub fn this_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version([0, 0, 0]))
}

/// Where the update is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// Nothing to say.
    #[default]
    Quiet,
    /// Looking, because the user asked.
    Looking,
    /// The user asked, and this is the newest version.
    Newest,
    NeedsMacos {
        version: Version,
        macos: String,
    },
    Found(Offer),
    /// Downloading and checking it. `here` counts the bytes.
    Getting {
        offer: Offer,
        here: u64,
    },
    /// Downloaded and checked, waiting for its moment.
    Waiting(Offer),
    Installing(Offer),
    /// In the app's place: the app starts again at the next moment.
    Installed(Offer),
    /// Looking failed, after the user asked.
    CantLook,
    /// Getting or installing it failed.
    Failed(Offer, Error),
    /// The user asked, and this copy doesn't update itself.
    NotOurs,
}

/// The window's side of updates.
#[derive(Default)]
pub struct Updates {
    pub(crate) stage: Stage,
    /// Look for updates and install them. Only the app itself does: scenes and tests set the
    /// stage, or bring a worker of their own.
    pub(crate) on: bool,
    /// The version to say this is, for scenes: their pictures stay the same when the app's goes up.
    version: Option<Version>,
    worker: Option<Worker>,
    wake: Option<Waker>,
    /// Why this copy can't be replaced where it is, as of the last look.
    blocked: Option<Blocked>,
    /// Why this copy doesn't update itself.
    not_ours: Option<NotOurs>,
    /// The version the user put off. It isn't offered again until the next launch, unless asked.
    later: Option<Version>,
    next_look: Option<SystemTime>,
    /// Set to give up the download under way.
    stop: Arc<AtomicBool>,
    /// Counts downloads, so news of one given up isn't taken for the next one's.
    attempt: u64,
    /// What the update waits for, as last seen, and when that was.
    waits_for: Option<Wait>,
    tried: Option<Instant>,
    /// When a note was last typed in.
    typed: Option<Instant>,
}

impl Updates {
    pub fn set_waker(&mut self, wake: Waker) {
        self.wake = Some(wake);
    }

    /// Scenes: Settings show the Updates section, for a mindmirror of this version that never looks.
    pub(crate) fn shown_in_settings(&mut self, version: Version) {
        self.on = true;
        self.not_ours = Some(NotOurs::NoApp);
        self.version = Some(version);
    }

    /// Scenes: the update waits for an agent.
    pub(crate) fn waits_for_an_agent(&mut self) {
        self.waits_for = Some(Wait::Agent);
    }

    /// The version this is.
    fn version(&self) -> Version {
        self.version.unwrap_or_else(this_version)
    }

    /// A note was just typed in.
    pub fn typed(&mut self, now: Instant) {
        self.typed = Some(now);
    }

    /// Tests: updates come from `updater`, a pretend Mac's.
    #[cfg(test)]
    pub(crate) fn come_from(&mut self, updater: mm_update::Updater) {
        self.on = true;
        self.worker = Worker::start(move || Ok(updater), self.wake.clone());
    }

    /// What the line says.
    #[cfg(test)]
    pub(crate) fn says(&self) -> String {
        view::words(self).map(|w| w.0).unwrap_or_default()
    }

    /// Tests: the look that comes by itself, now.
    #[cfg(test)]
    pub(crate) fn look_now(&mut self) {
        self.look();
    }

    /// The worker, started when it's first needed. `None` when it can't start.
    fn worker(&mut self) -> Option<&Worker> {
        if self.worker.is_none() {
            let updater = || mm_update::Updater::for_this_app(this_version());
            self.worker = Worker::start(updater, self.wake.clone());
        }
        self.worker.as_ref()
    }

    /// Starts a look. False when there's nobody to do it.
    fn look(&mut self) -> bool {
        self.worker().is_some_and(Worker::look)
    }

    /// Looks when it's time to. `auto`: Settings let it.
    fn look_when_due(&mut self, auto: bool, tx: &mut Tx) {
        if !auto || self.not_ours.is_some() {
            return;
        }
        let now = SystemTime::now();
        // A clock set back would put the next look far away.
        let due = match self.next_look {
            Some(t) if t <= now + LOOK_EVERY => t,
            Some(_) => now,
            None => now + FIRST_LOOK,
        };
        self.next_look = Some(due);
        if due > now {
            tx.wake_at_wall_time(due);
            return;
        }
        self.next_look = Some(now + LOOK_EVERY);
        tx.wake_at_wall_time(now + LOOK_EVERY);
        // An update under way, or a question the user asked, isn't interrupted.
        if matches!(self.stage, Stage::Quiet | Stage::Found(_) | Stage::Newest) {
            self.look();
        }
    }

    /// Takes the worker's news. True when there was any.
    fn hear(&mut self) -> bool {
        let told = self.worker.as_ref().map(Worker::news).unwrap_or_default();
        let any = !told.is_empty();
        for news in told {
            match news {
                Told::NotOurs(why) => {
                    self.not_ours = Some(why);
                    if matches!(self.stage, Stage::Looking | Stage::CantLook) {
                        self.stage = Stage::NotOurs;
                    }
                }
                Told::Looked(found, blocked) => {
                    self.blocked = blocked;
                    self.found(found);
                }
                Told::Here(attempt, bytes) if attempt == self.attempt => {
                    if let Stage::Getting { here, .. } = &mut self.stage {
                        *here = bytes;
                    }
                }
                Told::Got(attempt, got) if attempt == self.attempt => {
                    if let Stage::Getting { offer, .. } = &self.stage {
                        let offer = offer.clone();
                        self.stage = match got {
                            Ok(()) => Stage::Waiting(offer),
                            Err(why) => Stage::Failed(offer, why),
                        };
                    }
                }
                // Of a download given up.
                Told::Here(..) | Told::Got(..) => {}
                Told::Installed(done) => {
                    if let Stage::Installing(offer) = &self.stage {
                        let offer = offer.clone();
                        self.stage = match done {
                            Ok(()) => Stage::Installed(offer),
                            Err(why) => Stage::Failed(offer, why),
                        };
                    }
                }
            }
        }
        any
    }

    /// What a look found. One the user didn't ask for only ever says there's a new version.
    fn found(&mut self, found: Result<Look, Error>) {
        let asked = self.stage == Stage::Looking;
        if !asked && !matches!(self.stage, Stage::Quiet | Stage::Found(_) | Stage::Newest) {
            return;
        }
        if let Err(why) = &found {
            eprintln!("mindmirror: can't look for updates: {why}");
        }
        self.stage = match found {
            Ok(Look::New(offer)) if asked || self.later != Some(offer.version) => {
                Stage::Found(offer)
            }
            Ok(Look::Newest) if asked => Stage::Newest,
            Ok(Look::NeedsMacos { version, macos }) if asked => {
                Stage::NeedsMacos { version, macos }
            }
            Err(_) if asked => Stage::CantLook,
            // An offer already on screen stays when a later look can't be made.
            Err(_) => return,
            Ok(_) => Stage::Quiet,
        };
    }

    /// Downloads the version on offer, or the one that failed, again.
    fn get(&mut self) {
        let (Stage::Found(offer) | Stage::Failed(offer, _)) = &self.stage else {
            return;
        };
        if self.blocked.is_some() {
            return;
        }
        let offer = offer.clone();
        self.attempt += 1;
        self.stop = Arc::default();
        let (attempt, stop) = (self.attempt, self.stop.clone());
        let started = self
            .worker()
            .is_some_and(|w| w.get(attempt, offer.clone(), stop));
        self.waits_for = None;
        self.stage = if started {
            Stage::Getting { offer, here: 0 }
        } else {
            Stage::Failed(offer, Error::Program("the updater isn't running".into()))
        };
    }

    /// Gives up a download, or an update that waits. The version stays on offer.
    fn cancel(&mut self) {
        if let Stage::Getting { offer, .. } | Stage::Waiting(offer) = &self.stage {
            self.stop.store(true, Ordering::Relaxed);
            self.attempt += 1;
            self.stage = Stage::Found(offer.clone());
        }
    }

    /// Takes the line away. A version on offer isn't offered again until the next launch.
    fn dismiss(&mut self) {
        if let Stage::Found(offer) | Stage::Failed(offer, _) = &self.stage {
            self.later = Some(offer.version);
        }
        self.stage = Stage::Quiet;
    }

    /// The app is quitting: a download is given up and cleared away. A swap that has begun is
    /// waited for.
    fn quit(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.finish();
        }
    }
}

impl State {
    /// "Check for Updates…" and Settings' Check Now.
    pub(crate) fn check_for_updates(&mut self) {
        let up = &mut self.updates;
        if matches!(
            up.stage,
            Stage::Getting { .. } | Stage::Waiting(_) | Stage::Installing(_) | Stage::Installed(_)
        ) {
            // The line says how far it is.
            return;
        }
        up.later = None;
        up.stage = if up.not_ours.is_some() {
            Stage::NotOurs
        } else if up.look() {
            Stage::Looking
        } else {
            Stage::CantLook
        };
    }

    /// Settings' switch for looking without being asked.
    pub(crate) fn set_look_for_updates(&mut self, on: bool) {
        self.prefs.file.settings.look_for_updates = on;
        self.updates.next_look = None;
        self.save_settings();
    }

    /// Every frame: looks when it's time, takes the worker's news, and moves an update that waits
    /// on when nothing would be lost.
    pub(crate) fn poll_updates(&mut self, now: Instant, tx: &mut Tx) -> bool {
        if !self.updates.on {
            return false;
        }
        let auto = self.prefs.settings().look_for_updates;
        self.updates.look_when_due(auto, tx);
        let mut changed = self.updates.hear();
        let ready = matches!(self.updates.stage, Stage::Waiting(_) | Stage::Installed(_));
        let due = self.updates.tried.is_none_or(|t| now >= t + TRY_EVERY);
        if !ready || !(changed || due) {
            if ready {
                tx.wake_after(TRY_EVERY);
            }
            return changed;
        }
        self.updates.tried = Some(now);
        let wait = self.moment(now).err();
        changed |= wait != self.updates.waits_for;
        self.updates.waits_for = wait;
        if self.updates.waits_for.is_some() {
            tx.wake_after(TRY_EVERY);
            return changed;
        }
        match self.updates.stage.clone() {
            Stage::Waiting(offer) => {
                let started = self.updates.worker().is_some_and(Worker::install);
                self.updates.stage = if started {
                    Stage::Installing(offer)
                } else {
                    Stage::Failed(offer, Error::Program("the updater isn't running".into()))
                };
            }
            _ => {
                // The app quits after this frame, as it always does, and starts again as the new
                // version.
                self.remember_note();
                self.updates.stage = Stage::Quiet;
                tx.relaunch();
            }
        }
        true
    }

    /// The app is quitting (see [`Updates::quit`]).
    pub(crate) fn quit_updates(&mut self) {
        self.updates.quit();
    }
}

/// `mindmirror check-release DIR VERSION`: whether an app of that version would install the release
/// in that folder, by the checks the app itself makes. The exit code.
pub(crate) fn check_release(args: &[std::ffi::OsString]) -> i32 {
    let version = |v: &std::ffi::OsString| v.to_str().and_then(Version::parse);
    let [dir, newer_than] = args else {
        eprintln!("mindmirror: check-release takes a folder and the version people have");
        return 2;
    };
    let Some(newer_than) = version(newer_than) else {
        eprintln!("mindmirror: {newer_than:?} isn't a version");
        return 2;
    };
    match mm_update::check_release(dir.as_ref(), newer_than) {
        Ok(version) => {
            println!(
                "mindmirror {newer_than} updates to {version} from {}",
                mm_update::RELEASES
            );
            0
        }
        Err(why) => {
            eprintln!("mindmirror: {newer_than} can't update to this release: {why}");
            1
        }
    }
}

/// The app menu's "Check for Updates…", right under About, where Mac apps have it.
pub(crate) fn app_menu() -> rune::MenuItem<State> {
    rune::MenuItem::new("Check for Updates…", |s: &mut State, _| {
        s.check_for_updates()
    })
    .id("check-updates")
}
