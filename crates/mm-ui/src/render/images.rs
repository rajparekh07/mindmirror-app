//! Finding an agent's image on disk, only inside the note's folder.
//!
//! The parser already refuses schemes, absolute paths and `..` in literal paths. Paths that come
//! from the data model or a function are only known when the surface is drawn, and a symlink
//! inside the folder can point anywhere, so the final check happens here, at use time: the path
//! is resolved through every symlink and must still be inside the note's folder.

use std::path::{Path, PathBuf};

use crate::component::check_local_image_path;

/// Largest image file read, so an agent can't make the app read a huge file.
pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// Why an image isn't drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageRefusal {
    /// The note has no folder yet (an unsaved note), so there's nowhere to look.
    NoFolder,
    /// The path failed the shape check (scheme, absolute, `..`, empty).
    BadPath(String),
    /// The file isn't there (yet), or can't be read.
    Missing,
    /// The path leads outside the note's folder, through a symlink or otherwise.
    OutsideFolder,
    /// It's a folder or another non-file.
    NotAFile,
    /// Bigger than [`MAX_IMAGE_BYTES`].
    TooLarge,
}

/// Resolves `rel` against `note_dir` and returns the real path of the file, following symlinks,
/// only when it is a regular file inside `note_dir`.
pub fn resolve_image(note_dir: Option<&Path>, rel: &str) -> Result<PathBuf, ImageRefusal> {
    let dir = note_dir.ok_or(ImageRefusal::NoFolder)?;
    check_local_image_path(rel).map_err(ImageRefusal::BadPath)?;
    let root = dir.canonicalize().map_err(|_| ImageRefusal::NoFolder)?;
    let real = root
        .join(rel.replace('\\', "/"))
        .canonicalize()
        .map_err(|_| ImageRefusal::Missing)?;
    if !real.starts_with(&root) || real == root {
        return Err(ImageRefusal::OutsideFolder);
    }
    let meta = std::fs::metadata(&real).map_err(|_| ImageRefusal::Missing)?;
    if !meta.is_file() {
        return Err(ImageRefusal::NotAFile);
    }
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(ImageRefusal::TooLarge);
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mm-ui-images-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("note/assets")).unwrap();
        std::fs::write(d.join("note/assets/a.png"), b"png").unwrap();
        std::fs::write(d.join("outside.png"), b"png").unwrap();
        d
    }

    #[test]
    fn only_files_inside_the_folder() {
        let d = folder("plain");
        let note = d.join("note");
        assert!(resolve_image(Some(&note), "assets/a.png").is_ok());
        assert!(resolve_image(Some(&note), "assets\\a.png").is_ok());
        assert_eq!(
            resolve_image(None, "assets/a.png"),
            Err(ImageRefusal::NoFolder)
        );
        assert!(matches!(
            resolve_image(Some(&note), "../outside.png"),
            Err(ImageRefusal::BadPath(_))
        ));
        assert!(matches!(
            resolve_image(Some(&note), &d.join("outside.png").display().to_string()),
            Err(ImageRefusal::BadPath(_))
        ));
        assert_eq!(
            resolve_image(Some(&note), "assets/none.png"),
            Err(ImageRefusal::Missing)
        );
        assert_eq!(
            resolve_image(Some(&note), "assets"),
            Err(ImageRefusal::NotAFile)
        );
        assert_eq!(
            resolve_image(Some(&note), "."),
            Err(ImageRefusal::OutsideFolder)
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_followed_before_the_check() {
        let d = folder("links");
        let note = d.join("note");
        std::os::unix::fs::symlink(d.join("outside.png"), note.join("out.png")).unwrap();
        std::os::unix::fs::symlink(&d, note.join("up")).unwrap();
        std::os::unix::fs::symlink(note.join("assets/a.png"), note.join("in.png")).unwrap();
        assert_eq!(
            resolve_image(Some(&note), "out.png"),
            Err(ImageRefusal::OutsideFolder)
        );
        assert_eq!(
            resolve_image(Some(&note), "up/outside.png"),
            Err(ImageRefusal::OutsideFolder)
        );
        assert!(resolve_image(Some(&note), "in.png").is_ok());
        // The note folder itself reached through a symlink still works.
        std::os::unix::fs::symlink(&note, d.join("note-link")).unwrap();
        assert!(resolve_image(Some(&d.join("note-link")), "assets/a.png").is_ok());
    }
}
