use super::*;
use crate::HistoryEvent;
use crate::links::apply_edits;
use crate::testutil::{TempDir, registry_file, save};
use serde_json::json;

/// A store with one note, "Old", that has an image and a line of history.
fn with_note(dir: &TempDir) -> (Store, NoteId) {
    let mut store = Store::open(dir.path()).unwrap();
    let id = store
        .create("Old", "![a.png](Old.assets/a.png)\nbye\n")
        .unwrap()
        .id;
    store.add_asset(&id, "a.png", b"png").unwrap();
    store
        .history(&id)
        .unwrap()
        .append(&HistoryEvent::new("ask", json!("hi")))
        .unwrap();
    (store, id)
}

fn only_trashed(store: &Store) -> Trashed {
    let mut t = store.trashed().unwrap();
    assert_eq!(t.len(), 1, "one note in the trash: {t:?}");
    t.remove(0)
}

fn history_len(store: &Store, id: &NoteId) -> usize {
    store.history(id).unwrap().read().unwrap().events.len()
}

/// The note "Old" is fully back: text, image, history, the same id, and the trash is empty.
fn assert_back(store: &mut Store, dir: &TempDir, id: &NoteId) {
    let meta = store.meta(id).unwrap();
    assert_eq!(meta.title, "Old");
    assert_eq!(store.read(id).unwrap(), "![a.png](Old.assets/a.png)\nbye\n");
    assert_eq!(
        fs::read(dir.path().join("Old.assets/a.png")).unwrap(),
        b"png"
    );
    assert_eq!(history_len(store, id), 1);
    assert!(store.trashed().unwrap().is_empty());
    assert_eq!(fs::read_dir(store.trash_dir()).unwrap().count(), 0);
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn deleted_notes_are_listed_and_come_back_whole() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    let bin = store.delete(&id).unwrap();
    assert!(!bin.join(DELETING).exists(), "the journal goes once done");

    let t = only_trashed(&store);
    assert_eq!(t.id, id);
    assert_eq!(t.title, "Old");
    assert_eq!(t.path, bin.join("Old.md"));
    assert!(t.deleted <= SystemTime::now());
    assert_eq!(
        store.read_trashed(&t.key).unwrap(),
        "![a.png](Old.assets/a.png)\nbye\n"
    );
    assert!(store.list().unwrap().is_empty());

    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.id, id);
    assert_eq!(r.old_title, "Old");
    assert!(r.link_edits("![a.png](Old.assets/a.png)").is_empty());
    assert_back(&mut store, &dir, &id);
    // The id survives a reopen too.
    let mut store = Store::open(dir.path()).unwrap();
    assert_back(&mut store, &dir, &id);
    // And it can go round again.
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    store.restore(&t.key).unwrap();
    assert_back(&mut store, &dir, &id);
}

#[test]
fn a_taken_name_gets_a_number_and_links_follow_the_assets() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let other = store.create("old", "someone else's").unwrap().id;

    let t = only_trashed(&store);
    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.id, id);
    assert_eq!(r.meta.title, "Old 2");
    assert_eq!(r.old_title, "Old");
    assert!(dir.path().join("Old 2.assets/a.png").is_file());
    assert!(!dir.path().join("Old.assets").exists());
    // The text isn't rewritten; the app applies these as an undoable edit.
    let text = store.read(&id).unwrap();
    assert_eq!(text, "![a.png](Old.assets/a.png)\nbye\n");
    let fixed = apply_edits(&text, &r.link_edits(&text));
    assert_eq!(fixed, "![a.png](Old%202.assets/a.png)\nbye\n");
    assert_eq!(store.read(&other).unwrap(), "someone else's");
    assert_eq!(history_len(&store, &id), 1);
}

#[test]
fn a_leftover_assets_folder_also_counts_as_taken() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    fs::create_dir(dir.path().join("Old.assets")).unwrap();
    fs::write(dir.path().join("Old.assets/keep.txt"), "mine").unwrap();
    let t = only_trashed(&store);
    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.title, "Old 2");
    assert_eq!(
        fs::read_to_string(dir.path().join("Old.assets/keep.txt")).unwrap(),
        "mine"
    );
    assert!(dir.path().join("Old 2.assets/a.png").is_file());
}

