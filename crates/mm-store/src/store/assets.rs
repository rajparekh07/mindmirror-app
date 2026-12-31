//! Images and attachments: the `<note>.assets` folder beside a note, adding a file to it, and the
//! Markdown that links to the file.

use std::fs;
use std::path::{Path, PathBuf};

use super::names::{folder_part, numbered, stem_of};
use super::{ASSETS_SUFFIX, Store};
use crate::fsutil::{clean_stem, create_file, encode_link, is_real_dir};
use crate::{Error, NoteId, Result};

/// An image or attachment saved in a note's assets folder.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetRef {
    /// Where the file is on disk.
    pub path: PathBuf,
    /// The file name inside the assets folder.
    pub file_name: String,
    /// The link target to put in the note's Markdown, relative to the note, already encoded.
    pub link: String,
}

impl AssetRef {
    /// `![name](link)`, for an image shown in the page.
    pub fn image_markdown(&self) -> String {
        format!("![{}]({})", escape_label(&self.file_name), self.link)
    }

    /// `[name](link)`, for an attachment shown as a chip.
    pub fn link_markdown(&self) -> String {
        format!("[{}]({})", escape_label(&self.file_name), self.link)
    }
}

fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

impl Store {
    /// The note's assets folder, `<title>.assets` beside the note. It may not exist yet.
    pub fn assets_dir(&self, id: &NoteId) -> Result<PathBuf> {
        let name = self.file_name(id)?;
        let dir = match folder_part(name) {
            Some(f) => self.root.join(f),
            None => self.root.clone(),
        };
        Ok(dir.join(format!("{}{ASSETS_SUFFIX}", stem_of(name))))
    }

