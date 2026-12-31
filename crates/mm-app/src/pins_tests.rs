//! Pinned notes in the window: the row menu's Pin Note and Unpin Note, the Pinned heading at the
//! top of the list, and the pin kept in the notes folder.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rune::Runtime;

use super::*;
use crate::test_support::{app_window, settle};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-app-pins-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    /// Writes a note last changed `days` days before the scene clock.
    fn note(&self, name: &str, text: &str, days: u64) {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        let at = dates::Clock::scene().wall() - Duration::from_secs(days * 86_400);
        let f = fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(at).unwrap();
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
    assert!(matches!(s.disk, Disk::Open(_)), "folder opened");
    s
}

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.on_key = Some(on_key);
    settle(&mut rt, 30);
    rt
}

fn three(dir: &TempDir) {
    dir.note("Lisbon.md", "Lisbon\n\nflights\n", 0);
    dir.note("Groceries.md", "Groceries\n\n- [ ] milk\n", 1);
    dir.note("Old.md", "Old\n\nsong lyrics\n", 900);
}

fn id_of(s: &State, title: &str) -> NoteId {
    s.notes
        .iter()
        .find(|n| n.title() == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("no note titled {title}"))
}

fn titles(s: &State) -> Vec<String> {
    s.notes.iter().map(|n| n.title()).collect()
}

/// Picks `item` in note `id`'s row menu, as a right-click then a click would.
fn pick(s: &mut State, id: NoteId, item: &str) {
    let mut rt = rt(std::mem::take(s));
    rt.update(|s, tx| trash_view::pick_note_menu(s, id, Some(item), tx));
    *s = std::mem::take(&mut rt.state);
}

#[test]
fn pin_note_moves_it_under_pinned_and_keeps_it_there_after_reopening() {
    let dir = TempDir::new();
    three(&dir);
    let mut s = window(&dir);
    let old = id_of(&s, "Old");
    pick(&mut s, old, "pin");
    assert_eq!(titles(&s), ["Old", "Lisbon", "Groceries"]);
    assert!(s.notes.iter().next().is_some_and(|n| n.pinned));
    // The note's file isn't touched.
    assert_eq!(
        fs::read_to_string(dir.0.join("Old.md")).unwrap(),
        "Old\n\nsong lyrics\n"
    );
    let rt = rt(s);
    assert!(
        !rt.find_all_by_role_in("list", "heading", "Pinned, 1 note")
            .is_empty()
    );
    let y = |key: &str| rt.find(&format!("list/{key}")).unwrap().1;
    assert!(y("group-pinned") < y(&old.key()));
    assert!(y(&old.key()) < y("group-today"));
    drop(rt);

    // Opened again, the pin is still there.
    let s = window(&dir);
    assert_eq!(titles(&s), ["Old", "Lisbon", "Groceries"]);
    assert_eq!(s.notes.open().title(), "Old", "the top note opens");
}

#[test]
fn unpin_note_puts_it_back_by_date() {
    let dir = TempDir::new();
    three(&dir);
    let mut s = window(&dir);
    let groceries = id_of(&s, "Groceries");
    pick(&mut s, groceries, "pin");
    assert_eq!(titles(&s), ["Groceries", "Lisbon", "Old"]);
    pick(&mut s, groceries, "unpin");
    assert_eq!(titles(&s), ["Lisbon", "Groceries", "Old"]);
    let s = window(&dir);
    assert!(s.notes.iter().all(|n| !n.pinned));
    let rt = rt(s);
    assert!(rt.find("list/group-pinned").is_none());
}

#[test]
fn the_menu_offers_unpin_on_a_pinned_note() {
    let mut s = State::default();
    with_notes(&mut s);
    let groceries = id_of(&s, "Groceries");
    assert!(s.set_pinned(groceries, true));
    assert!(!s.set_pinned(groceries, true), "already pinned");
    let mut rt = rt(s);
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
    assert_eq!(ids, ["unpin", "duplicate", "delete"]);
    // Unpin, picked from the menu.
    rt.resolve_popup(Some("unpin")).expect("picked");
    assert!(rt.state.notes.iter().all(|n| !n.pinned));
}

