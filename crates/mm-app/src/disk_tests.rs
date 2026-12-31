//! The window on a real notes folder: loading, saving only what was edited, keeping what the
//! editor can't show, new notes, renames, outside edits and search. Each test gets its own
//! temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rune::TextEdit;

use super::*;
use crate::ask::Asks;
use crate::test_support::{self, app_window};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "mm-app-test-{}-{}",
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

    /// The `.md` files in the folder, sorted.
    fn notes(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .collect();
        out.sort();
        out
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A window whose notes folder is `root`, not opened yet.
fn on_folder(root: PathBuf) -> State {
    State {
        disk: Disk::Closed { root, named: true },
        ..State::default()
    }
}

/// A window on `dir`, opened as the first frame would.
fn window(dir: &TempDir) -> State {
    let mut s = on_folder(dir.path().to_owned());
    assert!(s.open_disk());
    assert!(matches!(s.disk, Disk::Open(_)), "folder opened");
    s
}

/// Opens the note titled `title`.
fn open(s: &mut State, title: &str) {
    let id = s
        .notes
        .iter()
        .find(|n| n.title() == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("no note titled {title}"));
    s.select(id);
}

/// Types `text` into the open note at byte `at` (`usize::MAX`: the end), as a keystroke would.
fn type_at(s: &mut State, at: usize, text: &str) {
    let doc = &mut s.notes.open_mut().editor.doc;
    let at = at.min(doc.text.len());
    doc.set_caret(at);
    doc.insert(text);
}

/// The byte offset just after `needle` in the open note's editor text.
fn after(s: &State, needle: &str) -> usize {
    let t = &s.notes.open().editor.doc.text;
    t.find(needle)
        .map(|i| i + needle.len())
        .unwrap_or_else(|| panic!("{needle:?} not in {t:?}"))
}

/// Passes on the typing as of `secs` after `start`, then lets autosave run a second later.
fn idle(s: &mut State, start: Instant, secs: u64) {
    let now = start + Duration::from_secs(secs);
    s.sync(now);
    s.save(now + Duration::from_secs(1), false);
}

/// Everything the converter can't show, plus text outside the v1 formats.
const TRICKY: &str = "# Trip\n\
\n\
```rust\n\
fn main() {}\n\
```\n\
\n\
3. pack\n\
4. book\n\
\n\
Some **bold **and* italic *text.\n\
\n\
- [ ] top task\n    - [ ] indented task\n\
\n\
| a | b |\n|---|---|\n| 1 | 2 |\n\
\n\
> a quote\n\
Last line without a newline";

#[test]
fn opening_and_closing_never_touches_the_files() {
    let dir = TempDir::new();
    dir.write("Trip.md", TRICKY);
    dir.write("Plain.md", "Plain\n\nJust text.\n");
    dir.write("Odd.md", "*  spaced  *\r\nwindows line ends\r\n");
    let before: Vec<(String, String, std::time::SystemTime)> = dir
        .notes()
        .into_iter()
        .map(|n| {
            let m = fs::metadata(dir.path().join(&n))
                .unwrap()
                .modified()
                .unwrap();
            (n.clone(), dir.read(&n), m)
        })
        .collect();

    let mut s = window(&dir);
    assert_eq!(s.notes.iter().count(), 3);
    let start = Instant::now();
    // Open every note, click around, move the caret, let autosave run, then quit.
    let ids: Vec<NoteId> = s.notes.iter().map(|n| n.id).collect();
    for id in ids {
        s.select(id);
        s.notes.open_mut().editor.doc.set_caret(3);
        idle(&mut s, start, 10);
    }
    s.quit();

    for (name, text, modified) in before {
        assert_eq!(dir.read(&name), text, "{name} is byte for byte the same");
        let m = fs::metadata(dir.path().join(&name))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(m, modified, "{name} wasn't written at all");
    }
    assert_eq!(dir.notes(), ["Odd.md", "Plain.md", "Trip.md"]);
}

#[test]
fn an_edit_taken_back_before_the_save_leaves_the_file_alone() {
    let dir = TempDir::new();
    dir.write("Trip.md", TRICKY);
    let modified = || {
        fs::metadata(dir.path().join("Trip.md"))
            .unwrap()
            .modified()
            .unwrap()
    };
    let before = modified();
    let mut s = window(&dir);
    let start = Instant::now();
    // Typed and undone before autosave asked for the text: the editor was touched, but its
    // Markdown never changed. (An ask's mark in the note does the same.)
    type_at(&mut s, usize::MAX, "x");
    s.sync(start);
    s.notes.open_mut().editor.doc.undo();
    s.sync(start);
    s.save(start + Duration::from_secs(10), false);
    s.quit();
    assert_eq!(dir.read("Trip.md"), TRICKY);
    assert_eq!(modified(), before, "the file wasn't rewritten");
}

#[test]
fn an_edit_elsewhere_keeps_everything_the_editor_cant_show() {
    let dir = TempDir::new();
    dir.write("Trip.md", TRICKY);
    let mut s = window(&dir);
    let start = Instant::now();
    type_at(&mut s, usize::MAX, " (edited)");
    idle(&mut s, start, 1);
    assert_eq!(
        dir.read("Trip.md"),
        TRICKY.replace(
            "Last line without a newline",
            "Last line without a newline (edited)\n"
        ),
        "only the edited line changed"
    );
}

#[test]
fn typing_inside_each_construct_keeps_it() {
    let dir = TempDir::new();
    dir.write("Trip.md", TRICKY);
    let mut s = window(&dir);
    let start = Instant::now();
    // Inside the code block, the list that starts at 3, the edge-space bold, and the indented task.
    let at = after(&s, "fn main() {}");
    type_at(&mut s, at, " // entry");
    let at = after(&s, "pack");
    type_at(&mut s, at, " bags");
    let at = after(&s, "italic");
    type_at(&mut s, at, "s");
    let at = after(&s, "indented task");
    type_at(&mut s, at, " too");
    s.quit();
    let _ = start;

    let text = dir.read("Trip.md");
    assert!(
        text.contains("```rust\nfn main() {} // entry\n```\n"),
        "language tag kept: {text}"
    );
    assert!(
        text.contains("3. pack bags\n4. book\n"),
        "list start kept: {text}"
    );
    assert!(
        text.contains("Some **bold **and* italics *text.\n"),
        "edge spaces kept: {text}"
    );
    assert!(
        text.contains("- [ ] top task\n    - [ ] indented task too\n"),
        "indent kept: {text}"
    );
    assert!(
        text.contains("| a | b |\n|---|---|\n| 1 | 2 |\n"),
        "table kept"
    );
    assert!(text.contains("> a quote\n"));
    // And the file reads back as what the editor showed.
    assert_eq!(
        canonical(&text),
        s.notes.open().editor.to_markdown(),
        "the saved file reads back as the note on screen"
    );
}

#[test]
fn undoing_back_to_the_file_writes_nothing() {
    let dir = TempDir::new();
    dir.write("Note.md", "Note\n\n3. keep my number\n");
    let mut s = window(&dir);
    let start = Instant::now();
    let at = after(&s, "number");
    type_at(&mut s, at, "s");
    s.sync(start);
    s.notes.open_mut().editor.doc.undo();
    idle(&mut s, start, 10);
    s.quit();
    assert_eq!(dir.read("Note.md"), "Note\n\n3. keep my number\n");
}

#[test]
fn a_new_note_gets_a_file_named_for_its_first_line() {
    let dir = TempDir::new();
    let mut s = window(&dir);
    // An empty folder still shows one empty note, with no file until it's typed in.
    assert_eq!(s.notes.iter().count(), 1);
    assert!(dir.notes().is_empty());
    let start = Instant::now();
    s.new_note();
    idle(&mut s, start, 1);
    assert!(
        dir.notes().is_empty(),
        "an untouched new note makes no file"
    );

    type_at(&mut s, 0, "Packing list\npassport");
    idle(&mut s, start, 2);
    assert_eq!(dir.notes(), ["Packing list.md"]);
    assert_eq!(dir.read("Packing list.md"), "Packing list\npassport\n");
    let file = s.notes.open().file.clone().expect("the note has a file");

    // Typing more goes to the same file, by its id.
    type_at(&mut s, usize::MAX, "\ncharger");
    idle(&mut s, start, 3);
    assert_eq!(
        dir.read("Packing list.md"),
        "Packing list\npassport\ncharger\n"
    );
    assert_eq!(s.notes.open().file.as_ref(), Some(&file));
}

#[test]
fn changing_the_first_line_renames_the_file_and_fixes_asset_links_undoably() {
    let dir = TempDir::new();
    dir.write(
        "Plans.md",
        "Plans\n\n![map](Plans.assets/map.png)\n`Plans.assets/in code.png`\n",
    );
    fs::create_dir_all(dir.path().join("Plans.assets")).unwrap();
    dir.write("Plans.assets/map.png", "png");
    let mut s = window(&dir);
    let file = s.notes.open().file.clone().unwrap();
    let start = Instant::now();

    type_at(&mut s, 0, "Trip ");
    idle(&mut s, start, 1);
    assert_eq!(
        dir.notes(),
        ["Plans.md"],
        "a pause in typing doesn't rename"
    );
    assert_eq!(dir.read("Plans.md").lines().next(), Some("Trip Plans"));
    s.leave_note();
    assert_eq!(
        dir.notes(),
        ["Trip Plans.md"],
        "leaving the note renames it to its first line"
    );
    assert!(dir.path().join("Trip Plans.assets/map.png").is_file());
    // The image is a pill, so look at the editor's Markdown.
    let shown = s.notes.open().editor.to_markdown();
    assert!(
        shown.contains("![map](Trip%20Plans.assets/map.png)"),
        "the link follows the folder: {shown}"
    );
    assert!(
        shown.contains("Plans.assets/in code.png") && !shown.contains("Trip Plans.assets/in"),
        "code is left alone: {shown}"
    );
    idle(&mut s, start, 2);
    assert!(
        dir.read("Trip Plans.md")
            .contains("![map](Trip%20Plans.assets/map.png)"),
        "the fixed link is saved"
    );
    assert_eq!(s.notes.open().file.as_ref(), Some(&file), "same note id");

    // The link fix is its own undo step.
    s.notes.open_mut().editor.doc.undo();
    assert!(
        s.notes
            .open()
            .editor
            .to_markdown()
            .contains("![map](Plans.assets/map.png)")
    );
}

#[test]
fn quitting_after_a_title_change_saves_the_fixed_asset_links() {
    let dir = TempDir::new();
    dir.write("Plans.md", "Plans\n\n![map](Plans.assets/map.png)\n");
    fs::create_dir_all(dir.path().join("Plans.assets")).unwrap();
    dir.write("Plans.assets/map.png", "png");
    let mut s = window(&dir);
    type_at(&mut s, 0, "Trip ");
    s.sync(Instant::now());
    s.quit();
    assert_eq!(dir.notes(), ["Trip Plans.md"]);
    let text = dir.read("Trip Plans.md");
    assert!(
        text.contains("![map](Trip%20Plans.assets/map.png)"),
        "the link on disk follows the folder: {text}"
    );
    assert!(dir.path().join("Trip Plans.assets/map.png").is_file());
}

#[test]
fn a_note_that_just_conflicted_is_not_renamed() {
    let dir = TempDir::new();
    dir.write("Plans.md", "Plans\n\n![map](Plans.assets/map.png)\n");
    fs::create_dir_all(dir.path().join("Plans.assets")).unwrap();
    dir.write("Plans.assets/map.png", "png");
    let mut s = window(&dir);
    type_at(&mut s, 0, "Trip ");
    s.sync(Instant::now());
    dir.write(
        "Plans.md",
        "Plans\n\n![map](Plans.assets/map.png)\ntheirs\n",
    );
    s.leave_note();
    s.leave_note();
    assert_eq!(
        dir.read("Plans.md"),
        "Plans\n\n![map](Plans.assets/map.png)\ntheirs\n",
        "the outside version stays where it was"
    );
    assert!(dir.path().join("Plans.assets/map.png").is_file());
    let copy = dir.read("Plans (conflicted copy).md");
    assert!(copy.starts_with("Trip Plans"), "{copy}");
    assert!(copy.contains("](Plans.assets/map.png)"), "{copy}");
    assert!(
        !dir.notes().iter().any(|n| n == "Trip Plans.md"),
        "{:?}",
        dir.notes()
    );
}

#[test]
fn a_file_named_otherwise_is_never_renamed() {
    let dir = TempDir::new();
    dir.write("2026-12-22.md", "Standup\n\nNotes.\n");
    let mut s = window(&dir);
    let start = Instant::now();
    type_at(&mut s, 0, "Daily ");
    idle(&mut s, start, 1);
    assert_eq!(dir.notes(), ["2026-12-22.md"]);
    assert_eq!(dir.read("2026-12-22.md"), "Daily Standup\n\nNotes.\n");
}

#[test]
fn notes_are_tracked_by_id_not_by_title() {
    let dir = TempDir::new();
    dir.write("A.md", "A\n");
    dir.write("B.md", "B\n");
    let mut s = window(&dir);
    let start = Instant::now();
    open(&mut s, "A");
    // Give note A note B's title: its file is renamed "B 2", and B is untouched.
    type_at(&mut s, 0, "B");
    s.notes.open_mut().editor.doc.set_selection(1, 2);
    s.notes.open_mut().editor.doc.insert("");
    idle(&mut s, start, 1);
    s.leave_note();
    assert_eq!(dir.read("B.md"), "B\n");
    assert_eq!(dir.read("B 2.md"), "B\n");
    assert_eq!(dir.notes(), ["B 2.md", "B.md"]);
    // More typing still goes to the right file.
    type_at(&mut s, usize::MAX, "\nfrom A");
    idle(&mut s, start, 2);
    assert_eq!(dir.read("B.md"), "B\n");
    assert_eq!(dir.read("B 2.md"), "B\nfrom A\n");
}

#[test]
fn an_outside_edit_is_kept_and_the_typing_goes_to_a_conflicted_copy() {
    let dir = TempDir::new();
    dir.write("Shared.md", "Shared\n\nfirst\n");
    let mut s = window(&dir);
    let start = Instant::now();
    type_at(&mut s, usize::MAX, "\nmine");
    s.sync(start);
    dir.write("Shared.md", "Shared\n\nfirst\ntheirs\n");
    idle(&mut s, start, 1);

    assert_eq!(dir.read("Shared.md"), "Shared\n\nfirst\ntheirs\n");
    assert_eq!(
        dir.read("Shared (conflicted copy).md"),
        "Shared\n\nfirst\nmine\n"
    );
    // The copy opens, so the typing stays in view; the original shows the outside edit.
    assert!(s.notes.open().markdown().contains("mine"));
    let original = s
        .notes
        .iter()
        .find(|n| n.markdown().contains("theirs"))
        .expect("the original reloaded");
    assert!(!original.markdown().contains("mine"));
    assert!(
        s.status
            .as_ref()
            .is_some_and(|st| st.text.contains("conflicted copy")),
        "the sidebar says where the typing went"
    );
}

#[test]
fn a_note_changed_outside_reloads_when_opened() {
    let dir = TempDir::new();
    dir.write("A.md", "A\n");
    dir.write("B.md", "B\n");
    let mut s = window(&dir);
    open(&mut s, "A");
    dir.write("B.md", "B\nadded elsewhere\n");
    open(&mut s, "B");
    assert_eq!(s.notes.open().markdown(), "B\nadded elsewhere\n");
    s.quit();
    assert_eq!(dir.read("B.md"), "B\nadded elsewhere\n");
}

#[test]
fn a_file_that_isnt_text_is_left_out_and_untouched() {
    let dir = TempDir::new();
    fs::write(dir.path().join("Binary.md"), [0xff, 0xfe, 0x00, 0x41]).unwrap();
    dir.write("Fine.md", "Fine\n");
    let mut s = window(&dir);
    assert_eq!(s.notes.iter().count(), 1);
    assert!(s.status.is_some(), "the sidebar says a note was left out");
    s.quit();
    assert_eq!(
        fs::read(dir.path().join("Binary.md")).unwrap(),
        [0xff, 0xfe, 0x00, 0x41]
    );
}

#[test]
fn a_folder_that_cant_be_opened_keeps_notes_in_memory_and_says_so() {
    let dir = TempDir::new();
    dir.write("not a folder", "x");
    let mut s = on_folder(dir.path().join("not a folder"));
    s.open_disk();
    assert!(matches!(s.disk, Disk::Off));
    assert!(
        s.status
            .as_ref()
            .is_some_and(|st| st.text.contains("aren't being saved"))
    );
}

#[test]
fn search_finds_notes_by_title_and_text() {
    let dir = TempDir::new();
    dir.write("Groceries.md", "Groceries\n\n- oat milk\n");
    dir.write("Reading list.md", "Reading list\n\n- A Pattern Language\n");
    dir.write("Ideas.md", "Ideas\n\nA list of ideas.\n");
    let mut s = window(&dir);
    let titles = |s: &State| {
        let shown = s.shown();
        let mut t: Vec<String> = s
            .notes
            .iter()
            .filter(|n| shown.as_ref().is_none_or(|x| x.contains(&n.id)))
            .map(|n| n.title())
            .collect();
        t.sort();
        t
    };
    assert_eq!(titles(&s).len(), 3, "an empty search shows every note");
    s.query = TextEdit::new("list");
    assert_eq!(titles(&s), ["Ideas", "Reading list"]);
    s.query = TextEdit::new("oat");
    assert_eq!(titles(&s), ["Groceries"]);
    // Typing is found once it's saved.
    open(&mut s, "Ideas");
    type_at(&mut s, usize::MAX, "\noatcakes");
    idle(&mut s, Instant::now(), 0);
    assert_eq!(titles(&s), ["Groceries", "Ideas"]);
    s.query = TextEdit::new("nothing like this");
    assert!(titles(&s).is_empty());
}

#[test]
fn scenes_and_tests_never_touch_disk() {
    let mut s = State::default();
    assert!(!s.open_disk());
    type_at(&mut s, 0, "Hello");
    s.quit();
    assert!(matches!(s.disk, Disk::Off));
}

#[test]
fn a_note_deleted_outside_while_typing_keeps_the_typing_in_a_copy() {
    let dir = TempDir::new();
    dir.write("Gone.md", "Gone\n");
    dir.write("Other.md", "Other\n");
    let mut s = window(&dir);
    let start = Instant::now();
    open(&mut s, "Gone");
    type_at(&mut s, usize::MAX, "\ntyped");
    s.sync(start);
    fs::remove_file(dir.path().join("Gone.md")).unwrap();
    idle(&mut s, start, 1);
    assert_eq!(dir.read("Gone (conflicted copy).md"), "Gone\ntyped\n");
    assert!(!dir.path().join("Gone.md").exists(), "never recreated");
    assert_eq!(s.notes.iter().count(), 2, "the gone note left the list");
    assert!(s.notes.open().markdown().contains("typed"));
    assert_eq!(dir.read("Other.md"), "Other\n");
    let said = &s.status.as_ref().expect("a message").text;
    assert!(said.contains("“Gone” was moved or deleted"), "{said}");
}

#[test]
fn a_failed_save_says_so_and_tries_again() {
    let dir = TempDir::new();
    dir.write("Note.md", "Note\n");
    let mut s = window(&dir);
    let start = Instant::now();
    type_at(&mut s, usize::MAX, "\nmore");
    s.sync(start);
    // Something that can't be read or written where the note was.
    fs::remove_file(dir.path().join("Note.md")).unwrap();
    fs::create_dir(dir.path().join("Note.md")).unwrap();
    idle(&mut s, start, 1);
    assert!(
        s.status
            .as_ref()
            .is_some_and(|st| st.text.contains("will try again")),
        "the sidebar says the save failed"
    );
    // Once the file is back, the retry saves the typing and the message goes.
    fs::remove_dir(dir.path().join("Note.md")).unwrap();
    dir.write("Note.md", "Note\n");
    let later = start + Duration::from_secs(120);
    s.save(later, false);
    assert_eq!(dir.read("Note.md"), "Note\nmore\n");
    assert!(s.status.is_none());
}

#[test]
fn a_refused_hand_off_is_tried_again_without_another_keystroke() {
    let dir = TempDir::new();
    dir.write("Note.md", "Note\n");
    let mut s = window(&dir);
    let start = Instant::now();
    type_at(&mut s, usize::MAX, "\nmore");
    s.sync(start);
    let Disk::Open(lib) = &mut s.disk else {
        unreachable!()
    };
    lib.refuse_hand_offs = true;
    idle(&mut s, start, 1);
    assert_eq!(dir.read("Note.md"), "Note\n", "nothing written yet");
    let said = &s.status.as_ref().expect("a message").text;
    assert!(said.contains("will try again"), "{said}");
    let Disk::Open(lib) = &mut s.disk else {
        unreachable!()
    };
    let retry = lib.next_due().expect("a retry is scheduled");
    // Still refused: the next retry waits longer, and nothing new is said.
    s.status = None;
    s.save(retry, false);
    assert!(s.status.is_none(), "said once per run of failures");
    let Disk::Open(lib) = &mut s.disk else {
        unreachable!()
    };
    let later = lib.next_due().expect("another retry");
    assert!(later >= retry + Duration::from_secs(4), "the wait doubles");
    let retry = later;
    lib.refuse_hand_offs = false;
    // No typing since: the retry alone hands the text over and saves it.
    s.save(retry, false);
    let Disk::Open(lib) = &mut s.disk else {
        unreachable!()
    };
    if let Some(due) = lib.next_due() {
        s.save(due + Duration::from_secs(1), false);
    }
    assert_eq!(dir.read("Note.md"), "Note\nmore\n");
}

#[test]
fn a_new_note_whose_file_couldnt_be_made_is_tried_again_without_typing() {
    let dir = TempDir::new();
    let mut s = window(&dir);
    let start = Instant::now();
    s.new_note();
    let Disk::Open(lib) = &mut s.disk else {
        unreachable!()
    };
    lib.refuse_hand_offs = true;
    type_at(&mut s, 0, "Packing list\npassport");
    idle(&mut s, start, 1);
    assert!(dir.notes().is_empty(), "no file yet");
    let Disk::Open(lib) = &mut s.disk else {
        unreachable!()
    };
    let retry = lib.next_due().expect("a retry is scheduled");
    lib.refuse_hand_offs = false;
    // No typing since: the retry makes the file and saves the text.
    s.save(retry, false);
    assert_eq!(dir.notes(), ["Packing list.md"]);
    assert_eq!(dir.read("Packing list.md"), "Packing list\npassport\n");
    assert!(s.notes.open().file.is_some());
}

#[test]
fn renaming_a_note_repoints_links_to_it_from_other_notes_only() {
    let dir = TempDir::new();
    dir.write("Packing.md", "Packing\n\n- socks\n");
    dir.write(
        "Trip.md",
        "Trip\n\nBring [the list](Packing.md) and [this](Packing.md)\n",
    );
    dir.write(
        "Other.md",
        "Other\n\n[elsewhere](Elsewhere.md) and `Packing.md`\n",
    );
    let mut s = window(&dir);
    open(&mut s, "Packing");
    let start = Instant::now();
    type_at(&mut s, 0, "Beach ");
    s.sync(start);
    s.leave_note();
    assert!(
        dir.notes().contains(&"Beach Packing.md".to_owned()),
        "{:?}",
        dir.notes()
    );
    let trip = dir.read("Trip.md");
    assert_eq!(
        trip, "Trip\n\nBring [the list](Beach%20Packing.md) and [this](Beach%20Packing.md)\n",
        "both links follow the rename"
    );
    assert_eq!(
        dir.read("Other.md"),
        "Other\n\n[elsewhere](Elsewhere.md) and `Packing.md`\n",
        "a note without a link to it isn't touched"
    );
    // The fix is one undo step in the linking note.
    let trip_id = s.notes.iter().find(|n| n.title() == "Trip").unwrap().id;
    let note = s.notes.get_mut(trip_id).unwrap();
    note.editor.doc.undo();
    assert!(
        note.editor
            .to_markdown()
            .contains("[the list](Packing.md) and [this](Packing.md)")
    );
}

#[test]
fn a_link_to_another_note_opens_it_here() {
    let dir = TempDir::new();
    dir.write("Trip.md", "Trip\n\nSee [packing](Packing%20list.md)\n");
    dir.write("Packing list.md", "Packing list\n\n- socks\n");
    let mut s = window(&dir);
    open(&mut s, "Trip");
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.update(|s, tx| {
        let folder = Some(dir.path().to_path_buf());
        assert!(editor::attachments::press(
            folder.as_deref(),
            "file:Packing%20list.md",
            &mut s.attachments,
            tx
        ));
    });
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.notes.open().title(), "Packing list");
    assert!(
        rt.take_path_requests().is_empty(),
        "nothing opened outside mindmirror"
    );
}

