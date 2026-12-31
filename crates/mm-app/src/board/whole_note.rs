//! The Board view of the open note: which agent surface it draws, applying what the agent shows
//! and what the user does on it to the editor, and what is told to the agent about it.

use std::collections::HashMap;

use mm_acp::PromptBlock;
use mm_ui::{Action, BoardEdit, BoardView, Change, ColumnSpec, Scope, Slot, Surface};
use serde_json::{Map, Value, json};

use super::arrange::{arrange, checked, missing};
use super::lines::{doc_of, lines_of};
use super::note::{apply, task_of, view};
use crate::agent_ui::{KEPT, NoteUi};
use crate::editor::Editor;
use crate::editor::markdown::Doc;

/// A note's whole-note view: whether the page shows it, and the agent's last arrangement.
#[derive(Debug, Default)]
pub struct WholeNote {
    /// The page shows the board in place of the text.
    pub showing: bool,
    /// Who last arranged the note, and the note right after: Undo is offered while the note is
    /// still exactly that.
    arranged: Option<(String, Doc)>,
    /// The layout each board last asked for, so the note is arranged again only when the agent
    /// asks for a different one, never because the user moved a card.
    asked: HashMap<String, Vec<ColumnSpec>>,
    /// The agent's name, for the lines that say what it arranged or suggests.
    agent: Option<String>,
}

/// The note's whole-note surface that can be drawn: one the user kept, or one whose answer is
/// still in the note.
pub fn live(ui: &NoteUi) -> Option<&Surface> {
    ui.ui
        .surfaces
        .surfaces()
        .iter()
        .find(|s| s.slot == Slot::WholeNote && (s.owner.0 == KEPT || ui.places.contains_key(&s.id)))
}

/// The board the page shows now, if it shows one.
pub fn showing(ui: &NoteUi) -> Option<&Surface> {
    ui.whole.showing.then(|| live(ui)).flatten()
}

/// The board as the note has it now.
pub fn view_of(ui: &NoteUi, ed: &Editor) -> BoardView {
    let doc = Doc::from_edit(&ed.doc);
    let who = ui
        .whole
        .arranged
        .as_ref()
        .filter(|(_, after)| *after == doc)
        .map(|(who, _)| who.clone());
    let lines = lines_of(&doc);
    let mut v = view(&lines, who);
    // What the agent's layout names that the note doesn't have, offered for the user to add.
    if let Some((spec, by)) = live(ui)
        .filter(|s| s.owner.0 != KEPT)
        .and_then(|s| ui.whole.asked.get(&s.id))
        .zip(ui.whole.agent.as_ref())
    {
        let (columns, cards) = missing(&lines, spec);
        for (col, c) in v.columns.iter_mut().zip(cards) {
            col.suggested = c;
        }
        if !columns.is_empty() || v.columns.iter().any(|c| !c.suggested.is_empty()) {
            v.suggested_by = Some(by.clone());
        }
        v.suggested_columns = columns;
    }
    v
}

/// After an agent's `ui_show`: a new whole-note view opens in place of the page, and a layout
/// the agent asked for rearranges the note's own cards (never adding text) while the board is
/// open, as one edit with an Undo line. `who` names the agent.
pub fn shown(ui: &mut NoteUi, ed: &mut Editor, who: &str, changes: &[Change]) -> bool {
    let opened = changes.iter().any(|c| {
        matches!(c, Change::Created { surface_id }
            if ui.ui.surfaces.get(surface_id).is_some_and(|s| s.slot == Slot::WholeNote))
    });
    if opened {
        ui.whole.showing = true;
    }
    let who = if who.trim().is_empty() {
        "The agent"
    } else {
        who
    };
    ui.whole.agent = Some(who.to_owned());
    let Some(surface) = live(ui) else {
        return opened;
    };
    // Not while the user is in the text: a layout never moves lines under their caret.
    if surface.owner.0 == KEPT || !ui.whole.showing {
        return opened;
    }
    let id = surface.id.clone();
    // A layout over the limits is ignored, not cut down.
    let Some(spec) = mm_ui::board::requested_columns(surface).and_then(|s| checked(&s)) else {
        ui.whole.asked.remove(&id);
        return opened;
    };
    if ui.whole.asked.get(&id) == Some(&spec) {
        return opened;
    }
    ui.whole.asked.insert(id, spec.clone());
    let lines = lines_of(&Doc::from_edit(&ed.doc));
    let Some(new) = arrange(&lines, &spec, false) else {
        return true;
    };
    if ed.replace_doc(doc_of(&new)) {
        ui.whole.arranged = Some((who.to_owned(), Doc::from_edit(&ed.doc)));
    }
    true
}

/// Writes the user's change on the board into the note. True when the note changed.
pub fn edit(ui: &mut NoteUi, ed: &mut Editor, edit: &BoardEdit) -> bool {
    let doc = Doc::from_edit(&ed.doc);
    match edit {
        BoardEdit::UndoArrange => {
            let still = ui
                .whole
                .arranged
                .as_ref()
                .is_some_and(|(_, after)| *after == doc);
            ui.whole.arranged = None;
            if !still {
                return false;
            }
            ed.doc.undo();
            true
        }
        BoardEdit::UseLayout => {
            let Some(spec) = live(ui).and_then(|s| ui.whole.asked.get(&s.id)).cloned() else {
                return false;
            };
            match arrange(&lines_of(&doc), &spec, true) {
                Some(new) => {
                    let changed = ed.replace_doc(doc_of(&new));
                    if changed {
                        ui.whole.arranged = None;
                    }
                    changed
                }
                None => false,
            }
        }
        BoardEdit::Check { card } => match task_of(&lines_of(&doc), card) {
            Some(id) => ed.toggle_task(&id),
            None => false,
        },
        other => match apply(&lines_of(&doc), other, ed.next_task_number()) {
            Some(new) => ed.replace_doc(doc_of(&new)),
            None => false,
        },
    }
}

