//! Folders in the window: New Folder makes a real folder in the notes folder and lists it in the
//! sidebar; Move to Folder moves a note's file and assets there; links, renames, Recently Deleted
//! and @mentions keep working for notes in folders.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use rune::{Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::folders::View;
use crate::test_support::{app_window, in_tree};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-app-folders-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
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
        dark: Some(false),
        clock: Some(dates::Clock::scene()),
        ..State::default()
    };
    assert!(s.open_disk());
    s
}

fn runtime(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 1.0);
    rt.on_key = Some(on_key);
    rt.set_key_platform(rune::KeyPlatform::Mac);
    rt.frame(0.0);
    rt
}

fn id_of(s: &State, title: &str) -> NoteId {
    s.notes
        .iter()
        .find(|n| n.title() == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("no note titled {title}"))
}

fn note<'a>(s: &'a State, title: &str) -> &'a notes::Note {
    let id = id_of(s, title);
    s.notes.iter().find(|n| n.id == id).unwrap()
}

fn flush(s: &mut State) {
    let now = Instant::now();
    s.sync(now);
    s.save(now, true);
}

fn label_of(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.label.clone())
}

/// The list's rows, by title, top to bottom.
fn rows(s: &State) -> Vec<String> {
    let shown = s.shown();
    s.notes
        .iter()
        .filter(|n| shown.as_ref().is_none_or(|f| f.contains(&n.id)))
        .map(|n| n.title())
        .collect()
}

fn move_item(s: &State, folder: &str) -> String {
    assert!(
        s.folders.names.iter().any(|f| f == folder),
        "no folder {folder}"
    );
    format!("{}{folder}", folders::MOVE_IN)
}

fn shift_cmd(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            cmd: true,
            logo: true,
            shift: true,
            ..Mods::default()
        },
    }
}

#[test]
fn notes_in_subfolders_load_with_their_folder_and_the_sidebar_lists_the_folders() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    dir.write("Work/Plan.md", "Plan\n");
    fs::create_dir_all(dir.0.join("Empty")).unwrap();
    let s = window(&dir);
    assert_eq!(note(&s, "Plan").folder.as_deref(), Some("Work"));
    assert_eq!(note(&s, "Top").folder, None);
    assert_eq!(s.folders.names, ["Empty", "Work"]);
    let rt = runtime(s);
    assert_eq!(
        label_of(&rt, "folder-all").as_deref(),
        Some("All Notes, 2 notes")
    );
    assert_eq!(
        label_of(&rt, "folder-top").as_deref(),
        Some("Notes, 1 note")
    );
    assert_eq!(label_of(&rt, "folder-0").as_deref(), Some("Empty, 0 notes"));
    assert_eq!(label_of(&rt, "folder-1").as_deref(), Some("Work, 1 note"));
}

#[test]
fn without_folders_the_sidebar_shows_no_folder_list() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    let rt = runtime(window(&dir));
    assert!(!in_tree(&rt, "folders"));
}

#[test]
fn new_folder_from_the_keyboard_makes_a_real_folder_and_shows_it() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    let mut rt = runtime(window(&dir));
    rt.key(shift_cmd('n'));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folders.draft.is_some(), "⇧⌘N starts a new folder");
    assert!(in_tree(&rt, folders::NEW_FIELD), "⇧⌘N opens the name field");
    for c in "Trips".chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
    }
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(dir.0.join("Trips").is_dir(), "a real folder on disk");
    assert_eq!(rt.state.folders.names, ["Trips"]);
    assert_eq!(rt.state.folders.view, View::In("Trips".into()));
    assert!(!in_tree(&rt, folders::NEW_FIELD));
    // The empty folder opens a new note there; typing gives it a file in the folder.
    let mut s = std::mem::take(&mut rt.state);
    assert_eq!(s.notes.open().folder.as_deref(), Some("Trips"));
    s.notes.open_mut().editor.doc.insert("Lisbon");
    flush(&mut s);
    assert_eq!(dir.read("Trips/Lisbon.md"), "Lisbon\n");
    assert!(!dir.0.join("Lisbon.md").exists());
}

#[test]
fn a_taken_folder_name_keeps_the_field_and_says_why() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.0.join("Ideas")).unwrap();
    let mut s = window(&dir);
    assert!(s.start_new_folder(None));
    s.folders.draft = Some(rune::TextEdit::new("ideas"));
    assert!(!s.finish_new_folder());
    assert!(s.folders.draft.is_some());
    let status = s
        .status
        .as_ref()
        .map(|st| st.text.clone())
        .unwrap_or_default();
    assert!(status.contains("already taken"), "{status}");
    s.cancel_new_folder();
    assert!(s.folders.draft.is_none());
}

