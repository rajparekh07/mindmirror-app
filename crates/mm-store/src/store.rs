//! [`Store`]: a notes folder. Opening it, listing, creating, reading, writing and renaming notes,
//! and pins. The rest of what a store does is in the modules below and in `crate::trash` and
//! `crate::copy`:
//!
//! - `names`: what a file or folder name in the notes folder means.
//! - `registry`: `.mindmirror/notes.json`, which keeps each note's id, and saving it.
//! - `refresh`: picking up what changed on disk and on other Macs sharing the folder.
//! - `folders`: folders of notes, and moving a note between them.
//! - `follow_links`: folder renames whose links in other notes are still to be rewritten.
//! - `duplicate`: copying a note with its assets.
//! - `assets`: the images and attachments beside a note.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::fsutil::{
    clean_stem, create_file, ensure_free, fingerprint, fold_name, move_all, not_found_as, now_ms,
    undo_moves, utf8, write_atomic,
};
use crate::links::{TextEdit, asset_link_edits};
use crate::sync::merge;
use crate::{Error, History, NoteId, Result};

mod assets;
mod duplicate;
mod folders;
mod follow_links;
pub(crate) mod names;
mod refresh;
mod registry;

pub use assets::AssetRef;
pub use duplicate::{AssetCopy, DuplicatePlan};
use folders::FolderId;
use names::{file_part, folder_part, is_folder_name, join_rel, numbered, placeholder_for, stem_of};
use registry::{Cache, REGISTRY_FILE, Registry, SyncState, registry_path};

pub(crate) const META_DIR: &str = ".mindmirror";
pub(crate) const HISTORY_DIR: &str = "history";
pub(crate) const TRASH_DIR: &str = "trash";
pub const ASSETS_SUFFIX: &str = ".assets";
pub(crate) const UNTITLED: &str = "Untitled";
const CONFLICT_SUFFIX: &str = " (conflicted copy)";

/// The default notes folder, `~/mindmirror`. `None` if the home folder isn't known.
pub fn default_root() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join("mindmirror"))
}

/// What the store knows about one note.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteMeta {
    pub id: NoteId,
    /// The file name without `.md`.
    pub title: String,
    pub file_name: String,
    /// The folder the note is in, inside the notes folder; `None` at the top.
    pub folder: Option<String>,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    /// Pinned to the top of the list ([`Store::set_pinned`]).
    pub pinned: bool,
}

/// Which content of a note a read or write saw. [`Store::write`] only writes when the file still
/// holds this version, so edits made in another editor are never overwritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    len: u64,
    pub(crate) hash: u64,
}

impl Version {
    fn of(bytes: &[u8]) -> Version {
        Version {
            len: bytes.len() as u64,
            hash: fingerprint(bytes),
        }
    }
}

/// What a note's file holds, as far as this app knows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Held {
    pub(crate) version: Version,
    /// What a save that failed was writing. The file may hold it all the same: a disk (one over
    /// the network, above all) can say a write failed that it had already made.
    pub(crate) tried: Option<Version>,
}

impl Held {
    pub(crate) fn new(version: Version) -> Held {
        Held {
            version,
            tried: None,
        }
    }
}

/// The result of [`Store::rename`].
#[derive(Clone, Debug, PartialEq)]
pub struct Renamed {
    pub meta: NoteMeta,
    pub old_title: String,
}

impl Renamed {
    /// Edits that point the note's links at its renamed assets folder. The store doesn't change
    /// the note's text: apply these to the editor's text as one undoable edit and let autosave
    /// write it, so unsaved typing is kept and the change can be undone.
    pub fn link_edits(&self, text: &str) -> Vec<TextEdit> {
        if self.old_title == self.meta.title {
            return Vec::new();
        }
        asset_link_edits(text, &self.old_title, &self.meta.title)
    }
}

/// The result of [`Store::move_to`].
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// Where the note was: its file name, or `<folder>/<file name>`.
    pub old_rel: String,
    /// The note where it is now, and its old title, for [`Renamed::link_edits`].
    pub renamed: Renamed,
}

impl Moved {
    /// Where the note is now: its file name, or `<folder>/<file name>`.
    pub fn new_rel(&self) -> String {
        join_rel(
            self.renamed.meta.folder.as_deref(),
            &self.renamed.meta.file_name,
        )
    }
}

