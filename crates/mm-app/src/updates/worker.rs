//! The thread that looks, downloads, checks and swaps, so the window never waits for any of it.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use mm_update::{Blocked, Error, Look, NotOurs, Offer, Updater};
use rune::Waker;

/// How long a quit waits for a download to be cleared away, or a swap to end.
const FINISH: Duration = Duration::from_secs(10);

enum Do {
    Look,
    Get(u64, Offer, Arc<AtomicBool>),
    Install,
}

/// What the thread has to say.
pub(super) enum Told {
    /// This copy doesn't update itself. Nothing else comes after it.
    NotOurs(NotOurs),
    /// What a look found, and why this copy can't be replaced, if it can't.
    Looked(Result<Look, Error>, Option<Blocked>),
    /// How much of this download is here.
    Here(u64, u64),
    /// This download is here and checked, or why not.
    Got(u64, Result<(), Error>),
    Installed(Result<(), Error>),
}

pub(super) struct Worker {
    ask: Sender<Do>,
    told: Receiver<Told>,
}

impl Worker {
    /// Starts the thread, which makes its own updater: that already asks macOS who signed the app.
    pub fn start(
        updater: impl FnOnce() -> Result<Updater, NotOurs> + Send + 'static,
        wake: Option<Waker>,
    ) -> Option<Worker> {
        let (ask, asked) = channel();
        let (tell, told) = channel();
        let tell = move |news: Told| {
            let heard = tell.send(news).is_ok();
            if let Some(wake) = &wake {
                wake();
            }
            heard
        };
        let run = move || match updater() {
            Ok(updater) => work(&updater, &asked, &tell),
            Err(why) => drop(tell(Told::NotOurs(why))),
        };
        let thread = std::thread::Builder::new().name("mm-update".into());
        thread.spawn(run).ok()?;
        Some(Worker { ask, told })
    }

    pub fn look(&self) -> bool {
        self.ask.send(Do::Look).is_ok()
    }

    pub fn get(&self, attempt: u64, offer: Offer, stop: Arc<AtomicBool>) -> bool {
        self.ask.send(Do::Get(attempt, offer, stop)).is_ok()
    }

    /// Installs what the last [`Worker::get`] brought.
    pub fn install(&self) -> bool {
        self.ask.send(Do::Install).is_ok()
    }

    pub fn news(&self) -> Vec<Told> {
        self.told.try_iter().collect()
    }

    /// Lets the thread end, and waits until it has, for a while.
    pub fn finish(self) {
        drop(self.ask);
        let until = Instant::now() + FINISH;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            // It hangs up when it's done.
            if let Err(RecvTimeoutError::Disconnected) = self.told.recv_timeout(left) {
                return;
            }
        }
    }
}

fn work(updater: &Updater, asked: &Receiver<Do>, tell: &impl Fn(Told) -> bool) {
    updater.tidy();
    let mut ready = None;
    for ask in asked {
        match ask {
            Do::Look => {
                let found = updater.look();
                tell(Told::Looked(found, updater.can_replace().err()));
            }
            Do::Get(attempt, offer, stop) => {
                // One left from before goes first.
                drop(ready.take());
                let here = |bytes| {
                    tell(Told::Here(attempt, bytes));
                };
                let got = updater.get(&offer, &stop, &here);
                log(&got);
                tell(Told::Got(attempt, got.map(|r| ready = Some(r))));
            }
            Do::Install => {
                let nothing = || Error::Program("there's nothing to install".into());
                let done = ready
                    .take()
                    .ok_or_else(nothing)
                    .and_then(|r| updater.install(r));
                log(&done);
                tell(Told::Installed(done));
            }
        }
    }
}

/// The window says a failure in plain words. What macOS said goes to the log.
fn log<T>(done: &Result<T, Error>) {
    if let Err(why) = done
        && *why != Error::Stopped
    {
        eprintln!("mindmirror: the update failed: {why}");
    }
}