#[test]
fn a_folder_view_lists_its_notes_and_new_notes_go_in_it() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Home/Chores.md", "Chores\n");
    let mut s = window(&dir);
    s.show_folder(View::In("Work".into()));
    assert_eq!(rows(&s), ["Plan"]);
    assert_eq!(
        s.notes.open().title(),
        "Plan",
        "the folder's first note opens"
    );
    s.show_folder(View::Top);
    assert_eq!(rows(&s), ["Top"]);
    s.show_folder(View::In("Home".into()));
    s.new_note();
    s.notes.open_mut().editor.doc.insert("Laundry");
    flush(&mut s);
    assert_eq!(dir.read("Home/Laundry.md"), "Laundry\n");
    let mut shown = rows(&s);
    shown.sort();
    assert_eq!(shown, ["Chores", "Laundry"]);
    s.show_folder(View::All);
    assert_eq!(rows(&s).len(), 4);
}

#[test]
fn move_to_folder_moves_the_file_and_assets_and_every_link_follows() {
    let dir = TempDir::new();
    dir.write(
        "Plan.md",
        "Plan\n\n![sea](Plan.assets/sea.png) and [Top](Top.md)\n",
    );
    dir.write("Plan.assets/sea.png", "png");
    dir.write(
        "Top.md",
        "Top\n\nSee [Plan](Plan.md) and [sea](Plan.assets/sea.png)\n",
    );
    dir.write("Home/Other.md", "Other\n\nSee [Plan](../Plan.md)\n");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let s = window(&dir);
    let top_date = note(&s, "Top").edited;
    let plan = id_of(&s, "Plan");
    let item = move_item(&s, "Work");
    let mut rt = runtime(s);
    rt.update(|s, tx| trash_view::pick_note_menu(s, plan, Some(&item), tx));
    let mut s = std::mem::take(&mut rt.state);
    flush(&mut s);
    assert!(!dir.0.join("Plan.md").exists());
    assert!(dir.0.join("Work/Plan.assets/sea.png").is_file());
    let moved = dir.read("Work/Plan.md");
    assert!(moved.contains("](Plan.assets/sea.png)"), "{moved}");
    assert!(moved.contains("[Top](../Top.md)"), "{moved}");
    let top = dir.read("Top.md");
    assert!(top.contains("[Plan](Work/Plan.md)"), "{top}");
    assert!(top.contains("[sea](Work/Plan.assets/sea.png)"), "{top}");
    let other = dir.read("Home/Other.md");
    assert!(other.contains("[Plan](../Work/Plan.md)"), "{other}");
    // Same note, same id, now in Work; the others keep their dates and places.
    assert_eq!(note(&s, "Plan").id, plan);
    assert_eq!(note(&s, "Plan").folder.as_deref(), Some("Work"));
    assert_eq!(note(&s, "Top").edited, top_date);
    // The link edit in Top is one undoable change.
    let top_id = id_of(&s, "Top");
    s.select(top_id);
    s.notes.open_mut().editor.doc.undo();
    assert!(
        s.notes
            .open()
            .editor
            .to_markdown()
            .contains("[Plan](Plan.md)"),
        "{}",
        s.notes.open().editor.to_markdown()
    );
}

#[test]
fn a_move_into_a_folder_with_that_name_numbers_the_note_and_its_links() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n\n![sea](Plan.assets/sea.png)\n");
    dir.write("Plan.assets/sea.png", "png");
    dir.write("Work/Plan.md", "Plan\n\nthe other one\n");
    dir.write("Top.md", "Top\n\n[Plan](Plan.md)\n");
    let mut s = window(&dir);
    let plan = s
        .notes
        .iter()
        .find(|n| n.title() == "Plan" && n.folder.is_none())
        .unwrap()
        .id;
    assert!(s.move_note(plan, Some("Work".into())));
    flush(&mut s);
    assert_eq!(dir.read("Work/Plan.md"), "Plan\n\nthe other one\n");
    let moved = dir.read("Work/Plan 2.md");
    assert!(moved.contains("](Plan%202.assets/sea.png)"), "{moved}");
    assert!(dir.0.join("Work/Plan 2.assets/sea.png").is_file());
    assert!(dir.read("Top.md").contains("[Plan](Work/Plan%202.md)"));
}

#[test]
fn moving_back_out_of_a_folder_puts_it_at_the_top() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    let s = window(&dir);
    let plan = id_of(&s, "Plan");
    let mut rt = runtime(s);
    rt.update(|s, tx| trash_view::pick_note_menu(s, plan, Some("move-top"), tx));
    assert_eq!(dir.read("Plan.md"), "Plan\n");
    assert!(!dir.0.join("Work/Plan.md").exists());
    let s = std::mem::take(&mut rt.state);
    assert_eq!(note(&s, "Plan").folder, None);
    assert!(dir.0.join("Work").is_dir(), "the folder stays");
}

#[test]
fn new_folder_under_move_to_folder_makes_it_and_moves_the_note() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    let mut rt = runtime(s);
    rt.update(|s, tx| trash_view::pick_note_menu(s, plan, Some("move-new"), tx));
    assert!(rt.state.folders.draft.is_some());
    s = std::mem::take(&mut rt.state);
    s.folders.draft = Some(rune::TextEdit::new("Work"));
    assert!(s.finish_new_folder());
    assert_eq!(dir.read("Work/Plan.md"), "Plan\n");
    assert_eq!(note(&s, "Plan").folder.as_deref(), Some("Work"));
}