#[cfg(unix)]
#[test]
fn a_linked_markdown_file_that_isnt_a_note_and_would_run_is_only_revealed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    dir.write("Trip.md", "Trip\n\nSee [setup](Trip.assets/setup.md)\n");
    fs::create_dir_all(dir.path().join("Trip.assets")).unwrap();
    dir.write("Trip.assets/setup.md", "#!/bin/sh\n");
    let script = dir.path().join("Trip.assets/setup.md");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = window(&dir);
    open(&mut s, "Trip");
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.update(|s, tx| {
        let folder = Some(dir.path().to_path_buf());
        assert!(editor::attachments::press(
            folder.as_deref(),
            "file:Trip.assets/setup.md",
            &mut s.attachments,
            tx
        ));
    });
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    let requests = rt.take_path_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(
        matches!(requests[0].action, rune::PathAction::Reveal),
        "{requests:?}"
    );
    assert_eq!(rt.state.notes.open().title(), "Trip");
}

#[test]
fn random_edits_always_save_what_the_editor_shows() {
    // A small fixed-seed generator, so failures repeat.
    let mut seed: u64 = 0x5eed;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n.max(1)
    };
    let pieces = ["x", " ", "\n", "é", "`", "*", "3. ", "- [ ] ", "#", "日本"];
    for round in 0..60 {
        let saved = crate::merge::Saved::new(TRICKY.to_owned(), canonical);
        let mut ed = Editor::from_markdown(TRICKY);
        for _ in 0..1 + next(4) {
            let t = &ed.doc.text;
            let mut a = next(t.len() + 1);
            while !t.is_char_boundary(a) {
                a -= 1;
            }
            let mut b = (a + next(6)).min(t.len());
            while !t.is_char_boundary(b) {
                b -= 1;
            }
            ed.doc.set_selection(a, b);
            ed.doc.insert(pieces[next(pieces.len())]);
        }
        let edited = ed.to_markdown();
        let text = crate::merge::text_to_save(&saved, &edited, canonical);
        assert_eq!(
            canonical(&text),
            edited,
            "round {round}: the saved text reads back as the note on screen\n{text}"
        );
    }
}

