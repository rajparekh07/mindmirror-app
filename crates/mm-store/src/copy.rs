//! Copying every note of one notes folder into another: [`Store::copy_in`]. mindmirror uses it
//! to move the notes into iCloud Drive, where another Mac may already have put its own.
//!
//! The rules:
//! - Nothing in the source folder is changed or removed. It stays as it was, as a backup.
//! - Nothing already in the target is overwritten. A note whose file is already there with the
//!   same bytes is skipped; one whose name is taken by something else comes in as "<title> 2"
//!   (links to its assets folder follow the new name).
//! - Each note comes with its assets folder and its history, and keeps its id when the target
//!   doesn't use it, so the copy's history is the same note's history.
//! - A note that can't be copied is named in [`Copied::failed`] and leaves nothing behind; the
//!   others still come in.
//! - Symlinks (in an assets folder, or a history file) are skipped, so a copy never reaches
//!   outside the folder.
//! - A note never shows up half written: its file is written whole under a hidden name first.
//!   Something that appears under a name while the copy runs (iCloud downloading another Mac's
//!   note) makes that name taken, and is never removed or written over.
//! - A note that's already there keeps this folder's history too: the lines it lacks are added.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::fsutil::{create_file, fold_name, is_real_dir, not_downloaded_error};
use crate::links::{apply_edits, asset_link_edits};
use crate::store::names::{join_rel, numbered, stem_of};
use crate::store::{ASSETS_SUFFIX, UNTITLED};
use crate::{Error, NoteId, Result, Store};

/// What [`Store::copy_in`] did.
#[derive(Debug, Default, PartialEq)]
pub struct Copied {
    /// Notes copied in, by their title in the target.
    pub copied: Vec<String>,
    /// Notes whose file was already in the target, byte for byte. Their history from the source
    /// is added to the target's.
    pub already: usize,
    /// Notes that came in under another name, because theirs was taken: (title, new title).
    pub renamed: Vec<(String, String)>,
    /// Notes that couldn't be copied, by title, with why.
    pub failed: Vec<(String, String)>,
}

/// How many " 2", " 3", ... a copy tries when the title is taken.
const TRIES: u32 = 1000;

impl Store {
    /// Copies every note of `from` into this folder, as the module docs say. Both folders are
    /// refreshed first, so notes added on disk since they were opened come too. A note in a
    /// folder of notes goes into the folder of that name here, made if needed. Fails only when a
    /// folder can't be listed or a registry can't be saved; problems with single notes are in
    /// the report.
    pub fn copy_in(&mut self, from: &mut Store) -> Result<Copied> {
        self.copy_in_except(from, |_| false)
    }

