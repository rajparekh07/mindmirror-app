//! The card preview: a floating window under an answer that shows the cards its agent built,
//! before any of them is in the note.
//!
//! - An answer's inline cards are drawn here, not in the note. The answer block shrinks to a
//!   line that says how many cards are ready ([`ready_line`]).
//! - Each card sits in its own highlighted frame and works as it will in the note: ticks, typing
//!   and presses (a press goes back to the agent, and its update shows here). Right-click on a
//!   card, or its pencil, opens the agent window to change that card.
//! - Insert under a card puts that card into the note under the ask line, below any cards
//!   already inserted from the answer ([`State::insert_card`]). Insert all puts in every card
//!   left (Keep). Each is one undoable edit, and undo brings the card back here.
//! - The window shows the newest answer with cards waiting, or the one whose Show cards was
//!   pressed. Esc or its close button hides it until the agent shows another card or Show cards
//!   is pressed. It never takes the keyboard from the note, and it steps aside while the agent
//!   window is open.
//!
//! The @agent floating window ([`crate::agent_window`]) is separate: this module only reads
//! whether it is open.

use std::collections::HashMap;

use rune::{Align, El, Side, TextStyle, Tx, col, row, text};

use crate::State;
use crate::ask::{AskId, Status, block};
use crate::editor::Look;

/// The window's key.
pub const KEY: &str = "card-preview";
/// The most of the window's height the cards take before they scroll.
pub const MAX_H: f32 = 520.0;

const SMALL: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0);
const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

/// What the user did with the preview.
#[derive(Clone, Debug, Default)]
pub struct Preview {
    /// Answers whose preview was closed, with how many cards were waiting then: more cards from
    /// the agent open it again.
    pub closed: HashMap<AskId, usize>,
    /// The answer whose Show cards was pressed last, shown before newer ones.
    pub pick: Option<AskId>,
    /// The window's height as last laid out, so the page leaves room to scroll it into view.
    pub height: f32,
}

/// Room the page leaves below its text while a preview shows, so the window under the last
/// answer can be scrolled fully into view: the window's height, the gap above it, and a margin.
pub fn room(s: &State) -> f32 {
    if s.previewing().is_none() {
        return 0.0;
    }
    s.preview.height + GAP + 24.0
}

/// The gap between the window and what it hangs from.
const GAP: f32 = 6.0;