#[test]
fn a_taken_id_gets_a_new_one_and_both_histories_are_kept() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    // A stray history file under the old id (hand-made, or another tool's).
    fs::write(store.history_path(&id), "{\"kind\":\"x\"}\n").unwrap();

    let t = only_trashed(&store);
    let r = store.restore(&t.key).unwrap();
    assert_ne!(r.meta.id, id);
    assert_eq!(r.meta.title, "Old");
    assert_eq!(history_len(&store, &r.meta.id), 1);
    assert_eq!(
        fs::read_to_string(store.history_path(&id)).unwrap(),
        "{\"kind\":\"x\"}\n"
    );
}

#[test]
fn a_note_with_no_assets_or_history_comes_back() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Plain", "just text").unwrap().id;
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.id, id);
    assert_eq!(store.read(&id).unwrap(), "just text");
    assert!(!dir.path().join("Plain.assets").exists());
    assert!(!store.history_path(&id).exists());
    assert!(store.trashed().unwrap().is_empty());
}

#[test]
fn purge_deletes_for_good_and_only_inside_the_trash() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    let bin = store.delete(&id).unwrap();
    let t = only_trashed(&store);
    store.purge(&t.key).unwrap();
    assert!(!bin.exists());
    assert!(store.trashed().unwrap().is_empty());
    assert!(matches!(store.purge(&t.key), Err(Error::NotInTrash(_))));
    assert!(matches!(store.restore(&t.key), Err(Error::NotInTrash(_))));
    assert!(matches!(
        store.read_trashed(&t.key),
        Err(Error::NotInTrash(_))
    ));
}

#[cfg(unix)]
#[test]
fn a_link_in_the_trash_is_never_followed() {
    let dir = TempDir::new();
    let outside = TempDir::new();
    fs::write(outside.path().join("Precious.md"), "keep me").unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    fs::create_dir_all(store.trash_dir()).unwrap();
    let name = "abc-123";
    std::os::unix::fs::symlink(outside.path(), store.trash_dir().join(name)).unwrap();
    assert!(store.trashed().unwrap().is_empty());
    let key = TrashKey::parse(name).unwrap();
    assert!(matches!(store.purge(&key), Err(Error::NotInTrash(_))));
    assert!(matches!(store.restore(&key), Err(Error::NotInTrash(_))));
    assert_eq!(
        fs::read_to_string(outside.path().join("Precious.md")).unwrap(),
        "keep me"
    );
}

#[test]
fn odd_folders_in_the_trash_are_skipped_and_the_list_is_newest_first() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("A", "a").unwrap().id;
    let b = store.create("B", "b").unwrap().id;
    store.delete(&a).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    store.delete(&b).unwrap();
    let trash = store.trash_dir();
    fs::create_dir(trash.join("not a key")).unwrap();
    fs::create_dir(trash.join("x-1")).unwrap();
    fs::write(trash.join("x-1/one.md"), "").unwrap();
    fs::write(trash.join("x-1/two.md"), "").unwrap();
    fs::create_dir(trash.join("y-2")).unwrap();
    fs::write(trash.join("z-3"), "a file").unwrap();

    let titles: Vec<_> = store
        .trashed()
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, ["B", "A"]);
}

#[test]
fn trash_keys_parse_only_id_dash_millis() {
    assert!(TrashKey::parse("0123abcd-1766400000000").is_some());
    assert!(TrashKey::parse("with-dash-1766400000000").is_some());
    for bad in [
        "",
        "abc",
        "abc-",
        "-123",
        "abc-12x",
        "a/b-1",
        "..-1",
        "abc-123456789012345678901",
    ] {
        assert!(TrashKey::parse(bad).is_none(), "{bad:?}");
    }
    let k = TrashKey::parse("with-dash-17").unwrap();
    assert_eq!(k.id().as_str(), "with-dash");
    assert_eq!(k.as_str(), "with-dash-17");
}

// Crashes. Each test stops a delete or restore after some of its steps by doing those steps by
// hand, then opens the folder again as the app would after a crash.

