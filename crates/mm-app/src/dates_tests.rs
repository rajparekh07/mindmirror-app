//! Notes' dates in the window: the list grouped by when each note was edited, the date line at
//! the top of the open note, and an edited note moving to the top. Each test gets its own
//! temporary notes folder, with the files' modified times set by hand.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime};

use jiff::civil::date;
use jiff::tz::TimeZone;
use rune::Runtime;

use super::*;
use crate::test_support::{self, app_window};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-app-dates-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    /// Writes a note last changed at `at`.
    fn note(&self, name: &str, text: &str, at: SystemTime) {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        let f = fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(at).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 23 December 2026, 11:52 UTC, as the scene clock.
fn now() -> dates::Clock {
    dates::Clock::scene()
}

fn at(y: i16, m: i8, d: i8, h: i8, min: i8) -> SystemTime {
    let z = date(y, m, d)
        .at(h, min, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .unwrap();
    SystemTime::try_from(z).unwrap()
}

/// A window on `dir` with the clock stopped at [`now`], opened as the first frame would.
fn window(dir: &TempDir) -> State {
    let mut s = State {
        disk: Disk::Closed {
            root: dir.0.clone(),
            named: true,
        },
        clock: Some(now()),
        ..State::default()
    };
    assert!(s.open_disk());
    assert!(matches!(s.disk, Disk::Open(_)), "folder opened");
    s
}

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.on_key = Some(on_key);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 30);
}

/// Four notes, one in each of four groups.
fn four(dir: &TempDir) {
    dir.note("Lisbon.md", "Lisbon\n\nflights\n", at(2026, 12, 23, 9, 15));
    dir.note(
        "Groceries.md",
        "Groceries\n\n- [ ] milk\n",
        at(2026, 12, 22, 18, 0),
    );
    dir.note("Gifts.md", "Gifts\n\nMaria\n", at(2026, 12, 19, 12, 0));
    dir.note("Old.md", "Old\n\nsong lyrics\n", at(2023, 5, 5, 16, 41));
}

/// The headings in the list, top to bottom, by their spoken labels.
fn headings(rt: &Runtime<State>) -> Vec<String> {
    let mut found: Vec<(f32, String)> = [
        "Today, 1 note",
        "Yesterday, 1 note",
        "Previous 7 Days, 1 note",
        "Previous 30 Days, 1 note",
        "2023, 1 note",
    ]
    .iter()
    .filter_map(|label| {
        let hit = rt.find_all_by_role_in("list", "heading", label);
        let el = hit.first()?;
        let y = rt.find(&el.path)?.1;
        Some((y, label.to_string()))
    })
    .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, l)| l).collect()
}

#[test]
fn notes_load_with_their_files_times_and_newest_first() {
    let dir = TempDir::new();
    four(&dir);
    let s = window(&dir);
    let titles: Vec<String> = s.notes.iter().map(|n| n.title()).collect();
    assert_eq!(titles, ["Lisbon", "Groceries", "Gifts", "Old"]);
    let old = s.notes.iter().last().expect("four notes");
    assert_eq!(old.edited, Some(at(2023, 5, 5, 16, 41)));
}

#[test]
fn the_list_groups_notes_by_when_they_were_edited() {
    let dir = TempDir::new();
    four(&dir);
    let rt = rt(window(&dir));
    assert_eq!(
        headings(&rt),
        [
            "Today, 1 note",
            "Yesterday, 1 note",
            "Previous 7 Days, 1 note",
            "2023, 1 note"
        ]
    );
    // Each heading sits above its note's row.
    let row_y = |title: &str| {
        let id = rt
            .state
            .notes
            .iter()
            .find(|n| n.title() == title)
            .map(|n| n.id)
            .unwrap();
        rt.find(&format!("list/{}", id.key())).unwrap().1
    };
    let heading_y = |key: &str| rt.find(&format!("list/{key}")).unwrap().1;
    assert!(heading_y("group-today") < row_y("Lisbon"));
    assert!(row_y("Lisbon") < heading_y("group-yesterday"));
    assert!(heading_y("group-yesterday") < row_y("Groceries"));
    assert!(row_y("Gifts") < heading_y("group-year-2023"));
    assert!(heading_y("group-year-2023") < row_y("Old"));
}

#[test]
fn a_search_keeps_only_the_groups_it_shows() {
    let dir = TempDir::new();
    four(&dir);
    let mut s = window(&dir);
    s.query = rune::TextEdit::new("lyrics");
    let rt = rt(s);
    assert_eq!(headings(&rt), ["2023, 1 note"]);
}

#[test]
fn the_open_note_shows_when_it_was_edited() {
    let dir = TempDir::new();
    four(&dir);
    let mut s = window(&dir);
    let old = s
        .notes
        .iter()
        .find(|n| n.title() == "Old")
        .map(|n| n.id)
        .unwrap();
    s.select(old);
    let rt = rt(s);
    let line = rt.find("page/edited/edited-line");
    assert!(line.is_some(), "the date line is drawn");
    assert_eq!(
        rt.state.clock().edited_line(at(2023, 5, 5, 16, 41)),
        "5 May 2023 at 16:41"
    );
    // It sits above the note's text.
    assert!(line.unwrap().1 < rt.find("page/note").unwrap().1);
}

