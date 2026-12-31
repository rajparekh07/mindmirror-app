//! The Share menu: what leaves the app (cards as text, mentions as names, linked files copied),
//! where it goes, and that nothing is ever replaced.

use std::fs;
use std::path::Path;

use rune::{PopupEntry, PopupMenu, Runtime};

use super::export::export_markdown;
use super::files::{STEM_BYTES, file_stem};
use super::*;
use crate::editor::media;
use crate::notes::Notes;
use crate::test_support::{self, app_window};

/// A kept card as the note stores it: a checklist and a table.
const CARD: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "packing", "components": [{"id": "root", "component": "Column", "children": ["title", "items", "costs"]}, {"id": "title", "component": "Text", "text": {"@path": "/title"}}, {"id": "items", "component": "List", "children": {"componentId": "item", "path": "/items"}}, {"id": "item", "component": "CheckBox", "label": {"@path": "name"}, "value": {"@path": "done"}}, {"id": "costs", "component": "Table", "columns": [{"key": "what", "title": "What"}, {"key": "eur", "title": "€"}], "rows": [{"what": "Flat", "eur": 240}]}], "dataModel": {"title": "Packing", "items": [{"name": "Socks", "done": false}, {"name": "Charger", "done": true}]}}}"#;

fn note(md: &str) -> Source {
    Source {
        title: crate::notes::title_of(md),
        markdown: md.to_owned(),
        folder: None,
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn a_kept_card_leaves_as_the_text_it_shows() {
    let md = format!("# Trip\n\n```a2ui\n{CARD}\n```\nAfter\n");
    let out = export_markdown(&md);
    assert_eq!(
        out,
        "# Trip\n\nPacking\n- [ ] Socks\n- [x] Charger\n\n| What | € |\n| --- | --- |\n| Flat | 240 |\nAfter\n"
    );
    assert!(!out.contains("createSurface"));
}

#[test]
fn a_card_in_a_longer_fence_is_left_as_code() {
    let md = format!("````md\n```a2ui\n{CARD}\n```\n````\n");
    assert_eq!(export_markdown(&md), md);
}

#[test]
fn a_line_the_editor_reads_as_text_starts_no_code_block() {
    // Four spaces in, so it's no fence: what follows is still part of the note.
    let md = "    ```\nAsk [@Claude](mindmirror:agent/claude)";
    assert_eq!(export_markdown(md), "    ```\nAsk @Claude");
}

#[test]
fn a_card_that_cant_be_read_says_so_and_an_unclosed_one_stays_code() {
    let md = "Before\n```a2ui\n{\"nope\": 1}\n```\nAfter";
    assert_eq!(
        export_markdown(md),
        "Before\n\\[An agent card that couldn't be read\\]\nAfter"
    );
    let open = "Before\n```a2ui\n{\"version\": \"1.0\"";
    assert_eq!(export_markdown(open), open);
}

#[test]
fn mentions_leave_as_names_but_code_stays_as_typed() {
    let md = "Ask [@Claude](mindmirror:agent/claude) about [@Trip](mindmirror:note/Trip.md)\n\
              `[@x](mindmirror:note/x)` stays";
    assert_eq!(
        export_markdown(md),
        "Ask @Claude about @Trip\n`[@x](mindmirror:note/x)` stays"
    );
}

#[test]
fn file_names_come_from_the_title_without_path_characters() {
    assert_eq!(file_stem("Weekend in Lisbon"), "Weekend in Lisbon");
    assert_eq!(file_stem("a/b: c?"), "a-b- c-");
    assert_eq!(file_stem("  ...  "), "Untitled");
    assert_eq!(file_stem(""), "Untitled");
    assert_eq!(file_stem("tab\there"), "tab here");
    assert_eq!(file_stem(&"x".repeat(300)).len(), STEM_BYTES);
    // Invisible format characters go: this name can't pass for a PDF.
    assert_eq!(file_stem("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
    assert_eq!(file_stem("a\u{200B}b\u{FEFF}"), "ab");
    // Emoji sequences keep their joiners.
    assert_eq!(file_stem("👩\u{200D}💻 notes"), "👩\u{200D}💻 notes");
}

#[test]
fn a_long_emoji_or_chinese_title_still_exports() {
    let dir = tempfile::tempdir().unwrap();
    for title in ["😀".repeat(100), "中".repeat(100), "é".repeat(300)] {
        let stem = file_stem(&title);
        assert!(stem.len() <= STEM_BYTES, "{} bytes", stem.len());
        assert!(title.starts_with(&stem), "cut on a character boundary");
        let n = Source {
            title: title.clone(),
            markdown: format!("{title}\n\nbody"),
            folder: None,
        };
        let md = write_markdown(dir.path(), &n).unwrap();
        let again = write_markdown(dir.path(), &n).unwrap();
        assert_eq!(file_name(&again), format!("{stem} 2.md"));
        let pdf = write_pdf(dir.path(), &n).unwrap();
        assert!(md.exists() && pdf.exists());
    }
}

#[test]
fn an_export_never_replaces_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let n = note("Weekend in Lisbon\n\nFlights at 10:40");
    let first = write_markdown(dir.path(), &n).unwrap();
    let second = write_markdown(dir.path(), &n).unwrap();
    assert_eq!(file_name(&first), "Weekend in Lisbon.md");
    assert_eq!(file_name(&second), "Weekend in Lisbon 2.md");
    assert_eq!(
        fs::read_to_string(&first).unwrap(),
        "Weekend in Lisbon\n\nFlights at 10:40\n"
    );
    // Something else already called that: it's kept, and the PDF takes the next name.
    fs::write(dir.path().join("Weekend in Lisbon.pdf"), "mine").unwrap();
    let pdf = write_pdf(dir.path(), &n).unwrap();
    assert_eq!(file_name(&pdf), "Weekend in Lisbon 2.pdf");
    assert_eq!(
        fs::read_to_string(dir.path().join("Weekend in Lisbon.pdf")).unwrap(),
        "mine"
    );
    assert!(fs::read(&pdf).unwrap().starts_with(b"%PDF-1.4"));
}

#[test]
fn linked_images_and_files_are_copied_beside_the_markdown() {
    let notes = tempfile::tempdir().unwrap();
    let assets = notes.path().join("Trip.assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("map 1.png"), b"png").unwrap();
    fs::write(assets.join("plan.pdf"), b"pdf").unwrap();
    // Outside the notes folder: never copied.
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.txt"), b"no").unwrap();
    let rel_outside = format!(
        "../{}/secret.txt",
        outside.path().file_name().unwrap().to_string_lossy()
    );
    let md = format!(
        "Trip\n\n![map](Trip.assets/map%201.png)\n[plan.pdf](Trip.assets/plan.pdf) and \
         [again](Trip.assets/plan.pdf)\n[gone](Trip.assets/gone.png)\n[out]({rel_outside})\n\
         ```\n![code](Trip.assets/map%201.png)\n```"
    );
    let n = Source {
        title: "Trip".into(),
        markdown: md,
        folder: Some(notes.path().to_owned()),
    };
    let out = tempfile::tempdir().unwrap();
    let path = write_markdown(out.path(), &n).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        format!(
            "Trip\n\n![map](Trip%20files/map%201.png)\n[plan.pdf](Trip%20files/plan.pdf) and \
             [again](Trip%20files/plan.pdf)\n[gone](Trip.assets/gone.png)\n[out]({rel_outside})\n\
             ```\n![code](Trip.assets/map%201.png)\n```\n"
        )
    );
    assert_eq!(names(out.path()), ["Trip files", "Trip.md"]);
    assert_eq!(
        names(&out.path().join("Trip files")),
        ["map 1.png", "plan.pdf"]
    );
    assert_eq!(
        fs::read(out.path().join("Trip files/map 1.png")).unwrap(),
        b"png"
    );
    // The note's own folder is untouched.
    assert_eq!(names(&assets), ["map 1.png", "plan.pdf"]);
}

#[test]
fn two_linked_files_with_one_name_both_come_along() {
    let notes = tempfile::tempdir().unwrap();
    for d in ["A.assets", "B.assets"] {
        fs::create_dir_all(notes.path().join(d)).unwrap();
        fs::write(notes.path().join(d).join("x.png"), d).unwrap();
    }
    let n = Source {
        title: "Both".into(),
        markdown: "Both\n![a](A.assets/x.png)\n![b](B.assets/x.png)".into(),
        folder: Some(notes.path().to_owned()),
    };
    let out = tempfile::tempdir().unwrap();
    let path = write_markdown(out.path(), &n).unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "Both\n![a](Both%20files/x.png)\n![b](Both%20files/x%202.png)\n"
    );
    assert_eq!(
        fs::read_to_string(out.path().join("Both files/x 2.png")).unwrap(),
        "B.assets"
    );
}

#[test]
fn files_whose_names_differ_only_in_case_or_accents_both_come_along() {
    let notes = tempfile::tempdir().unwrap();
    let files = [
        ("a", "Photo.png"),
        ("b", "photo.png"),
        ("c", "Cafe\u{301}.png"),
        ("d", "Café.png"),
    ];
    let mut md = String::from("Both\n");
    for (d, f) in files {
        fs::create_dir_all(notes.path().join(d)).unwrap();
        fs::write(notes.path().join(d).join(f), d).unwrap();
        md.push_str(&format!("![{d}]({d}/{})\n", media::encode_target(f)));
    }
    let n = Source {
        title: "Both".into(),
        markdown: md,
        folder: Some(notes.path().to_owned()),
    };
    let out = tempfile::tempdir().unwrap();
    write_markdown(out.path(), &n).unwrap();
    let copied = names(&out.path().join("Both files"));
    assert_eq!(copied.len(), 4, "{copied:?}");
    for (d, _) in files {
        let found = copied
            .iter()
            .any(|c| fs::read_to_string(out.path().join("Both files").join(c)).unwrap() == d);
        assert!(found, "{d}'s file is there: {copied:?}");
    }
}

#[test]
fn a_link_to_another_note_leaves_as_its_words() {
    let notes = tempfile::tempdir().unwrap();
    fs::write(notes.path().join("Diary.md"), "Diary\n\nprivate").unwrap();
    fs::write(notes.path().join("Old plan.markdown"), "plan").unwrap();
    let n = Source {
        title: "Trip".into(),
        markdown: "Trip\n\nSee [my diary](Diary.md) and [](Old%20plan.markdown).".into(),
        folder: Some(notes.path().to_owned()),
    };
    let out = tempfile::tempdir().unwrap();
    let path = write_markdown(out.path(), &n).unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "Trip\n\nSee my diary and Old plan.\n"
    );
    assert_eq!(names(out.path()), ["Trip.md"], "no other note is copied");
}

#[test]
fn an_existing_files_folder_is_never_written_into() {
    let notes = tempfile::tempdir().unwrap();
    fs::write(notes.path().join("x.png"), b"new").unwrap();
    let n = Source {
        title: "Trip".into(),
        markdown: "Trip\n![x](x.png)".into(),
        folder: Some(notes.path().to_owned()),
    };
    let out = tempfile::tempdir().unwrap();
    fs::create_dir(out.path().join("Trip files")).unwrap();
    fs::write(out.path().join("Trip files/x.png"), b"mine").unwrap();
    let path = write_markdown(out.path(), &n).unwrap();
    assert_eq!(file_name(&path), "Trip 2.md");
    assert_eq!(
        fs::read(out.path().join("Trip files/x.png")).unwrap(),
        b"mine"
    );
    assert_eq!(
        fs::read(out.path().join("Trip 2 files/x.png")).unwrap(),
        b"new"
    );
}

#[test]
fn a_folder_that_cant_be_written_says_why() {
    let n = note("Trip");
    let e = write_markdown(Path::new("/nonexistent-mindmirror-dir"), &n).unwrap_err();
    assert_eq!(e, "“Trip.md” isn't there");
}

#[test]
fn the_menu_offers_the_share_sheet_only_where_there_is_one() {
    let ids = |m: &PopupMenu| -> Vec<String> {
        m.entries()
            .iter()
            .filter_map(|e| match e {
                PopupEntry::Item(i) => Some(i.id().to_owned()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(ids(&menu(true)), [MENU_SHARE, MENU_MARKDOWN, MENU_PDF]);
    assert_eq!(ids(&menu(false)), [MENU_MARKDOWN, MENU_PDF]);
}

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.poll = Some(crate::poll);
    settle(&mut rt);
    rt
}

/// Frames until the export or share written off the UI thread has finished.
fn finish_jobs(rt: &mut Runtime<State>) {
    let start = std::time::Instant::now();
    while rt.state.share_jobs.busy() {
        assert!(start.elapsed().as_secs() < 20, "the export finishes");
        std::thread::sleep(std::time::Duration::from_millis(2));
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 30);
}

fn with_note(md: &str) -> State {
    State {
        notes: Notes::from_markdown(&[md]),
        ..State::default()
    }
}

/// Points the menu's exports at `dir` for this test's thread.
fn export_to(dir: Option<&Path>) {
    TEST_DIR.with(|d| *d.borrow_mut() = dir.map(Path::to_owned));
}

#[test]
fn the_share_button_exports_the_open_note_from_its_menu() {
    let dir = tempfile::tempdir().unwrap();
    export_to(Some(dir.path()));
    let mut rt = rt(with_note(&format!("# Trip\n\n```a2ui\n{CARD}\n```\n")));
    assert!(
        rt.find("page-bar/note-tools/share").is_some(),
        "Share is in the bar"
    );
    rt.click("page-bar/note-tools/share");
    settle(&mut rt);
    let menu = rt.popup_menu().expect("the Share menu opens").clone();
    let items = if cfg!(target_os = "macos") { 4 } else { 2 };
    assert_eq!(menu.entries().len(), items);
    rt.resolve_popup(Some(MENU_MARKDOWN)).expect("picked");
    finish_jobs(&mut rt);
    let md = fs::read_to_string(dir.path().join("Trip.md")).unwrap();
    assert!(md.starts_with("# Trip\n\nPacking\n- [ ] Socks"), "{md}");
    let status = rt.state.status.as_ref().map(|s| s.text.clone());
    assert_eq!(
        status,
        Some(format!("Exported “Trip.md” to {}.", dir.path().display()))
    );
    // The note itself keeps its card.
    let note = rt.state.notes.open().editor.to_markdown();
    assert!(note.contains("```a2ui"), "{note}");
    // Finder is asked to show it (headless runs only record the ask).
    let asked: Vec<String> = rt
        .take_path_requests()
        .iter()
        .map(|r| format!("{r:?}"))
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("Reveal") && asked[0].contains("Trip.md"),
        "{asked:?}"
    );

    rt.click("page-bar/note-tools/share");
    settle(&mut rt);
    rt.resolve_popup(Some(MENU_PDF)).expect("picked");
    finish_jobs(&mut rt);
    let pdf = fs::read(dir.path().join("Trip.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    export_to(None);
}

#[test]
fn an_export_that_cant_start_says_so_and_leaves_the_others_counted() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_note("Trip\n\nPack socks."));
    // One export is still running, and the next one's worker can't start.
    rt.state.share_jobs.running = 1;
    rt.state.share_jobs.no_worker = true;
    let at = dir.path().to_owned();
    rt.update(move |s, _| pick(s, MENU_MARKDOWN, &at));
    settle(&mut rt);
    let status = rt.state.status.as_ref().map(|s| s.text.clone());
    assert!(
        status
            .as_deref()
            .is_some_and(|t| t.starts_with("Couldn't share the note: ")),
        "{status:?}"
    );
    assert_eq!(rt.state.share_jobs.running, 1, "the first one still counts");
    assert!(names(dir.path()).is_empty());
}

#[test]
fn closing_the_menu_exports_nothing() {
    let dir = tempfile::tempdir().unwrap();
    export_to(Some(dir.path()));
    let mut rt = rt(with_note("Trip"));
    rt.click("page-bar/note-tools/share");
    settle(&mut rt);
    rt.resolve_popup(None).expect("closed");
    settle(&mut rt);
    assert!(names(dir.path()).is_empty());
    assert!(rt.state.status.is_none());
    export_to(None);
}

#[test]
fn share_opens_the_system_sheet_under_the_button_with_the_note() {
    TEST_SHEET.with(|t| t.set(true));
    let mut rt = rt(with_note("Trip\n\nFlights at 10:40"));
    rt.click("page-bar/note-tools/share");
    settle(&mut rt);
    rt.resolve_popup(Some(MENU_SHARE)).expect("picked");
    finish_jobs(&mut rt);
    let files = rt.state.share_jobs.shared.clone();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(file_name(&files[0]), "Trip.md");
    assert_eq!(
        fs::read_to_string(&files[0]).unwrap(),
        "Trip\n\nFlights at 10:40\n"
    );
    rt.resolve_share(Ok(Some("Mail".into())))
        .expect("a share sheet was asked for");
    settle(&mut rt);
    assert!(rt.state.status.is_none(), "the sheet itself was the answer");
    TEST_SHEET.with(|t| t.set(false));
}

#[test]
fn a_share_sheet_that_cant_open_says_why() {
    TEST_SHEET.with(|t| t.set(true));
    let mut rt = rt(with_note("Trip"));
    rt.click("page-bar/note-tools/share");
    settle(&mut rt);
    rt.resolve_popup(Some(MENU_SHARE)).expect("picked");
    finish_jobs(&mut rt);
    rt.resolve_share(Err(rune::ShareError::Unsupported("no sheet".into())))
        .expect("answered");
    settle(&mut rt);
    assert_eq!(
        rt.state.status.as_ref().map(|s| s.text.as_str()),
        Some("Couldn't share the note: the share sheet isn't available here")
    );
    TEST_SHEET.with(|t| t.set(false));
}

#[test]
fn share_is_hidden_while_recently_deleted_shows() {
    let mut s = with_note("Trip");
    s.trash.shown = true;
    let rt = rt(s);
    assert!(rt.find("page-bar/note-tools/share").is_none());
}

#[test]
fn the_share_sheet_gets_the_note_and_its_copied_files() {
    let notes = tempfile::tempdir().unwrap();
    fs::create_dir_all(notes.path().join("Trip.assets")).unwrap();
    fs::write(notes.path().join("Trip.assets/map.png"), b"png").unwrap();
    fs::write(notes.path().join("Diary.md"), "Diary\n\nprivate").unwrap();
    let n = Source {
        title: "Trip".into(),
        markdown: "Trip\n![map](Trip.assets/map.png)\n[my diary](Diary.md)".into(),
        folder: Some(notes.path().to_owned()),
    };
    let out = tempfile::tempdir().unwrap();
    let (md, files) = write_markdown_with_files(out.path(), &n).unwrap();
    assert_eq!(md, out.path().join("Trip.md"));
    assert_eq!(files, [out.path().join("Trip files/map.png")]);
}
