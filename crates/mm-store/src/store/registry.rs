//! The registry, `.mindmirror/notes.json`: note ids to file names, pins and the stamps Macs
//! sharing the folder merge by; what this Mac remembers between saves; and saving it.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{META_DIR, Store};
use crate::fsutil::{now_ms, write_atomic};
use crate::sync::{Side, Stamps, clamp, merge, tick};
use crate::{Error, NoteId, Result};

pub(super) const REGISTRY_FILE: &str = "notes.json";

/// Where the registry of the notes folder `root` is.
pub(super) fn registry_path(root: &Path) -> PathBuf {
    root.join(META_DIR).join(REGISTRY_FILE)
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Registry {
    pub(super) version: u32,
    /// Note id -> file name in the notes folder.
    pub(crate) notes: BTreeMap<NoteId, String>,
    /// Notes pinned to the top of the list, the latest pin first, by id so a rename keeps the
    /// pin. Left out of the file while empty, so folders from before pins read and write as they
    /// did. Read leniently: a pin list that isn't one (`null`, a hand edit, a bad sync) or an id
    /// that isn't valid is dropped, so it can never stop the folder from opening.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "lenient_pins"
    )]
    pub(crate) pinned: Vec<NoteId>,
    /// When each entry and pin was last changed, by any Mac sharing the folder (see
    /// `crate::sync`). Left out while empty. In memory the store keeps these in its sync state.
    #[serde(
        default,
        skip_serializing_if = "Stamps::is_empty",
        deserialize_with = "crate::sync::lenient_stamps"
    )]
    pub(crate) stamps: Stamps,
    /// Which notes folder this is, so a Mac's own copy of the registry (kept by path) is only
    /// used for the folder it was made for. Made when a folder is first opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) folder: Option<String>,
}

impl Registry {
    /// Its entries, pins and stamps, as one side of a merge.
    pub(super) fn side(&self) -> Side<'_> {
        Side {
            notes: &self.notes,
            pinned: &self.pinned,
            stamps: &self.stamps,
        }
    }
}

/// What this copy knows for keeping the registry right across Macs (see `crate::sync`).
#[derive(Debug, Default)]
pub(crate) struct SyncState {
    /// Stamps of this copy's entries and pins, and the tombstones it knows of.
    pub(crate) stamps: Stamps,
    /// The entries and pins as of the last time they were stamped: anything that differs by
    /// the next save was changed here, and gets a new stamp.
    pub(crate) stamped_notes: BTreeMap<NoteId, String>,
    pub(crate) stamped_pins: Vec<NoteId>,
    /// Notes whose file went away here in the last hour, for a file that turns up under
    /// another name (a move delivered as a delete and a create) to take the id back.
    pub(crate) candidates: Vec<Candidate>,
    /// Ids this copy gave a file without a registry entry from any Mac: a stamped entry for
    /// the same file takes their place.
    pub(crate) guessed: HashSet<NoteId>,
    /// Pins and unpins for notes not here (yet), by id: whether pinned, and when.
    pub(crate) other_pins: BTreeMap<NoteId, (bool, Option<u64>)>,
    /// Ids whose file this Mac has had. A note of these whose file goes away is taken as
    /// deleted here, unless it turns up under another name or another Mac changed it later;
    /// any other entry without a file is another Mac's note on its way.
    pub(crate) here: HashSet<NoteId>,
}

/// A note whose file went away, kept for a while in case it turns up under another name.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub(crate) id: NoteId,
    pub(crate) name: String,
    pub(crate) stamp: Option<u64>,
    pub(crate) pinned: bool,
    pub(crate) at: u64,
}

/// This Mac's own copy of the registry as it last saved it, with the ids whose file it has had
/// and this Mac's own id.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Cache {
    #[serde(flatten)]
    pub(super) registry: Registry,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) here: Vec<NoteId>,
    /// See [`Store::mac`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mac: Option<NoteId>,
}