    /// [`Store::copy_in`], leaving out each note that isn't here already and whose file `skip`
    /// says yes to. Those aren't in the report.
    pub fn copy_in_except(
        &mut self,
        from: &mut Store,
        skip: impl Fn(&[u8]) -> bool,
    ) -> Result<Copied> {
        from.refresh()?;
        self.refresh()?;
        let mut taken: HashMap<Option<String>, HashSet<String>> = HashMap::new();
        let mut out = Copied::default();
        let mut notes = from.notes();
        notes.sort_by(|a, b| (&a.folder, &a.file_name).cmp(&(&b.folder, &b.file_name)));
        for meta in notes {
            let rel = join_rel(meta.folder.as_deref(), &meta.file_name);
            let bytes = match fs::read(&meta.path) {
                Ok(b) => b,
                Err(e) => {
                    out.failed.push((meta.title.clone(), e.to_string()));
                    continue;
                }
            };
            if let Some(here) = self.holding(&rel, &bytes) {
                // The same note is here already: keep both histories.
                match merge_history(&from.history_path(&meta.id), &self.history_path(&here)) {
                    Ok(()) => out.already += 1,
                    Err(e) => out.failed.push((meta.title.clone(), e.to_string())),
                }
                continue;
            }
            if skip(&bytes) {
                continue;
            }
            let folder = meta.folder.clone();
            let names = match taken.entry(folder.clone()) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    match self.target_dir(folder.as_deref()) {
                        Ok(dir) => e.insert(self.taken_names_in(&dir, &[])?),
                        Err(err) => {
                            out.failed.push((meta.title.clone(), err.to_string()));
                            continue;
                        }
                    }
                }
            };
            match self.copy_note(from, &meta.id, folder.as_deref(), &meta.title, bytes, names) {
                Ok(title) => {
                    if title != meta.title {
                        out.renamed.push((meta.title.clone(), title.clone()));
                    }
                    out.copied.push(title);
                }
                Err(e) => out.failed.push((meta.title.clone(), e.to_string())),
            }
        }
        Ok(out)
    }

    /// The folder here for notes in `folder` (the top for `None`), made if it isn't there yet.
    fn target_dir(&self, folder: Option<&str>) -> Result<PathBuf> {
        if let Some(f) = folder {
            match fs::create_dir(self.root.join(f)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.folder_dir(folder)
    }

    /// The note here that a note titled `title` holding `text` would be, in `folder` (`None`:
    /// at the top): same file name (ignoring case and normalization), or that name with " 2",
    /// " 3", ... added, and exactly that text. For writing notes in without doubling one that a try cut
    /// short already wrote, under its own name or the numbered one a taken name gave it.
    pub fn find_same(&mut self, folder: Option<&str>, title: &str, text: &str) -> Option<NoteId> {
        self.refresh().ok()?;
        let stem = crate::fsutil::clean_stem(title).unwrap_or_else(|| UNTITLED.to_owned());
        let want = fold_name(&stem);
        self.registry
            .notes
            .iter()
            .filter(|(_, rel)| rel.rsplit_once('/').map(|(f, _)| f) == folder)
            .filter(|(_, rel)| {
                let have = fold_name(stem_of(rel));
                have == want
                    || have
                        .strip_prefix(&want)
                        .and_then(|rest| rest.strip_prefix(' '))
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .find(|(_, rel)| fs::read(self.root.join(rel)).is_ok_and(|b| b == text.as_bytes()))
            .map(|(id, _)| id.clone())
    }

    /// The note here at the place `rel` (ignoring case and normalization) with exactly these
    /// bytes, if there is one.
    fn holding(&self, rel: &str, bytes: &[u8]) -> Option<NoteId> {
        let want = fold_name(rel);
        self.registry
            .notes
            .iter()
            .filter(|(_, n)| fold_name(n) == want)
            .find(|(_, n)| fs::read(self.root.join(n)).is_ok_and(|b| b == bytes))
            .map(|(id, _)| id.clone())
    }

    /// Copies one note in: its assets folder, then its file, then its history, then the
    /// registry. Returns the title it has here. On failure nothing it made is left. A name that
    /// turns out to be taken (something arrived from iCloud meanwhile) is added to `taken` and
    /// the next one is tried; nothing already here is ever removed or written over.
    fn copy_note(
        &mut self,
        from: &Store,
        src_id: &NoteId,
        folder: Option<&str>,
        title: &str,
        bytes: Vec<u8>,
        taken: &mut HashSet<String>,
    ) -> Result<String> {
        let src_dir = from.dir_of(folder);
        let dir = self.dir_of(folder);
        let src_assets = src_dir.join(format!("{title}{ASSETS_SUFFIX}"));
        let has_assets = is_real_dir(&src_assets);
        for n in 1..TRIES {
            let stem = numbered(title, n);
            if Self::stem_taken(taken, &stem) {
                continue;
            }
            let file_name = format!("{stem}.md");
            let assets_name = format!("{stem}{ASSETS_SUFFIX}");
            // Links into the assets folder follow a new name. A file that isn't UTF-8 is
            // copied as it is.
            let bytes = match (n, std::str::from_utf8(&bytes)) {
                (1, _) | (_, Err(_)) => bytes.clone(),
                (_, Ok(text)) => {
                    apply_edits(text, &asset_link_edits(text, title, &stem)).into_bytes()
                }
            };
            let assets = dir.join(&assets_name);
            if has_assets {
                match fs::create_dir(&assets) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        taken.insert(fold_name(&assets_name));
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                }
                // Only now is the folder ours to remove.
                if let Err(e) = copy_tree(&src_assets, &assets) {
                    let _ = fs::remove_dir_all(&assets);
                    return Err(e.into());
                }
            }
            let path = dir.join(&file_name);
            if let Err(e) = create_whole(&path, &bytes) {
                if has_assets {
                    let _ = fs::remove_dir_all(&assets);
                }
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    taken.insert(fold_name(&file_name));
                    continue;
                }
                return Err(e.into());
            }
            let undo = |history: Option<&Path>| {
                let _ = fs::remove_file(&path);
                if has_assets {
                    let _ = fs::remove_dir_all(&assets);
                }
                if let Some(h) = history {
                    let _ = fs::remove_file(h);
                }
            };
            // The note's id comes along unless it's in use here. Its history is created new, so
            // a log that appears meanwhile is never written over: then another id is tried.
            let src_history = from.history_path(src_id);
            let copy_history = fs::symlink_metadata(&src_history).is_ok_and(|m| m.is_file());
            let mut chosen = None;
            for attempt in 0..8 {
                let id = if attempt == 0
                    && !self.registry.notes.contains_key(src_id)
                    && fs::symlink_metadata(self.history_path(src_id)).is_err()
                    && !crate::fsutil::not_downloaded(&self.history_path(src_id))
                {
                    src_id.clone()
                } else {
                    self.new_id()
                };
                if !copy_history {
                    chosen = Some(id);
                    break;
                }
                match copy_new(&src_history, &self.history_path(&id)) {
                    Ok(()) => {
                        chosen = Some(id);
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => {
                        undo(None);
                        return Err(e.into());
                    }
                }
            }
            let Some(id) = chosen else {
                undo(None);
                return Err(Error::AlreadyExists(format!("{title} history")));
            };
            let history = copy_history.then(|| self.history_path(&id));
            let rel = join_rel(folder, &file_name);
            self.registry.notes.insert(id.clone(), rel);
            if let Err(e) = self.save_registry() {
                self.registry.notes.remove(&id);
                undo(history.as_deref());
                return Err(e);
            }
            taken.insert(fold_name(&file_name));
            if has_assets {
                taken.insert(fold_name(&assets_name));
            }
            return Ok(stem);
        }
        Err(Error::AlreadyExists(title.to_owned()))
    }
}

/// Makes `path` (which must not exist) holding `bytes`, so it never shows half written: the
/// bytes go to a hidden temp file, which is then linked in under its name, failing with
/// `AlreadyExists` rather than replacing anything. Where links can't be made, the file is
/// created new and written in place.
fn create_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("note");
    let tmp = dir.join(format!(".{name}.{}.mmtmp", NoteId::generate()));
    let written = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let linked = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => create_file(path, bytes),
    }
}

