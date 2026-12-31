//! The notes folder behind the window: mm-store's [`Store`], [`Autosave`] and [`SearchIndex`],
//! fed with the editor's Markdown.
//!
//! The rules this module keeps:
//! - A note is only written after the user edits it. Opening, reading and closing a note never
//!   touch its file.
//! - What the editor can't show stays in the file: every save goes through
//!   [`merge::text_to_save`], so lines and characters the user didn't touch come from the file as
//!   it was.
//! - Notes are tracked by the store's ids ([`FileId`]), never by title or path, so a rename (here
//!   or in another app) can't make the window save one note's text into another.
//! - Files changed, moved or deleted outside mindmirror are never overwritten: autosave puts the
//!   typed text in a "(conflicted copy)" note instead, and [`Outcome::conflicted`] says so.
//!
//! No Rune here: the window passes in the editor's round trip ([`Canonical`]) and its own titles.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use mm_store::{
    Autosave, DuplicatePlan, Error, History, Moved, NoteId as FileId, Renamed, SearchIndex, Store,
    TrashKey, Trashed,
};

use crate::merge::{Saved, text_to_save};

/// The editor's round trip: Markdown in, the editor's Markdown out.
pub type Canonical = fn(&str) -> String;

/// What [`Library::scan_folders`] finds: the folders renamed outside mindmirror, each as its
/// old and new name, and the folder list as it is now.
pub type FolderScan = (Vec<(String, String)>, Vec<String>);

/// How many " 2", " 3", ... a rename tries when the title is taken.
const RENAME_TRIES: u32 = 100;

/// A notes folder open in the window.
pub struct Library {
    store: Store,
    autosave: Autosave,
    index: SearchIndex,
    files: HashMap<FileId, File>,
    canonical: Canonical,
    /// A note's Markdown couldn't be handed over ([`Library::edited`] failed): try again then,
    /// without waiting for the next keystroke.
    retry_hand_off: Option<Instant>,
    /// How long until that retry: [`HAND_OFF_RETRY`], doubling up to [`HAND_OFF_RETRY_MAX`]
    /// while hand-offs keep failing.
    hand_off_wait: std::time::Duration,
    /// Tests: [`Library::edited`] fails, as if autosave had lost track of the note.
    #[cfg(test)]
    pub refuse_hand_offs: bool,
}

/// How long after a failed hand-off the window tries again.
pub const HAND_OFF_RETRY: std::time::Duration = std::time::Duration::from_secs(2);
/// The longest wait between retries of a hand-off that keeps failing.
pub const HAND_OFF_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(60);

/// What the library keeps per note.
struct File {
    saved: Saved,
    /// The editor's latest Markdown and when it was typed, not merged yet. Merging (and checking
    /// the merge) takes a while on a long note, so it waits for the save instead of running on
    /// every keystroke.
    dirty: Option<(String, Instant)>,
    /// The text handed to autosave and the editor Markdown it was made from, until it's written.
    queued: Option<(String, String)>,
    /// The note's title as the window shows it (its first line).
    title: String,
    /// The file is named after the note's first line, so it follows it when that changes. Only
    /// true for notes mindmirror made, or whose file name already was their first line.
    follows_title: bool,
    /// The title the file was last named for.
    named_for: String,
}

/// A note read when the folder opened.
#[derive(Debug)]
pub struct Loaded {
    pub file: FileId,
    /// The file's text.
    pub text: String,
    /// When the file was last changed, if the system says.
    pub modified: Option<std::time::SystemTime>,
    /// Where it sits among the pinned notes (0 is the top), if it's pinned.
    pub pinned: Option<usize>,
    /// The folder it's in, inside the notes folder; `None` at the top.
    pub folder: Option<String>,
}

/// What [`Library::pick_up`] found.
#[derive(Debug, Default)]
pub struct PickedUp {
    pub added: Vec<Loaded>,
    /// Notes whose file now holds other text: the text, to show in place of the editor's.
    pub changed: Vec<(FileId, String)>,
    /// Notes whose file is gone: take them off the list.
    pub gone: Vec<FileId>,
    /// Every note still here, with whether it's pinned now (another Mac may have pinned or
    /// unpinned it).
    pub pins: Vec<(FileId, bool)>,
    pub problems: Vec<String>,
}

