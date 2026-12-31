//! No edit the person makes takes a prompt that's out of sight. A key or a menu item can delete
//! more than what's beside the caret (a word, a line, at several carets at once), and Rune has no
//! hook that can refuse an edit. So the text as it was is kept just before Rune changes it
//! ([`Asks::before_edit`]), and looked at right after ([`Asks::after_edit`]), before it is drawn
//! or saved. An edit that took any of a hidden prompt is taken back whole, and the prompt shows,
//! so the same key again deletes what can be seen.

use rune::{Caret, TextEdit};

use super::{AskId, Asks};
use crate::editor::{Editor, line_range};

/// The note's text before an edit, and the prompts hidden in it.
pub(super) struct Before {
    doc: TextEdit,
    prompts: Vec<(AskId, String)>,
}

impl Asks {
    /// The person may be about to edit the open note, `ed`. Checks the edit before it too, as
    /// one frame can bring several.
    pub fn before_edit(&mut self, ed: &mut Editor) {
        self.after_edit(ed);
        let drawn = self.hidden_drawn.borrow();
        if drawn.is_empty() {
            return;
        }
        let prompts: Vec<_> = drawn
            .iter()
            .filter_map(|id| {
                let r = self.prompt_range(id, ed)?;
                Some((id.clone(), ed.doc.text[r].to_owned()))
            })
            .collect();
        drop(drawn);
        if !prompts.is_empty() {
            self.before = Some(Before {
                doc: ed.doc.clone(),
                prompts,
            });
        }
    }

    /// Takes back the edit made since [`Asks::before_edit`] if it took a hidden prompt, and
    /// shows that prompt. True when it did.
    pub fn after_edit(&mut self, ed: &mut Editor) -> bool {
        let Some(before) = self.before.take() else {
            return false;
        };
        if before.doc.text == ed.doc.text || !before.doc.same_model(&ed.doc) {
            return false;
        }
        let gone: Vec<AskId> = before
            .prompts
            .iter()
            .filter(|(id, prompt)| took(&before.doc, &ed.doc, id, prompt))
            .map(|(id, _)| id.clone())
            .collect();
        // Undo and Redo go back to what was there before: Redo of Keep takes the prompt again.
        if gone.is_empty() || is_undo_or_redo(&before.doc, &ed.doc) {
            return false;
        }
        let focused = ed.doc.focused;
        ed.doc = before.doc;
        ed.doc.focused = focused;
        let carets = ed.doc.carets();
        self.shown.retain(|(id, _)| !gone.contains(id));
        self.shown
            .extend(gone.into_iter().map(|id| (id, carets.clone())));
        true
    }

    /// mindmirror itself is changing the note, as Keep and Discard do, so what goes is meant to.
    pub(super) fn not_the_person(&mut self) {
        self.before = None;
    }

    /// Whether answer `id`'s prompt shows since an edit would have taken it: until the caret
    /// moves off its line, which starts at `start`.
    pub(super) fn shown_since_edit(&self, id: &str, start: usize, ed: &Editor) -> bool {
        let Some((_, at)) = self.shown.iter().find(|(shown, _)| shown == id) else {
            return false;
        };
        let line = line_range(&ed.doc.text, start);
        let now = ed.doc.carets();
        now == *at
            || now
                .iter()
                .any(|c| line.start <= c.focus && c.focus <= line.end)
    }

    /// Forgets the prompts shown since an edit once the caret has left them.
    pub fn hide_left_prompts(&mut self, ed: &Editor) {
        let mut shown = std::mem::take(&mut self.shown);
        self.shown = shown.clone();
        shown.retain(|(id, _)| {
            self.prompt_range(id, ed)
                .is_some_and(|r| self.shown_since_edit(id, r.start, ed))
        });
        self.shown = shown;
    }
}

/// The prompts shown since an edit would have taken them, with the carets then.
pub(super) type Shown = Vec<(AskId, Vec<Caret>)>;

/// Whether the edit from `before` to `now` took any of `prompt`, which answer `id` stands in
/// for: it isn't before the answer's mark any more, or, with the mark gone too, isn't in the
/// note as often as it was.
fn took(before: &TextEdit, now: &TextEdit, id: &str, prompt: &str) -> bool {
    match now.pills().find(|(_, p)| *p == id) {
        Some((mark, _)) => !now.text[..mark.start].ends_with(prompt),
        None => now.text.matches(prompt).count() < before.text.matches(prompt).count(),
    }
}

fn is_undo_or_redo(before: &TextEdit, now: &TextEdit) -> bool {
    let (mut undone, mut redone) = (before.clone(), before.clone());
    undone.undo();
    redone.redo();
    now.text == undone.text || now.text == redone.text
}