/// What a delete does, cut short after `moved` of its moves (and before the registry save).
fn crash_delete(store: &Store, id: &NoteId, moved: usize) -> PathBuf {
    let name = store.file_name(id).unwrap().to_owned();
    let bin = store
        .trash_dir()
        .join(format!("{id}-{}", crate::fsutil::now_ms()));
    fs::create_dir_all(&bin).unwrap();
    begin_delete(&bin, id, &name).unwrap();
    for (from, to) in store.delete_moves(&bin, id, &name).iter().take(moved) {
        fs::rename(from, to).unwrap();
    }
    bin
}

#[test]
fn a_delete_cut_short_before_anything_moved_is_dropped_on_open() {
    let dir = TempDir::new();
    let (store, id) = with_note(&dir);
    let bin = crash_delete(&store, &id, 0);
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    // The delete never began: the note stays, whole, and the journal goes.
    assert_eq!(store.meta(&id).unwrap().title, "Old");
    assert!(dir.path().join("Old.assets/a.png").is_file());
    assert_eq!(history_len(&store, &id), 1);
    assert!(!bin.exists());
    assert!(store.trashed().unwrap().is_empty());
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn a_delete_cut_short_is_finished_on_open() {
    for moved in 1..=3 {
        let dir = TempDir::new();
        let (store, id) = with_note(&dir);
        let bin = crash_delete(&store, &id, moved);
        drop(store);

        let mut store = Store::open(dir.path()).unwrap();
        assert!(store.list().unwrap().is_empty(), "after {moved} moves");
        assert!(!dir.path().join("Old.md").exists());
        assert!(!dir.path().join("Old.assets").exists());
        assert!(!store.history_path(&id).exists());
        let t = only_trashed(&store);
        assert_eq!(t.path, bin.join("Old.md"));
        assert!(!bin.join(DELETING).exists());
        store.restore(&t.key).unwrap();
        assert_back(&mut store, &dir, &id);
    }
}

#[test]
fn a_pinned_note_whose_delete_was_cut_short_comes_back_unpinned() {
    for moved in 1..=3 {
        let dir = TempDir::new();
        let (mut store, id) = with_note(&dir);
        store.set_pinned(&id, true).unwrap();
        crash_delete(&store, &id, moved);
        drop(store);

        // As after a delete that wasn't cut short: no pin while it's in the trash, none after.
        let mut store = Store::open(dir.path()).unwrap();
        assert!(!store.is_pinned(&id), "after {moved} moves");
        let t = only_trashed(&store);
        store.restore(&t.key).unwrap();
        assert!(!store.is_pinned(&id), "restored after {moved} moves");
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        assert!(!store.list().unwrap()[0].pinned, "opened again");
    }
}

/// A delete whose registry save failed, and whose moves couldn't be undone either, is finished
/// by a restore in the same run.
#[test]
fn a_pinned_note_put_back_from_a_half_done_delete_is_unpinned() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.set_pinned(&id, true).unwrap();
    crash_delete(&store, &id, 3);
    let t = only_trashed(&store);
    store.restore(&t.key).unwrap();
    assert!(!store.is_pinned(&id));
    assert_back(&mut store, &dir, &id);
    let store = Store::open(dir.path()).unwrap();
    assert!(!store.is_pinned(&id), "opened again");
}

#[test]
fn a_delete_whose_registry_save_was_lost_is_finished_on_open() {
    let dir = TempDir::new();
    let (store, id) = with_note(&dir);
    crash_delete(&store, &id, 3);
    // The registry on disk still names the note.
    assert!(
        fs::read_to_string(registry_file(dir.path()))
            .unwrap()
            .contains(id.as_str())
    );
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.list().unwrap().is_empty());
    let t = only_trashed(&store);
    store.restore(&t.key).unwrap();
    assert_back(&mut store, &dir, &id);
}

#[test]
fn an_empty_trash_folder_from_a_crash_is_cleared() {
    let dir = TempDir::new();
    let (store, id) = with_note(&dir);
    let bin = store.trash_dir().join(format!("{id}-1"));
    fs::create_dir_all(&bin).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(!bin.exists());
    assert_eq!(store.list().unwrap().len(), 1, "the note stays put");
}