/// A notes folder. Each note is a `.md` file at the top of the folder or in one of its folders
/// (one level down, see [`Store::folders`]), with a stable id kept in `.mindmirror/notes.json` so
/// renames and moves keep its history.
///
/// Files added, removed or renamed outside mindmirror are picked up by [`Store::refresh`] (and
/// [`Store::list`]): a new file gets a new id, and a missing file's id is dropped.
///
/// One `Store` should own a folder at a time: the registry is saved whole, so two processes
/// writing it at once can lose each other's new ids.
#[derive(Debug)]
pub struct Store {
    pub(crate) root: PathBuf,
    pub(crate) registry: Registry,
    /// Notes whose file is an iCloud Drive placeholder (`.<name>.icloud`) right now: in iCloud
    /// but not downloaded to this Mac yet. They keep their ids, and are listed once they arrive.
    pub(crate) pending: HashSet<String>,
    /// See [`SyncState`]. Written by [`Store::save_registry`], which only borrows the store.
    pub(crate) sync: std::cell::RefCell<SyncState>,
    /// Where this Mac keeps its own copy of the registry as it last saved it (outside the notes
    /// folder, which other Macs share), so what it knows survives a relaunch even when iCloud
    /// replaces the shared file with an older one.
    cache_file: Option<PathBuf>,
    /// Which Mac this is, among those sharing the folder: a random id kept in `cache_file`, so
    /// it's the same after a relaunch. It marks the half-made copies of a duplicate as this
    /// Mac's (see [`Store::clear_staging`]).
    pub(crate) mac: NoteId,
    /// Tests: copying a note's assets for [`Store::duplicate`] fails, as a full disk would.
    #[cfg(test)]
    pub(crate) fail_asset_copy: bool,
    /// Tests: something else makes the copy's assets folder just before [`Store::duplicate`]
    /// does.
    #[cfg(test)]
    pub(crate) race_assets: bool,
    /// The identity on disk of each folder of notes seen so far this run (see
    /// [`Store::adopt_folder_renames`]).
    pub(crate) known_folders: HashMap<String, FolderId>,
    /// Tests: the app stops right after a folder is renamed on disk, before the registry is
    /// saved, as a crash or power cut would.
    #[cfg(test)]
    pub(crate) crash_after_folder_rename: bool,
    /// Tests: a write that worked says it failed.
    #[cfg(test)]
    pub(crate) fail_after_write: bool,
}

impl Store {
    /// Whether mindmirror has opened the folder at `root` before, on this Mac or another one that
    /// shares it: its own `.mindmirror` folder is there. Ask before [`Store::open`], which makes it.
    pub fn was_opened(root: &Path) -> bool {
        fs::symlink_metadata(root.join(META_DIR)).is_ok()
    }

    /// Opens a notes folder, creating it if needed, and picks up any changes made on disk.
    pub fn open(root: impl Into<PathBuf>) -> Result<Store> {
        Store::open_remembering(root, None)
    }