/// Copies the regular file `from` to `to`, which must not exist yet.
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut src = fs::File::open(from)?;
    let mut dst = OpenOptions::new().write(true).create_new(true).open(to)?;
    let result = std::io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all());
    if result.is_err() {
        drop(dst);
        let _ = fs::remove_file(to);
    }
    result
}

/// Adds the lines of the history `from` that `to` doesn't have yet to the end of `to`. A history
/// still in iCloud isn't touched.
fn merge_history(from: &Path, to: &Path) -> Result<()> {
    if !fs::symlink_metadata(from).is_ok_and(|m| m.is_file()) {
        return Ok(());
    }
    // Never through a link: only a log that's a plain file, or none yet.
    if fs::symlink_metadata(to).is_ok_and(|m| !m.is_file()) {
        return Ok(());
    }
    if crate::fsutil::not_downloaded(to) {
        return Err(not_downloaded_error(to));
    }
    let theirs = fs::read(from)?;
    let ours = match fs::read(to) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let have: HashSet<&[u8]> = ours.split(|b| *b == b'\n').collect();
    let mut add = Vec::new();
    for line in theirs.split(|b| *b == b'\n') {
        if !line.iter().all(u8::is_ascii_whitespace) && !have.contains(line) {
            add.extend_from_slice(line);
            add.push(b'\n');
        }
    }
    if add.is_empty() {
        return Ok(());
    }
    if !ours.is_empty() && !ours.ends_with(b"\n") {
        add.insert(0, b'\n');
    }
    let mut f = OpenOptions::new().create(true).append(true).open(to)?;
    f.write_all(&add)?;
    f.sync_all()?;
    Ok(())
}