/// The turn a change on the board sends to its agent, when the board has an `action`: what
/// the user did in words, and the A2UI `userAction` with the change and the board as it is now.
pub fn prompt(
    surface: &Surface,
    edit: &BoardEdit,
    before: &BoardView,
    after: &BoardView,
) -> Option<Vec<PromptBlock>> {
    let Action::Event { name, context, .. } = mm_ui::board::board_action(surface)? else {
        return None;
    };
    let scope = Scope::root(&surface.data_model);
    let mut ctx = Map::new();
    for (k, v) in context {
        ctx.insert(k.clone(), scope.value(v).unwrap_or(Value::Null));
    }
    let title = |v: &BoardView, i: usize| v.columns.get(i).map(|c| c.title.clone());
    let (said, change) = describe(edit, before, &title);
    ctx.insert("change".into(), change);
    ctx.insert(
        "board".into(),
        Value::Array(
            after
                .columns
                .iter()
                .map(|c| {
                    json!({
                        "title": c.title,
                        "cards": c.cards.iter().map(|k| k.text.clone()).collect::<Vec<_>>(),
                    })
                })
                .collect(),
        ),
    );
    let event = json!({"version": "1.0", "userAction": {
        "name": name,
        "surfaceId": surface.id,
        "sourceComponentId": "root",
        "timestamp": crate::agent_ui::timestamp(),
        "context": ctx,
    }});
    let pretty = serde_json::to_string_pretty(&event).unwrap_or_else(|_| event.to_string());
    Some(vec![PromptBlock::Text(format!(
        "{said}\n\nYour board sent this A2UI event:\n\n```json\n{pretty}\n```\n\nmindmirror has already written the change into the note. If you send the board's columns again, send them as they are now, or you will undo what I did. Answer in a line or two."
    ))])
}

/// The change in words, and as the event's `change`.
fn describe(
    edit: &BoardEdit,
    before: &BoardView,
    title: &dyn Fn(&BoardView, usize) -> Option<String>,
) -> (String, Value) {
    let quote = |s: &str| format!("\u{201c}{s}\u{201d}");
    let kind = edit.name();
    match edit {
        BoardEdit::Move {
            card,
            column,
            index,
            ..
        } => {
            let from = title(before, card.column).unwrap_or_default();
            let to = title(before, *column).unwrap_or_default();
            let said = if card.column == *column {
                format!("I moved {} within {to} on your board.", quote(&card.text))
            } else {
                format!(
                    "I moved {} from {from} to {to} on your board.",
                    quote(&card.text)
                )
            };
            let in_to = before.columns.get(*column).map_or(0, |c| c.cards.len());
            let mut at = (*index).min(in_to);
            if card.column == *column && at > card.card {
                at -= 1;
            }
            (
                said,
                json!({"kind": kind, "card": card.text, "from": from, "to": to, "index": at}),
            )
        }
        BoardEdit::Add { column, text, .. } => {
            let to = title(before, *column).unwrap_or_default();
            (
                format!("I added {} to {to} on your board.", quote(text)),
                json!({"kind": kind, "card": text, "to": to}),
            )
        }
        BoardEdit::Edit { card, text } => (
            format!(
                "I changed {} to {} on your board.",
                quote(&card.text),
                quote(text)
            ),
            json!({"kind": kind, "card": text, "was": card.text, "column": title(before, card.column)}),
        ),
        BoardEdit::Check { card } => {
            let was = before
                .columns
                .get(card.column)
                .and_then(|c| c.cards.get(card.card))
                .and_then(|c| c.done)
                .unwrap_or(false);
            (
                format!(
                    "I {} {} on your board.",
                    if was { "unticked" } else { "ticked" },
                    quote(&card.text)
                ),
                json!({"kind": kind, "card": card.text, "done": !was, "column": title(before, card.column)}),
            )
        }
        BoardEdit::AddColumn { title } => (
            format!("I added the column {} to your board.", quote(title)),
            json!({"kind": kind, "column": title}),
        ),
        BoardEdit::Rename { old, title, .. } => (
            format!("I renamed the column {} to {}.", quote(old), quote(title)),
            json!({"kind": kind, "column": title, "was": old}),
        ),
        BoardEdit::UndoArrange => (
            "I undid your arrangement of the note.".to_string(),
            json!({"kind": kind}),
        ),
        BoardEdit::UseLayout => (
            "I added the columns you suggested and arranged the note into them.".to_string(),
            json!({"kind": kind, "columns": before.suggested_columns}),
        ),
    }
}

/// A kept board as the note stores it: no layout to apply and no agent to tell, so it shows
/// the note as it is.
pub fn kept_snapshot(ui: &mm_ui::UiState, surface: &Surface) -> Option<Value> {
    // The UI's own snapshot: what the user changed.
    let mut snap = ui.snapshot(&surface.id)?;
    if surface.slot != Slot::WholeNote {
        return Some(snap);
    }
    if let Some(create) = snap.get_mut("createSurface").and_then(Value::as_object_mut) {
        create.insert("dataModel".into(), json!({}));
        create.remove("sendDataModel");
        if let Some(Value::Array(components)) = create.get_mut("components") {
            for c in components.iter_mut().filter_map(Value::as_object_mut) {
                if c.get("component").and_then(Value::as_str) == Some("Board") {
                    c.remove("columns");
                    c.remove("action");
                }
            }
        }
    }
    Some(snap)
}
