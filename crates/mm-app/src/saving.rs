//! Opening the notes folder and keeping it and the window in step: edits queued and written,
//! changes made on disk taken in, and the files a note's attachments live in.

use std::path::PathBuf;
use std::time::Instant;

use crate::canonical;
use crate::editor::attach::{Attach, NoFiles, NoteFiles};
use crate::folders;
use crate::library::{Library, Outcome};
use crate::notes::{Note, NoteId, Notes};
use crate::state::{Disk, State};

impl State {
    /// Before another note opens: queue the open note's edits and write everything pending.
    pub(super) fn leave_note(&mut self) {
        let now = Instant::now();
        self.flush_cards(now);
        self.sync(now);
        self.save(now, true);
    }

    /// Opens the notes folder if it's waiting. Headless runs (snapshots) only open one named by
    /// `$MINDMIRROR_NOTES`, so they never create `~/mindmirror`.
    pub(super) fn open_disk(&mut self) -> bool {
        let Disk::Closed { root, named } = &self.disk else {
            return false;
        };
        if rune::is_headless() && !named {
            self.disk = Disk::Off;
            self.prefs.root = None;
            return false;
        }
        let root = root.clone();
        // A notes folder in iCloud Drive that isn't on this Mac (signed out, iCloud Drive off):
        // never make an empty one in its place, which would sync over the real one later.
        if let Some(home) = &self.prefs.home
            && mm_icloud::in_drive(&root, home)
            && !root.is_dir()
        {
            self.no_disk(
                "Your notes folder is in iCloud Drive, which isn't on this Mac right now. Sign in \
                 to iCloud with iCloud Drive on, then press Sync with iCloud in Settings (⌘,). \
                 Notes aren't being saved.",
            );
            return true;
        }
        let new_folder = !mm_store::Store::was_opened(&root);
        match Library::open(&root, canonical, self.prefs.registry_cache(&root)) {
            Ok((mut lib, loaded, problems)) => {
                self.notes =
                    Notes::from_files(loaded.iter().map(|l| (Some(l.file.clone()), &*l.text)));
                // Headless renders (scenes) date every note at the scene clock's time, so their
                // pictures don't depend on when the files were written.
                let clock = self.clock();
                let restamp = self.clock.is_none() && clock.is_fixed();
                for (n, l) in self.notes.iter_mut().zip(&loaded) {
                    n.edited = if restamp {
                        Some(clock.wall())
                    } else {
                        l.modified
                    };
                    n.pinned = l.pinned.is_some();
                    n.folder = l.folder.clone();
                }
                let ranks: std::collections::HashMap<NoteId, usize> = self
                    .notes
                    .iter()
                    .zip(&loaded)
                    .filter_map(|(n, l)| l.pinned.map(|r| (n.id, r)))
                    .collect();
                self.notes.pinned_first(|id| ranks.get(&id).copied());
                for n in self.notes.iter() {
                    if let Some(file) = &n.file {
                        lib.track(file, n.markdown(), &n.title());
                    }
                }
                self.disk = Disk::Open(Box::new(lib));
                self.follow_pending_renames();
                self.refresh_folders();
                if let folders::View::In(f) = &self.folders.view
                    && !self.folders.names.contains(f)
                {
                    self.folders.view = folders::View::All;
                }
                self.fit_view();
                // Notes typed earlier while no folder could open come in now.
                let recovered = self.recover_unsaved();
                if std::mem::take(&mut self.first_launch) && new_folder {
                    self.focus_note |= self.add_guide(&problems);
                }
                self.reopen_note();
                self.refresh_trash_count();
                if !problems.is_empty() {
                    let n = problems.len();
                    for p in &problems {
                        eprintln!("mindmirror: can't read {p}");
                    }
                    let mut msg = format!(
                        "{n} {} in the folder couldn't be read, so {} left out.",
                        if n == 1 { "note" } else { "notes" },
                        if n == 1 { "it's" } else { "they're" }
                    );
                    if let Some(also) = recovered {
                        msg = format!("{msg} {also}");
                    }
                    self.say(msg, false);
                }
            }
            Err(mm_store::Error::NotDownloaded(_)) => {
                // Its id registry is still in iCloud: opening now would give every note a new
                // id. Ask macOS for it and wait.
                let _ = mm_icloud::download(&root);
                self.no_disk(
                    "Your notes are still downloading from iCloud. Once they're here, press Sync \
                     with iCloud in Settings (⌘,). Notes aren't being saved.",
                );
            }
            Err(e) => self.no_disk(format!(
                "Can't open the notes folder {}: {e}. Notes aren't being saved.",
                root.display()
            )),
        }
        true
    }

