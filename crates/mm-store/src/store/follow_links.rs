//! The list of folder renames whose links in other notes the app still has to rewrite
//! (`.mindmirror/follow-links.json`), kept on disk so a crash doesn't leave links on the old name.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use super::folders::FolderRename;
use super::names::is_folder_name;
use super::{META_DIR, Store};
use crate::Result;
use crate::fsutil::{is_real_dir, write_atomic};

/// Folder renames whose links in other notes the app hasn't written yet (see
/// [`Store::links_to_follow`]), so a crash before then doesn't leave links on the old name.
const FOLLOW_LINKS: &str = "follow-links.json";

impl Store {
    /// Folder renames, oldest first, whose links in other notes may still point at the old name:
    /// the app follows each one through its notes (as after a rename) and then calls
    /// [`Store::links_followed`]. Kept across a crash, so the next open can finish the job.
    ///
    /// Only renames the disk bears out are given: `to` is a real folder (not a symlink) with
    /// notes in the registry, and nothing has `from`'s exact name or the registry has no notes
    /// left in it (a new folder made under the old name). For a rename that later entries carry
    /// on (Old to Mid, then Mid to Work), it's the folder at the end that must be there. Anything
    /// else (a hand edit,
    /// an entry left from long ago, a journal synced ahead of its rename) would file notes under
    /// a folder that isn't there and rewrite links wrongly, so it's left out, and dropped from
    /// the file when the folder opens. An entry whose old name never was a folder can't be told
    /// apart; following it only rewrites links that were broken already.
    pub fn links_to_follow(&self) -> Vec<(String, String)> {
        let names: HashSet<String> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        let has_notes = |folder: &str| {
            let prefix = format!("{folder}/");
            self.registry
                .notes
                .values()
                .any(|rel| rel.starts_with(&prefix))
        };
        // A folder made again under the old name after the rename holds none of its notes.
        let gone = |folder: &str| !names.contains(folder) || !has_notes(folder);
        let all = self.follow_entries();
        let mut out = Vec::new();
        for (i, (from, to)) in all.iter().enumerate() {
            // Where the folder is now: `to`, or where later entries renamed it on to (Old to
            // Mid, then Mid to Work). Every name it had on the way must be gone too: the steps
            // are followed one at a time, so a new Mid with notes would catch Old's links.
            let mut now = to.as_str();
            let mut on_the_way_gone = true;
            for (f, t) in &all[i + 1..] {
                if f == now {
                    on_the_way_gone &= gone(f);
                    now = t;
                }
            }
            let real = is_real_dir(&self.root.join(now));
            if real && has_notes(now) && gone(from) && on_the_way_gone {
                out.push((from.clone(), to.clone()));
            }
        }
        out
    }

    /// Where the list is kept.
    fn follows_path(&self) -> PathBuf {
        self.root.join(META_DIR).join(FOLLOW_LINKS)
    }

    /// Every entry in the file that names two folders, borne out or not.
    fn follow_entries(&self) -> Vec<(String, String)> {
        let path = self.follows_path();
        let Ok(bytes) = fs::read(path) else {
            return Vec::new();
        };
        // One entry at a time, so a bad one costs only itself.
        serde_json::from_slice::<Vec<serde_json::Value>>(&bytes)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| serde_json::from_value::<FolderRename>(v).ok())
            .filter(|r| is_folder_name(&r.from) && is_folder_name(&r.to))
            .map(|r| (r.from, r.to))
            .collect()
    }

    /// Drops entries the disk doesn't bear out (see [`Store::links_to_follow`]), and any the
    /// file holds that don't name two folders.
    pub(super) fn prune_link_follows(&self) {
        let path = self.follows_path();
        let Ok(bytes) = fs::read(&path) else {
            return;
        };
        let held = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).map_or(0, |v| v.len());
        let keep = self.links_to_follow();
        if keep.is_empty() || keep.len() != held {
            let _ = self.write_follows(&keep);
        }
    }

    /// The links for the rename of `from` to `to` are written: its oldest entry leaves
    /// [`Store::links_to_follow`]. A later entry for the same pair (renamed back and forth)
    /// stays, so it's still followed in order.
    pub fn links_followed(&self, from: &str, to: &str) -> Result<()> {
        let mut all = self.follow_entries();
        if let Some(i) = all.iter().position(|(f, t)| f == from && t == to) {
            all.remove(i);
        }
        self.write_follows(&all)
    }

    fn write_follows(&self, all: &[(String, String)]) -> Result<()> {
        let path = self.follows_path();
        if all.is_empty() {
            return match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.into()),
            };
        }
        let list: Vec<FolderRename> = all
            .iter()
            .map(|(from, to)| FolderRename {
                from: from.clone(),
                to: to.clone(),
            })
            .collect();
        write_atomic(&path, &serde_json::to_vec(&list)?)?;
        Ok(())
    }

    pub(super) fn add_link_follow(&self, from: &str, to: &str) -> Result<()> {
        let mut all = self.follow_entries();
        all.push((from.to_owned(), to.to_owned()));
        self.write_follows(&all)
    }
}

#[cfg(test)]
mod tests;
