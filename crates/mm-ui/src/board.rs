//! The Board in the whole-note view: what it shows, what the user can change, and the layout
//! an agent asks for.
//!
//! The board is the note's own text, so this crate doesn't decide what's in it. The app reads
//! the note into a [`BoardView`] each frame and draws it with [`crate::render::board`]; what the
//! user does comes back as a [`BoardEdit`] in a [`crate::UiEvent::Board`], for the app to write
//! into the note. [`requested_columns`] reads the layout an agent asked for from its Board's
//! `columns`, worked out against the surface's data model.

use serde_json::Value;

use crate::eval::{Scope, as_text};
use crate::{Action, BoardColumns, Kind, Surface};

/// Most columns a board draws, and most cards per column. A note with more shows the first
/// ones; nothing is lost from the note.
pub const MAX_COLUMNS: usize = 24;
pub const MAX_CARDS: usize = 300;

/// The board as the note has it now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoardView {
    pub columns: Vec<ViewColumn>,
    /// Who last arranged the note to match their board, when that can still be undone in one
    /// step: "Claude arranged this note as a board. Undo".
    pub arranged_by: Option<String>,
    /// The agent whose layout asks for more than the note has, and the columns it names that
    /// the note doesn't have yet. The board offers them; nothing is added until the user says.
    pub suggested_by: Option<String>,
    pub suggested_columns: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewColumn {
    pub title: String,
    pub cards: Vec<ViewCard>,
    /// Cards the agent's layout puts here that the note doesn't have: offered, not written.
    pub suggested: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewCard {
    /// The card's first line as plain text, without its checkbox.
    pub text: String,
    /// `Some` for a task: whether it's done.
    pub done: Option<bool>,
    /// Lines under the item that move with it (nested items, notes).
    pub more: usize,
    /// The text can be edited on the board. Lines holding an image, a file, a kept card or an
    /// answer can't be: retyping them would drop what they hold.
    pub editable: bool,
}

/// A card on the board, by column and position, with its text when the view was drawn. The
/// app checks the text before changing anything, so a drag that started on an older view of
/// the note can't move the wrong line.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CardAt {
    pub column: usize,
    pub card: usize,
    pub text: String,
}

/// Something the user changed on the board.
#[derive(Debug, Clone, PartialEq)]
pub enum BoardEdit {
    /// Moved a card to column `column`, titled `title` when drawn, before the card now at
    /// `index` there (the end when `index` is the column's length). Indices count the cards as
    /// drawn before the move.
    Move {
        card: CardAt,
        column: usize,
        title: String,
        index: usize,
    },
    /// Added a card at the end of column `column`, titled `title` when the board was drawn.
    Add {
        column: usize,
        title: String,
        text: String,
    },
    /// Changed a card's text.
    Edit { card: CardAt, text: String },
    /// Ticked or unticked a task card.
    Check { card: CardAt },
    /// Added a column at the end.
    AddColumn { title: String },
    /// Renamed column `column`, whose title was `old`.
    Rename {
        column: usize,
        old: String,
        title: String,
    },
    /// Pressed Undo on the "arranged" line: take back the agent's arrangement.
    UndoArrange,
    /// Pressed "Add them" on the agent's suggested columns: add them as headings and arrange
    /// the note's cards into them.
    UseLayout,
}

impl BoardEdit {
    /// The `change` name the agent sees in the event.
    pub fn name(&self) -> &'static str {
        match self {
            BoardEdit::Move { .. } => "moveCard",
            BoardEdit::Add { .. } => "addCard",
            BoardEdit::Edit { .. } => "editCard",
            BoardEdit::Check { .. } => "checkCard",
            BoardEdit::AddColumn { .. } => "addColumn",
            BoardEdit::Rename { .. } => "renameColumn",
            BoardEdit::UndoArrange => "undoArrange",
            BoardEdit::UseLayout => "useLayout",
        }
    }
}

/// A column an agent asked for: its key, title and cards (key and text), in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnSpec {
    pub key: String,
    pub title: String,
    pub cards: Vec<CardSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSpec {
    pub key: String,
    pub text: String,
}

/// The surface's Board, when its root is one.
pub fn board_of(surface: &Surface) -> Option<&crate::Board> {
    match &surface.root()?.kind {
        Kind::Board(b) => Some(b),
        _ => None,
    }
}

/// The Board's `action`, when it has one.
pub fn board_action(surface: &Surface) -> Option<&Action> {
    board_of(surface)?.action.as_ref()
}

/// The layout the surface's Board asks for: `None` when it has no `columns` (show the note as
/// it is) or isn't a Board. Titles and texts that are empty, or bound to data that isn't there,
/// are left out, and so is a bound value that isn't an array of columns.
pub fn requested_columns(surface: &Surface) -> Option<Vec<ColumnSpec>> {
    let board = board_of(surface)?;
    let scope = Scope::root(&surface.data_model);
    let cols = match board.columns.as_ref()? {
        BoardColumns::Literal(cols) => cols
            .iter()
            .filter_map(|c| {
                let title = clean(&scope.string(&c.title)?)?;
                let cards = c
                    .cards
                    .iter()
                    .filter_map(|card| {
                        Some(CardSpec {
                            key: card.key.clone(),
                            text: clean(&scope.string(&card.text)?)?,
                        })
                    })
                    .collect();
                Some(ColumnSpec {
                    key: c.key.clone(),
                    title,
                    cards,
                })
            })
            .collect(),
        BoardColumns::Path(p) => match scope.get(p) {
            Some(Value::Array(items)) => items.iter().filter_map(column_from_value).collect(),
            _ => return Some(Vec::new()),
        },
    };
    Some(cols)
}

fn column_from_value(v: &Value) -> Option<ColumnSpec> {
    let key = v.get("key").and_then(as_text)?;
    let title = clean(&v.get("title").and_then(as_text)?)?;
    let cards = match v.get("cards") {
        Some(Value::Array(cs)) => cs
            .iter()
            .filter_map(|c| {
                Some(CardSpec {
                    key: c.get("key").and_then(as_text)?,
                    text: clean(&c.get("text").and_then(as_text)?)?,
                })
            })
            .collect(),
        _ => Vec::new(),
    };
    Some(ColumnSpec { key, title, cards })
}

/// One line of plain text: line breaks and control characters become spaces, runs of spaces
/// one, and the ends are trimmed. `None` when nothing is left.
pub fn clean(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_makes_one_trimmed_line() {
        assert_eq!(clean("  a\n b\t\tc  ").as_deref(), Some("a b c"));
        assert_eq!(clean(" \n\u{7} "), None);
    }
}
