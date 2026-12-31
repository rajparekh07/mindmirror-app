//! Drawing a table: the agent's `Table` component, and the grid the note page draws its own
//! tables with, so both look the same.

use rune::{Color, El, TextStyle, col, row, text};

use super::look::{BODY, CAPTION};
use crate::eval::{Scope, lookup};
use crate::table::{Cell, CellAlign, MAX_TABLE_ROWS, Table, TableRows, clip};

/// Header cells: the body size, a little bold, in the secondary colour.
pub const HEADER: TextStyle = TextStyle::new(13.0, 600.0).lh(18.0);

/// The colours and zoom a grid is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct GridLook {
    pub text: Color,
    pub secondary: Color,
    /// The header row's fill.
    pub header_fill: Color,
    /// The frame and the lines between rows and columns.
    pub line: Color,
    pub zoom: f32,
}

impl GridLook {
    /// The grid's colours on the note page in light or dark.
    pub fn page(dark: bool, text: Color, secondary: Color, zoom: f32) -> GridLook {
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        GridLook {
            text,
            secondary,
            header_fill: ink.alpha(if dark { 0.06 } else { 0.035 }),
            line: ink.alpha(if dark { 0.16 } else { 0.11 }),
            zoom: if zoom.is_finite() && zoom > 0.0 {
                zoom
            } else {
                1.0
            },
        }
    }

    pub fn z(&self, points: f32) -> f32 {
        points * self.zoom
    }

    pub fn font(&self, mut style: TextStyle) -> TextStyle {
        style.size *= self.zoom;
        style.line_height *= self.zoom;
        style.tracking *= self.zoom;
        style
    }
}

/// Relative width of each column from its longest text (in characters), so short columns (a
/// date, an amount) stay narrow and a description gets the room. Every column gets at least a
/// little, and none more than a few times the rest.
pub fn column_weights<'a>(
    columns: usize,
    texts: impl IntoIterator<Item = (usize, &'a str)>,
) -> Vec<f32> {
    let mut longest = vec![0usize; columns];
    for (c, t) in texts {
        if let Some(l) = longest.get_mut(c) {
            *l = (*l).max(t.chars().count());
        }
    }
    longest
        .into_iter()
        .map(|n| (n as f32).clamp(4.0, 32.0))
        .collect()
}

/// One cell's room in a grid row: `weight` share of the width, padded, its content lined up.
pub fn grid_cell(content: El, weight: f32, align: CellAlign, look: &GridLook) -> El {
    let c = row()
        .role("cell")
        .grow(weight)
        .min_w(0.0)
        .px(look.z(10.0))
        .py(look.z(6.0))
        .items_center();
    let c = match align {
        CellAlign::Start => c,
        CellAlign::Center => c.justify_center(),
        CellAlign::End => c.justify_end(),
    };
    c.child(content)
}

/// A grid: `header` cells over `rows` of cells (each already made with [`grid_cell`]), in a
/// rounded frame with hairlines between rows and columns. `key` names the frame; inside it rows
/// are keyed `r<n>` (the header is `r0`).
pub fn grid(key: &str, header: Vec<El>, rows: Vec<Vec<El>>, look: &GridLook) -> El {
    let line = look.line;
    let hair = 1.0;
    let make_row = |i: usize, cells: Vec<El>, fill: Option<Color>, last: bool| {
        let n = cells.len();
        let mut r = row()
            .key(format!("r{i}"))
            .role("row")
            .w_full()
            .items_stretch();
        if let Some(f) = fill {
            r = r.fill(f);
        }
        if !last {
            r = r.border_sides([0.0, 0.0, hair, 0.0], line);
        }
        for (j, cell) in cells.into_iter().enumerate() {
            // Screen readers read a header cell as its column's name.
            let cell = if i == 0 {
                cell.role("columnheader")
            } else {
                cell
            };
            let cell = if j + 1 < n {
                cell.border_sides([0.0, hair, 0.0, 0.0], line)
            } else {
                cell
            };
            r = r.child(cell);
        }
        r
    };
    let count = rows.len();
    let mut frame = col()
        .key(key.to_string())
        .role("table")
        .w_full()
        .radius(look.z(8.0))
        .clip_rounded(look.z(8.0))
        .border(hair, line)
        .child(make_row(0, header, Some(look.header_fill), count == 0));
    for (i, cells) in rows.into_iter().enumerate() {
        frame = frame.child(make_row(i + 1, cells, None, i + 1 == count));
    }
    frame
}