/// Copies the folder `from` into `to`, which this call created: folders and regular files only.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            copy_new(&entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, registry_file};
    use crate::{History, HistoryEvent};

    fn store(dir: &TempDir) -> Store {
        Store::open(dir.path()).unwrap()
    }

    #[test]
    fn every_note_comes_with_its_assets_and_history_and_keeps_its_id() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        let note = from
            .create("Trip", "Trip\n\n![](Trip.assets/map.png)\n")
            .unwrap();
        from.add_asset(&note.id, "map.png", b"png").unwrap();
        from.history(&note.id)
            .unwrap()
            .append(&HistoryEvent::new("ask", serde_json::json!({"q": "where"})))
            .unwrap();
        from.create("Groceries", "Groceries\n\nmilk\n").unwrap();

        let mut to = store(&b);
        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.copied, ["Groceries", "Trip"]);
        assert!(report.failed.is_empty() && report.renamed.is_empty());
        let copied = to.list().unwrap();
        let trip = copied.iter().find(|m| m.title == "Trip").unwrap();
        assert_eq!(trip.id, note.id, "the id comes along");
        assert_eq!(
            to.read(&trip.id).unwrap(),
            "Trip\n\n![](Trip.assets/map.png)\n"
        );
        assert_eq!(
            fs::read(b.path().join("Trip.assets/map.png")).unwrap(),
            b"png"
        );
        let events = History::new(to.history_path(&trip.id)).read().unwrap();
        assert_eq!(events.events.len(), 1);
        // The source is as it was.
        assert_eq!(from.list().unwrap().len(), 2);
        assert!(a.path().join("Trip.assets/map.png").is_file());
    }

    #[test]
    fn a_note_the_caller_leaves_out_doesnt_come() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        from.create("Both", "guide\n").unwrap();
        from.create("Guide", "guide\n").unwrap();
        from.create("Trip", "Trip\n").unwrap();
        let mut to = store(&b);
        to.create("Both", "guide\n").unwrap();
        let report = to
            .copy_in_except(&mut from, |file| file == b"guide\n")
            .unwrap();
        assert_eq!(report.copied, ["Trip"]);
        assert_eq!(report.already, 1, "one that's here already still counts");
        assert!(!b.path().join("Guide.md").exists());
        assert!(a.path().join("Guide.md").is_file());
    }

    #[test]
    fn notes_already_there_are_skipped_and_taken_names_get_a_number() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        from.create("Same", "Same\n\nboth Macs\n").unwrap();
        let other = from
            .create("Trip", "Trip\n\n![](Trip.assets/x.png)\n")
            .unwrap();
        from.add_asset(&other.id, "x.png", b"x").unwrap();
        let mut to = store(&b);
        to.create("Same", "Same\n\nboth Macs\n").unwrap();
        to.create("Trip", "Trip\n\nthe other Mac's trip\n").unwrap();

        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.already, 1);
        assert_eq!(report.renamed, [("Trip".to_owned(), "Trip 2".to_owned())]);
        // Nothing in the target was overwritten.
        assert_eq!(
            fs::read_to_string(b.path().join("Trip.md")).unwrap(),
            "Trip\n\nthe other Mac's trip\n"
        );
        assert_eq!(
            fs::read_to_string(b.path().join("Trip 2.md")).unwrap(),
            "Trip\n\n![](Trip%202.assets/x.png)\n",
            "the link follows the new assets folder"
        );
        assert!(b.path().join("Trip 2.assets/x.png").is_file());
        assert_eq!(to.list().unwrap().len(), 3);
        // A second copy finds everything there.
        let again = to.copy_in(&mut from).unwrap();
        assert_eq!(again.already, 1, "Same is there");
        assert_eq!(
            again.copied,
            ["Trip 3"],
            "Trip 2 isn't named Trip, so Trip comes again"
        );
    }

    #[test]
    fn an_id_the_target_uses_is_replaced() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        let note = from.create("One", "One\n").unwrap();
        let mut to = store(&b);
        to.copy_in(&mut from).unwrap();
        fs::rename(b.path().join("One.md"), b.path().join("Renamed.md")).unwrap();
        to.refresh().unwrap();
        fs::write(a.path().join("One.md"), "One\n\nchanged\n").unwrap();
        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.copied, ["One"]);
        let ids: Vec<NoteId> = to.list().unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&note.id));
    }

    #[test]
    fn a_note_dropped_in_after_the_folder_opened_comes_too() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        from.create("Known", "Known\n").unwrap();
        // Added by the Finder, another editor or an agent, after the store read the folder.
        fs::write(a.path().join("Dropped.md"), "Dropped\n").unwrap();
        let mut to = store(&b);
        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.copied, ["Dropped", "Known"]);
        assert!(b.path().join("Dropped.md").is_file());
    }

    #[test]
    fn something_already_in_the_target_is_never_removed() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        let note = from.create("Trip", "Trip\n").unwrap();
        from.add_asset(&note.id, "x.png", b"x").unwrap();
        let mut to = store(&b);
        // Another Mac's images folder arrived before its note did.
        fs::create_dir(b.path().join("Trip.assets")).unwrap();
        fs::write(b.path().join("Trip.assets/theirs.png"), "theirs").unwrap();
        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.renamed, [("Trip".to_owned(), "Trip 2".to_owned())]);
        assert_eq!(
            fs::read_to_string(b.path().join("Trip.assets/theirs.png")).unwrap(),
            "theirs"
        );
        assert!(b.path().join("Trip 2.assets/x.png").is_file());
        // No temp files are left behind.
        let hidden: Vec<_> = fs::read_dir(b.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".mmtmp"))
            .collect();
        assert!(hidden.is_empty(), "{hidden:?}");
    }

    #[test]
    fn a_note_already_there_gets_this_folders_history_too() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        let mine = from.create("Same", "Same\n").unwrap();
        let mut to = store(&b);
        let theirs = to.create("Same", "Same\n").unwrap();
        let ev = |k: &str| HistoryEvent::new(k, serde_json::json!({}));
        let shared = ev("ask");
        from.history(&mine.id).unwrap().append(&shared).unwrap();
        from.history(&mine.id).unwrap().append(&ev("keep")).unwrap();
        to.history(&theirs.id).unwrap().append(&shared).unwrap();
        to.history(&theirs.id)
            .unwrap()
            .append(&ev("discard"))
            .unwrap();
        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.already, 1);
        let kinds: Vec<String> = to
            .history(&theirs.id)
            .unwrap()
            .read()
            .unwrap()
            .events
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(
            kinds,
            ["ask", "discard", "keep"],
            "the shared line isn't doubled"
        );
        // Again: nothing more to add.
        to.copy_in(&mut from).unwrap();
        assert_eq!(
            to.history(&theirs.id).unwrap().read().unwrap().events.len(),
            3
        );
    }

    #[test]
    fn find_same_finds_a_note_with_that_name_and_text_only() {
        let dir = TempDir::new();
        let mut s = store(&dir);
        let id = s.create("Trip: Lisbon", "Trip\n").unwrap().id;
        assert_eq!(s.find_same(None, "Trip: Lisbon", "Trip\n"), Some(id));
        assert!(s.find_same(None, "trip: lisbon", "Trip\n").is_some());
        assert_eq!(s.find_same(None, "Trip: Lisbon", "Other\n"), None);
        assert_eq!(s.find_same(None, "Elsewhere", "Trip\n"), None);
        // A copy a cut-short try wrote under a numbered name counts too.
        let numbered = s.create("Trip: Lisbon", "Again\n").unwrap();
        assert_eq!(numbered.title, "Trip- Lisbon 2");
        assert_eq!(
            s.find_same(None, "Trip: Lisbon", "Again\n"),
            Some(numbered.id)
        );
        s.create("Trip: Lisbon 2b", "Again b\n").unwrap();
        assert_eq!(s.find_same(None, "Trip: Lisbon", "Again b\n"), None);
        // Each folder has its own.
        fs::create_dir(dir.path().join("Work")).unwrap();
        let plan = s.create_in(Some("Work"), "Plan", "Plan\n").unwrap().0.id;
        assert_eq!(s.find_same(Some("Work"), "Plan", "Plan\n"), Some(plan));
        assert_eq!(s.find_same(None, "Plan", "Plan\n"), None);
    }

    #[test]
    fn notes_in_folders_go_into_the_folder_of_that_name() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        from.create_folder("Work").unwrap();
        let (note, _) = from
            .create_in(Some("Work"), "Plan", "Plan\n\n![](Plan.assets/a.png)\n")
            .unwrap();
        from.add_asset(&note.id, "a.png", b"png").unwrap();
        from.create("Plan", "Plan\n\nat the top\n").unwrap();
        let mut to = store(&b);
        // Already a "Plan" in Work here: the copy gets a number there, not at the top.
        to.create_folder("Work").unwrap();
        to.create_in(Some("Work"), "Plan", "Plan\n\nmine\n")
            .unwrap();
        let report = to.copy_in(&mut from).unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(report.renamed, [("Plan".to_owned(), "Plan 2".to_owned())]);
        assert_eq!(
            fs::read_to_string(b.path().join("Work/Plan 2.md")).unwrap(),
            "Plan\n\n![](Plan%202.assets/a.png)\n"
        );
        assert!(b.path().join("Work/Plan 2.assets/a.png").is_file());
        assert_eq!(
            fs::read_to_string(b.path().join("Plan.md")).unwrap(),
            "Plan\n\nat the top\n"
        );
        let copied = to.list().unwrap();
        let moved = copied.iter().find(|m| m.id == note.id).unwrap();
        assert_eq!(moved.folder.as_deref(), Some("Work"));
        // A folder that isn't there yet is made; copying again changes nothing.
        let c = TempDir::new();
        let mut fresh = store(&c);
        let again = fresh.copy_in(&mut from).unwrap();
        assert_eq!(again.copied.len(), 2);
        assert!(c.path().join("Work/Plan.md").is_file());
        let twice = fresh.copy_in(&mut from).unwrap();
        assert!(twice.copied.is_empty());
        assert_eq!(twice.already, 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_history_that_is_a_symlink_is_left_behind() {
        let (a, b, outside) = (TempDir::new(), TempDir::new(), TempDir::new());
        fs::write(outside.path().join("secret"), "no\n").unwrap();
        let mut from = store(&a);
        let note = from.create("Linked", "Linked\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), from.history_path(&note.id))
            .unwrap();
        let mut to = store(&b);
        assert_eq!(to.copy_in(&mut from).unwrap().copied, ["Linked"]);
        let copied = to.list().unwrap().remove(0);
        assert!(!to.history_path(&copied.id).exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_in_assets_are_left_behind() {
        let (a, b, outside) = (TempDir::new(), TempDir::new(), TempDir::new());
        fs::write(outside.path().join("secret"), "no").unwrap();
        let mut from = store(&a);
        let note = from.create("Pics", "Pics\n").unwrap();
        from.add_asset(&note.id, "a.png", b"a").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret"),
            a.path().join("Pics.assets/link"),
        )
        .unwrap();
        let mut to = store(&b);
        to.copy_in(&mut from).unwrap();
        assert!(b.path().join("Pics.assets/a.png").is_file());
        assert!(fs::symlink_metadata(b.path().join("Pics.assets/link")).is_err());
    }

    #[test]
    fn a_target_registry_that_cant_be_saved_leaves_nothing_behind() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let mut from = store(&a);
        let note = from.create("Kept", "Kept\n").unwrap();
        from.add_asset(&note.id, "a.png", b"a").unwrap();
        let mut to = store(&b);
        // The registry's folder can't take a file: make the registry a folder.
        let registry = registry_file(b.path());
        let _ = fs::remove_file(&registry);
        fs::create_dir(&registry).unwrap();
        let report = to.copy_in(&mut from).unwrap();
        assert_eq!(report.failed.len(), 1);
        assert!(!b.path().join("Kept.md").exists());
        assert!(!b.path().join("Kept.assets").exists());
    }
}
