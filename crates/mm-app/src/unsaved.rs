//! Notes that can't be saved in the notes folder are only in the window. So they're never lost
//! to a quit or a crash, a copy of each is kept in `unsaved/` beside the settings file
//! (`mm_store::Unsaved`):
//!
//! - No folder could be opened (iCloud signed out, a folder still downloading, a disk error):
//!   [`State::keep_unsaved`] keeps every note, at most every [`KEEP_EVERY`] and on every flush (a
//!   quit, a folder change).
//! - A folder is open and a note's file can't be made or written (the disk is full, the folder
//!   is read-only): [`State::not_saved`] keeps that note and says so, and
//!   [`State::keep_waiting`] keeps up with what's typed in it between tries. Once a later try
//!   saves it, [`State::saved_after_all`] removes the copy.
//!
//! When a notes folder opens, [`State::recover_unsaved`] brings the copies in and removes them. A
//! copy of a note that's still as it was becomes that note's text again, as an edit that can be
//! undone; of several, the one typed last does. Any other becomes a note of its own (one already
//! there with the same name and text isn't doubled). A copy of a note that can't be read waits
//! for it: as long as iCloud is still downloading it, else [`UNREAD_WAIT`] at most.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mm_store::Kept;

use crate::ask::show_path;
use crate::editor::markdown::markdown_to_doc;
use crate::library::Library;
use crate::notes::{Note, NoteId};
use crate::saving::create_for;
use crate::{Disk, State};

/// The folder beside the settings file.
pub const FOLDER: &str = "unsaved";

/// How often typing that can't be saved is kept.
pub const KEEP_EVERY: Duration = Duration::from_secs(1);

/// How long the copy of a note that's here but can't be read waits for it. After that it comes in
/// as a note of its own, so what was typed never stays out of sight for good.
pub const UNREAD_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

/// Why a copy of a note came in as another note, each with the note's title.
enum Beside {
    /// The note changed since, on another Mac or in another app: both texts stay.
    Changed(String),
    /// A copy typed later went back in the note.
    Newer(String),
    /// The note still can't be read.
    Unread(String),
}

impl State {
    fn unsaved_key(&self, id: NoteId) -> String {
        match self.unsaved_keys.get(&id) {
            Some(key) => key.clone(),
            None => format!("{}-{}", self.launch_ms, id.key()),
        }
    }

    /// When what's typed in a note that can't be saved is next kept, if anything waits for it.
    pub(crate) fn unsaved_due(&self) -> Option<Instant> {
        let waits = self.unsaved_behind && self.unsaved.is_some();
        self.unsaved_seen.filter(|_| waits).map(|t| t + KEEP_EVERY)
    }

    /// Keeps every window note with text in the unsaved folder, and forgets the ones that were
    /// emptied or closed. Only while no notes folder is open.
    pub(crate) fn keep_unsaved(&mut self, now: Instant, flush: bool) {
        if self.unsaved.is_none() || !matches!(self.disk, Disk::Off) {
            return;
        }
        if !flush && self.unsaved_seen.is_some_and(|t| now < t + KEEP_EVERY) {
            return;
        }
        self.unsaved_seen = Some(now);
        self.unsaved_behind = false;
        let ids: Vec<NoteId> = self.notes.iter().map(|n| n.id).collect();
        for id in &ids {
            match self.keep_copy(*id) {
                Ok(()) => self.unsaved_failed = false,
                // Said once, not every second.
                Err(e) if !self.unsaved_failed => {
                    self.unsaved_failed = true;
                    self.say(
                        format!(
                            "Notes typed now can't be kept safe ({e}), so they're only in this \
                             window until a notes folder opens."
                        ),
                        false,
                    );
                }
                Err(_) => {}
            }
        }
        let gone: Vec<NoteId> = self
            .unsaved_kept
            .keys()
            .filter(|id| !ids.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.forget_copy(id);
        }
    }

    /// These notes couldn't be saved in the open notes folder just now, each with why: keeps
    /// what's typed in them where a quit or crash can't lose it, and says so once for each run of
    /// failures. Without `all`, copies kept within [`KEEP_EVERY`] are left as they are: every
    /// keystroke in a note without a file comes through here.
    pub(crate) fn not_saved(&mut self, failed: Vec<(NoteId, String)>, now: Instant, all: bool) {
        let due = all || self.unsaved_seen.is_none_or(|t| now >= t + KEEP_EVERY);
        let mut news = None;
        for (id, why) in failed {
            if due || !self.unsaved_kept.contains_key(&id) {
                self.unsaved_seen = Some(now);
                self.keep_waiting_copy(id);
            }
            if self.waiting_to_save.insert(id) {
                news.get_or_insert((id, why));
            }
        }
        let Some((id, why)) = news else {
            return;
        };
        let Some(note) = self.notes.get_mut(id) else {
            return;
        };
        let title = note.title();
        let kept = match &self.unsaved {
            Some(u) if self.unsaved_kept.contains_key(&id) => format!(
                "What you typed is safe in {}, and mindmirror will try again.",
                show_path(u.dir(), self.prefs.home.as_deref())
            ),
            _ => "What you typed is only in this window for now. mindmirror will try again.".into(),
        };
        self.say(format!("Couldn't save “{title}”: {why}. {kept}"), true);
    }

