//! Drawing a table: the agent's `Table` component, and the grid the note page draws its own
//! tables with, so both look the same.

use rune::{Color, El, TextStyle, col, row, text};

use super::look::{BODY, CAPTION};
use super::widths::{CELL_PAD, ColumnSize, Resize, cell_pad, column_sizes};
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
    /// The space at each side of a cell's text ([`super::widths::cell_pad`]), at actual size.
    pub pad: f32,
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
            pad: CELL_PAD,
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

/// One cell's room in a grid row: its column's `size` ([`super::widths::column_sizes`]), padded,
/// its content lined up.
pub fn grid_cell(content: El, size: ColumnSize, align: CellAlign, look: &GridLook) -> El {
    let c = size
        .size(row().role("cell"), look.zoom)
        .px(look.z(look.pad))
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
        .wrap_anywhere()
        .shrink()
}

/// A plain cell's text.
pub fn cell_text(s: impl Into<String>, look: &GridLook) -> El {
    text(s.into())
        .font(look.font(BODY))
        .color(look.text)
        .wrap_anywhere()
        .shrink()
}

/// The key of a table's grid, inside the table's element.
pub(super) const GRID: &str = "grid";

/// The agent's `Table`: its values are read-only, and its columns' edges can be dragged.
/// `None` when its rows binding points at nothing. `room` is about how wide it is, in points at
/// actual size. `cells` is what's left of the surface's cell budget
/// ([`crate::table::MAX_DRAWN_CELLS`]): the
/// table draws the rows that fit, header included, and takes what it draws from it.
pub(super) fn table<S: 'static>(
    t: &Table,
    scope: &Scope,
    look: &GridLook,
    room: f32,
    cells: &std::cell::Cell<usize>,
    resize: &Resize<S>,
) -> Option<El> {
    let cols = t.columns.len().max(1);
    let look = &GridLook {
        pad: cell_pad(cols, room),
        ..*look
    };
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
    let sizes = column_sizes(
        &resize.ui.column_widths(t, &resize.key),
        titles
            .iter()
            .enumerate()
            .map(|(j, s)| (j, s.as_str()))
            .chain(
                rows.iter()
                    .flat_map(|r| r.iter().enumerate().map(|(j, c)| (j, c.text.as_str()))),
            ),
        room,
    );
    let header: Vec<El> = titles
        .into_iter()
        .enumerate()
        .map(|(j, s)| grid_cell(header_text(s, look), sizes[j], aligns[j], look))
        .collect();
    let drawn = rows.len();
    let body: Vec<Vec<El>> = rows
        .into_iter()
        .map(|r| {
            r.into_iter()
                .enumerate()
                .map(|(j, c)| grid_cell(cell_text(c.text, look), sizes[j], aligns[j], look))
                .collect()
        })
        .collect();
    let mut out = col()
        .w_full()
        .gap(look.z(6.0))
        .child(grid(GRID, header, body, look).child(resize.edges(&sizes, look)));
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
