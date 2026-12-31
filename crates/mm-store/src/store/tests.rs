use super::*;
use crate::HistoryEvent;
use crate::links::apply_edits;
use crate::testutil::{TempDir, registry_file, save, titles};
use serde_json::json;

#[test]
fn open_creates_the_folder_layout() {
    let dir = TempDir::new();
    let root = dir.path().join("mindmirror");
    let mut store = Store::open(&root).unwrap();
    assert!(root.join(".mindmirror/history").is_dir());
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn a_folder_was_opened_once_a_store_has_opened_it() {
    let dir = TempDir::new();
    let root = dir.path().join("notes");
    assert!(!Store::was_opened(&root), "no folder yet");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Trip.md"), "Trip\n").unwrap();
    assert!(!Store::was_opened(&root));
    Store::open(&root).unwrap();
    assert!(Store::was_opened(&root));
}

#[test]
fn temp_files_a_crash_left_are_cleared_once_they_are_old() {
    let dir = TempDir::new();
    let old = dir.path().join(".Trip.md.abc.mmtmp");
    let new = dir.path().join(".Note.md.def.mmtmp");
    fs::write(&old, "cut short").unwrap();
    fs::write(&new, "a save in progress").unwrap();
    let two_hours_ago = SystemTime::now() - std::time::Duration::from_secs(7200);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(two_hours_ago)
        .unwrap();
    Store::open(dir.path()).unwrap();
    assert!(!old.exists());
    assert!(new.exists(), "a fresh one may be another Mac's save");
}

#[test]
fn default_root_is_home_mindmirror() {
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        assert_eq!(default_root(), Some(PathBuf::from(home).join("mindmirror")));
    }
}

#[test]
fn a_create_that_cant_record_the_note_leaves_nothing_behind() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    // Something in the way of the registry: it can't be written.
    let registry = registry_file(dir.path());
    let _ = fs::remove_file(&registry);
    fs::create_dir_all(registry.join("in the way")).unwrap();
    assert!(store.create("Packing list", "- passport\n").is_err());
    assert!(
        !dir.path().join("Packing list.md").exists(),
        "no file left behind"
    );
    assert!(store.notes().is_empty());
    // Once it can be written, the retry takes the same name, not "Packing list 2".
    fs::remove_dir_all(&registry).unwrap();
    let (note, version) = store
        .create_versioned("Packing list", "- passport\n")
        .unwrap();
    assert_eq!(note.file_name, "Packing list.md");
    assert_eq!(store.version(&note.id).unwrap(), version);
}

#[test]
fn create_read_write_round_trip() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let note = store.create("Packing list", "- passport\n").unwrap();
    assert_eq!(note.title, "Packing list");
    assert_eq!(note.file_name, "Packing list.md");
    assert_eq!(
        fs::read_to_string(dir.path().join("Packing list.md")).unwrap(),
        "- passport\n"
    );
    let (text, v1) = store.read_versioned(&note.id).unwrap();
    assert_eq!(text, "- passport\n");
    let v2 = store
        .write(&note.id, "- passport\n- charger\n", &v1)
        .unwrap();
    assert_eq!(store.read(&note.id).unwrap(), "- passport\n- charger\n");
    assert_eq!(store.version(&note.id).unwrap(), v2);
    // Saving again from the new version works; from the old one it's a conflict.
    store.write(&note.id, "x", &v2).unwrap();
    assert!(matches!(
        store.write(&note.id, "y", &v1),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn write_refuses_to_overwrite_outside_edits() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Note", "mine").unwrap().id;
    let (_, v) = store.read_versioned(&id).unwrap();
    // Same length, so only the content tells them apart.
    fs::write(dir.path().join("Note.md"), "edit").unwrap();
    assert!(matches!(
        store.write(&id, "typed", &v),
        Err(Error::Conflict(_))
    ));
    assert_eq!(store.read(&id).unwrap(), "edit");
    // Keeping mine is an explicit choice.
    store.overwrite(&id, "typed").unwrap();
    assert_eq!(store.read(&id).unwrap(), "typed");
}

#[test]
fn write_never_recreates_a_note_moved_or_deleted_outside() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("A", "a").unwrap().id;
    let b = store.create("B", "b").unwrap().id;
    let (_, va) = store.read_versioned(&a).unwrap();
    let (_, vb) = store.read_versioned(&b).unwrap();
    fs::rename(dir.path().join("A.md"), dir.path().join("A renamed.md")).unwrap();
    fs::remove_file(dir.path().join("B.md")).unwrap();

    assert!(matches!(store.write(&a, "x", &va), Err(Error::Missing(_))));
    assert!(matches!(store.overwrite(&b, "x"), Err(Error::Missing(_))));
    assert!(!dir.path().join("A.md").exists());
    assert!(!dir.path().join("B.md").exists());
    // After a refresh the old ids are gone, and the write still doesn't create anything.
    store.refresh().unwrap();
    assert!(matches!(store.write(&b, "x", &vb), Err(Error::NotFound(_))));
    assert_eq!(titles(&mut store), ["A renamed"]);
}