    /// [`Store::open`], keeping this Mac's own copy of the registry in `cache_file` (a file of
    /// this Mac's own, not in the notes folder) across launches. With it, a note deleted here
    /// never comes back from another Mac's older registry after a relaunch. A file that can't be
    /// read or written only means this launch starts from what it finds.
    pub fn open_remembering(
        root: impl Into<PathBuf>,
        cache_file: Option<PathBuf>,
    ) -> Result<Store> {
        let root = root.into();
        fs::create_dir_all(root.join(META_DIR).join(HISTORY_DIR))?;
        let registry_path = registry_path(&root);
        // The registry still in iCloud: opening without it would give every note a new id and
        // write over the one another Mac made. Wait until it's downloaded.
        if crate::fsutil::not_downloaded(&registry_path) {
            return Err(Error::NotDownloaded(REGISTRY_FILE.into()));
        }
        let mut registry: Registry = match fs::read(&registry_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Registry {
                version: 1,
                ..Registry::default()
            },
            Err(e) => return Err(e.into()),
        };
        // What this Mac last saved, merged in: the shared file may be an older one by now.
        let (cached, guessed, mac) = Self::load_cache(cache_file.as_deref(), &registry);
        let new_mac = mac.is_none();
        let mut here = HashSet::new();
        if registry.folder.is_none() {
            registry.folder = cached
                .as_ref()
                .and_then(|c| c.registry.folder.clone())
                .or_else(|| Some(NoteId::generate().as_str().to_owned()));
        }
        if let Some(Cache {
            registry: c,
            here: h,
            ..
        }) = cached
        {
            here.extend(h);
            let m = merge(&c.side(), &registry.side(), now_ms());
            registry.notes = m.notes;
            registry.pinned = m.pinned;
            registry.stamps = m.stamps;
        }
        let stamps = std::mem::take(&mut registry.stamps);
        let sync = SyncState {
            stamps,
            stamped_notes: registry.notes.clone(),
            stamped_pins: registry.pinned.clone(),
            here,
            guessed,
            ..SyncState::default()
        };
        let mut store = Store {
            root,
            registry,
            pending: HashSet::new(),
            sync: std::cell::RefCell::new(sync),
            cache_file,
            mac: mac.unwrap_or_else(NoteId::generate),
            #[cfg(test)]
            fail_asset_copy: false,
            #[cfg(test)]
            race_assets: false,
            known_folders: HashMap::new(),
            #[cfg(test)]
            crash_after_folder_rename: false,
            #[cfg(test)]
            fail_after_write: false,
        };
        store.clear_stale_temp_files();
        // Before refresh: a restore cut short by a crash may have put a note's file back
        // without its id, and refresh would give it a new one.
        store.finish_pending();
        // Also before refresh, which would give a renamed folder's notes new ids.
        store.finish_folder_rename();
        store.clear_staging();
        store.refresh()?;
        if new_mac && store.cache_file.is_some() {
            // Kept from the start. Failing only means copies a crash leaves behind stay.
            let _ = store.save_registry();
        }
        store.prune_link_follows();
        // Know the folders from the start, so one renamed in the Finder from now on is found.
        let _ = store.adopt_folder_renames();
        Ok(store)
    }

    /// Reads this Mac's own copy of the registry from `cache_file` and checks that it is a copy
    /// of this notes folder's, whose registry as the shared file has it is `registry`. Returns
    /// the copy when it can be used, the ids in it that only count as guesses, and this Mac's id
    /// ([`Store::mac`]), which is good whichever folder the copy is of.
    fn load_cache(
        cache_file: Option<&Path>,
        registry: &Registry,
    ) -> (Option<Cache>, HashSet<NoteId>, Option<NoteId>) {
        let cached = cache_file
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Cache>(&b).ok());
        let mac = cached.as_ref().and_then(|c| c.mac.clone());
        // A copy kept for another folder that was at this path once is no use here. It's this
        // folder's when the folder ids match, when the two share a note (two Macs that made
        // their own folder ids, a Mac on an older mindmirror that writes none), or when there's
        // no registry to tell.
        let proven = |c: &Cache| {
            let ids = || {
                c.registry
                    .notes
                    .keys()
                    .chain(c.registry.stamps.gone.keys())
                    .any(|id| {
                        registry.notes.contains_key(id) || registry.stamps.gone.contains_key(id)
                    })
            };
            (c.registry.folder.is_some() && c.registry.folder == registry.folder) || ids()
        };
        let mut guessed = HashSet::new();
        let cached = cached.and_then(|mut c| {
            if proven(&c) {
                return Some(c);
            }
            if !(registry.notes.is_empty() && registry.folder.is_none()) {
                return None;
            }
            // Nothing to check it against (no registry yet, maybe only not downloaded): its
            // entries and pins only count as guesses, so any stamped entry from a registry wins
            // over them. Its tombstones stay: ids are random, so they can only ever match this
            // copy's own notes.
            c.registry.stamps.notes.clear();
            c.registry.stamps.pins.clear();
            guessed.extend(c.registry.notes.keys().cloned());
            Some(c)
        });
        (cached, guessed, mac)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where deleted notes go.
    pub fn trash_dir(&self) -> PathBuf {
        self.root.join(META_DIR).join(TRASH_DIR)
    }

    /// Every note, most recently changed first. Reads only file metadata.
    pub fn notes(&self) -> Vec<NoteMeta> {
        let mut out: Vec<NoteMeta> = self
            .registry
            .notes
            .iter()
            .filter(|(_, name)| !self.pending.contains(name.as_str()))
            .map(|(id, name)| self.meta_for(id, name))
            .collect();
        out.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        out
    }