#[test]
fn an_answer_is_saved_only_once_kept() {
    use crate::ask::{FromAgent, NullLink};
    use mm_acp::StopReason;

    let dir = TempDir::new();
    dir.write("Trip.md", "Trip\n\nWhat should I pack?\n");
    let mut s = window(&dir);
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    let start = Instant::now();
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    s.asks.ask(&mut s.notes.open_mut().editor);
    let id = s.asks.answers.keys().next().cloned().expect("an answer");
    s.asks.receive(FromAgent::Text {
        ask: id.clone(),
        chunk: "- a jacket".into(),
    });
    s.asks.receive(FromAgent::Done {
        ask: id.clone(),
        stop: StopReason::EndTurn,
    });
    idle(&mut s, start, 1);
    s.quit();
    assert_eq!(
        dir.read("Trip.md"),
        "Trip\n\nWhat should I pack?\n",
        "an answer not kept never reaches the file"
    );

    assert!(s.asks.keep(&id, &mut s.notes.open_mut().editor));
    idle(&mut s, start, 2);
    let text = dir.read("Trip.md");
    assert!(
        text.contains("- a jacket"),
        "the kept answer is saved: {text}"
    );
    assert!(!text.contains(crate::ask::MARK), "no anchor mark: {text}");
}

mod window {
    use super::*;
    use rune::{Key, KeyEvent, KeyPlatform, Mods, Runtime};

