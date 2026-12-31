use std::path::Path;
use std::time::SystemTime;

use super::*;
use crate::Error;
use crate::store::META_DIR;
use crate::store::registry::Registry;
use crate::sync::{Stamps, tick};
use crate::testutil::{TempDir, registry_file, titles};

#[test]
fn a_note_still_in_icloud_keeps_its_id_and_comes_back_when_downloaded() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let id = store.create("Trip", "Trip\n").unwrap().id;
    store.create("Other", "Other\n").unwrap();
    // macOS moves the file out and leaves a placeholder while it's only in iCloud.
    fs::rename(
        dir.path().join("Trip.md"),
        dir.path().join(".Trip.md.icloud"),
    )
    .unwrap();
    assert_eq!(titles(&mut store), ["Other"]);
    assert_eq!(store.not_downloaded(), 1);
    // Its name is still taken: a new note doesn't take it.
    assert_eq!(store.create("Trip", "").unwrap().title, "Trip 2");
    // Downloaded again: the same id, so the same history.
    fs::rename(
        dir.path().join(".Trip.md.icloud"),
        dir.path().join("Trip.md"),
    )
    .unwrap();
    assert_eq!(titles(&mut store), ["Other", "Trip", "Trip 2"]);
    assert_eq!(store.not_downloaded(), 0);
    assert_eq!(store.meta(&id).unwrap().title, "Trip");
    // A placeholder for something that isn't a note is no note.
    fs::write(dir.path().join(".photo.png.icloud"), "").unwrap();
    fs::write(dir.path().join(".icloud"), "").unwrap();
    store.refresh().unwrap();
    assert_eq!(store.not_downloaded(), 0);
}

#[test]
fn a_note_another_mac_made_keeps_the_id_it_was_made_with() {
    let dir = TempDir::new();
    let mut here = Store::open(dir.path()).unwrap();
    here.create("Mine", "Mine\n").unwrap();
    // The other Mac's mindmirror, on the same synced folder, makes a note.
    let mut there = Store::open(dir.path()).unwrap();
    let theirs = there.create("Theirs", "Theirs\n").unwrap().id;
    here.refresh().unwrap();
    let ids: Vec<NoteId> = here.notes().into_iter().map(|m| m.id).collect();
    assert!(ids.contains(&theirs), "the registry on disk gave its id");
    // An id from disk that's taken here is not reused.
    fs::write(dir.path().join("Third.md"), "").unwrap();
    let reg = registry_file(dir.path());
    let mut on_disk: Registry = serde_json::from_slice(&fs::read(&reg).unwrap()).unwrap();
    // A hand edit: no stamp, so it's no later than what this copy has.
    on_disk.notes.insert(theirs.clone(), "Third.md".into());
    on_disk.stamps.notes.remove(&theirs);
    fs::write(&reg, serde_json::to_vec(&on_disk).unwrap()).unwrap();
    here.refresh().unwrap();
    let third = here
        .notes()
        .into_iter()
        .find(|m| m.title == "Third")
        .unwrap();
    assert_ne!(third.id, theirs);
    assert_eq!(here.meta(&theirs).unwrap().title, "Theirs");
}

#[test]
fn a_registry_still_in_icloud_isnt_replaced() {
    let dir = TempDir::new();
    Store::open(dir.path()).unwrap().create("A", "A\n").unwrap();
    let reg = registry_file(dir.path());
    fs::rename(&reg, dir.path().join(META_DIR).join(".notes.json.icloud")).unwrap();
    assert!(matches!(
        Store::open(dir.path()),
        Err(Error::NotDownloaded(_))
    ));
    assert!(!reg.exists(), "no new registry was written");
}

#[test]
fn a_registry_that_went_back_to_icloud_isnt_written_beside() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create("First", "").unwrap();
    let reg = registry_file(dir.path());
    fs::rename(&reg, dir.path().join(META_DIR).join(".notes.json.icloud")).unwrap();
    assert!(matches!(
        store.create("New", ""),
        Err(Error::NotDownloaded(_))
    ));
    assert!(!reg.exists());
    assert!(!dir.path().join("New.md").exists(), "nothing left behind");
}