#[test]
fn the_move_menu_lists_the_other_folders() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    fs::create_dir_all(dir.0.join("Home")).unwrap();
    let s = window(&dir);
    let menu = folders::move_menu(&s, id_of(&s, "Plan")).unwrap();
    let titles: Vec<String> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            rune::PopupEntry::Item(i) => Some(i.title().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["Notes", "Home", "New Folder…"]);
}

#[test]
fn renaming_a_note_in_a_folder_keeps_it_there_and_links_follow() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n\n[Plan](Work/Plan.md)\n");
    dir.write("Work/Next.md", "Next\n\n[Plan](Plan.md)\n");
    let mut s = window(&dir);
    s.show_folder(View::In("Work".into()));
    s.new_note();
    s.notes.open_mut().editor.doc.insert("Plan");
    flush(&mut s);
    assert_eq!(dir.read("Work/Plan.md"), "Plan\n");
    // Typing a new first line renames the file, in its folder.
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_selection(0, 4);
    doc.insert("Roadmap");
    flush(&mut s);
    flush(&mut s);
    assert_eq!(dir.read("Work/Roadmap.md"), "Roadmap\n");
    assert!(!dir.0.join("Roadmap.md").exists());
    assert!(dir.read("Top.md").contains("[Plan](Work/Roadmap.md)"));
    assert!(dir.read("Work/Next.md").contains("[Plan](Roadmap.md)"));
}

#[test]
fn a_note_deleted_from_a_folder_recovers_into_it_even_if_the_folder_went() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n\n![sea](Plan.assets/sea.png)\n");
    dir.write("Work/Plan.assets/sea.png", "png");
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    assert!(s.delete_note(plan));
    assert!(!dir.0.join("Work/Plan.md").exists());
    fs::remove_dir_all(dir.0.join("Work")).unwrap();
    s.show_trash(true);
    s.select_deleted(0);
    assert!(s.recover());
    assert_eq!(
        dir.read("Work/Plan.md"),
        "Plan\n\n![sea](Plan.assets/sea.png)\n"
    );
    assert!(dir.0.join("Work/Plan.assets/sea.png").is_file());
    assert_eq!(s.notes.open().folder.as_deref(), Some("Work"));
    assert_eq!(s.folders.names, ["Work"]);
}

#[test]
fn a_mention_of_a_note_still_finds_it_after_it_moves() {
    let dir = TempDir::new();
    dir.write("Trip plan.md", "Trip plan\n\nFly on the 4th.\n");
    fs::create_dir_all(dir.0.join("Travel")).unwrap();
    let mut s = window(&dir);
    let trip_file = note(&s, "Trip plan").file.clone().unwrap();
    dir.write(
        "Ask.md",
        &format!("Ask [@Trip plan](mindmirror:note/{trip_file})\n"),
    );
    // Reopen so Ask is read with its mention.
    s = window(&dir);
    let trip = id_of(&s, "Trip plan");
    assert!(s.move_note(trip, Some("Travel".into())));
    flush(&mut s);
    let ask = s
        .notes
        .iter()
        .find(|n| n.title().starts_with("Ask"))
        .unwrap()
        .id;
    s.select(ask);
    let found = mentioned(&s, 0);
    let text = found.notes.values().next().expect("the mention is found");
    assert!(text.markdown.contains("Fly on the 4th."));
    let path = text.path.clone().unwrap();
    assert!(path.ends_with("Travel/Trip plan.md"), "{}", path.display());
    // The mention itself didn't change: it names the note by id.
    assert_eq!(
        dir.read("Ask.md"),
        format!("Ask [@Trip plan](mindmirror:note/{trip_file})\n")
    );
}

#[test]
fn links_from_a_note_in_a_folder_reach_the_notes_folder_but_not_beyond() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    dir.write("Work/Plan.md", "Plan\n");
    let _s = window(&dir);
    // A file next to the notes folder: there, but out of reach.
    let name = format!(
        "{}-outside.txt",
        dir.0.file_name().unwrap().to_string_lossy()
    );
    let outside = dir.0.parent().unwrap().join(&name);
    fs::write(&outside, "x").unwrap();
    let work = dir.0.join("Work");
    assert!(editor::attachments::resolve(Some(&work), "../Top.md").is_ok());
    assert!(editor::attachments::resolve(Some(&work), "Plan.md").is_ok());
    let beyond = editor::attachments::resolve(Some(&work), &format!("../../{name}"));
    let _ = fs::remove_file(&outside);
    assert!(beyond.is_err());
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no {key} on screen"))
        .rect
}

fn type_in(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
    }
}