/// A header cell's text.
pub fn header_text(s: impl Into<String>, look: &GridLook) -> El {
    text(s.into())
        .font(look.font(HEADER))
        .color(look.secondary)
        .wrap()
        .shrink()
}

/// A plain cell's text.
pub fn cell_text(s: impl Into<String>, look: &GridLook) -> El {
    text(s.into())
        .font(look.font(BODY))
        .color(look.text)
        .wrap()
        .shrink()
}

/// The agent's `Table`, drawn read-only, its grid keyed `key`. `None` when its rows binding
/// points at nothing. `cells` is what's left of the surface's cell budget
/// ([`crate::table::MAX_DRAWN_CELLS`]): the
/// table draws the rows that fit, header included, and takes what it draws from it.
pub(super) fn table(
    t: &Table,
    scope: &Scope,
    key: &str,
    look: &GridLook,
    cells: &std::cell::Cell<usize>,
) -> Option<El> {
    let cols = t.columns.len().max(1);
    let left = cells.get();
    // Rows that fit what's left of the budget, after the header.
    let fit = (left.saturating_sub(cols) / cols).min(MAX_TABLE_ROWS);
    let (rows, total): (Vec<Vec<Cell>>, usize) = match &t.rows {
        TableRows::Literal(rs) => (
            rs.iter().take(fit).filter_map(|r| t.cells(r)).collect(),
            rs.len(),
        ),
        TableRows::Path(p) => {
            let tokens = scope.tokens(p)?;
            match lookup(scope.model, &tokens) {
                Some(serde_json::Value::Array(rs)) => (
                    rs.iter()
                        .take(fit)
                        .map(|r| t.cells(r).unwrap_or_else(|| empty_row(t)))
                        .collect(),
                    rs.len(),
                ),
                _ => return None,
            }
        }
    };
    let caption = t
        .caption
        .as_ref()
        .and_then(|c| scope.string(c))
        .map(|c| clip(&c));
    if left < cols {
        // Nothing left to draw this table with.
        let note = "This table isn't shown: the card already shows as many table cells as it can.";
        return Some(
            text(note)
                .font(look.font(CAPTION))
                .color(look.secondary)
                .wrap(),
        );
    }
    cells.set(left - cols * (rows.len() + 1));
    let titles: Vec<String> = t
        .columns
        .iter()
        .map(|c| clip(&scope.string(&c.title).unwrap_or_default()))
        .collect();
    let aligns: Vec<CellAlign> = t
        .columns
        .iter()
        .enumerate()
        .map(|(j, c)| {
            c.align.unwrap_or_else(|| {
                let mut cells = rows
                    .iter()
                    .filter_map(|r| r.get(j))
                    .filter(|c| !c.text.is_empty());
                let first = cells.next();
                if first.is_some_and(|c| c.number) && cells.all(|c| c.number) {
                    CellAlign::End
                } else {
                    CellAlign::Start
                }
            })
        })
        .collect();
    let weights = column_weights(
        t.columns.len(),
        titles
            .iter()
            .enumerate()
            .map(|(j, s)| (j, s.as_str()))
            .chain(
                rows.iter()
                    .flat_map(|r| r.iter().enumerate().map(|(j, c)| (j, c.text.as_str()))),
            ),
    );
    let header: Vec<El> = titles
        .into_iter()
        .enumerate()
        .map(|(j, s)| grid_cell(header_text(s, look), weights[j], aligns[j], look))
        .collect();
    let drawn = rows.len();
    let body: Vec<Vec<El>> = rows
        .into_iter()
        .map(|r| {
            r.into_iter()
                .enumerate()
                .map(|(j, c)| grid_cell(cell_text(c.text, look), weights[j], aligns[j], look))
                .collect()
        })
        .collect();
    let mut out = col()
        .w_full()
        .gap(look.z(6.0))
        .child(grid(key, header, body, look));
    let hidden = total.saturating_sub(drawn);
    let more = (hidden > 0).then(|| {
        format!(
            "{hidden} more row{} not shown.",
            if hidden == 1 { "" } else { "s" }
        )
    });
    let note: Vec<String> = caption.into_iter().chain(more).collect();
    if !note.is_empty() {
        out = out.child(
            text(note.join(" "))
                .font(look.font(CAPTION))
                .color(look.secondary)
                .wrap(),
        );
    }
    Some(out)
}

fn empty_row(t: &Table) -> Vec<Cell> {
    t.columns
        .iter()
        .map(|_| Cell {
            text: String::new(),
            number: false,
        })
        .collect()
}
