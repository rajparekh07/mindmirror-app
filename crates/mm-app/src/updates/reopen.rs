//! Opening on the same note after an update: where the caret was, kept in a small file beside the
//! settings from the moment the app starts again until it has.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::State;

const FILE: &str = "reopen.json";

impl State {
    fn reopen_file(&self) -> Option<PathBuf> {
        Some(self.prefs.file.path()?.parent()?.join(FILE))
    }

    /// Keeps which note is open and where the caret is. Not being able to only means the app opens
    /// on the newest note, as it always does.
    pub(super) fn remember_note(&self) {
        let note = self.notes.open();
        let (Some(path), Some(id)) = (self.reopen_file(), &note.file) else {
            return;
        };
        let caret = note.editor.doc.focus;
        let kept = json!({"note": id.as_str(), "caret": caret});
        if let Err(e) = std::fs::write(&path, kept.to_string()) {
            eprintln!("mindmirror: can't remember the open note: {e}");
        }
    }

    /// The notes folder just opened: if the app started again after an update, opens the note that
    /// was open, once.
    pub(crate) fn reopen_note(&mut self) {
        let Some(path) = self.reopen_file() else {
            return;
        };
        let Ok(kept) = std::fs::read_to_string(&path) else {
            return;
        };
        let _ = std::fs::remove_file(&path);
        let kept: Value = serde_json::from_str(&kept).unwrap_or_default();
        let id = kept["note"].as_str().and_then(mm_store::NoteId::parse);
        let Some(id) = id.and_then(|file| self.notes.by_file(&file)) else {
            return;
        };
        self.notes.select(id);
        let doc = &mut self.notes.open_mut().editor.doc;
        let caret = kept["caret"].as_u64().and_then(|n| usize::try_from(n).ok());
        if let Some(at) = caret.filter(|at| doc.text.is_char_boundary(*at)) {
            doc.set_caret(at);
        }
        doc.focused = true;
        self.focus_note = true;
    }
}
