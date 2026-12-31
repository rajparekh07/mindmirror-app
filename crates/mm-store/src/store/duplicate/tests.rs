use super::*;
use crate::testutil::{TempDir, save};

#[test]
fn duplicating_copies_the_text_and_the_assets_and_leaves_the_note_alone() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Trip", "Trip\n").unwrap();
    let img = store.add_asset(&a.id, "sea.png", b"png bytes").unwrap();
    let text = format!("Trip\n\n{}\n", img.image_markdown());
    store.overwrite(&a.id, &text).unwrap();
    store.set_pinned(&a.id, true).unwrap();
    let copy = store.duplicate(&a.id).unwrap();
    assert_eq!(copy.title, "Trip 2");
    assert!(!copy.pinned, "the copy isn't pinned");
    assert_ne!(copy.id, a.id);
    assert_eq!(store.read(&a.id).unwrap(), text, "the note isn't touched");
    let copied = store.read(&copy.id).unwrap();
    assert!(copied.contains("Trip%202.assets/sea.png"), "{copied}");
    assert_eq!(
        fs::read(dir.path().join("Trip 2.assets").join("sea.png")).unwrap(),
        b"png bytes"
    );
    assert!(dir.path().join("Trip.assets").join("sea.png").is_file());
    // A second copy steps round the first.
    assert_eq!(store.duplicate(&a.id).unwrap().title, "Trip 3");
    assert_eq!(store.list().unwrap().len(), 3);
}

#[test]
fn duplicating_a_note_without_assets_copies_its_text() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store
        .create("Groceries", "Groceries\n\n- [ ] milk\n")
        .unwrap();
    let copy = store.duplicate(&a.id).unwrap();
    assert_eq!(store.read(&copy.id).unwrap(), "Groceries\n\n- [ ] milk\n");
    assert!(!dir.path().join("Groceries 2.assets").exists());
}

#[test]
fn duplicating_a_missing_note_fails_and_makes_nothing() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Gone", "Gone\n").unwrap();
    fs::remove_file(dir.path().join("Gone.md")).unwrap();
    assert!(store.duplicate(&a.id).is_err());
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    assert!(names.is_empty(), "{names:?}");
}

#[test]
fn a_copy_whose_assets_cant_be_copied_is_taken_back_out() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Trip", "Trip\n").unwrap();
    store.add_asset(&a.id, "sea.png", b"png").unwrap();
    store.fail_asset_copy = true;
    assert!(store.duplicate(&a.id).is_err());
    assert!(!dir.path().join("Trip 2.md").exists());
    assert!(!dir.path().join("Trip 2.assets").exists());
    assert_eq!(store.list().unwrap().len(), 1);
    drop(store);
    // Nothing of the copy is left in the registry either.
    assert_eq!(Store::open(dir.path()).unwrap().list().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn a_symlinked_assets_folder_is_not_followed() {
    let dir = TempDir::new();
    let outside = TempDir::new();
    fs::create_dir_all(outside.path().join("sub")).unwrap();
    fs::write(outside.path().join("secret.txt"), "secret").unwrap();
    fs::write(outside.path().join("sub").join("deep.txt"), "deep").unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Trip", "Trip\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("Trip.assets")).unwrap();
    let copy = store.duplicate(&a.id).unwrap();
    assert_eq!(copy.title, "Trip 2");
    assert!(
        !dir.path().join("Trip 2.assets").exists(),
        "nothing copied from outside"
    );
    assert!(
        outside.path().join("secret.txt").is_file(),
        "the outside folder is untouched"
    );
}

