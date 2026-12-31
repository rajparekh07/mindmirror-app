//! Zooming the note page in the whole app: a pinch over the page, the keys, and what grows.

use rune::{GesturePhase, Key, KeyEvent, KeyPlatform, MagnifyEvent, Mods, Runtime};

use super::*;
use crate::editor::Look;
use crate::notes::Notes;
use crate::test_support::{self, app_window};

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.on_key = Some(on_key);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 60);
}

fn with_text(md: &str) -> State {
    State {
        notes: Notes::from_markdown(&[md]),
        ..State::default()
    }
}

const TEXT: &str = "Zoom\n\nA paragraph long enough to wrap onto a few lines once the page is \
                    zoomed in, the way a real note's text does in Notes on a Mac.\n\n- [ ] a task\n";

fn centre(rt: &Runtime<State>, key: &str) -> (f32, f32) {
    let r = rt.presented(key).expect("drawn").0;
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

/// A whole pinch at `at`: begin, `deltas`, end.
fn pinch(rt: &mut Runtime<State>, at: (f32, f32), deltas: &[f32]) {
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(at.0, at.1)
            .phase(GesturePhase::Began),
    );
    for &d in deltas {
        rt.magnify_event(
            MagnifyEvent::new(d)
                .at(at.0, at.1)
                .phase(GesturePhase::Moved),
        );
        rt.frame(1.0 / 60.0);
    }
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(at.0, at.1)
            .phase(GesturePhase::Ended),
    );
    settle(rt);
}

fn cmd(c: char, shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            shift,
            ..test_support::cmd()
        },
    }
}

fn key(rt: &mut Runtime<State>, ev: KeyEvent) {
    rt.key(ev);
    settle(rt);
}

#[test]
fn pinching_over_the_page_zooms_the_note_and_not_the_sidebar() {
    let mut rt = rt(with_text(TEXT));
    let page_before = rt.presented("page").expect("page").0;
    let side_before = rt.presented("sidebar").expect("sidebar").0;
    let at = centre(&rt, "note");
    pinch(&mut rt, at, &[0.2, 0.2, 0.1]);
    let z = rt.state.zoom.level();
    assert!((z - 1.58).abs() < 0.01, "zoomed to {z}");
    let page = rt.presented("page").expect("page").0;
    assert!(
        page[3] > page_before[3] * 1.4,
        "the note's text grew: {} to {}",
        page_before[3],
        page[3]
    );
    // The text reflows to the page's width rather than running off it.
    assert!((page[2] - page_before[2]).abs() < 0.5, "same width");
    assert_eq!(rt.presented("sidebar").expect("sidebar").0, side_before);
    // Pinching back in shrinks it again.
    pinch(&mut rt, at, &[-0.2, -0.2, -0.04]);
    assert_eq!(rt.state.zoom.level(), 1.0, "landed on actual size");
    let page = rt.presented("page").expect("page").0;
    assert!((page[3] - page_before[3]).abs() < 0.5);
}

#[test]
fn pinching_over_the_sidebar_does_nothing() {
    let mut rt = rt(with_text(TEXT));
    let at = centre(&rt, "list");
    pinch(&mut rt, at, &[0.5]);
    assert_eq!(rt.state.zoom.level(), 1.0);
}

#[test]
fn the_zoom_keys_work_while_typing_and_leave_the_text_alone() {
    let mut rt = rt(with_text(TEXT));
    rt.click("note");
    settle(&mut rt);
    let md = rt.state.notes.open().editor.to_markdown();
    key(&mut rt, cmd('=', false));
    assert_eq!(rt.state.zoom.level(), 1.1);
    key(&mut rt, cmd('+', true));
    assert_eq!(rt.state.zoom.level(), 1.25);
    key(&mut rt, cmd('-', false));
    assert_eq!(rt.state.zoom.level(), 1.1);
    key(&mut rt, cmd('=', false));
    key(&mut rt, cmd('=', false));
    assert_eq!(rt.state.zoom.level(), 1.5);
    key(&mut rt, cmd('0', false));
    assert_eq!(rt.state.zoom.level(), 1.0);
    assert_eq!(
        rt.state.notes.open().editor.to_markdown(),
        md,
        "nothing typed"
    );
}