#[test]
fn conflicted_copy_keeps_the_text() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create("Plan", "").unwrap();
    let copy = store.save_conflicted_copy("Plan", "typed").unwrap();
    assert_eq!(copy.title, "Plan (conflicted copy)");
    assert_eq!(store.read(&copy.id).unwrap(), "typed");
    let again = store.save_conflicted_copy("Plan", "more").unwrap();
    assert_eq!(again.title, "Plan (conflicted copy) 2");
}

#[test]
fn create_cleans_titles_and_avoids_clashes() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.create("Trip", "").unwrap().title, "Trip");
    assert_eq!(store.create("trip", "").unwrap().title, "trip 2");
    assert_eq!(store.create("Trip", "").unwrap().title, "Trip 3");
    assert_eq!(store.create("", "").unwrap().title, "Untitled");
    assert_eq!(store.create("  ..  ", "").unwrap().title, "Untitled 2");
    assert_eq!(store.create("a/b: c?", "").unwrap().title, "a-b- c-");
    // A leftover assets folder also blocks the name.
    fs::create_dir(dir.path().join("Ideas.assets")).unwrap();
    assert_eq!(store.create("Ideas", "").unwrap().title, "Ideas 2");
    // NFD on disk blocks the NFC spelling.
    fs::write(dir.path().join("Cafe\u{301}.md"), "").unwrap();
    assert_eq!(store.create("Caf\u{e9}", "").unwrap().title, "Caf\u{e9} 2");
}

#[test]
fn ids_are_stable_across_reopen_and_rename() {
    let dir = TempDir::new();
    let id = {
        let mut store = Store::open(dir.path()).unwrap();
        store.create("First", "x").unwrap().id
    };
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(store.meta(&id).unwrap().title, "First");
    store.rename(&id, "Second").unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.meta(&id).unwrap().title, "Second");
    assert_eq!(store.read(&id).unwrap(), "x");
    assert!(!dir.path().join("First.md").exists());
}

#[test]
fn picks_up_files_changed_outside_the_app() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let kept = store.create("Kept", "").unwrap().id;
    let gone = store.create("Gone", "").unwrap().id;
    fs::write(dir.path().join("Dropped in.md"), "hello").unwrap();
    fs::write(dir.path().join("UPPER.MD"), "").unwrap();
    fs::write(dir.path().join("not a note.txt"), "").unwrap();
    fs::write(dir.path().join(".hidden.md"), "").unwrap();
    fs::create_dir(dir.path().join("folder.md")).unwrap();
    fs::remove_file(dir.path().join("Gone.md")).unwrap();

    assert_eq!(titles(&mut store), ["Dropped in", "Kept", "UPPER"]);
    assert!(store.meta(&kept).is_ok());
    assert!(matches!(store.meta(&gone), Err(Error::NotFound(_))));
    let dropped = store
        .notes()
        .into_iter()
        .find(|m| m.title == "Dropped in")
        .unwrap()
        .id;
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.read(&dropped).unwrap(), "hello");
}

