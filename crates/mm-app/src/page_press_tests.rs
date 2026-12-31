use rune::{Mods, PhysicalInput, Runtime};

use super::*;
use crate::editor::Editor;
use crate::test_support::{app_window, polled_frames, typ};

/// The window on one note with `text`.
fn opened(text: &str) -> Runtime<State> {
    let mut s = State::default();
    s.notes.open_mut().editor = Editor::from_markdown(text);
    let mut rt = app_window(s, (1000.0, 680.0), 1.0);
    polled_frames(&mut rt);
    rt
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

fn selected(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.doc.selected().to_string()
}

/// Presses at `down` and lets go at `up`, moving there in steps.
fn drag_to(rt: &mut Runtime<State>, down: (f32, f32), up: (f32, f32)) {
    rt.pointer_move(down.0, down.1);
    rt.pointer_down(down.0, down.1);
    for i in 1..=4 {
        let k = i as f32 / 4.0;
        rt.pointer_move(down.0 + (up.0 - down.0) * k, down.1 + (up.1 - down.1) * k);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(up.0, up.1);
    polled_frames(rt);
}

fn note(rt: &Runtime<State>) -> [f32; 4] {
    rt.presented("note").expect("the note").0
}

#[test]
fn a_drag_from_under_the_text_selects_from_the_end() {
    let mut rt = opened("Shopping\nmilk");
    let [x, y, _, _] = note(&rt);
    drag_to(&mut rt, (x + 300.0, 600.0), (x + 1.0, y + 34.0));
    assert_eq!(selected(&rt), "milk");
    typ(&mut rt, "eggs", 1);
    assert_eq!(md(&rt), "Shopping\neggs\n");
    assert_eq!(rt.state.page_drag, None);
}

/// Up and back down again: nothing is selected, and what's typed next goes to the end.
#[test]
fn a_drag_that_stays_under_the_text_puts_the_caret_at_the_end() {
    let mut rt = opened("Shopping\nmilk");
    let [x, ..] = note(&rt);
    drag_to(&mut rt, (x + 300.0, 500.0), (x + 100.0, 600.0));
    typ(&mut rt, "!", 1);
    assert_eq!(md(&rt), "Shopping\nmilk!\n");
}

#[test]
fn a_drag_that_starts_beside_the_text_selects_nothing() {
    let mut rt = opened("Shopping\nmilk");
    let [x, y, _, _] = note(&rt);
    drag_to(&mut rt, (x - 20.0, y + 5.0), (x + 100.0, y + 30.0));
    assert_eq!(selected(&rt), "");
}

#[test]
fn a_shift_click_under_the_text_selects_to_the_end() {
    let mut rt = opened("Shopping\nmilk");
    rt.update(|s, tx| {
        editor_of(s).doc.set_caret("Shop".len());
        crate::back_to_note(s, tx);
    });
    polled_frames(&mut rt);
    let [x, ..] = note(&rt);
    rt.physical_input(PhysicalInput::Modifiers(Mods {
        shift: true,
        ..Mods::default()
    }));
    drag_to(&mut rt, (x + 300.0, 600.0), (x + 300.0, 600.0));
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    assert_eq!(selected(&rt), "ping\nmilk");
}

/// The card preview floats over the page: a click between its cards isn't one on the page.
#[test]
fn a_click_in_the_card_preview_leaves_the_caret() {
    let mut s = State::default();
    let (_, set) = crate::scenes::ALL
        .iter()
        .find(|(name, _)| *name == "cards-preview")
        .expect("the scene");
    set(&mut s);
    let doc = &mut editor_of(&mut s).doc;
    doc.set_caret(0);
    doc.focused = true;
    let mut rt = app_window(s, (1100.0, 900.0), 1.0);
    polled_frames(&mut rt);
    let [x, y, w, _] = rt.presented("card-preview").expect("the preview").0;
    drag_to(&mut rt, (x + w / 2.0, y + 4.0), (x + w / 2.0, y + 4.0));
    let doc = |rt: &Runtime<State>| rt.state.notes.open().editor.doc.clone();
    assert_eq!((doc(&rt).anchor, doc(&rt).focus), (0, 0));
    typ(&mut rt, "kept", 1);
    assert!(doc(&rt).text.starts_with("kept"), "{}", doc(&rt).text);
}

/// A finger that moves over the empty page scrolls a long note; it doesn't select.
#[test]
fn a_finger_under_the_text_scrolls_the_page() {
    let mut rt = opened(&"One more line\n".repeat(60));
    rt.wheel(700.0, 400.0, -4000.0);
    crate::test_support::settle(&mut rt, 60);
    polled_frames(&mut rt);
    let [_, top, _, h] = note(&rt);
    let at = top + h + 10.0;
    assert!(at < 680.0, "the page's end shows: {at}");
    rt.touch(1, rune::TouchPhase::Started, 700.0, at, 0.0);
    for i in 1..=5u8 {
        let y = at + 40.0 * f32::from(i);
        let time = 0.02 * f64::from(i);
        rt.touch(1, rune::TouchPhase::Moved, 700.0, y, time);
        rt.frame(1.0 / 60.0);
    }
    rt.touch(1, rune::TouchPhase::Ended, 700.0, at + 200.0, 0.2);
    polled_frames(&mut rt);
    assert_eq!(selected(&rt), "");
    assert!(note(&rt)[1] > top + 50.0, "scrolled: {}", note(&rt)[1]);
}
