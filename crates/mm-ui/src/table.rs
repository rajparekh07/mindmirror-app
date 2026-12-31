//! mindmirror's `Table`: rows of plain values under column headings, for anything tabular an
//! agent wants to show (expenses, a comparison, a schedule). Agents use it instead of writing
//! Markdown pipe text, which a note page would show as text.
//!
//! ```json
//! {"id": "spend", "component": "Table",
//!  "columns": [{"key": "date", "title": "Date", "width": 70}, {"key": "amount", "title": "Amount", "align": "end"}],
//!  "rows": [{"date": "Dec 23", "amount": "€12.50"}],
//!  "caption": "December"}
//! ```
//!
//! A column's `width` is its share of the table in percent; columns without one fit what's in
//! them. The user can drag a column's edge, which writes every column's `width` into the
//! component, so it's kept with the card and an agent asked to change the card sees it.
//!
//! `rows` is a literal array or a binding (`{"@path": "/expenses"}`) to an array in the data
//! model, so `updateDataModel` can add rows without resending the component. A row is an object
//! keyed by the columns' keys, or an array of cells in column order. A cell is a string, a
//! number, a boolean or null (empty). Literal rows are checked when they arrive; bound rows are
//! checked as they are drawn, and a row or cell that isn't one of those draws empty.

use serde_json::Value;

use crate::error::{Cx, ptr, type_name};
use crate::eval::as_text;
use crate::read::{Obj, short};
use crate::value::{DataPath, DynString, data_binding, dyn_string};

/// Most columns in one table.
pub const MAX_TABLE_COLUMNS: usize = 12;
/// Most rows a table may send literally, and most rows drawn from a binding (the rest are
/// counted under the table).
pub const MAX_TABLE_ROWS: usize = 500;
/// Most table cells drawn on one surface, headers included, across all its tables: a budget
/// the tables share, so many tables bound to one large array can't stall a frame. A table past
/// it draws only the rows that fit, and counts the rest.
pub const MAX_DRAWN_CELLS: usize = 6000;
/// Characters of a cell, column title or caption drawn; longer ones end in "…".
pub const MAX_CELL_CHARS: usize = 1000;
/// The least and most a column's `width` can be, in percent of the table.
pub const MIN_COLUMN_WIDTH: f64 = 1.0;
pub const MAX_COLUMN_WIDTH: f64 = 100.0;
/// Characters in a column key.
pub const MAX_COLUMN_KEY_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub columns: Vec<TableColumn>,
    pub rows: TableRows,
    /// A quiet line under the table.
    pub caption: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableColumn {
    /// Names the cell in an object row.
    pub key: String,
    pub title: DynString,
    /// How the column's cells line up. `None`: numbers to the end, everything else to the start.
    pub align: Option<CellAlign>,
    /// The column's width in percent of the table's. `None`: it fits what's in it.
    pub width: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellAlign {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TableRows {
    /// Rows as sent, each already checked.
    Literal(Vec<Value>),
    Path(DataPath),
}

impl Table {
    /// The text of each cell of `row`, one per column. `None` when `row` is neither an object
    /// nor an array. A cell that isn't a string, number, boolean or null reads as empty.
    pub fn cells(&self, row: &Value) -> Option<Vec<Cell>> {
        let raw: Vec<Option<&Value>> = match row {
            Value::Object(m) => self.columns.iter().map(|c| m.get(&c.key)).collect(),
            Value::Array(a) => (0..self.columns.len()).map(|i| a.get(i)).collect(),
            _ => return None,
        };
        Some(raw.into_iter().map(Cell::of).collect())
    }
}

/// One cell, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    /// The cell was a JSON number.
    pub number: bool,
}

impl Cell {
    fn of(v: Option<&Value>) -> Cell {
        let number = matches!(v, Some(Value::Number(_)));
        let text = match v {
            Some(v @ (Value::String(_) | Value::Number(_) | Value::Bool(_))) => {
                as_text(v).unwrap_or_default()
            }
            _ => String::new(),
        };
        Cell {
            text: clip(&text),
            number,
        }
    }
}

/// `s` cut to [`MAX_CELL_CHARS`], with "…" when cut, on one line: line breaks become spaces.
pub(crate) fn clip(s: &str) -> String {
    let mut out: String = s
        .chars()
        .take(MAX_CELL_CHARS)
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if s.chars().nth(MAX_CELL_CHARS).is_some() {
        out.push('…');
    }
    out
}

fn is_cell(v: &Value) -> bool {
    matches!(
        v,
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null
    )
}

/// Reads a `Table` component's own properties.
pub(crate) fn table(cx: &mut Cx, o: &mut Obj) -> Option<Table> {
    let before = cx.errors.len();
    let columns_v = o.require(cx, "columns");
    let columns_at = o.at("columns");
    let rows_v = o.require(cx, "rows");
    let rows_at = o.at("rows");
    let caption = match o.get("caption") {
        Some(v) => dyn_string(cx, &o.at("caption"), "caption", v),
        None => None,
    };
    let columns = columns_v.and_then(|v| columns(cx, &columns_at, v));
    let rows = match (rows_v, &columns) {
        (Some(v), Some(cols)) => rows(cx, &rows_at, v, cols),
        _ => None,
    };
    if cx.errors.len() > before {
        return None;
    }
    Some(Table {
        columns: columns?,
        rows: rows?,
        caption,
    })
}

fn columns(cx: &mut Cx, path: &str, v: &Value) -> Option<Vec<TableColumn>> {
    let Value::Array(items) = v else {
        cx.invalid(
            path,
            format!(
                "A Table's \"columns\" must be an array like [{{\"key\": \"date\", \"title\": \"Date\"}}]; got {}.",
                short(v)
            ),
        );
        return None;
    };
    if items.is_empty() {
        cx.invalid(path, "A Table needs at least one column.");
        return None;
    }
    if items.len() > MAX_TABLE_COLUMNS {
        cx.push(
            crate::error::ErrorCode::LimitExceeded,
            path,
            format!(
                "A Table can have at most {MAX_TABLE_COLUMNS} columns; this one has {}.",
                items.len()
            ),
        );
        return None;
    }
    let before = cx.errors.len();
    let mut out: Vec<TableColumn> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let at = ptr(path, i);
        let Some(mut co) = Obj::new(cx, &at, item, "A Table column") else {
            continue;
        };
        let key = match co.require(cx, "key") {
            Some(Value::String(k))
                if !k.is_empty() && k.chars().count() <= MAX_COLUMN_KEY_CHARS =>
            {
                Some(k.clone())
            }
            Some(other) => {
                cx.invalid(
                    co.at("key"),
                    format!(
                        "A column's \"key\" must be a non-empty string of at most {MAX_COLUMN_KEY_CHARS} characters; got {}.",
                        short(other)
                    ),
                );
                None
            }
            None => None,
        };
        let title = match co.require(cx, "title") {
            Some(t) => dyn_string(cx, &co.at("title"), "title", t),
            None => None,
        };
        let align = if co.get("align").is_some() {
            Some(
                match co.choice(cx, "align", &["start", "center", "end"], "start") {
                    "center" => CellAlign::Center,
                    "end" => CellAlign::End,
                    _ => CellAlign::Start,
                },
            )
        } else {
            None
        };
        let width = match co.get("width") {
            None => None,
            Some(v) => {
                let w = v
                    .as_f64()
                    .filter(|w| (MIN_COLUMN_WIDTH..=MAX_COLUMN_WIDTH).contains(w));
                if w.is_none() {
                    cx.invalid(
                        co.at("width"),
                        format!(
                            "A column's \"width\" is its share of the table in percent, a number from {MIN_COLUMN_WIDTH} to {MAX_COLUMN_WIDTH}; got {}. Leave it out for a column that fits its content.",
                            short(v)
                        ),
                    );
                }
                w
            }
        };
        co.finish(cx);
        if let (Some(key), Some(title)) = (key, title) {
            if out.iter().any(|c| c.key == key) {
                cx.invalid(at, format!("Two columns have the key \"{key}\"."));
                continue;
            }
            out.push(TableColumn {
                key,
                title,
                align,
                width,
            });
        }
    }
    (cx.errors.len() == before).then_some(out)
}