#[test]
fn saving_keeps_the_notes_another_mac_saved_meanwhile() {
    let dir = TempDir::new();
    let mut here = Store::open(dir.path()).unwrap();
    here.create("Mine", "Mine\n").unwrap();
    // The other Mac saves a note while this one is open.
    let mut there = Store::open(dir.path()).unwrap();
    let theirs = there.create("Theirs", "Theirs\n").unwrap().id;
    // This Mac saves its registry before it has looked at the folder again.
    let gone = here.create("Gone", "").unwrap().id;
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap();
    assert_eq!(
        on_disk.notes.get(&theirs).map(String::as_str),
        Some("Theirs.md")
    );
    // A note this Mac deleted doesn't come back from the other Mac's copy.
    here.delete(&gone).unwrap();
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap();
    assert!(!on_disk.notes.contains_key(&gone));
    here.refresh().unwrap();
    assert_eq!(here.meta(&theirs).unwrap().title, "Theirs");
}

#[test]
fn a_note_another_mac_pinned_comes_in_pinned() {
    let dir = TempDir::new();
    let mut here = Store::open(dir.path()).unwrap();
    here.create("Mine", "Mine\n").unwrap();
    let mut there = Store::open(dir.path()).unwrap();
    let theirs = there.create("Theirs", "Theirs\n").unwrap().id;
    there.set_pinned(&theirs, true).unwrap();
    here.refresh().unwrap();
    assert!(here.is_pinned(&theirs));
    let unpinned = there.create("Plain", "").unwrap().id;
    here.refresh().unwrap();
    assert!(!here.is_pinned(&unpinned));
}

#[test]
fn pins_and_unpins_on_either_mac_reach_the_other_and_survive_its_saves() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    let both = a.create("Both", "Both\n").unwrap().id;
    let mine = a.create("Mine", "Mine\n").unwrap().id;
    let mut b = Store::open(dir.path()).unwrap();
    // B pins a note both Macs know: A picks it up.
    b.set_pinned(&both, true).unwrap();
    a.refresh().unwrap();
    assert!(a.is_pinned(&both));
    // B unpins it again, and before A looks, A pins another note: neither is undone.
    b.set_pinned(&both, false).unwrap();
    a.set_pinned(&mine, true).unwrap();
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap();
    assert_eq!(
        on_disk.pinned,
        vec![mine.clone()],
        "B's unpin and A's pin both stand"
    );
    a.refresh().unwrap();
    assert!(!a.is_pinned(&both));
    assert!(a.is_pinned(&mine));
    // B's next save keeps A's pin, and a relaunch of B shows it.
    b.create("Another", "").unwrap();
    let b = Store::open(dir.path()).unwrap();
    assert!(b.is_pinned(&mine));
    assert!(!b.is_pinned(&both));
}

#[test]
fn a_pin_made_before_the_note_arrived_is_kept() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    a.create("A's", "").unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    let x = b.create("X", "X\n").unwrap().id;
    b.set_pinned(&x, true).unwrap();
    // A saves before it has looked at the folder again.
    a.create("Another", "").unwrap();
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap();
    assert!(on_disk.pinned.contains(&x));
    a.refresh().unwrap();
    assert!(a.is_pinned(&x));
}

#[test]
fn a_pin_whose_registry_arrives_before_the_note_file_is_kept() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    a.create("A's", "").unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    let x = b.create("X", "X\n").unwrap().id;
    b.set_pinned(&x, true).unwrap();
    // iCloud brought B's registry here, but no trace of X.md yet.
    let away = TempDir::new();
    fs::rename(dir.path().join("X.md"), away.path().join("X.md")).unwrap();
    a.refresh().unwrap();
    a.create("Another", "").unwrap();
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap();
    assert!(on_disk.notes.contains_key(&x), "B's entry stays");
    assert!(on_disk.pinned.contains(&x), "and so does B's pin");
    // The file arrives: it comes in with B's id, pinned.
    fs::rename(away.path().join("X.md"), dir.path().join("X.md")).unwrap();
    a.refresh().unwrap();
    let meta = a.notes().into_iter().find(|m| m.title == "X").unwrap();
    assert_eq!(meta.id, x);
    assert!(a.is_pinned(&x));
}