fn enter(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn rename_folder_renames_it_on_disk_and_links_from_outside_follow() {
    let dir = TempDir::new();
    dir.write(
        "Work/Plan.md",
        "Plan\n\n![sea](Plan.assets/sea.png) and [Next](Next.md)\n",
    );
    dir.write("Work/Plan.assets/sea.png", "png");
    dir.write("Work/Next.md", "Next\n");
    dir.write(
        "Top.md",
        "Top\n\n[Plan](Work/Plan.md) and [sea](Work/Plan.assets/sea.png)\n",
    );
    dir.write("Home/Other.md", "Other\n\n[Plan](../Work/Plan.md)\n");
    let mut s = window(&dir);
    let top_date = note(&s, "Top").edited;
    s.show_folder(View::In("Work".into()));
    let mut rt = runtime(s);
    rt.update(|s, tx| folders::pick_folder_menu(s, "Work", Some("rename-folder"), tx));
    rt.frame(1.0 / 60.0);
    assert!(in_tree(&rt, folders::RENAME_FIELD));
    type_in(&mut rt, "Projects");
    enter(&mut rt);
    let mut s = std::mem::take(&mut rt.state);
    flush(&mut s);
    assert!(!dir.0.join("Work").exists());
    assert!(dir.0.join("Projects/Plan.assets/sea.png").is_file());
    // Links inside the folder are relative to it, so they're as they were.
    assert_eq!(
        dir.read("Projects/Plan.md"),
        "Plan\n\n![sea](Plan.assets/sea.png) and [Next](Next.md)\n"
    );
    let top = dir.read("Top.md");
    assert!(top.contains("[Plan](Projects/Plan.md)"), "{top}");
    assert!(top.contains("[sea](Projects/Plan.assets/sea.png)"), "{top}");
    assert!(
        dir.read("Home/Other.md")
            .contains("[Plan](../Projects/Plan.md)")
    );
    assert_eq!(note(&s, "Plan").folder.as_deref(), Some("Projects"));
    assert_eq!(
        note(&s, "Top").edited,
        top_date,
        "a link edit keeps the date"
    );
    assert_eq!(s.folders.view, View::In("Projects".into()));
    assert_eq!(s.folders.names, ["Home", "Projects"]);
}

#[test]
fn a_taken_name_keeps_the_rename_field_and_says_why() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    fs::create_dir_all(dir.0.join("Home")).unwrap();
    let mut s = window(&dir);
    assert!(s.start_rename_folder("Work"));
    if let Some((_, e)) = &mut s.folders.renaming {
        *e = rune::TextEdit::new("home");
    }
    assert!(!s.finish_rename_folder());
    assert!(s.folders.renaming.is_some());
    let status = s
        .status
        .as_ref()
        .map(|st| st.text.clone())
        .unwrap_or_default();
    assert!(status.contains("already taken"), "{status}");
    assert!(dir.0.join("Work").is_dir());
    s.cancel_rename_folder();
    assert!(s.folders.renaming.is_none());
}

#[test]
fn delete_folder_asks_then_moves_its_notes_to_recently_deleted() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Work/Next.md", "Next\n");
    let s = window(&dir);
    let mut rt = runtime(s);
    rt.update(|s, tx| folders::pick_folder_menu(s, "Work", Some("delete-folder"), tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        label_of(&rt, "delete-folder-confirm").as_deref(),
        Some("Delete “Work”? Its 2 notes go to Recently Deleted.")
    );
    assert!(
        dir.0.join("Work/Plan.md").is_file(),
        "nothing goes before the yes"
    );
    rt.click("delete-folder-ok");
    rt.frame(1.0 / 60.0);
    let mut s = std::mem::take(&mut rt.state);
    assert!(!dir.0.join("Work").exists());
    assert_eq!(rows(&s), ["Top"]);
    assert_eq!(s.trash.count, 2);
    assert!(s.folders.names.is_empty());
    // A note recovered from it brings the folder back.
    s.show_trash(true);
    s.select_deleted(0);
    assert!(s.recover());
    assert_eq!(s.folders.names, ["Work"]);
    assert_eq!(s.notes.open().folder.as_deref(), Some("Work"));
}

#[test]
fn cancel_keeps_the_folder_and_its_notes() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    let mut rt = runtime(window(&dir));
    rt.update(|s, tx| folders::pick_folder_menu(s, "Work", Some("delete-folder"), tx));
    rt.frame(1.0 / 60.0);
    rt.click("delete-folder-cancel");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folders.confirm_delete.is_none());
    assert_eq!(dir.read("Work/Plan.md"), "Plan\n");
}

#[test]
fn a_folder_with_other_files_keeps_them_and_says_so() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Work/budget.csv", "a,b\n");
    let mut s = window(&dir);
    assert!(!s.delete_folder("Work"));
    assert!(
        !dir.0.join("Work/Plan.md").exists(),
        "the note is in Recently Deleted"
    );
    assert_eq!(dir.read("Work/budget.csv"), "a,b\n");
    let status = s
        .status
        .as_ref()
        .map(|st| st.text.clone())
        .unwrap_or_default();
    assert!(status.contains("still holds other files"), "{status}");
    assert_eq!(s.folders.names, ["Work"]);
}

