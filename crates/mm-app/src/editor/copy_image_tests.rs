//! Copying pictures out of a note, in the whole window with a notes folder on disk: a click and
//! ⌘C, the right-click menu, what lands on the clipboard, and pasting it back.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rune::clipboard::MemoryClipboard;
use rune::{ClipboardContent, Key, Mods, PopupEntry, Runtime};

use crate::scenes_media::{landscape_png, temp_folder};
use crate::state::{Disk, State};
use crate::test_support::{app_window, key, polled_frames};

/// Rune's clipboard keys go by the platform it was built for, so ⌘ here is its primary modifier
/// alone, on every one.
const CMD: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        Folder(temp_folder("copy-image-test"))
    }

    /// A note titled `title`: each of `files` put in its assets folder, then `md`, where `{0}`
    /// is the first file's Markdown, `{1}` the second's.
    fn note(&self, title: &str, md: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let mut store = mm_store::Store::open(&self.0).unwrap();
        let note = store.create(title, "").unwrap().id;
        let mut md = md.to_owned();
        for (i, (name, bytes)) in files.iter().enumerate() {
            let asset = store.add_asset(&note, name, bytes).unwrap();
            md = md.replace(&format!("{{{i}}}"), &asset.image_markdown());
        }
        store.overwrite(&note, &md).unwrap();
        self.0.join(format!("{title}.assets"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let rgb: Vec<u8> = (0..w * h)
        .flat_map(|i| [(i % w) as u8, (i / w) as u8, 90])
        .collect();
    rune::encode_jpeg_rgb8(w, h, &rgb, 90).unwrap()
}

/// The window over `dir` with the note titled `title` open, and its clipboard.
fn app(dir: &Path, title: &str, waker: bool) -> (Runtime<State>, MemoryClipboard) {
    let mut s = State {
        dark: Some(false),
        sidebar: false,
        disk: Disk::Closed {
            root: dir.to_owned(),
            named: true,
        },
        ..State::default()
    };
    if waker {
        s.attachments.set_waker(Arc::new(|| ()));
    }
    assert!(s.open_disk());
    let mut rt = app_window(s, (900.0, 1000.0), 1.0);
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    open(&mut rt, title);
    (rt, clip)
}

fn open(rt: &mut Runtime<State>, title: &str) {
    let id = rt.state.notes.iter().find(|n| n.title() == title);
    let id = id.expect("the note is in the list").id;
    rt.update(|s, _| s.select(id));
    polled_frames(rt);
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

/// The middle of the `n`th picture on the page, from its line's box.
fn picture(rt: &Runtime<State>, n: usize) -> (f32, f32) {
    let doc = &rt.state.notes.open().editor.doc;
    let (range, _) = doc
        .pills()
        .filter(|(_, id)| super::copy_image::picture(id).is_some())
        .nth(n)
        .expect("a picture");
    let line = rt.text_line("note", range.start).expect("laid out");
    (line.rect[0] + 40.0, line.rect[1] + line.rect[3] / 2.0)
}

fn click(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    polled_frames(rt);
}

fn right_click(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    polled_frames(rt);
}

/// ⌘ and `c`.
fn command(rt: &mut Runtime<State>, c: char) {
    key(rt, Key::Command(c), CMD, 2);
    polled_frames(rt);
}

/// The titles of the menu that's open, and the id of its Copy Image.
fn menu(rt: &Runtime<State>) -> (Vec<String>, Option<String>) {
    let entries = rt.popup_menu().expect("a menu opens").entries();
    let items = entries.iter().filter_map(|e| match e {
        PopupEntry::Item(i) => Some(i),
        _ => None,
    });
    let copy = items.clone().find(|i| i.title() == "Copy Image");
    (
        items.clone().map(|i| i.title().to_owned()).collect(),
        copy.map(|i| i.id().to_owned()),
    )
}

fn png_on(clip: &MemoryClipboard) -> Option<Vec<u8>> {
    Some(clip.content()?.image()?.png().to_vec())
}

#[test]
fn a_click_selects_a_picture_and_copy_puts_its_file_on_the_clipboard() {
    let dir = Folder::new();
    // Wider than the page draws or decodes it.
    let png = landscape_png(2000, 900);
    dir.note("Trip", "Trip\n{0}\nafter\n", &[("sea.png", &png)]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    let at = picture(&rt, 0);
    click(&mut rt, at);
    let ed = &rt.state.notes.open().editor;
    let selected = ed.selected_picture().map(|(_, id)| id);
    assert_eq!(selected, Some("img:Trip.assets/sea.png"));
    assert!(ed.doc.focused);
    command(&mut rt, 'c');
    let content = clip.content().unwrap();
    let copied = content.image().expect("the picture");
    assert!(copied.png() == png, "the file as it is");
    assert_eq!(content.text(), "", "no name for an app to paste instead");
    assert!(content.html().is_none());
    assert_eq!(md(&rt), "Trip\n![sea.png](Trip.assets/sea.png)\nafter\n");
}

#[test]
fn a_selection_with_text_still_copies_the_text() {
    let dir = Folder::new();
    let png = landscape_png(300, 200);
    dir.note("Trip", "Trip\n{0}\nafter\n", &[("sea.png", &png)]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    rt.update(|s, tx| {
        let doc = &mut s.notes.open_mut().editor.doc;
        doc.focused = true;
        doc.set_selection(0, doc.text.len());
        tx.focus("note", false);
    });
    polled_frames(&mut rt);
    command(&mut rt, 'c');
    let content = clip.content().unwrap();
    assert!(content.image().is_none());
    assert!(content.text().starts_with("Trip\n") && content.text().contains("after"));
}

#[test]
fn right_click_on_a_picture_offers_copy_image() {
    let dir = Folder::new();
    let png = landscape_png(300, 200);
    dir.note("Trip", "Trip\n{0}\nafter\n", &[("sea.png", &png)]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    let at = picture(&rt, 0);
    right_click(&mut rt, at);
    let (titles, copy) = menu(&rt);
    let i = titles.iter().position(|t| t == "Copy Image").unwrap();
    assert_eq!(titles[i - 1], "Copy", "{titles:?}");
    assert!(titles[0].starts_with("Ask "), "{titles:?}");
    rt.resolve_popup(copy.as_deref()).unwrap();
    polled_frames(&mut rt);
    assert!(png_on(&clip) == Some(png));
    // On text there's nothing to offer, also right after a picture.
    let line = rt.text_line("note", 1).unwrap().rect;
    right_click(&mut rt, (line[0] + 6.0, line[1] + line[3] / 2.0));
    assert_eq!(menu(&rt).1, None);
}

#[test]
fn a_missing_picture_has_no_copy_image() {
    let dir = Folder::new();
    dir.note("Trip", "Trip\n![gone.png](Trip.assets/gone.png)\n", &[]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    let line = rt.text_line("note", 6).unwrap().rect;
    let at = (line[0] + 30.0, line[1] + line[3] / 2.0);
    right_click(&mut rt, at);
    assert_eq!(menu(&rt).1, None);
    rt.resolve_popup(None).unwrap();
    polled_frames(&mut rt);
    click(&mut rt, at);
    command(&mut rt, 'c');
    assert!(png_on(&clip).is_none());
    let notice = rt.state.attachments.notice.as_deref();
    assert_eq!(
        notice,
        Some("Couldn't copy the picture: its file is missing.")
    );
}

#[test]
fn a_file_that_is_no_picture_copies_nothing_and_says_so() {
    let dir = Folder::new();
    // A PNG's first bytes and nothing after them.
    let mut broken = landscape_png(30, 20);
    broken.truncate(40);
    dir.note("Trip", "Trip\n{0}\n", &[("bad.png", &broken)]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    rt.update(|s, tx| {
        let ed = &mut s.notes.open_mut().editor;
        assert!(ed.select_picture("img:Trip.assets/bad.png", None));
        ed.doc.focused = true;
        tx.focus("note", false);
    });
    polled_frames(&mut rt);
    command(&mut rt, 'c');
    assert!(png_on(&clip).is_none());
    assert!(rt.state.attachments.notice.is_some());
}

/// Frames until the photo's PNG is on the clipboard.
fn wait_for_png(rt: &mut Runtime<State>, clip: &MemoryClipboard) -> Vec<u8> {
    let start = std::time::Instant::now();
    loop {
        polled_frames(rt);
        if let Some(png) = png_on(clip) {
            return png;
        }
        assert!(start.elapsed().as_secs() < 30, "the photo is copied");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_photo_is_copied_as_a_png_at_its_full_size_off_the_main_thread() {
    let dir = Folder::new();
    let photo = jpeg(1800, 40);
    let assets = dir.note("Trip", "Trip\n{0}\nafter\n", &[("photo.jpg", &photo)]);
    dir.note("Other", "Other\n", &[]);
    let (mut rt, clip) = app(&dir.0, "Trip", true);
    clip.set_content(ClipboardContent::new("copied before"));
    let at = picture(&rt, 0);
    right_click(&mut rt, at);
    let copy = menu(&rt).1;
    rt.resolve_popup(copy.as_deref()).unwrap();
    rt.frame(1.0 / 60.0);
    assert_ne!(
        clip.text().as_deref().map(String::as_str),
        Some("copied before"),
        "what was copied before is gone at once"
    );
    let png = wait_for_png(&mut rt, &clip);
    let info = rune::probe_raster(&png, rune::ImageLimits::new()).unwrap();
    assert_eq!(info.encoded_size, [1800, 40], "not the 1600 the page uses");
    let limits = rune::ImageLimits::new();
    let pixels = |b: &[u8]| rune::raster_rgba_contain(b, 1800, 40, limits).unwrap();
    assert!(pixels(&png) == pixels(&photo));
    // Pasted into another note, the photo itself goes in, not the PNG.
    open(&mut rt, "Other");
    rt.update(|s, tx| {
        let doc = &mut s.notes.open_mut().editor.doc;
        doc.focused = true;
        doc.set_caret(doc.text.len());
        tx.focus("note", false);
    });
    polled_frames(&mut rt);
    command(&mut rt, 'v');
    assert!(md(&rt).contains("![photo.jpg](Other.assets/photo.jpg)"));
    let pasted = std::fs::read(dir.0.join("Other.assets/photo.jpg")).unwrap();
    assert_eq!(pasted, photo);
    assert!(assets.join("photo.jpg").exists());
}

#[test]
fn a_see_through_picture_keeps_its_pixels() {
    let rgba: Vec<u8> = (0..7 * 5 * 4).map(|i| (i * 13) as u8).collect();
    let png = super::copy_image::encode_png(7, 5, &rgba).unwrap();
    let limits = rune::ImageLimits::new();
    let back = rune::raster_rgba_contain(&png, 7, 5, limits).unwrap();
    assert_eq!(back, (7, 5, rgba));
    assert!(super::copy_image::encode_png(7, 5, &[0; 8]).is_none());
    assert!(super::copy_image::encode_png(0, 0, &[]).is_none());
}

#[test]
fn a_photo_still_being_copied_leaves_a_newer_copy_alone() {
    let dir = Folder::new();
    let photo = jpeg(1200, 900);
    dir.note("Trip", "Trip\n{0}\nafter\n", &[("photo.jpg", &photo)]);
    let (mut rt, clip) = app(&dir.0, "Trip", true);
    let at = picture(&rt, 0);
    click(&mut rt, at);
    key(&mut rt, Key::Command('c'), CMD, 1);
    assert!(rt.state.attachments.converting.is_some());
    clip.set_content(ClipboardContent::new("newer"));
    let start = std::time::Instant::now();
    while rt.state.attachments.converting.is_some() {
        assert!(start.elapsed().as_secs() < 30);
        polled_frames(&mut rt);
    }
    polled_frames(&mut rt);
    assert_eq!(clip.content().unwrap().text(), "newer");
    assert!(png_on(&clip).is_none());
}

#[test]
fn cut_and_paste_in_one_note_moves_the_picture_without_a_second_file() {
    let dir = Folder::new();
    let png = landscape_png(300, 200);
    let assets = dir.note("Trip", "Trip\n{0}\nafter\n", &[("sea.png", &png)]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    let at = picture(&rt, 0);
    click(&mut rt, at);
    command(&mut rt, 'x');
    assert!(png_on(&clip) == Some(png));
    assert!(!md(&rt).contains("sea.png"), "{}", md(&rt));
    key(&mut rt, Key::Down, Mods::default(), 2);
    key(&mut rt, Key::End, Mods::default(), 2);
    command(&mut rt, 'v');
    assert!(
        md(&rt).ends_with("after\n![sea.png](Trip.assets/sea.png)\n\n"),
        "{}",
        md(&rt)
    );
    assert_eq!(std::fs::read_dir(assets).unwrap().count(), 1);
}

#[test]
fn a_picture_shown_twice_selects_the_one_clicked() {
    let dir = Folder::new();
    let png = landscape_png(300, 100);
    dir.note("Trip", "Trip\n{0}\nbetween\n{0}\n", &[("sea.png", &png)]);
    let (mut rt, _clip) = app(&dir.0, "Trip", false);
    let starts: Vec<usize> = {
        let doc = &rt.state.notes.open().editor.doc;
        doc.pills().map(|(r, _)| r.start).collect()
    };
    assert_eq!(starts.len(), 2);
    for (n, start) in starts.into_iter().enumerate().rev() {
        let at = picture(&rt, n);
        click(&mut rt, at);
        assert_eq!(rt.state.notes.open().editor.doc.range().0, start);
        right_click(&mut rt, at);
        assert_eq!(rt.state.notes.open().editor.doc.range().0, start);
        rt.resolve_popup(None).unwrap();
        polled_frames(&mut rt);
    }
}

/// Presses at `from`, drags to `to` in steps and lets go.
fn drag(rt: &mut Runtime<State>, from: (f32, f32), to: (f32, f32)) {
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    polled_frames(rt);
    for n in 1..=4 {
        let t = n as f32 / 4.0;
        rt.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        polled_frames(rt);
    }
    rt.pointer_up(to.0, to.1);
    polled_frames(rt);
}

#[test]
fn a_drag_down_from_a_picture_selects_the_text_below() {
    let dir = Folder::new();
    let png = landscape_png(300, 100);
    let text = "Trip\n{0}\nafter\nand more\n";
    dir.note("Trip", text, &[("sea.png", &png)]);
    let (mut rt, clip) = app(&dir.0, "Trip", false);
    let from = picture(&rt, 0);
    let doc = &rt.state.notes.open().editor.doc;
    let (after, more) = (doc.text.find("after"), doc.text.find("and more"));
    let line = rt.text_line("note", more.unwrap()).unwrap().rect;
    drag(&mut rt, from, (line[0] + 400.0, line[1] + line[3] / 2.0));
    let ed = &rt.state.notes.open().editor;
    let (a, b) = ed.doc.range();
    assert!(a <= after.unwrap() && b == more.unwrap() + "and more".len());
    assert_eq!(ed.selected_picture(), None);
    command(&mut rt, 'c');
    let copied = clip.content().unwrap().text().to_owned();
    assert!(copied.contains("after\nand more"), "{copied:?}");
}

#[test]
fn a_click_that_moves_a_little_still_selects_the_picture() {
    let dir = Folder::new();
    let png = landscape_png(300, 100);
    dir.note("Trip", "Trip\n{0}\nafter\n", &[("sea.png", &png)]);
    let (mut rt, _clip) = app(&dir.0, "Trip", false);
    let (x, y) = picture(&rt, 0);
    let selected = |rt: &Runtime<State>| {
        let ed = &rt.state.notes.open().editor;
        ed.selected_picture().map(|(_, id)| id.to_owned())
    };
    let sea = Some("img:Trip.assets/sea.png".to_owned());
    drag(&mut rt, (x, y), (x + 2.0, y + 2.0));
    assert_eq!(selected(&rt), sea);
    // And once more on the picture that's selected already, then twice in a row.
    drag(&mut rt, (x, y), (x + 1.0, y));
    assert_eq!(selected(&rt), sea);
    click(&mut rt, (x, y));
    click(&mut rt, (x, y));
    assert_eq!(selected(&rt), sea);
}