    fn rt(s: State) -> Runtime<State> {
        let mut rt = app_window(s, (1000.0, 680.0), 2.0);
        rt.poll = Some(poll);
        rt.on_key = Some(on_key);
        rt.set_key_platform(KeyPlatform::Mac);
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut Runtime<State>) {
        test_support::settle(rt, 30);
    }

    /// The open note's drawn height with the page at `zoom`.
    fn note_height(dir: &TempDir, zoom: f32) -> f32 {
        let mut s = window(dir);
        while s.zoom.level() < zoom - 1e-3 {
            s.zoom.zoom_in();
        }
        let rt = rt(s);
        rt.presented("note").expect("note is drawn").0[3]
    }

    #[test]
    fn a_picture_grows_with_the_zoom_like_the_text() {
        let plain = TempDir::new();
        plain.write("Trip.md", "Trip\n\nPhotos:\n");
        let pic = TempDir::new();
        pic.write("Trip.md", "Trip\n\nPhotos:\n![sea](Trip.assets/sea.png)\n");
        fs::create_dir_all(pic.path().join("Trip.assets")).unwrap();
        fs::write(
            pic.path().join("Trip.assets/sea.png"),
            scenes_media::landscape_png(120, 160),
        )
        .unwrap();
        let picture_at = |z: f32| note_height(&pic, z) - note_height(&plain, z);
        let (one, two) = (picture_at(1.0), picture_at(2.0));
        assert!(one > 100.0, "the picture is drawn: {one}");
        assert!(
            two > one * 1.8,
            "the picture grows with the page: {one} at 1x, {two} at 2x"
        );
    }