#[test]
fn a_note_deleted_here_doesnt_come_back_from_an_older_registry() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    let gone = a.create("Gone", "Gone\n").unwrap().id;
    a.set_pinned(&gone, true).unwrap();
    let older = fs::read(registry_file(dir.path())).unwrap();
    a.delete(&gone).unwrap();
    // Another Mac's registry from before the delete lands here.
    fs::write(registry_file(dir.path()), older).unwrap();
    a.create("Other", "").unwrap();
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap();
    assert!(!on_disk.notes.contains_key(&gone));
    assert!(!on_disk.pinned.contains(&gone));
}

fn registry_on_disk_now(dir: &TempDir) -> Registry {
    serde_json::from_slice(&fs::read(registry_file(dir.path())).unwrap()).unwrap()
}

#[test]
fn a_folder_renamed_on_another_mac_keeps_its_notes_ids_and_pins_files_first() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    a.create_folder("Work").unwrap();
    let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    a.set_pinned(&plan.id, true).unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    // iCloud moves the folder on B before A's registry arrives.
    fs::rename(dir.path().join("Work"), dir.path().join("Office")).unwrap();
    b.refresh().unwrap();
    let moved = b.notes().into_iter().find(|m| m.title == "Plan").unwrap();
    assert_eq!(moved.id, plan.id);
    assert_eq!(moved.folder.as_deref(), Some("Office"));
    assert!(b.is_pinned(&plan.id));
}

#[test]
fn a_folder_renamed_on_another_mac_keeps_its_notes_ids_registry_first() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    a.create_folder("Work").unwrap();
    let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    a.set_pinned(&plan.id, true).unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    // A's registry, after its rename, arrives first.
    let mut renamed = registry_on_disk_now(&dir);
    renamed
        .notes
        .insert(plan.id.clone(), "Office/Plan.md".to_owned());
    renamed.stamps.notes.insert(plan.id.clone(), tick(None));
    fs::write(
        registry_file(dir.path()),
        serde_json::to_vec(&renamed).unwrap(),
    )
    .unwrap();
    // B saves meanwhile, writing its own older entry over A's.
    b.create("Other", "").unwrap();
    // Then the folder moves.
    fs::rename(dir.path().join("Work"), dir.path().join("Office")).unwrap();
    b.refresh().unwrap();
    let moved = b.notes().into_iter().find(|m| m.title == "Plan").unwrap();
    assert_eq!(moved.id, plan.id);
    assert!(b.is_pinned(&plan.id));
    assert_eq!(
        registry_on_disk_now(&dir)
            .notes
            .get(&plan.id)
            .map(String::as_str),
        Some("Office/Plan.md")
    );
}

#[test]
fn a_pin_from_another_mac_survives_a_relaunch_before_its_note_arrives() {
    let dir = TempDir::new();
    Store::open(dir.path()).unwrap().create("A's", "").unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    let x = b.create("X", "X\n").unwrap().id;
    b.set_pinned(&x, true).unwrap();
    let away = TempDir::new();
    fs::rename(dir.path().join("X.md"), away.path().join("X.md")).unwrap();
    // A launches now, and saves.
    let mut a = Store::open(dir.path()).unwrap();
    a.create("Another", "").unwrap();
    let on_disk = registry_on_disk_now(&dir);
    assert!(on_disk.pinned.contains(&x));
    fs::rename(away.path().join("X.md"), dir.path().join("X.md")).unwrap();
    a.refresh().unwrap();
    assert!(a.is_pinned(&x));
}

#[test]
fn a_note_deleted_here_stays_gone_after_a_relaunch() {
    let (dir, mine) = (TempDir::new(), TempDir::new());
    let seen = mine.path().join("seen.json");
    let mut a = Store::open_remembering(dir.path(), Some(seen.clone())).unwrap();
    let gone = a.create("Gone", "Gone\n").unwrap().id;
    a.set_pinned(&gone, true).unwrap();
    let older = fs::read(registry_file(dir.path())).unwrap();
    a.delete(&gone).unwrap();
    drop(a);
    // Relaunch, then another Mac's registry from before the delete lands.
    let mut a = Store::open_remembering(dir.path(), Some(seen)).unwrap();
    fs::write(registry_file(dir.path()), older).unwrap();
    a.create("Other", "").unwrap();
    let on_disk = registry_on_disk_now(&dir);
    assert!(!on_disk.notes.contains_key(&gone));
    assert!(!on_disk.pinned.contains(&gone));
}