#[test]
fn every_note_opens_at_the_same_zoom() {
    let s = State {
        notes: Notes::from_markdown(&[TEXT, "Second\n\nAnother note.\n"]),
        ..State::default()
    };
    let mut rt = rt(s);
    key(&mut rt, cmd('=', false));
    key(&mut rt, cmd('=', false));
    assert_eq!(rt.state.zoom.level(), 1.25);
    rt.click("note-1");
    settle(&mut rt);
    assert_eq!(rt.state.zoom.level(), 1.25);
}

#[test]
fn the_history_view_and_settings_dont_zoom() {
    let mut rt = rt(with_text(TEXT));
    rt.state.toggle_history();
    settle(&mut rt);
    assert!(rt.state.history_view.is_some());
    key(&mut rt, cmd('=', false));
    let at = centre(&rt, "main");
    pinch(&mut rt, at, &[0.5]);
    assert_eq!(rt.state.zoom.level(), 1.0);
    rt.state.toggle_history();
    rt.state.open_settings();
    settle(&mut rt);
    key(&mut rt, cmd('=', false));
    assert_eq!(rt.state.zoom.level(), 1.0);
}

/// How tall `key` is drawn.
fn height(rt: &Runtime<State>, key: &str) -> f32 {
    rt.presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
        .0[3]
}

/// A scene's window.
fn scene(name: &str) -> Runtime<State> {
    let (_, set) = scenes::ALL
        .iter()
        .find(|(n, _)| *n == name)
        .expect("the scene");
    let mut s = State::default();
    s.card_images = Some(Rc::new(mm_ui::render::FileImages::new(
        std::sync::Arc::new(|| {}),
    )));
    set(&mut s);
    rt(s)
}

#[test]
fn a_board_zooms_with_the_page() {
    let mut rt = scene("board");
    let before = rt.presented("col-0").expect("a column").0;
    let (card, add) = (height(&rt, "card-0-0"), height(&rt, "col-0/add"));
    key(&mut rt, cmd('=', false));
    key(&mut rt, cmd('=', false));
    key(&mut rt, cmd('=', false));
    assert_eq!(rt.state.zoom.level(), 1.5);
    let column = rt.presented("col-0").expect("a column").0;
    assert!((column[2] - before[2] * 1.5).abs() < 1.0, "the column grew");
    assert!(height(&rt, "card-0-0") > card * 1.2, "its cards grew");
    assert!(height(&rt, "col-0/add") > add * 1.2, "its buttons grew");
    let at = centre(&rt, "card-0-0");
    pinch(&mut rt, at, &[-0.333]);
    assert_eq!(rt.state.zoom.level(), 1.0, "a pinch over it zooms too");
    assert_eq!(rt.presented("col-0").expect("a column").0, before);
    // ⌘F has no text to look through.
    key(&mut rt, cmd('f', false));
    assert!(!rt.state.find.open);
}

#[test]
fn a_page_an_agent_laid_out_shows_its_picture_and_zooms() {
    let mut rt = scene("whole-note");
    let photo = "ui/photo-page/photo";
    let words = "ui/photo-page/words";
    let r = rt.presented(photo).expect("the picture is drawn").0;
    assert!(r[2] > 100.0 && r[3] > 100.0, "at its size: {r:?}");
    let before = height(&rt, words);
    for _ in 0..3 {
        key(&mut rt, cmd('=', false));
    }
    assert!(height(&rt, words) > before * 1.4, "its text grew");
}

#[test]
fn zoomed_answers_and_checkboxes_grow_with_the_text() {
    let look = Look::new(false).zoomed(2.0);
    assert_eq!(look.font(editor::BODY).size, 30.0);
    assert_eq!(look.font(editor::BODY).line_height, 44.0);
    let (w1, a1, d1) = editor::checkbox_box(1.0);
    let (w2, a2, d2) = editor::checkbox_box(2.0);
    assert_eq!((w2, a2, d2), (w1 * 2.0, a1 * 2.0, d1 * 2.0));
    // Out of range zooms are clamped.
    assert_eq!(Look::new(true).zoomed(9.0).zoom, zoom::MAX);
    assert_eq!(Look::new(true).zoomed(f32::NAN).zoom, 1.0);
}

#[test]
fn the_view_menu_has_the_three_zoom_items() {
    let items = zoom_menu();
    let titles: Vec<&str> = items.iter().map(|i| i.title()).collect();
    assert_eq!(titles, ["Actual Size", "Zoom In", "Zoom Out"]);
    for i in &items {
        assert!(
            i.key_equivalent_shortcut().is_some(),
            "{} has its key",
            i.title()
        );
        assert_eq!(i.location(), &rune::MenuLocation::Named("View".into()));
    }
}