    fn typed(rt: &mut Runtime<State>, t: &str) {
        rt.key(KeyEvent {
            key: Key::Text(t.into()),
            mods: Mods::default(),
        });
        settle(rt);
    }

    fn closed(dir: &TempDir) -> State {
        on_folder(dir.path().to_owned())
    }

    #[test]
    fn the_first_frame_loads_the_folder_into_the_sidebar() {
        let dir = TempDir::new();
        dir.write("Trip.md", TRICKY);
        dir.write("Groceries.md", "Groceries\n\n- [ ] oat milk\n");
        let rt = rt(closed(&dir));
        assert!(matches!(rt.state.disk, Disk::Open(_)));
        let rows = rt.find_all_by_role_in("list", "option", "Groceries");
        assert_eq!(rows.len(), 1, "a row per note, titled by its first line");
        assert_eq!(rt.find_all_by_role_in("list", "option", "Trip").len(), 1);
    }

    #[test]
    fn clicking_through_notes_writes_nothing_and_typing_saves() {
        let dir = TempDir::new();
        dir.write("Trip.md", TRICKY);
        dir.write("Groceries.md", "Groceries\n\n- [ ] oat milk\n");
        let mut rt = rt(closed(&dir));
        let ids: Vec<NoteId> = rt.state.notes.iter().map(|n| n.id).collect();
        for id in &ids {
            rt.click(&format!("list/{}", id.key()));
            settle(&mut rt);
            rt.click("note");
            settle(&mut rt);
        }
        rt.state.quit();
        assert_eq!(dir.read("Trip.md"), TRICKY);
        assert_eq!(dir.read("Groceries.md"), "Groceries\n\n- [ ] oat milk\n");

        // The last note clicked is open with the caret in it: typing goes to its file.
        let open = rt.state.notes.open().title();
        typed(&mut rt, "Z");
        rt.state.quit();
        let name = format!("{open}.md");
        assert!(dir.read(&name).contains('Z'), "typing saved to {name}");
    }

