//! Clicks and drags on the empty page under the note's text, as in Notes: a click puts the caret
//! at the end of the note, with Shift it selects up to there, and a drag up into the text selects
//! from the end. Beside the text, or above it, nothing changes.

use rune::{Drag, Phase, Tx};

use crate::state::{State, editor_of};

/// Whether window height `y` is under the note, whose box is `note`.
fn under(note: Option<[f32; 4]>, y: f32) -> bool {
    note.is_some_and(|[_, top, _, h]| y >= top + h)
}

pub fn click(_: &mut State, tx: &mut Tx) {
    let Some(at) = tx.press_point() else {
        return;
    };
    let extend = tx.mods().shift;
    tx.read_layout("note", move |s: &mut State, note, tx: &mut Tx| {
        if under(note, at.window_y) {
            let from = extend.then(|| editor_of(s).doc.anchor);
            select(s, from, None, tx);
        }
    });
}

/// A mouse's drag. A finger scrolls the page.
pub fn drag(s: &mut State, d: &mut Drag, tx: &mut Tx) {
    let [x, y] = d.window_point();
    match d.phase {
        Phase::Down => {
            s.page_drag = None;
            if d.touch() {
                return;
            }
            let extend = d.press_mods().shift;
            tx.read_layout("note", move |s: &mut State, note, _: &mut Tx| {
                if under(note, y) {
                    let doc = &editor_of(s).doc;
                    s.page_drag = Some(if extend { doc.anchor } else { doc.text.len() });
                }
            });
        }
        Phase::Move => {
            let Some(from) = s.page_drag else {
                return;
            };
            tx.read_layout("note", move |s: &mut State, note, tx: &mut Tx| {
                if under(note, y) {
                    return select(s, Some(from), None, tx);
                }
                tx.text_offset_at("note", x, y, move |s: &mut State, to, tx: &mut Tx| {
                    if to.is_some() {
                        select(s, Some(from), to, tx);
                    }
                });
            });
        }
        Phase::Up => s.page_drag = None,
    }
}

/// Selects from byte `from` to byte `to` of the note, or just puts the caret at `to` with no
/// `from`; no `to` is the note's end. The note takes the keys.
fn select(s: &mut State, from: Option<usize>, to: Option<usize>, tx: &mut Tx) {
    let ed = editor_of(s);
    ed.caret_to_end();
    let end = ed.doc.focus;
    let to = to.map_or(end, |at| ed.beside_pill(at));
    ed.doc.set_selection(from.map_or(to, |at| at.min(end)), to);
    crate::back_to_note(s, tx);
}

#[cfg(test)]
#[path = "page_press_tests.rs"]
mod tests;