    /// Keeps what was typed in the notes that wait to be saved, at most every [`KEEP_EVERY`] and
    /// on a flush. Tries to save them get further apart, up to a minute, and a crash in between
    /// must not lose what was typed since the last one.
    pub(crate) fn keep_waiting(&mut self, now: Instant, flush: bool) {
        if !self.unsaved_behind || !matches!(self.disk, Disk::Open(_)) {
            return;
        }
        if !flush && self.unsaved_seen.is_some_and(|t| now < t + KEEP_EVERY) {
            return;
        }
        self.unsaved_seen = Some(now);
        self.unsaved_behind = false;
        let ids: Vec<NoteId> = self.waiting_to_save.iter().copied().collect();
        for id in ids {
            self.keep_waiting_copy(id);
        }
    }

    /// [`State::keep_copy`] for a note that waits to be saved. When its copy can't follow what's
    /// typed any more, the status line stops saying it's safe.
    fn keep_waiting_copy(&mut self, id: NoteId) {
        let said_safe = self.unsaved_kept.contains_key(&id);
        match self.keep_copy(id) {
            Ok(()) => self.unsaved_failed = false,
            Err(_) if said_safe && !self.unsaved_failed => {
                self.unsaved_failed = true;
                let title = self.notes.get_mut(id).map(|n| n.title());
                self.say(
                    format!(
                        "Couldn't save “{}”. What you typed last is only in this window for now. \
                         mindmirror will try again.",
                        title.unwrap_or_default()
                    ),
                    true,
                );
            }
            Err(_) => {}
        }
    }

    /// Keeps a copy of what's typed in note `id`. An empty one has none, unless it has a file:
    /// then emptying it is what waits to be saved. After an error an older copy stays as it is:
    /// it's better than none.
    fn keep_copy(&mut self, id: NoteId) -> Result<(), mm_store::Error> {
        let (Some(u), key) = (self.unsaved.clone(), self.unsaved_key(id)) else {
            return Ok(());
        };
        let Some(note) = self.notes.get_mut(id) else {
            return Ok(());
        };
        let markdown = typed(note);
        if self.unsaved_kept.get(&id) == Some(&markdown) {
            return Ok(());
        }
        if markdown.trim().is_empty() && note.file.is_none() {
            self.forget_copy(id);
            return Ok(());
        }
        let of = match (&self.disk, &note.file) {
            (Disk::Open(lib), Some(file)) => lib.kept_of(file),
            _ => None,
        };
        let kept = Kept {
            key,
            title: note.title(),
            markdown,
            folder: note.folder.clone(),
            note: of,
            at: crate::history::now_ms(),
            unread_since: None,
        };
        u.put_kept(&kept)
            .inspect_err(|e| eprintln!("mindmirror: can't keep an unsaved note: {e}"))?;
        self.unsaved_kept.insert(id, kept.markdown);
        Ok(())
    }

    /// Removes the copy kept for note `id`, if there is one.
    fn forget_copy(&mut self, id: NoteId) {
        if self.unsaved_kept.remove(&id).is_some()
            && let Some(u) = &self.unsaved
        {
            let _ = u.remove(&self.unsaved_key(id));
        }
        self.unsaved_keys.remove(&id);
    }

    /// Notes [`State::not_saved`] was told of that are in their files now, or closed or emptied:
    /// their copies go, and with the last one, what the status line said.
    pub(crate) fn saved_after_all(&mut self) {
        let Disk::Open(lib) = &self.disk else {
            return;
        };
        let mut done = Vec::new();
        for id in &self.waiting_to_save {
            let waits = self.notes.get_mut(*id).is_some_and(|n| {
                n.markdown_now().is_some() || n.file.as_ref().is_some_and(|f| lib.is_pending(f))
            });
            if !waits {
                done.push(*id);
            }
        }
        if done.is_empty() {
            return;
        }
        for id in done {
            self.waiting_to_save.remove(&id);
            self.forget_copy(id);
        }
        if self.waiting_to_save.is_empty() && self.status.as_ref().is_some_and(|s| s.clears_on_save)
        {
            self.status = None;
        }
    }

    /// Forgets the copies kept for this window's notes, once they've been written into a notes
    /// folder some other way (a folder change wrote them). Copies from earlier launches stay,
    /// for [`State::recover_unsaved`].
    pub(crate) fn forget_kept_unsaved(&mut self) {
        let Some(u) = self.unsaved.clone() else {
            return;
        };
        let ids: Vec<NoteId> = self.unsaved_kept.keys().copied().collect();
        for id in ids {
            if u.remove(&self.unsaved_key(id)).is_ok() {
                self.unsaved_kept.remove(&id);
            }
        }
    }