    #[test]
    fn new_note_and_typing_make_a_file() {
        let dir = TempDir::new();
        dir.write("Old.md", "Old\n");
        let mut rt = rt(closed(&dir));
        rt.click("new-note");
        settle(&mut rt);
        typed(&mut rt, "Fresh idea");
        rt.state.quit();
        assert_eq!(dir.read("Fresh idea.md"), "Fresh idea\n");
        assert_eq!(dir.read("Old.md"), "Old\n");
    }

    #[test]
    fn typing_in_the_search_field_filters_the_list() {
        let dir = TempDir::new();
        dir.write("Groceries.md", "Groceries\n\n- oat milk\n");
        dir.write("Reading list.md", "Reading list\n");
        let mut rt = rt(closed(&dir));
        rt.click("query");
        settle(&mut rt);
        typed(&mut rt, "oat");
        assert_eq!(rt.state.query.text, "oat");
        assert_eq!(
            rt.find_all_by_role_in("list", "option", "Groceries").len(),
            1
        );
        assert!(
            rt.find_all_by_role_in("list", "option", "Reading list")
                .is_empty()
        );
    }
}

/// Drops `paths` on the open note, as the page's drop handler does.
fn drop_files(s: &mut State, paths: &[PathBuf]) -> editor::attach::Attached {
    let mut a = attachments_of(s);
    editor::attach::attach_paths(a.ed, a.files.as_mut(), paths)
}