#[test]
fn a_new_file_never_takes_the_id_of_a_note_in_recently_deleted() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    let y = a.create("Y", "Y\n").unwrap().id;
    let older = fs::read(registry_file(dir.path())).unwrap();
    a.delete(&y).unwrap();
    fs::write(registry_file(dir.path()), older).unwrap();
    // An unrelated Y.md arrives.
    fs::write(dir.path().join("Y.md"), "Something else\n").unwrap();
    a.refresh().unwrap();
    let new = a.notes().into_iter().find(|m| m.title == "Y").unwrap();
    assert_ne!(new.id, y);
    // The real Y comes back from Recently Deleted with its own id.
    let key = a.trashed().unwrap()[0].key.clone();
    let restored = a.restore(&key).unwrap();
    assert_eq!(restored.meta.id, y);
}

/// Two Macs: each test folder stands in for one Mac's copy of the notes folder, and these
/// stand in for iCloud bringing one thing across.
fn bring_registry(from: &TempDir, to: &TempDir) {
    let reg = |d: &TempDir| registry_file(d.path());
    fs::copy(reg(from), reg(to)).unwrap();
}

fn mirror(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            mirror(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn id_of(s: &Store, title: &str, folder: Option<&str>) -> Option<NoteId> {
    s.notes()
        .into_iter()
        .find(|m| m.title == title && m.folder.as_deref() == folder)
        .map(|m| m.id)
}

#[test]
fn a_folder_renamed_elsewhere_while_the_note_is_only_in_icloud_here_keeps_its_id() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    a.create_folder("Work").unwrap();
    let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    a.set_pinned(&plan.id, true).unwrap();
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    // macOS evicts the file on B.
    fs::remove_file(db.path().join("Work/Plan.md")).unwrap();
    fs::write(db.path().join("Work/.Plan.md.icloud"), "").unwrap();
    b.refresh().unwrap();
    // A renames the folder; iCloud renames it on B, then B downloads the file.
    a.rename_folder("Work", "Office").unwrap();
    fs::rename(db.path().join("Work"), db.path().join("Office")).unwrap();
    b.refresh().unwrap();
    assert_eq!(
        b.registry.notes.get(&plan.id).map(String::as_str),
        Some("Office/Plan.md"),
        "the placeholder keeps the id while it waits"
    );
    fs::remove_file(db.path().join("Office/.Plan.md.icloud")).unwrap();
    fs::write(db.path().join("Office/Plan.md"), "Plan\n").unwrap();
    b.refresh().unwrap();
    assert_eq!(id_of(&b, "Plan", Some("Office")), Some(plan.id.clone()));
    assert!(b.is_pinned(&plan.id));
    // The registries cross: both Macs keep the id and the pin.
    bring_registry(&da, &db);
    b.refresh().unwrap();
    b.create("Other", "").unwrap();
    bring_registry(&db, &da);
    a.refresh().unwrap();
    assert_eq!(id_of(&b, "Plan", Some("Office")), Some(plan.id.clone()));
    assert!(a.is_pinned(&plan.id) && b.is_pinned(&plan.id));
}

#[test]
fn a_moved_note_never_gives_its_id_to_another_new_file_with_its_name() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    a.create_folder("Work").unwrap();
    a.create_folder("Home").unwrap();
    a.create_folder("Archive").unwrap();
    let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    a.set_pinned(&plan.id, true).unwrap();
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    a.move_to(&plan.id, Some("Home")).unwrap();
    let (other, _) = a
        .create_in(Some("Archive"), "Plan", "Other plan\n")
        .unwrap();
    // Both files reach B before the registry.
    fs::rename(
        db.path().join("Work/Plan.md"),
        db.path().join("Home/Plan.md"),
    )
    .unwrap();
    fs::write(db.path().join("Archive/Plan.md"), "Other plan\n").unwrap();
    b.refresh().unwrap();
    assert_ne!(id_of(&b, "Plan", Some("Archive")), Some(plan.id.clone()));
    assert!(!b.is_pinned(&id_of(&b, "Plan", Some("Archive")).unwrap()));
    // The registry arrives and settles both.
    bring_registry(&da, &db);
    b.refresh().unwrap();
    assert_eq!(id_of(&b, "Plan", Some("Home")), Some(plan.id.clone()));
    assert_eq!(id_of(&b, "Plan", Some("Archive")), Some(other.id));
    assert!(b.is_pinned(&plan.id));
}

