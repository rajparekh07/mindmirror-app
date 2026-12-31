//! How tall each waiting answer is on the page. Rune can measure an answer's block itself, but then
//! it lays out the note's whole text twice, which is slow to do on every key in a long note. So
//! while someone types, an answer that looks as it did in the last frame is given the height it
//! had there. In every other frame Rune measures it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use rune::Tx;

use super::{Answer, AskId};
use crate::state::State;

/// An answer as it was last drawn.
pub(super) struct Drawn {
    /// A hash of all its height depends on.
    look: u64,
    /// It was given its height then, not measured.
    given: bool,
    /// The height Rune measured, with the space around the block. Read when the next frame is
    /// one of typing.
    pub(super) height: Option<f32>,
    /// The block's own height, which says whether that still fits.
    pub(super) block: f32,
}

/// The heights of the open note's answers.
#[derive(Default)]
pub struct Heights {
    /// The open note's text, as of the last frame.
    text: RefCell<String>,
    /// This frame draws new text.
    typed: Cell<bool>,
    pub(super) drawn: RefCell<HashMap<AskId, Drawn>>,
}

impl Heights {
    /// Every frame, before it's drawn, with the open note's text: whether it changed, and if so
    /// how tall the answers were in the frame before.
    pub fn frame(&self, text: &str, tx: &mut Tx) {
        let mut drawn = self.drawn.borrow_mut();
        let typed = !drawn.is_empty() && *self.text.borrow() != text;
        self.typed.set(typed);
        if !typed {
            return;
        }
        text.clone_into(&mut self.text.borrow_mut());
        for (id, d) in drawn.iter_mut() {
            if !d.given {
                d.height = None;
                read(tx, id, space_key(id), |d, h| d.height = Some(h));
                read(tx, id, block_key(id), |d, h| d.block = h);
            } else {
                // It changed after all, as with a font that loaded late: measured again.
                read(tx, id, block_key(id), |d, h| {
                    if (d.block - h).abs() > 0.5 {
                        d.height = None;
                    }
                });
            }
        }
    }

    /// The height to give answer `id`: the one it had, if this frame draws typing and the answer
    /// just as it was: `a`, and in `rest` whatever else its height depends on. `None` when it has
    /// to be measured.
    pub fn known(&self, id: &str, a: &Answer, rest: impl Hash) -> Option<f32> {
        let mut h = DefaultHasher::new();
        rest.hash(&mut h);
        look_of(a, &mut h);
        let look = h.finish();
        let mut drawn = self.drawn.borrow_mut();
        let d = drawn.entry(id.to_owned()).or_insert(Drawn {
            look,
            given: false,
            height: None,
            block: 0.0,
        });
        if d.look != look {
            // A frame can be built more than once: the next time it isn't known either.
            (d.look, d.height) = (look, None);
        }
        let height = d.height.filter(|_| self.typed.get());
        d.given = height.is_some();
        height
    }
}

/// Hashes what answer `a` looks like. Every field is named, so a new one has to be sorted into
/// those that show and those that don't.
fn look_of(a: &Answer, h: &mut DefaultHasher) {
    let Answer {
        body,
        status,
        folded,
        activity,
        notes,
        queued,
        has_ui,
        proposed,
        edited,
        answered,
        new_cards,
        lent,
        only_card,
        show_text,
        continued,
        ending,
        permissions,
        always,
        shown_in_full,
        allowed,
        full_access,
        sign_in,
        signing_in,
        setup,
        // `body` as the editor has it.
        view: _,
        // What was asked, and where the answer goes.
        thread: _,
        prompt: _,
        prompt_line: _,
        edits_first: _,
        held: _,
        after_tool: _,
        own_line: _,
    } = a;
    body.hash(h);
    // Short, or empty in an answer that's done.
    let flags = (
        folded, queued, has_ui, proposed, edited, answered, new_cards,
    );
    let more = (show_text, continued, ending, signing_in, setup, full_access);
    format!("{flags:?}{more:?}{status:?}{activity:?}{notes:?}{lent:?}{only_card:?}").hash(h);
    format!("{permissions:?}{always:?}{shown_in_full:?}{allowed:?}{sign_in:?}").hash(h);
}

/// Hands `f` how tall the element `key` of answer `id` was laid out. As drawn it can still be on
/// its way there.
fn read(tx: &mut Tx, id: &str, key: String, f: fn(&mut Drawn, f32)) {
    let id = id.to_owned();
    tx.read_layout(key, move |s: &mut State, at, _| {
        let mut drawn = s.asks.heights.drawn.borrow_mut();
        match at {
            Some([.., h]) => {
                if let Some(d) = drawn.get_mut(&id) {
                    f(d, h);
                }
            }
            None => drop(drawn.remove(&id)),
        }
    });
}

/// The key of answer `id`'s block.
pub fn block_key(id: &str) -> String {
    format!("{id}/block")
}

/// The key of answer `id`'s block and the space around it.
pub fn space_key(id: &str) -> String {
    format!("{id}/space")
}
