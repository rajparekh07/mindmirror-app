use super::*;
use crate::store::folders::RENAMING_FOLDER;
use crate::testutil::TempDir;

#[test]
fn a_folder_rename_is_kept_until_its_links_are_followed() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.rename_folder("Work", "Projects").unwrap();
    assert_eq!(
        store.links_to_follow(),
        [("Work".to_owned(), "Projects".to_owned())]
    );
    drop(store);
    // Still there after a crash.
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.links_to_follow().len(), 1);
    store.links_followed("Work", "Projects").unwrap();
    assert!(store.links_to_follow().is_empty());
    assert!(!dir.path().join(META_DIR).join(FOLLOW_LINKS).exists());
}

#[test]
fn a_crash_mid_folder_rename_leaves_its_links_to_follow() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.crash_after_folder_rename = true;
    store.rename_folder("Work", "Projects").unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.links_to_follow(),
        [("Work".to_owned(), "Projects".to_owned())]
    );
}

#[test]
fn a_bad_follow_list_is_ignored() {
    let dir = TempDir::new();
    let store = Store::open(dir.path()).unwrap();
    let path = dir.path().join(META_DIR).join(FOLLOW_LINKS);
    fs::write(&path, "not json").unwrap();
    assert!(store.links_to_follow().is_empty());
    fs::write(
        &path,
        r#"[{"from": "../x", "to": "Work"}, {"from": "A", "to": "B"}]"#,
    )
    .unwrap();
    assert_eq!(store.follow_entries(), [("A".to_owned(), "B".to_owned())]);
}

#[test]
fn only_renames_the_disk_bears_out_are_followed() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let path = dir.path().join(META_DIR).join(FOLLOW_LINKS);
    // Work is still there and Projects isn't: not a rename that happened.
    fs::write(&path, r#"[{"from": "Work", "to": "Projects"}]"#).unwrap();
    assert!(store.links_to_follow().is_empty());
    // A symlink named Projects, to a folder elsewhere, isn't either.
    #[cfg(unix)]
    {
        let outside = TempDir::new();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("Projects")).unwrap();
        fs::write(&path, r#"[{"from": "Gone", "to": "Projects"}]"#).unwrap();
        assert!(store.links_to_follow().is_empty());
    }
    drop(store);
    // Dropped from the file at the next open.
    Store::open(dir.path()).unwrap();
    assert!(!path.exists());
}

#[test]
fn a_crash_after_a_finder_rename_and_a_new_folder_with_the_old_name_still_follows() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    fs::rename(dir.path().join("Work"), dir.path().join("Projects")).unwrap();
    fs::create_dir(dir.path().join("Work")).unwrap();
    assert_eq!(store.adopt_folder_renames().unwrap().len(), 1);
    // The links were never written: the entry stays, though a new Work is there.
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.links_to_follow(),
        [("Work".to_owned(), "Projects".to_owned())]
    );
}

#[test]
fn a_rename_carried_on_by_a_later_entry_is_still_followed() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    // Old became Mid, and Mid became Work, before either's links were written.
    store
        .write_follows(&[("Old".into(), "Mid".into()), ("Mid".into(), "Work".into())])
        .unwrap();
    assert_eq!(
        store.links_to_follow(),
        [
            ("Old".to_owned(), "Mid".to_owned()),
            ("Mid".to_owned(), "Work".to_owned())
        ]
    );
}

#[test]
fn entries_that_name_no_folders_are_dropped_from_the_file_at_open() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let path = dir.path().join(META_DIR).join(FOLLOW_LINKS);
    fs::write(
        &path,
        r#"[{"from": "../x", "to": "Work"}, {"from": "Gone", "to": "Work"}]"#,
    )
    .unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    let held: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(held.len(), 1, "only the one naming two folders");
    assert_eq!(
        store.links_to_follow(),
        [("Gone".to_owned(), "Work".to_owned())]
    );
}

#[test]
fn a_rename_whose_follow_entry_cant_be_written_keeps_its_journal() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    // A folder in the file's place: the entry can't be written.
    let path = dir.path().join(META_DIR).join(FOLLOW_LINKS);
    fs::create_dir(&path).unwrap();
    store.rename_folder("Work", "Projects").unwrap();
    assert!(dir.path().join(META_DIR).join(RENAMING_FOLDER).exists());
    drop(store);
    fs::remove_dir(&path).unwrap();
    // The next open finishes the rename again, which writes the entry this time.
    let store = Store::open(dir.path()).unwrap();
    assert!(!dir.path().join(META_DIR).join(RENAMING_FOLDER).exists());
    assert_eq!(
        store.links_to_follow(),
        [("Work".to_owned(), "Projects".to_owned())]
    );
}

#[test]
fn a_bad_entry_costs_only_itself() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let path = dir.path().join(META_DIR).join(FOLLOW_LINKS);
    fs::write(
        &path,
        r#"[{"from": "Old"}, 7, {"from": "Old", "to": "Work"}]"#,
    )
    .unwrap();
    assert_eq!(
        store.links_to_follow(),
        [("Old".to_owned(), "Work".to_owned())]
    );
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.links_to_follow(),
        [("Old".to_owned(), "Work".to_owned())],
        "kept when the bad ones are pruned"
    );
}

#[test]
fn a_chain_through_a_name_made_again_with_notes_is_not_followed() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    // A new Mid with notes of its own, made after Mid became Work.
    store.create_folder("Mid").unwrap();
    store.create_in(Some("Mid"), "Other", "Other\n").unwrap();
    store
        .write_follows(&[("Old".into(), "Mid".into()), ("Mid".into(), "Work".into())])
        .unwrap();
    // Old's links would land in the new Mid: neither step is followed.
    assert!(store.links_to_follow().is_empty());
}

#[test]
fn following_removes_only_the_oldest_matching_entry() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store
        .write_follows(&[
            ("Work".into(), "Projects".into()),
            ("Projects".into(), "Work".into()),
            ("Work".into(), "Projects".into()),
        ])
        .unwrap();
    store.links_followed("Work", "Projects").unwrap();
    assert_eq!(
        store.follow_entries(),
        [
            ("Projects".to_owned(), "Work".to_owned()),
            ("Work".to_owned(), "Projects".to_owned())
        ]
    );
}