#[test]
fn dragging_a_note_onto_a_folder_moves_it_there() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](Plan.md)\n");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let s = window(&dir);
    let plan = id_of(&s, "Plan").key();
    let mut rt = runtime(s);
    let from = rect_of(&rt, &plan);
    let to = rect_of(&rt, "folder-0");
    rt.pointer_down(from[0] + 20.0, from[1] + from[3] * 0.5);
    rt.pointer_move(to[0] + 20.0, to[1] + to[3] * 0.5);
    rt.frame(0.05);
    assert_eq!(rt.state.folders.drop_on, Some(View::In("Work".into())));
    rt.pointer_up(to[0] + 20.0, to[1] + to[3] * 0.5);
    rt.frame(0.10);
    let mut s = std::mem::take(&mut rt.state);
    flush(&mut s);
    assert_eq!(dir.read("Work/Plan.md"), "Plan\n");
    assert!(dir.read("Top.md").contains("[Plan](Work/Plan.md)"));
    assert_eq!(s.folders.drop_on, None);
}

#[test]
fn dragging_onto_notes_moves_it_out_of_its_folder() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    let s = window(&dir);
    let plan = id_of(&s, "Plan").key();
    let mut rt = runtime(s);
    let from = rect_of(&rt, &plan);
    let to = rect_of(&rt, "folder-top");
    rt.pointer_down(from[0] + 20.0, from[1] + from[3] * 0.5);
    rt.pointer_move(to[0] + 20.0, to[1] + to[3] * 0.5);
    rt.frame(0.05);
    rt.pointer_up(to[0] + 20.0, to[1] + to[3] * 0.5);
    rt.frame(0.10);
    assert_eq!(dir.read("Plan.md"), "Plan\n");
}

#[test]
fn a_click_on_a_note_row_still_opens_it() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let s = window(&dir);
    let plan = id_of(&s, "Plan");
    let mut rt = runtime(s);
    rt.click(&plan.key());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.notes.open_id(), plan);
    assert!(dir.0.join("Plan.md").is_file());
}

#[test]
fn folders_made_or_removed_outside_show_after_a_while() {
    let dir = TempDir::new();
    dir.write("Top.md", "Top\n");
    fs::create_dir_all(dir.0.join("Old")).unwrap();
    let mut s = window(&dir);
    s.show_folder(View::In("Old".into()));
    fs::create_dir_all(dir.0.join("Made outside")).unwrap();
    fs::remove_dir(dir.0.join("Old")).unwrap();
    let mut rt = runtime(s);
    // Not read again yet.
    rt.update(|s, _| assert!(!s.poll_folders(Instant::now())));
    assert_eq!(rt.state.folders.names, ["Old"]);
    rt.update(|s, _| assert!(s.poll_folders(Instant::now() + folders::READ_EVERY)));
    assert_eq!(rt.state.folders.names, ["Made outside"]);
    assert_eq!(
        rt.state.folders.view,
        View::All,
        "the gone folder's view goes back to All Notes"
    );
}

#[test]
fn a_move_is_written_at_once_without_waiting_for_autosave() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n\n[Top](Top.md)\n");
    dir.write("Top.md", "Top\n\n[Plan](Plan.md)\n");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    assert!(s.move_note(plan, Some("Work".into())));
    // No flush here: the move wrote its link edits itself.
    assert!(dir.read("Work/Plan.md").contains("[Top](../Top.md)"));
    assert!(dir.read("Top.md").contains("[Plan](Work/Plan.md)"));
}

#[test]
fn a_file_mention_into_the_moved_notes_assets_follows_it() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    dir.write("Plan.assets/sea.png", "png");
    dir.write(
        "Top.md",
        "Top [@sea.png](mindmirror:file/Plan.assets/sea.png) and [@other.csv](mindmirror:file/other.csv)\n",
    );
    dir.write("other.csv", "a,b\n");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    assert!(s.move_note(plan, Some("Work".into())));
    let top = dir.read("Top.md");
    assert!(
        top.contains("(mindmirror:file/Work/Plan.assets/sea.png)"),
        "{top}"
    );
    assert!(
        top.contains("(mindmirror:file/other.csv)"),
        "the other mention stays: {top}"
    );
}

#[test]
fn a_kept_cards_image_follows_its_note_renamed_for_a_clash() {
    let card = |url: &str| {
        format!(
            r#"{{"version": "1.0", "createSurface": {{"surfaceId": "s", "components": [{{"id": "root", "component": "Image", "url": "{url}"}}]}}}}"#
        )
    };
    let dir = TempDir::new();
    dir.write(
        "Plan.md",
        &format!("Plan\n\n```a2ui\n{}\n```\n", card("Plan.assets/sea.png")),
    );
    dir.write("Plan.assets/sea.png", "png");
    dir.write("Work/Plan.md", "Plan\n");
    let mut s = window(&dir);
    let plan = s
        .notes
        .iter()
        .find(|n| n.title() == "Plan" && n.folder.is_none())
        .unwrap()
        .id;
    assert!(s.move_note(plan, Some("Work".into())));
    let moved = dir.read("Work/Plan 2.md");
    assert!(
        moved.contains("\"url\": \"Plan 2.assets/sea.png\""),
        "{moved}"
    );
    assert!(
        moved.contains("\"surfaceId\": \"s\""),
        "the rest of the card stays: {moved}"
    );
}