    /// Brings the kept notes into the notes folder that just opened and removes the copies: as
    /// the text of the note they're of when its file is still what they were typed over, else as
    /// notes of their own. One that can't be written stays kept, for the next try. Returns what
    /// the status line says of it, unless that goes away with the next save.
    pub(crate) fn recover_unsaved(&mut self) -> Option<String> {
        let u = self.unsaved.clone()?;
        let kept = match u.list() {
            Ok(k) => k,
            Err(e) => {
                eprintln!("mindmirror: can't read the unsaved notes: {e}");
                return None;
            }
        };
        self.unsaved_kept.clear();
        self.unsaved_keys.clear();
        self.unsaved_behind = false;
        self.waiting_to_save.clear();
        if kept.is_empty() {
            return None;
        }
        let Disk::Open(lib) = &mut self.disk else {
            return None;
        };
        // Which copy goes back in each note, with its text: the last one typed over what the
        // note's file holds.
        let mut last: HashMap<mm_store::NoteId, (String, String)> = HashMap::new();
        for k in &kept {
            if let Some(of) = &k.note
                && lib.file_text(&of.id).is_some_and(|text| of.is_over(text))
            {
                last.insert(of.id.clone(), (k.key.clone(), k.markdown.clone()));
            }
        }
        let now = self.launch_ms as u64;
        let mut made = Vec::new();
        let mut back: Vec<(NoteId, Kept)> = Vec::new();
        let mut failed = 0;
        for mut k in kept {
            let mut beside = None;
            if let Some(of) = &k.note {
                let open = self.notes.by_file(&of.id);
                if let Some(id) = open
                    && let Some(note) = self.notes.get_mut(id)
                {
                    if note.markdown() == k.markdown {
                        // Saved, and the app stopped before the copy went.
                        let _ = u.remove(&k.key);
                        continue;
                    }
                    let same = lib.file_text(&of.id).is_some_and(|text| of.is_over(text));
                    match last.get(&of.id) {
                        Some((key, _)) if same && *key == k.key => {
                            back.push((id, k));
                            continue;
                        }
                        Some((_, text)) if *text == k.markdown => {
                            // The one that goes back in the note says the same.
                            let _ = u.remove(&k.key);
                            continue;
                        }
                        Some(_) if same => beside = Some(Beside::Newer(note.title())),
                        _ => beside = Some(Beside::Changed(note.title())),
                    }
                } else if lib.knows(&of.id) {
                    // Its note can't be read now, or iCloud is still downloading it.
                    let since = k.unread_since.filter(|since| *since <= now);
                    let waited = Duration::from_millis(now - since.unwrap_or(now));
                    if lib.is_downloading(&of.id) || waited < UNREAD_WAIT {
                        if since.is_none() {
                            k.unread_since = Some(now);
                            // Not marked: the wait starts at the next launch.
                            let _ = u.put_kept(&k);
                        }
                        failed += 1;
                        continue;
                    }
                    beside = Some(Beside::Unread(file_title(lib, &of.id)));
                }
            }
            let written = |lib: &mut Library, folder: Option<&str>| {
                lib.find_same(folder, &k.title, &k.markdown).is_some()
            };
            if k.markdown.trim().is_empty()
                || written(lib, None)
                || (k.folder.is_some() && written(lib, k.folder.as_deref()))
            {
                // Nothing to add, or already written (a folder change wrote the window's notes).
                let _ = u.remove(&k.key);
                continue;
            }
            match create_for(lib, &mut k.folder, &k.title, &k.markdown) {
                Ok(file) => {
                    let _ = u.remove(&k.key);
                    made.push((file, k, beside));
                }
                Err(e) => {
                    eprintln!("mindmirror: can't recover “{}”: {e}", k.title);
                    failed += 1;
                }
            }
        }
        let mut where_to = String::new();
        let mut n = made.len();
        for (file, k, beside) in made {
            let id = self.notes.insert_file(file.clone(), &k.markdown);
            if let Some(note) = self.notes.get_mut(id) {
                note.folder = k.folder;
                let (base, title) = (note.markdown().to_owned(), note.title());
                if let Disk::Open(lib) = &mut self.disk {
                    lib.track(&file, &base, &title);
                    let new = file_title(lib, &file);
                    where_to.push_str(&match beside {
                        Some(Beside::Changed(old)) => {
                            format!(" “{old}” had changed since, so what you typed is in “{new}”.")
                        }
                        Some(Beside::Newer(old)) => {
                            format!(" “{old}” had another unsaved version, which is in “{new}”.")
                        }
                        Some(Beside::Unread(old)) => {
                            format!(" “{old}” can't be read, so what you typed is in “{new}”.")
                        }
                        None => String::new(),
                    });
                }
            }
            let at = self.file_time(&file);
            self.notes.dated(id, at);
        }
        n += back.len();
        let waits = self.put_back(back);
        (n, failed) = (n - waits, failed + waits);
        let mut msg = String::new();
        if n > 0 {
            msg = format!(
                "{} that couldn't be saved before {} in your notes folder now.",
                if n == 1 {
                    "1 note".to_owned()
                } else {
                    format!("{n} notes")
                },
                if n == 1 { "is" } else { "are" }
            );
            msg.push_str(&where_to);
        }
        if failed > 0 {
            if !msg.is_empty() {
                msg.push(' ');
            }
            msg.push_str(&format!(
                "{failed} couldn't be saved yet and {} kept in {} for the next try.",
                if failed == 1 { "is" } else { "are" },
                show_path(u.dir(), self.prefs.home.as_deref())
            ));
        }
        if msg.is_empty() {
            return None;
        }
        let clears_on_save = waits > 0 && waits == failed && n == 0;
        self.say(msg.clone(), clears_on_save);
        (!clears_on_save).then_some(msg)
    }

