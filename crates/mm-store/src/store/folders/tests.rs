use super::*;
use crate::HistoryEvent;
use crate::links::apply_edits;
use crate::testutil::TempDir;
use serde_json::json;

#[test]
fn notes_in_folders_are_listed_with_their_folder() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.path().join("Work")).unwrap();
    fs::write(dir.path().join("Top.md"), "Top\n").unwrap();
    fs::write(dir.path().join("Work").join("Plan.md"), "Plan\n").unwrap();
    // Not folders of notes: hidden, an assets folder, two levels down, a file.
    fs::create_dir_all(dir.path().join(".hidden")).unwrap();
    fs::write(dir.path().join(".hidden").join("No.md"), "No\n").unwrap();
    fs::create_dir_all(dir.path().join("Top.assets")).unwrap();
    fs::write(dir.path().join("Top.assets").join("No.md"), "No\n").unwrap();
    fs::create_dir_all(dir.path().join("Work").join("Deeper")).unwrap();
    fs::write(dir.path().join("Work").join("Deeper").join("No.md"), "No\n").unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut notes: Vec<(Option<String>, String)> = store
        .list()
        .unwrap()
        .into_iter()
        .map(|m| (m.folder, m.title))
        .collect();
    notes.sort();
    assert_eq!(
        notes,
        [
            (None, "Top".to_owned()),
            (Some("Work".to_owned()), "Plan".to_owned())
        ]
    );
    assert_eq!(store.folders().unwrap(), ["Work"]);
    let plan = store
        .list()
        .unwrap()
        .into_iter()
        .find(|m| m.title == "Plan")
        .unwrap();
    assert_eq!(plan.path, dir.path().join("Work").join("Plan.md"));
    assert_eq!(store.read(&plan.id).unwrap(), "Plan\n");
}

#[test]
fn a_new_folder_is_a_real_folder_and_names_dont_clash() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.create_folder("Work").unwrap(), "Work");
    assert!(dir.path().join("Work").is_dir());
    assert!(matches!(
        store.create_folder("work"),
        Err(Error::AlreadyExists(_))
    ));
    store.create("Ideas", "Ideas\n").unwrap();
    assert!(matches!(
        store.create_folder("Ideas.md"),
        Err(Error::AlreadyExists(_))
    ));
    // Leading dots go, as in titles, so a folder is never hidden.
    assert_eq!(store.create_folder(".hidden").unwrap(), "hidden");
    assert!(store.create_folder("...").is_err());
    assert!(store.create_folder("").is_err());
    assert!(store.create_folder("Trip.assets").is_err());
    // Slashes are cleaned up as in titles: never a path.
    assert_eq!(store.create_folder("a/b").unwrap(), "a-b");
    assert_eq!(store.folders().unwrap(), ["a-b", "hidden", "Work"]);
}

#[test]
fn notes_are_made_in_a_folder_with_names_stepping_round_that_folder_only() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create("Plan", "Plan\n").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    assert_eq!(a.title, "Plan", "the top's Plan doesn't clash");
    assert_eq!(a.folder.as_deref(), Some("Work"));
    let (b, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    assert_eq!(b.title, "Plan 2");
    assert!(matches!(
        store.create_in(Some("Nope"), "X", "X\n"),
        Err(Error::NotFolder(_))
    ));
    assert!(store.create_in(Some("../x"), "X", "X\n").is_err());
}

