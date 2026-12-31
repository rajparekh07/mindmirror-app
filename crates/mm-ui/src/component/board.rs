//! The Board component: its types and reading its `columns` from JSON.

use serde_json::Value;

use super::required_string;
use crate::error::{Cx, ptr, type_name};
use crate::read::{Obj, short};
use crate::value::{Action, DataPath, DynString, data_binding};

/// mindmirror's Board: the note drawn as columns of cards, in the whole-note view.
///
/// The board shows the note's own text: each heading starts a column and each list item under
/// it is a card. `columns` (a literal array or a binding to one in the data model, each column
/// `{"key", "title", "cards": [{"key", "text"}]}`) is how the agent asks for a layout:
/// mindmirror arranges the note to match, as one edit the user can undo. Without `columns` the
/// board shows the note as it is. What the user changes on the board is written to the note by
/// mindmirror, and sent to the agent as `action` when the board has one.
#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    pub columns: Option<BoardColumns>,
    /// An `event` action sent each time the user changes the board, with what changed.
    pub action: Option<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoardColumns {
    Literal(Vec<BoardColumn>),
    Path(DataPath),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardColumn {
    pub key: String,
    pub title: DynString,
    pub cards: Vec<BoardCard>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardCard {
    pub key: String,
    pub text: DynString,
}

pub(super) fn board_columns(cx: &mut Cx, path: &str, v: &Value) -> Option<BoardColumns> {
    if let Value::Object(map) = v
        && map.contains_key("@path")
    {
        return data_binding(cx, path, v).map(BoardColumns::Path);
    }
    let Value::Array(items) = v else {
        cx.invalid(
            path,
            format!(
                "A Board's \"columns\" must be an array of columns or a binding {{\"@path\": ...}}; got {}.",
                short(v)
            ),
        );
        return None;
    };
    let before = cx.errors.len();
    let mut columns: Vec<BoardColumn> = Vec::new();
    let mut card_keys: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = ptr(path, i);
        let Some(mut o) = Obj::new(cx, &at, item, "A Board column") else {
            continue;
        };
        let key = board_key(cx, &mut o);
        let title = required_string(cx, &mut o, "title");
        let cards_v = o.require(cx, "cards");
        let cards_at = o.at("cards");
        o.finish(cx);
        let mut cards = Vec::new();
        match cards_v {
            Some(Value::Array(cs)) => {
                for (j, c) in cs.iter().enumerate() {
                    let cat = ptr(&cards_at, j);
                    let Some(mut co) = Obj::new(cx, &cat, c, "A Board card") else {
                        continue;
                    };
                    let ckey = board_key(cx, &mut co);
                    let text = required_string(cx, &mut co, "text");
                    co.finish(cx);
                    if let (Some(k), Some(text)) = (ckey, text) {
                        if card_keys.contains(&k) {
                            cx.invalid(
                                cat,
                                format!("Two cards have the key \"{k}\"; card keys must be unique across the Board."),
                            );
                            continue;
                        }
                        card_keys.push(k.clone());
                        cards.push(BoardCard { key: k, text });
                    }
                }
            }
            Some(other) => cx.invalid(
                cards_at,
                format!("\"cards\" must be an array, not {}.", type_name(other)),
            ),
            None => {}
        }
        if let (Some(key), Some(title)) = (key, title) {
            if columns.iter().any(|c| c.key == key) {
                cx.invalid(at, format!("Two columns have the key \"{key}\"."));
                continue;
            }
            columns.push(BoardColumn { key, title, cards });
        }
    }
    (cx.errors.len() == before).then_some(BoardColumns::Literal(columns))
}

fn board_key(cx: &mut Cx, o: &mut Obj) -> Option<String> {
    match o.require(cx, "key")? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        other => {
            cx.invalid(
                o.at("key"),
                format!("\"key\" must be a non-empty string; got {}.", short(other)),
            );
            None
        }
    }
}
