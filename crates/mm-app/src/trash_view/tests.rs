//! Delete and Recently Deleted on a real notes folder: each test gets its own temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use rune::{Key, KeyEvent, KeyPlatform, Mods, Runtime};

use super::*;
use crate::test_support::{self, app_window, cmd};
use crate::{on_key, poll};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-app-trash-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }

    /// The trash folders, by name.
    fn bins(&self) -> Vec<PathBuf> {
        match fs::read_dir(self.0.join(".mindmirror/trash")) {
            Ok(d) => d.map(|e| e.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rt(dir: &TempDir) -> Runtime<State> {
    let s = State {
        disk: Disk::Closed {
            root: dir.path().to_owned(),
            named: true,
        },
        ..State::default()
    };
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    assert!(matches!(rt.state.disk, Disk::Open(_)), "folder opened");
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 30);
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    test_support::key(rt, key, mods, 30);
}

fn titles(rt: &Runtime<State>) -> Vec<String> {
    let mut t: Vec<String> = rt.state.notes.iter().map(|n| n.title()).collect();
    t.sort();
    t
}

fn id_of(rt: &Runtime<State>, title: &str) -> NoteId {
    rt.state
        .notes
        .iter()
        .find(|n| n.title() == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("no note titled {title}"))
}

/// Opens the note `title` and puts the list's focus on its row, as clicking it in the list does.
fn focus_row(rt: &mut Runtime<State>, title: &str) {
    let id = id_of(rt, title);
    rt.state.select(id);
    rt.focus_by_role_in("list", "option", title);
    settle(rt);
}

fn store_of(dir: &TempDir) -> mm_store::Store {
    mm_store::Store::open(dir.path()).unwrap()
}

#[test]
fn cmd_backspace_in_the_list_moves_the_note_to_recently_deleted() {
    let dir = TempDir::new();
    dir.write("Groceries.md", "Groceries\n\n- [ ] oat milk\n");
    dir.write("Reading list.md", "Reading list\n");
    let mut rt = rt(&dir);
    assert!(
        rt.find("recently-deleted").is_none(),
        "no row while the trash is empty"
    );

    focus_row(&mut rt, "Groceries");
    key(&mut rt, Key::Backspace, cmd());

    assert_eq!(titles(&rt), ["Reading list"]);
    assert!(!dir.has("Groceries.md"));
    let bins = dir.bins();
    assert_eq!(bins.len(), 1);
    assert_eq!(
        fs::read_to_string(bins[0].join("Groceries.md")).unwrap(),
        "Groceries\n\n- [ ] oat milk\n"
    );
    assert!(rt.find("recently-deleted").is_some(), "the row shows up");
    assert_eq!(rt.state.trash.count, 1);
    assert_eq!(rt.state.notes.open().title(), "Reading list");
    assert_eq!(dir.read("Reading list.md"), "Reading list\n");
}

#[test]
fn plain_backspace_in_the_list_deletes_nothing() {
    let dir = TempDir::new();
    dir.write("Groceries.md", "Groceries\n");
    let mut rt = rt(&dir);
    focus_row(&mut rt, "Groceries");
    key(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(titles(&rt), ["Groceries"]);
    assert!(dir.bins().is_empty());
}

#[test]
fn typing_not_saved_yet_goes_to_the_trash_with_the_note() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    let mut rt = rt(&dir);
    rt.click("note");
    settle(&mut rt);
    rt.key(KeyEvent {
        key: Key::End,
        mods: cmd(),
    });
    key(&mut rt, Key::Text("\nmore".into()), Mods::default());
    // Straight away, before autosave's wait is up.
    let id = rt.state.notes.open_id();
    assert!(rt.state.delete_note(id));
    let bins = dir.bins();
    assert_eq!(
        fs::read_to_string(bins[0].join("Plan.md")).unwrap(),
        "Plan\nmore\n"
    );
}

#[test]
fn the_menus_delete_and_recover() {
    let dir = TempDir::new();
    dir.write("Groceries.md", "Groceries\n");
    dir.write("Reading list.md", "Reading list\n");
    let mut rt = rt(&dir);
    let id = id_of(&rt, "Groceries");
    let mut tx = rune::Tx::default();
    // Dismissing the menu does nothing.
    pick_note_menu(&mut rt.state, id, None, &mut tx);
    assert_eq!(titles(&rt), ["Groceries", "Reading list"]);
    pick_note_menu(&mut rt.state, id, Some("delete"), &mut tx);
    assert_eq!(titles(&rt), ["Reading list"]);

    rt.state.show_trash(true);
    pick_deleted_menu(&mut rt.state, 0, Some("recover"), &mut tx);
    assert_eq!(titles(&rt), ["Groceries", "Reading list"]);
    assert_eq!(dir.read("Groceries.md"), "Groceries\n");
    assert!(!rt.state.trash.shown);
}

#[test]
fn recover_brings_back_the_text_images_history_and_id() {
    let dir = TempDir::new();
    let (file, img) = {
        let mut store = store_of(&dir);
        let file = store.create("Lisbon", "").unwrap().id;
        let img = store.add_asset(&file, "sea.png", b"png").unwrap();
        store
            .overwrite(&file, &format!("Lisbon\n\n{}\n", img.image_markdown()))
            .unwrap();
        store
            .history(&file)
            .unwrap()
            .append(&mm_store::HistoryEvent::new("ask", serde_json::json!("hi")))
            .unwrap();
        (file, img)
    };
    let text = dir.read("Lisbon.md");
    let mut rt = rt(&dir);
    focus_row(&mut rt, "Lisbon");
    key(&mut rt, Key::Backspace, cmd());
    assert!(!dir.has("Lisbon.assets"));

    rt.click("recently-deleted");
    settle(&mut rt);
    assert!(rt.state.trash.shown);
    assert!(rt.find("deleted-list/deleted-0").is_some());
    assert!(rt.find("trash-banner").is_some());
    assert_eq!(rt.state.trash.editor.to_markdown(), text, "shown as it was");

    rt.click("recover");
    settle(&mut rt);
    assert!(!rt.state.trash.shown);
    assert_eq!(rt.state.notes.open().title(), "Lisbon");
    assert_eq!(rt.state.notes.open().file.as_ref(), Some(&file));
    assert_eq!(dir.read("Lisbon.md"), text);
    assert_eq!(fs::read(&img.path).unwrap(), b"png");
    let store = store_of(&dir);
    assert_eq!(
        store.history(&file).unwrap().read().unwrap().events.len(),
        1
    );
    assert!(store.trashed().unwrap().is_empty());
    assert!(rt.find("recently-deleted").is_none());
    // Typing in it saves to the same file again.
    rt.click("note");
    settle(&mut rt);
    key(&mut rt, Key::Text("X".into()), Mods::default());
    rt.state.quit();
    assert!(dir.read("Lisbon.md").contains('X'));
}

#[test]
fn a_recovered_note_whose_name_is_taken_gets_a_number_and_its_links_follow() {
    let dir = TempDir::new();
    {
        let mut store = store_of(&dir);
        let file = store.create("Trip", "").unwrap().id;
        let img = store.add_asset(&file, "a.png", b"png").unwrap();
        store
            .overwrite(&file, &format!("Trip\n\n{}\n", img.image_markdown()))
            .unwrap();
    }
    let mut rt = rt(&dir);
    focus_row(&mut rt, "Trip");
    key(&mut rt, Key::Backspace, cmd());
    // A new note takes the name meanwhile.
    rt.click("new-note");
    settle(&mut rt);
    key(&mut rt, Key::Text("Trip".into()), Mods::default());
    rt.state.quit();
    assert_eq!(dir.read("Trip.md"), "Trip\n");

    rt.state.show_trash(true);
    assert!(rt.state.recover());
    rt.state.quit();
    assert_eq!(dir.read("Trip.md"), "Trip\n", "the new note is untouched");
    assert_eq!(
        dir.read("Trip 2.md"),
        "Trip\n\n![a.png](Trip%202.assets/a.png)\n",
        "the link follows the renamed images folder"
    );
    assert!(dir.has("Trip 2.assets/a.png"));
    // The link fix is its own undo step.
    rt.state.notes.open_mut().editor.doc.undo();
    assert!(
        rt.state
            .notes
            .open()
            .editor
            .to_markdown()
            .contains("![a.png](Trip.assets/a.png)")
    );
}

#[test]
fn delete_forever_asks_first_and_cancel_keeps_the_note() {
    let dir = TempDir::new();
    dir.write("Old.md", "Old\n");
    dir.write("Keep.md", "Keep\n");
    let mut rt = rt(&dir);
    focus_row(&mut rt, "Old");
    key(&mut rt, Key::Backspace, cmd());
    rt.click("recently-deleted");
    settle(&mut rt);

    rt.click("delete-forever");
    settle(&mut rt);
    assert!(rt.find("confirm-delete").is_some());
    assert_eq!(dir.bins().len(), 1, "nothing gone yet");
    rt.click("cancel-delete");
    settle(&mut rt);
    assert!(rt.find("confirm-delete").is_none());
    assert_eq!(dir.bins().len(), 1);
    // Purging without the question changes nothing.
    assert!(!rt.state.purge());
    assert_eq!(dir.bins().len(), 1);

    // ⌘⌫ in the list asks too.
    rt.focus_by_role_in("deleted-list", "option", "Old");
    settle(&mut rt);
    key(&mut rt, Key::Backspace, cmd());
    assert!(rt.find("confirm-delete").is_some());
    rt.click("delete-forever-confirm");
    settle(&mut rt);
    assert!(dir.bins().is_empty(), "gone for good");
    assert!(rt.find("trash-empty").is_some());
    assert_eq!(rt.state.trash.count, 0);
    assert_eq!(dir.read("Keep.md"), "Keep\n");

    rt.click("back-to-notes");
    settle(&mut rt);
    assert!(!rt.state.trash.shown);
    assert!(rt.find("recently-deleted").is_none());
    assert_eq!(titles(&rt), ["Keep"]);
}

#[test]
fn a_deleted_note_is_read_only_and_never_written() {
    let dir = TempDir::new();
    dir.write("Old.md", "Old\n\n- [ ] task\n");
    dir.write("Keep.md", "Keep\n");
    let mut rt = rt(&dir);
    focus_row(&mut rt, "Old");
    key(&mut rt, Key::Backspace, cmd());
    rt.state.show_trash(true);
    settle(&mut rt);
    let bin = dir.bins().remove(0);
    let before = fs::read_to_string(bin.join("Old.md")).unwrap();

    // Even if something gets a change into the copy, the next frame puts it back.
    rt.state.trash.editor.doc.set_caret(0);
    rt.state.trash.editor.doc.insert("typed ");
    settle(&mut rt);
    assert_eq!(rt.state.trash.editor.to_markdown(), before);
    rt.state.quit();
    assert_eq!(fs::read_to_string(bin.join("Old.md")).unwrap(), before);
    assert_eq!(dir.read("Keep.md"), "Keep\n");
}

#[test]
fn deleted_notes_are_listed_newest_first_and_the_arrows_move_through_them() {
    let dir = TempDir::new();
    dir.write("A.md", "A\n");
    dir.write("B.md", "B\n");
    dir.write("C.md", "C\n");
    let mut rt = rt(&dir);
    for t in ["A", "B"] {
        focus_row(&mut rt, t);
        key(&mut rt, Key::Backspace, cmd());
        std::thread::sleep(Duration::from_millis(5));
    }
    rt.click("recently-deleted");
    settle(&mut rt);
    let listed: Vec<&str> = rt
        .state
        .trash
        .items
        .iter()
        .map(|i| i.title.as_str())
        .collect();
    assert_eq!(listed, ["B", "A"]);
    rt.focus_by_role_in("deleted-list", "option", "B");
    settle(&mut rt);
    key(&mut rt, Key::Down, Mods::default());
    assert_eq!(rt.state.trash.open, 1);
    assert_eq!(rt.state.trash.editor.to_markdown(), "A\n");
    key(&mut rt, Key::Up, Mods::default());
    assert_eq!(rt.state.trash.open, 0);
    // New Note leaves Recently Deleted.
    rt.click("new-note");
    settle(&mut rt);
    assert!(!rt.state.trash.shown);
}

#[test]
fn deleting_the_last_note_leaves_an_empty_one() {
    let dir = TempDir::new();
    dir.write("Only.md", "Only\n");
    let mut rt = rt(&dir);
    focus_row(&mut rt, "Only");
    key(&mut rt, Key::Backspace, cmd());
    assert_eq!(rt.state.notes.iter().count(), 1);
    assert_eq!(rt.state.notes.open().title(), "New Note");
    assert!(rt.state.notes.open().file.is_none());
}

#[test]
fn a_note_changed_outside_goes_to_the_trash_as_it_is_on_disk() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    let mut rt = rt(&dir);
    dir.write("Plan.md", "Plan\nedited elsewhere\n");
    let id = id_of(&rt, "Plan");
    assert!(rt.state.delete_note(id));
    let bins = dir.bins();
    assert_eq!(
        fs::read_to_string(bins[0].join("Plan.md")).unwrap(),
        "Plan\nedited elsewhere\n"
    );
}

#[test]
fn notes_kept_in_memory_are_never_deleted_with_their_text() {
    let mut s = State {
        notes: crate::notes::Notes::from_markdown(&["Kept", ""]),
        ..State::default()
    };
    let kept = s.notes.iter().next().map(|n| n.id).unwrap();
    let empty = s.notes.iter().nth(1).map(|n| n.id).unwrap();
    assert!(!s.delete_note(kept));
    assert!(
        s.status.as_ref().is_some_and(|st| st.text.contains("Kept")),
        "the sidebar says why"
    );
    assert_eq!(s.notes.iter().count(), 2);
    // An empty note has nothing to lose.
    assert!(s.delete_note(empty));
    assert_eq!(s.notes.iter().count(), 1);
}

#[test]
fn the_deleted_label_counts_whole_days() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100 * 86_400);
    let ago = |s: u64| now - Duration::from_secs(s);
    assert_eq!(deleted_label(ago(60), now), "Today");
    assert_eq!(deleted_label(ago(86_400 + 5), now), "Yesterday");
    assert_eq!(deleted_label(ago(12 * 86_400), now), "12 days ago");
    // A clock that went back reads as today.
    assert_eq!(deleted_label(now + Duration::from_secs(10), now), "Today");
}