#[test]
fn a_note_deleted_elsewhere_doesnt_keep_its_id_on_a_new_note_with_its_name() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    a.create_folder("Work").unwrap();
    a.create_folder("Home").unwrap();
    let (old, _) = a.create_in(Some("Work"), "Plan", "Old\n").unwrap();
    a.set_pinned(&old.id, true).unwrap();
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    a.delete(&old.id).unwrap();
    let (new, _) = a.create_in(Some("Home"), "Plan", "New\n").unwrap();
    // The files land first, then the registry.
    fs::remove_file(db.path().join("Work/Plan.md")).unwrap();
    fs::write(db.path().join("Home/Plan.md"), "New\n").unwrap();
    b.refresh().unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    assert_eq!(id_of(&b, "Plan", Some("Home")), Some(new.id.clone()));
    assert!(!b.is_pinned(&new.id));
    assert!(b.notes().iter().all(|m| m.id != old.id));
}

#[test]
fn a_restore_on_another_mac_keeps_the_id_here_after_a_relaunch() {
    let (da, db, mine) = (TempDir::new(), TempDir::new(), TempDir::new());
    let cache = mine.path().join("cache.json");
    let mut a = Store::open(da.path()).unwrap();
    let y = a.create("Y", "Y\n").unwrap().id;
    mirror(da.path(), db.path());
    let mut b = Store::open_remembering(db.path(), Some(cache.clone())).unwrap();
    a.delete(&y).unwrap();
    fs::remove_file(db.path().join("Y.md")).unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    drop(b);
    let mut b = Store::open_remembering(db.path(), Some(cache)).unwrap();
    // A restores Y. Its registry reaches B, and B saves, before Y.md does.
    let key = a.trashed().unwrap()[0].key.clone();
    a.restore(&key).unwrap();
    bring_registry(&da, &db);
    b.create("Other", "").unwrap();
    fs::write(db.path().join("Y.md"), "Y\n").unwrap();
    b.refresh().unwrap();
    assert_eq!(id_of(&b, "Y", None), Some(y.clone()));
    assert_eq!(
        registry_on_disk_now(&db).notes.get(&y).map(String::as_str),
        Some("Y.md")
    );
}

#[test]
fn a_moved_note_keeps_its_pin_when_its_files_arrive_over_two_looks() {
    for _ in 0..12 {
        let (da, db) = (TempDir::new(), TempDir::new());
        let mut a = Store::open(da.path()).unwrap();
        for f in ["Work", "Home", "Archive"] {
            a.create_folder(f).unwrap();
        }
        let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
        a.set_pinned(&plan.id, true).unwrap();
        mirror(da.path(), db.path());
        let mut b = Store::open(db.path()).unwrap();
        a.move_to(&plan.id, Some("Home")).unwrap();
        let (other, _) = a.create_in(Some("Archive"), "Plan", "Other\n").unwrap();
        // Work/Plan.md goes and Archive/Plan.md comes in one look, Home/Plan.md in the next,
        // then the registry.
        fs::remove_file(db.path().join("Work/Plan.md")).unwrap();
        fs::write(db.path().join("Archive/Plan.md"), "Other\n").unwrap();
        b.refresh().unwrap();
        fs::write(db.path().join("Home/Plan.md"), "Plan\n").unwrap();
        b.refresh().unwrap();
        bring_registry(&da, &db);
        b.refresh().unwrap();
        b.create("B's", "").unwrap();
        bring_registry(&db, &da);
        a.refresh().unwrap();
        for s in [&a, &b] {
            assert_eq!(id_of(s, "Plan", Some("Home")), Some(plan.id.clone()));
            assert_eq!(id_of(s, "Plan", Some("Archive")), Some(other.id.clone()));
            assert!(s.is_pinned(&plan.id) && !s.is_pinned(&other.id));
        }
    }
}

#[test]
fn a_mac_whose_registry_icloud_replaced_writes_its_change_back() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    // A pins X while B saves, and iCloud keeps B's file on both.
    a.set_pinned(&x, true).unwrap();
    b.create("Other", "").unwrap();
    bring_registry(&db, &da);
    a.refresh().unwrap();
    assert!(
        registry_on_disk_now(&da).pinned.contains(&x),
        "A writes its pin back"
    );
    bring_registry(&da, &db);
    b.refresh().unwrap();
    assert!(a.is_pinned(&x) && b.is_pinned(&x));
}