#[test]
fn a_kept_cards_path_that_would_need_dot_dot_is_left_as_it_was() {
    let dir = TempDir::new();
    let body = r#"{"version": "1.0", "createSurface": {"surfaceId": "s", "components": [{"id": "root", "component": "Image", "url": "Other.assets/x.png"}]}}"#;
    dir.write("Plan.md", &format!("Plan\n\n```a2ui\n{body}\n```\n"));
    dir.write("Other.md", "Other\n");
    dir.write("Other.assets/x.png", "png");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    assert!(s.move_note(plan, Some("Work".into())));
    let moved = dir.read("Work/Plan.md");
    assert!(moved.contains(r#""url": "Other.assets/x.png""#), "{moved}");
}

#[test]
fn a_move_leaves_web_and_mail_links_in_kept_cards_alone() {
    let dir = TempDir::new();
    let body = r#"{"version": "1.0", "createSurface": {"surfaceId": "s", "components": [{"id": "root", "component": "Link", "url": "mailto:ana@example.com"}, {"id": "b", "component": "Button", "action": {"openUrl": {"url": "https://example.com/a"}}}]}}"#;
    dir.write("Work/Plan.md", &format!("Plan\n\n```a2ui\n{body}\n```\n"));
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    assert!(s.move_note(plan, None));
    let moved = dir.read("Plan.md");
    assert!(moved.contains(body), "the card is unchanged: {moved}");
}

#[test]
fn a_move_changes_only_the_image_path_not_text_that_reads_the_same() {
    let dir = TempDir::new();
    let body = r#"{"version": "1.0", "createSurface": {"surfaceId": "s", "components": [{"id": "root", "component": "Column", "children": ["i", "t"]}, {"id": "i", "component": "Image", "url": "Plan.assets/sea.png"}, {"id": "t", "component": "Text", "text": "Plan.assets/sea.png"}]}}"#;
    dir.write("Plan.md", &format!("Plan\n\n```a2ui\n{body}\n```\n"));
    dir.write("Plan.assets/sea.png", "png");
    dir.write("Work/Plan.md", "Plan\n");
    let mut s = window(&dir);
    let plan = s
        .notes
        .iter()
        .find(|n| n.title() == "Plan" && n.folder.is_none())
        .unwrap()
        .id;
    assert!(s.move_note(plan, Some("Work".into())));
    let moved = dir.read("Work/Plan 2.md");
    assert!(
        moved.contains(r#""url": "Plan 2.assets/sea.png""#),
        "{moved}"
    );
    assert!(
        moved.contains(r#""text": "Plan.assets/sea.png""#),
        "the Text stays: {moved}"
    );
}

#[test]
fn the_move_menu_names_folders_by_name_not_place() {
    let dir = TempDir::new();
    dir.write("Plan.md", "Plan\n");
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    let menu = folders::move_menu(&s, plan).unwrap();
    let ids: Vec<String> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            rune::PopupEntry::Item(i) => Some(i.id().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["move-in:Work", "move-new"]);
    // A folder made before the pick moves the list; the pick still means Work.
    fs::create_dir_all(dir.0.join("Alpha")).unwrap();
    s.refresh_folders();
    let mut rt = runtime(s);
    rt.update(|s, tx| trash_view::pick_note_menu(s, plan, Some("move-in:Work"), tx));
    assert!(dir.0.join("Work/Plan.md").is_file());
}

#[test]
fn a_folder_rename_points_file_mentions_at_the_new_name_from_anywhere() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Work/Plan.assets/sea.png", "png");
    let mention = "[@sea.png](mindmirror:file/Work/Plan.assets/sea.png)";
    dir.write("Top.md", &format!("Top {mention}\n"));
    dir.write("Work/Next.md", &format!("Next {mention}\n"));
    let mut s = window(&dir);
    assert!(s.rename_folder("Work", "Projects"));
    let want = "(mindmirror:file/Projects/Plan.assets/sea.png)";
    assert!(dir.read("Top.md").contains(want), "{}", dir.read("Top.md"));
    assert!(
        dir.read("Projects/Next.md").contains(want),
        "a note in the folder too"
    );
}

#[test]
fn esc_closes_the_delete_question_and_keeps_the_folder() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    let mut rt = runtime(window(&dir));
    rt.update(|s, tx| folders::pick_folder_menu(s, "Work", Some("delete-folder"), tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folders.confirm_delete.is_some());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folders.confirm_delete.is_none());
    assert_eq!(dir.read("Work/Plan.md"), "Plan\n");
}

#[test]
fn a_folder_gone_from_disk_takes_its_rename_field_and_delete_question_with_it() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.0.join("Work")).unwrap();
    fs::create_dir_all(dir.0.join("Home")).unwrap();
    let mut s = window(&dir);
    assert!(s.start_rename_folder("Work"));
    fs::remove_dir(dir.0.join("Work")).unwrap();
    assert!(s.poll_folders(Instant::now() + folders::READ_EVERY));
    assert!(s.folders.renaming.is_none());
    assert!(s.ask_delete_folder("Home"));
    fs::remove_dir(dir.0.join("Home")).unwrap();
    assert!(s.poll_folders(Instant::now() + 2 * folders::READ_EVERY));
    assert!(s.folders.confirm_delete.is_none());
}

