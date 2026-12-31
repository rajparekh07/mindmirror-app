//! The trash: notes [`Store::delete`] moved to `.mindmirror/trash/<id>-<ms>/`, listed by
//! [`Store::trashed`], put back by [`Store::restore`] and deleted for good by [`Store::purge`].
//!
//! A delete or restore moves up to three things (the note's file, its assets folder and its
//! history) and then saves the id registry. A crash between those steps must never leave a note
//! split, or put back without its id and history. So each one first writes a small journal in the
//! trash folder saying what it's doing, and [`Store::open`] finishes any journal it finds:
//! `deleting.json` rolls the delete forward, `restoring.json` rolls the restore forward. Each step
//! is safe to run twice.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fsutil::{
    clean_stem, ensure_free, fold_name, is_real_dir, move_all, not_found_as, now_ms, undo_moves,
    utf8, write_atomic,
};
use crate::store::names::{
    file_part, folder_part, is_folder_name, is_note_file_name, is_note_path, join_rel, numbered,
    stem_of,
};
use crate::store::{ASSETS_SUFFIX, UNTITLED};
use crate::{Error, NoteId, Renamed, Result, Store};

const DELETING: &str = "deleting.json";
const RESTORING: &str = "restoring.json";
/// In a trash folder: the folder of notes the note was deleted from, so it goes back there.
const FOLDER: &str = "folder";

/// Names one deleted note in the trash: its folder's name, `<id>-<ms>`. A note deleted, put back
/// and deleted again has two keys over time, never two at once.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrashKey {
    name: String,
    id: NoteId,
}

impl TrashKey {
    /// Parses a trash folder's name: a note id, `-`, then the time of the delete in milliseconds.
    pub fn parse(name: &str) -> Option<TrashKey> {
        Self::split(name).map(|(id, _)| TrashKey {
            name: name.to_owned(),
            id,
        })
    }

    fn split(name: &str) -> Option<(NoteId, u64)> {
        let (id, ms) = name.rsplit_once('-')?;
        if ms.is_empty() || ms.len() > 20 || !ms.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((NoteId::parse(id)?, ms.parse().ok()?))
    }

    pub fn as_str(&self) -> &str {
        &self.name
    }

    /// The id the note had.
    fn id(&self) -> &NoteId {
        &self.id
    }
}

impl std::fmt::Display for TrashKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// A note in the trash.
#[derive(Clone, Debug, PartialEq)]
pub struct Trashed {
    pub key: TrashKey,
    /// The id the note had. [`Store::restore`] gives it back unless another note has it now.
    pub id: NoteId,
    /// The file name without `.md`, as it was when deleted.
    pub title: String,
    pub file_name: String,
    /// The note's file, inside the trash.
    pub path: PathBuf,
    /// When it was deleted.
    pub deleted: SystemTime,
}

/// What a delete or restore in progress is doing.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    /// The note's id: the one it had for a delete, the one it gets back for a restore.
    id: NoteId,
    /// The note's file name where it is now: the notes folder for a delete, the trash for a
    /// restore.
    from: String,
    /// Its file name where it's going.
    to: String,
    /// Whether it had an assets folder and a history when the move started, so a restore cut
    /// short can tell whether anything has moved yet.
    #[serde(default)]
    assets: bool,
    #[serde(default)]
    history: bool,
}

