//! Duplicate Note in the window: the row menu's Duplicate Note makes a copy at the top of the
//! list and opens it, with its own file, images and attachments, and leaves the note alone.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use super::*;
use crate::test_support::app_window;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-app-duplicate-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn window(dir: &TempDir) -> State {
    let mut s = State {
        disk: Disk::Closed {
            root: dir.0.clone(),
            named: true,
        },
        clock: Some(dates::Clock::scene()),
        ..State::default()
    };
    assert!(s.open_disk());
    s
}

fn id_of(s: &State, title: &str) -> NoteId {
    s.notes
        .iter()
        .find(|n| n.title() == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("no note titled {title}"))
}

fn md_files(dir: &TempDir) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    out.sort();
    out
}

#[test]
fn duplicate_note_copies_the_file_and_its_assets_and_opens_the_copy() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.0.join("Trip.assets")).unwrap();
    fs::write(dir.0.join("Trip.assets").join("sea.png"), b"png").unwrap();
    fs::write(
        dir.0.join("Trip.md"),
        "Trip\n\n![sea](Trip.assets/sea.png)\n",
    )
    .unwrap();
    fs::write(dir.0.join("Other.md"), "Other\n").unwrap();
    let mut s = window(&dir);
    let trip = id_of(&s, "Trip");
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.update(|s, tx| trash_view::pick_note_menu(s, trip, Some("duplicate"), tx));
    s = std::mem::take(&mut rt.state);
    assert_eq!(md_files(&dir), ["Other.md", "Trip 2.md", "Trip.md"]);
    assert_eq!(
        fs::read_to_string(dir.0.join("Trip.md")).unwrap(),
        "Trip\n\n![sea](Trip.assets/sea.png)\n",
        "the note isn't touched"
    );
    assert_eq!(
        fs::read_to_string(dir.0.join("Trip 2.md")).unwrap(),
        "Trip\n\n![sea](Trip%202.assets/sea.png)\n"
    );
    assert!(dir.0.join("Trip 2.assets").join("sea.png").is_file());
    // The copy is open, at the top, titled like the note, and dated now.
    let open = s.notes.open();
    assert_ne!(open.id, trip);
    assert_eq!(open.title(), "Trip");
    assert_eq!(s.notes.iter().next().map(|n| n.id), Some(open.id));
    assert_eq!(open.edited, Some(dates::Clock::scene().wall()));
    assert!(open.file.is_some());
}

#[test]
fn typing_not_saved_yet_goes_into_the_copy() {
    let dir = TempDir::new();
    fs::write(dir.0.join("Groceries.md"), "Groceries\n\n- [ ] milk\n").unwrap();
    let mut s = window(&dir);
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_caret(doc.text.len());
    doc.insert(" and bread");
    s.sync(Instant::now());
    let id = s.notes.open_id();
    assert!(s.duplicate_note(id));
    let copy = fs::read_to_string(dir.0.join("Groceries 2.md")).unwrap();
    assert!(copy.contains("milk and bread"), "{copy}");
    assert!(
        fs::read_to_string(dir.0.join("Groceries.md"))
            .unwrap()
            .contains("milk and bread"),
        "the note was saved first"
    );
}

#[test]
fn editing_the_copy_leaves_the_note_alone() {
    let dir = TempDir::new();
    fs::write(dir.0.join("Plan.md"), "Plan\n\nstep one\n").unwrap();
    let mut s = window(&dir);
    let id = s.notes.open_id();
    assert!(s.duplicate_note(id));
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_caret(doc.text.len());
    doc.insert(" changed");
    let now = Instant::now();
    s.sync(now);
    s.save(now + std::time::Duration::from_secs(5), true);
    assert!(
        fs::read_to_string(dir.0.join("Plan 2.md"))
            .unwrap()
            .contains("changed")
    );
    assert_eq!(
        fs::read_to_string(dir.0.join("Plan.md")).unwrap(),
        "Plan\n\nstep one\n"
    );
}

#[test]
fn notes_kept_in_memory_duplicate_in_memory() {
    let mut s = State::default();
    with_notes(&mut s);
    let groceries = id_of(&s, "Groceries");
    assert!(s.duplicate_note(groceries));
    assert_eq!(s.notes.iter().count(), 6);
    assert_eq!(s.notes.open().title(), "Groceries");
    assert_ne!(s.notes.open_id(), groceries);
    assert!(s.notes.open().markdown().contains("oat milk"));
}

#[test]
fn an_empty_new_note_isnt_duplicated() {
    let dir = TempDir::new();
    let mut s = window(&dir);
    let id = s.notes.open_id();
    assert!(!s.duplicate_note(id));
    assert_eq!(s.notes.iter().count(), 1);
    assert!(md_files(&dir).is_empty());
}

#[test]
fn the_menu_offers_duplicate_note() {
    let mut s = State::default();
    with_notes(&mut s);
    let groceries = id_of(&s, "Groceries");
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    let at = rune::PointerPress { x: 100.0, y: 200.0 };
    rt.update(|s, tx| trash_view::note_menu(s, groceries, at, tx));
    let menu = rt.popup_menu().expect("the row's menu opens").clone();
    let ids: Vec<&str> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            rune::PopupEntry::Item(i) => Some(i.id()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["pin", "duplicate", "delete"]);
    rt.resolve_popup(Some("duplicate")).expect("picked");
    assert_eq!(rt.state.notes.iter().count(), 6);
}

