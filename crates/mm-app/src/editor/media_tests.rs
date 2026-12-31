//! Images and attachments: Markdown round trips, attaching through mm-store, reading the files
//! back, the folder checks, and paste, drop and click driven headless.

use std::fs;
use std::path::{Path, PathBuf};

use rune::{ClipboardContent, ClipboardImage, Mark, Runtime};

use super::attach::{
    Attached, MAX_ATTACH_BYTES, NoFiles, NoteFiles, PASTED_IMAGE_NAME, StoreFiles, attach_paths,
};
use super::attachments::{self, Attachments, PillState, image_size_at};
use super::markdown::{doc_to_markdown, markdown_to_doc};
use super::media::{self, Kind, Media, Unavailable};
use super::test_support::{self, S, md_round_trip};
use super::*;
use crate::scenes_media::{landscape_png, temp_folder};

/// A temp notes folder, removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        Folder(temp_folder("media-test"))
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn store_note(dir: &Path, title: &str) -> StoreFiles {
    let mut store = mm_store::Store::open(dir).unwrap();
    let note = store.create(title, "").unwrap().id;
    StoreFiles { store, note }
}

/// The note's pills that are media, as (kind, target, label).
fn media_of(ed: &Editor) -> Vec<(Kind, String, String)> {
    ed.doc
        .pills()
        .filter_map(|(r, id)| {
            media::parse_id(id).map(|(k, t)| (k, t.to_owned(), ed.doc.text[r].to_owned()))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------------------------

#[test]
fn images_and_attachments_read_as_pills_and_write_back_the_same() {
    let md = "# Trip\n\
              ![Sea view.png](Trip.assets/Sea%20view.png)\n\
              Tickets: [Boarding pass.pdf](Trip.assets/Boarding%20pass.pdf) and more\n";
    md_round_trip(md);
    let ed = Editor::from_markdown(md);
    assert_eq!(
        media_of(&ed),
        [
            (
                Kind::Image,
                "Trip.assets/Sea%20view.png".to_owned(),
                "Sea view.png".to_owned()
            ),
            (
                Kind::File,
                "Trip.assets/Boarding%20pass.pdf".to_owned(),
                "Boarding pass.pdf".to_owned()
            ),
        ]
    );
    assert_eq!(
        ed.doc.text,
        "Trip\nSea view.png\nTickets: Boarding pass.pdf and more"
    );
}

#[test]
fn paths_with_spaces_unicode_and_brackets_round_trip() {
    for md in [
        "![a b.png](<My Note.assets/a b.png>)\n",
        "![写真.jpg](旅行.assets/写真.jpg)\n",
        "![café.png](Caf%C3%A9.assets/caf%C3%A9.png)\n",
        "[map (1).pdf](Lisbon%20%28Dec%29.assets/map%20%281%29.pdf)\n",
        "[f(1).txt](N.assets/f(1).txt)\n",
        "[odd \\[name\\]](<N.assets/x).txt>)\n",
        "[back\\\\slash](N.assets/a\\\\b.txt)\n",
        "Ünïcödé text with [Ελληνικά.pdf](N.assets/%CE%95.pdf) inline\n",
    ] {
        md_round_trip(md);
        assert_eq!(media_of(&Editor::from_markdown(md)).len(), 1, "{md}");
    }
}

#[test]
fn media_works_inside_lists_tasks_headings_and_marks() {
    md_round_trip("- [ ] print [ticket.pdf](N.assets/ticket.pdf)\n");
    md_round_trip("- see [a.pdf](N.assets/a.pdf)\n    1. and [b.pdf](N.assets/b.pdf)\n");
    md_round_trip("## Plan [p.pdf](N.assets/p.pdf)\n");
    md_round_trip("**bold [a.pdf](N.assets/a.pdf) here** and *[b.pdf](N.assets/b.pdf)*\n");
    // Code keeps it as text.
    md_round_trip("`[a](N.assets/a.pdf)`\n");
    md_round_trip("```\n![x](N.assets/x.png)\n```\n");
    assert!(media_of(&Editor::from_markdown("```\n![x](x.png)\n```\n")).is_empty());
}

#[test]
fn web_links_and_absolute_paths_stay_text() {
    for md in [
        "[site](https://example.com/a.png)\n",
        "![logo](https://example.com/logo.png)\n",
        "[mail](mailto:a@example.com)\n",
        "![root](/etc/passwd)\n",
        "[home](~/notes.md)\n",
        "[top](#top)\n",
    ] {
        md_round_trip(md);
        assert!(media_of(&Editor::from_markdown(md)).is_empty(), "{md}");
    }
}

#[test]
fn text_that_looks_like_a_local_link_stays_text() {
    let doc = super::markdown::Doc {
        text: "type [a](b.pdf) or ![c](d.png) here".into(),
        marks: vec![],
        blocks: vec![Block::Paragraph],
        soft_breaks: vec![],
    };
    let md = doc_to_markdown(&doc, &|_, _| None);
    assert_eq!(md, "type \\[a](b.pdf) or !\\[c](d.png) here\n");
    assert_eq!(markdown_to_doc(&md), doc);
    // With bold inside the would-be link text.
    let doc = super::markdown::Doc {
        text: "[ab](c.pdf)".into(),
        marks: vec![rune::MarkRange::new(1..3, Mark::Bold)],
        blocks: vec![Block::Paragraph],
        soft_breaks: vec![],
    };
    let md = doc_to_markdown(&doc, &|_, _| None);
    assert_eq!(markdown_to_doc(&md), doc, "{md}");
}

#[test]
fn an_empty_label_reads_as_the_file_name_and_titles_drop() {
    let ed = Editor::from_markdown("![](N.assets/photo%202.png)\n[](N.assets/x.pdf \"A title\")\n");
    assert_eq!(
        ed.to_markdown(),
        "![photo 2.png](N.assets/photo%202.png)\n[x.pdf](N.assets/x.pdf)\n"
    );
}

#[test]
fn the_callback_still_wins_over_media_syntax() {
    let ed = Editor::from_markdown("![a.png](a.png)\n");
    let md = super::markdown::to_markdown_with(&ed.doc, &|id, _| {
        id.starts_with("img:").then(String::new)
    });
    assert_eq!(md, "\n");
}

// ---------------------------------------------------------------------------------------------
// Attaching through mm-store, and reading back
// ---------------------------------------------------------------------------------------------

fn source_files(dir: &Path) -> (PathBuf, PathBuf) {
    let src = dir.join("source");
    fs::create_dir_all(&src).unwrap();
    let img = src.join("Été à Lisbon (1).png");
    fs::write(&img, landscape_png(80, 40)).unwrap();
    let pdf = src.join("boarding pass.pdf");
    fs::write(&pdf, b"%PDF-1.4\n").unwrap();
    (img, pdf)
}

#[test]
fn dropped_files_are_copied_into_the_assets_folder_and_linked() {
    let dir = Folder::new();
    let (img, pdf) = source_files(dir.path());
    let mut files = store_note(dir.path(), "Trip plan");
    let mut ed = Editor::from_markdown("Before\nAfter");
    ed.doc.set_caret(6); // end of "Before"
    let done = attach_paths(&mut ed, &mut files, &[img.clone(), pdf.clone()]);
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    let assets = dir.path().join("Trip plan.assets");
    assert_eq!(
        fs::read(assets.join("Été à Lisbon (1).png")).unwrap(),
        fs::read(&img).unwrap()
    );
    assert!(assets.join("boarding pass.pdf").is_file());
    assert!(img.is_file(), "the original stays where it was");
    let md = ed.to_markdown();
    assert_eq!(
        md,
        "Before\n\
         ![Été à Lisbon (1).png](Trip%20plan.assets/Été%20à%20Lisbon%20%281%29.png)\n\
         [boarding pass.pdf](Trip%20plan.assets/boarding%20pass.pdf) After\n"
    );

    // Save it, read it back as a new editor: the same pills, and both files resolve.
    files.store.overwrite(&files.note, &md).unwrap();
    let back = Editor::from_markdown(&files.store.read(&files.note).unwrap());
    assert_eq!(media_of(&back), media_of(&ed));
    let folder = files.folder();
    for (_, target, _) in media_of(&back) {
        let p = attachments::resolve(folder.as_deref(), &target).unwrap();
        assert!(p.starts_with(assets.canonicalize().unwrap()));
    }
    let shown = Attachments::default().show(&back, folder.as_deref(), 600.0);
    let states: Vec<_> = back
        .doc
        .pills()
        .map(|(_, id)| shown.state(id).cloned())
        .collect();
    assert_eq!(states, [Some(PillState::Image), Some(PillState::File)]);
}

#[test]
fn the_same_name_twice_gets_a_second_file() {
    let dir = Folder::new();
    let (img, _) = source_files(dir.path());
    let mut files = store_note(dir.path(), "Note");
    let mut ed = Editor::default();
    attach_paths(&mut ed, &mut files, std::slice::from_ref(&img));
    attach_paths(&mut ed, &mut files, &[img]);
    let targets: Vec<String> = media_of(&ed).into_iter().map(|m| m.1).collect();
    assert_eq!(targets.len(), 2);
    assert_ne!(targets[0], targets[1]);
    assert!(targets[1].contains("%281%29%202.png"), "{}", targets[1]);
}

#[test]
fn folders_missing_files_and_unsaved_notes_are_reported_not_attached() {
    let dir = Folder::new();
    let (img, pdf) = source_files(dir.path());
    let mut files = store_note(dir.path(), "Note");
    let mut ed = Editor::from_markdown("text");
    let gone = dir.path().join("gone.png");
    let done = attach_paths(
        &mut ed,
        &mut files,
        &[dir.path().join("source"), gone, pdf.clone()],
    );
    assert_eq!(done.added.len(), 1, "the good file still goes in");
    assert_eq!(done.problems.len(), 2, "{:?}", done.problems);
    assert!(done.problems[0].contains("folders"));
    assert!(done.problems[1].contains("no longer there"));

    let mut ed = Editor::from_markdown("text");
    let done = attach_paths(&mut ed, &mut NoFiles, &[img]);
    assert_eq!(
        done,
        Attached {
            added: vec![],
            problems: vec![
                "Couldn't attach Été à Lisbon (1).png: this note isn't saved to disk yet.".into()
            ],
        }
    );
    assert_eq!(ed.to_markdown(), "text\n", "the note is untouched");
}

#[test]
fn huge_files_are_refused_before_reading() {
    let dir = Folder::new();
    let big = dir.path().join("big.bin");
    let f = fs::File::create(&big).unwrap();
    f.set_len(MAX_ATTACH_BYTES + 1).unwrap();
    let mut files = store_note(dir.path(), "Note");
    let mut ed = Editor::default();
    let done = attach_paths(&mut ed, &mut files, &[big]);
    assert!(done.added.is_empty());
    assert!(done.problems[0].contains("larger than"));
    assert!(!dir.path().join("Note.assets").exists());
}

#[test]
fn an_image_takes_its_own_line_and_one_undo_takes_it_out() {
    let item = Media {
        kind: Kind::Image,
        target: "N.assets/a.png".into(),
        label: "a.png".into(),
    };
    let cases = [
        // (note, caret, result)
        (
            "hello world",
            5,
            "hello\n![a.png](N.assets/a.png)\n world\n",
        ),
        ("hello", 5, "hello\n![a.png](N.assets/a.png)\n\n"),
        ("hello", 0, "![a.png](N.assets/a.png)\nhello\n"),
        ("a\nb", 1, "a\n![a.png](N.assets/a.png)\nb\n"),
        (
            "- item one",
            4,
            "- item\n![a.png](N.assets/a.png)\n-  one\n",
        ),
    ];
    for (md, caret, want) in cases {
        let mut ed = Editor::from_markdown(md);
        ed.doc.set_caret(caret);
        ed.insert_media(std::slice::from_ref(&item));
        assert_eq!(ed.to_markdown(), want, "{md:?} at {caret}");
        ed.doc.undo();
        assert_eq!(ed.to_markdown(), format!("{md}\n"), "undo of {md:?}");
    }
}

#[test]
fn a_file_goes_in_as_a_chip_at_the_caret_but_not_inside_code() {
    let item = Media {
        kind: Kind::File,
        target: "N.assets/a.pdf".into(),
        label: "a.pdf".into(),
    };
    let mut ed = Editor::from_markdown("see here");
    ed.doc.set_caret(4);
    ed.insert_media(std::slice::from_ref(&item));
    assert_eq!(ed.to_markdown(), "see [a.pdf](N.assets/a.pdf) here\n");
    let mut ed = Editor::from_markdown("```\ncode\n```");
    ed.doc.set_caret(4);
    ed.insert_media(std::slice::from_ref(&item));
    assert_eq!(
        ed.to_markdown(),
        "```\ncode\n```\n[a.pdf](N.assets/a.pdf)\n\n"
    );
}

// ---------------------------------------------------------------------------------------------
// The folder checks
// ---------------------------------------------------------------------------------------------

#[test]
fn only_files_inside_the_notes_folder_resolve() {
    let dir = Folder::new();
    let notes = dir.path().join("notes");
    let outside = dir.path().join("outside");
    fs::create_dir_all(notes.join("N.assets")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(notes.join("N.assets/ok.png"), b"x").unwrap();
    fs::write(outside.join("secret.txt"), b"x").unwrap();
    assert!(media::resolve(&notes, "N.assets/ok.png").is_ok());
    assert!(media::resolve(&notes, "./N.assets/ok.png").is_ok());
    assert_eq!(
        media::resolve(&notes, "../outside/secret.txt"),
        Err(Unavailable::Outside)
    );
    assert_eq!(
        media::resolve(&notes, "%2E%2E/outside/secret.txt"),
        Err(Unavailable::Outside),
        "encoded dots are decoded before the check"
    );
    assert_eq!(
        media::resolve(&notes, "N.assets/none.png"),
        Err(Unavailable::Missing)
    );
    assert_eq!(
        media::resolve(&notes, "N.assets"),
        Err(Unavailable::Unreadable),
        "a folder isn't a file"
    );
    assert_eq!(
        media::resolve(&notes, "/etc/hosts"),
        Err(Unavailable::Outside)
    );
    assert_eq!(
        media::resolve(&dir.path().join("nowhere"), "a.png"),
        Err(Unavailable::NoFolder)
    );
}

#[cfg(unix)]
#[test]
fn symlinks_are_followed_and_must_stay_inside() {
    use std::os::unix::fs::symlink;
    let dir = Folder::new();
    let notes = dir.path().join("notes");
    fs::create_dir_all(notes.join("N.assets")).unwrap();
    fs::write(notes.join("N.assets/real.png"), b"x").unwrap();
    fs::write(dir.path().join("secret.txt"), b"x").unwrap();
    symlink(
        notes.join("N.assets/real.png"),
        notes.join("N.assets/inside.png"),
    )
    .unwrap();
    symlink(
        dir.path().join("secret.txt"),
        notes.join("N.assets/out.txt"),
    )
    .unwrap();
    symlink(dir.path(), notes.join("N.assets/up")).unwrap();
    symlink(notes.join("nothing"), notes.join("N.assets/dangling.png")).unwrap();
    assert!(media::resolve(&notes, "N.assets/inside.png").is_ok());
    assert_eq!(
        media::resolve(&notes, "N.assets/out.txt"),
        Err(Unavailable::Outside)
    );
    assert_eq!(
        media::resolve(&notes, "N.assets/up/secret.txt"),
        Err(Unavailable::Outside)
    );
    assert_eq!(
        media::resolve(&notes, "N.assets/dangling.png"),
        Err(Unavailable::Missing)
    );
    // The notes folder itself may be reached through a symlink.
    symlink(&notes, dir.path().join("alias")).unwrap();
    assert!(media::resolve(&dir.path().join("alias"), "N.assets/real.png").is_ok());
}

#[test]
fn missing_and_broken_images_draw_as_quiet_chips() {
    let dir = Folder::new();
    let files = store_note(dir.path(), "N");
    let assets = dir.path().join("N.assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("broken.png"), b"not a png").unwrap();
    fs::write(assets.join("ok.png"), landscape_png(40, 20)).unwrap();
    let ed = Editor::from_markdown(
        "![ok.png](N.assets/ok.png)\n![broken.png](N.assets/broken.png)\n\
         ![gone.png](N.assets/gone.png)\n[gone.pdf](N.assets/gone.pdf)\n",
    );
    let att = Attachments::default();
    let shown = att.show(&ed, files.folder().as_deref(), 600.0);
    let ids: Vec<String> = ed.doc.pills().map(|(_, id)| id.to_owned()).collect();
    assert_eq!(shown.state(&ids[0]), Some(&PillState::Image));
    assert!(shown.image(&ids[0]).is_some());
    assert_eq!(
        shown.state(&ids[1]),
        Some(&PillState::Unavailable(Unavailable::Unreadable))
    );
    assert!(shown.image(&ids[1]).is_none(), "drawn as its chip");
    for id in &ids[2..] {
        assert_eq!(
            shown.state(id),
            Some(&PillState::Unavailable(Unavailable::Missing))
        );
    }
    // Unsaved notes: nothing resolves, nothing is read.
    let shown = att.show(&ed, None, 600.0);
    assert_eq!(
        shown.state(&ids[0]),
        Some(&PillState::Unavailable(Unavailable::NoFolder))
    );
}

#[test]
fn images_fill_the_page_width_and_stay_in_proportion() {
    // The box at actual size.
    let image_size = |w, h, width| image_size_at(w, h, width, 1.0);
    assert_eq!(image_size(1200, 600, 600.0), (600.0, 300.0));
    assert_eq!(
        image_size(300, 150, 600.0),
        (300.0, 150.0),
        "small ones keep their size"
    );
    let (w, h) = image_size(1000, 4000, 600.0);
    assert_eq!(h, attachments::MAX_IMAGE_H);
    assert!((w - 180.0).abs() < 0.01, "tall ones narrow: {w}");
    assert_eq!(image_size(0, 0, 600.0), (1.0, 1.0));
}

#[test]
fn zoomed_images_grow_up_to_the_page_width() {
    // A small image grows with the page, and stops at the page's width.
    assert_eq!(image_size_at(300, 150, 600.0, 1.5), (450.0, 225.0));
    assert_eq!(image_size_at(300, 150, 600.0, 3.0), (600.0, 300.0));
    assert_eq!(image_size_at(300, 150, 600.0, 0.5), (150.0, 75.0));
    // A wide one already fills the page and stays filling it.
    assert_eq!(image_size_at(1200, 600, 600.0, 2.0), (600.0, 300.0));
    // The height limit grows too.
    let (_, h) = image_size_at(1000, 4000, 600.0, 2.0);
    assert_eq!(h, attachments::MAX_IMAGE_H * 2.0);
    // A zoom that isn't a number is actual size.
    assert_eq!(
        image_size_at(300, 150, 600.0, f32::NAN),
        image_size_at(300, 150, 600.0, 1.0)
    );
}

// ---------------------------------------------------------------------------------------------
// Headless: paste, drop and click
// ---------------------------------------------------------------------------------------------

fn rt(md: &str, files: Box<dyn NoteFiles>) -> Runtime<S> {
    let mut rt = test_support::window(md, files, (700.0, 700.0));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<S>) {
    test_support::settle(rt, 10);
}

#[test]
fn dropping_files_on_the_note_attaches_them() {
    let dir = Folder::new();
    let (img, pdf) = source_files(dir.path());
    let files = store_note(dir.path(), "Drop");
    let mut rt = rt("first line", Box::new(files));
    let note = rt.presented("note").expect("note drawn").0;
    // At the start of the line.
    rt.drop_files(vec![img, pdf], Some((note[0] + 1.0, note[1] + 10.0)));
    settle(&mut rt);
    let kinds: Vec<Kind> = media_of(&rt.state.ed).into_iter().map(|m| m.0).collect();
    assert_eq!(kinds, [Kind::Image, Kind::File]);
    assert!(dir.path().join("Drop.assets/boarding pass.pdf").is_file());
    assert!(rt.find("attach-notice").is_none());
    // The image is drawn on its own line, 80×40 points, above the chip and the text.
    assert_eq!(
        rt.state.ed.doc.text.lines().count(),
        2,
        "{:?}",
        rt.state.ed.doc.text
    );
    let after = rt.presented("note").expect("note drawn").0;
    assert!(after[3] >= note[3] + 38.0, "{note:?} -> {after:?}");
}

#[test]
fn dropped_files_land_where_they_are_let_go() {
    let dir = Folder::new();
    let (_, pdf) = source_files(dir.path());
    let files = store_note(dir.path(), "Drop");
    let mut rt = rt("first line\nsecond line", Box::new(files));
    rt.state.ed.doc.set_caret(0);
    let note = rt.presented("note").expect("note drawn").0;
    let line_two = "first line\n".len();
    // A point over the start of the second line.
    let x = note[0] + 1.0;
    let y = (0..200)
        .map(|i| note[1] + i as f32)
        .find(|&y| rt.text_offset_at("note", x, y) == Some(line_two))
        .expect("a point on the second line");
    rt.drop_files(vec![pdf], Some((x, y)));
    settle(&mut rt);
    let text = rt.state.ed.to_markdown();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "first line", "{text:?}");
    assert!(
        lines[1].starts_with("[boarding pass.pdf](") && lines[1].ends_with("second line"),
        "{text:?}"
    );
}

#[test]
fn dropping_on_an_unsaved_note_says_why_and_changes_nothing() {
    let dir = Folder::new();
    let (img, _) = source_files(dir.path());
    let mut rt = rt("text", Box::new(NoFiles));
    let note = rt.presented("note").expect("note drawn").0;
    rt.drop_files(vec![img], Some((note[0] + 10.0, note[1] + 10.0)));
    settle(&mut rt);
    assert_eq!(rt.state.ed.to_markdown(), "text\n");
    assert!(rt.find("attach-notice").is_some(), "a notice explains it");
    assert!(
        rt.state
            .att
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("isn't saved to disk"))
    );
    // Typing clears it.
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("x".into()),
        mods: rune::Mods::default(),
    });
    settle(&mut rt);
    assert!(rt.state.att.notice.is_none());
    assert!(rt.find("attach-notice").is_none());
}

#[test]
fn pasting_a_screenshot_saves_it_as_a_png() {
    let dir = Folder::new();
    let files = store_note(dir.path(), "Paste");
    let mut rt = rt("", Box::new(files));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    let rgba: Vec<u8> = (0..12u8)
        .flat_map(|i| [i * 20, 0, 255 - i * 20, 255])
        .collect();
    let image = ClipboardImage::from_rgba(4, 3, &rgba).unwrap();
    clip.set_content(ClipboardContent::new("").with_image(image.clone()));
    rt.update(|_, tx| tx.request_paste());
    settle(&mut rt);
    let saved = dir.path().join("Paste.assets").join(PASTED_IMAGE_NAME);
    assert_eq!(fs::read(&saved).unwrap(), image.png());
    assert_eq!(
        rt.state.ed.to_markdown(),
        "![Pasted image.png](Paste.assets/Pasted%20image.png)\n\n"
    );
    // Plain text still pastes as text.
    clip.set_content(ClipboardContent::new("words"));
    rt.update(|_, tx| tx.request_paste());
    settle(&mut rt);
    assert!(rt.state.ed.to_markdown().ends_with("\nwords\n"));
}

#[test]
fn pasting_copied_files_attaches_them() {
    let dir = Folder::new();
    let (_, pdf) = source_files(dir.path());
    let files = store_note(dir.path(), "Files");
    let mut rt = rt("", Box::new(files));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    clip.set_content(ClipboardContent::new("boarding pass.pdf").with_files(vec![pdf]));
    rt.update(|_, tx| tx.request_paste());
    settle(&mut rt);
    assert_eq!(
        rt.state.ed.to_markdown(),
        "[boarding pass.pdf](Files.assets/boarding%20pass.pdf) \n"
    );
}

#[test]
fn clicking_a_file_chip_opens_it_and_a_missing_one_opens_nothing() {
    let dir = Folder::new();
    let files = store_note(dir.path(), "N");
    let assets = dir.path().join("N.assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("a.pdf"), b"%PDF").unwrap();
    // Pressed through the same entry point the page's chip click uses.
    let mut rt = rt("", Box::new(files));
    rt.update(|s, tx| {
        let folder = s.files.folder();
        let att = &mut s.att;
        let mut press =
            |id: &str, tx: &mut rune::Tx| attachments::press(folder.as_deref(), id, att, tx);
        assert!(press("file:N.assets/a.pdf", tx));
        assert!(
            press("file:N.assets/gone.pdf", tx),
            "a missing chip takes the click"
        );
        assert!(
            press("file:../outside.pdf", tx),
            "outside the folder: nothing opens"
        );
        assert!(
            !press("img:N.assets/a.png", tx),
            "an image leaves it to the caret"
        );
        assert!(!press("task:1:open", tx));
    });
    settle(&mut rt);
    let opened: Vec<PathBuf> = rt
        .take_path_requests()
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert_eq!(opened, [assets.join("a.pdf").canonicalize().unwrap()]);
}

#[test]
fn chips_for_runnable_files_reveal_them_instead_of_opening() {
    let dir = Folder::new();
    let files = store_note(dir.path(), "N");
    let assets = dir.path().join("N.assets");
    fs::create_dir_all(&assets).unwrap();
    for name in [
        "run.command",
        "Setup.PKG",
        "site.webloc",
        "go.url",
        "tool.sh",
        "app.jar",
        "a.fileloc",
        "report.pdf",
        "notes.txt",
    ] {
        fs::write(assets.join(name), b"x").unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = assets.join("notes.txt");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // A friendly label over a script: the label never decides.
    let ed = Editor::from_markdown(
        "[report.pdf](N.assets/run.command) [Setup](N.assets/Setup.PKG) \
         [site](N.assets/site.webloc) [go](N.assets/go.url) [t](N.assets/tool.sh) \
         [j](N.assets/app.jar) [f](N.assets/a.fileloc) [ok](N.assets/report.pdf) \
         [x](N.assets/notes.txt)\n",
    );
    let ids: Vec<String> = ed.doc.pills().map(|(_, id)| id.to_owned()).collect();
    assert_eq!(ids.len(), 9);
    let mut rt = rt("", Box::new(files));
    rt.update(move |s, tx| {
        let folder = s.files.folder();
        for id in &ids {
            assert!(attachments::press(folder.as_deref(), id, &mut s.att, tx));
        }
    });
    settle(&mut rt);
    let requests = rt.take_path_requests();
    let opened: Vec<String> = requests
        .iter()
        .filter(|r| r.action == rune::PathAction::Open)
        .map(|r| media::file_name(&r.path.to_string_lossy()))
        .collect();
    let revealed: Vec<String> = requests
        .iter()
        .filter(|r| r.action == rune::PathAction::Reveal)
        .map(|r| media::file_name(&r.path.to_string_lossy()))
        .collect();
    assert_eq!(opened, ["report.pdf"], "only the plain document opens");
    let mut want = vec![
        "run.command",
        "Setup.PKG",
        "site.webloc",
        "go.url",
        "tool.sh",
        "app.jar",
        "a.fileloc",
    ];
    if cfg!(unix) {
        want.push("notes.txt");
    }
    assert_eq!(revealed, want, "the rest are shown in the file manager");
    assert!(!attachments::opens_safely(&assets.join("missing.pdf")));
    // Pages a browser would run script in, and shortcuts, are revealed too.
    for name in [
        "page.html",
        "Page.HTM",
        "a.xhtml",
        "saved.webarchive",
        "logo.svg",
        "logo.svgz",
        "Do it.shortcut",
    ] {
        let p = assets.join(name);
        fs::write(&p, b"<html></html>").unwrap();
        assert!(!attachments::opens_safely(&p), "{name}");
    }
    for name in ["photo.png", "sheet.csv", "slides.key", "doc.docx"] {
        let p = assets.join(name);
        fs::write(&p, b"x").unwrap();
        assert!(attachments::opens_safely(&p), "{name}");
    }
    // A Finder alias has no extension; its bookmark header gives it away.
    let alias = assets.join("Quarterly report");
    let mut bytes = b"book\0\0\0\0mark\0\0\0\0".to_vec();
    bytes.extend_from_slice(&[0u8; 32]);
    fs::write(&alias, bytes).unwrap();
    assert!(!attachments::opens_safely(&alias));
    let plain = assets.join("README");
    fs::write(&plain, b"just text").unwrap();
    assert!(attachments::opens_safely(&plain));
}

#[test]
fn a_renamed_note_points_its_media_at_the_new_assets_folder() {
    let dir = Folder::new();
    let (img, pdf) = source_files(dir.path());
    let mut files = store_note(dir.path(), "Old");
    let mut ed = Editor::from_markdown("Old\nsee ");
    ed.doc.set_caret(ed.doc.text.len());
    attach_paths(&mut ed, &mut files, &[img, pdf]);
    let before = ed.to_markdown();
    let renamed = files.store.rename(&files.note, "New title").unwrap();
    let n = ed.retarget_media(|md| {
        let edits = renamed.link_edits(md);
        (!edits.is_empty()).then(|| mm_store::apply_edits(md, &edits))
    });
    assert_eq!(n, 2);
    let after = ed.to_markdown();
    assert_eq!(after, before.replace("Old.assets/", "New%20title.assets/"));
    let folder = files.folder();
    for (_, target, _) in media_of(&ed) {
        assert!(
            attachments::resolve(folder.as_deref(), &target).is_ok(),
            "{target}"
        );
    }
    ed.doc.undo();
    assert_eq!(ed.to_markdown(), before, "one undo puts the old links back");
}

/// A PNG of noise, so it doesn't compress: `w`×`h` makes about `w*h*4` bytes.
fn noise_png(w: u32, h: u32) -> Vec<u8> {
    let mut x: u32 = 0x9e37_79b9;
    let rgba: Vec<u8> = (0..w * h * 4)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i % 4 == 3 { 255 } else { x as u8 }
        })
        .collect();
    rune::encode_png_rgba8(w, h, &rgba).unwrap()
}

#[test]
fn big_images_decode_in_the_background_behind_a_box_their_size() {
    let dir = Folder::new();
    let png = noise_png(400, 300);
    assert!(
        png.len() as u64 > attachments::DECODE_NOW_BYTES,
        "{}",
        png.len()
    );
    fs::write(dir.path().join("big.png"), &png).unwrap();
    fs::write(dir.path().join("small.png"), landscape_png(80, 40)).unwrap();
    let ed = Editor::from_markdown("![big](big.png)\n![small](small.png)\n");

    let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut att = Attachments::default();
    let w = woken.clone();
    att.set_waker(std::sync::Arc::new(move || {
        w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));

    let shown = att.show(&ed, Some(dir.path()), 600.0);
    // Small images still decode as they're drawn.
    assert_eq!(shown.state("img:small.png"), Some(&PillState::Image));
    // The big one waits behind a placeholder already its final size (400×300: no wider than the image).
    assert_eq!(
        shown.state("img:big.png"),
        Some(&PillState::Loading),
        "the big image doesn't decode on the main thread"
    );
    assert_eq!(
        shown.size("img:big.png"),
        Some((400.0, 300.0)),
        "a placeholder box"
    );
    let start = std::time::Instant::now();
    while att.loading() > 0 {
        assert!(start.elapsed().as_secs() < 20, "decode never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        woken.load(std::sync::atomic::Ordering::SeqCst) >= 1,
        "the window was woken"
    );
    let shown = att.show(&ed, Some(dir.path()), 600.0);
    assert_eq!(shown.state("img:big.png"), Some(&PillState::Image));
    assert_eq!(shown.size("img:big.png"), Some((400.0, 300.0)));
}

#[test]
fn a_link_to_another_note_is_a_note_chip_that_asks_to_open_it() {
    let dir = Folder::new();
    let files = store_note(dir.path(), "N");
    fs::write(dir.path().join("Packing list.md"), "Packing list\n").unwrap();
    let ed = Editor::from_markdown("See [packing](Packing%20list.md) and [gone](Gone.md)\n");
    let att = Attachments::default();
    let shown = att.show(&ed, Some(dir.path()), 600.0);
    assert_eq!(
        shown.state("file:Packing%20list.md"),
        Some(&PillState::Note)
    );
    assert!(matches!(
        shown.state("file:Gone.md"),
        Some(PillState::Unavailable(Unavailable::Missing))
    ));
    let mut rt = rt("", Box::new(files));
    rt.update(|s, tx| {
        let folder = s.files.folder();
        assert!(attachments::press(
            folder.as_deref(),
            "file:Packing%20list.md",
            &mut s.att,
            tx
        ));
    });
    settle(&mut rt);
    assert!(
        rt.take_path_requests().is_empty(),
        "the system doesn't open it"
    );
    assert_eq!(
        rt.state.att.open_note.as_deref(),
        Some(
            dir.path()
                .join("Packing list.md")
                .canonicalize()
                .unwrap()
                .as_path()
        )
    );
}

#[test]
fn a_note_full_of_big_photos_decodes_two_at_a_time() {
    let dir = Folder::new();
    let png = noise_png(400, 300);
    let mut md = String::new();
    for i in 0..6 {
        fs::write(dir.path().join(format!("p{i}.png")), &png).unwrap();
        md.push_str(&format!("![p{i}](p{i}.png)\n"));
    }
    let ed = Editor::from_markdown(&md);
    let mut att = Attachments::default();
    att.set_waker(std::sync::Arc::new(|| {}));
    let shown = att.show(&ed, Some(dir.path()), 600.0);
    assert_eq!(shown.state("img:p5.png"), Some(&PillState::Loading));
    let start = std::time::Instant::now();
    while att.loading() > 0 {
        assert!(start.elapsed().as_secs() < 30, "decodes never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let shown = att.show(&ed, Some(dir.path()), 600.0);
    for i in 0..6 {
        assert_eq!(
            shown.state(&format!("img:p{i}.png")),
            Some(&PillState::Image)
        );
    }
    let peak = att.peak_workers();
    assert!((1..=2).contains(&peak), "{peak} workers at once");
}

#[test]
fn a_drop_on_a_chip_lands_after_it() {
    let dir = Folder::new();
    let (_, pdf) = source_files(dir.path());
    let files = store_note(dir.path(), "Drop");
    fs::create_dir_all(dir.path().join("Drop.assets")).unwrap();
    fs::write(dir.path().join("Drop.assets/long ticket name.pdf"), b"%PDF").unwrap();
    let mut rt = rt(
        "[long ticket name.pdf](Drop.assets/long%20ticket%20name.pdf) after",
        Box::new(files),
    );
    let (range, _) = rt
        .state
        .ed
        .doc
        .pills()
        .next()
        .map(|(r, id)| (r, id.to_owned()))
        .unwrap();
    let note = rt.presented("note").expect("note drawn").0;
    // A point over the middle of the chip's label, if Rune maps one there.
    let y = note[1] + 10.0;
    let x = (0..400).map(|i| note[0] + i as f32).find(|&x| {
        rt.text_offset_at("note", x, y)
            .is_some_and(|o| o > range.start && o < range.end)
    });
    let x = x.unwrap_or(note[0] + 40.0);
    rt.drop_files(vec![pdf], Some((x, y)));
    settle(&mut rt);
    let md = rt.state.ed.to_markdown();
    assert!(
        md.starts_with("[long ticket name.pdf](Drop.assets/long%20ticket%20name.pdf)"),
        "the first chip stays whole: {md}"
    );
    assert_eq!(rt.state.ed.doc.pills().count(), 2, "{md}");
}

/// Points every link to the file `old` (a path relative to the notes folder, such as a renamed
/// note's old file name) at `new` instead, as one undoable change. Returns how many links
/// changed; a note with none is left untouched.
fn repoint_links(ed: &mut Editor, old: &str, new: &str) -> usize {
    ed.retarget_media(|md| {
        let chars: Vec<char> = md.chars().collect();
        let link = media::parse_link(&chars, 0)?;
        let m = media::from_link(&link)?;
        let path = media::decode_target(&m.target)?;
        let path = path.strip_prefix("./").unwrap_or(&path);
        (path == old).then(|| media::to_markdown(m.kind, &link.label, &media::encode_target(new)))
    })
}

#[test]
fn repointing_links_matches_every_spelling_of_the_old_file() {
    let mut ed = Editor::from_markdown(
        "[a](Beach%20list.md) [b](<Beach list.md>) [c](./Beach%20list.md) \
         [d](Beach%20list.md.bak) [e](Other.md)\n",
    );
    assert_eq!(repoint_links(&mut ed, "Beach list.md", "Sea (v2).md"), 3);
    assert_eq!(
        ed.to_markdown(),
        "[a](Sea%20%28v2%29.md) [b](Sea%20%28v2%29.md) [c](Sea%20%28v2%29.md) \
         [d](Beach%20list.md.bak) [e](Other.md)\n"
    );
    assert_eq!(repoint_links(&mut ed, "Missing.md", "X.md"), 0);
}
