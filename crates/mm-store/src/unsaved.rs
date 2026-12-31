//! Notes that can't be saved in a notes folder: none could be opened (iCloud signed out, a folder
//! still downloading, a disk error), or a note's file couldn't be written (a full disk).
//! [`Unsaved`] keeps a copy of each in a folder of their own, so quitting or a crash never loses
//! them. When a notes folder opens, the app moves them in and removes the copies.
//!
//! One JSON file per note, `<key>.json`, holding its title and Markdown. Each is written whole
//! (temp file, then rename). Nothing here ever touches a notes folder.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fsutil::fingerprint;
use crate::store::Held;
use crate::{NoteId, Result};

/// The folder of notes kept while they can't be saved in a notes folder.
#[derive(Clone, Debug)]
pub struct Unsaved {
    dir: PathBuf,
}

/// One kept note.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// Which note it is: stable for the note while the app runs, unique across launches.
    #[serde(skip)]
    pub key: String,
    pub title: String,
    pub markdown: String,
    /// The folder of notes it's in; `None` at the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The note in the notes folder that this is newer text of. `None` for one without a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<KeptOf>,
    /// When it was typed, in milliseconds since 1970: of two copies of one note, the later is
    /// the newer. 0 in a copy an earlier version kept.
    #[serde(default)]
    pub at: u64,
    /// When the app first found that the note it's of couldn't be read, in the same milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread_since: Option<u64>,
}

/// The note a kept text belongs to, and what its file may hold that the text was typed over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptOf {
    pub id: NoteId,
    base: u64,
    /// What a save that failed was writing, which may have reached the file all the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tried: Option<u64>,
}

impl KeptOf {
    /// Newer text of note `id`, typed when its file held `file_text`.
    pub fn new(id: NoteId, file_text: &str) -> KeptOf {
        KeptOf {
            id,
            base: fingerprint(file_text.as_bytes()),
            tried: None,
        }
    }

    /// Newer text of note `id`, whose file is as `held` says.
    pub(crate) fn held(id: &NoteId, held: &Held) -> KeptOf {
        KeptOf {
            id: id.clone(),
            base: held.version.hash,
            tried: held.tried.map(|v| v.hash),
        }
    }

    /// Whether the file still holds what the text was typed over, so the text can take its place.
    pub fn is_over(&self, file_text: &str) -> bool {
        let now = fingerprint(file_text.as_bytes());
        self.base == now || self.tried == Some(now)
    }
}

impl Unsaved {
    pub fn new(dir: impl Into<PathBuf>) -> Unsaved {
        Unsaved { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// [`Unsaved::put_kept`] for a note without a file, at the top of the notes folder.
    pub fn put(&self, key: &str, title: &str, markdown: &str) -> Result<()> {
        self.put_kept(&Kept {
            key: key.to_owned(),
            title: title.to_owned(),
            markdown: markdown.to_owned(),
            ..Kept::default()
        })
    }

    /// Keeps `kept` under its key (letters, digits and `-` only), replacing what was kept there
    /// before.
    pub fn put_kept(&self, kept: &Kept) -> Result<()> {
        let path = self.path(&kept.key)?;
        self.make_dir()?;
        let mut json = serde_json::to_vec_pretty(kept)?;
        json.push(b'\n');
        write_private(&path, &json)?;
        Ok(())
    }

    /// Makes the folder, readable only by the user from the start. One that's a symlink is
    /// refused, so a note is never written somewhere else.
    fn make_dir(&self) -> Result<()> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&self.dir)?;
        let meta = fs::symlink_metadata(&self.dir)?;
        if !meta.is_dir() {
            return Err(crate::Error::InvalidName(self.dir.display().to_string()));
        }
        // A folder an earlier version made with looser permissions is tightened. The note is
        // kept either way, so a failure here isn't one.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
            }
        }
        Ok(())
    }

    /// Forgets note `key`. Nothing kept is fine.
    pub fn remove(&self, key: &str) -> Result<()> {
        match fs::remove_file(self.path(key)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Every kept note, in the order they were typed. A file that can't be read is skipped (and left in
    /// place), so one bad file never hides the others. No folder: none.
    pub fn list(&self) -> Result<Vec<Kept>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(key) = name.strip_suffix(".json") else {
                continue;
            };
            if !valid_key(key) || !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let Ok(bytes) = fs::read(entry.path()) else {
                continue;
            };
            if let Ok(mut kept) = serde_json::from_slice::<Kept>(&bytes) {
                kept.key = key.to_owned();
                out.push(kept);
            }
        }
        out.sort_by(|a, b| (a.at, &a.key).cmp(&(b.at, &b.key)));
        Ok(out)
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        if !valid_key(key) {
            return Err(crate::Error::InvalidName(key.to_owned()));
        }
        Ok(self.dir.join(format!("{key}.json")))
    }
}