#[test]
fn list_is_newest_first() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("A", "").unwrap().id;
    let b = store.create("B", "").unwrap().id;
    let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    fs::File::options()
        .write(true)
        .open(store.path(&a).unwrap())
        .unwrap()
        .set_modified(old)
        .unwrap();
    let order: Vec<_> = store.list().unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(order, [b, a]);
}

#[test]
fn rename_moves_assets_and_hands_back_link_edits() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Trip plan", "").unwrap().id;
    let img = store.add_asset(&id, "map (1).png", b"png").unwrap();
    assert_eq!(img.link, "Trip%20plan.assets/map%20%281%29.png");
    let text = format!("# Trip\n{}\n", img.image_markdown());
    save(&store, &id, &text);

    let renamed = store.rename(&id, "Lisbon (Dec)").unwrap();
    assert_eq!(renamed.old_title, "Trip plan");
    assert_eq!(renamed.meta.file_name, "Lisbon (Dec).md");
    assert!(!dir.path().join("Trip plan.assets").exists());
    assert_eq!(
        fs::read(dir.path().join("Lisbon (Dec).assets/map (1).png")).unwrap(),
        b"png"
    );
    // The store leaves the text alone; the edits fix the links.
    assert_eq!(store.read(&id).unwrap(), text);
    assert_eq!(
        apply_edits(&text, &renamed.link_edits(&text)),
        "# Trip\n![map (1).png](Lisbon%20%28Dec%29.assets/map%20%281%29.png)\n"
    );
}

#[test]
fn rename_refuses_taken_names_but_allows_case_changes() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "a").unwrap().id;
    store.create("Beta", "b").unwrap();
    assert!(matches!(
        store.rename(&a, "beta"),
        Err(Error::AlreadyExists(_))
    ));
    assert!(matches!(store.rename(&a, "  "), Err(Error::InvalidName(_))));
    assert_eq!(store.rename(&a, "ALPHA").unwrap().meta.title, "ALPHA");
    assert_eq!(store.read(&a).unwrap(), "a");
    let same = store.rename(&a, "ALPHA").unwrap();
    assert!(same.link_edits("![x](ALPHA.assets/x.png)").is_empty());
}

#[test]
fn rename_never_clobbers_a_case_or_normalization_twin() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "mine").unwrap().id;
    // On a case-sensitive disk another app can add a twin that differs only in case. On a
    // case-insensitive one (a Mac's) it can't: writing ALPHA.md would write Alpha.md.
    if !dir.path().join("ALPHA.md").exists() {
        fs::write(dir.path().join("ALPHA.md"), "theirs").unwrap();
        store.refresh().unwrap();
        assert!(matches!(
            store.rename(&a, "ALPHA"),
            Err(Error::AlreadyExists(_))
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join("ALPHA.md")).unwrap(),
            "theirs"
        );
        assert_eq!(store.read(&a).unwrap(), "mine");
    }

    // NFC and NFD spellings are the same name on macOS.
    fs::write(dir.path().join("Cafe\u{301}.md"), "nfd").unwrap();
    store.refresh().unwrap();
    assert!(matches!(
        store.rename(&a, "Caf\u{e9}"),
        Err(Error::AlreadyExists(_))
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("Cafe\u{301}.md")).unwrap(),
        "nfd"
    );
}