    /// Whether note `id` is in iCloud Drive and not downloaded to this Mac yet, as the last
    /// [`Store::refresh`] found.
    pub fn is_downloading(&self, id: &NoteId) -> bool {
        self.registry
            .notes
            .get(id)
            .is_some_and(|name| self.pending.contains(name))
    }

    /// How many notes are in iCloud Drive but not downloaded to this Mac yet, as the last
    /// [`Store::refresh`] found. [`Store::notes`] leaves them out until they arrive.
    pub fn not_downloaded(&self) -> usize {
        self.pending.len()
    }

    /// Whether anything here waits on iCloud: a note not downloaded yet, or the id registry
    /// itself sent back to iCloud. Ask macOS to download the folder then.
    pub fn waits_on_icloud(&self) -> bool {
        !self.pending.is_empty() || crate::fsutil::not_downloaded(&registry_path(&self.root))
    }

    /// [`Store::refresh`] then [`Store::notes`].
    pub fn list(&mut self) -> Result<Vec<NoteMeta>> {
        self.refresh()?;
        Ok(self.notes())
    }

    pub fn meta(&self, id: &NoteId) -> Result<NoteMeta> {
        let name = self.file_name(id)?;
        Ok(self.meta_for(id, name))
    }

    /// Creates a note from a title. The title is cleaned up to be a safe file name ("Untitled" if
    /// nothing is left), and " 2", " 3", ... is added if the name is taken.
    pub fn create(&mut self, title: &str, text: &str) -> Result<NoteMeta> {
        self.create_versioned(title, text).map(|(meta, _)| meta)
    }

    /// [`Store::create`], also giving the version of what was written (as
    /// [`Store::read_versioned`] would), so the caller needn't read the file back. Either the
    /// note is made and recorded, or nothing is left behind: a failure never leaves a file that a
    /// retry would step around with a second name.
    pub fn create_versioned(&mut self, title: &str, text: &str) -> Result<(NoteMeta, Version)> {
        self.create_in(None, title, text)
    }