#[test]
fn a_note_deleted_on_one_mac_and_edited_after_on_the_other_keeps_one_id() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    a.delete(&x).unwrap();
    // B edits X after the delete (its clock a little later); iCloud keeps the edit, and
    // brings A's registry.
    fs::write(db.path().join("X.md"), "X\n\nedited\n").unwrap();
    fs::File::options()
        .write(true)
        .open(db.path().join("X.md"))
        .unwrap()
        .set_modified(SystemTime::now() + std::time::Duration::from_secs(10))
        .unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    assert_eq!(id_of(&b, "X", None), Some(x.clone()));
    assert!(
        registry_on_disk_now(&db).notes.contains_key(&x),
        "kept, as a restore"
    );
    // The edited file reaches A with B's registry: A takes the same id.
    fs::write(da.path().join("X.md"), "X\n\nedited\n").unwrap();
    bring_registry(&db, &da);
    a.refresh().unwrap();
    assert_eq!(id_of(&a, "X", None), Some(x));
}

#[test]
fn a_move_beats_a_guess_even_when_the_note_was_stamped_ahead() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    for f in ["Work", "Home", "Archive"] {
        a.create_folder(f).unwrap();
    }
    let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    drop(a);
    // A Mac with its clock an hour ahead stamped the note.
    let mut reg = registry_on_disk_now(&da);
    reg.stamps
        .notes
        .insert(plan.id.clone(), now_ms() + 60 * 60 * 1000);
    fs::write(registry_file(da.path()), serde_json::to_vec(&reg).unwrap()).unwrap();
    mirror(da.path(), db.path());
    let mut a = Store::open(da.path()).unwrap();
    let mut b = Store::open(db.path()).unwrap();
    a.move_to(&plan.id, Some("Home")).unwrap();
    let (other, _) = a.create_in(Some("Archive"), "Plan", "Other\n").unwrap();
    fs::remove_file(db.path().join("Work/Plan.md")).unwrap();
    fs::write(db.path().join("Archive/Plan.md"), "Other\n").unwrap();
    b.refresh().unwrap();
    b.create("B's", "").unwrap();
    fs::write(db.path().join("Home/Plan.md"), "Plan\n").unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    bring_registry(&db, &da);
    a.refresh().unwrap();
    for s in [&a, &b] {
        assert_eq!(id_of(s, "Plan", Some("Home")), Some(plan.id.clone()));
        assert_eq!(id_of(s, "Plan", Some("Archive")), Some(other.id.clone()));
    }
}

#[test]
fn this_macs_copy_of_another_folder_once_at_the_same_path_is_ignored() {
    let (dir, mine) = (TempDir::new(), TempDir::new());
    let cache = mine.path().join("cache.json");
    let root = dir.path().join("notes");
    let old = Store::open_remembering(&root, Some(cache.clone()))
        .unwrap()
        .create("Plan", "Old\n")
        .unwrap()
        .id;
    fs::remove_dir_all(&root).unwrap();
    // A different notes folder now at that path.
    let new = Store::open(&root)
        .unwrap()
        .create("Plan", "New\n")
        .unwrap()
        .id;
    let s = Store::open_remembering(&root, Some(cache)).unwrap();
    assert_eq!(id_of(&s, "Plan", None), Some(new));
    assert!(s.meta(&old).is_err());
}

#[test]
fn this_macs_copy_is_used_when_the_registry_is_missing_or_from_an_older_mindmirror() {
    let (dir, mine) = (TempDir::new(), TempDir::new());
    let cache = mine.path().join("cache.json");
    let reg = registry_file(dir.path());
    let mut s = Store::open_remembering(dir.path(), Some(cache.clone())).unwrap();
    let x = s.create("X", "X\n").unwrap().id;
    s.set_pinned(&x, true).unwrap();
    let gone = s.create("Gone", "Gone\n").unwrap().id;
    let older = fs::read(&reg).unwrap();
    s.delete(&gone).unwrap();
    drop(s);
    // notes.json lost: ids and pins come back from this Mac's copy.
    fs::remove_file(&reg).unwrap();
    let s = Store::open_remembering(dir.path(), Some(cache.clone())).unwrap();
    assert_eq!(id_of(&s, "X", None), Some(x.clone()));
    assert!(s.is_pinned(&x));
    drop(s);
    // A Mac on an older mindmirror writes notes.json with no folder id or stamps (and an
    // old entry for the deleted note): this Mac's copy still counts.
    let mut old: Registry = serde_json::from_slice(&older).unwrap();
    old.folder = None;
    old.stamps = Stamps::default();
    fs::write(&reg, serde_json::to_vec(&old).unwrap()).unwrap();
    let mut s = Store::open_remembering(dir.path(), Some(cache)).unwrap();
    s.create("Other", "").unwrap();
    assert!(!registry_on_disk_now(&dir).notes.contains_key(&gone));
    assert_eq!(id_of(&s, "X", None), Some(x.clone()));
    assert!(s.is_pinned(&x));
}

