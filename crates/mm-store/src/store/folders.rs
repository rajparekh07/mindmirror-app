//! Folders of notes, one level down: listing, creating, renaming and removing them, moving a note
//! between them, and following a folder renamed outside mindmirror so its notes keep their ids.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use super::names::{folder_part, is_folder_name, join_rel, numbered, stem_of};
use super::{ASSETS_SUFFIX, META_DIR, Moved, Renamed, Store};
use crate::fsutil::{clean_stem, ensure_free, fold_name, move_all, undo_moves, write_atomic};
use crate::{Error, NoteId, Result};

/// Written before a folder is renamed and removed once the registry follows, so an open after a
/// crash in between points the folder's notes at the new name and they keep their ids.
pub(super) const RENAMING_FOLDER: &str = "renaming-folder.json";

/// A folder's identity on disk, which a rename keeps: its device, inode and creation time. The
/// creation time tells a folder apart from a new one that reuses a deleted folder's inode, which
/// disks do at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FolderId(u64, u64, SystemTime);

impl FolderId {
    #[cfg(unix)]
    fn of(m: &fs::Metadata) -> Option<FolderId> {
        use std::os::unix::fs::MetadataExt;
        // Without a creation time a reused inode could pass for the folder: no identity then.
        Some(FolderId(m.dev(), m.ino(), m.created().ok()?))
    }

    #[cfg(not(unix))]
    fn of(_: &fs::Metadata) -> Option<FolderId> {
        None
    }
}

/// Folder renames, each as `(old name, new name)`.
type Renames = Vec<(String, String)>;

/// A folder rename in progress: see [`RENAMING_FOLDER`].
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct FolderRename {
    pub(super) from: String,
    pub(super) to: String,
}

impl Store {
    /// The folder note `id` is in, `None` at the top of the notes folder.
    pub fn folder_of(&self, id: &NoteId) -> Result<Option<String>> {
        Ok(folder_part(self.file_name(id)?).map(str::to_owned))
    }

    /// Folders of notes renamed outside mindmirror (in the Finder) while it was open. Each folder
    /// the registry has notes in is known by its identity on disk (device and inode), recorded
    /// the first time it's seen. When such a folder's name is gone and the same folder is there
    /// under a name the registry has no notes under, that's a rename: the registry follows it, as
    /// [`Store::rename_folder`] does, so the notes keep their ids, history and pins. Returns
    /// `(old, new)` for each.
    ///
    /// Only the folder itself counts, never its contents, so a folder deleted and an unrelated
    /// one made with the same note names is never taken for a rename. A folder deleted, or
    /// moved out of the notes folder, is left as it is. Not found: renames made while mindmirror
    /// was closed (the identities aren't kept on disk), a swap of two names (both are still
    /// there), and folders on systems that don't give an identity.
    pub fn adopt_folder_renames(&mut self) -> Result<Vec<(String, String)>> {
        Ok(self.scan_folders()?.0)
    }