#[test]
fn a_duplicate_can_copy_its_assets_while_the_store_is_used() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let trip = store.create("Trip", "Trip\n").unwrap();
    let asset = store.add_asset(&trip.id, "sea.png", b"png").unwrap();
    save(
        &store,
        &trip.id,
        &format!("Trip\n\n![sea]({})\n", asset.link),
    );
    let plan = store.plan_duplicate(&trip.id).unwrap();
    let copy = plan.assets().unwrap().clone();
    // The copy runs on another thread while the store goes on.
    let worker = std::thread::spawn(move || copy.run());
    store.create("Other", "Other\n").unwrap();
    let copied = worker.join().unwrap();
    let meta = store.finish_duplicate(plan, copied).unwrap();
    assert_eq!(meta.title, "Trip 2");
    assert_eq!(
        store.read(&meta.id).unwrap(),
        "Trip\n\n![sea](Trip%202.assets/sea.png)\n"
    );
    assert_eq!(
        fs::read(dir.path().join("Trip 2.assets").join("sea.png")).unwrap(),
        b"png"
    );
    assert!(
        fs::read_dir(dir.path().join(META_DIR).join(COPYING_DIR))
            .unwrap()
            .next()
            .is_none(),
        "nothing left in staging"
    );
}

#[test]
fn a_stopped_asset_copy_copies_nothing_more_and_is_taken_back() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let trip = store.create("Trip", "Trip\n").unwrap();
    for i in 0..20 {
        store
            .add_asset(&trip.id, &format!("{i}.png"), b"png")
            .unwrap();
    }
    let plan = store.plan_duplicate(&trip.id).unwrap();
    let copy = plan.assets().unwrap().clone();
    plan.stop();
    assert!(copy.is_stopped(), "a clone shares the stop");
    let copied = copy.run();
    let err = copied.as_ref().unwrap_err();
    assert!(matches!(err, Error::Io(e) if e.kind() == std::io::ErrorKind::Interrupted));
    let staged = dir.path().join(META_DIR).join(COPYING_DIR);
    fn files_in(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                files_in(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    let mut files = Vec::new();
    files_in(&staged, &mut files);
    assert!(files.is_empty(), "no file copied after the stop: {files:?}");
    assert!(store.finish_duplicate(plan, copied).is_err());
    assert_eq!(store.list().unwrap().len(), 1, "no copy made");
    assert!(!dir.path().join("Trip 2.assets").exists());
}

#[test]
fn nothing_is_made_until_the_assets_are_copied() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let trip = store.create("Trip", "Trip\n").unwrap();
    store.add_asset(&trip.id, "sea.png", b"png").unwrap();
    let plan = store.plan_duplicate(&trip.id).unwrap();
    assert_eq!(store.list().unwrap().len(), 1, "the plan writes nothing");
    plan.assets().unwrap().run().unwrap();
    // A failed copy takes the staging folder with it and makes no note.
    let failed = Err(std::io::Error::other("disk full").into());
    assert!(store.finish_duplicate(plan, failed).is_err());
    assert_eq!(store.list().unwrap().len(), 1);
    assert!(!dir.path().join("Trip 2.assets").exists());
    assert!(
        fs::read_dir(dir.path().join(META_DIR).join(COPYING_DIR))
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn a_plan_from_another_notes_folder_is_refused() {
    let a = TempDir::new();
    let b = TempDir::new();
    let mut sa = Store::open(a.path()).unwrap();
    let trip = sa.create("Trip", "Trip\n").unwrap();
    sa.add_asset(&trip.id, "sea.png", b"png").unwrap();
    let plan = sa.plan_duplicate(&trip.id).unwrap();
    let copied = plan.assets().unwrap().run();
    let mut sb = Store::open(b.path()).unwrap();
    assert!(sb.finish_duplicate(plan, copied).is_err());
    assert!(sb.list().unwrap().is_empty(), "no note in B");
    assert!(!b.path().join("Trip.assets").exists());
    assert!(
        fs::read_dir(a.path().join(META_DIR).join(COPYING_DIR))
            .unwrap()
            .next()
            .is_none(),
        "A's staging is cleaned up"
    );
}

/// Plans and copies a duplicate's assets in `store`, and stops there. Returns the staged folder.
fn half_made(store: &mut Store) -> PathBuf {
    let trip = store.create("Trip", "Trip\n").unwrap();
    store.add_asset(&trip.id, "sea.png", b"png").unwrap();
    let plan = store.plan_duplicate(&trip.id).unwrap();
    let copy = plan.assets().unwrap();
    copy.run().unwrap();
    copy.to.clone()
}

/// Renames the staged folder `dir` as if it had been made two days ago.
fn two_days_older(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap().to_str().unwrap();
    let parts: Vec<&str> = name.rsplitn(3, '-').collect();
    let at = parts[1].parse::<u64>().unwrap() - 2 * STALE_AFTER_MS;
    let old = dir.with_file_name(format!("{}-{at}-{}", parts[2], parts[0]));
    fs::rename(dir, &old).unwrap();
    old
}

#[test]
fn a_copy_left_half_made_by_a_crash_is_cleared_once_its_old() {
    let dir = TempDir::new();
    let cache = TempDir::new();
    let open = || Store::open_remembering(dir.path(), Some(cache.path().join("a.json"))).unwrap();
    let mut store = open();
    let staged = half_made(&mut store);
    drop(store); // quit before finishing
    let store = open();
    assert!(
        staged.exists(),
        "it may still be being made: too new to say"
    );
    drop(store);
    let staged = two_days_older(&staged);
    let mut store = open();
    assert!(!staged.exists());
    assert_eq!(store.list().unwrap().len(), 1, "no half-made copy");
    assert!(dir.path().join("Trip.assets").join("sea.png").is_file());
}

#[test]
fn opening_the_folder_leaves_another_macs_duplicate_in_progress() {
    let dir = TempDir::new();
    let (a, b) = (TempDir::new(), TempDir::new());
    let open = |own: &TempDir| {
        Store::open_remembering(dir.path(), Some(own.path().join("registry.json"))).unwrap()
    };
    let mut on_a = open(&a);
    let trip = on_a.create("Trip", "Trip\n").unwrap();
    let asset = on_a.add_asset(&trip.id, "sea.png", b"png").unwrap();
    save(
        &on_a,
        &trip.id,
        &format!("Trip\n\n![sea]({})\n", asset.link),
    );
    let plan = on_a.plan_duplicate(&trip.id).unwrap();
    let copied = plan.assets().unwrap().run();
    // Another Mac opens the shared folder before this one has finished.
    open(&b);
    let copy = on_a.finish_duplicate(plan, copied).unwrap();
    assert_eq!(copy.title, "Trip 2");
    assert_eq!(
        fs::read(dir.path().join("Trip 2.assets").join("sea.png")).unwrap(),
        b"png"
    );
}

#[test]
fn another_macs_half_made_copy_stays_however_old() {
    let dir = TempDir::new();
    let (a, b) = (TempDir::new(), TempDir::new());
    let open = |own: &TempDir| {
        Store::open_remembering(dir.path(), Some(own.path().join("registry.json"))).unwrap()
    };
    let mut on_a = open(&a);
    let staged = two_days_older(&half_made(&mut on_a));
    // One from an older mindmirror, which didn't say whose it was.
    let unknown = staged.with_file_name("0123456789abcdef-1700000000000-0");
    fs::create_dir(&unknown).unwrap();
    open(&b);
    assert!(staged.join("sea.png").is_file(), "A's own to clear");
    open(&a);
    assert!(!staged.exists());
    assert!(unknown.exists(), "nobody's to clear");
}

#[test]
fn a_failed_duplicate_leaves_an_assets_folder_it_didnt_make() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    let a = store.create("Trip", "Trip\n").unwrap();
    store.add_asset(&a.id, "sea.png", b"png").unwrap();
    store.race_assets = true;
    assert!(store.duplicate(&a.id).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("Trip 2.assets").join("theirs.txt")).unwrap(),
        "not ours"
    );
    assert!(!dir.path().join("Trip 2.md").exists());
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn a_duplicate_stays_in_the_notes_folder() {
    let dir = TempDir::new();
    let mut store = Store::open(dir.path()).unwrap();
    store.create_folder("Work").unwrap();
    let (a, _) = store.create_in(Some("Work"), "Plan", "Plan\n").unwrap();
    let copy = store.duplicate(&a.id).unwrap();
    assert_eq!(copy.folder.as_deref(), Some("Work"));
    assert!(dir.path().join("Work").join("Plan 2.md").is_file());
}