/// What a save pass did, for the window to show.
#[derive(Debug, Default)]
pub struct Outcome {
    pub saved: Vec<FileId>,
    /// Notes renamed to follow their first line. Apply each one's
    /// [`Renamed::link_edits`] to the note's editor as an undoable edit.
    pub renamed: Vec<(FileId, Renamed)>,
    pub conflicted: Vec<Conflict>,
    /// Notes that couldn't be written; autosave tries again.
    pub failed: Vec<(FileId, String)>,
}

/// A note whose typed text went to a conflicted copy.
#[derive(Debug)]
pub struct Conflict {
    pub file: FileId,
    /// The note's title as the window showed it.
    pub title: String,
    /// The note's file is gone (deleted or moved outside mindmirror); drop the note.
    pub gone: bool,
    /// The note's file as it is now, to show in place of the editor's text. `None` when gone or
    /// unreadable.
    pub reload: Option<String>,
    /// The new note holding the typed text, and its text.
    pub copy: FileId,
    pub copy_text: String,
}

impl Library {
    /// Opens (creating if needed) the notes folder at `root` and reads every note. Notes that
    /// can't be read (not UTF-8, unreadable) are left out, never written, and named in the
    /// returned problems.
    pub fn open(
        root: &Path,
        canonical: Canonical,
        registry_cache: Option<PathBuf>,
    ) -> Result<(Library, Vec<Loaded>, Vec<String>), Error> {
        let store = Store::open_remembering(root, registry_cache)?;
        let mut lib = Library {
            store,
            autosave: Autosave::default(),
            index: SearchIndex::default(),
            files: HashMap::new(),
            canonical,
            retry_hand_off: None,
            hand_off_wait: HAND_OFF_RETRY,
            #[cfg(test)]
            refuse_hand_offs: false,
        };
        let mut loaded = Vec::new();
        let mut problems = Vec::new();
        for meta in lib.store.notes() {
            match lib.store.read_versioned(&meta.id) {
                Ok((text, version)) => {
                    lib.autosave.loaded(&meta, version);
                    lib.index.upsert(&meta.id, &meta.title, &text);
                    lib.files.insert(
                        meta.id.clone(),
                        File {
                            // `base` comes with `track`, from the editor the window builds.
                            saved: Saved {
                                original: text.clone(),
                                base: String::new(),
                            },
                            dirty: None,
                            queued: None,
                            title: meta.title.clone(),
                            follows_title: false,
                            named_for: String::new(),
                        },
                    );
                    let pinned = lib.store.pinned().iter().position(|p| *p == meta.id);
                    loaded.push(Loaded {
                        file: meta.id,
                        text,
                        modified: meta.modified,
                        pinned,
                        folder: meta.folder,
                    });
                }
                Err(e) => problems.push(format!("{}: {e}", meta.title)),
            }
        }
        Ok((lib, loaded, problems))
    }

    /// Records what the window's editor made of a note it just loaded: `base`, the editor's
    /// Markdown for the file's text, and `title`, its first line.
    pub fn track(&mut self, file: &FileId, base: &str, title: &str) {
        let file_title = self.store.meta(file).map(|m| m.title).unwrap_or_default();
        if let Some(f) = self.files.get_mut(file) {
            f.saved.base = base.to_owned();
            f.title = title.to_owned();
            f.follows_title = named_after(&file_title, title);
            f.named_for = title.to_owned();
            self.index.upsert(file, title, &f.saved.original);
        }
    }