#[test]
fn a_finder_move_on_one_mac_settles_and_saving_stops() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    a.create_folder("Work").unwrap();
    a.create_folder("Home").unwrap();
    let (plan, _) = a.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    fs::rename(
        db.path().join("Work/Plan.md"),
        db.path().join("Home/Plan.md"),
    )
    .unwrap();
    b.refresh().unwrap();
    // B's registry reaches A before the files do.
    let mut last = Vec::new();
    for round in 0..6 {
        bring_registry(&db, &da);
        a.refresh().unwrap();
        if round == 2 {
            fs::rename(
                da.path().join("Work/Plan.md"),
                da.path().join("Home/Plan.md"),
            )
            .unwrap();
        }
        bring_registry(&da, &db);
        b.refresh().unwrap();
        let now = fs::read(registry_file(db.path())).unwrap();
        if round >= 4 {
            assert_eq!(now, last, "no more saves by round {round}");
        }
        last = now;
    }
    assert_eq!(id_of(&a, "Plan", Some("Home")), Some(plan.id.clone()));
    assert_eq!(id_of(&b, "Plan", Some("Home")), Some(plan.id));
}

#[test]
fn a_clock_days_behind_doesnt_make_saving_go_on() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    drop(a);
    // Another Mac, its clock three days ahead of this one's, stamped X.
    let reg = registry_file(dir.path());
    let mut r = registry_on_disk_now(&dir);
    r.stamps.notes.insert(x, now_ms() + 3 * 24 * 60 * 60 * 1000);
    fs::write(&reg, serde_json::to_vec(&r).unwrap()).unwrap();
    let theirs = fs::read(&reg).unwrap();
    // This Mac reads those stamps as a day ahead, but that's no reason to write the file
    // back (the other Mac would write its own back, and so on).
    let mut a = Store::open(dir.path()).unwrap();
    a.refresh().unwrap();
    a.refresh().unwrap();
    assert_eq!(fs::read(&reg).unwrap(), theirs);
}

#[test]
fn delete_versus_edit_keeps_one_id_with_the_deleting_mac_ahead() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    mirror(da.path(), db.path());
    let mut b = Store::open(db.path()).unwrap();
    a.delete(&x).unwrap();
    // A's clock is an hour ahead.
    let reg = registry_file(da.path());
    let mut r = registry_on_disk_now(&da);
    r.stamps.gone.insert(x.clone(), now_ms() + 60 * 60 * 1000);
    fs::write(&reg, serde_json::to_vec(&r).unwrap()).unwrap();
    // B's edit is kept by iCloud; A's registry reaches B, and the file reaches A.
    fs::write(db.path().join("X.md"), "X\n\nedited\n").unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    fs::write(da.path().join("X.md"), "X\n\nedited\n").unwrap();
    bring_registry(&db, &da);
    a.refresh().unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    assert_eq!(id_of(&a, "X", None), Some(x.clone()));
    assert_eq!(id_of(&b, "X", None), Some(x));
}