/// Whether two registries say the same (pins in any order: the order is each Mac's own), with
/// stamps as a merge at `now` reads them (see `crate::sync::clamp`).
pub(super) fn same_registry(a: &Registry, b: &Registry, now: u64) -> bool {
    let pins = |r: &Registry| {
        r.pinned
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    let stamps = |r: &Registry| {
        let c = |m: &BTreeMap<NoteId, u64>| -> BTreeMap<NoteId, u64> {
            m.iter().map(|(k, v)| (k.clone(), clamp(*v, now))).collect()
        };
        (c(&r.stamps.notes), c(&r.stamps.gone), c(&r.stamps.pins))
    };
    a.notes == b.notes && stamps(a) == stamps(b) && a.folder == b.folder && pins(a) == pins(b)
}

/// The pin list as written, keeping only what reads as a note id, once each.
fn lenient_pins<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<NoteId>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let mut out: Vec<NoteId> = Vec::new();
    if let serde_json::Value::Array(items) = value {
        for item in items {
            if let Some(id) = item.as_str().and_then(NoteId::parse)
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
    }
    Ok(out)
}

impl Store {
    /// The registry as the file on disk has it now. `None` when there's no registry file or it
    /// can't be read, so a missing file never reads as "everything deleted".
    pub(super) fn registry_on_disk(&self) -> Option<Registry> {
        fs::read(registry_path(&self.root))
            .ok()
            .and_then(|b| serde_json::from_slice::<Registry>(&b).ok())
    }

    /// The registry file this copy would write now: its own view merged with `disk`.
    pub(super) fn merged_file(&self, st: &SyncState, disk: Option<&Registry>) -> Registry {
        // This copy's view: its own entries and pins, and pins it knows of for notes not here.
        let mut pinned = self.registry.pinned.clone();
        let mut stamps = st.stamps.clone();
        for (id, (p, s)) in &st.other_pins {
            if *p && !pinned.contains(id) {
                pinned.push(id.clone());
            }
            if let Some(s) = s {
                stamps.pins.insert(id.clone(), *s);
            }
        }
        let local = Side {
            notes: &self.registry.notes,
            pinned: &pinned,
            stamps: &stamps,
        };
        let empty = Registry::default();
        let d = disk.unwrap_or(&empty);
        let merged = merge(&local, &d.side(), now_ms());
        Registry {
            version: self.registry.version.max(1),
            notes: merged.notes,
            pinned: merged.pinned,
            stamps: merged.stamps,
            folder: d.folder.clone().or_else(|| self.registry.folder.clone()),
        }
    }

    /// Gives every entry and pin this copy changed since the last save a new stamp, and a
    /// tombstone to every note it deleted.
    fn stamp_changes(&self) {
        let mut st = self.sync.borrow_mut();
        let st = &mut *st;
        for (id, name) in &self.registry.notes {
            if st.stamped_notes.get(id) != Some(name) {
                let after = st.stamps.notes.get(id).max(st.stamps.gone.get(id)).copied();
                st.stamps.notes.insert(id.clone(), tick(after));
                st.stamps.gone.remove(id);
                st.guessed.remove(id);
                // Made, renamed or restored here, so its file is here.
                st.here.insert(id.clone());
            }
        }
        for id in st.stamped_notes.keys() {
            if !self.registry.notes.contains_key(id) {
                let after = st.stamps.notes.get(id).max(st.stamps.gone.get(id)).copied();
                st.stamps.gone.insert(id.clone(), tick(after));
                st.stamps.notes.remove(id);
                st.stamps.pins.remove(id);
                st.other_pins.remove(id);
            }
        }
        st.stamped_notes = self.registry.notes.clone();
        let changed_pins: Vec<NoteId> = self
            .registry
            .pinned
            .iter()
            .filter(|id| !st.stamped_pins.contains(id))
            .chain(st.stamped_pins.iter().filter(|id| {
                !self.registry.pinned.contains(id) && self.registry.notes.contains_key(*id)
            }))
            .cloned()
            .collect();
        for id in changed_pins {
            let after = st.stamps.pins.get(&id).copied();
            st.stamps.pins.insert(id, tick(after));
        }
        st.stamped_pins = self.registry.pinned.clone();
    }

    pub(crate) fn save_registry(&self) -> Result<()> {
        // The registry on disk went back to iCloud (a placeholder): writing now would put a
        // second one beside it and drop the other Mac's entries. Wait until it's downloaded.
        let registry_path = registry_path(&self.root);
        if crate::fsutil::not_downloaded(&registry_path) {
            return Err(Error::NotDownloaded(REGISTRY_FILE.into()));
        }
        // Read, merge, write: another Mac on a synced folder may have saved changes this copy
        // hasn't picked up yet. Per note and per pin, the latest change wins (see
        // `crate::sync`), so neither Mac's changes are undone, an older registry landing late
        // can't bring back a deleted note, and a pin set elsewhere for a note whose file hasn't
        // arrived here yet is kept.
        self.stamp_changes();
        let mut st = self.sync.borrow_mut();
        let disk = self.registry_on_disk();
        let file = self.merged_file(&st, disk.as_ref());
        let mut json = serde_json::to_vec_pretty(&file)?;
        json.push(b'\n');
        write_atomic(&registry_path, &json)?;
        // Deletes this copy learned of are kept, and old ones let go.
        st.stamps.gone = file.stamps.gone.clone();
        let live = &self.registry.notes;
        let candidates: HashSet<&NoteId> = st.candidates.iter().map(|c| &c.id).collect();
        let keep: HashSet<NoteId> = st
            .here
            .iter()
            .filter(|id| {
                live.contains_key(*id) || candidates.contains(id) || file.notes.contains_key(*id)
            })
            .cloned()
            .collect();
        st.here = keep;
        if let Some(path) = &self.cache_file {
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let mut here: Vec<NoteId> = st.here.iter().cloned().collect();
            here.sort();
            let cache = Cache {
                registry: file,
                here,
                mac: Some(self.mac.clone()),
            };
            if let Ok(mut json) = serde_json::to_vec(&cache) {
                json.push(b'\n');
                let _ = write_atomic(path, &json);
            }
        }
        Ok(())
    }
}