    /// [`Store::adopt_folder_renames`], with the folder list it read (as [`Store::folders`]
    /// gives it), so the caller needn't read the notes folder again.
    pub fn scan_folders(&mut self) -> Result<(Renames, Vec<String>)> {
        let names = self.folders()?;
        let on_disk = self.folder_ids(&names);
        let in_registry: HashSet<String> = self
            .registry
            .notes
            .values()
            .filter_map(|rel| folder_part(rel).map(str::to_owned))
            .collect();
        // A known folder is gone from its name when the name is missing or now names another
        // folder (renamed away and a new one made with the old name). It was renamed where its
        // identity is now. That name may still have notes in the registry when the folder it
        // named went first (deleted, or renamed away itself).
        let mut renames: Vec<(String, String)> = Vec::new();
        for old in &in_registry {
            let Some(id) = self.known_folders.get(old) else {
                continue;
            };
            if on_disk.get(old) == Some(id) {
                continue;
            }
            let found = on_disk
                .iter()
                .find(|(name, now)| *now == id && *name != old)
                .map(|(name, _)| name.clone());
            if let Some(new) = found {
                renames.push((old.clone(), new));
            }
        }
        // Renames whose new name is itself renamed away (swaps, chains) are taken as deletes and
        // new folders, so links never follow two ways at once.
        let sources: HashSet<String> = renames.iter().map(|(old, _)| old.clone()).collect();
        renames.retain(|(_, new)| !sources.contains(new));
        // A new name whose notes left in the registry share a file name with the moved folder's
        // would give two notes one file: left as a delete and a new folder instead. Names are
        // compared as the disk does, so `plan.md` and `Plan.md` are one file on a Mac.
        renames.retain(|(old, new)| {
            let moved: HashSet<String> = self
                .registry
                .notes
                .values()
                .filter_map(|rel| rel.strip_prefix(&format!("{old}/")).map(fold_name))
                .collect();
            !self.registry.notes.values().any(|rel| {
                rel.strip_prefix(&format!("{new}/"))
                    .is_some_and(|rest| moved.contains(&fold_name(rest)))
            })
        });
        renames.sort();
        if !renames.is_empty() {
            // Before the registry follows, so a crash in between leaves the links to follow
            // (checked against the disk when they're followed, see `links_to_follow`).
            // A failed write costs only the replay after a crash: the window follows the links
            // now either way.
            for (old, new) in &renames {
                let _ = self.add_link_follow(old, new);
            }
            let before = self.registry.notes.clone();
            for (old, new) in &renames {
                self.repoint_folder(old, new);
            }
            if let Err(e) = self.save_registry() {
                self.registry.notes = before;
                return Err(e);
            }
            for (old, new) in &renames {
                crate::trash::rename_folder_marks(&self.trash_dir(), old, new);
            }
        }
        // Folders seen now are known from here on, so a later rename of one is found. A folder
        // whose name now names another folder (deleted and made again) is the new one.
        for (name, id) in on_disk {
            if in_registry.contains(&name) || renames.iter().any(|(_, n)| *n == name) {
                self.known_folders.insert(name, id);
            }
        }
        for (old, _) in &renames {
            if !names.contains(old) {
                self.known_folders.remove(old);
            }
        }
        Ok((renames, names))
    }

    /// The folders of notes on disk, each with its identity (see
    /// [`Store::adopt_folder_renames`]). Only the folder's own metadata is read, never its
    /// contents, so a folder whose files are in iCloud only isn't downloaded.
    fn folder_ids(&self, names: &[String]) -> HashMap<String, FolderId> {
        let mut out = HashMap::new();
        for name in names {
            if let Ok(m) = fs::symlink_metadata(self.root.join(name))
                && m.is_dir()
                && let Some(id) = FolderId::of(&m)
            {
                out.insert(name.clone(), id);
            }
        }
        out
    }