#[test]
fn the_scenes_render() {
    for (name, scene) in [
        ("deleted", Scene::Notes),
        ("trash", Scene::Trash),
        ("confirm", Scene::Confirm),
    ] {
        let mut s = State::default();
        super::scene(&mut s, false, scene);
        assert!(matches!(s.disk, Disk::Open(_)), "{name}: folder opened");
        assert_eq!(s.trash.count, 3, "{name}");
        assert_eq!(s.trash.shown, scene != Scene::Notes, "{name}");
        assert_eq!(s.trash.confirm, scene == Scene::Confirm, "{name}");
        if let Disk::Open(lib) = &s.disk {
            let _ = fs::remove_dir_all(lib.root());
        }
    }
}

#[test]
fn cmd_backspace_deletes_the_focused_row_not_the_open_note() {
    let dir = TempDir::new();
    dir.write("Open.md", "Open\n");
    dir.write("Focused.md", "Focused\n");
    let mut rt = rt(&dir);
    let open = id_of(&rt, "Open");
    rt.state.select(open);
    rt.focus_by_role_in("list", "option", "Focused");
    settle(&mut rt);
    key(&mut rt, Key::Backspace, cmd());
    assert_eq!(titles(&rt), ["Open"]);
    assert!(dir.has("Open.md"));
    assert!(!dir.has("Focused.md"));
}

