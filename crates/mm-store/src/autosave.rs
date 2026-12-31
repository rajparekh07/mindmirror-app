use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::store::Held;
use crate::{Error, KeptOf, NoteId, NoteMeta, Result, Store, Version};

/// Longest wait between retries after a save fails (a full or read-only disk).
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// Debounced saving. The app calls [`Autosave::loaded`] when it opens a note,
/// [`Autosave::edit`] on every change, and [`Autosave::save_due`] from a timer (use
/// [`Autosave::next_due`] to know when). A note is written once typing has paused for `delay`,
/// and at least every `max_wait` while typing goes on. [`Autosave::flush`] writes everything, for
/// switching notes and quitting.
///
/// Saves never overwrite a file that changed outside mindmirror. If the note changed, moved or
/// was deleted there, the typed text is saved as "<title> (conflicted copy)" instead and listed
/// in [`SaveReport::conflicted`]; the app should then reload the note.
///
/// Time is passed in rather than read, so this needs no threads and tests can drive it.
#[derive(Debug)]
pub struct Autosave {
    delay: Duration,
    max_wait: Duration,
    loaded: BTreeMap<NoteId, Loaded>,
    pending: BTreeMap<NoteId, Pending>,
}

#[derive(Debug)]
struct Loaded {
    title: String,
    held: Held,
}

#[derive(Debug)]
struct Pending {
    text: String,
    first_edit: Instant,
    last_edit: Instant,
    failures: u32,
    retry_at: Option<Instant>,
}

impl Pending {
    fn due(&self, delay: Duration, max_wait: Duration) -> Instant {
        if let Some(at) = self.retry_at {
            return at;
        }
        let after_pause = self.last_edit.checked_add(delay).unwrap_or(self.last_edit);
        let at_most = self
            .first_edit
            .checked_add(max_wait)
            .unwrap_or(self.first_edit);
        after_pause.min(at_most)
    }
}

/// A note whose text went to a conflicted copy instead.
#[derive(Debug)]
pub struct Conflicted {
    pub id: NoteId,
    /// Why the note itself wasn't written: [`Error::Conflict`], [`Error::Missing`] or
    /// [`Error::NotFound`].
    pub reason: Error,
    /// The new note holding the typed text.
    pub copy: NoteMeta,
}

/// What a save pass did.
#[derive(Debug, Default)]
pub struct SaveReport {
    pub saved: Vec<NoteId>,
    pub conflicted: Vec<Conflicted>,
    /// Notes that couldn't be written. Their text stays pending and is retried with a growing
    /// wait, up to a minute.
    pub failed: Vec<(NoteId, Error)>,
}

impl Default for Autosave {
    /// Saves 500 ms after typing pauses, and at least every 5 s.
    fn default() -> Self {
        Autosave::new(Duration::from_millis(500), Duration::from_secs(5))
    }
}

impl Autosave {
    pub fn new(delay: Duration, max_wait: Duration) -> Autosave {
        Autosave {
            delay,
            max_wait: max_wait.max(delay),
            loaded: BTreeMap::new(),
            pending: BTreeMap::new(),
        }
    }

    /// Records the note the editor just loaded and the version it read
    /// ([`Store::read_versioned`]). Call again after reloading a note.
    pub fn loaded(&mut self, meta: &NoteMeta, version: Version) {
        self.loaded.insert(
            meta.id.clone(),
            Loaded {
                title: meta.title.clone(),
                held: Held::new(version),
            },
        );
    }

    /// Records the note's latest full text. Replaces any earlier unsaved text for that note.
    /// Fails with [`Error::NotLoaded`] if [`Autosave::loaded`] wasn't called for it.
    pub fn edit(&mut self, id: &NoteId, text: impl Into<String>, now: Instant) -> Result<()> {
        if !self.loaded.contains_key(id) {
            return Err(Error::NotLoaded(id.clone()));
        }
        let text = text.into();
        match self.pending.get_mut(id) {
            Some(p) => {
                p.text = text;
                p.last_edit = now;
            }
            None => {
                self.pending.insert(
                    id.clone(),
                    Pending {
                        text,
                        first_edit: now,
                        last_edit: now,
                        failures: 0,
                        retry_at: None,
                    },
                );
            }
        }
        Ok(())
    }