/// What a restore does, cut short after `moved` of its moves, before the registry save.
fn crash_restore(store: &Store, key: &TrashKey, moved: usize) {
    let bin = store.bin(key).unwrap();
    let j = store.plan_restore(&bin, key).unwrap();
    write_journal(&bin.join(RESTORING), &j).unwrap();
    let (from_stem, to_stem) = (stem_of(&j.from), stem_of(&j.to));
    let moves = [
        (
            bin.join(format!("{}.jsonl", key.id())),
            store.history_path(&j.id),
        ),
        (
            bin.join(format!("{from_stem}{ASSETS_SUFFIX}")),
            store.root.join(format!("{to_stem}{ASSETS_SUFFIX}")),
        ),
        (bin.join(&j.from), store.root.join(&j.to)),
    ];
    for (from, to) in moves.iter().take(moved) {
        fs::rename(from, to).unwrap();
    }
}

#[test]
fn a_restore_cut_short_is_finished_on_open_with_its_id_and_history() {
    for moved in 0..=3 {
        let dir = TempDir::new();
        let (mut store, id) = with_note(&dir);
        store.delete(&id).unwrap();
        let t = only_trashed(&store);
        crash_restore(&store, &t.key, moved);
        drop(store);

        let mut store = Store::open(dir.path()).unwrap();
        if moved == 0 {
            // Nothing had moved: the note is simply still in the trash.
            let t = only_trashed(&store);
            assert!(!store.bin(&t.key).unwrap().join(RESTORING).exists());
            store.restore(&t.key).unwrap();
        }
        assert_back(&mut store, &dir, &id);
    }
}

#[test]
fn a_restore_whose_journal_outlived_it_is_harmless() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    let bin = store.bin(&t.key).unwrap();
    let j = store.plan_restore(&bin, &t.key).unwrap();
    store.restore(&t.key).unwrap();
    // As if the crash came after the registry save but before the journal went.
    fs::create_dir_all(&bin).unwrap();
    write_journal(&bin.join(RESTORING), &j).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert_back(&mut store, &dir, &id);
}

#[test]
fn a_restore_left_half_done_finishes_when_asked_again() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    crash_restore(&store, &t.key, 2);
    // Without reopening (the app kept running): Restore again finishes it.
    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.id, id);
    assert_back(&mut store, &dir, &id);
}

#[test]
fn a_restore_planned_but_not_started_plans_again_if_the_name_was_taken() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    crash_restore(&store, &t.key, 0);
    fs::write(dir.path().join("Old.md"), "made in another app").unwrap();
    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.title, "Old 2");
    assert_eq!(
        fs::read_to_string(dir.path().join("Old.md")).unwrap(),
        "made in another app"
    );
    assert_eq!(history_len(&store, &id), 1);
}

#[test]
fn a_started_restore_never_overwrites_a_file_that_took_its_name() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    crash_restore(&store, &t.key, 2);
    fs::write(dir.path().join("Old.md"), "made in another app").unwrap();
    assert!(matches!(
        store.restore(&t.key),
        Err(Error::AlreadyExists(_))
    ));
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    // Nothing lost: the other file is untouched, and this note is still in the trash with its
    // journal, its image and history already beside the notes.
    assert_eq!(
        fs::read_to_string(dir.path().join("Old.md")).unwrap(),
        "made in another app"
    );
    let t = only_trashed(&store);
    assert_eq!(
        store.read_trashed(&t.key).unwrap(),
        "![a.png](Old.assets/a.png)\nbye\n"
    );
    assert!(dir.path().join("Old.assets/a.png").is_file());
    assert_eq!(
        fs::read_to_string(store.history_path(&id))
            .unwrap()
            .lines()
            .count(),
        1
    );
    // Once the other file moves out of the way, Restore finishes the job.
    fs::rename(dir.path().join("Old.md"), dir.path().join("Other.md")).unwrap();
    let r = store.restore(&t.key).unwrap();
    assert_eq!(r.meta.id, id);
    assert_eq!(r.meta.title, "Old");
    assert_eq!(store.list().unwrap().len(), 2);
    assert!(store.trashed().unwrap().is_empty());
}