#[test]
fn a_copy_that_nothing_proves_is_this_folders_only_guesses() {
    let (dir, mine, other) = (TempDir::new(), TempDir::new(), TempDir::new());
    let cache = mine.path().join("cache.json");
    let root = dir.path().join("notes");
    // The real folder, made on another Mac, has an Untitled; later, this Mac once had another
    // folder here, with a newer pinned Untitled.
    let real = Store::open(other.path())
        .unwrap()
        .create("Untitled", "Real\n")
        .unwrap()
        .id;
    let old = {
        let mut s = Store::open_remembering(&root, Some(cache.clone())).unwrap();
        let x = s.create("Untitled", "Old\n").unwrap().id;
        s.set_pinned(&x, true).unwrap();
        x
    };
    // The real folder arrives here without its notes.json yet.
    fs::remove_dir_all(&root).unwrap();
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Untitled.md"), "Real\n").unwrap();
    let mut s = Store::open_remembering(&root, Some(cache)).unwrap();
    // Then its notes.json arrives: its entry wins over the guess, pin and all.
    fs::copy(registry_file(other.path()), registry_file(&root)).unwrap();
    s.refresh().unwrap();
    assert_eq!(id_of(&s, "Untitled", None), Some(real.clone()));
    assert!(!s.is_pinned(&real) && !s.is_pinned(&old));
    let on_disk: Registry =
        serde_json::from_slice(&fs::read(registry_file(&root)).unwrap()).unwrap();
    assert!(!on_disk.notes.contains_key(&old));
}

#[test]
fn a_mac_days_behind_that_changes_something_doesnt_keep_saving() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    let y = a.create("Y", "Y\n").unwrap().id;
    drop(a);
    // Another Mac, three days ahead of this one, stamped Y.
    let reg = registry_file(dir.path());
    let ahead = now_ms() + 3 * 24 * 60 * 60 * 1000;
    let mut r = registry_on_disk_now(&dir);
    r.stamps.notes.insert(y.clone(), ahead);
    fs::write(&reg, serde_json::to_vec(&r).unwrap()).unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    b.set_pinned(&x, true).unwrap();
    // Y's stamp is written back as it was, so the other Mac has nothing to correct.
    assert_eq!(
        registry_on_disk_now(&dir).stamps.notes.get(&y),
        Some(&ahead)
    );
    let once = fs::read(&reg).unwrap();
    for _ in 0..3 {
        b.refresh().unwrap();
    }
    assert_eq!(fs::read(&reg).unwrap(), once);
}

/// Rewrites one stamp in the registry file, as a Mac whose clock was off would have.
fn stamp_on_disk(dir: &TempDir, edit: impl FnOnce(&mut Stamps)) {
    let mut r = registry_on_disk_now(dir);
    edit(&mut r.stamps);
    fs::write(registry_file(dir.path()), serde_json::to_vec(&r).unwrap()).unwrap();
}

#[test]
fn an_unpin_after_a_clock_was_weeks_ahead_still_wins() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let mut a = Store::open(da.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    a.set_pinned(&x, true).unwrap();
    drop(a);
    // A pinned X while its clock was 30 days ahead; then its clock was fixed.
    let ahead = now_ms() + 30 * 24 * 60 * 60 * 1000;
    stamp_on_disk(&da, |s| {
        s.pins.insert(x.clone(), ahead);
    });
    mirror(da.path(), db.path());
    let mut a = Store::open(da.path()).unwrap();
    let mut b = Store::open(db.path()).unwrap();
    a.set_pinned(&x, false).unwrap();
    bring_registry(&da, &db);
    b.refresh().unwrap();
    b.create("B's", "").unwrap();
    bring_registry(&db, &da);
    a.refresh().unwrap();
    assert!(!a.is_pinned(&x) && !b.is_pinned(&x));
}

#[test]
fn a_restore_after_a_clock_was_weeks_ahead_keeps_the_id() {
    let dir = TempDir::new();
    let mut a = Store::open(dir.path()).unwrap();
    let x = a.create("X", "X\n").unwrap().id;
    a.delete(&x).unwrap();
    drop(a);
    // A deleted X while its clock was 30 days ahead; then its clock was fixed.
    let ahead = now_ms() + 30 * 24 * 60 * 60 * 1000;
    stamp_on_disk(&dir, |s| {
        s.gone.insert(x.clone(), ahead);
    });
    let mut a = Store::open(dir.path()).unwrap();
    let key = a.trashed().unwrap()[0].key.clone();
    a.restore(&key).unwrap();
    a.refresh().unwrap();
    assert_eq!(id_of(&a, "X", None), Some(x.clone()));
    let on_disk = registry_on_disk_now(&dir);
    assert!(on_disk.notes.contains_key(&x) && !on_disk.stamps.gone.contains_key(&x));
    let again = Store::open(dir.path()).unwrap();
    assert_eq!(id_of(&again, "X", None), Some(x));
}