#[test]
fn moving_a_note_takes_its_assets_and_keeps_its_id_and_history() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Trips").unwrap();
    let a = store.create("Lisbon", "Lisbon\n").unwrap();
    let img = store.add_asset(&a.id, "sea.png", b"png").unwrap();
    let text = format!("Lisbon\n\n{}\n", img.image_markdown());
    store.overwrite(&a.id, &text).unwrap();
    store
        .history(&a.id)
        .unwrap()
        .append(&HistoryEvent::new("ask", json!({"text": "hi"})))
        .unwrap();
    let moved = store.move_to(&a.id, Some("Trips")).unwrap();
    assert_eq!(moved.old_rel, "Lisbon.md");
    assert_eq!(moved.new_rel(), "Trips/Lisbon.md");
    assert!(
        moved.renamed.link_edits(&text).is_empty(),
        "same name, same links"
    );
    assert!(dir.path().join("Trips").join("Lisbon.md").is_file());
    assert!(
        dir.path()
            .join("Trips")
            .join("Lisbon.assets")
            .join("sea.png")
            .is_file()
    );
    assert!(!dir.path().join("Lisbon.md").exists());
    assert!(!dir.path().join("Lisbon.assets").exists());
    assert_eq!(store.read(&a.id).unwrap(), text, "the text isn't touched");
    assert_eq!(store.folder_of(&a.id).unwrap().as_deref(), Some("Trips"));
    assert_eq!(
        store.history(&a.id).unwrap().read().unwrap().events.len(),
        1
    );
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.folder_of(&a.id).unwrap().as_deref(), Some("Trips"));
    // And back to the top.
    let back = store.move_to(&a.id, None).unwrap();
    assert_eq!(back.new_rel(), "Lisbon.md");
    assert!(dir.path().join("Lisbon.assets").join("sea.png").is_file());
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn a_move_onto_a_taken_name_adds_a_number_and_says_how_to_fix_links() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Trips").unwrap();
    store
        .create_in(Some("Trips"), "Lisbon", "Lisbon old\n")
        .unwrap();
    let a = store.create("Lisbon", "Lisbon\n").unwrap();
    let img = store.add_asset(&a.id, "sea.png", b"png").unwrap();
    let text = format!("Lisbon\n\n{}\n", img.image_markdown());
    store.overwrite(&a.id, &text).unwrap();
    let moved = store.move_to(&a.id, Some("Trips")).unwrap();
    assert_eq!(moved.new_rel(), "Trips/Lisbon 2.md");
    let fixed = apply_edits(&text, &moved.renamed.link_edits(&text));
    assert!(fixed.contains("Lisbon%202.assets/sea.png"), "{fixed}");
    assert!(
        dir.path()
            .join("Trips")
            .join("Lisbon 2.assets")
            .join("sea.png")
            .is_file()
    );
}

#[test]
fn moving_to_a_folder_that_isnt_there_fails_and_moves_nothing() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Lisbon", "Lisbon\n").unwrap();
    assert!(matches!(
        store.move_to(&a.id, Some("Nope")),
        Err(Error::NotFolder(_))
    ));
    assert!(store.move_to(&a.id, Some("../x")).is_err());
    assert!(dir.path().join("Lisbon.md").is_file());
    assert_eq!(store.folder_of(&a.id).unwrap(), None);
}

#[test]
fn a_note_in_a_folder_renames_within_its_folder() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create("Notes", "Notes\n").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.add_asset(&a.id, "x.png", b"png").unwrap();
    // "Notes" is only taken at the top, not in Work.
    let r = store.rename(&a.id, "Notes").unwrap();
    assert_eq!(r.meta.folder.as_deref(), Some("Work"));
    assert!(dir.path().join("Work").join("Notes.md").is_file());
    assert!(
        dir.path()
            .join("Work")
            .join("Notes.assets")
            .join("x.png")
            .is_file()
    );
    assert!(
        dir.path().join("Notes.md").is_file(),
        "the top's note is untouched"
    );
}

#[test]
fn a_folder_renames_with_its_notes_ids_and_trash() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let (b, _) = store.create_in(Some("Work"), "Gone", "Gone\n").unwrap();
    store.delete(&b.id).unwrap();
    assert_eq!(store.rename_folder("Work", "Projects").unwrap(), "Projects");
    assert!(!dir.path().join("Work").exists());
    assert_eq!(store.read(&a.id).unwrap(), "Plan\n");
    assert_eq!(
        store.meta(&a.id).unwrap().folder.as_deref(),
        Some("Projects")
    );
    // A note deleted from it comes back under the new name.
    let key = store.trashed().unwrap()[0].key.clone();
    let back = store.restore(&key).unwrap();
    assert_eq!(back.meta.folder.as_deref(), Some("Projects"));
    assert!(dir.path().join("Projects").join("Gone.md").is_file());
    assert!(!dir.path().join("Work").exists());
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.meta(&a.id).unwrap().folder.as_deref(),
        Some("Projects")
    );
}

#[test]
fn a_crash_mid_folder_rename_keeps_ids_history_and_pins() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let (b, _) = store.create_in(Some("Work"), "Gone", "Gone\n").unwrap();
    store
        .history(&a.id)
        .unwrap()
        .append(&HistoryEvent::new("ask", json!("hi")))
        .unwrap();
    store.set_pinned(&a.id, true).unwrap();
    store.delete(&b.id).unwrap();
    store.crash_after_folder_rename = true;
    store.rename_folder("Work", "Projects").unwrap();
    drop(store);
    // The folder moved on disk; the registry still says Work.
    assert!(dir.path().join("Projects").join("Plan.md").is_file());
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.meta(&a.id).unwrap().folder.as_deref(),
        Some("Projects"),
        "the same id, now in Projects"
    );
    assert_eq!(store.list().unwrap().len(), 1, "no second id");
    assert!(store.is_pinned(&a.id));
    assert!(store.history_path(&a.id).is_file());
    assert!(!dir.path().join(META_DIR).join(RENAMING_FOLDER).exists());
    let key = store.trashed().unwrap()[0].key.clone();
    let back = store.restore(&key).unwrap();
    assert_eq!(back.meta.folder.as_deref(), Some("Projects"));
}