    /// Saves bytes as a file in the note's assets folder and returns the link to put in the
    /// Markdown. If the name is taken, " 2", " 3", ... is added before the extension. The assets
    /// folder must be a real folder: when something else has its name (a symlink, which could
    /// lead out of the notes folder, or a file), nothing is written.
    pub fn add_asset(&self, id: &NoteId, file_name: &str, bytes: &[u8]) -> Result<AssetRef> {
        let stem = stem_of(self.file_name(id)?).to_owned();
        let (base, ext) = clean_asset_name(file_name)?;
        let dir = self.assets_dir(id)?;
        // Only the assets folder itself, never the notes folder above it: one that went away
        // (iCloud signed out) stays away.
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        // Checked after `create_dir`, which never follows a link, so a link put there before
        // or during it is caught. One swapped in between this check and `create_file` below
        // isn't: `create_new` refuses a link at the file's own name, but still follows a linked
        // parent. Closing that needs `openat` with `O_NOFOLLOW`; only something already
        // writing in the notes folder could use the gap.
        if !is_real_dir(&dir) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                format!("{stem}{ASSETS_SUFFIX} isn't a folder"),
            )
            .into());
        }
        for n in 1..10_000 {
            let candidate = format!("{}{ext}", numbered(&base, n));
            let path = dir.join(&candidate);
            match create_file(&path, bytes) {
                Ok(()) => {
                    let link = encode_link(&format!("{stem}{ASSETS_SUFFIX}/{candidate}"));
                    return Ok(AssetRef {
                        path,
                        file_name: candidate,
                        link,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::AlreadyExists(format!("{base}{ext}")))
    }

    /// Copies a file from anywhere into the note's assets folder, keeping its name.
    pub fn import_asset(&self, id: &NoteId, source: &Path) -> Result<AssetRef> {
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::InvalidName(source.display().to_string()))?;
        let bytes = fs::read(source)?;
        self.add_asset(id, name, &bytes)
    }
}

/// Splits an attachment's name into a cleaned base and its extension (with the dot), so a long
/// name is shortened without losing the extension.
fn clean_asset_name(file_name: &str) -> Result<(String, String)> {
    let invalid = || Error::InvalidName(file_name.into());
    let (raw_base, raw_ext) = match file_name.rfind('.') {
        Some(i) if i > 0 => {
            let ext = &file_name[i + 1..];
            if !ext.is_empty() && ext.len() <= 16 && ext.chars().all(char::is_alphanumeric) {
                (&file_name[..i], &file_name[i..])
            } else {
                (file_name, "")
            }
        }
        _ => (file_name, ""),
    };
    let base = clean_stem(raw_base).ok_or_else(invalid)?;
    Ok((base, raw_ext.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, titles};

    #[test]
    fn assets_get_unique_names_and_markdown() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let id = store.create("Note", "").unwrap().id;
        let a = store.add_asset(&id, "photo.png", b"1").unwrap();
        let b = store.add_asset(&id, "photo.png", b"2").unwrap();
        let c = store.add_asset(&id, "README", b"3").unwrap();
        let d = store.add_asset(&id, "README", b"4").unwrap();
        assert_eq!(a.file_name, "photo.png");
        assert_eq!(b.file_name, "photo 2.png");
        assert_eq!(c.file_name, "README");
        assert_eq!(d.file_name, "README 2");
        assert_eq!(
            b.image_markdown(),
            "![photo 2.png](Note.assets/photo%202.png)"
        );
        assert_eq!(c.link_markdown(), "[README](Note.assets/README)");
        assert_eq!(fs::read(&b.path).unwrap(), b"2");

        let src = dir.path().join("outside.pdf");
        fs::write(&src, b"pdf").unwrap();
        let e = store.import_asset(&id, &src).unwrap();
        assert_eq!(e.link, "Note.assets/outside.pdf");
        assert_eq!(titles(&mut store), ["Note"]);
    }

    #[test]
    fn an_image_never_makes_a_notes_folder_that_went_away() {
        let dir = TempDir::new();
        let root = dir.path().join("mindmirror");
        let mut store = Store::open(&root).unwrap();
        let id = store.create("Pics", "").unwrap().id;
        assert!(!store.waits_on_icloud());
        fs::remove_dir_all(&root).unwrap();
        assert!(store.add_asset(&id, "a.png", b"a").is_err());
        assert!(!root.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_asset_is_never_written_through_a_symlinked_assets_folder() {
        let dir = TempDir::new();
        let outside = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let meta = store.create("Trip", "Trip\n").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("Trip.assets")).unwrap();
        assert!(store.add_asset(&meta.id, "sea.png", b"png").is_err());
        assert_eq!(
            fs::read_dir(outside.path()).unwrap().count(),
            0,
            "nothing written outside"
        );
        // A link to a missing place isn't followed either.
        fs::remove_file(dir.path().join("Trip.assets")).unwrap();
        let gone = outside.path().join("made");
        std::os::unix::fs::symlink(&gone, dir.path().join("Trip.assets")).unwrap();
        assert!(store.add_asset(&meta.id, "sea.png", b"png").is_err());
        assert!(!gone.exists());
    }

    #[test]
    fn an_asset_is_not_written_when_a_file_has_the_assets_folders_name() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let meta = store.create("Trip", "Trip\n").unwrap();
        fs::write(dir.path().join("Trip.assets"), "x").unwrap();
        assert!(store.add_asset(&meta.id, "sea.png", b"png").is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("Trip.assets")).unwrap(),
            "x"
        );
    }

    #[test]
    fn bad_asset_names_fail_before_making_the_folder() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let id = store.create("Note", "").unwrap().id;
        assert!(matches!(
            store.add_asset(&id, "..", b""),
            Err(Error::InvalidName(_))
        ));
        assert!(!dir.path().join("Note.assets").exists());
    }

    #[test]
    fn long_asset_names_keep_their_extension() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        let id = store.create("Note", "").unwrap().id;
        let a = store
            .add_asset(&id, &format!("{}.jpeg", "x".repeat(300)), b"1")
            .unwrap();
        assert!(a.file_name.ends_with(".jpeg"));
        assert!(a.file_name.len() <= 200);
        // A dot that isn't an extension is kept as part of the name.
        let b = store.add_asset(&id, "v1.2 notes", b"2").unwrap();
        assert_eq!(b.file_name, "v1.2 notes");
    }
}