    /// The notes folder can't be opened: notes stay in memory, the agent link still follows
    /// the settings, and the status line says `why`.
    fn no_disk(&mut self, why: impl Into<String>) {
        self.disk = Disk::Off;
        self.prefs.root = None;
        self.apply_agent();
        self.say(why, false);
    }

    /// Notes an edit to the open note, if there was one.
    pub(super) fn sync(&mut self, now: Instant) -> bool {
        self.asks.after_edit(&mut self.notes.open_mut().editor);
        let id = self.notes.open_id();
        self.sync_note(id, now)
    }

    /// Notes an edit to note `id`: autosave starts its wait, and a note without a file gets one.
    /// The Markdown to save is worked out when the save is due ([`State::save`]).
    pub(super) fn sync_note(&mut self, id: NoteId, now: Instant) -> bool {
        let Some(note) = self.notes.get_mut(id) else {
            return false;
        };
        if !note.touch(now) {
            return false;
        }
        self.unsaved_behind |= matches!(self.disk, Disk::Off) || self.waiting_to_save.contains(&id);
        self.updates.typed(now);
        let Disk::Open(lib) = &mut self.disk else {
            // In memory: keep the Markdown current for search.
            if let Some((md, _)) = note.markdown_now() {
                note.handed_over(md);
            }
            return true;
        };
        let mut made = false;
        let mut pin_lost = None;
        let result = match note.file.clone() {
            Some(file) => lib.touched(&file, now),
            None => match note.markdown_now() {
                Some((md, _)) if !md.is_empty() => give_file(lib, note, md).map(|lost| {
                    pin_lost = lost;
                    made = true;
                }),
                _ => Ok(()),
            },
        };
        if made {
            self.date_edit(id);
        }
        if let Some(why) = pin_lost {
            self.say(why, false);
        }
        let Some(note) = self.notes.get_mut(id) else {
            return true;
        };
        let Disk::Open(lib) = &mut self.disk else {
            return true;
        };
        if let Err(e) = result {
            // A file that couldn't be made is tried again with the next hand-off, which
            // comes shortly, not only after the next keystroke.
            if note.file.is_none() {
                lib.hand_off_failed(now);
            }
            self.not_saved(vec![(id, e.to_string())], now, false);
        }
        true
    }

    /// Note `id`'s edit was handed over to be saved: it shows the time as its date and goes to
    /// the top, as the most recently edited note does in Notes. An edit that only pointed links
    /// at a renamed note ([`notes::Note::keep_place`]) keeps the note's date and place. Only
    /// notes on disk are dated.
    fn date_edit(&mut self, id: NoteId) {
        if !matches!(self.disk, Disk::Open(_)) {
            return;
        }
        let Some(note) = self.notes.get_mut(id) else {
            return;
        };
        if note.keep_place.take().as_deref() == Some(note.markdown()) {
            return;
        }
        let wall = self.clock().wall();
        self.notes.edited(id, wall);
    }

    /// Note `id`'s text just changed without the user editing it (its links follow a rename):
    /// saving that text keeps the note's date and place.
    pub(super) fn keep_place(&mut self, id: NoteId) {
        if let Some(n) = self.notes.get_mut(id) {
            n.keep_place = n.markdown_now().map(|(md, _)| md);
        }
    }

    /// When note `file`'s file was last changed, for its date: the file's modified time, or now
    /// if the system doesn't say. Headless renders use the scene clock's time.
    pub(super) fn file_time(&self, file: &mm_store::NoteId) -> std::time::SystemTime {
        let clock = self.clock();
        if self.clock.is_none() && clock.is_fixed() {
            return clock.wall();
        }
        match &self.disk {
            Disk::Open(lib) => lib.modified(file).unwrap_or_else(|| clock.wall()),
            _ => clock.wall(),
        }
    }

    /// Writes what's due (everything with `flush`) and shows what happened.
    pub(super) fn save(&mut self, now: Instant, flush: bool) -> bool {
        if matches!(self.disk, Disk::Off) {
            // No folder: keep what's typed where a quit or crash can't lose it.
            self.keep_unsaved(now, flush);
        }
        // A folder renamed in the Finder since the last look: followed first, so typing in one
        // of its notes is written to the note under its new name, not into a conflicted copy.
        if let Disk::Open(lib) = &self.disk
            && (flush || lib.wants_save(now))
            && !self.following_renames
        {
            self.following_renames = true;
            self.adopt_folder_renames();
            self.following_renames = false;
        }
        let (changed, renamed) = self.save_round(now, flush);
        if renamed {
            // The renames fixed links in the editors: write those now too, so quitting doesn't
            // leave a file pointing at an old name. One more round only, whatever it finds.
            self.sync(now);
            self.save_round(now, true);
        }
        self.keep_waiting(now, flush);
        changed
    }