    pub fn is_pending(&self, id: &NoteId) -> bool {
        self.pending.contains_key(id)
    }

    /// The unsaved text for a note, if any. Read this before the file when showing a note.
    pub fn pending_text(&self, id: &NoteId) -> Option<&str> {
        self.pending.get(id).map(|p| p.text.as_str())
    }

    /// What to keep with a copy of text typed over note `id`, so the copy can find its way back:
    /// which note it is, and what its file may hold.
    pub fn kept_of(&self, id: &NoteId) -> Option<KeptOf> {
        self.loaded.get(id).map(|l| KeptOf::held(id, &l.held))
    }

    /// When the next save is due, or `None` if nothing is waiting.
    pub fn next_due(&self) -> Option<Instant> {
        self.pending
            .values()
            .map(|p| p.due(self.delay, self.max_wait))
            .min()
    }

    /// Writes every note whose save is due at `now`.
    pub fn save_due(&mut self, store: &mut Store, now: Instant) -> SaveReport {
        let due: Vec<NoteId> = self
            .pending
            .iter()
            .filter(|(_, p)| p.due(self.delay, self.max_wait) <= now)
            .map(|(id, _)| id.clone())
            .collect();
        self.write(store, due, now)
    }

    /// Writes every pending note now, including ones waiting to retry.
    pub fn flush(&mut self, store: &mut Store, now: Instant) -> SaveReport {
        let all = self.pending.keys().cloned().collect();
        self.write(store, all, now)
    }

    /// Drops everything kept for a note, for example after the note was deleted.
    pub fn forget(&mut self, id: &NoteId) {
        self.pending.remove(id);
        self.loaded.remove(id);
    }

    fn write(&mut self, store: &mut Store, ids: Vec<NoteId>, now: Instant) -> SaveReport {
        let mut report = SaveReport::default();
        for id in ids {
            let (Some(p), Some(l)) = (self.pending.get(&id), self.loaded.get_mut(&id)) else {
                continue;
            };
            match store.write_held(&id, &p.text, &mut l.held) {
                Ok(()) => {
                    self.pending.remove(&id);
                    report.saved.push(id);
                }
                Err(reason @ (Error::Conflict(_) | Error::Missing(_) | Error::NotFound(_))) => {
                    let title = store
                        .meta(&id)
                        .map(|m| m.title)
                        .unwrap_or_else(|_| l.title.clone());
                    match store.save_conflicted_copy(&title, &p.text) {
                        Ok(copy) => {
                            self.pending.remove(&id);
                            // The editor's text no longer matches the note: it must reload.
                            self.loaded.remove(&id);
                            report.conflicted.push(Conflicted { id, reason, copy });
                        }
                        Err(e) => self.failed(id, e, now, &mut report),
                    }
                }
                Err(e) => self.failed(id, e, now, &mut report),
            }
        }
        report
    }