#[test]
fn cmd_backspace_while_typing_in_the_note_deletes_nothing() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n\nsome words\n");
    let mut rt = rt(&dir);
    rt.click("note");
    settle(&mut rt);
    assert!(rt.state.notes.open().editor.doc.focused);
    key(&mut rt, Key::Backspace, cmd());
    assert_eq!(titles(&rt), ["Plan"]);
    assert!(dir.bins().is_empty());
    assert!(dir.has("Plan.md"));
}

#[test]
fn a_delete_whose_registry_save_fails_keeps_the_note_and_its_saving() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    let mut rt = rt(&dir);
    // A folder where the registry file goes makes its save fail.
    let registry = dir.path().join(".mindmirror/notes.json");
    let _ = fs::remove_file(&registry);
    fs::create_dir_all(&registry).unwrap();
    let id = id_of(&rt, "Plan");
    assert!(!rt.state.delete_note(id));
    assert_eq!(titles(&rt), ["Plan"]);
    assert!(dir.has("Plan.md"));
    assert!(dir.bins().is_empty());
    assert!(
        rt.state
            .status
            .as_ref()
            .is_some_and(|st| st.text.contains("Couldn't delete")),
        "the sidebar says so"
    );
    // Typing in it still saves.
    rt.click("note");
    settle(&mut rt);
    key(&mut rt, Key::Text("Z".into()), Mods::default());
    rt.state.quit();
    assert!(dir.read("Plan.md").contains('Z'));
}