    /// One round of [`State::save`]: hand-offs, writes and their results. Also says whether a
    /// flush renamed any file.
    fn save_round(&mut self, now: Instant, flush: bool) -> (bool, bool) {
        let Disk::Open(lib) = &mut self.disk else {
            return (false, false);
        };
        if !flush && !lib.wants_save(now) {
            return (false, false);
        }
        // Hand over the Markdown of every note typed in since the last save.
        lib.handing_off();
        let mut refused = Vec::new();
        let mut handed = Vec::new();
        let mut pins_lost = Vec::new();
        for note in self.notes.iter_mut() {
            let Some(file) = note.file.clone() else {
                // A new note whose file couldn't be made yet: try again.
                if let Some((md, _)) = note.markdown_now()
                    && !md.is_empty()
                {
                    match give_file(lib, note, md) {
                        Ok(lost) => {
                            pins_lost.extend(lost);
                            handed.push(note.id);
                        }
                        Err(e) => {
                            lib.hand_off_failed(now);
                            refused.push((note.id, e.to_string()));
                        }
                    }
                }
                continue;
            };
            if let Some((md, at)) = note.markdown_now() {
                let title = note.title();
                match lib.edited(&file, &md, &title, at) {
                    Ok(()) => {
                        note.handed_over(md);
                        handed.push(note.id);
                    }
                    // Still offered: a save shortly tries again, keystroke or not.
                    Err(e) => {
                        lib.hand_off_failed(now);
                        refused.push((note.id, e.to_string()));
                    }
                }
            }
        }
        if !lib.retrying_hand_off() {
            lib.handed_off();
        }
        let out = lib.save(now, flush);
        let changed = !(out.saved.is_empty() && out.conflicted.is_empty() && out.failed.is_empty());
        let renamed = flush && !out.renamed.is_empty();
        for id in handed {
            self.date_edit(id);
        }
        for why in pins_lost {
            self.say(why, false);
        }
        for (file, e) in &out.failed {
            refused.extend(self.notes.by_file(file).map(|id| (id, e.clone())));
        }
        self.saved_after_all();
        self.apply(out, now);
        self.not_saved(refused, now, true);
        (changed, renamed)
    }

    pub(super) fn apply(&mut self, out: Outcome, now: Instant) {
        if !out.saved.is_empty()
            && self.waiting_to_save.is_empty()
            && self.status.as_ref().is_some_and(|s| s.clears_on_save)
        {
            self.status = None;
        }
        for (file, renamed) in out.renamed {
            // Links to the note, or into its assets folder, from other notes (and itself) follow
            // its new file name, read from each note's own folder, each note as one undoable
            // change. Notes without such a link aren't touched.
            let new_name = renamed.meta.file_name.clone();
            let ext = std::path::Path::new(&new_name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("md");
            let old_name = format!("{}.{ext}", renamed.old_title);
            let at = renamed.meta.folder.as_deref();
            let (old, new) = (folders::place(at, &old_name), folders::place(at, &new_name));
            let linking: Vec<NoteId> = self
                .notes
                .iter_mut()
                .filter_map(|n| {
                    let f = n.folder.clone();
                    let map = |p: &str| folders::moved_place(p, &old, &new);
                    let changed =
                        folders::follow_places(&mut n.editor, f.as_deref(), f.as_deref(), map);
                    (changed > 0).then_some(n.id)
                })
                .collect();
            for id in linking {
                self.sync_note(id, now);
                self.keep_place(id);
            }
            let Some(id) = self.notes.by_file(&file) else {
                continue;
            };
            if let Some(note) = self.notes.get_mut(id) {
                let edits: Vec<_> = renamed
                    .link_edits(&note.editor.doc.text)
                    .into_iter()
                    .map(|e| (e.range, e.replacement))
                    .collect();
                let links = note.editor.replace_ranges(&edits);
                // Images and attachments are pills, so their links aren't in the editor's text.
                let media = note.editor.retarget_media(|md| {
                    let edits = renamed.link_edits(md);
                    (!edits.is_empty()).then(|| mm_store::apply_edits(md, &edits))
                });
                if links + media > 0 {
                    self.sync_note(id, now);
                    self.keep_place(id);
                }
            }
        }
        for c in out.conflicted {
            let Disk::Open(lib) = &self.disk else { break };
            let title = c.title.clone();
            let copy_title = lib.title(&c.copy);
            let open = self.notes.by_file(&c.file);
            let was_open = open == Some(self.notes.open_id());
            let copy = self.notes.insert_file(c.copy.clone(), &c.copy_text);
            let wall = self.clock().wall();
            self.notes.edited(copy, wall);
            if let Some(id) = open {
                if c.gone {
                    self.notes.remove(id);
                } else if let (Some(text), Some(note)) = (&c.reload, self.notes.get_mut(id)) {
                    note.replace(text);
                }
            }
            if let (Disk::Open(lib), Some(note)) = (&mut self.disk, self.notes.get_mut(copy)) {
                lib.track(&c.copy, note.markdown(), &note.title());
            }
            if let Some(id) = open
                && !c.gone
                && let (Disk::Open(lib), Some(note)) = (&mut self.disk, self.notes.get_mut(id))
            {
                lib.track(&c.file, note.markdown(), &note.title());
            }
            if was_open {
                // Keep showing what the user typed.
                self.notes.select(copy);
            }
            let why = if c.gone {
                "was moved or deleted outside mindmirror"
            } else {
                "changed outside mindmirror"
            };
            self.say(
                format!("“{title}” {why}, so your typing is saved in “{copy_title}”."),
                false,
            );
        }
    }

    /// The open note's file changed outside mindmirror and nothing typed is waiting: show the
    /// file as it is now.
    pub(super) fn reload_open_if_changed(&mut self) {
        let Disk::Open(lib) = &mut self.disk else {
            return;
        };
        let note = self.notes.open_mut();
        let Some(file) = note.file.clone() else {
            return;
        };
        if let Some(text) = lib.reload_if_changed(&file) {
            note.replace(&text);
            lib.track(&file, note.markdown(), &note.title());
        }
    }
}

/// What a paste, drop or chip click on the open note works with. A folder renamed in the Finder
/// since the last look is followed first, so a file added to the note goes into its folder under
/// the new name.
pub(super) fn attachments_of(s: &mut State) -> Attach<'_> {
    if !s.following_renames {
        s.following_renames = true;
        s.adopt_folder_renames();
        s.following_renames = false;
    }
    let note = s.notes.open_mut();
    let title = note.title();
    let files: Box<dyn NoteFiles + '_> = match &mut s.disk {
        Disk::Open(lib) => Box::new(OpenFiles {
            lib,
            file: &mut note.file,
            folder: &mut note.folder,
            title,
        }),
        _ => Box::new(NoFiles),
    };
    Attach {
        ed: &mut note.editor,
        att: &mut s.attachments,
        files,
        note: Some(note.id),
    }
}