#[test]
fn a_folder_rename_follows_links_that_spell_the_folder_in_another_case() {
    assert_eq!(
        folders::renamed_place("work/Plan.md", "Work", "Projects").as_deref(),
        Some("Projects/Plan.md")
    );
    assert_eq!(
        folders::renamed_place("Workshop/Plan.md", "Work", "Projects"),
        None
    );
    assert_eq!(folders::renamed_place("Work", "Work", "Projects"), None);
    // A link spelled with a decomposed é (NFD) is in the composed (NFC) "Café" folder.
    assert_eq!(
        folders::renamed_place("Cafe\u{301}/Menu.md", "Caf\u{e9}", "Bistro").as_deref(),
        Some("Bistro/Menu.md")
    );
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](work/Plan.md)\n");
    let mut s = window(&dir);
    assert!(s.rename_folder("Work", "Projects"));
    assert!(
        dir.read("Top.md").contains("[Plan](Projects/Plan.md)"),
        "{}",
        dir.read("Top.md")
    );
}

#[test]
fn a_folder_renamed_in_the_finder_is_followed_with_its_notes() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](Work/Plan.md)\n");
    let mut s = window(&dir);
    s.show_folder(View::In("Work".into()));
    let plan = id_of(&s, "Plan");
    fs::rename(dir.0.join("Work"), dir.0.join("Projects")).unwrap();
    assert!(s.poll_folders(Instant::now() + folders::READ_EVERY));
    assert_eq!(s.folders.names, ["Projects"], "no stale Work");
    assert_eq!(
        s.notes
            .iter()
            .find(|n| n.id == plan)
            .and_then(|n| n.folder.as_deref()),
        Some("Projects")
    );
    assert_eq!(
        s.folders.view,
        View::In("Projects".into()),
        "the view follows"
    );
    assert!(
        dir.read("Top.md").contains("[Plan](Projects/Plan.md)"),
        "links follow: {}",
        dir.read("Top.md")
    );
    // Typing in the note still saves to its file under the new name.
    s.select(plan);
    s.notes.open_mut().editor.doc.insert("x");
    flush(&mut s);
    let saved: Vec<String> = fs::read_dir(dir.0.join("Projects"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .map(|p| fs::read_to_string(p).unwrap())
        .collect();
    assert!(saved.iter().any(|t| t.contains('x')), "{saved:?}");
    assert!(!dir.0.join("Work").exists(), "no Work made again");
}

#[test]
fn links_left_on_the_old_name_by_a_crash_mid_rename_follow_on_the_next_open() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](Work/Plan.md)\n");
    let s = window(&dir);
    let plan_id = s
        .notes
        .iter()
        .find(|n| n.title() == "Plan")
        .unwrap()
        .file
        .clone();
    drop(s);
    // What a crash right after the folder moved on disk leaves: the rename's journal, the
    // registry still on Work, and every link on the old name.
    fs::write(
        dir.0.join(".mindmirror/renaming-folder.json"),
        r#"{"from": "Work", "to": "Projects"}"#,
    )
    .unwrap();
    fs::rename(dir.0.join("Work"), dir.0.join("Projects")).unwrap();
    let s = window(&dir);
    assert!(
        dir.read("Top.md").contains("[Plan](Projects/Plan.md)"),
        "{}",
        dir.read("Top.md")
    );
    let plan = s.notes.iter().find(|n| n.title() == "Plan").unwrap();
    assert_eq!(plan.file, plan_id, "the same note");
    assert_eq!(plan.folder.as_deref(), Some("Projects"));
    assert!(
        !dir.0.join(".mindmirror/follow-links.json").exists(),
        "nothing left to follow"
    );
}

#[test]
fn a_rename_whose_links_are_written_leaves_nothing_to_follow() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](Work/Plan.md)\n");
    let mut s = window(&dir);
    assert!(s.rename_folder("Work", "Projects"));
    assert!(dir.read("Top.md").contains("[Plan](Projects/Plan.md)"));
    assert!(!dir.0.join(".mindmirror/follow-links.json").exists());
}

#[test]
fn typing_in_a_note_whose_folder_was_just_renamed_goes_into_the_note() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    s.select(plan);
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.focused = true;
    ed.doc.set_selection(5, 5);
    ed.doc.insert("\nmore");
    // Renamed in the Finder before the save, and before any folder read.
    fs::rename(dir.0.join("Work"), dir.0.join("Projects")).unwrap();
    flush(&mut s);
    assert_eq!(dir.read("Projects/Plan.md"), "Plan\nmore\n");
    let names: Vec<String> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    assert!(names.is_empty(), "no conflicted copy: {names:?}");
    assert_eq!(s.notes.open().folder.as_deref(), Some("Projects"));
}