    /// [`Store::create_versioned`] in `folder` ([`Store::folders`]), or at the top for `None`.
    /// Fails with [`Error::NotFolder`] if the folder isn't there.
    pub fn create_in(
        &mut self,
        folder: Option<&str>,
        title: &str,
        text: &str,
    ) -> Result<(NoteMeta, Version)> {
        let dir = self.folder_dir(folder)?;
        let base = clean_stem(title).unwrap_or_else(|| UNTITLED.to_owned());
        let taken = self.taken_names_in(&dir, &[])?;
        for n in 1..10_000 {
            let stem = numbered(&base, n);
            if Self::stem_taken(&taken, &stem) {
                continue;
            }
            let file_name = join_rel(folder, &format!("{stem}.md"));
            match create_file(&self.root.join(&file_name), text.as_bytes()) {
                Ok(()) => {
                    let id = self.new_id();
                    self.registry.notes.insert(id.clone(), file_name.clone());
                    if let Err(e) = self.save_registry() {
                        // Not recorded, so not made: take the file back out. If the registry
                        // did reach the disk before the error, it now names a missing file, and
                        // the next open drops ids whose file is gone, so nothing is lost.
                        self.registry.notes.remove(&id);
                        let _ = fs::remove_file(self.root.join(&file_name));
                        return Err(e);
                    }
                    let meta = self.meta_for(&id, &file_name);
                    return Ok((meta, Version::of(text.as_bytes())));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::AlreadyExists(base))
    }

    /// Saves text that couldn't go to its note (it changed or vanished outside mindmirror) as a
    /// new note called "<title> (conflicted copy)", so nothing typed is lost.
    pub fn save_conflicted_copy(&mut self, title: &str, text: &str) -> Result<NoteMeta> {
        self.create(&format!("{title}{CONFLICT_SUFFIX}"), text)
    }

    pub fn read(&self, id: &NoteId) -> Result<String> {
        Ok(self.read_versioned(id)?.0)
    }

    /// The note's text and the version to pass to [`Store::write`] when saving edits to it.
    pub fn read_versioned(&self, id: &NoteId) -> Result<(String, Version)> {
        let bytes = fs::read(self.path(id)?).map_err(|e| not_found_as(e, id))?;
        let version = Version::of(&bytes);
        let text = utf8(bytes)?;
        Ok((text, version))
    }

    /// The version of what's on disk now.
    pub fn version(&self, id: &NoteId) -> Result<Version> {
        let bytes = fs::read(self.path(id)?).map_err(|e| not_found_as(e, id))?;
        Ok(Version::of(&bytes))
    }

    /// Saves the note's text if the file still holds `base`, the version the text was edited
    /// from, and returns the new version. Fails with [`Error::Conflict`] if the file changed
    /// outside mindmirror, or [`Error::Missing`] if it was deleted or renamed there; nothing is
    /// written then. The write is atomic: a crash leaves the old or the new text.
    pub fn write(&self, id: &NoteId, text: &str, base: &Version) -> Result<Version> {
        let mut held = Held::new(*base);
        self.write_held(id, text, &mut held)?;
        Ok(held.version)
    }

    /// [`Store::write`] over what the file holds as far as `held` knows, which it keeps up to
    /// date: after a failure, what this write tried counts as this app's own text too, not as a
    /// change made outside mindmirror.
    pub(crate) fn write_held(&self, id: &NoteId, text: &str, held: &mut Held) -> Result<()> {
        let now = self.version(id)?;
        if now != held.version && Some(now) != held.tried {
            return Err(Error::Conflict(id.clone()));
        }
        let new = Version::of(text.as_bytes());
        *held = Held {
            version: now,
            tried: Some(new),
        };
        write_atomic(&self.path(id)?, text.as_bytes())?;
        #[cfg(test)]
        if self.fail_after_write {
            return Err(std::io::Error::other("said to have failed").into());
        }
        *held = Held::new(new);
        Ok(())
    }

    /// Saves the note's text over whatever is on disk, for when the user chose to keep their
    /// version after a conflict. Still fails with [`Error::Missing`] if the file is gone.
    pub fn overwrite(&self, id: &NoteId, text: &str) -> Result<Version> {
        let base = self.version(id)?;
        self.write(id, text, &base)
    }

    /// Renames a note and its assets folder. The note keeps its id and history. Fails if the new
    /// name is taken, comparing names without case or Unicode normalization as macOS does.
    ///
    /// The note's text isn't touched: use [`Renamed::link_edits`] to update its asset links.
    pub fn rename(&mut self, id: &NoteId, new_title: &str) -> Result<Renamed> {
        let old_rel = self.file_name(id)?.to_owned();
        let folder = folder_part(&old_rel).map(str::to_owned);
        let dir = self.folder_dir(folder.as_deref())?;
        let old_name = file_part(&old_rel).to_owned();
        let old_stem = stem_of(&old_name).to_owned();
        let new_stem = clean_stem(new_title).ok_or_else(|| Error::InvalidName(new_title.into()))?;
        let unchanged = Renamed {
            meta: self.meta_for(id, &old_rel),
            old_title: old_stem.clone(),
        };
        if new_stem == old_stem {
            return Ok(unchanged);
        }
        let new_name = format!("{new_stem}.md");
        let old_assets_name = format!("{old_stem}{ASSETS_SUFFIX}");

        // Taken by any entry other than this note's own file and assets folder.
        let taken = self.taken_names_in(&dir, &[&old_name, &old_assets_name])?;
        if Self::stem_taken(&taken, &new_stem) {
            return Err(Error::AlreadyExists(new_name));
        }

        let old_path = dir.join(&old_name);
        let new_path = dir.join(&new_name);
        let old_assets = dir.join(&old_assets_name);
        let new_assets = dir.join(format!("{new_stem}{ASSETS_SUFFIX}"));

        // Check again right before moving: fs::rename replaces whatever is at the target.
        ensure_free(&new_path, &old_path)?;
        let mut moves = vec![(old_path, new_path)];
        if old_assets.is_dir() {
            ensure_free(&new_assets, &old_assets)?;
            moves.push((old_assets, new_assets));
        }
        move_all(&moves)?;

        let new_rel = join_rel(folder.as_deref(), &new_name);
        self.registry.notes.insert(id.clone(), new_rel.clone());
        if let Err(e) = self.save_registry() {
            let _ = move_all(&undo_moves(&moves));
            self.registry.notes.insert(id.clone(), old_rel);
            return Err(e);
        }
        Ok(Renamed {
            meta: self.meta_for(id, &new_rel),
            old_title: old_stem,
        })
    }

    /// Whether the note is pinned to the top of the list.
    pub fn is_pinned(&self, id: &NoteId) -> bool {
        self.registry.pinned.contains(id)
    }

    /// The pinned notes, the latest pin first, as the list shows them.
    pub fn pinned(&self) -> &[NoteId] {
        &self.registry.pinned
    }

    /// Pins the note to the top of the list (above the notes pinned before), or unpins it. The
    /// pin is kept in `.mindmirror/notes.json`, by id, so it follows the note through renames
    /// made in mindmirror; the note's file isn't touched. Returns whether anything changed. If
    /// the registry can't be saved, the pins are as they were.
    pub fn set_pinned(&mut self, id: &NoteId, pinned: bool) -> Result<bool> {
        self.file_name(id)?;
        if self.is_pinned(id) == pinned {
            return Ok(false);
        }
        let before = self.registry.pinned.clone();
        if pinned {
            self.registry.pinned.insert(0, id.clone());
        } else {
            self.registry.pinned.retain(|p| p != id);
        }
        if let Err(e) = self.save_registry() {
            self.registry.pinned = before;
            return Err(e);
        }
        Ok(true)
    }

    /// The note's file.
    pub fn path(&self, id: &NoteId) -> Result<PathBuf> {
        Ok(self.root.join(self.file_name(id)?))
    }

    /// The note's history log, `.mindmirror/history/<id>.jsonl`.
    pub fn history(&self, id: &NoteId) -> Result<History> {
        self.file_name(id)?;
        Ok(History::new(self.history_path(id)))
    }

    pub(crate) fn history_path(&self, id: &NoteId) -> PathBuf {
        self.root
            .join(META_DIR)
            .join(HISTORY_DIR)
            .join(format!("{id}.jsonl"))
    }

    pub(crate) fn file_name(&self, id: &NoteId) -> Result<&str> {
        self.registry
            .notes
            .get(id)
            .map(String::as_str)
            .ok_or_else(|| Error::NotFound(id.clone()))
    }

    pub(crate) fn meta_for(&self, id: &NoteId, name: &str) -> NoteMeta {
        let path = self.root.join(name);
        let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        NoteMeta {
            id: id.clone(),
            title: stem_of(name).to_owned(),
            file_name: file_part(name).to_owned(),
            folder: folder_part(name).map(str::to_owned),
            path,
            modified,
            pinned: self.registry.pinned.contains(id),
        }
    }

    pub(crate) fn new_id(&self) -> NoteId {
        loop {
            let id = NoteId::generate();
            let history = self.history_path(&id);
            if !self.registry.notes.contains_key(&id)
                && !history.exists()
                && !crate::fsutil::not_downloaded(&history)
            {
                return id;
            }
        }
    }

    /// Folded names (see [`fold_name`]) of the entries of `dir`, except the ones named exactly
    /// in `except`.
    pub(crate) fn taken_names_in(&self, dir: &Path, except: &[&str]) -> Result<HashSet<String>> {
        let mut out = HashSet::new();
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if !except.contains(&name.as_str()) {
                // A note still in iCloud takes its name too.
                if let Some(note) = placeholder_for(&name) {
                    out.insert(fold_name(note));
                }
                out.insert(fold_name(&name));
            }
        }
        Ok(out)
    }

    pub(crate) fn stem_taken(taken: &HashSet<String>, stem: &str) -> bool {
        taken.contains(&fold_name(&format!("{stem}.md")))
            || taken.contains(&fold_name(&format!("{stem}{ASSETS_SUFFIX}")))
    }

    /// Removes the hidden temp files (`.<name>.<id>.mmtmp`) that a crash left at the top of
    /// the folder, once they're an hour old: a newer one may be another Mac's save in progress
    /// on a synced folder.
    fn clear_stale_temp_files(&self) {
        Self::clear_stale_temp_files_in(&self.root, true);
    }

    /// [`Store::clear_stale_temp_files`] in `dir`, and in its folders of notes when `folders`.
    fn clear_stale_temp_files_in(dir: &Path, folders: bool) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let hour = std::time::Duration::from_secs(3600);
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if folders && is_folder_name(&name) && entry.file_type().is_ok_and(|t| t.is_dir()) {
                // A copy into a folder of notes leaves its temp files there.
                Self::clear_stale_temp_files_in(&entry.path(), false);
                continue;
            }
            if !(name.starts_with('.') && name.ends_with(".mmtmp")) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let old = meta
                .modified()
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|age| age > hour);
            if meta.is_file() && old {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests;