    /// The editor of `file` now writes `edited`, typed at `now`. Autosave starts its wait; the
    /// text to write (keeping what the editor can't show) is worked out when the save is due.
    pub fn edited(
        &mut self,
        file: &FileId,
        edited: &str,
        title: &str,
        now: Instant,
    ) -> Result<(), Error> {
        #[cfg(test)]
        if self.refuse_hand_offs {
            return Err(Error::NotFound(file.clone()));
        }
        let Some(f) = self.files.get_mut(file) else {
            return Err(Error::NotFound(file.clone()));
        };
        f.title = title.to_owned();
        if edited == f.saved.base && !self.autosave.is_pending(file) {
            // Back to what's on disk (an undo): nothing to write.
            f.dirty = None;
            return Ok(());
        }
        // Autosave holds the editor's text only to time the save: `merge_dirty` swaps in the
        // merged text before anything is written.
        self.autosave.edit(file, edited.to_owned(), now)?;
        f.dirty = Some((edited.to_owned(), now));
        Ok(())
    }

    /// The note was typed in at `now`: autosave starts (or restarts) its wait. The window hands
    /// over the Markdown with [`Library::edited`] once [`Library::wants_save`] says a save is due.
    pub fn touched(&mut self, file: &FileId, now: Instant) -> Result<(), Error> {
        let Some(f) = self.files.get(file) else {
            return Err(Error::NotFound(file.clone()));
        };
        // Only the timing matters here: `save` merges the real text in before anything is
        // written. Until then autosave holds text that's harmless to write: what's queued
        // already, or the file's own text.
        let stand_in = match &f.queued {
            Some((text, _)) => text.clone(),
            None => f.saved.original.clone(),
        };
        self.autosave.edit(file, stand_in, now)
    }

    /// Whether a save is due at `now`.
    pub fn wants_save(&self, now: Instant) -> bool {
        self.next_due().is_some_and(|due| due <= now)
    }

    /// A hand-off failed at `now`: [`Library::wants_save`] says yes again shortly, so the window
    /// offers the Markdown once more. The wait doubles while failures go on. True the first time
    /// in a row, so the window says so once instead of on every retry.
    pub fn hand_off_failed(&mut self, now: Instant) -> bool {
        let first = self.hand_off_wait == HAND_OFF_RETRY;
        self.retry_hand_off = Some(now + self.hand_off_wait);
        self.hand_off_wait = (self.hand_off_wait * 2).min(HAND_OFF_RETRY_MAX);
        first
    }

    /// Starting a round of hand-offs: forget the last failure's retry (a new failure sets it
    /// again).
    pub fn handing_off(&mut self) {
        self.retry_hand_off = None;
    }

    /// A failed hand-off is waiting to be tried again.
    pub fn retrying_hand_off(&self) -> bool {
        self.retry_hand_off.is_some()
    }

    /// A round of hand-offs went through: the next failure retries quickly again.
    pub fn handed_off(&mut self) {
        self.hand_off_wait = HAND_OFF_RETRY;
    }

    /// Works out the text to write for every note typed in since the last save, and hands it to
    /// autosave. A note back to its file's text is taken off autosave's list, so it isn't
    /// written at all.
    fn merge_dirty(&mut self) {
        let canonical = self.canonical;
        for (id, f) in self.files.iter_mut() {
            let Some((edited, at)) = f.dirty.take() else {
                continue;
            };
            let text = text_to_save(&f.saved, &edited, canonical);
            self.index.upsert(id, &f.title, &text);
            if text == f.saved.original
                && let Ok(meta) = self.store.meta(id)
                && let Ok((on_disk, version)) = self.store.read_versioned(id)
                && on_disk == f.saved.original
            {
                self.autosave.forget(id);
                self.autosave.loaded(&meta, version);
                f.queued = None;
                continue;
            }
            // `at` is when it was typed, so the swap doesn't push the save back.
            match self.autosave.edit(id, text.clone(), at) {
                Ok(()) => f.queued = Some((text, edited)),
                // Not loaded: put it back and try again next pass.
                Err(_) => f.dirty = Some((edited, at)),
            }
        }
        // A note the window touched (an ask's mark, a card drawn in it) whose Markdown never
        // changed: autosave still holds `touched`'s stand-in, the file's own text. Writing it
        // would rewrite the file unchanged, so take it off the list as above.
        for (id, f) in self.files.iter_mut() {
            if f.queued.is_none()
                && self.autosave.pending_text(id) == Some(f.saved.original.as_str())
                && let Ok(meta) = self.store.meta(id)
                && let Ok((on_disk, version)) = self.store.read_versioned(id)
                && on_disk == f.saved.original
            {
                self.autosave.forget(id);
                self.autosave.loaded(&meta, version);
            }
        }
    }

