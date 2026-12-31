//! An animating Canvas in the window: its script's `onFrame` steps it with no input, through
//! the app's own poll, and nothing animates or wakes while the window is hidden.

use std::rc::Rc;
use std::sync::Arc;

use rune::Runtime;

use super::*;
use crate::test_support::app_window;

fn rt() -> Runtime<State> {
    let mut s = State::default();
    crate::in_memory(&mut s);
    crate::scenes::snowed(&mut s);
    let images = mm_ui::render::FileImages::new(Arc::new(|| {}));
    images.wait_for_svgs(true);
    s.card_images = Some(Rc::new(images));
    let mut rt = app_window(s, (1100.0, 900.0), 1.0);
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

/// The snow scene's clock, in milliseconds.
fn clock(rt: &Runtime<State>) -> f64 {
    rt.state
        .notes
        .open()
        .ui
        .ui
        .canvas_state("snow", "root")
        .and_then(|s| s["t"].as_f64())
        .unwrap_or(-1.0)
}

/// Frames as the window runs them, about one a display refresh, with no input at all.
fn run_for(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        std::thread::sleep(mm_ui::render::FRAME_GAP);
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn an_animating_canvas_moves_with_no_input() {
    let mut rt = rt();
    run_for(&mut rt, 5);
    let before = clock(&rt);
    assert!(before >= 0.0, "the script runs");
    run_for(&mut rt, 10);
    let after = clock(&rt);
    assert!(
        after > before,
        "its clock moved on by itself: {before} then {after}"
    );
    assert!(rt.next_wake().is_some(), "it asks for the next frame");
    let pixels = rt.state.notes.open().ui.ui.canvas_pixels("snow", "root");
    assert!(pixels.is_some_and(|p| p.size() != (0, 0)), "it's drawn");
}

#[test]
fn a_hidden_window_animates_nothing() {
    let mut rt = rt();
    run_for(&mut rt, 5);
    rt.set_live_visible(false);
    run_for(&mut rt, 2);
    let hidden = clock(&rt);
    run_for(&mut rt, 10);
    assert_eq!(clock(&rt), hidden, "nothing ran while hidden");
    rt.set_live_visible(true);
    run_for(&mut rt, 10);
    assert!(clock(&rt) > hidden, "it goes on once the window shows");
}

#[test]
fn a_folded_answer_stops_its_animation() {
    let mut s = State::default();
    crate::in_memory(&mut s);
    let ask = crate::scenes::snowed(&mut s);
    let images = mm_ui::render::FileImages::new(Arc::new(|| {}));
    images.wait_for_svgs(true);
    s.card_images = Some(Rc::new(images));
    let mut rt = app_window(s, (1100.0, 900.0), 1.0);
    rt.poll = Some(poll);
    rt.frame(0.0);
    run_for(&mut rt, 5);
    assert!(rt.state.notes.open().ui.ui.canvas_frame_due().is_some());
    rt.state.asks.toggle_fold(&ask);
    rt.invalidate();
    run_for(&mut rt, 3);
    let folded = clock(&rt);
    assert!(
        rt.state.notes.open().ui.ui.canvas_frame_due().is_none(),
        "folded, it asks for no frames"
    );
    run_for(&mut rt, 10);
    assert_eq!(clock(&rt), folded, "nothing ran while folded");
    rt.state.asks.toggle_fold(&ask);
    rt.invalidate();
    run_for(&mut rt, 10);
    assert!(clock(&rt) > folded, "unfolded, it goes on");
}