    fn failed(&mut self, id: NoteId, e: Error, now: Instant, report: &mut SaveReport) {
        if let Some(p) = self.pending.get_mut(&id) {
            p.failures = p.failures.saturating_add(1);
            let wait = self
                .delay
                .checked_mul(1u32 << p.failures.min(16))
                .unwrap_or(MAX_BACKOFF)
                .min(MAX_BACKOFF);
            p.retry_at = Some(now.checked_add(wait).unwrap_or(now));
        }
        report.failed.push((id, e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn open_note(store: &mut Store, a: &mut Autosave, title: &str) -> NoteId {
        let meta = store.create(title, "").unwrap();
        let (_, v) = store.read_versioned(&meta.id).unwrap();
        a.loaded(&meta, v);
        meta.id
    }

    #[test]
    fn saves_after_typing_pauses() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::new(ms(500), ms(5000));
        let id = open_note(&mut store, &mut a, "Note");
        let t0 = Instant::now();

        a.edit(&id, "h", t0).unwrap();
        a.edit(&id, "he", t0 + ms(200)).unwrap();
        assert_eq!(a.next_due(), Some(t0 + ms(700)));
        assert!(a.save_due(&mut store, t0 + ms(600)).saved.is_empty());
        assert_eq!(store.read(&id).unwrap(), "");
        assert_eq!(a.pending_text(&id), Some("he"));

        assert_eq!(a.save_due(&mut store, t0 + ms(700)).saved, vec![id.clone()]);
        assert_eq!(store.read(&id).unwrap(), "he");
        assert!(!a.is_pending(&id));
        assert_eq!(a.next_due(), None);

        // The next save builds on the version just written.
        a.edit(&id, "hello", t0 + ms(800)).unwrap();
        assert_eq!(a.flush(&mut store, t0 + ms(800)).saved, vec![id.clone()]);
        assert_eq!(store.read(&id).unwrap(), "hello");
    }

    #[test]
    fn steady_typing_still_saves_at_max_wait() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::new(ms(500), ms(2000));
        let id = open_note(&mut store, &mut a, "Note");
        let t0 = Instant::now();
        let mut saved_at = None;
        for i in 0..30u64 {
            let now = t0 + ms(i * 100);
            a.edit(&id, format!("text {i}"), now).unwrap();
            if !a.save_due(&mut store, now).saved.is_empty() && saved_at.is_none() {
                saved_at = Some(i * 100);
            }
        }
        assert_eq!(saved_at, Some(2000));
    }

    #[test]
    fn edit_needs_a_loaded_note() {
        let mut a = Autosave::default();
        let id = NoteId::parse("abc").unwrap();
        assert!(matches!(
            a.edit(&id, "x", Instant::now()),
            Err(Error::NotLoaded(_))
        ));
        assert!(!a.is_pending(&id));
    }

    #[test]
    fn outside_edit_goes_to_a_conflicted_copy() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::default();
        let id = open_note(&mut store, &mut a, "Plan");
        let t0 = Instant::now();
        a.edit(&id, "typed here", t0).unwrap();
        fs::write(dir.path().join("Plan.md"), "typed elsewhere").unwrap();

        let r = a.flush(&mut store, t0);
        assert!(r.saved.is_empty());
        assert_eq!(r.conflicted.len(), 1);
        assert!(matches!(r.conflicted[0].reason, Error::Conflict(_)));
        assert_eq!(r.conflicted[0].copy.title, "Plan (conflicted copy)");
        assert_eq!(store.read(&id).unwrap(), "typed elsewhere");
        assert_eq!(store.read(&r.conflicted[0].copy.id).unwrap(), "typed here");
        // The editor has to reload before typing into this note again.
        assert!(matches!(a.edit(&id, "x", t0), Err(Error::NotLoaded(_))));
    }

    #[test]
    fn outside_delete_or_rename_goes_to_a_conflicted_copy() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::default();
        let gone = open_note(&mut store, &mut a, "Gone");
        let moved = open_note(&mut store, &mut a, "Moved");
        let dropped = open_note(&mut store, &mut a, "Dropped");
        let t0 = Instant::now();
        for id in [&gone, &moved, &dropped] {
            a.edit(id, "typed", t0).unwrap();
        }
        fs::remove_file(dir.path().join("Gone.md")).unwrap();
        fs::rename(dir.path().join("Moved.md"), dir.path().join("Elsewhere.md")).unwrap();
        fs::remove_file(dir.path().join("Dropped.md")).unwrap();
        store.refresh().unwrap(); // drops Gone and Dropped ids, Moved gets a new one