    /// Where note `file` is on disk.
    pub fn path(&self, file: &FileId) -> Option<std::path::PathBuf> {
        self.store.path(file).ok()
    }

    /// The notes folder: links in notes resolve from here.
    pub fn root(&self) -> &std::path::Path {
        self.store.root()
    }

    /// The note whose file is at `path` (compared after resolving links).
    pub fn file_at(&self, path: &std::path::Path) -> Option<FileId> {
        let want = path.canonicalize().ok()?;
        self.files.keys().find_map(|id| {
            let p = self.store.path(id).ok()?.canonicalize().ok()?;
            (p == want).then(|| id.clone())
        })
    }

    /// Saves `bytes` as `name` in note `file`'s assets folder (see [`Store::add_asset`]).
    pub fn add_asset(
        &self,
        file: &FileId,
        name: &str,
        bytes: &[u8],
    ) -> Result<mm_store::AssetRef, Error> {
        self.store.add_asset(file, name, bytes)
    }

    /// Makes a file for a note typed in the window, named after `title`, holding `text`, in
    /// `folder` (`None`: the top of the notes folder). Fails if the folder isn't there any more.
    pub fn create_in(
        &mut self,
        folder: Option<&str>,
        title: &str,
        text: &str,
    ) -> Result<FileId, Error> {
        #[cfg(test)]
        if self.refuse_hand_offs {
            return Err(Error::InvalidName(title.to_owned()));
        }
        // Made and recorded in one step, so an error here means no file: a retry can't leave a
        // second copy ("Packing list 2").
        let (meta, version) = self.store.create_in(folder, title, text)?;
        self.autosave.loaded(&meta, version);
        self.index.upsert(&meta.id, title, text);
        self.files.insert(
            meta.id.clone(),
            File {
                saved: Saved {
                    original: text.to_owned(),
                    base: text.to_owned(),
                },
                dirty: None,
                queued: None,
                title: title.to_owned(),
                follows_title: true,
                named_for: title.to_owned(),
            },
        );
        Ok(meta.id)
    }

    /// The quick first part of making a copy of note `file` (see [`Store::duplicate`] and
    /// [`Store::plan_duplicate`]): run the plan's [`mm_store::AssetCopy`], on any thread, then
    /// call [`Library::finish_duplicate`]. Refuses while typing in the note is still waiting to
    /// be written, so the copy is never behind the window: flush first.
    pub fn plan_duplicate(&self, file: &FileId) -> Result<DuplicatePlan, Error> {
        if self.is_pending(file) {
            return Err(Error::Conflict(file.clone()));
        }
        self.store.plan_duplicate(file)
    }

    /// The quick last part of making a copy: makes it and tracks it, returning the copy and its
    /// text. `copied` is what the plan's [`mm_store::AssetCopy::run`] returned. Call
    /// [`Library::track`] for the copy once the window has its editor.
    pub fn finish_duplicate(
        &mut self,
        plan: DuplicatePlan,
        copied: Result<(), Error>,
    ) -> Result<(FileId, String), Error> {
        let meta = self.store.finish_duplicate(plan, copied)?;
        let (text, version) = self.store.read_versioned(&meta.id)?;
        self.autosave.loaded(&meta, version);
        self.index.upsert(&meta.id, &meta.title, &text);
        self.files.insert(
            meta.id.clone(),
            File {
                // `base` comes with `track`, as for a note read when the folder opened.
                saved: Saved {
                    original: text.clone(),
                    base: String::new(),
                },
                dirty: None,
                queued: None,
                title: meta.title.clone(),
                follows_title: false,
                named_for: String::new(),
            },
        );
        Ok((meta.id, text))
    }