#[test]
fn recently_deleted_and_the_history_view_take_turns_on_the_page() {
    let dir = TempDir::new();
    dir.write("A.md", "A\n");
    dir.write("B.md", "B\n");
    let mut rt = rt(&dir);
    let a = id_of(&rt, "A");
    rt.state.select(a);
    rt.state.toggle_history();
    assert!(rt.state.history_view.is_some());
    // Deleting the note whose history is showing closes the view.
    assert!(rt.state.delete_note(a));
    assert!(rt.state.history_view.is_none());
    rt.state.toggle_history();
    rt.state.show_trash(true);
    assert!(
        rt.state.history_view.is_none(),
        "opening the trash closes the history"
    );
    rt.state.toggle_history();
    assert!(
        !rt.state.trash.shown,
        "opening the history leaves the trash"
    );
    settle(&mut rt);
    assert!(rt.find("trash-page").is_none());
}

/// Asks from the end of the open note, with no agent behind it. Returns the answer's id.
fn ask_from_end(s: &mut State) -> String {
    s.asks = crate::ask::Asks::new(Box::new(|_| Box::new(crate::ask::NullLink)));
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    assert!(s.ask(), "asked");
    let id = s.asks.answers.keys().next().cloned().expect("an answer");
    assert!(s.asks.answers[&id].status.in_flight());
    id
}