#[test]
fn rename_with_autosave_text_pending_keeps_new_links() {
    use crate::Autosave;
    use std::time::{Duration, Instant};
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let meta = store.create("Old", "").unwrap();
    let id = meta.id.clone();
    let img = store.add_asset(&id, "a.png", b"1").unwrap();
    let (_, v) = store.read_versioned(&id).unwrap();
    let mut autosave = Autosave::new(Duration::from_millis(500), Duration::from_secs(5));
    autosave.loaded(&meta, v);
    let t0 = Instant::now();
    // Typed but not saved yet, then the title changes.
    let mut buffer = format!("{}\nmore typing", img.image_markdown());
    autosave.edit(&id, buffer.clone(), t0).unwrap();
    let renamed = store.rename(&id, "New").unwrap();
    // The app applies the edits to its buffer (undoably) and hands the result to autosave.
    buffer = apply_edits(&buffer, &renamed.link_edits(&buffer));
    autosave.edit(&id, buffer.clone(), t0).unwrap();
    let report = autosave.flush(&mut store, t0);
    assert_eq!(report.saved, vec![id.clone()]);
    assert_eq!(
        store.read(&id).unwrap(),
        "![a.png](New.assets/a.png)\nmore typing"
    );
    assert!(dir.path().join("New.assets/a.png").is_file());
}

#[test]
fn history_lives_by_id_and_survives_rename() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Note", "").unwrap().id;
    let h = store.history(&id).unwrap();
    assert_eq!(
        h.path(),
        dir.path().join(format!(".mindmirror/history/{id}.jsonl"))
    );
    h.append(&HistoryEvent::new("ask", json!({"text": "hi"})))
        .unwrap();
    store.rename(&id, "Renamed").unwrap();
    assert_eq!(store.history(&id).unwrap().read().unwrap().events.len(), 1);
    let missing = NoteId::parse("nope").unwrap();
    assert!(matches!(store.history(&missing), Err(Error::NotFound(_))));
}

#[test]
fn corrupt_registry_is_an_error_not_a_silent_reset() {
    let dir = TempDir::new();
    Store::open(dir.path()).unwrap();
    fs::write(registry_file(dir.path()), "{not json").unwrap();
    assert!(matches!(Store::open(dir.path()), Err(Error::Json(_))));
}

#[test]
fn registry_with_unsafe_entries_is_rejected_or_dropped() {
    let dir = TempDir::new();
    Store::open(dir.path()).unwrap();
    let reg = registry_file(dir.path());
    fs::write(&reg, r#"{"version":1,"notes":{"../x":"a.md"}}"#).unwrap();
    assert!(Store::open(dir.path()).is_err());
    fs::write(&reg, r#"{"version":1,"notes":{"abc":"../escape.md"}}"#).unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn two_ids_for_one_file_become_one() {
    let dir = TempDir::new();
    fs::write(dir.path().join("Note.md"), "").unwrap();
    fs::create_dir_all(dir.path().join(".mindmirror/history")).unwrap();
    fs::write(dir.path().join(".mindmirror/history/bbb.jsonl"), "").unwrap();
    fs::write(
        registry_file(dir.path()),
        r#"{"version":1,"notes":{"aaa":"Note.md","bbb":"Note.md"}}"#,
    )
    .unwrap();
    let store = Store::open(dir.path()).unwrap();
    let notes = store.notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].id.as_str(), "bbb");
}

#[test]
fn a_pin_is_kept_by_id_through_a_rename_and_a_reopen() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "Alpha\n").unwrap();
    let b = store.create("Beta", "Beta\n").unwrap();
    assert!(!a.pinned);
    assert!(store.set_pinned(&a.id, true).unwrap());
    assert!(!store.set_pinned(&a.id, true).unwrap(), "already pinned");
    assert!(store.meta(&a.id).unwrap().pinned);
    assert!(!store.meta(&b.id).unwrap().pinned);
    store.rename(&a.id, "Alpha renamed").unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.is_pinned(&a.id));
    let pinned: Vec<String> = store
        .list()
        .unwrap()
        .into_iter()
        .filter(|m| m.pinned)
        .map(|m| m.title)
        .collect();
    assert_eq!(pinned, ["Alpha renamed"]);
    assert!(store.set_pinned(&a.id, false).unwrap());
    assert!(!Store::open(dir.path()).unwrap().is_pinned(&a.id));
}