fn number(id: &str) -> u64 {
    id.strip_prefix(crate::ask::PREFIX)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

impl State {
    /// The open note's answers with cards waiting to be inserted, and how many each has. Folded
    /// answers hide theirs.
    pub(crate) fn waiting_cards(&self) -> Vec<(AskId, usize)> {
        let open = self.notes.open();
        self.asks
            .anchors(&open.editor)
            .filter(|(_, id)| self.asks.answers.get(*id).is_some_and(|a| !a.folded))
            .map(|(_, id)| {
                (
                    id.to_owned(),
                    open.ui.cards_of(id, mm_ui::Slot::Inline).len(),
                )
            })
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// The answer the preview shows now, if any. None while an answer in the open note waits
    /// for a permission or a sign-in: mindmirror's own cards for those are never under
    /// agent-drawn content, which could hold a lookalike Allow button. The blocks still say how
    /// many cards are ready.
    pub(crate) fn previewing(&self) -> Option<AskId> {
        if self.agent_window.is_some() || self.trash.shown || self.history_view.is_some() {
            return None;
        }
        if self.preview_held() {
            return None;
        }
        let open: Vec<AskId> = self
            .waiting_cards()
            .into_iter()
            .filter(|(id, n)| self.preview.closed.get(id).is_none_or(|c| n > c))
            .map(|(id, _)| id)
            .collect();
        if let Some(pick) = &self.preview.pick
            && open.contains(pick)
        {
            return Some(pick.clone());
        }
        open.into_iter().max_by_key(|id| number(id))
    }

    /// mindmirror itself is asking the user something in the open note, so no preview shows
    /// over it: an answer waits for a permission, is signing in, failed with Sign in buttons,
    /// or a card in the note (not one in the preview, whose question shows in the preview)
    /// asked to open a link. The preview floats and takes clicks, so it must never sit on top
    /// of one of these.
    pub(crate) fn preview_held(&self) -> bool {
        let note = self.notes.open();
        if let Some((surface, _)) = &note.ui.link {
            let in_preview = self
                .asks
                .anchors(&note.editor)
                .any(|(_, id)| note.ui.cards_of(id, mm_ui::Slot::Inline).contains(surface));
            if !in_preview {
                return true;
            }
        }
        self.asks.anchors(&note.editor).any(|(_, id)| {
            self.asks.answers.get(id).is_some_and(|a| {
                !a.permissions.is_empty()
                    || a.signing_in
                    || (matches!(a.status, Status::Failed { .. }) && !a.sign_in.is_empty())
            })
        })
    }

    /// Show cards on answer `id`'s block. Show cards stays off while [`State::previewing`]
    /// holds the window back for a permission.
    pub(crate) fn show_preview(&mut self, id: &str) {
        self.preview.closed.remove(id);
        self.preview.pick = Some(id.to_owned());
    }

    /// Hides the preview of answer `id` until it has more cards or Show cards is pressed.
    pub(crate) fn close_preview(&mut self, id: &str) {
        let n = self.notes.open().ui.cards_of(id, mm_ui::Slot::Inline).len();
        self.preview.closed.insert(id.to_owned(), n);
        if self.preview.pick.as_deref() == Some(id) {
            self.preview.pick = None;
        }
    }

    /// Insert on card `surface` of answer `id`: the card goes into the note. When it was the
    /// answer's last card and the agent is done, the answer is done too. True when the note
    /// changed.
    pub(crate) fn insert_card(&mut self, id: &str, surface: &str) -> bool {
        let note = self.notes.open_mut();
        if !self.asks.can_insert(id, &note.editor) {
            return false;
        }
        let Some(card) = note.ui.take_for_insert(id, surface) else {
            return false;
        };
        let running = self
            .asks
            .answers
            .get(id)
            .is_some_and(|a| a.status.in_flight() || a.ending);
        let left = note.ui.places.values().any(|a| a == id);
        let done = self
            .asks
            .insert_card(id, &mut note.editor, &card, !running && !left);
        note.ui.sync(&note.editor);
        done
    }

    /// Insert all: every card left, as Keep.
    pub(crate) fn insert_all(&mut self, id: &str) {
        crate::keep_answer(self, id);
        let note = self.notes.open_mut();
        note.ui.sync(&note.editor);
    }
}

/// What the answer block shows in place of its cards while they wait in the preview: how many
/// are ready, and Show cards when the preview is hidden.
pub fn ready_line(s: &State, id: &str, n: usize, look: &Look) -> El {
    let what = if n == 1 {
        "1 card ready to insert".to_owned()
    } else {
        format!("{n} cards ready to insert")
    };
    let mut line = row()
        .key(format!("{id}/ready"))
        .gap(8.0)
        .items_center()
        .child(
            block::quiet(what, look)
                .key(format!("{id}/ready-count"))
                .grow(1.0),
        );
    if s.previewing().as_deref() != Some(id) && !s.preview_held() {
        let show = id.to_owned();
        line = line.child(block::button(
            format!("{id}/show-cards"),
            if n == 1 { "Show card" } else { "Show cards" },
            look,
            move |s: &mut State| s.show_preview(&show),
        ));
    }
    line
}

/// The window, hung under answer `id`'s block: its agent, Insert all and close, then each card
/// in a highlighted frame with Insert under it. `cards` are the drawn cards, in order, with
/// their surface ids.
pub fn view(s: &State, id: &str, cards: Vec<(String, El)>, look: &Look, width: f32) -> El {
    let dark = look.dark;
    let theme = rune::tok::theme(dark);
    let tint = block::accent(dark);
    let face = s.asks.face_of(id);
    let agent = &face.name;
    let n = cards.len();

    let close = {
        let id = id.to_owned();
        row()
            .key("card-preview-close")
            .role("button")
            .label("Close the preview")
            .focusable(true)
            .press_on_return()
            .w(24.0)
            .h(24.0)
            .center()
            .radius(6.0)
            .child(text("×").font(SMALL).color(look.secondary).a11y_hidden())
            .on_press(move |s: &mut State| s.close_preview(&id))
    };
    let insert_all = {
        let id = id.to_owned();
        block::button(
            "card-preview-insert-all".to_owned(),
            "Insert all",
            look,
            move |s: &mut State| s.insert_all(&id),
        )
    };
    let mut head = row()
        .key("head")
        .gap(6.0)
        .items_center()
        .child(face.badge(block::FACE, look).key("card-preview-agent"))
        .child(
            text(if n == 1 {
                "1 card".to_owned()
            } else {
                format!("{n} cards")
            })
            .key("card-preview-count")
            .font(NOTE)
            .color(look.secondary)
            .grow(1.0),
        );
    // One card has its own Insert; Insert all is for two or more.
    if n > 1 {
        head = head.child(insert_all);
    }
    let head = head.child(close);

    let mut list = col().key("cards").w_full().gap(10.0);
    for (i, (surface, drawn)) in cards.into_iter().enumerate() {
        let key = format!("card-preview/{}", mm_ui::render::surface_key(&surface));
        let (ask, sid) = (id.to_owned(), surface.clone());
        let insert = block::button(
            format!("{key}/insert"),
            "Insert",
            look,
            move |s: &mut State| {
                s.insert_card(&ask, &sid);
            },
        )
        .label(format!("Insert card {} of {n}", i + 1));
        let edit = crate::agent_window::edit_button(&surface, look);
        let menu = surface.clone();
        list = list.child(
            col()
                .key(key)
                .role("group")
                .label(format!("Card {} of {n}", i + 1))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(10.0)
                .fill(tint.alpha(if dark { 0.10 } else { 0.05 }))
                .border(1.5, tint.alpha(if dark { 0.55 } else { 0.40 }))
                .child(drawn)
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(col().grow(1.0))
                        .child(edit)
                        .child(insert),
                )
                .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| {
                    crate::copy_card::menu(s, &menu, dark, at, tx)
                }),
        );
    }

    let close_id = id.to_owned();
    col()
        .key(KEY)
        .role("group")
        .label(format!("Cards from {agent}"))
        .w(width)
        .padding(10.0)
        .gap(10.0)
        .radius(12.0)
        .fill(theme.card)
        .border(1.0, look.secondary.alpha(if dark { 0.35 } else { 0.22 }))
        .on_escape(move |s: &mut State, _: &mut Tx| s.close_preview(&close_id))
        // A click between the cards isn't one on the page under them: the caret stays, and the note
        // keeps the keys. The wheel still scrolls the page.
        .on_background_press(crate::back_to_note)
        .wheel_passes_below()
        .child(head)
        .child(
            list.scroll(rune::ScrollSpec::default())
                .max_h(MAX_H)
                .shrink()
                .min_h(0.0),
        )
        .on_layout_tx(|s: &mut State, r: [f32; 4], tx: &mut Tx| {
            if (s.preview.height - r[3]).abs() > 0.5 {
                s.preview.height = r[3];
            } else {
                tx.live_only();
            }
        })
        .anchored_fit(anchor(s, id), Side::Bottom, Align::Start, GAP)
        // Always below its anchor: flipped up it would cover the answer block and its cards.
        .anchored_flip(false)
}

/// What the window hangs from: the last card already inserted under the answer, so inserting
/// never hides the card just put in, else the answer's block.
fn anchor(s: &State, id: &str) -> String {
    let open = s.notes.open();
    crate::ask::cards_below(&open.editor, id)
        .iter()
        .rev()
        .find_map(|pill| match open.ui.kept(pill) {
            Some(Ok(surface)) => Some(mm_ui::render::surface_key(surface)),
            _ => None,
        })
        .unwrap_or_else(|| format!("{id}/block"))
}

#[cfg(test)]
#[path = "card_preview_tests.rs"]
mod tests;
