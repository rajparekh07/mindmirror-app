#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Result;
use crate::fsutil::{now_ms, sync_file};

/// One line of a note's history. The schema is deliberately small for now: a time, a kind
/// (`"ask"`, `"update"`, `"keep"`, ...) and free-form data. The history ticket fills in the kinds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEvent {
    /// Milliseconds since the Unix epoch.
    pub at_ms: u64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}

impl HistoryEvent {
    /// An event stamped with the current time.
    pub fn new(kind: impl Into<String>, data: Value) -> HistoryEvent {
        HistoryEvent {
            at_ms: now_ms(),
            kind: kind.into(),
            data,
        }
    }
}

/// What [`History::read`] found.
#[derive(Debug, Default)]
pub struct HistoryRead {
    pub events: Vec<HistoryEvent>,
    /// Lines that weren't valid events, for example a line cut short by a crash. They are skipped.
    pub skipped_lines: usize,
}

/// The append-only event log for one note, at `.mindmirror/history/<note-id>.jsonl`.
#[derive(Clone, Debug)]
pub struct History {
    path: PathBuf,
}

impl History {
    pub(crate) fn new(path: PathBuf) -> History {
        History { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one event: [`History::append_all`] for one.
    pub fn append(&self, event: &HistoryEvent) -> Result<()> {
        self.append_all(&mut vec![event.clone()])
    }

    /// Appends each event as one line. Written events leave `events` one by one: after an error,
    /// only the ones still to write are left in it. If the file ends in a partial line (a crash
    /// mid-write), a newline is added first so the new events stay readable.
    ///
    /// This is quick, and enough for the app to quit or crash after. For a power cut,
    /// [`History::sync`] too.
    pub fn append_all(&self, events: &mut Vec<HistoryEvent>) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        // A log still in iCloud: appending would make a second file beside it, and iCloud a
        // conflict. Wait until it's downloaded.
        if crate::fsutil::not_downloaded(&self.path) {
            return Err(crate::fsutil::not_downloaded_error(&self.path));
        }
        // Only the history folder itself is made, inside a notes folder's `.mindmirror`, never
        // the folders above it: a notes folder that went away (iCloud signed out) stays away.
        if let Some(dir) = self.path.parent()
            && !dir.is_dir()
        {
            match dir.parent() {
                Some(meta) if meta.is_dir() => fs::create_dir(dir).or_else(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        Ok(())
                    } else {
                        Err(e)
                    }
                })?,
                _ => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "the notes folder is gone",
                    )
                    .into());
                }
            }
        }
        let mut f = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&self.path)?;
        let len = f.metadata()?.len();
        let mut torn = false;
        if len > 0 {
            let mut last = [0u8; 1];
            f.seek(SeekFrom::Start(len - 1))?;
            f.read_exact(&mut last)?;
            torn = last[0] != b'\n';
        }
        while let Some(event) = events.first() {
            let mut line = serde_json::to_string(event)?;
            line.push('\n');
            if std::mem::take(&mut torn) {
                line.insert(0, '\n');
            }
            f.write_all(line.as_bytes())?;
            events.remove(0);
        }
        Ok(())
    }

    /// Has every event appended so far put on the disk itself, so a power cut after this keeps
    /// them. It can take tens of milliseconds, so not on the UI thread while an answer streams.
    pub fn sync(&self) -> Result<()> {
        // Appending, but never making the file: Windows only syncs what's open for writing.
        sync_file(&OpenOptions::new().append(true).open(&self.path)?)?;
        // The names of a new file and of a new history folder are kept by the folders they're in.
        #[cfg(unix)]
        for dir in self.path.ancestors().skip(1).take(2) {
            File::open(dir)?.sync_all()?;
        }
        Ok(())
    }

    /// Reads every event in order. A missing file is an empty history.
    pub fn read(&self) -> Result<HistoryRead> {
        // Bytes, not a string: a crash mid-line can cut a character in half, and that must only
        // cost that one line.
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(_) if crate::fsutil::not_downloaded(&self.path) => {
                return Err(crate::fsutil::not_downloaded_error(&self.path));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HistoryRead::default()),
            Err(e) => return Err(e.into()),
        };
        let mut out = HistoryRead::default();
        for line in bytes.split(|b| *b == b'\n') {
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match serde_json::from_slice(line) {
                Ok(ev) => out.events.push(ev),
                Err(_) => out.skipped_lines += 1,
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use serde_json::json;

    #[test]
    fn a_log_still_in_icloud_is_neither_read_nor_appended_to() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.path().join("history")).unwrap();
        fs::write(dir.path().join("history/.abc.jsonl.icloud"), "").unwrap();
        let h = History::new(dir.path().join("history/abc.jsonl"));
        let ev = HistoryEvent::new("ask", Value::Null);
        assert!(matches!(h.append(&ev), Err(crate::Error::NotDownloaded(_))));
        assert!(
            !dir.path().join("history/abc.jsonl").exists(),
            "no second file"
        );
        assert!(matches!(h.read(), Err(crate::Error::NotDownloaded(_))));
    }

    #[test]
    fn an_append_never_makes_a_notes_folder_that_went_away() {
        let dir = TempDir::new();
        let gone = dir.path().join("mindmirror/.mindmirror/history/abc.jsonl");
        let h = History::new(gone);
        assert!(h.append(&HistoryEvent::new("ask", Value::Null)).is_err());
        assert!(!dir.path().join("mindmirror").exists());
    }

    #[test]
    fn append_and_read_back_in_order() {
        let dir = TempDir::new();
        let h = History::new(dir.path().join("history/abc.jsonl"));
        assert!(h.read().unwrap().events.is_empty());
        let a = HistoryEvent::new("ask", json!({"text": "turn this into a list"}));
        let b = HistoryEvent::new("keep", Value::Null);
        h.append(&a).unwrap();
        h.append(&b).unwrap();
        let r = h.read().unwrap();
        assert_eq!(r.events, vec![a, b]);
        assert_eq!(r.skipped_lines, 0);
        // Null data is left out of the line.
        let raw = fs::read_to_string(h.path()).unwrap();
        assert!(!raw.lines().nth(1).unwrap().contains("data"));
    }

    #[test]
    fn a_power_cut_after_a_sync_keeps_every_event() {
        let dir = TempDir::new();
        let h = History::new(dir.path().join("h.jsonl"));
        // What a power cut leaves: only the bytes the system was told to put on the disk.
        let cut = || {
            let f = OpenOptions::new().write(true).open(h.path()).unwrap();
            f.set_len(crate::fsutil::SYNCED.replace(0)).unwrap();
            h.read().unwrap().events.len()
        };
        h.append(&HistoryEvent::new("ask", json!(1))).unwrap();
        h.sync().unwrap();
        assert_eq!(cut(), 1);
        let mut more = vec![
            HistoryEvent::new("keep", json!(2)),
            HistoryEvent::new("ask", json!(3)),
        ];
        h.append_all(&mut more).unwrap();
        assert!(more.is_empty(), "nothing left to write");
        h.sync().unwrap();
        assert_eq!(cut(), 3);
    }

    #[test]
    fn torn_last_line_is_skipped_and_next_append_survives() {
        let dir = TempDir::new();
        let h = History::new(dir.path().join("h.jsonl"));
        h.append(&HistoryEvent::new("ask", json!(1))).unwrap();
        // Simulate a crash halfway through writing a line.
        let mut f = OpenOptions::new().append(true).open(h.path()).unwrap();
        f.write_all(b"{\"at_ms\":1,\"ki").unwrap();
        drop(f);
        h.append(&HistoryEvent::new("keep", json!(2))).unwrap();
        let r = h.read().unwrap();
        assert_eq!(r.skipped_lines, 1);
        let kinds: Vec<_> = r.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["ask", "keep"]);
    }

    #[test]
    fn line_cut_mid_character_only_loses_that_line() {
        let dir = TempDir::new();
        let h = History::new(dir.path().join("h.jsonl"));
        h.append(&HistoryEvent::new("ask", json!("P\u{e4}rnu")))
            .unwrap();
        let mut f = OpenOptions::new().append(true).open(h.path()).unwrap();
        // "P" then the first byte of a two-byte character, then the crash.
        f.write_all(b"{\"at_ms\":1,\"kind\":\"ask\",\"data\":\"P\xC3")
            .unwrap();
        drop(f);
        h.append(&HistoryEvent::new("keep", Value::Null)).unwrap();
        let r = h.read().unwrap();
        assert_eq!(r.skipped_lines, 1);
        assert_eq!(r.events.len(), 2);
        assert_eq!(r.events[0].data, json!("P\u{e4}rnu"));
    }

    #[test]
    fn unknown_fields_are_tolerated() {
        let dir = TempDir::new();
        let p = dir.path().join("h.jsonl");
        fs::write(&p, "{\"at_ms\":5,\"kind\":\"ask\",\"later_field\":true}\n").unwrap();
        let r = History::new(p).read().unwrap();
        assert_eq!(r.events[0].at_ms, 5);
        assert_eq!(r.events[0].data, Value::Null);
    }
}