    /// Whether typing in `file` is still waiting to be written.
    pub fn is_pending(&self, file: &FileId) -> bool {
        self.autosave.is_pending(file)
            || self
                .files
                .get(file)
                .is_some_and(|f| f.dirty.is_some() || f.queued.is_some())
    }

    /// Moves note `file` to Recently Deleted (see [`Store::delete`]). Refuses while typing in it
    /// is still waiting to be written, so the copy in the trash is never behind the window:
    /// flush first.
    pub fn delete(&mut self, file: &FileId) -> Result<(), Error> {
        if self.is_pending(file) {
            return Err(Error::Conflict(file.clone()));
        }
        self.store.delete(file)?;
        self.files.remove(file);
        self.index.remove(file);
        self.autosave.forget(file);
        Ok(())
    }

    /// The notes in Recently Deleted, most recently deleted first.
    pub fn trashed(&self) -> Result<Vec<Trashed>, Error> {
        self.store.trashed()
    }

    /// A note in Recently Deleted, to show without putting it back.
    pub fn read_trashed(&self, key: &TrashKey) -> Result<String, Error> {
        self.store.read_trashed(key)
    }

    /// Puts a deleted note back (see [`Store::restore`]) and reads it. Returns its file, its
    /// text, and how it was renamed if its name was taken: apply [`Renamed::link_edits`] to its
    /// editor as an undoable edit, as after a rename, then [`Library::track`] it.
    pub fn restore(&mut self, key: &TrashKey) -> Result<(FileId, String, Renamed), Error> {
        let renamed = self.store.restore(key)?;
        let meta = renamed.meta.clone();
        let (text, version) = self.store.read_versioned(&meta.id)?;
        self.autosave.loaded(&meta, version);
        self.index.upsert(&meta.id, &meta.title, &text);
        self.files.insert(
            meta.id.clone(),
            File {
                saved: Saved::new(text.clone(), self.canonical),
                dirty: None,
                queued: None,
                title: meta.title.clone(),
                follows_title: false,
                named_for: meta.title.clone(),
            },
        );
        Ok((meta.id, text, renamed))
    }

    /// Deletes a note in Recently Deleted for good. The window asks first.
    pub fn purge(&mut self, key: &TrashKey) -> Result<(), Error> {
        self.store.purge(key)
    }