#[test]
fn a_crash_mid_case_only_folder_rename_keeps_ids() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.crash_after_folder_rename = true;
    store.rename_folder("Work", "work").unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.meta(&a.id).unwrap().folder.as_deref(), Some("work"));
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn a_rename_journal_for_a_rename_that_never_happened_changes_nothing() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    drop(store);
    let journal = dir.path().join(META_DIR).join(RENAMING_FOLDER);
    fs::write(&journal, r#"{"from": "Work", "to": "Projects"}"#).unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.meta(&a.id).unwrap().folder.as_deref(), Some("Work"));
    assert!(!journal.exists());
    // Nor does one that's not a rename of folders.
    drop(store);
    fs::write(&journal, r#"{"from": "../x", "to": "Work"}"#).unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.meta(&a.id).unwrap().folder.as_deref(), Some("Work"));
    assert!(!journal.exists());
}

#[test]
fn a_folder_renamed_outside_keeps_its_notes_ids() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let (b, _) = store.create_in(Some("Work"), "Gone", "Gone\n").unwrap();
    store.set_pinned(&a.id, true).unwrap();
    store.delete(&b.id).unwrap();
    store.create_folder("Home").unwrap();
    store.create_in(Some("Home"), "List", "List\n").unwrap();
    // In the Finder.
    fs::rename(dir.path().join("Work"), dir.path().join("Projects")).unwrap();
    assert_eq!(
        store.adopt_folder_renames().unwrap(),
        [("Work".to_owned(), "Projects".to_owned())]
    );
    assert_eq!(
        store.meta(&a.id).unwrap().folder.as_deref(),
        Some("Projects")
    );
    assert!(store.is_pinned(&a.id));
    assert_eq!(store.list().unwrap().len(), 2, "no new ids");
    let key = store.trashed().unwrap()[0].key.clone();
    assert_eq!(
        store.restore(&key).unwrap().meta.folder.as_deref(),
        Some("Projects")
    );
    assert!(store.adopt_folder_renames().unwrap().is_empty(), "once");
}

#[test]
fn a_folder_renamed_outside_with_a_new_one_made_under_its_old_name_is_found() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    // In the Finder, between two looks: Work becomes Projects, and a new Work is made.
    fs::rename(dir.path().join("Work"), dir.path().join("Projects")).unwrap();
    fs::create_dir(dir.path().join("Work")).unwrap();
    let (renames, names) = store.scan_folders().unwrap();
    assert_eq!(renames, [("Work".to_owned(), "Projects".to_owned())]);
    assert_eq!(names, ["Projects", "Work"]);
    assert_eq!(
        store.meta(&a.id).unwrap().folder.as_deref(),
        Some("Projects")
    );
    assert_eq!(store.list().unwrap().len(), 1, "no new ids");
    assert!(store.adopt_folder_renames().unwrap().is_empty(), "once");
}

#[test]
fn two_folders_swapped_outside_are_not_followed_both_ways() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("A").unwrap();
    store.create_folder("B").unwrap();
    store.create_in(Some("A"), "One", "One\n").unwrap();
    store.create_in(Some("B"), "Two", "Two\n").unwrap();
    fs::rename(dir.path().join("A"), dir.path().join("T")).unwrap();
    fs::rename(dir.path().join("B"), dir.path().join("A")).unwrap();
    fs::rename(dir.path().join("T"), dir.path().join("B")).unwrap();
    assert!(store.adopt_folder_renames().unwrap().is_empty());
}

#[test]
fn a_folder_renamed_onto_the_name_of_one_deleted_outside_is_found() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Old").unwrap();
    store.create_in(Some("Old"), "Gone", "Gone\n").unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    // In the Finder: Old is deleted, then Work is renamed to Old.
    fs::remove_dir_all(dir.path().join("Old")).unwrap();
    fs::rename(dir.path().join("Work"), dir.path().join("Old")).unwrap();
    assert_eq!(
        store.adopt_folder_renames().unwrap(),
        [("Work".to_owned(), "Old".to_owned())]
    );
    assert_eq!(store.meta(&a.id).unwrap().folder.as_deref(), Some("Old"));
    let titles: Vec<String> = store.list().unwrap().into_iter().map(|m| m.title).collect();
    assert_eq!(
        titles,
        ["Plan"],
        "the deleted note goes, the moved one stays"
    );
}

