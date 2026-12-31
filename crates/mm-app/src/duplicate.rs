//! Duplicate Note's copies of images and attachments, made off the UI thread so a note with big
//! files doesn't stop the window. The store plans the copy and finishes it on the UI thread,
//! both quick; only the copying of the assets folder runs on a worker.

use std::sync::{Arc, Mutex};

use mm_store::{DuplicatePlan, Error};
use rune::Waker;

use crate::notes::NoteId;

/// Copies under way.
#[derive(Default)]
pub struct Copies {
    /// Wakes the window when a copy is done. `None` (tests, scenes): copies run as they're
    /// asked for.
    wake: Option<Waker>,
    pending: Vec<Pending>,
    /// Copies given up while their worker still ran (the notes folder changed): their staged
    /// files are removed once the worker is done.
    dropped: Vec<Pending>,
}

/// One copy whose assets are being copied.
pub struct Pending {
    /// The note being duplicated.
    pub source: NoteId,
    pub title: String,
    pub folder: Option<String>,
    pub plan: DuplicatePlan,
    done: Arc<Mutex<Option<Result<(), Error>>>>,
}

impl Copies {
    pub fn set_waker(&mut self, wake: Waker) {
        self.wake = Some(wake);
    }

    /// Whether any copy is under way.
    pub fn under_way(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether a copy of `source` is under way.
    pub fn copying(&self, source: NoteId) -> bool {
        self.pending.iter().any(|p| p.source == source)
    }

    /// Starts copying `plan`'s assets on a worker. When no worker can start, it hands the plan
    /// back to be copied in place.
    #[allow(
        clippy::result_large_err,
        reason = "the error is the plan itself, handed back whole to be copied in place"
    )]
    pub fn start(
        &mut self,
        source: NoteId,
        title: String,
        folder: Option<String>,
        plan: DuplicatePlan,
    ) -> Result<(), DuplicatePlan> {
        let (Some(wake), Some(copy)) = (self.wake.clone(), plan.assets().cloned()) else {
            return Err(plan);
        };
        let done = Arc::new(Mutex::new(None));
        let report = Report {
            slot: done.clone(),
            wake,
            result: None,
        };
        let started = std::thread::Builder::new()
            .name("mm-duplicate".into())
            .spawn(move || report.send(copy.run()));
        if started.is_err() {
            return Err(plan);
        }
        self.pending.push(Pending {
            source,
            title,
            folder,
            plan,
            done,
        });
        Ok(())
    }

    /// Gives up every copy under way, because the notes folder changed and none of them belongs
    /// to the folder open now. Returns their notes' titles. Each one's worker is asked to stop
    /// at its next file, and its staged files are removed the next time the window looks after
    /// the worker is done (see [`Copies::finished`]). If the app quits first, they're left in
    /// the old folder's staging area, which is cleared of them when that folder opens a day on.
    pub fn clear(&mut self) -> Vec<String> {
        for p in &self.pending {
            p.plan.stop();
        }
        let titles = self.pending.iter().map(|p| p.title.clone()).collect();
        self.dropped.append(&mut self.pending);
        self.discard_done();
        titles
    }

    /// Whether every given-up copy still running was asked to stop.
    #[cfg(test)]
    pub(crate) fn dropped_are_stopped(&self) -> bool {
        self.dropped
            .iter()
            .all(|p| p.plan.assets().is_none_or(|a| a.is_stopped()))
    }

    /// Removes the staged files of given-up copies whose workers are done.
    fn discard_done(&mut self) {
        let mut i = 0;
        while i < self.dropped.len() {
            let done = self.dropped[i].done.lock().map_or(true, |d| d.is_some());
            if done {
                self.dropped.remove(i).plan.discard();
            } else {
                i += 1;
            }
        }
    }

    /// The copies whose assets are done, with what the copy returned, oldest first.
    pub fn finished(&mut self) -> Vec<(Pending, Result<(), Error>)> {
        self.discard_done();
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.pending.len() {
            let result = match self.pending[i].done.lock() {
                Ok(mut d) => d.take(),
                Err(_) => Some(Err(Error::Io(std::io::Error::other(
                    "the copy stopped part way",
                )))),
            };
            match result {
                Some(r) => out.push((self.pending.remove(i), r)),
                None => i += 1,
            }
        }
        out
    }
}

/// Hands a worker's result to the window and wakes it when the worker ends, also when the copy
/// panicked part way: then the copy counts as failed rather than still running.
struct Report {
    slot: Arc<Mutex<Option<Result<(), Error>>>>,
    wake: Waker,
    result: Option<Result<(), Error>>,
}

impl Report {
    /// Hands `result` on (when this drops, just after).
    fn send(mut self, result: Result<(), Error>) {
        self.result = Some(result);
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        let result = self.result.take().unwrap_or_else(|| {
            Err(Error::Io(std::io::Error::other(
                "the copy stopped part way",
            )))
        });
        if let Ok(mut d) = self.slot.lock() {
            *d = Some(result);
        }
        (self.wake)();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn a_worker_that_stops_part_way_reports_a_failed_copy() {
        let slot = Arc::new(Mutex::new(None));
        let woken = Arc::new(AtomicU32::new(0));
        let w = woken.clone();
        let report = Report {
            slot: slot.clone(),
            wake: Arc::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            }),
            result: None,
        };
        // A panic in the worker unwinds through here before the result is set.
        let worker = std::thread::spawn(move || {
            let _report = report;
            panic!("copy failed hard");
        });
        assert!(worker.join().is_err());
        assert!(matches!(*slot.lock().unwrap(), Some(Err(_))));
        assert_eq!(woken.load(Ordering::SeqCst), 1, "the window is woken");
    }
}
