//! Putting history files on the disk itself, so a power cut doesn't lose what an agent answered.
//!
//! Events are appended to a note's file as they come, which is quick. Syncing the file isn't (tens
//! of milliseconds on a Mac), so it runs on a worker: at once when an ask starts or ends or its
//! answer is kept or discarded, and [`EVERY`] while an answer streams. Quitting and changing the
//! notes folder sync what's left before going on.

use std::collections::HashMap;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mm_store::{History, HistoryEvent};

use super::kind;

/// How long streamed text waits at most.
pub const EVERY: Duration = Duration::from_secs(1);

/// History files written to since they were last synced.
#[derive(Default)]
pub struct Syncs {
    waiting: HashMap<PathBuf, History>,
    due: Option<Instant>,
    worker: Option<JoinHandle<()>>,
    /// Tests: how many times a worker or [`Syncs::finish`] synced files.
    #[cfg(test)]
    pub rounds: usize,
}

/// Whether `event` can't wait for the timer: anything but what comes in while an answer streams.
pub fn at_once(event: &HistoryEvent) -> bool {
    !matches!(
        event.kind.as_str(),
        kind::TEXT | kind::TOOL | kind::UI | kind::CARD_ACTION | kind::CONTINUE
    )
}

impl Syncs {
    /// `file` was appended to at `now`, with an event that can't wait when `at_once`.
    pub fn written(&mut self, file: History, at_once: bool, now: Instant) {
        self.waiting.insert(file.path().to_owned(), file);
        let due = if at_once { now } else { now + EVERY };
        self.due = Some(self.due.map_or(due, |d| d.min(due)));
    }

    /// Every frame: hands the files to a worker when they're due and the last one is done.
    /// Returns when to look again, if anything waits.
    pub fn poll(&mut self, now: Instant) -> Option<Instant> {
        let due = self.due?;
        if due > now {
            return Some(due);
        }
        if self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            return Some(now + Duration::from_millis(50));
        }
        let files = self.take();
        let work = files.clone();
        match std::thread::Builder::new()
            .name("mm-history-sync".into())
            .spawn(move || sync(&work))
        {
            Ok(w) => self.worker = Some(w),
            Err(_) => sync(&files),
        }
        None
    }

    /// Syncs everything that waits, before it returns.
    pub fn finish(&mut self) {
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        if !self.waiting.is_empty() {
            sync(&self.take());
        }
    }

    /// Tests: waits until the worker is done.
    #[cfg(test)]
    pub fn idle(&mut self) {
        if let Some(w) = self.worker.take() {
            w.join().unwrap();
        }
    }

    fn take(&mut self) -> Vec<History> {
        self.due = None;
        #[cfg(test)]
        {
            self.rounds += 1;
        }
        self.waiting.drain().map(|(_, h)| h).collect()
    }
}

/// The events are in the files already, so one that can't be synced only stays at risk from a
/// power cut: nothing to tell the user, or to try again.
fn sync(files: &[History]) {
    for f in files {
        if let Err(e) = f.sync() {
            eprintln!("mindmirror: can't sync {}: {e}", f.path().display());
        }
    }
}