#[test]
fn a_folder_renamed_onto_a_deleted_one_with_the_same_note_names_is_left() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Old").unwrap();
    store.create_in(Some("Old"), "Plan", "Old plan\n").unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    fs::remove_dir_all(dir.path().join("Old")).unwrap();
    fs::rename(dir.path().join("Work"), dir.path().join("Old")).unwrap();
    // Two notes would share Old/Plan.md: taken as a delete and a new folder instead.
    assert!(store.adopt_folder_renames().unwrap().is_empty());
    let titles: Vec<String> = store.list().unwrap().into_iter().map(|m| m.title).collect();
    assert_eq!(titles, ["Plan"], "one note for the one file");
}

#[test]
fn a_folder_renamed_onto_a_deleted_one_with_a_note_differing_in_case_is_left() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Old").unwrap();
    store.create_in(Some("Old"), "plan", "Old plan\n").unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    fs::remove_dir_all(dir.path().join("Old")).unwrap();
    fs::rename(dir.path().join("Work"), dir.path().join("Old")).unwrap();
    // On a Mac, Old/plan.md and Old/Plan.md are one file.
    assert!(store.adopt_folder_renames().unwrap().is_empty());
}

#[test]
fn a_folder_deleted_and_an_unrelated_one_made_is_not_a_rename() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Untitled", "Mine\n").unwrap();
    // Work is deleted; a different folder with a note of the same name appears.
    fs::remove_dir_all(dir.path().join("Work")).unwrap();
    fs::create_dir(dir.path().join("Downloads stuff")).unwrap();
    fs::write(
        dir.path().join("Downloads stuff").join("Untitled.md"),
        "Someone else's\n",
    )
    .unwrap();
    assert!(store.adopt_folder_renames().unwrap().is_empty());
    assert_eq!(
        store.registry.notes.get(&a.id).map(String::as_str),
        Some("Work/Untitled.md")
    );
}

#[test]
fn a_folder_renamed_after_a_note_in_it_was_deleted_outside_is_found() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.create_in(Some("Work"), "Old", "Old\n").unwrap();
    fs::remove_file(dir.path().join("Work").join("Old.md")).unwrap();
    fs::rename(dir.path().join("Work"), dir.path().join("Projects")).unwrap();
    assert_eq!(
        store.adopt_folder_renames().unwrap(),
        [("Work".to_owned(), "Projects".to_owned())]
    );
    assert_eq!(
        store.meta(&a.id).unwrap().folder.as_deref(),
        Some("Projects")
    );
}

#[test]
fn a_folder_made_outside_and_then_renamed_is_found() {
    let dir = TempDir::new();
    fs::create_dir(dir.path().join("Work")).unwrap();
    fs::write(dir.path().join("Work").join("Plan.md"), "Plan\n").unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.list().unwrap()[0].id.clone();
    fs::rename(dir.path().join("Work"), dir.path().join("Projects")).unwrap();
    assert_eq!(store.adopt_folder_renames().unwrap().len(), 1);
    assert_eq!(store.meta(&id).unwrap().folder.as_deref(), Some("Projects"));
}

#[test]
fn a_folder_rename_checks_the_name() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_folder("Home").unwrap();
    store.create("Ideas", "Ideas\n").unwrap();
    assert!(matches!(
        store.rename_folder("Work", "home"),
        Err(Error::AlreadyExists(_))
    ));
    assert!(matches!(
        store.rename_folder("Work", "Ideas.md"),
        Err(Error::AlreadyExists(_))
    ));
    assert!(store.rename_folder("Work", "...").is_err());
    assert!(matches!(
        store.rename_folder("Nope", "X"),
        Err(Error::NotFolder(_))
    ));
    // A case-only change is allowed.
    assert_eq!(store.rename_folder("Work", "work").unwrap(), "work");
    assert_eq!(store.folders().unwrap(), ["Home", "work"]);
}

#[test]
fn only_an_empty_folder_is_removed() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    assert!(!store.remove_folder("Work").unwrap(), "a note is in it");
    store.delete(&a.id).unwrap();
    fs::write(dir.path().join("Work").join("budget.csv"), "a,b").unwrap();
    assert!(
        !store.remove_folder("Work").unwrap(),
        "another file is in it"
    );
    assert!(dir.path().join("Work").join("budget.csv").is_file());
    fs::remove_file(dir.path().join("Work").join("budget.csv")).unwrap();
    fs::write(dir.path().join("Work").join(".DS_Store"), "x").unwrap();
    assert!(store.remove_folder("Work").unwrap());
    assert!(!dir.path().join("Work").exists());
}