#[test]
fn files_dropped_into_a_note_land_in_its_assets_folder_and_save_with_it() {
    let dir = TempDir::new();
    dir.write("Trip.md", "Trip\n\nPhotos:\n");
    fs::create_dir_all(dir.path().join("incoming")).unwrap();
    let photo = dir.path().join("incoming/photo one.png");
    fs::write(&photo, scenes_media::landscape_png(40, 20)).unwrap();
    let mut s = window(&dir);
    let start = Instant::now();
    let end = s.notes.open().editor.doc.text.len();
    s.notes.open_mut().editor.doc.set_caret(end);
    let done = drop_files(&mut s, &[photo]);
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    idle(&mut s, start, 1);
    assert!(dir.path().join("Trip.assets/photo one.png").is_file());
    assert!(
        dir.read("Trip.md")
            .contains("Photos:\n![photo one.png](Trip.assets/photo%20one.png)\n"),
        "{}",
        dir.read("Trip.md")
    );
    // The page draws it from the folder.
    let folder = match &s.disk {
        Disk::Open(lib) => Some(lib.root().to_path_buf()),
        _ => None,
    };
    let ed = &s.notes.open().editor;
    let shown = s.attachments.show(ed, folder.as_deref(), 600.0);
    let id = ed.doc.pills().map(|(_, id)| id.to_owned()).next().unwrap();
    assert!(shown.image(&id).is_some(), "drawn as an image");
}