#[test]
fn a_registry_without_pins_reads_and_writes_as_before() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "Alpha\n").unwrap();
    let registry = registry_file(dir.path());
    let before = fs::read_to_string(&registry).unwrap();
    assert!(!before.contains("pinned"), "no pins, no key: {before}");
    store.set_pinned(&a.id, true).unwrap();
    assert!(fs::read_to_string(&registry).unwrap().contains("pinned"));
    store.set_pinned(&a.id, false).unwrap();
    let after: Registry = serde_json::from_str(&fs::read_to_string(&registry).unwrap()).unwrap();
    assert!(after.pinned.is_empty());
    assert!(
        !fs::read_to_string(&registry)
            .unwrap()
            .contains("\"pinned\"")
    );
    assert_eq!(after.notes.get(&a.id).map(String::as_str), Some("Alpha.md"));
}

#[test]
fn pinning_a_note_that_isnt_there_fails() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let ghost = NoteId::generate();
    assert!(matches!(
        store.set_pinned(&ghost, true),
        Err(Error::NotFound(_))
    ));
    assert!(!store.is_pinned(&ghost));
}

#[test]
fn a_deleted_note_loses_its_pin_and_comes_back_unpinned() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "Alpha\n").unwrap();
    store.set_pinned(&a.id, true).unwrap();
    store.delete(&a.id).unwrap();
    assert!(!store.is_pinned(&a.id));
    let trashed = store.trashed().unwrap();
    store.restore(&trashed[0].key).unwrap();
    let back = store.list().unwrap();
    assert_eq!(back.len(), 1);
    assert!(!back[0].pinned);
}

#[test]
fn a_pin_for_a_file_removed_outside_mindmirror_is_dropped() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "Alpha\n").unwrap();
    store.set_pinned(&a.id, true).unwrap();
    fs::remove_file(dir.path().join("Alpha.md")).unwrap();
    assert!(store.refresh().unwrap());
    assert!(!store.is_pinned(&a.id));
    let json = fs::read_to_string(registry_file(dir.path())).unwrap();
    assert!(!json.contains("pinned"), "{json}");
}

#[test]
fn a_bad_pin_list_never_stops_the_folder_from_opening() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "Alpha\n").unwrap();
    let registry = registry_file(dir.path());
    let json = fs::read_to_string(&registry).unwrap();
    drop(store);
    for pins in [
        "null",
        "\"Alpha\"",
        "{}",
        "[\"../x\", 7, null]",
        &format!("[\"../x\", \"{a}\", \"{a}\", {{}}]", a = a.id),
    ] {
        let bad = json.replacen('{', &format!("{{\n  \"pinned\": {pins},"), 1);
        fs::write(&registry, &bad).unwrap();
        let store =
            Store::open(dir.path()).unwrap_or_else(|e| panic!("opens with pinned = {pins}: {e}"));
        let kept: Vec<&NoteId> = store.pinned().iter().collect();
        if pins.contains(a.id.as_str()) {
            assert_eq!(kept, [&a.id], "the valid id is kept once: {pins}");
        } else {
            assert!(kept.is_empty(), "nothing kept from {pins}");
        }
    }
}

#[test]
fn pins_keep_their_order_the_latest_first() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Alpha", "Alpha\n").unwrap();
    let b = store.create("Beta", "Beta\n").unwrap();
    let c = store.create("Gamma", "Gamma\n").unwrap();
    store.set_pinned(&b.id, true).unwrap();
    store.set_pinned(&a.id, true).unwrap();
    store.set_pinned(&c.id, true).unwrap();
    assert_eq!(store.pinned(), [c.id.clone(), a.id.clone(), b.id.clone()]);
    store.set_pinned(&a.id, false).unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.pinned(), [c.id, b.id]);
}