/// The open note's files in the notes folder. A note without a file yet gets one, named after
/// its first line, when the first file is attached, so the file has an assets folder to go in.
struct OpenFiles<'a> {
    lib: &'a mut Library,
    file: &'a mut Option<mm_store::NoteId>,
    /// The note's folder of notes: its links are read from there.
    folder: &'a mut Option<String>,
    title: String,
}

impl NoteFiles for OpenFiles<'_> {
    fn folder(&self) -> Option<PathBuf> {
        Some(note_dir(self.lib, self.folder.as_deref()))
    }

    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<mm_store::AssetRef, String> {
        let file = match self.file.clone() {
            Some(f) => f,
            None => {
                let f = create_for(self.lib, self.folder, &self.title, "")
                    .map_err(|e| e.to_string())?;
                *self.file = Some(f.clone());
                f
            }
        };
        self.lib
            .add_asset(&file, name, bytes)
            .map_err(|e| e.to_string())
    }
}

/// The folder a note in `folder` (`None`: at the top) is in on disk: its links and images are
/// read from there.
pub(super) fn note_dir(lib: &Library, folder: Option<&str>) -> PathBuf {
    match folder {
        Some(f) => lib.root().join(f),
        None => lib.root().to_path_buf(),
    }
}

/// Makes the file of `note`, typed in the window and without one so far, and hands its Markdown
/// `md` over as saved. A note pinned before it had a file keeps its pin with the file; when the
/// pin can't be saved the file still stands, and what to tell the user comes back.
fn give_file(
    lib: &mut Library,
    note: &mut Note,
    md: String,
) -> Result<Option<String>, mm_store::Error> {
    let title = note.title();
    let file = create_for(lib, &mut note.folder, &title, &md)?;
    let mut pin_lost = None;
    // Pinned before it had a file: keep the pin with the file now.
    if note.pinned
        && let Err(e) = lib.set_pinned(&file, true)
    {
        pin_lost = Some(format!("“{title}” is saved, but its pin couldn't be: {e}"));
    }
    note.file = Some(file);
    note.handed_over(md);
    Ok(pin_lost)
}

/// Makes the file for a note typed in the window, in its `folder`. If that folder is gone
/// (removed outside mindmirror), the file goes at the top of the notes folder instead, so the
/// typing is never left without a file.
pub(super) fn create_for(
    lib: &mut Library,
    folder: &mut Option<String>,
    title: &str,
    md: &str,
) -> Result<mm_store::NoteId, mm_store::Error> {
    match lib.create_in(folder.as_deref(), title, md) {
        Err(mm_store::Error::NotFolder(_)) => {
            *folder = None;
            lib.create_in(None, title, md)
        }
        r => r,
    }
}