#[test]
fn a_picture_dropped_above_the_title_leaves_the_file_name_alone() {
    let dir = TempDir::new();
    dir.write("Trip.md", "Trip\n\nPhotos:\n");
    fs::create_dir_all(dir.path().join("incoming")).unwrap();
    let photo = dir.path().join("incoming/sea.png");
    fs::write(&photo, scenes_media::landscape_png(40, 20)).unwrap();
    let mut s = window(&dir);
    let start = Instant::now();
    s.notes.open_mut().editor.doc.set_caret(0);
    let done = drop_files(&mut s, &[photo]);
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    assert_eq!(s.notes.open().title(), "Trip", "a picture isn't a title");
    idle(&mut s, start, 1);
    s.leave_note();
    idle(&mut s, start, 2);
    assert_eq!(dir.notes(), ["Trip.md"], "not renamed after the picture");
    assert!(dir.path().join("Trip.assets/sea.png").is_file());
    assert!(!dir.path().join("sea.png.assets").exists());
    let md = dir.read("Trip.md");
    assert!(
        md.starts_with("![sea.png](Trip.assets/sea.png)\n") && md.contains("Trip\n"),
        "{md}"
    );
}

#[test]
fn a_new_note_gets_its_file_when_something_is_attached_and_its_links_follow_a_rename() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.path().join("incoming")).unwrap();
    let pdf = dir.path().join("incoming/ticket.pdf");
    fs::write(&pdf, b"%PDF").unwrap();
    let mut s = window(&dir);
    let start = Instant::now();
    s.new_note();
    let done = drop_files(&mut s, &[pdf]);
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    assert!(
        s.notes.open().file.is_some(),
        "the note got a file to hang its assets on"
    );
    assert!(dir.path().join("New Note.assets/ticket.pdf").is_file());
    idle(&mut s, start, 1);

    // Give it a title: the file and its assets folder follow, and so does the link.
    type_at(&mut s, 0, "Lisbon\n");
    idle(&mut s, start, 2);
    assert!(
        dir.path().join("New Note.assets/ticket.pdf").is_file(),
        "not while typing"
    );
    s.leave_note();
    assert!(dir.path().join("Lisbon.assets/ticket.pdf").is_file());
    let md = s.notes.open().editor.to_markdown();
    assert!(
        md.contains("[ticket.pdf](Lisbon.assets/ticket.pdf)"),
        "{md}"
    );
    idle(&mut s, start, 4);
    assert!(
        dir.read("Lisbon.md")
            .contains("[ticket.pdf](Lisbon.assets/ticket.pdf)")
    );
}

#[test]
fn notes_in_memory_refuse_attachments_calmly() {
    let mut s = State::default();
    let photo = std::env::temp_dir().join("mindmirror-not-read.png");
    let done = drop_files(&mut s, &[photo]);
    assert!(done.added.is_empty());
    assert_eq!(done.problems.len(), 1);
}

#[test]
fn a_file_dropped_right_after_its_folder_was_renamed_in_the_finder_lands_there() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.path().join("Work")).unwrap();
    dir.write("Work/Trip.md", "Trip\n\nPhotos:\n");
    fs::create_dir_all(dir.path().join("incoming")).unwrap();
    let photo = dir.path().join("incoming/pic.png");
    fs::write(&photo, scenes_media::landscape_png(40, 20)).unwrap();
    let mut s = window(&dir);
    let trip = s.notes.iter().find(|n| n.title() == "Trip").unwrap().id;
    s.select(trip);
    // In the Finder, before any save or folder read.
    fs::rename(dir.path().join("Work"), dir.path().join("Projects")).unwrap();
    let end = s.notes.open().editor.doc.text.len();
    s.notes.open_mut().editor.doc.set_caret(end);
    let done = drop_files(&mut s, &[photo]);
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    assert!(dir.path().join("Projects/Trip.assets/pic.png").is_file());
    assert!(!dir.path().join("Work").exists(), "no Work made again");
    assert_eq!(s.notes.open().folder.as_deref(), Some("Projects"));
}