    /// When autosave next wants to write.
    pub fn next_due(&self) -> Option<Instant> {
        match (self.autosave.next_due(), self.retry_hand_off) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Writes the notes whose save is due, or every pending note with `flush` (switching notes,
    /// quitting). Only a flush renames files whose note's first line changed: a file is renamed
    /// once when you leave the note, not after every pause in typing a title.
    pub fn save(&mut self, now: Instant, flush: bool) -> Outcome {
        if !flush && self.autosave.next_due().is_none_or(|due| due > now) {
            return Outcome::default();
        }
        self.merge_dirty();
        let report = if flush {
            self.autosave.flush(&mut self.store, now)
        } else {
            self.autosave.save_due(&mut self.store, now)
        };
        let mut out = Outcome::default();
        for id in report.saved {
            if let Some(f) = self.files.get_mut(&id)
                && let Some((text, edited)) = f.queued.take()
            {
                f.saved = Saved {
                    original: text,
                    base: edited,
                };
            }
            out.saved.push(id);
        }
        for c in report.conflicted {
            let gone = !matches!(c.reason, Error::Conflict(_));
            let title = self.title(&c.id);
            let copy_text = match self.store.read_versioned(&c.copy.id) {
                Ok((text, version)) => {
                    self.autosave.loaded(&c.copy, version);
                    text
                }
                Err(_) => String::new(),
            };
            self.files.insert(
                c.copy.id.clone(),
                File {
                    saved: Saved::new(copy_text.clone(), self.canonical),
                    dirty: None,
                    queued: None,
                    title: c.copy.title.clone(),
                    follows_title: false,
                    named_for: c.copy.title.clone(),
                },
            );
            self.index.upsert(&c.copy.id, &c.copy.title, &copy_text);
            let reload = if gone {
                self.files.remove(&c.id);
                self.index.remove(&c.id);
                self.autosave.forget(&c.id);
                None
            } else {
                self.reload(&c.id)
            };
            out.conflicted.push(Conflict {
                file: c.id,
                title,
                gone,
                reload,
                copy: c.copy.id,
                copy_text,
            });
        }
        for (id, e) in report.failed {
            out.failed.push((id, e.to_string()));
        }
        if flush {
            // Notes whose title changed and whose text is on disk now (none failed to save).
            let due: Vec<FileId> = self
                .files
                .iter()
                .filter(|(id, f)| {
                    f.title != f.named_for
                        && f.dirty.is_none()
                        && f.queued.is_none()
                        && !out.failed.iter().any(|(failed, _)| failed == *id)
                        // Its file now holds the outside version; the typing is in the copy.
                        && !out.conflicted.iter().any(|c| c.file == **id)
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in due {
                if let Some(r) = self.follow_title(&id) {
                    out.renamed.push((id, r));
                }
            }
        }
        out
    }

    /// What changed in the folder since it was read, by another Mac on a folder in iCloud Drive,
    /// by iCloud downloading a note, or by hand: new notes (read and tracked as
    /// [`Library::open`] does), notes whose file now holds other text, and notes whose file is
    /// gone (deleted or renamed away). A note with typing waiting to be saved is never reported
    /// changed or gone: its save keeps the typing, in a "(conflicted copy)" if it has to. Notes
    /// that can't be read are left out and named in the problems, as at open.
    pub fn pick_up(&mut self) -> Result<PickedUp, Error> {
        self.store.refresh()?;
        let mut out = PickedUp::default();
        let known: Vec<FileId> = self.files.keys().cloned().collect();
        for file in known {
            if self.is_pending(&file) {
                continue;
            }
            match self.store.meta(&file) {
                Err(Error::NotFound(_)) => {
                    self.files.remove(&file);
                    self.index.remove(&file);
                    self.autosave.forget(&file);
                    out.gone.push(file);
                }
                Err(_) => {}
                Ok(meta) => {
                    out.pins.push((file.clone(), self.store.is_pinned(&file)));
                    if let Some(text) = self.reload_if_changed(&file) {
                        out.changed.push((file, text));
                    } else if let Some(f) = self.files.get(&file) {
                        // Renamed elsewhere: search follows the new name.
                        self.index.upsert(&file, &meta.title, &f.saved.original);
                    }
                }
            }
        }
        for meta in self.store.notes() {
            if self.files.contains_key(&meta.id) {
                continue;
            }
            match self.store.read_versioned(&meta.id) {
                Ok((text, version)) => {
                    self.autosave.loaded(&meta, version);
                    self.index.upsert(&meta.id, &meta.title, &text);
                    self.files.insert(
                        meta.id.clone(),
                        File {
                            saved: Saved {
                                original: text.clone(),
                                base: String::new(),
                            },
                            dirty: None,
                            queued: None,
                            title: meta.title.clone(),
                            follows_title: false,
                            named_for: String::new(),
                        },
                    );
                    let pinned = self.store.pinned().iter().position(|p| *p == meta.id);
                    out.added.push(Loaded {
                        file: meta.id,
                        text,
                        modified: meta.modified,
                        pinned,
                        folder: meta.folder,
                    });
                }
                Err(e) => out.problems.push(format!("{}: {e}", meta.title)),
            }
        }
        Ok(out)
    }

    /// The text of note `file`'s file as last read or written here: what's typed in the window is
    /// typed over it.
    pub fn file_text(&self, file: &FileId) -> Option<&str> {
        self.files.get(file).map(|f| f.saved.original.as_str())
    }

    /// What to keep with a copy of what's typed over note `file`, so the copy can go back in it.
    pub fn kept_of(&self, file: &FileId) -> Option<mm_store::KeptOf> {
        self.autosave.kept_of(file)
    }

    /// Whether note `file` waits on iCloud to download it.
    pub fn is_downloading(&self, file: &FileId) -> bool {
        self.store.is_downloading(file)
    }

    /// Whether `file` is a note of this folder, also one that couldn't be read or that iCloud
    /// hasn't downloaded yet.
    pub fn knows(&self, file: &FileId) -> bool {
        self.store.meta(file).is_ok()
    }

    /// The note here that a note titled `title` holding `text` would be in `folder`, if one is
    /// already (same file name and text).
    pub fn find_same(&mut self, folder: Option<&str>, title: &str, text: &str) -> Option<FileId> {
        self.store.find_same(folder, title, text)
    }

    /// Whether anything in the folder waits on iCloud to download it (a note or the id
    /// registry).
    pub fn waits_on_icloud(&self) -> bool {
        self.store.waits_on_icloud()
    }

    /// How many notes are in iCloud Drive but not downloaded to this Mac yet.
    pub fn not_downloaded(&self) -> usize {
        self.store.not_downloaded()
    }

    /// Copies every note (with its assets and history) into the notes folder at `target`,
    /// creating it if needed. Nothing here changes; nothing there is overwritten. A setup guide
    /// nobody changed stays behind when the folder is already in use, so a second Mac doesn't
    /// bring another one, or one that was deleted there.
    pub fn copy_into(&mut self, target: &Path) -> Result<mm_store::Copied, Error> {
        let opened = Store::was_opened(target);
        let mut to = Store::open(target)?;
        let in_use = opened || !to.notes().is_empty() || to.not_downloaded() > 0;
        to.copy_in_except(&mut self.store, |file| {
            in_use && crate::guide::is_guide(file)
        })
    }

    /// The note's file as it is now, if it changed outside mindmirror since it was read or
    /// written and nothing typed is waiting to be saved. The library takes it as the note's text.
    pub fn reload_if_changed(&mut self, file: &FileId) -> Option<String> {
        if self.autosave.is_pending(file) {
            return None;
        }
        let (text, _) = self.store.read_versioned(file).ok()?;
        let f = self.files.get(file)?;
        if text == f.saved.original {
            return None;
        }
        self.reload(file)
    }

    fn reload(&mut self, file: &FileId) -> Option<String> {
        let meta = self.store.meta(file).ok()?;
        let (text, version) = self.store.read_versioned(file).ok()?;
        self.autosave.loaded(&meta, version);
        let canonical = self.canonical;
        if let Some(f) = self.files.get_mut(file) {
            f.saved = Saved::new(text.clone(), canonical);
            f.dirty = None;
            f.queued = None;
            // The typed title went with the typing; the next hand-off brings the shown one.
            f.title = f.named_for.clone();
        }
        self.index.upsert(file, &meta.title, &text);
        Some(text)
    }

    /// The notes matching `query`, best first. `None` for an empty query. Typing is indexed when
    /// it's saved, half a second after it pauses.
    pub fn search(&self, query: &str) -> Option<Vec<FileId>> {
        if query.trim().is_empty() {
            return None;
        }
        Some(self.index.search(query).into_iter().map(|h| h.id).collect())
    }

    /// The note's history log, `.mindmirror/history/<id>.jsonl`. Only [`crate::history`] writes
    /// it, and never the note's own file.
    pub fn history(&self, file: &FileId) -> Result<History, Error> {
        self.store.history(file)
    }

    /// Pins the note to the top of the list, or unpins it. Kept in the folder's registry, so
    /// the note's file isn't touched.
    pub fn set_pinned(&mut self, file: &FileId, pinned: bool) -> Result<bool, Error> {
        self.store.set_pinned(file, pinned)
    }

    /// The folders of notes in the notes folder, sorted by name.
    pub fn folders(&self) -> Result<Vec<String>, Error> {
        self.store.folders()
    }

    /// Makes a folder of notes (see [`Store::create_folder`]) and returns its name.
    pub fn create_folder(&mut self, name: &str) -> Result<String, Error> {
        self.store.create_folder(name)
    }

    /// Renames a folder of notes (see [`Store::rename_folder`]) and returns its new name.
    pub fn rename_folder(&mut self, old: &str, new: &str) -> Result<String, Error> {
        self.store.rename_folder(old, new)
    }

    /// Folders renamed outside mindmirror, followed by the registry (see
    /// [`Store::adopt_folder_renames`]), with the folder list read for them (see
    /// [`Store::scan_folders`]).
    pub fn scan_folders(&mut self) -> Result<FolderScan, Error> {
        self.store.scan_folders()
    }

    /// Folder renames whose links in other notes may still need following (see
    /// [`Store::links_to_follow`]).
    pub fn links_to_follow(&self) -> Vec<(String, String)> {
        self.store.links_to_follow()
    }

    /// The links for that rename are written (see [`Store::links_followed`]).
    pub fn links_followed(&self, from: &str, to: &str) -> Result<(), Error> {
        self.store.links_followed(from, to)
    }

    /// Removes a folder of notes with nothing left in it (see [`Store::remove_folder`]).
    pub fn remove_folder(&mut self, name: &str) -> Result<bool, Error> {
        self.store.remove_folder(name)
    }

    /// Moves note `file` into `folder` (`None`: the top), with its assets folder (see
    /// [`Store::move_to`]). Refuses while typing in it is still waiting to be written, as a
    /// delete does: flush first.
    pub fn move_to(&mut self, file: &FileId, folder: Option<&str>) -> Result<Moved, Error> {
        if self.is_pending(file) {
            return Err(Error::Conflict(file.clone()));
        }
        let moved = self.store.move_to(file, folder)?;
        let title = moved.renamed.meta.title.clone();
        if let Some(f) = self.files.get_mut(file)
            && moved.renamed.old_title != title
        {
            // Renamed for a clash: it's named after its first line no more than a rename by
            // hand would leave it.
            f.follows_title = named_after(&title, &f.title);
            f.named_for = f.title.clone();
        }
        Ok(moved)
    }

    /// When note `file`'s file was last changed, if the system says.
    pub fn modified(&self, file: &FileId) -> Option<std::time::SystemTime> {
        self.store.meta(file).ok().and_then(|m| m.modified)
    }

    /// The note's title as the window last showed it, for messages.
    pub fn title(&self, file: &FileId) -> String {
        self.files
            .get(file)
            .map(|f| f.title.clone())
            .unwrap_or_default()
    }

    /// Renames the note's file to its first line when it changed, if the file follows it.
    fn follow_title(&mut self, file: &FileId) -> Option<Renamed> {
        let f = self.files.get(file)?;
        if !f.follows_title || f.title == f.named_for || f.title.trim().is_empty() {
            return None;
        }
        let title = f.title.clone();
        let mut renamed = None;
        for n in 1..=RENAME_TRIES {
            let want = if n == 1 {
                title.clone()
            } else {
                format!("{title} {n}")
            };
            match self.store.rename(file, &want) {
                Ok(r) => {
                    renamed = Some(r);
                    break;
                }
                Err(Error::AlreadyExists(_)) => continue,
                // A title that can't be a file name, or a file error: keep the old name.
                Err(_) => break,
            }
        }
        if let Some(f) = self.files.get_mut(file) {
            f.named_for = title;
        }
        renamed.filter(|r| r.old_title != r.meta.title)
    }
}

/// Whether a file called `file_title` is named after a note whose first line is `title`: the
/// same, or the same with " 2", " 3", ... added for a clash.
fn named_after(file_title: &str, title: &str) -> bool {
    if file_title == title {
        return true;
    }
    file_title
        .strip_prefix(title)
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_after_its_first_line_with_or_without_a_number() {
        assert!(named_after("Plans", "Plans"));
        assert!(named_after("Plans 2", "Plans"));
        assert!(!named_after("Plans 2b", "Plans"));
        assert!(!named_after("2026-12-22", "Meeting notes"));
        assert!(!named_after("Plans", "Plans for the weekend"));
    }
}