fn rows(cx: &mut Cx, path: &str, v: &Value, columns: &[TableColumn]) -> Option<TableRows> {
    if let Value::Object(map) = v
        && map.contains_key("@path")
    {
        return data_binding(cx, path, v).map(TableRows::Path);
    }
    let Value::Array(items) = v else {
        cx.invalid(
            path,
            format!(
                "A Table's \"rows\" must be an array of rows or a binding {{\"@path\": ...}}; got {}.",
                short(v)
            ),
        );
        return None;
    };
    if items.len() > MAX_TABLE_ROWS {
        cx.push(
            crate::error::ErrorCode::LimitExceeded,
            path,
            format!(
                "A Table can send at most {MAX_TABLE_ROWS} rows; this one has {}. Put larger tables in the data model and bind \"rows\" to them.",
                items.len()
            ),
        );
        return None;
    }
    let before = cx.errors.len();
    for (i, row) in items.iter().enumerate() {
        let at = ptr(path, i);
        match row {
            Value::Object(m) => {
                for (k, cell) in m {
                    if !columns.iter().any(|c| &c.key == k) {
                        cx.invalid(
                            ptr(&at, k),
                            format!(
                                "\"{k}\" isn't one of the table's column keys ({}).",
                                columns
                                    .iter()
                                    .map(|c| format!("\"{}\"", c.key))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        );
                    } else if !is_cell(cell) {
                        cx.invalid(ptr(&at, k), cell_error(cell));
                    }
                }
            }
            Value::Array(cells) => {
                if cells.len() > columns.len() {
                    cx.invalid(
                        &at,
                        format!(
                            "This row has {} cells and the table has {} columns.",
                            cells.len(),
                            columns.len()
                        ),
                    );
                }
                for (j, cell) in cells.iter().enumerate() {
                    if !is_cell(cell) {
                        cx.invalid(ptr(&at, j), cell_error(cell));
                    }
                }
            }
            other => cx.invalid(
                &at,
                format!(
                    "A row must be an object keyed by column or an array of cells, not {}.",
                    type_name(other)
                ),
            ),
        }
    }
    (cx.errors.len() == before).then(|| TableRows::Literal(items.clone()))
}

fn cell_error(v: &Value) -> String {
    format!(
        "A cell must be a string, a number, true/false or null, not {}.",
        type_name(v)
    )
}