/// Writes `path` whole (temp file, then rename), the file readable only by the user from the
/// moment it's made.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.{}.mmtmp", crate::NoteId::generate()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&tmp)?;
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

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 100
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn kept_notes_are_listed_replaced_and_removed() {
        let dir = TempDir::new();
        let u = Unsaved::new(dir.path().join("unsaved"));
        assert!(u.list().unwrap().is_empty(), "no folder yet: none");
        u.put("1-note-2", "Trip", "Trip\n\npack").unwrap();
        u.put("1-note-1", "Groceries", "Groceries").unwrap();
        u.put("1-note-2", "Trip", "Trip\n\npack and go").unwrap();
        let kept = u.list().unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].key, "1-note-1");
        assert_eq!(kept[1].markdown, "Trip\n\npack and go");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.path().join("unsaved/1-note-1.json")), 0o600);
            assert_eq!(mode(&dir.path().join("unsaved")), 0o700);
        }
        assert_eq!(kept[1].note, None, "a note without a file");
        // One of a note that has a file says which, and what its file held.
        let of = KeptOf::new(NoteId::parse("abc").unwrap(), "Trip\n");
        let trip = Kept {
            folder: Some("Work".into()),
            note: Some(of),
            ..kept[1].clone()
        };
        u.put_kept(&trip).unwrap();
        assert_eq!(u.list().unwrap()[1], trip);
        let of = trip.note.clone().unwrap();
        assert!(of.is_over("Trip\n") && !of.is_over("Trip\n\nchanged\n"));
        // The one typed last comes last, whatever its key.
        let later = Kept {
            key: "0-note-1".into(),
            at: 5,
            unread_since: Some(7),
            ..trip.clone()
        };
        u.put_kept(&later).unwrap();
        assert_eq!(u.list().unwrap()[1..], [trip, later]);
        u.remove("0-note-1").unwrap();
        u.remove("1-note-1").unwrap();
        u.remove("1-note-1").unwrap();
        assert_eq!(u.list().unwrap().len(), 1);
    }

    #[test]
    fn a_copy_an_earlier_version_kept_is_read() {
        let dir = TempDir::new();
        let json = format!(
            r#"{{"title": "Trip", "markdown": "Trip\npack\n", "note": {{"id": "abc", "base": {}}}}}"#,
            fingerprint(b"Trip\n")
        );
        fs::write(dir.path().join("1-note-1.json"), json).unwrap();
        let kept = Unsaved::new(dir.path()).list().unwrap();
        assert_eq!((kept[0].at, kept[0].unread_since), (0, None));
        assert!(kept[0].note.as_ref().unwrap().is_over("Trip\n"));
    }

    #[test]
    fn odd_keys_and_files_are_refused_or_skipped() {
        let dir = TempDir::new();
        let u = Unsaved::new(dir.path());
        assert!(u.put("../escape", "x", "x").is_err());
        assert!(u.put("", "x", "x").is_err());
        fs::write(dir.path().join("bad.json"), "not json").unwrap();
        fs::write(dir.path().join("notes.txt"), "{}").unwrap();
        u.put("ok", "Ok", "Ok").unwrap();
        let kept = u.list().unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].title, "Ok");
        assert!(
            dir.path().join("bad.json").exists(),
            "an unreadable one is left alone"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_symlink_is_never_written_through() {
        let (dir, elsewhere) = (TempDir::new(), TempDir::new());
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("unsaved")).unwrap();
        let u = Unsaved::new(dir.path().join("unsaved"));
        assert!(u.put("1-note-1", "Trip", "Trip").is_err());
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn an_older_open_folder_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let path = dir.path().join("unsaved");
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Unsaved::new(&path).put("1-note-1", "Trip", "Trip").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
}