        let r = a.flush(&mut store, t0);
        assert_eq!(r.conflicted.len(), 3);
        assert!(!dir.path().join("Gone.md").exists());
        assert!(!dir.path().join("Moved.md").exists());
        let mut copies: Vec<_> = r.conflicted.iter().map(|c| c.copy.title.clone()).collect();
        copies.sort();
        assert_eq!(
            copies,
            [
                "Dropped (conflicted copy)",
                "Gone (conflicted copy)",
                "Moved (conflicted copy)"
            ]
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Elsewhere.md")).unwrap(),
            ""
        );
    }

    #[test]
    fn failed_saves_back_off_and_stay_pending() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::new(ms(500), ms(5000));
        let id = open_note(&mut store, &mut a, "Note");
        let t0 = Instant::now();
        a.edit(&id, "keep me", t0).unwrap();
        // A folder where the temp file would go makes the write fail without touching the note.
        let blocker = dir.path().join("Note.md");
        let real = dir.path().join("real.md");
        fs::rename(&blocker, &real).unwrap();
        fs::create_dir(&blocker).unwrap();

        let r = a.save_due(&mut store, t0 + ms(500));
        assert_eq!(r.failed.len(), 1);
        assert!(a.is_pending(&id));
        // Retries wait 1 s, then 2 s, ... instead of every tick.
        assert_eq!(a.next_due(), Some(t0 + ms(1500)));
        assert!(a.save_due(&mut store, t0 + ms(1000)).failed.is_empty());
        assert_eq!(a.save_due(&mut store, t0 + ms(1500)).failed.len(), 1);
        assert_eq!(a.next_due(), Some(t0 + ms(3500)));

        // Once the disk is fine again, the text is written.
        fs::remove_dir(&blocker).unwrap();
        fs::rename(&real, &blocker).unwrap();
        assert_eq!(a.flush(&mut store, t0 + ms(2000)).saved, vec![id.clone()]);
        assert_eq!(store.read(&id).unwrap(), "keep me");
    }

    #[test]
    fn a_save_that_worked_but_said_it_failed_isnt_a_change_made_outside() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::new(ms(500), ms(5000));
        let id = open_note(&mut store, &mut a, "Note");
        let t0 = Instant::now();
        store.fail_after_write = true;
        // Twice: the second is typed over what the first one wrote.
        for (i, text) in ["one", "one two"].into_iter().enumerate() {
            a.edit(&id, text, t0).unwrap();
            let before = store.read(&id).unwrap();
            let r = a.flush(&mut store, t0 + ms(i as u64));
            assert_eq!((r.failed.len(), r.conflicted.len()), (1, 0));
            assert_eq!(store.read(&id).unwrap(), text);
            // A copy kept now goes back in the note whichever of the two its file holds.
            let of = a.kept_of(&id).unwrap();
            assert!(of.is_over(text) && of.is_over(&before));
            assert!(!of.is_over("something else"));
        }
        store.fail_after_write = false;
        a.edit(&id, "one two three", t0).unwrap();
        assert_eq!(a.flush(&mut store, t0).saved, vec![id.clone()]);
        assert_eq!(store.read(&id).unwrap(), "one two three");
        assert_eq!(store.list().unwrap().len(), 1, "no conflicted copy");
        assert!(!a.kept_of(&id).unwrap().is_over("one two"));

        // A change made outside after a failed save still is one.
        store.fail_after_write = true;
        a.edit(&id, "four", t0).unwrap();
        a.flush(&mut store, t0);
        store.fail_after_write = false;
        fs::write(dir.path().join("Note.md"), "typed elsewhere").unwrap();
        a.edit(&id, "four five", t0).unwrap();
        let r = a.flush(&mut store, t0);
        assert_eq!(r.conflicted.len(), 1);
        assert_eq!(store.read(&id).unwrap(), "typed elsewhere");
        assert_eq!(store.read(&r.conflicted[0].copy.id).unwrap(), "four five");
    }

    #[test]
    fn huge_durations_dont_overflow() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let mut a = Autosave::new(Duration::MAX, Duration::MAX);
        let id = open_note(&mut store, &mut a, "Note");
        let t0 = Instant::now();
        a.edit(&id, "x", t0).unwrap();
        assert!(a.next_due().is_some());
        a.save_due(&mut store, t0);
    }
}