#[test]
fn deleting_a_note_while_an_answer_is_coming_in_stops_it_and_its_history_goes_along() {
    let dir = TempDir::new();
    dir.write("Trip.md", "Trip\n\nWhat should I pack?\n");
    let mut rt = rt(&dir);
    let note = id_of(&rt, "Trip");
    let file = rt.state.notes.open().file.clone().expect("on disk");
    let answer = ask_from_end(&mut rt.state);
    assert!(rt.state.delete_note(note));
    assert!(
        !rt.state.asks.answers[&answer].status.in_flight(),
        "the answer was stopped"
    );
    let bins = dir.bins();
    let history = fs::read_to_string(bins[0].join(format!("{file}.jsonl"))).unwrap();
    assert!(
        history.contains("\"ask\""),
        "the ask is in the history: {history}"
    );
    assert!(history.contains("\"end\""), "so is its end: {history}");
    // Recovered, the note brings that history back.
    rt.state.show_trash(true);
    assert!(rt.state.recover());
    let store = store_of(&dir);
    assert!(store.history(&file).unwrap().read().unwrap().events.len() >= 2);
}

#[test]
fn a_refused_delete_leaves_answers_coming_in_alone() {
    let mut s = State {
        notes: crate::notes::Notes::from_markdown(&["Trip\n\nWhat should I pack?\n"]),
        ..State::default()
    };
    let note = s.notes.open_id();
    let answer = ask_from_end(&mut s);
    // Notes kept in memory with text are never deleted.
    assert!(!s.delete_note(note));
    assert!(
        s.asks.answers[&answer].status.in_flight(),
        "still coming in"
    );
    let said = s
        .status
        .as_ref()
        .map(|st| st.text.clone())
        .unwrap_or_default();
    assert!(!said.contains("stopped"), "{said}");
}
