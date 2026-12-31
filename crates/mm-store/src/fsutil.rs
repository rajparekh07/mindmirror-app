use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use unicode_normalization::UnicodeNormalization;

use crate::{Error, NoteId, Result};

/// Writes `bytes` to `path` so a reader never sees half a file: write a hidden temp file in the
/// same folder, sync it, then rename it over the target.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.{}.mmtmp", NoteId::generate()));
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Has the system put `f`'s bytes on the disk itself, so a power cut after this keeps them.
pub(crate) fn sync_file(f: &File) -> std::io::Result<()> {
    f.sync_all()?;
    #[cfg(test)]
    SYNCED.set(f.metadata()?.len());
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// How long the file was that [`sync_file`] last synced on this thread, which is all a power
    /// cut is sure to leave of it.
    pub(crate) static SYNCED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The placeholder macOS leaves for `path` while the file is in iCloud Drive and not on this
/// Mac: `.<name>.icloud` beside it.
pub(crate) fn icloud_placeholder(path: &Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.icloud")))
}

/// The file at `path` is only in iCloud right now: it isn't there, and its placeholder is.
pub(crate) fn not_downloaded(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err()
        && icloud_placeholder(path).is_some_and(|p| fs::symlink_metadata(p).is_ok())
}

/// A folder that's there and isn't a symlink.
pub(crate) fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Turns a title into something safe as a file stem on macOS, Linux and Windows. Returns `None`
/// when nothing usable is left.
pub(crate) fn clean_stem(title: &str) -> Option<String> {
    // NFC, so a name typed on macOS (often NFD) and one typed elsewhere compare equal.
    let mut s: String = title
        .nfc()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    // No hidden files, and no trailing dots or spaces (Windows drops them).
    s = s
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim()
        .to_owned();
    // Keep file names well under the 255-byte limit, leaving room for ".assets" and " 99".
    const MAX_BYTES: usize = 180;
    if s.len() > MAX_BYTES {
        let mut cut = MAX_BYTES;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s = s.trim_end_matches(['.', ' ']).to_owned();
    }
    (!s.is_empty()).then_some(s)
}

/// How names are compared for clashes: NFC and lowercase, because macOS folders ignore case and
/// treat NFC and NFD spellings as the same name.
pub(crate) fn fold_name(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// Whether two names are the same name on a Mac's disk: equal once case and NFC/NFD spelling are
/// set aside, as [`crate::Store`] compares them.
pub fn same_name(a: &str, b: &str) -> bool {
    fold_name(a) == fold_name(b)
}

/// A short content fingerprint (FNV-1a, 64 bit). Deterministic, so versions compare across runs.
pub(crate) fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Encodes a relative path for use as a Markdown link target.
pub(crate) fn encode_link(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            '\\' => out.push_str("%5C"),
            c => out.push(c),
        }
    }
    out
}

/// A file's bytes as text. Bytes that aren't UTF-8 are an `InvalidData` I/O error.
pub(crate) fn utf8(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes)
        .map_err(|e| Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))
}

/// The error for a file at `path` that is only in iCloud right now (see [`not_downloaded`]),
/// naming the file.
pub(crate) fn not_downloaded_error(path: &Path) -> Error {
    Error::NotDownloaded(
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    )
}

pub(crate) fn not_found_as(e: std::io::Error, id: &NoteId) -> Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        Error::Missing(id.clone())
    } else {
        e.into()
    }
}

/// Fails if something other than `source` already sits at `target`. On macOS a case-only or
/// normalization-only rename finds `source` itself there, which is fine.
pub(crate) fn ensure_free(target: &Path, source: &Path) -> Result<()> {
    match fs::symlink_metadata(target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(t) => {
            if same_file(&t, source)? {
                Ok(())
            } else {
                Err(Error::AlreadyExists(
                    target
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ))
            }
        }
    }
}

#[cfg(unix)]
fn same_file(target: &fs::Metadata, source: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let s = fs::symlink_metadata(source)?;
    Ok(s.dev() == target.dev() && s.ino() == target.ino())
}