    /// The folders of notes, one level down in the notes folder, sorted by name (ignoring case).
    /// Hidden folders and notes' assets folders aren't folders of notes.
    pub fn folders(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if is_folder_name(&name) && entry.file_type()?.is_dir() {
                out.push(name);
            }
        }
        out.sort_by_key(|n| fold_name(n));
        Ok(out)
    }

    /// Makes a folder of notes, its name cleaned up as a note's title is. Fails if the name is
    /// taken (by a folder, a note or anything else, ignoring case) or can't be a folder's.
    /// Returns the folder's name.
    pub fn create_folder(&mut self, name: &str) -> Result<String> {
        let clean = clean_stem(name).ok_or_else(|| Error::InvalidName(name.into()))?;
        if !is_folder_name(&clean) {
            return Err(Error::InvalidName(name.into()));
        }
        let taken = self.taken_names_in(&self.root, &[])?;
        if taken.contains(&fold_name(&clean)) {
            return Err(Error::AlreadyExists(clean));
        }
        fs::create_dir(self.root.join(&clean)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Error::AlreadyExists(clean.clone())
            } else {
                e.into()
            }
        })?;
        self.know_folder(&clean);
        Ok(clean)
    }

    /// Records folder `name`'s identity (see [`Store::adopt_folder_renames`]).
    fn know_folder(&mut self, name: &str) {
        let found = self.folder_ids(&[name.to_owned()]);
        self.known_folders.extend(found);
    }

    /// Renames the folder of notes `old` to `new` (cleaned up as a title is), keeping its notes,
    /// their ids, histories and pins. Notes deleted from it come back to it under its new name.
    /// Fails if the name is taken (ignoring case, apart from `old` itself) or can't be a folder's;
    /// if the registry can't be saved, the folder gets its old name back. Returns the new name.
    pub fn rename_folder(&mut self, old: &str, new: &str) -> Result<String> {
        let from = self.folder_dir(Some(old))?;
        let clean = clean_stem(new).ok_or_else(|| Error::InvalidName(new.into()))?;
        if !is_folder_name(&clean) {
            return Err(Error::InvalidName(new.into()));
        }
        if clean == old {
            return Ok(clean);
        }
        let taken = self.taken_names_in(&self.root, &[old])?;
        if taken.contains(&fold_name(&clean)) {
            return Err(Error::AlreadyExists(clean));
        }
        let to = self.root.join(&clean);
        // A case-only change names the same folder on a case-insensitive disk.
        if fold_name(&clean) != fold_name(old) {
            ensure_free(&to, &from)?;
        }
        let journal = self.rename_journal();
        let plan = FolderRename {
            from: old.to_owned(),
            to: clean.clone(),
        };
        write_atomic(&journal, &serde_json::to_vec(&plan)?)?;
        if let Err(e) = fs::rename(&from, &to) {
            let _ = fs::remove_file(&journal);
            return Err(e.into());
        }
        #[cfg(test)]
        if self.crash_after_folder_rename {
            return Ok(clean);
        }
        let before = self.registry.notes.clone();
        self.repoint_folder(old, &clean);
        if let Err(e) = self.save_registry() {
            self.registry.notes = before;
            if fs::rename(&to, &from).is_ok() {
                let _ = fs::remove_file(&journal);
            }
            return Err(e);
        }
        crate::trash::rename_folder_marks(&self.trash_dir(), old, &clean);
        self.known_folders.remove(old);
        self.know_folder(&clean);
        // Before the rename's own journal goes, so a crash leaves one or the other. If the entry
        // can't be written the journal stays: the next open finishes the rename again (nothing
        // left to move) and writes the entry then.
        if self.add_link_follow(old, &clean).is_ok() {
            let _ = fs::remove_file(&journal);
        }
        Ok(clean)
    }

    /// Where the journal of a folder rename in progress is (see [`RENAMING_FOLDER`]).
    fn rename_journal(&self) -> PathBuf {
        self.root.join(META_DIR).join(RENAMING_FOLDER)
    }

    /// Points the registry's notes in folder `old` at folder `new`.
    fn repoint_folder(&mut self, old: &str, new: &str) {
        let prefix = format!("{old}/");
        for rel in self.registry.notes.values_mut() {
            if let Some(rest) = rel.strip_prefix(&prefix) {
                *rel = format!("{new}/{rest}");
            }
        }
    }

    /// Finishes a folder rename that a crash cut short (see [`RENAMING_FOLDER`]): when the
    /// folder is on disk under its new name and not its old one, the registry follows it, so its
    /// notes keep their ids, history and pins. Otherwise the rename never happened, and the
    /// journal just goes.
    pub(super) fn finish_folder_rename(&mut self) {
        let journal = self.rename_journal();
        let Ok(bytes) = fs::read(&journal) else {
            return;
        };
        let plan = serde_json::from_slice::<FolderRename>(&bytes)
            .ok()
            .filter(|p| is_folder_name(&p.from) && is_folder_name(&p.to));
        if let Some(p) = plan {
            // Exact names as listed, so a case-only rename is told apart on any disk.
            let names: HashSet<String> = fs::read_dir(&self.root)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            if names.contains(&p.to) && !names.contains(&p.from) {
                let before = self.registry.notes.clone();
                self.repoint_folder(&p.from, &p.to);
                if self.registry.notes != before && self.save_registry().is_err() {
                    // Keep the journal: the next open tries again.
                    self.registry.notes = before;
                    return;
                }
                crate::trash::rename_folder_marks(&self.trash_dir(), &p.from, &p.to);
                // The crash came before the app could follow the links, too. Kept for the next
                // open when that can't be written.
                if self.add_link_follow(&p.from, &p.to).is_err() {
                    return;
                }
            }
        }
        let _ = fs::remove_file(&journal);
    }

    /// Removes the folder of notes `name` once nothing is left in it but the Finder's
    /// `.DS_Store`. A folder that still holds notes, or any other file, stays: returns false.
    pub fn remove_folder(&mut self, name: &str) -> Result<bool> {
        let dir = self.folder_dir(Some(name))?;
        let prefix = format!("{name}/");
        if self
            .registry
            .notes
            .values()
            .any(|rel| rel.starts_with(&prefix))
        {
            return Ok(false);
        }
        let mut others = false;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_name() == ".DS_Store" && entry.file_type()?.is_file() {
                continue;
            }
            others = true;
        }
        if others {
            return Ok(false);
        }
        let _ = fs::remove_file(dir.join(".DS_Store"));
        match fs::remove_dir(&dir) {
            Ok(()) => Ok(true),
            // Something appeared meanwhile: it stays.
            Err(_) if dir.exists() => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Moves a note, with its assets folder, into `folder` (`None`: the top of the notes
    /// folder). It keeps its id and history. If its name is taken there, " 2", " 3", ... is
    /// added, and [`Moved::renamed`]'s [`Renamed::link_edits`] point its links at the renamed
    /// assets folder. The note's text isn't touched: [`Moved::old_rel`] and [`Moved::new_rel`] say
    /// where it was and where it is, for pointing its links to other files from the new place
    /// (with [`crate::resolve_link`] and [`crate::link_from`]). If a move fails, the ones made
    /// are undone.
    pub fn move_to(&mut self, id: &NoteId, folder: Option<&str>) -> Result<Moved> {
        let old_rel = self.file_name(id)?.to_owned();
        let old_folder = folder_part(&old_rel).map(str::to_owned);
        if old_folder.as_deref() == folder {
            return Ok(Moved {
                old_rel: old_rel.clone(),
                renamed: Renamed {
                    meta: self.meta_for(id, &old_rel),
                    old_title: stem_of(&old_rel).to_owned(),
                },
            });
        }
        let from_dir = self.folder_dir(old_folder.as_deref())?;
        let to_dir = self.folder_dir(folder)?;
        let old_stem = stem_of(&old_rel).to_owned();
        let taken = self.taken_names_in(&to_dir, &[])?;
        let stem = (1..10_000)
            .map(|n| numbered(&old_stem, n))
            .find(|stem| !Self::stem_taken(&taken, stem))
            .ok_or_else(|| Error::AlreadyExists(old_stem.clone()))?;
        let new_rel = join_rel(folder, &format!("{stem}.md"));
        let old_path = self.root.join(&old_rel);
        let new_path = self.root.join(&new_rel);
        let old_assets = from_dir.join(format!("{old_stem}{ASSETS_SUFFIX}"));
        let new_assets = to_dir.join(format!("{stem}{ASSETS_SUFFIX}"));
        ensure_free(&new_path, &old_path)?;
        let mut moves = vec![(old_path, new_path)];
        if old_assets.is_dir() {
            ensure_free(&new_assets, &old_assets)?;
            moves.push((old_assets, new_assets));
        }
        move_all(&moves)?;
        self.registry.notes.insert(id.clone(), new_rel.clone());
        if let Err(e) = self.save_registry() {
            let _ = move_all(&undo_moves(&moves));
            self.registry.notes.insert(id.clone(), old_rel);
            return Err(e);
        }
        Ok(Moved {
            old_rel,
            renamed: Renamed {
                meta: self.meta_for(id, &new_rel),
                old_title: old_stem,
            },
        })
    }

    /// Where the folder `folder` names would be (`None`: the notes folder itself), whether or
    /// not anything is there. [`Store::folder_dir`] is the one that checks.
    pub(crate) fn dir_of(&self, folder: Option<&str>) -> PathBuf {
        match folder {
            Some(f) => self.root.join(f),
            None => self.root.clone(),
        }
    }

    /// The folder `folder` names (`None`: the notes folder itself). Fails if it isn't a folder
    /// of notes that's there.
    pub(crate) fn folder_dir(&self, folder: Option<&str>) -> Result<PathBuf> {
        let Some(f) = folder else {
            return Ok(self.root.clone());
        };
        if !is_folder_name(f) {
            return Err(Error::InvalidName(f.into()));
        }
        let dir = self.root.join(f);
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => Ok(dir),
            Ok(_) => Err(Error::NotFolder(f.into())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::NotFolder(f.into())),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests;
