use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{NoteId, Store};

/// A temp folder removed on drop. Kept here to avoid a dev-dependency.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new() -> TempDir {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-store-test-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            crate::NoteId::generate()
        ));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The id registry of the notes folder `root`, `.mindmirror/notes.json`.
pub(crate) fn registry_file(root: &Path) -> PathBuf {
    root.join(".mindmirror/notes.json")
}

pub(crate) fn titles(store: &mut Store) -> Vec<String> {
    let mut t: Vec<_> = store.list().unwrap().into_iter().map(|m| m.title).collect();
    t.sort();
    t
}

pub(crate) fn save(store: &Store, id: &NoteId, text: &str) {
    let v = store.version(id).unwrap();
    store.write(id, text, &v).unwrap();
}