    /// Puts each kept text back in its note, as an edit that can be undone, and saves them.
    /// Returns how many couldn't be saved: those wait like any note whose save failed, and keep
    /// the copy they came from until one works.
    fn put_back(&mut self, back: Vec<(NoteId, Kept)>) -> usize {
        if back.is_empty() {
            return 0;
        }
        let now = Instant::now();
        let ids: Vec<NoteId> = back.iter().map(|(id, _)| *id).collect();
        for (id, k) in back {
            if let Some(note) = self.notes.get_mut(id) {
                note.editor.replace_doc(markdown_to_doc(&k.markdown));
            }
            self.unsaved_keys.insert(id, k.key);
            self.unsaved_kept.insert(id, k.markdown);
            self.waiting_to_save.insert(id);
            self.sync_note(id, now);
        }
        self.save(now, true);
        // A save that worked took the note off the list and removed its copy.
        ids.iter()
            .filter(|id| self.waiting_to_save.contains(id))
            .count()
    }
}

/// The title of note `file` as its file is named.
fn file_title(lib: &Library, file: &mm_store::NoteId) -> String {
    let path = lib.path(file).unwrap_or_default();
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// A window note's Markdown as typed now.
fn typed(note: &mut Note) -> String {
    match note.markdown_now() {
        Some((md, _)) => md,
        None => note.markdown().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn kept_in(dir: &std::path::Path) -> Vec<Kept> {
        mm_store::Unsaved::new(dir).list().unwrap()
    }

    /// The window with no notes folder open, keeping unsaved notes in `dir`.
    fn no_folder(dir: &std::path::Path) -> State {
        let s = State {
            unsaved: Some(mm_store::Unsaved::new(dir)),
            ..State::default()
        };
        assert!(matches!(s.disk, Disk::Off));
        s
    }

    fn type_in(s: &mut State, text: &str) {
        let ed = &mut s.notes.open_mut().editor;
        ed.doc.focused = true;
        ed.doc.insert(text);
    }

    #[test]
    fn notes_typed_with_no_folder_survive_a_quit_and_come_in_when_a_folder_opens() {
        let kept = tempfile::tempdir().unwrap();
        let mut s = no_folder(kept.path());
        type_in(&mut s, "Typed with no folder");
        s.quit();
        let k = kept_in(kept.path());
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].title, "Typed with no folder");

        // The next launch opens a folder.
        let notes = tempfile::tempdir().unwrap();
        let mut s = State {
            disk: Disk::Closed {
                root: notes.path().to_owned(),
                named: true,
            },
            ..State::default()
        };
        s.unsaved = Some(mm_store::Unsaved::new(kept.path()));
        assert!(s.open_disk());
        assert!(notes.path().join("Typed with no folder.md").is_file());
        assert!(
            s.notes.iter().any(|n| n.title() == "Typed with no folder"),
            "it's in the list"
        );
        assert!(kept_in(kept.path()).is_empty(), "the copy is gone");
        let said = s.status.as_ref().unwrap().text.clone();
        assert!(
            said.starts_with("1 note that couldn't be saved before"),
            "{said}"
        );
    }

    #[test]
    fn keeping_follows_typing_and_forgets_emptied_notes() {
        let kept = tempfile::tempdir().unwrap();
        let mut s = no_folder(kept.path());
        let now = Instant::now();
        type_in(&mut s, "First");
        s.sync(now);
        s.save(now, false);
        assert_eq!(kept_in(kept.path())[0].markdown, "First\n");
        // More typing: kept again, once the second has passed.
        type_in(&mut s, " draft");
        s.sync(now);
        s.save(now, false);
        assert_eq!(
            kept_in(kept.path())[0].markdown,
            "First\n",
            "not before the wait"
        );
        let later = now + KEEP_EVERY;
        s.save(later, false);
        assert_eq!(kept_in(kept.path())[0].markdown, "First draft\n");
        // Emptied: forgotten.
        s.notes.open_mut().replace("");
        s.sync(later);
        s.save(later, true);
        assert!(kept_in(kept.path()).is_empty());
    }

    #[test]
    fn a_kept_note_already_in_the_folder_isnt_doubled() {
        let kept = tempfile::tempdir().unwrap();
        let notes = tempfile::tempdir().unwrap();
        fs::write(notes.path().join("Same.md"), "Same").unwrap();
        mm_store::Unsaved::new(kept.path())
            .put("1-note-1", "Same", "Same")
            .unwrap();
        let mut s = State {
            disk: Disk::Closed {
                root: notes.path().to_owned(),
                named: true,
            },
            ..State::default()
        };
        s.unsaved = Some(mm_store::Unsaved::new(kept.path()));
        assert!(s.open_disk());
        assert!(!notes.path().join("Same 2.md").exists());
        assert!(kept_in(kept.path()).is_empty());
    }

    #[test]
    fn nothing_is_kept_while_saving_works() {
        let kept = tempfile::tempdir().unwrap();
        let notes = tempfile::tempdir().unwrap();
        let mut s = State {
            disk: Disk::Closed {
                root: notes.path().to_owned(),
                named: true,
            },
            ..State::default()
        };
        s.unsaved = Some(mm_store::Unsaved::new(kept.path()));
        assert!(s.open_disk());
        type_in(&mut s, "Saved the usual way");
        s.quit();
        assert!(kept_in(kept.path()).is_empty());
        assert!(notes.path().join("Saved the usual way.md").is_file());
    }

    #[test]
    fn choosing_a_folder_with_no_folder_open_doesnt_double_the_notes() {
        let kept = tempfile::tempdir().unwrap();
        let mut s = no_folder(kept.path());
        s.prefs.manages_folder = true;
        type_in(&mut s, "Taken");
        s.quit();
        assert_eq!(kept_in(kept.path()).len(), 1);
        // The chosen folder already has a different "Taken": the window's comes in as "Taken 2".
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("Taken.md"), "Taken\n\nsomething else\n").unwrap();
        s.set_notes_folder(Some(folder.path().to_owned()));
        assert!(
            kept_in(kept.path()).is_empty(),
            "the copy is forgotten once written"
        );
        assert!(s.open_disk());
        let mut names: Vec<String> = fs::read_dir(folder.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .collect();
        names.sort();
        assert_eq!(names, ["Taken 2.md", "Taken.md"], "no Taken 3");
    }

    #[test]
    fn a_folder_that_cant_keep_notes_says_so_once() {
        let file = tempfile::NamedTempFile::new().unwrap();
        // The place to keep them is a file, so nothing can be kept there.
        let mut s = no_folder(&file.path().join("unsaved"));
        type_in(&mut s, "Nowhere to go");
        s.sync(Instant::now());
        s.save(Instant::now(), true);
        let said = s.status.as_ref().unwrap().text.clone();
        assert!(
            said.starts_with("Notes typed now can't be kept safe"),
            "{said}"
        );
        s.status = None;
        type_in(&mut s, " more");
        s.sync(Instant::now());
        s.save(Instant::now(), true);
        assert!(s.status.is_none(), "not again");
    }

    /// The window with the notes folder at `notes` open, keeping unsaved notes in `kept`.
    fn on_folder(notes: &std::path::Path, kept: &std::path::Path) -> State {
        let mut s = State {
            disk: Disk::Closed {
                root: notes.to_owned(),
                named: true,
            },
            unsaved: Some(mm_store::Unsaved::new(kept)),
            ..State::default()
        };
        assert!(s.open_disk());
        s
    }

    /// The notes folder stops (or starts again) taking new files, as on a full disk.
    fn refuse(s: &mut State, on: bool) {
        let Disk::Open(lib) = &mut s.disk else {
            panic!("no folder open");
        };
        lib.refuse_hand_offs = on;
    }

    fn said(s: &State) -> &str {
        s.status.as_ref().map_or("", |st| &st.text)
    }

    #[test]
    fn a_new_note_whose_file_cant_be_made_survives_a_quit() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = on_folder(notes.path(), kept.path());
        refuse(&mut s, true);
        type_in(&mut s, "Packing list");
        s.sync(Instant::now());
        // Said and kept at once, not first at the quit.
        let msg = said(&s).to_owned();
        assert!(msg.starts_with("Couldn't save “Packing list”: "), "{msg}");
        assert!(msg.contains("What you typed is safe in "), "{msg}");
        assert!(msg.contains(kept.path().to_str().unwrap()), "{msg}");
        assert_eq!(kept_in(kept.path())[0].markdown, "Packing list\n");
        type_in(&mut s, " and passport");
        s.quit();
        assert_eq!(
            kept_in(kept.path())[0].markdown,
            "Packing list and passport\n"
        );
        assert_eq!(fs::read_dir(notes.path()).unwrap().count(), 1, "no note");

        // The next launch can write again.
        let s = on_folder(notes.path(), kept.path());
        let file = notes.path().join("Packing list and passport.md");
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            "Packing list and passport\n"
        );
        assert!(kept_in(kept.path()).is_empty(), "the copy is gone");
        assert!(
            said(&s).contains("couldn't be saved before"),
            "{}",
            said(&s)
        );
    }

    #[test]
    fn a_failed_save_stays_said_until_that_note_is_saved() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(notes.path().join("Other.md"), "Other\n").unwrap();
        let mut s = on_folder(notes.path(), kept.path());
        let other = s.notes.iter().next().unwrap().id;
        s.new_note();
        // The registry can't be written, so no note can be made; the ones there still save.
        let registry = notes.path().join(".mindmirror").join("notes.json");
        let aside = registry.with_extension("aside");
        fs::rename(&registry, &aside).unwrap();
        fs::create_dir(&registry).unwrap();
        type_in(&mut s, "Packing list");
        s.sync(Instant::now());
        s.select(other);
        type_in(&mut s, "More ");
        s.sync(Instant::now());
        s.save(Instant::now(), true);
        assert_eq!(
            fs::read_to_string(notes.path().join("Other.md")).unwrap(),
            "More Other\n",
        );
        assert!(
            said(&s).starts_with("Couldn't save “Packing list”"),
            "another note's save doesn't clear it: {}",
            said(&s)
        );
        // The folder takes new notes again: it's saved, and the copy and the message go.
        fs::remove_dir(&registry).unwrap();
        fs::rename(&aside, &registry).unwrap();
        s.save(Instant::now(), true);
        assert!(notes.path().join("Packing list.md").is_file());
        assert!(kept_in(kept.path()).is_empty());
        assert!(s.status.is_none(), "{}", said(&s));
    }

    #[test]
    fn typing_in_a_note_whose_file_cant_be_written_survives_a_quit() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let file = notes.path().join("Trip.md");
        fs::write(&file, "Trip\n").unwrap();
        let mut s = on_folder(notes.path(), kept.path());
        let trip = s.notes.iter().next().unwrap().id;
        s.select(trip);
        // Something that can't be written over is in the file's place.
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        type_in(&mut s, "Beach ");
        s.quit();
        assert!(
            said(&s).contains("What you typed is safe in"),
            "{}",
            said(&s)
        );
        let k = kept_in(kept.path());
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].markdown, "Beach Trip\n");
    }

    #[test]
    fn a_note_that_can_be_neither_saved_nor_kept_says_its_only_in_the_window() {
        let notes = tempfile::tempdir().unwrap();
        let taken = tempfile::NamedTempFile::new().unwrap();
        let mut s = on_folder(notes.path(), &taken.path().join("unsaved"));
        refuse(&mut s, true);
        type_in(&mut s, "Nowhere to go");
        s.sync(Instant::now());
        assert!(
            said(&s).contains("only in this window for now"),
            "{}",
            said(&s)
        );
    }

    /// The window on a folder with "Trip" in it, open, and "Trip"'s file made impossible to
    /// write: a folder is in its place.
    fn trip_that_cant_be_saved(notes: &std::path::Path, kept: &std::path::Path) -> State {
        let file = notes.join("Trip.md");
        fs::write(&file, "Trip\n").unwrap();
        let mut s = on_folder(notes, kept);
        let trip = s.notes.iter().next().unwrap().id;
        s.select(trip);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        s
    }

    /// "Trip"'s file can be written again, and holds `text`.
    fn fix_trip(notes: &std::path::Path, text: &str) {
        let file = notes.join("Trip.md");
        fs::remove_dir(&file).unwrap();
        fs::write(&file, text).unwrap();
    }

    fn md_files(notes: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(notes)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_crash_between_tries_keeps_what_was_typed_since_the_last_one() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = trip_that_cant_be_saved(notes.path(), kept.path());
        let start = Instant::now();
        let frame = |s: &mut State, secs: u64, text: &str| {
            let now = start + Duration::from_secs(secs);
            s.notes.open_mut().editor.doc.set_caret(4);
            type_in(s, text);
            s.sync(now);
            s.save(now, false);
        };
        frame(&mut s, 0, "s");
        // A few tries fail, so the next one is a good while off.
        for secs in [5, 10, 20, 40] {
            frame(&mut s, secs, "");
        }
        assert!(
            said(&s).contains("What you typed is safe in"),
            "{}",
            said(&s)
        );
        // Typing goes on, a letter a second. No try comes before the crash.
        for (i, c) in ["1", "2", "3"].iter().enumerate() {
            frame(&mut s, 41 + i as u64, c);
        }
        assert_eq!(kept_in(kept.path())[0].markdown, "Trip321s\n");
        // The last letters of a burst are kept too, without more typing.
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "4");
        let now = start + Duration::from_millis(43_100);
        s.sync(now);
        s.save(now, false);
        let due = s.unsaved_due().expect("the window is woken for it");
        assert!(due <= now + KEEP_EVERY);
        s.save(due, false);
        assert_eq!(kept_in(kept.path())[0].markdown, "Trip4321s\n");
        assert_eq!(s.unsaved_due(), None, "then there's nothing to wake for");
    }

    #[test]
    fn a_recovered_copy_goes_back_into_its_note() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = trip_that_cant_be_saved(notes.path(), kept.path());
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "\npack");
        s.quit();
        drop(s);
        assert_eq!(kept_in(kept.path()).len(), 1);

        // The disk is fine again at the next launch.
        fix_trip(notes.path(), "Trip\n");
        let mut s = on_folder(notes.path(), kept.path());
        assert_eq!(md_files(notes.path()), ["Trip.md"], "no second note");
        let trip = || fs::read_to_string(notes.path().join("Trip.md")).unwrap();
        assert_eq!(trip(), "Trip\npack\n");
        assert_eq!(s.notes.iter().count(), 1);
        assert!(kept_in(kept.path()).is_empty(), "the copy is gone");
        assert!(said(&s).starts_with("1 note that couldn't be saved before is in"));
        // It's an edit like any other: undo takes it back.
        let id = s.notes.iter().next().unwrap().id;
        s.select(id);
        s.notes.open_mut().editor.doc.undo();
        s.quit();
        assert_eq!(trip(), "Trip\n");
    }

    #[test]
    fn a_recovered_copy_never_replaces_a_note_that_changed_since() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = trip_that_cant_be_saved(notes.path(), kept.path());
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "\npack");
        s.quit();
        drop(s);
        fix_trip(notes.path(), "Trip\n\nfrom the other Mac\n");
        let s = on_folder(notes.path(), kept.path());
        assert_eq!(md_files(notes.path()), ["Trip 2.md", "Trip.md"]);
        let read = |name: &str| fs::read_to_string(notes.path().join(name)).unwrap();
        assert_eq!(read("Trip.md"), "Trip\n\nfrom the other Mac\n");
        assert_eq!(read("Trip 2.md"), "Trip\npack\n");
        assert!(kept_in(kept.path()).is_empty());
        assert!(
            said(&s).ends_with("“Trip” had changed since, so what you typed is in “Trip 2”."),
            "{}",
            said(&s)
        );
    }

    #[test]
    fn a_copy_of_a_note_that_cant_be_read_now_waits_for_it() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = trip_that_cant_be_saved(notes.path(), kept.path());
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "\npack");
        s.quit();
        drop(s);
        // Not text, as far as this launch can tell.
        let file = notes.path().join("Trip.md");
        fs::remove_dir(&file).unwrap();
        fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        drop(on_folder(notes.path(), kept.path()));
        assert_eq!(md_files(notes.path()), ["Trip.md"], "no second note");
        assert_eq!(kept_in(kept.path()).len(), 1);
        // The next one can read it.
        fs::write(&file, "Trip\n").unwrap();
        drop(on_folder(notes.path(), kept.path()));
        assert_eq!(fs::read_to_string(&file).unwrap(), "Trip\npack\n");
        assert!(kept_in(kept.path()).is_empty());
    }

    #[test]
    fn a_recovered_copy_that_still_cant_be_saved_stays_kept() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let file = notes.path().join("Trip.md");
        fs::write(&file, "Trip\n").unwrap();
        let mut s = on_folder(notes.path(), kept.path());
        let id = s.notes.iter().next().unwrap().file.clone().unwrap();
        let copy = Kept {
            key: "1-note-1".into(),
            title: "Trip".into(),
            markdown: "Trip\npack\n".into(),
            folder: None,
            note: Some(mm_store::KeptOf::new(id, "Trip\n")),
            ..Kept::default()
        };
        mm_store::Unsaved::new(kept.path()).put_kept(&copy).unwrap();
        refuse(&mut s, true);
        s.recover_unsaved();
        assert!(
            said(&s).starts_with("1 couldn't be saved yet"),
            "{}",
            said(&s)
        );
        assert_eq!(
            kept_in(kept.path()),
            [copy.clone()],
            "the same copy, not a second one"
        );
        // More typing goes into that copy, and a save that works removes it.
        let trip = s.notes.iter().next().unwrap().id;
        s.select(trip);
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "s");
        s.sync(Instant::now());
        s.save(Instant::now() + KEEP_EVERY, false);
        let k = kept_in(kept.path());
        assert_eq!((k.len(), k[0].key.as_str()), (1, "1-note-1"));
        assert_eq!(k[0].markdown, "Trips\npack\n");
        refuse(&mut s, false);
        s.save(Instant::now() + Duration::from_secs(120), true);
        assert_eq!(md_files(notes.path()), ["Trips.md"]);
        assert_eq!(said(&s), "", "what was said goes with it");
        assert!(kept_in(kept.path()).is_empty());
    }

    #[test]
    fn a_recovered_new_note_goes_back_to_its_folder() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir(notes.path().join("Work")).unwrap();
        fs::write(notes.path().join("Work").join("Plan.md"), "Plan\n").unwrap();
        let unsaved = mm_store::Unsaved::new(kept.path());
        for (key, title, folder) in [("1-a", "Ideas", "Work"), ("1-b", "Lost", "Gone")] {
            unsaved
                .put_kept(&Kept {
                    key: key.into(),
                    title: title.into(),
                    markdown: format!("{title}\n"),
                    folder: Some(folder.into()),
                    ..Kept::default()
                })
                .unwrap();
        }
        let s = on_folder(notes.path(), kept.path());
        assert!(notes.path().join("Work").join("Ideas.md").is_file());
        assert!(notes.path().join("Lost.md").is_file(), "its folder is gone");
        let folder = |t: &str| {
            let n = s.notes.iter().find(|n| n.title() == t).unwrap();
            n.folder.clone()
        };
        assert_eq!(folder("Ideas").as_deref(), Some("Work"));
        assert_eq!(folder("Lost"), None);
    }

    /// Two launches that each typed something else over "Trip" and couldn't save it, `first`
    /// under a key from `keys.0` and then `then` under one from `keys.1`. Its file can be written
    /// again after them.
    fn two_copies(
        notes: &std::path::Path,
        kept: &std::path::Path,
        (first, then): (&str, &str),
        keys: (u128, u128),
    ) {
        let aside = tempfile::tempdir().unwrap();
        for (typed, launch, dir) in [(first, keys.0, aside.path()), (then, keys.1, kept)] {
            let mut s = trip_that_cant_be_saved(notes, dir);
            s.launch_ms = launch;
            s.notes.open_mut().editor.doc.set_caret(4);
            type_in(&mut s, typed);
            s.quit();
            drop(s);
            fix_trip(notes, "Trip\n");
            // The two are kept milliseconds apart at least.
            std::thread::sleep(Duration::from_millis(5));
        }
        for f in fs::read_dir(aside.path()).unwrap().flatten() {
            fs::copy(f.path(), kept.join(f.file_name())).unwrap();
        }
        assert_eq!(kept_in(kept).len(), 2);
    }

    #[test]
    fn of_two_copies_of_one_note_the_one_typed_last_goes_back_in_it() {
        // Whichever has the first key: a copy keeps the key of the launch that began it.
        for keys in [(1000, 2000), (2000, 1000)] {
            let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            two_copies(notes.path(), kept.path(), ("\nolder", "\nnewer"), keys);
            let s = on_folder(notes.path(), kept.path());
            let read = |name: &str| fs::read_to_string(notes.path().join(name)).unwrap();
            assert_eq!(read("Trip.md"), "Trip\nnewer\n", "{keys:?}");
            assert_eq!(read("Trip 2.md"), "Trip\nolder\n", "nothing is lost");
            assert_eq!(md_files(notes.path()).len(), 2);
            assert!(kept_in(kept.path()).is_empty());
            // The note itself hadn't changed, so that isn't said.
            assert_eq!(
                said(&s),
                "2 notes that couldn't be saved before are in your notes folder now. “Trip” had \
                 another unsaved version, which is in “Trip 2”."
            );
        }
    }

    #[test]
    fn two_copies_of_one_note_with_the_same_text_are_one() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        two_copies(notes.path(), kept.path(), ("\npack", "\npack"), (1, 2));
        drop(on_folder(notes.path(), kept.path()));
        assert_eq!(md_files(notes.path()), ["Trip.md"]);
        let trip = fs::read_to_string(notes.path().join("Trip.md")).unwrap();
        assert_eq!(trip, "Trip\npack\n");
        assert!(kept_in(kept.path()).is_empty());
    }

    #[test]
    fn typing_after_a_save_that_worked_but_was_said_to_fail_goes_back_in_its_note() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // A name so long that the hidden file a save writes first can't be made: the note can be
        // read, and saving it fails.
        let name = format!("{}.md", "t".repeat(250));
        let file = notes.path().join(&name);
        fs::write(&file, "Trip\n").unwrap();
        let mut s = on_folder(notes.path(), kept.path());
        let id = s.notes.iter().next().unwrap().id;
        s.select(id);
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "\npack");
        let now = Instant::now();
        s.sync(now);
        s.save(now, true);
        assert!(said(&s).starts_with("Couldn't save"), "{}", said(&s));
        // That save had reached the disk after all, whatever it said.
        fs::write(&file, "Trip\npack\n").unwrap();
        type_in(&mut s, " and go");
        s.sync(now);
        s.save(now + KEEP_EVERY, false);
        // A crash.
        drop(s);

        let s = on_folder(notes.path(), kept.path());
        assert_eq!(md_files(notes.path()), [name], "no second note");
        assert_eq!(s.notes.iter().count(), 1);
        let note = s.notes.iter().next().unwrap();
        assert_eq!(note.editor.to_markdown(), "Trip\npack and go\n");
        assert_eq!(kept_in(kept.path()).len(), 1, "until it's saved");
    }

    /// [`on_folder`], in a launch `hours` after some first one.
    fn launch_at(notes: &std::path::Path, kept: &std::path::Path, hours: u128) -> State {
        let mut s = State {
            disk: Disk::Closed {
                root: notes.to_owned(),
                named: true,
            },
            unsaved: Some(mm_store::Unsaved::new(kept)),
            launch_ms: 1_800_000_000_000 + hours * 60 * 60 * 1000,
            ..State::default()
        };
        assert!(s.open_disk());
        s
    }

    #[test]
    fn a_copy_of_a_note_still_in_icloud_waits_however_long_that_takes() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = trip_that_cant_be_saved(notes.path(), kept.path());
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "\npack");
        s.quit();
        drop(s);
        // What macOS leaves in place of a note that isn't downloaded.
        let placeholder = notes.path().join(".Trip.md.icloud");
        fs::remove_dir(notes.path().join("Trip.md")).unwrap();
        fs::write(&placeholder, "").unwrap();
        for hours in [0, 100] {
            launch_at(notes.path(), kept.path(), hours);
            assert!(md_files(notes.path()).is_empty(), "after {hours} h");
            assert_eq!(kept_in(kept.path()).len(), 1);
        }
        // It arrives, and gets its text back.
        fs::remove_file(&placeholder).unwrap();
        fs::write(notes.path().join("Trip.md"), "Trip\n").unwrap();
        launch_at(notes.path(), kept.path(), 101);
        let trip = fs::read_to_string(notes.path().join("Trip.md")).unwrap();
        assert_eq!(trip, "Trip\npack\n");
        assert_eq!(md_files(notes.path()), ["Trip.md"]);
    }

    #[test]
    fn a_copy_of_a_note_that_stays_unreadable_becomes_a_note_of_its_own() {
        let (notes, kept) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut s = trip_that_cant_be_saved(notes.path(), kept.path());
        s.notes.open_mut().editor.doc.set_caret(4);
        type_in(&mut s, "\npack");
        s.quit();
        drop(s);
        let file = notes.path().join("Trip.md");
        fs::remove_dir(&file).unwrap();
        fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        let launch = |hours| launch_at(notes.path(), kept.path(), hours);
        // It may be readable again soon, so the copy waits for a day.
        for hours in [0, 1, 23] {
            launch(hours);
            assert_eq!(md_files(notes.path()), ["Trip.md"], "after {hours} h");
            assert_eq!(kept_in(kept.path()).len(), 1);
        }
        let s = launch(24);
        assert_eq!(md_files(notes.path()), ["Trip 2.md", "Trip.md"]);
        let typed = fs::read_to_string(notes.path().join("Trip 2.md")).unwrap();
        assert_eq!(typed, "Trip\npack\n");
        assert_eq!(fs::read(&file).unwrap(), [0xff, 0xfe, 0x00], "left alone");
        assert!(kept_in(kept.path()).is_empty());
        assert!(
            said(&s).ends_with("“Trip” can't be read, so what you typed is in “Trip 2”."),
            "{}",
            said(&s)
        );
        // Said once: the next launch only says the note can't be read.
        let s = launch(25);
        assert!(!said(&s).contains("Trip"), "{}", said(&s));
        assert_eq!(md_files(notes.path()).len(), 2);
    }
}