/// A window whose copies run on a worker, as in the app; `woken` counts the wakes.
fn background(dir: &TempDir) -> (State, std::sync::Arc<AtomicU32>) {
    let mut s = window(dir);
    let woken = std::sync::Arc::new(AtomicU32::new(0));
    let w = woken.clone();
    s.copies.set_waker(std::sync::Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    (s, woken)
}

/// Waits for the worker, then lets the window take the copy.
fn settle_copies(s: &mut State, woken: &AtomicU32) {
    let start = Instant::now();
    while woken.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed().as_secs() < 10, "the copy never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.poll_copies());
}

fn trip_with_a_picture(dir: &TempDir) {
    fs::create_dir_all(dir.0.join("Trip.assets")).unwrap();
    fs::write(dir.0.join("Trip.assets").join("sea.png"), b"png").unwrap();
    fs::write(
        dir.0.join("Trip.md"),
        "Trip\n\n![sea](Trip.assets/sea.png)\n",
    )
    .unwrap();
}

#[test]
fn files_are_copied_off_the_window_and_the_copy_opens_when_they_are_in() {
    let dir = TempDir::new();
    trip_with_a_picture(&dir);
    let (mut s, woken) = background(&dir);
    let trip = id_of(&s, "Trip");
    s.select(trip);
    assert!(s.duplicate_note(trip));
    assert!(
        s.status
            .as_ref()
            .is_some_and(|st| st.text.contains("Copying")),
        "says it's copying"
    );
    assert_eq!(s.notes.iter().count(), 1, "no copy until its files are in");
    settle_copies(&mut s, &woken);
    assert_eq!(md_files(&dir), ["Trip 2.md", "Trip.md"]);
    assert_eq!(
        fs::read_to_string(dir.0.join("Trip 2.md")).unwrap(),
        "Trip\n\n![sea](Trip%202.assets/sea.png)\n"
    );
    assert!(dir.0.join("Trip 2.assets").join("sea.png").is_file());
    let open = s.notes.open();
    assert_ne!(open.id, trip, "the copy is open");
    assert_eq!(s.notes.iter().next().map(|n| n.id), Some(open.id));
    assert!(s.status.is_none());
}

#[test]
fn a_copy_finished_after_moving_on_doesnt_take_the_open_note_away() {
    let dir = TempDir::new();
    trip_with_a_picture(&dir);
    fs::write(dir.0.join("Other.md"), "Other\n").unwrap();
    let (mut s, woken) = background(&dir);
    let (trip, other) = (id_of(&s, "Trip"), id_of(&s, "Other"));
    s.select(trip);
    assert!(s.duplicate_note(trip));
    s.select(other);
    settle_copies(&mut s, &woken);
    assert_eq!(
        s.notes.open().id,
        other,
        "still on the note opened meanwhile"
    );
    assert_eq!(s.notes.iter().count(), 3);
    assert!(
        s.status
            .as_ref()
            .is_some_and(|st| st.text == "Made a copy of “Trip”."),
        "{:?}",
        s.status.as_ref().map(|st| &st.text)
    );
}

#[test]
fn a_second_duplicate_waits_for_the_first() {
    let dir = TempDir::new();
    trip_with_a_picture(&dir);
    let (mut s, woken) = background(&dir);
    let trip = id_of(&s, "Trip");
    s.select(trip);
    assert!(s.duplicate_note(trip));
    assert!(!s.duplicate_note(trip), "one copy at a time");
    settle_copies(&mut s, &woken);
    assert_eq!(md_files(&dir), ["Trip 2.md", "Trip.md"]);
}

#[test]
fn a_note_without_files_is_copied_at_once() {
    let dir = TempDir::new();
    fs::write(dir.0.join("Plain.md"), "Plain\n").unwrap();
    let (mut s, woken) = background(&dir);
    let plain = id_of(&s, "Plain");
    s.select(plain);
    assert!(s.duplicate_note(plain));
    assert_eq!(md_files(&dir), ["Plain 2.md", "Plain.md"]);
    assert_ne!(s.notes.open().id, plain);
    assert_eq!(woken.load(Ordering::SeqCst), 0, "no worker");
}

#[test]
fn a_copy_under_way_is_dropped_when_the_notes_folder_changes() {
    let a = TempDir::new();
    let b = TempDir::new();
    trip_with_a_picture(&a);
    fs::write(b.0.join("Elsewhere.md"), "Elsewhere\n").unwrap();
    let (mut s, woken) = background(&a);
    s.prefs.root = Some(a.0.clone());
    s.prefs.manages_folder = true;
    let trip = id_of(&s, "Trip");
    s.select(trip);
    assert!(s.duplicate_note(trip));
    s.set_notes_folder(Some(b.0.clone()));
    assert!(s.open_disk());
    assert!(
        s.copies.dropped_are_stopped(),
        "its worker is asked to stop"
    );
    let start = Instant::now();
    while woken.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed().as_secs() < 10, "the copy never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!s.poll_copies(), "nothing to finish in the new folder");
    assert!(
        s.status.as_ref().is_some_and(
            |st| st.text == "The copy of “Trip” stopped because the notes folder changed."
        ),
        "says the copy stopped: {:?}",
        s.status.as_ref().map(|st| &st.text)
    );
    // Its staged files are gone already, without opening the old folder again.
    let copying = a.0.join(".mindmirror").join("copying");
    assert!(
        fs::read_dir(&copying).map_or(true, |mut d| d.next().is_none()),
        "nothing staged is left in the old folder"
    );
    let mut names: Vec<String> = fs::read_dir(&b.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    assert_eq!(names, ["Elsewhere.md"], "nothing of folder A's lands in B");
    assert_eq!(s.notes.open().title(), "Elsewhere");
    assert_eq!(md_files(&a), ["Trip.md"], "and no half copy in A");
}
