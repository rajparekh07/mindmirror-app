//! Duplicating a note: the copy's text, and its assets copied in `.mindmirror/copying/` first so
//! the copy can run off the main thread and a half-made copy never shows among the notes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::names::{folder_part, join_rel, stem_of};
use super::{ASSETS_SUFFIX, META_DIR, NoteMeta, Store};
use crate::fsutil::{is_real_dir, now_ms, write_atomic};
use crate::links::{apply_edits, asset_link_edits};
use crate::{Error, NoteId, Result};

/// Where [`Store::duplicate`] puts a copy of a note's assets together, in `.mindmirror`.
const COPYING_DIR: &str = "copying";

/// How old a half-made copy of this Mac's is before opening the folder removes it: long past any
/// copy still being made, by another window or process on this Mac.
const STALE_AFTER_MS: u64 = 24 * 60 * 60 * 1000;

/// A duplicate in progress: see [`Store::plan_duplicate`].
#[derive(Debug)]
pub struct DuplicatePlan {
    /// The notes folder the plan was made in: only that store finishes it.
    root: PathBuf,
    text: String,
    folder: Option<String>,
    stem: String,
    assets: Option<AssetCopy>,
}

impl DuplicatePlan {
    /// The copy of the note's assets folder to run before [`Store::finish_duplicate`], when it
    /// has one.
    pub fn assets(&self) -> Option<&AssetCopy> {
        self.assets.as_ref()
    }

    /// Gives the copy up without finishing it: removes what its [`AssetCopy`] staged, once that
    /// has stopped running. Nothing else was written.
    pub fn discard(self) {
        if let Some(a) = &self.assets {
            let _ = fs::remove_dir_all(&a.to);
        }
    }

    /// Asks its [`AssetCopy`], wherever it runs, to stop at the next file. What it staged is
    /// still there until [`DuplicatePlan::discard`].
    pub fn stop(&self) {
        if let Some(a) = &self.assets {
            a.stop();
        }
    }
}

/// Copies a note's assets folder into a staging folder. It touches nothing the store tracks,
/// so it can run off the UI thread while the store is used.
/// Its clones share one stop flag, so the plan it came from can stop it on a worker.
#[derive(Clone, Debug)]
pub struct AssetCopy {
    from: PathBuf,
    to: PathBuf,
    stopped: Arc<AtomicBool>,
}

impl AssetCopy {
    /// Copies the folder: real files and folders only, symlinks skipped. Once
    /// [`AssetCopy::stop`] is called it stops before the next file, with an error.
    pub fn run(&self) -> Result<()> {
        if let Some(parent) = self.to.parent() {
            fs::create_dir_all(parent)?;
        }
        copy_dir(&self.from, &self.to, &self.stopped)?;
        Ok(())
    }

    /// Asks [`AssetCopy::run`] to stop before the next file. A file being copied is finished.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    /// Whether [`AssetCopy::stop`] was called.
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

/// Copies the folder `from` to `to` (which must not exist), with its files and folders. Links
/// and anything else that isn't a plain file or folder are left out.
/// Stops before the next file once `stopped` is set.
fn copy_dir(from: &Path, to: &Path, stopped: &AtomicBool) -> std::io::Result<()> {
    fs::create_dir(to)?;
    copy_into(from, to, stopped)
}

/// Copies what's in `from` into the folder `to`, which is there already. Symlinks are skipped.
fn copy_into(from: &Path, to: &Path, stopped: &AtomicBool) -> std::io::Result<()> {
    for entry in fs::read_dir(from)? {
        if stopped.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "the copy was stopped",
            ));
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target, stopped)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

impl Store {
    /// Makes a copy of the note, as Notes' Duplicate Note does: a new file named like it (with
    /// " 2", " 3", ... added), holding the note's text as it is on disk, with links into its
    /// assets folder pointed at a copy of that folder. The note itself isn't touched. The copy
    /// starts with no history and isn't pinned. If any part can't be made, what was made is taken
    /// back out, so a failure leaves nothing behind.
    pub fn duplicate(&mut self, id: &NoteId) -> Result<NoteMeta> {
        let plan = self.plan_duplicate(id)?;
        let copied = plan.assets.as_ref().map_or(Ok(()), AssetCopy::run);
        self.finish_duplicate(plan, copied)
    }

    /// The first, quick part of [`Store::duplicate`]: reads the note and, when it has a real
    /// assets folder, says where to copy it. Nothing is written. Run the plan's
    /// [`AssetCopy`] anywhere (it only reads the note's assets and writes a staging folder in
    /// `.mindmirror`), then hand its result to [`Store::finish_duplicate`].
    pub fn plan_duplicate(&self, id: &NoteId) -> Result<DuplicatePlan> {
        let text = self.read(id)?;
        let rel = self.file_name(id)?.to_owned();
        let folder = folder_part(&rel).map(str::to_owned);
        let stem = stem_of(&rel).to_owned();
        let dir = self.folder_dir(folder.as_deref())?;
        let from = dir.join(format!("{stem}{ASSETS_SUFFIX}"));
        // Only a real folder is copied: an assets folder that's a symlink could lead anywhere,
        // and other operations move the link itself, never what it points at.
        let assets = is_real_dir(&from).then(|| AssetCopy {
            from,
            to: self.staging_dir(id),
            stopped: Arc::default(),
        });
        Ok(DuplicatePlan {
            root: self.root.clone(),
            text,
            folder,
            stem,
            assets,
        })
    }