impl Journal {
    fn valid(&self) -> bool {
        is_note_path(&self.from) && is_note_path(&self.to)
    }
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn write_journal(path: &Path, j: &Journal) -> Result<()> {
    let mut json = serde_json::to_vec_pretty(j)?;
    json.push(b'\n');
    write_atomic(path, &json)?;
    Ok(())
}

fn read_journal(path: &Path) -> Result<Option<Journal>> {
    match fs::read(path) {
        Ok(bytes) => {
            let j: Journal = serde_json::from_slice(&bytes)?;
            if !j.valid() {
                return Err(Error::InvalidName(j.to));
            }
            Ok(Some(j))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Writes the delete journal into the new trash folder `bin`, before anything moves.
pub(crate) fn begin_delete(bin: &Path, id: &NoteId, name: &str) -> Result<()> {
    if let Some(folder) = folder_part(name) {
        write_atomic(&bin.join(FOLDER), folder.as_bytes())?;
    }
    write_journal(
        &bin.join(DELETING),
        &Journal {
            id: id.clone(),
            from: name.to_owned(),
            to: file_part(name).to_owned(),
            assets: false,
            history: false,
        },
    )
}

/// The folder of notes a trashed note came from, if it was in one and the name is still a
/// folder's.
fn folder_in(bin: &Path) -> Option<String> {
    let name = fs::read_to_string(bin.join(FOLDER)).ok()?;
    is_folder_name(&name).then_some(name)
}

/// After the folder of notes `old` became `new`: notes deleted from it go back to `new`.
/// Best effort: a mark that can't be rewritten still names the old folder, which a restore makes
/// again.
pub(crate) fn rename_folder_marks(trash: &Path, old: &str, new: &str) {
    let Ok(entries) = fs::read_dir(trash) else {
        return;
    };
    for entry in entries.flatten() {
        let bin = entry.path();
        if !is_real_dir(&bin) {
            continue;
        }
        if fs::read_to_string(bin.join(FOLDER)).is_ok_and(|f| f == old) {
            let _ = write_atomic(&bin.join(FOLDER), new.as_bytes());
        }
    }
}

/// A delete that moved nothing: take its journal and folder away again.
pub(crate) fn abandon(bin: &Path) {
    let _ = fs::remove_file(bin.join(DELETING));
    let _ = fs::remove_file(bin.join(FOLDER));
    let _ = fs::remove_dir(bin);
}

/// A delete that finished: its journal goes.
pub(crate) fn end(bin: &Path) {
    let _ = fs::remove_file(bin.join(DELETING));
}

/// The one note file in a trash folder, if there is exactly one.
fn note_in(bin: &Path) -> Option<String> {
    let mut found = None;
    for entry in fs::read_dir(bin).ok()? {
        let entry = entry.ok()?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_note_file_name(&name) && entry.file_type().ok()?.is_file() {
            if found.is_some() {
                return None;
            }
            found = Some(name);
        }
    }
    found
}

impl Store {
    /// Deletes a note by moving its file, assets folder and history into
    /// `.mindmirror/trash/<id>-<ms>/`. Returns that folder. [`Store::trashed`] lists it, and
    /// [`Store::restore`] puts it back. If any move fails, the ones already made are undone and
    /// the note stays where it was. A journal in the folder lets [`Store::open`] finish a delete
    /// that a crash cut short, so the note never ends up half in the trash.
    pub fn delete(&mut self, id: &NoteId) -> Result<PathBuf> {
        let name = self.file_name(id)?.to_owned();
        fs::symlink_metadata(self.root.join(&name)).map_err(|e| not_found_as(e, id))?;
        let bin = self.trash_dir().join(format!("{id}-{}", now_ms()));
        fs::create_dir_all(&bin)?;
        if let Err(e) = crate::trash::begin_delete(&bin, id, &name) {
            let _ = fs::remove_dir(&bin);
            return Err(e);
        }
        let moves = self.delete_moves(&bin, id, &name);
        if let Err(e) = move_all(&moves) {
            crate::trash::abandon(&bin);
            return Err(not_found_as(e, id));
        }
        self.registry.notes.remove(id);
        // A deleted note isn't pinned any more; it comes back from the trash unpinned.
        let pin = self.registry.pinned.iter().position(|p| p == id);
        if let Some(i) = pin {
            self.registry.pinned.remove(i);
        }
        if let Err(e) = self.save_registry() {
            // Put everything back, so the window and the folder agree the note is still here.
            self.registry.notes.insert(id.clone(), name);
            if let Some(i) = pin {
                self.registry.pinned.insert(i, id.clone());
            }
            if move_all(&undo_moves(&moves)).is_ok() {
                crate::trash::abandon(&bin);
            }
            // Otherwise the journal stays, and the next open finishes the delete.
            return Err(e);
        }
        crate::trash::end(&bin);
        Ok(bin)
    }

    /// The moves that put note `id`'s file `name`, its assets folder and its history into `bin`,
    /// for the pieces that are there.
    pub(crate) fn delete_moves(
        &self,
        bin: &Path,
        id: &NoteId,
        name: &str,
    ) -> Vec<(PathBuf, PathBuf)> {
        let stem = stem_of(name);
        let dir = self.dir_of(folder_part(name));
        let mut moves = Vec::new();
        let file = self.root.join(name);
        if fs::symlink_metadata(&file).is_ok() {
            moves.push((file, bin.join(file_part(name))));
        }
        let assets_name = format!("{stem}{ASSETS_SUFFIX}");
        let assets = dir.join(&assets_name);
        if assets.is_dir() {
            moves.push((assets, bin.join(&assets_name)));
        }
        let history = self.history_path(id);
        if history.is_file() {
            moves.push((history, bin.join(format!("{id}.jsonl"))));
        }
        moves
    }

    /// The notes in the trash, most recently deleted first. Folders in the trash that don't hold
    /// exactly one note (left by hand, or by a crash before anything moved) are skipped.
    pub fn trashed(&self) -> Result<Vec<Trashed>> {
        let dir = self.trash_dir();
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Some((id, ms)) = TrashKey::split(&name) else {
                continue;
            };
            // `file_type` doesn't follow links: a link in the trash is never a note.
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let bin = dir.join(&name);
            let Some(file_name) = note_in(&bin) else {
                continue;
            };
            out.push(Trashed {
                key: TrashKey {
                    name: name.clone(),
                    id: id.clone(),
                },
                id,
                title: stem_of(&file_name).to_owned(),
                path: bin.join(&file_name),
                file_name,
                deleted: UNIX_EPOCH
                    .checked_add(Duration::from_millis(ms))
                    .unwrap_or(UNIX_EPOCH),
            });
        }
        out.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.key.cmp(&b.key)));
        Ok(out)
    }

    /// A note in the trash, to show without putting it back.
    pub fn read_trashed(&self, key: &TrashKey) -> Result<String> {
        let bin = self.bin(key)?;
        let name = note_in(&bin).ok_or_else(|| Error::NotInTrash(key.to_string()))?;
        let bytes = fs::read(bin.join(name))?;
        utf8(bytes)
    }

    /// Puts a deleted note back: its file, assets folder and history come back together, with
    /// its old id. If its name is taken now, " 2", " 3", ... is added, and the result's
    /// [`Renamed::link_edits`] point its links at the renamed assets folder (apply them as an
    /// undoable edit, as after a rename). If its id is taken, it gets a new one, and its history
    /// moves with it.
    ///
    /// If a move fails, the moves already made are undone and the note stays in the trash. A
    /// crash part way is finished by the next [`Store::open`].
    pub fn restore(&mut self, key: &TrashKey) -> Result<Renamed> {
        let bin = self.bin(key)?;
        // A delete journal left behind (its end couldn't be written) is settled first, so it can
        // never be replayed against the note once it's back.
        if let Ok(Some(j)) = read_journal(&bin.join(DELETING)) {
            self.finish_delete(&bin, key, &j)?;
        }
        let journal_path = bin.join(RESTORING);
        let (journal, fresh) = match read_journal(&journal_path)? {
            Some(j) if self.restore_started(&bin, key, &j) => (j, false),
            // Nothing moved yet: plan again, as the names free then may be taken now.
            _ => (self.plan_restore(&bin, key)?, true),
        };
        if fresh {
            write_journal(&journal_path, &journal)?;
        }
        match self.finish_restore(&bin, key, &journal) {
            Ok(r) => Ok(r),
            Err(e) => {
                if !self.restore_started(&bin, key, &journal) {
                    // Nothing moved, or every move was undone: the note is in the trash as
                    // before. Otherwise the journal stays and the next open finishes the job.
                    let _ = fs::remove_file(&journal_path);
                }
                Err(e)
            }
        }
    }

    /// Deletes a note in the trash for good: its file, assets folder and history. This can't be
    /// undone, so the app asks first.
    pub fn purge(&mut self, key: &TrashKey) -> Result<()> {
        let bin = self.bin(key)?;
        fs::remove_dir_all(&bin)?;
        Ok(())
    }

    /// The trash folder for `key`. It must be a real folder, not a link.
    fn bin(&self, key: &TrashKey) -> Result<PathBuf> {
        let bin = self.trash_dir().join(&key.name);
        match fs::symlink_metadata(&bin) {
            Ok(m) if m.is_dir() => Ok(bin),
            Ok(_) => Err(Error::NotInTrash(key.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(Error::NotInTrash(key.to_string()))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The folder a note deleted from folder `name` goes back to: `name` itself when it's a real
    /// folder, else a real folder whose name differs only in case (renamed outside mindmirror),
    /// else `name`, made again, when nothing has that name in any case. `None`, back at the top,
    /// when only things that aren't real folders have it (a symlink could lead out of the notes
    /// folder).
    fn restore_folder(&self, name: &str) -> Option<String> {
        let real = |n: &str| is_folder_name(n) && is_real_dir(&self.root.join(n));
        let want = fold_name(name);
        let Ok(entries) = fs::read_dir(&self.root) else {
            return real(name).then(|| name.to_owned());
        };
        let same: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| fold_name(n) == want)
            .collect();
        if same.iter().any(|n| n == name) && real(name) {
            return Some(name.to_owned());
        }
        // The folder as the disk spells it. On a case-insensitive disk (a Mac's) `name` still
        // opens a folder renamed only in case, but the note belongs under its new name.
        if let Some(n) = same.iter().find(|n| real(n)) {
            return Some(n.clone());
        }
        if real(name) {
            return Some(name.to_owned());
        }
        same.is_empty().then(|| name.to_owned())
    }

    /// Picks the name and id a note gets back.
    fn plan_restore(&self, bin: &Path, key: &TrashKey) -> Result<Journal> {
        let from = note_in(bin).ok_or_else(|| Error::NotInTrash(key.to_string()))?;
        let old = key.id().clone();
        let base = clean_stem(stem_of(&from)).unwrap_or_else(|| UNTITLED.to_owned());
        // Back to its folder; if that's gone, it's made again (in `finish_restore`).
        let folder = folder_in(bin).and_then(|f| self.restore_folder(&f));
        let dir = self.dir_of(folder.as_deref());
        let taken = if is_real_dir(&dir) {
            self.taken_names_in(&dir, &[])?
        } else {
            Default::default()
        };
        let stem = (1..10_000)
            .map(|n| numbered(&base, n))
            .find(|stem| !Self::stem_taken(&taken, stem))
            .ok_or_else(|| Error::AlreadyExists(base.clone()))?;
        let id = if self.registry.notes.contains_key(&old) || self.history_path(&old).exists() {
            self.new_id()
        } else {
            old.clone()
        };
        Ok(Journal {
            id,
            assets: bin
                .join(format!("{}{ASSETS_SUFFIX}", stem_of(&from)))
                .is_dir(),
            history: bin.join(format!("{old}.jsonl")).is_file(),
            from,
            to: join_rel(folder.as_deref(), &format!("{stem}.md")),
        })
    }

    /// Whether a restore journal's moves have begun: some piece it named has left the trash.
    fn restore_started(&self, bin: &Path, key: &TrashKey, j: &Journal) -> bool {
        let stem = stem_of(&j.from);
        !exists(&bin.join(&j.from))
            || (j.assets && !exists(&bin.join(format!("{stem}{ASSETS_SUFFIX}"))))
            || (j.history && !exists(&bin.join(format!("{}.jsonl", key.id()))))
    }

    /// Moves what's still in the trash to where `j` says, then registers the note. Safe to run
    /// again after a crash.
    fn finish_restore(&mut self, bin: &Path, key: &TrashKey, j: &Journal) -> Result<Renamed> {
        if let Some(other) = self.registry.notes.get(&j.id)
            && *other != j.to
        {
            return Err(Error::AlreadyExists(j.id.to_string()));
        }
        let (from_stem, to_stem) = (stem_of(&j.from), stem_of(&j.to));
        if !exists(&bin.join(&j.from)) && !exists(&self.root.join(&j.to)) {
            // The note itself is gone (removed by hand since a crash): leave its images and
            // history where they are rather than bring them back without it.
            let _ = fs::remove_file(bin.join(RESTORING));
            return Err(Error::NotInTrash(key.to_string()));
        }
        let dir = match folder_part(&j.to) {
            Some(f) => {
                let dir = self.root.join(f);
                match fs::create_dir(&dir) {
                    Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                    _ => {}
                }
                // Never into a symlink (or anything else put there since): that could be
                // anywhere, outside the notes folder.
                if !is_real_dir(&dir) {
                    return Err(Error::NotFolder(f.to_owned()));
                }
                dir
            }
            None => self.root.clone(),
        };
        // History and assets first, the note last: until the note's file is back, nothing in
        // the notes folder looks like a note.
        let moves: Vec<(PathBuf, PathBuf)> = [
            (
                bin.join(format!("{}.jsonl", key.id())),
                self.history_path(&j.id),
            ),
            (
                bin.join(format!("{from_stem}{ASSETS_SUFFIX}")),
                dir.join(format!("{to_stem}{ASSETS_SUFFIX}")),
            ),
            (bin.join(&j.from), self.root.join(&j.to)),
        ]
        .into_iter()
        .filter(|(from, _)| exists(from))
        .collect();
        for (from, to) in &moves {
            ensure_free(to, from)?;
        }
        move_all(&moves)?;
        self.registry.notes.insert(j.id.clone(), j.to.clone());
        if let Err(e) = self.save_registry() {
            self.registry.notes.remove(&j.id);
            // If this fails too, part of the note is back in the notes folder, and the journal
            // left behind has the next open finish the restore.
            let _ = move_all(&undo_moves(&moves));
            return Err(e);
        }
        let _ = fs::remove_file(bin.join(RESTORING));
        let _ = fs::remove_file(bin.join(DELETING));
        let _ = fs::remove_file(bin.join(FOLDER));
        let _ = fs::remove_dir(bin);
        Ok(Renamed {
            meta: self.meta_for(&j.id, &j.to),
            old_title: from_stem.to_owned(),
        })
    }

    /// Settles a delete journal. A delete moves the note's file first and drops its id last. So
    /// the delete is unfinished only while the file is in the trash and the id still names it;
    /// then whatever is still in the notes folder follows the file. Otherwise the delete never
    /// started, already finished, or the note was recovered since: nothing moves, and the
    /// journal goes.
    fn finish_delete(&mut self, bin: &Path, key: &TrashKey, j: &Journal) -> Result<()> {
        let unfinished = j.id == *key.id()
            && exists(&bin.join(file_part(&j.from)))
            && self.registry.notes.get(&j.id) == Some(&j.from);
        if unfinished {
            let moves = self.delete_moves(bin, &j.id, &j.from);
            for (from, to) in &moves {
                ensure_free(to, from)?;
            }
            move_all(&moves)?;
            if self.registry.notes.remove(&j.id).is_some() {
                // As in `delete`: it comes back from the trash unpinned.
                self.registry.pinned.retain(|p| *p != j.id);
                self.save_registry()?;
            }
        }
        let _ = fs::remove_file(bin.join(DELETING));
        if note_in(bin).is_none() {
            // The delete never moved the note: its folder marker goes too.
            let _ = fs::remove_file(bin.join(FOLDER));
        }
        let _ = fs::remove_dir(bin);
        Ok(())
    }

    /// Finishes deletes and restores a crash cut short, and clears away empty trash folders.
    /// Called by [`Store::open`]; a journal it can't finish stays for next time, and nothing is
    /// lost either way.
    pub(crate) fn finish_pending(&mut self) {
        let Ok(entries) = fs::read_dir(self.trash_dir()) else {
            return;
        };
        let mut bins: Vec<(TrashKey, PathBuf)> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                Some((TrashKey::parse(&name)?, e.path()))
            })
            .collect();
        bins.sort();
        for (key, bin) in bins {
            if let Ok(Some(j)) = read_journal(&bin.join(DELETING)) {
                let _ = self.finish_delete(&bin, &key, &j);
            } else if let Ok(Some(j)) = read_journal(&bin.join(RESTORING)) {
                if self.restore_started(&bin, &key, &j) {
                    let _ = self.finish_restore(&bin, &key, &j);
                } else {
                    // Nothing moved: the note is simply in the trash.
                    let _ = fs::remove_file(bin.join(RESTORING));
                }
            } else {
                // Empty: a crash between making the folder and writing its journal.
                let _ = fs::remove_dir(&bin);
            }
        }
    }
}

#[cfg(test)]
mod tests;