#[test]
fn notes_kept_in_memory_show_no_dates() {
    let mut s = State::default();
    with_notes(&mut s);
    s.clock = Some(now());
    let rt = rt(s);
    assert!(rt.find("page/edited").is_none());
    assert!(rt.find("list/group-today").is_none());
}

#[test]
fn editing_a_note_dates_it_now_and_moves_it_to_the_top() {
    let dir = TempDir::new();
    four(&dir);
    let mut s = window(&dir);
    let old = s
        .notes
        .iter()
        .find(|n| n.title() == "Old")
        .map(|n| n.id)
        .unwrap();
    s.select(old);
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_caret(doc.text.len());
    doc.insert(" and chords");
    let t0 = Instant::now();
    s.sync(t0);
    // The note is dated when its edit goes to be saved.
    s.save(t0 + std::time::Duration::from_secs(5), true);
    assert_eq!(s.notes.iter().next().map(|n| n.id), Some(old));
    assert_eq!(s.notes.open_id(), old, "still the open note");
    assert_eq!(s.notes.open().edited, Some(now().wall()));
    let rt = rt(s);
    assert!(
        !rt.find_all_by_role_in("list", "heading", "Today, 2 notes")
            .is_empty()
    );
    assert!(
        rt.find("list/group-year-2023").is_none(),
        "2023 is empty now"
    );
}

#[test]
fn a_new_note_on_disk_files_under_today() {
    let dir = TempDir::new();
    dir.note("Old.md", "Old\n\nsong lyrics\n", at(2023, 5, 5, 16, 41));
    let mut s = window(&dir);
    s.new_note();
    assert_eq!(s.notes.open().edited, Some(now().wall()));
    let rt = rt(s);
    assert!(
        !rt.find_all_by_role_in("list", "heading", "Today, 1 note")
            .is_empty()
    );
}

fn titles(s: &State) -> Vec<String> {
    s.notes.iter().map(|n| n.title()).collect()
}

#[test]
fn a_note_back_from_recently_deleted_keeps_its_date_and_place() {
    let dir = TempDir::new();
    four(&dir);
    let mut s = window(&dir);
    let gifts = s
        .notes
        .iter()
        .find(|n| n.title() == "Gifts")
        .map(|n| n.id)
        .unwrap();
    assert!(s.delete_note(gifts));
    assert_eq!(titles(&s), ["Lisbon", "Groceries", "Old"]);
    s.show_trash(true);
    s.select_deleted(0);
    assert!(s.recover());
    assert_eq!(titles(&s), ["Lisbon", "Groceries", "Gifts", "Old"]);
    let back = s.notes.iter().find(|n| n.title() == "Gifts").unwrap();
    assert_eq!(back.edited, Some(at(2026, 12, 19, 12, 0)));
    let rt = rt(s);
    assert!(
        !rt.find_all_by_role_in("list", "heading", "Previous 7 Days, 1 note")
            .is_empty()
    );
}

#[test]
fn a_rename_leaves_the_notes_that_link_to_it_where_they_were() {
    let dir = TempDir::new();
    dir.note("Packing.md", "Packing\n\n- hat\n", at(2026, 12, 20, 9, 0));
    dir.note(
        "Trip.md",
        "Trip\n\nSee [Packing](Packing.md)\n",
        at(2023, 5, 5, 16, 41),
    );
    dir.note("Other.md", "Other\n\nnews\n", at(2026, 12, 23, 8, 0));
    let mut s = window(&dir);
    assert_eq!(titles(&s), ["Other", "Packing", "Trip"]);
    let packing = s
        .notes
        .iter()
        .find(|n| n.title() == "Packing")
        .map(|n| n.id)
        .unwrap();
    s.select(packing);
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_caret(0);
    doc.insert("Beach ");
    let t0 = Instant::now();
    s.sync(t0);
    s.save(t0 + std::time::Duration::from_secs(5), true);
    s.leave_note();
    assert!(
        fs::read_to_string(dir.0.join("Trip.md"))
            .unwrap()
            .contains("Beach%20Packing.md"),
        "the link followed the rename"
    );
    // The edited note goes to the top; the one whose link was fixed keeps its 2023 date.
    assert_eq!(titles(&s), ["Beach Packing", "Other", "Trip"]);
    let trip = s.notes.iter().find(|n| n.title() == "Trip").unwrap();
    assert_eq!(trip.edited, Some(at(2023, 5, 5, 16, 41)));
}

#[test]
fn asking_an_agent_changes_neither_the_date_nor_the_place() {
    let dir = TempDir::new();
    four(&dir);
    let mut s = window(&dir);
    let old = s
        .notes
        .iter()
        .find(|n| n.title() == "Old")
        .map(|n| n.id)
        .unwrap();
    s.select(old);
    s.asks = crate::ask::Asks::new(Box::new(|_| Box::new(crate::ask::NullLink)));
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    s.asks.ask(ed);
    assert!(!s.asks.answers.is_empty(), "an answer block was added");
    let t0 = Instant::now();
    s.sync(t0);
    s.save(t0 + std::time::Duration::from_secs(5), true);
    assert_eq!(titles(&s), ["Lisbon", "Groceries", "Gifts", "Old"]);
    let note = s.notes.iter().find(|n| n.title() == "Old").unwrap();
    assert_eq!(note.edited, Some(at(2023, 5, 5, 16, 41)));
    assert_eq!(
        fs::read_to_string(dir.0.join("Old.md")).unwrap(),
        "Old\n\nsong lyrics\n"
    );
}