    /// The last, quick part of [`Store::duplicate`]: makes the copy's note and moves the copied
    /// assets folder in beside it, pointing the copy's links at it. `copied` is what the plan's
    /// [`AssetCopy::run`] returned. On any failure the copy is taken back whole: no note, no
    /// registry entry, no staging folder, and an assets folder that appeared meanwhile is left
    /// alone.
    pub fn finish_duplicate(
        &mut self,
        plan: DuplicatePlan,
        copied: Result<()>,
    ) -> Result<NoteMeta> {
        #[cfg(test)]
        let copied = if self.fail_asset_copy {
            Err(std::io::Error::other("no space left").into())
        } else {
            copied
        };
        let staged = plan.assets.as_ref().map(|a| a.to.clone());
        let drop_staged = || {
            if let Some(dir) = &staged {
                let _ = fs::remove_dir_all(dir);
            }
        };
        if let Err(e) = copied {
            drop_staged();
            return Err(e);
        }
        // A plan from another notes folder (the app switched folders while copying) would put
        // that folder's copy here.
        if plan.root != self.root {
            drop_staged();
            return Err(Error::Io(std::io::Error::other(
                "the copy was started in another notes folder",
            )));
        }
        let folder = plan.folder.as_deref();
        let (meta, _) = match self.create_in(folder, &plan.stem, &plan.text) {
            Ok(made) => made,
            Err(e) => {
                drop_staged();
                return Err(e);
            }
        };
        let made = (|| -> Result<()> {
            let Some(staged) = &staged else {
                return Ok(());
            };
            let dir = self.folder_dir(folder)?;
            let new_assets = dir.join(format!("{}{ASSETS_SUFFIX}", meta.title));
            #[cfg(test)]
            if self.race_assets {
                fs::create_dir(&new_assets)?;
                fs::write(new_assets.join("theirs.txt"), "not ours")?;
            }
            // A rename onto an empty folder would replace it, so anything already at the name
            // (made meanwhile, or a symlink) stops the copy instead.
            match fs::symlink_metadata(&new_assets) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Ok(_) => {
                    return Err(Error::AlreadyExists(format!(
                        "{}{ASSETS_SUFFIX}",
                        meta.title
                    )));
                }
                Err(e) => return Err(e.into()),
            }
            fs::rename(staged, &new_assets)?;
            let edits = asset_link_edits(&plan.text, &plan.stem, &meta.title);
            if !edits.is_empty()
                && let Err(e) = write_atomic(&meta.path, apply_edits(&plan.text, &edits).as_bytes())
            {
                // Back to staging, so the cleanup below finds it.
                let _ = fs::rename(&new_assets, staged);
                return Err(e.into());
            }
            Ok(())
        })();
        if let Err(e) = made {
            drop_staged();
            let _ = fs::remove_file(&meta.path);
            self.registry.notes.remove(&meta.id);
            let _ = self.save_registry();
            return Err(e);
        }
        let rel = join_rel(folder, &meta.file_name);
        Ok(self.meta_for(&meta.id, &rel))
    }

    /// Where a copy of note `id`'s assets is put together before it moves in beside the copy:
    /// `.mindmirror/copying/<mac>-<id>-<ms>-<n>`, new for each call. The name says which Mac's
    /// it is and how old, for [`Store::clear_staging`].
    fn staging_dir(&self, id: &NoteId) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.root.join(META_DIR).join(COPYING_DIR).join(format!(
            "{}-{id}-{}-{n}",
            self.mac,
            now_ms()
        ))
    }

    /// Removes copies of assets left half made by a duplicate the app didn't finish (it quit or
    /// crashed while copying, or switched notes folders), once they're a day old. No note uses
    /// them until the copy's assets are moved in. A crash in the moment between making the
    /// copy's note and moving its assets in leaves that note, still linking to the original
    /// note's assets, which keep showing; its staged copy goes here.
    ///
    /// Only this Mac's own are removed. In a synced folder the others may be ones another Mac is
    /// still making, or has just moved in beside its new note, where the delete could follow
    /// them. One whose maker or age can't be told stays too.
    pub(super) fn clear_staging(&self) {
        let dir = self.root.join(META_DIR).join(COPYING_DIR);
        let now = now_ms();
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let ours = entry
                .file_name()
                .to_str()
                .and_then(|name| staged_at(name, &self.mac))
                .is_some_and(|at| now.saturating_sub(at) > STALE_AFTER_MS);
            if ours && is_real_dir(&entry.path()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// When the staging folder `name` was made, in milliseconds, if `mac` made it (see
/// [`Store::staging_dir`]).
fn staged_at(name: &str, mac: &NoteId) -> Option<u64> {
    let rest = name.strip_prefix(mac.as_str())?.strip_prefix('-')?;
    let mut parts = rest.rsplitn(3, '-');
    let (_n, ms) = (parts.next()?, parts.next()?);
    parts.next()?;
    ms.parse().ok()
}

#[cfg(test)]
mod tests;