#[test]
fn the_menu_offers_pin_on_a_note_that_isnt() {
    let mut s = State::default();
    with_notes(&mut s);
    let groceries = id_of(&s, "Groceries");
    let mut rt = rt(s);
    let at = rune::PointerPress { x: 100.0, y: 200.0 };
    rt.update(|s, tx| trash_view::note_menu(s, groceries, at, tx));
    let menu = rt.popup_menu().expect("the row's menu opens").clone();
    assert!(
        matches!(&menu.entries()[0], rune::PopupEntry::Item(i) if i.id() == "pin"),
        "{:?}",
        menu.entries()
    );
    rt.resolve_popup(Some("pin")).expect("picked");
    assert_eq!(rt.state.notes.iter().next().map(|n| n.id), Some(groceries));
}

#[test]
fn notes_kept_in_memory_pin_too_and_the_rest_go_under_notes() {
    let mut s = State::default();
    with_notes(&mut s);
    let reading = id_of(&s, "Reading list");
    assert!(s.set_pinned(reading, true));
    assert_eq!(s.notes.iter().next().map(|n| n.id), Some(reading));
    let rt = rt(s);
    assert!(
        !rt.find_all_by_role_in("list", "heading", "Pinned, 1 note")
            .is_empty()
    );
    assert!(
        !rt.find_all_by_role_in("list", "heading", "Notes, 4 notes")
            .is_empty()
    );
}

#[test]
fn a_note_pinned_before_it_has_a_file_keeps_the_pin_once_typed() {
    let dir = TempDir::new();
    three(&dir);
    let mut s = window(&dir);
    s.new_note();
    let id = s.notes.open_id();
    assert!(s.set_pinned(id, true));
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.insert("Pinned idea");
    let now = Instant::now();
    s.sync(now);
    s.save(now + Duration::from_secs(5), true);
    assert!(s.notes.open().file.is_some(), "it has a file now");
    let s = window(&dir);
    assert_eq!(titles(&s)[0], "Pinned idea");
    assert!(s.notes.iter().next().is_some_and(|n| n.pinned));
}

#[test]
fn a_pin_that_cant_be_saved_leaves_the_note_as_it_was() {
    let dir = TempDir::new();
    three(&dir);
    let mut s = window(&dir);
    let old = id_of(&s, "Old");
    // A folder where the registry file should be: saving it fails.
    let registry = dir.0.join(".mindmirror").join("notes.json");
    fs::remove_file(&registry).unwrap();
    fs::create_dir_all(registry.join("blocked")).unwrap();
    assert!(!s.set_pinned(old, true));
    assert!(s.notes.iter().all(|n| !n.pinned));
    assert_eq!(titles(&s), ["Lisbon", "Groceries", "Old"]);
    let said = s
        .status
        .as_ref()
        .map(|st| st.text.clone())
        .unwrap_or_default();
    assert!(said.starts_with("Couldn't pin “Old”"), "{said}");
}

#[test]
fn shift_f10_on_a_focused_row_opens_its_menu_with_pin_note() {
    let mut s = State::default();
    with_notes(&mut s);
    let groceries = id_of(&s, "Groceries");
    let mut rt = rt(s);
    rt.focus_by_role_in("list", "option", "Groceries");
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent {
        key: rune::Key::Function(10),
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    rt.frame(1.0 / 60.0);
    let menu = rt
        .popup_menu()
        .expect("the row's menu opens from the keyboard")
        .clone();
    assert!(
        matches!(&menu.entries()[0], rune::PopupEntry::Item(i) if i.id() == "pin"),
        "{:?}",
        menu.entries()
    );
    rt.resolve_popup(Some("pin")).expect("picked");
    assert_eq!(rt.state.notes.iter().next().map(|n| n.id), Some(groceries));
}

#[test]
fn pinned_notes_keep_their_order_after_reopening() {
    let dir = TempDir::new();
    three(&dir);
    let mut s = window(&dir);
    for title in ["Groceries", "Old", "Lisbon"] {
        let id = id_of(&s, title);
        assert!(s.set_pinned(id, true));
    }
    assert_eq!(titles(&s), ["Lisbon", "Old", "Groceries"]);
    let s = window(&dir);
    assert_eq!(
        titles(&s),
        ["Lisbon", "Old", "Groceries"],
        "the latest pin first"
    );
}