#[cfg(not(unix))]
fn same_file(_target: &fs::Metadata, _source: &Path) -> std::io::Result<bool> {
    // Without inode numbers, refuse: a case-only rename fails rather than risk a clobber.
    Ok(false)
}

/// Moves each `(from, to)` in order. If one fails, the ones already moved are moved back.
pub(crate) fn move_all(moves: &[(PathBuf, PathBuf)]) -> std::io::Result<()> {
    for (i, (from, to)) in moves.iter().enumerate() {
        if let Err(e) = fs::rename(from, to) {
            for (from, to) in moves[..i].iter().rev() {
                let _ = fs::rename(to, from);
            }
            return Err(e);
        }
    }
    Ok(())
}

/// The moves that take `moves` back: each one the other way round, the last one first.
pub(crate) fn undo_moves(moves: &[(PathBuf, PathBuf)]) -> Vec<(PathBuf, PathBuf)> {
    moves
        .iter()
        .rev()
        .map(|(a, b)| (b.clone(), a.clone()))
        .collect()
}

/// Creates `path` (which must not exist) with `bytes`, removing it again if the write fails.
pub(crate) fn create_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = f.write_all(bytes).and_then(|()| f.sync_all());
    if result.is_err() {
        drop(f);
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn clean_stem_cases() {
        assert_eq!(clean_stem("Packing list").as_deref(), Some("Packing list"));
        assert_eq!(clean_stem("a/b:c").as_deref(), Some("a-b-c"));
        assert_eq!(clean_stem("  ..hidden.  ").as_deref(), Some("hidden"));
        assert_eq!(clean_stem("line\nbreak").as_deref(), Some("line break"));
        assert_eq!(clean_stem("   "), None);
        assert_eq!(clean_stem("..."), None);
        // NFD input comes out NFC.
        assert_eq!(clean_stem("Cafe\u{301}").as_deref(), Some("Caf\u{e9}"));
        let long = "é".repeat(200);
        let s = clean_stem(&long).unwrap();
        assert!(s.len() <= 180);
        assert!(s.chars().all(|c| c == 'é'));
    }

    #[test]
    fn fold_name_ignores_case_and_normalization() {
        assert_eq!(fold_name("CAFE\u{301}.md"), fold_name("caf\u{e9}.md"));
        assert_ne!(fold_name("a.md"), fold_name("b.md"));
    }

    #[test]
    fn encode_link_cases() {
        assert_eq!(
            encode_link("Trip plan (v2).assets/a b.png"),
            "Trip%20plan%20%28v2%29.assets/a%20b.png"
        );
        assert_eq!(encode_link("plain/path.png"), "plain/path.png");
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp() {
        let dir = crate::testutil::TempDir::new();
        let p = dir.path().join("x.md");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("x.md")]);
    }

    #[test]
    fn ensure_free_checks_the_target_right_before_moving() {
        let dir = TempDir::new();
        let src = dir.path().join("a.md");
        let other = dir.path().join("b.md");
        fs::write(&src, "a").unwrap();
        fs::write(&other, "b").unwrap();
        assert!(ensure_free(&dir.path().join("c.md"), &src).is_ok());
        assert!(ensure_free(&src, &src).is_ok());
        assert!(matches!(
            ensure_free(&other, &src),
            Err(Error::AlreadyExists(_))
        ));
    }

    #[test]
    fn move_all_undoes_earlier_moves_when_one_fails() {
        let dir = TempDir::new();
        let d = dir.path();
        fs::write(d.join("note.md"), "n").unwrap();
        fs::create_dir(d.join("note.assets")).unwrap();
        fs::create_dir(d.join("bin")).unwrap();
        let moves = vec![
            (d.join("note.md"), d.join("bin/note.md")),
            (d.join("note.assets"), d.join("bin/note.assets")),
            // The source doesn't exist, so this move fails.
            (d.join("missing.jsonl"), d.join("bin/missing.jsonl")),
        ];
        assert!(move_all(&moves).is_err());
        assert_eq!(fs::read_to_string(d.join("note.md")).unwrap(), "n");
        assert!(d.join("note.assets").is_dir());
        assert!(!d.join("bin/note.md").exists());
        assert!(!d.join("bin/note.assets").exists());
    }
}