#[test]
fn a_restore_whose_note_was_removed_by_hand_after_a_crash_registers_nothing() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    crash_restore(&store, &t.key, 3);
    fs::remove_file(dir.path().join("Old.md")).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(matches!(store.meta(&id), Err(Error::NotFound(_))));
}

#[test]
fn delete_moves_everything_to_trash() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Old", "bye").unwrap().id;
    store.add_asset(&id, "a.png", b"1").unwrap();
    store
        .history(&id)
        .unwrap()
        .append(&HistoryEvent::new("ask", json!("hi")))
        .unwrap();

    let bin = store.delete(&id).unwrap();
    assert!(bin.starts_with(store.trash_dir()));
    assert_eq!(fs::read_to_string(bin.join("Old.md")).unwrap(), "bye");
    assert!(bin.join("Old.assets/a.png").is_file());
    assert!(bin.join(format!("{id}.jsonl")).is_file());
    assert!(!dir.path().join("Old.md").exists());
    assert!(!dir.path().join("Old.assets").exists());
    assert!(matches!(store.read(&id), Err(Error::NotFound(_))));
    assert!(store.list().unwrap().is_empty());
    assert_eq!(store.create("Old", "").unwrap().title, "Old");
}

#[test]
fn delete_of_a_note_already_gone_leaves_it_registered_and_no_trash() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Gone", "").unwrap().id;
    fs::remove_file(dir.path().join("Gone.md")).unwrap();
    assert!(matches!(store.delete(&id), Err(Error::Missing(_))));
    // Nothing half-done: no empty trash folder, and refresh is what drops the id.
    let trash = fs::read_dir(store.trash_dir()).map_or(0, |d| d.count());
    assert_eq!(trash, 0);
    assert!(store.meta(&id).is_ok());
}

// Leftover or failed journals, and restoring into a folder that changed since the delete.

#[test]
fn a_leftover_delete_journal_never_sends_a_recovered_note_back() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    let bin = store.delete(&id).unwrap();
    // As if the delete finished but its journal couldn't be removed.
    begin_delete(&bin, &id, "Old.md").unwrap();
    let t = only_trashed(&store);
    store.restore(&t.key).unwrap();
    assert!(!bin.exists(), "the trash folder and its journal are gone");
    save(&store, &id, "edited after recovering\n");
    drop(store);

    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.read(&id).unwrap(), "edited after recovering\n");
    assert!(dir.path().join("Old.assets/a.png").is_file());
    assert_eq!(history_len(&store, &id), 1);
    assert!(store.trashed().unwrap().is_empty());
}

#[test]
fn a_stale_delete_journal_is_never_replayed_against_a_note_in_the_folder() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    let bin = store.delete(&id).unwrap();
    let t = only_trashed(&store);
    store.restore(&t.key).unwrap();
    // A journal turns up again for the same id and name, with a copy of the note beside it
    // (hand-made, or another tool's): the note in the folder is registered and stays.
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("Old.md"), "old copy").unwrap();
    begin_delete(&bin, &id, "Old.md").unwrap();
    // Only an unfinished delete moves anything: here the registry still names the file, so make
    // the journal belong to another note's id.
    let other = store.create("Other", "other").unwrap().id;
    fs::rename(&bin, store.trash_dir().join(format!("{other}-5"))).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert_eq!(
        store.read(&id).unwrap(),
        "![a.png](Old.assets/a.png)\nbye\n"
    );
    assert!(dir.path().join("Old.assets/a.png").is_file());
    assert_eq!(store.read(&other).unwrap(), "other");
    assert_eq!(store.list().unwrap().len(), 2);
}

