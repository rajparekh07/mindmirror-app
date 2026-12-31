//! The scenes of notes and their list: the sample note and one with every toolbar format, a note
//! with a table, the page zoomed, several notes dated and pinned, folders on disk, Find in Note,
//! the sidebar hidden, a search and a failed save.

use super::{note, zoom_to};
use crate::State;

/// The `formats*` scenes' note: what the toolbar's Aa menu sets, besides the sample's formats.
pub(super) const FORMATS: &str = "# Packing list\n## Before we go\nSome **bold**, *italic*, <u>underlined</u> and ~~struck~~ words.\n> Pack light: everything else can be bought there.\n- passports\n1. book the taxi\n- [ ] charger\n```\nflight LH 881\n```\n";

/// A note holding a table the way Claude Code wrote one: a doubled pipe closing the delimiter
/// row, and two empty rows.
pub(super) const TABLE_NOTE: &str = "# December expenses\n\
Shared costs for the flat, split at the end of the month.\n\
| Date | Description | Amount (€) |\n\
|---|---|---||\n\
| Dec 21 | Groceries for the week | 42.10 |\n\
| Dec 22 | **Electricity**, November | 61.80 |\n\
| Dec 23 | Lunch with `Maria` | 12.50 |\n\
| | | |\n\
\n\
Settle up on the 31st.\n";

/// The setup guide as it opens on a new install.
pub(super) fn guide(s: &mut State) {
    note(s, &crate::guide::text());
    s.notes.open_mut().edited = Some(crate::dates::Clock::scene().wall());
    crate::guide::ready(&mut s.notes);
}

/// The `notes` scene's notes, dated: two today, one yesterday, one last week, one in 2023.
pub(super) fn dated(s: &mut State) {
    use std::time::Duration;
    crate::with_notes(s);
    let now = crate::dates::Clock::scene().wall();
    let ago = |mins: u64| now - Duration::from_secs(mins * 60);
    let times = [
        ago(37),
        ago(3 * 60),
        ago(22 * 60),
        ago(4 * 24 * 60),
        ago(1_328 * 24 * 60),
    ];
    for (n, t) in s.notes.iter_mut().zip(times) {
        n.edited = Some(t);
    }
}

/// The `dated` scene with "Reading list" pinned.
pub(super) fn pinned(s: &mut State) {
    dated(s);
    let reading = s
        .notes
        .iter()
        .find(|n| n.title() == "Reading list")
        .map(|n| n.id);
    if let Some(id) = reading {
        s.notes.set_pinned(id, true);
    }
}

/// A notes folder with two folders of notes, Travel shown in the list: the app opens it on the
/// first frame, as it opens `$MINDMIRROR_NOTES`.
pub(super) fn with_folders(s: &mut State) {
    let root = super::media::temp_folder("folders-scene");
    let files = [
        (
            "Groceries.md",
            "Groceries\n\n- [ ] oat milk\n- [ ] coffee beans\n",
        ),
        ("Reading list.md", "Reading list\n\n- A Pattern Language\n"),
        (
            "Work/Roadmap.md",
            "Roadmap\n\nShip folders, then sharing.\n",
        ),
        (
            "Travel/Weekend in Lisbon.md",
            "Weekend in Lisbon\n\nTram 28 early, before the crowds. Pastéis in Belém.\n\nWhat to bring: [Packing list](Packing%20list.md)\n",
        ),
        (
            "Travel/Packing list.md",
            "Packing list\n\n- [ ] sun hat\n- [ ] adapter\n",
        ),
    ];
    for (rel, text) in files {
        let path = root.join(rel);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, text) {
            eprintln!("mindmirror: folders scene: {e}");
            return;
        }
    }
    s.folders.view = crate::folders::View::In("Travel".into());
    s.disk = crate::Disk::Closed { root, named: true };
}

/// The sample note with the find bar open on "tram", at the second match.
pub(super) fn finding(s: &mut State) {
    crate::with_notes(s);
    s.find.show();
    s.find.query = rune::TextEdit::new("tram");
    let open = s.notes.open();
    let (id, doc) = (open.id, open.editor.doc.clone());
    let n = s.find.sync(id, &doc).len();
    s.find.step(true, n);
}
/// Several notes with the sidebar hidden.
pub(super) fn hidden(s: &mut State) {
    s.sidebar = false;
    crate::with_notes(s);
}

/// A search for "list": the list shows only the notes that match.
pub(super) fn search(s: &mut State) {
    crate::with_notes(s);
    s.query = rune::TextEdit::new("list");
}

/// A save that failed: the line under the search field says so.
pub(super) fn save_error(s: &mut State) {
    crate::with_notes(s);
    s.say(
        "Couldn't save “Groceries”: file error: No space left on device. \
         What you typed is safe in ~/Library/Application Support/mindmirror/unsaved, and \
         mindmirror will try again.",
        true,
    );
}

/// The sample note with the page zoomed to `level`.
pub(super) fn zoomed(s: &mut State, level: f32) {
    note(s, crate::SAMPLE);
    zoom_to(s, level);
}

/// The table note with a cell being edited: its field and the table's bar.
pub(super) fn table_editing(s: &mut State) {
    note(s, TABLE_NOTE);
    let ed = &mut s.notes.open_mut().editor;
    let at = ed
        .doc
        .pills()
        .find(|(_, id)| crate::editor::table::is_table(id))
        .map(|(r, _)| r.start);
    if let Some(at) = at {
        ed.open_cell(at, 2, 1);
    }
}