#[test]
fn a_folder_deleted_and_another_made_with_the_same_note_isnt_taken_for_a_rename() {
    let dir = TempDir::new();
    dir.write("Work/Untitled.md", "Mine\n");
    dir.write("Top.md", "Top\n\n[It](Work/Untitled.md)\n");
    let mut s = window(&dir);
    fs::remove_dir_all(dir.0.join("Work")).unwrap();
    dir.write("Downloads stuff/Untitled.md", "Someone else's\n");
    s.poll_folders(Instant::now() + folders::READ_EVERY);
    assert_eq!(dir.read("Top.md"), "Top\n\n[It](Work/Untitled.md)\n");
    assert_eq!(dir.read("Downloads stuff/Untitled.md"), "Someone else's\n");
}

#[test]
fn a_stale_link_follow_entry_changes_nothing_at_open() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](Work/Plan.md)\n");
    drop(window(&dir));
    // An entry for a rename that never happened: Work is still there, Projects isn't.
    fs::write(
        dir.0.join(".mindmirror/follow-links.json"),
        r#"[{"from": "Work", "to": "Projects"}]"#,
    )
    .unwrap();
    let s = window(&dir);
    assert_eq!(dir.read("Top.md"), "Top\n\n[Plan](Work/Plan.md)\n");
    let plan = s.notes.iter().find(|n| n.title() == "Plan").unwrap();
    assert_eq!(plan.folder.as_deref(), Some("Work"));
    assert_eq!(s.folders.names, ["Work"]);
    assert!(
        !dir.0.join(".mindmirror/follow-links.json").exists(),
        "dropped"
    );
}

#[test]
fn a_folder_renamed_in_the_finder_and_made_again_under_its_old_name_is_followed() {
    let dir = TempDir::new();
    dir.write("Work/Plan.md", "Plan\n");
    dir.write("Top.md", "Top\n\n[Plan](Work/Plan.md)\n");
    let mut s = window(&dir);
    let plan = id_of(&s, "Plan");
    s.select(plan);
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.focused = true;
    ed.doc.set_selection(5, 5);
    ed.doc.insert("\nmore");
    // In the Finder before the save: Work becomes Projects, and a new empty Work is made.
    fs::rename(dir.0.join("Work"), dir.0.join("Projects")).unwrap();
    fs::create_dir(dir.0.join("Work")).unwrap();
    flush(&mut s);
    assert_eq!(dir.read("Projects/Plan.md"), "Plan\nmore\n");
    assert_eq!(dir.read("Top.md"), "Top\n\n[Plan](Projects/Plan.md)\n");
    let names: Vec<String> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md") && n != "Top.md")
        .collect();
    assert!(names.is_empty(), "no conflicted copy: {names:?}");
    assert!(fs::read_dir(dir.0.join("Work")).unwrap().next().is_none());
    assert_eq!(s.folders.names, ["Projects", "Work"]);
    drop(s);
    let s = window(&dir);
    let plans = s.notes.iter().filter(|n| n.title() == "Plan").count();
    assert_eq!(plans, 1, "one Plan after reopening");
}

#[test]
fn links_in_a_hidden_prompt_follow_a_move_in_the_frame_of_an_edit() {
    let dir = TempDir::new();
    let ask = "What is in [the map](Plan.assets/map.pdf)?";
    dir.write("Plan.md", "Plan\n\nEnd\n");
    dir.write("Plan.assets/map.pdf", "pdf");
    dir.write("Work/Plan.md", "Plan\n");
    let mut s = window(&dir);
    let plan = s
        .notes
        .iter()
        .find(|n| n.title() == "Plan" && n.folder.is_none())
        .unwrap()
        .id;
    s.select(plan);
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.set_caret("Plan\n".len());
    // As typed: the link is text.
    ed.doc.insert(ask);
    s.asks.reopen(ed, ask, "A map.", None).expect("an answer");
    ed.doc.set_caret(0);
    let mut rt = runtime(s);
    assert_eq!(hidden(&rt), 1, "the prompt is out of sight");
    // A key, and before the next frame the note moves and gets a new name.
    let s = &mut rt.state;
    s.asks.before_edit(&mut s.notes.open_mut().editor);
    assert!(s.move_note(plan, Some("Work".into())));
    s.asks.after_edit(&mut s.notes.open_mut().editor);
    let text = &s.notes.open().editor.doc.text;
    assert!(text.contains("(Plan%202.assets/map.pdf)"), "{text}");
    let saved = dir.read("Work/Plan 2.md");
    assert!(saved.contains("(Plan%202.assets/map.pdf)"), "{saved}");
}

fn hidden(rt: &Runtime<State>) -> usize {
    let s = &rt.state;
    s.asks.hidden_prompts(&s.notes.open().editor).len()
}