#[test]
fn a_delete_whose_registry_save_fails_puts_everything_back() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    // A folder where the registry file goes makes its atomic save fail.
    let registry = registry_file(dir.path());
    fs::remove_file(&registry).unwrap();
    fs::create_dir(&registry).unwrap();

    assert!(store.delete(&id).is_err());
    assert_eq!(store.meta(&id).unwrap().title, "Old");
    assert_eq!(
        store.read(&id).unwrap(),
        "![a.png](Old.assets/a.png)\nbye\n"
    );
    assert!(dir.path().join("Old.assets/a.png").is_file());
    assert_eq!(history_len(&store, &id), 1);
    assert_eq!(fs::read_dir(store.trash_dir()).map_or(0, |d| d.count()), 0);
    // And it can still be saved and deleted once the registry can be written.
    save(&store, &id, "still saving\n");
    fs::remove_dir(&registry).unwrap();
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    assert_eq!(store.read_trashed(&t.key).unwrap(), "still saving\n");
}

#[test]
fn a_replayed_restore_without_its_note_moves_nothing_back() {
    let dir = TempDir::new();
    let (mut store, id) = with_note(&dir);
    store.delete(&id).unwrap();
    let t = only_trashed(&store);
    let bin = store.bin(&t.key).unwrap();
    let j = store.plan_restore(&bin, &t.key).unwrap();
    write_journal(&bin.join(RESTORING), &j).unwrap();
    // The note's file is gone from the trash (removed by hand) before the restore moved it.
    fs::remove_file(bin.join("Old.md")).unwrap();
    drop(store);
    let mut store = Store::open(dir.path()).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(
        !dir.path().join("Old.assets").exists(),
        "images stay in the trash"
    );
    assert!(bin.join("Old.assets/a.png").is_file());
    assert!(!store.history_path(&id).exists());
}

#[cfg(unix)]
#[test]
fn a_note_never_goes_back_into_a_folder_that_became_a_symlink() {
    let dir = TempDir::new();
    let outside = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.delete(&a.id).unwrap();
    let t = only_trashed(&store);
    fs::remove_dir(dir.path().join("Work")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("Work")).unwrap();
    let back = store.restore(&t.key).unwrap();
    // Back at the top, inside the notes folder, with its id.
    assert_eq!(back.meta.folder, None);
    assert_eq!(back.meta.id, a.id);
    assert_eq!(
        fs::read_to_string(dir.path().join("Plan.md")).unwrap(),
        "Plan\n"
    );
    assert_eq!(
        fs::read_dir(outside.path()).unwrap().count(),
        0,
        "nothing written outside"
    );
    assert_eq!(store.list().unwrap().len(), 1);
}

/// On a case-sensitive disk a real `Work` and a symlink `work` can sit side by side: the note
/// goes back into the real one with its exact name, whichever the listing shows first.
#[cfg(unix)]
#[test]
fn a_note_goes_back_into_its_real_folder_beside_a_symlink_differing_in_case() {
    let dir = TempDir::new();
    let outside = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store.delete(&a.id).unwrap();
    let t = only_trashed(&store);
    if std::os::unix::fs::symlink(outside.path(), dir.path().join("work")).is_err()
        || !dir.path().join("Work").is_dir()
    {
        return; // a case-insensitive disk: the two can't both be there
    }
    let back = store.restore(&t.key).unwrap();
    assert_eq!(back.meta.folder.as_deref(), Some("Work"));
    assert!(dir.path().join("Work").join("Plan.md").is_file());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn a_note_goes_back_into_its_folder_renamed_only_in_case() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    store
        .history(&a.id)
        .unwrap()
        .append(&HistoryEvent::new("ask", json!("hi")))
        .unwrap();
    store.delete(&a.id).unwrap();
    let t = only_trashed(&store);
    // Renamed outside mindmirror, case only (two steps, as on a case-insensitive disk).
    fs::rename(dir.path().join("Work"), dir.path().join("tmp-x")).unwrap();
    fs::rename(dir.path().join("tmp-x"), dir.path().join("work")).unwrap();
    let back = store.restore(&t.key).unwrap();
    assert_eq!(back.meta.folder.as_deref(), Some("work"));
    assert_eq!(back.meta.id, a.id, "the same note, with its history");
    assert_eq!(history_len(&store, &a.id), 1);
    assert!(dir.path().join("work").join("Plan.md").is_file());
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.eq_ignore_ascii_case("work"))
        .collect();
    assert_eq!(names, ["work"], "no second folder made");
}
