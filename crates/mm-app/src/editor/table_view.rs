//! Drawing a note's tables: the grid under each table's line, with the cell being edited as a
//! field of its own and a small bar of table actions under it.

use mm_ui::CellAlign;
use mm_ui::render::table::{GridLook, grid, grid_cell};
use mm_ui::render::widths::{cell_pad, column_sizes};
use rune::{El, RichStyle, Span, TextEdit, col, rich, row, text, text_input};

use super::markdown::parse_inline;
use super::style::{BODY, Look};
use super::table::{self, CellEdit, MAX_DRAWN_ROWS, Table, TableOp};
use super::{Editor, checkbox, task_state};
use crate::ask::block;

/// How a header cell's text is drawn: the body's size, semi-bold.
const HEADER_WEIGHT: f32 = 600.0;

/// About how wide the note's text is, in points at actual size.
const NOTE_W: f32 = 600.0;

/// The key of the grid under the table whose pill starts at `at`.
pub fn grid_key(at: usize) -> String {
    format!("table-{at}")
}

/// The key of the field of the cell being edited.
pub const CELL_KEY: &str = "table-cell";

/// The grid look on the note page.
fn grid_look(look: &Look) -> GridLook {
    GridLook::page(look.dark, look.text, look.secondary, look.zoom)
}

/// Adds the grid of every table in `ed` to its note `field`, under each table's line. With
/// `access`, cells can be clicked into and edited; without, the grids are read-only (answers).
pub fn add_tables<S: 'static>(
    mut field: El,
    doc: &TextEdit,
    cell: Option<&CellEdit>,
    look: &Look,
    access: Option<fn(&mut S) -> &mut Editor>,
    key_prefix: &str,
) -> El {
    for (range, id) in doc.pills() {
        let Some(t) = table::markdown_of(id).and_then(table::parse) else {
            continue;
        };
        let el = table_view(cell, range.start, &t, look, access, key_prefix);
        field = field.line_widget_auto(range.end, el);
    }
    field
}

/// The tables' marks in `doc`, to hide: the grid under each line is the table.
pub fn marks(doc: &TextEdit) -> Vec<std::ops::Range<usize>> {
    doc.pills()
        .filter(|(_, id)| table::is_table(id))
        .map(|(r, _)| r.clone())
        .collect()
}

/// How a table's own line looks: its mark, faint, as the grid under it is the table.
pub fn pill_style(secondary: rune::Color) -> rune::PillStyle {
    rune::PillStyle::new()
        .fg(secondary.alpha(0.5))
        .bg(rune::Color::TRANSPARENT)
}

/// Whether a column's body cells all read as numbers (an amount, a count): those sit at the
/// end of the cell, as in a spreadsheet.
fn numeric(t: &Table, c: usize) -> bool {
    let mut any = false;
    for r in &t.rows {
        let s = r.get(c).map(|s| s.trim()).unwrap_or_default();
        if s.is_empty() {
            continue;
        }
        let digits: String = s
            .chars()
            .filter(|ch| !matches!(ch, ',' | ' ' | '€' | '$' | '£' | '¥' | '₹' | '%' | '+'))
            .collect();
        if digits.parse::<f64>().is_err() {
            return false;
        }
        any = true;
    }
    any
}

/// How each column lines up: as its delimiter row says, else numbers at the end.
pub fn column_aligns(t: &Table) -> Vec<CellAlign> {
    (0..t.columns())
        .map(|c| match t.aligns.get(c).copied().flatten() {
            Some(a) => a.cell_align(),
            None if numeric(t, c) => CellAlign::End,
            None => CellAlign::Start,
        })
        .collect()
}

/// Text and spans for cell Markdown `md`: bold, italic and code as the note shows them.
fn cell_text(md: &str, look: &Look, header: bool) -> El {
    let (plain, marks) = parse_inline(md);
    let mut spans: Vec<Span> = Vec::new();
    for m in &marks {
        let s = Span::new(m.start, m.end);
        match &m.mark {
            rune::Mark::Bold => spans.push(s.bold()),
            rune::Mark::Italic => spans.push(s.italic()),
            rune::Mark::Code => spans.push(s.mono().bg(look.code_bg, look.z(2.0))),
            _ => {}
        }
    }
    if header {
        spans.insert(0, Span::new(0, plain.len()).weight(HEADER_WEIGHT));
    }
    rich(plain, spans)
        .font(look.font(BODY))
        .color(look.text)
        .wrap_anywhere()
        .shrink()
        .min_h(look.z(BODY.line_height))
}

fn table_view<S: 'static>(
    edit: Option<&CellEdit>,
    at: usize,
    t: &Table,
    look: &Look,
    access: Option<fn(&mut S) -> &mut Editor>,
    key_prefix: &str,
) -> El {
    let cols = t.columns();
    let g = GridLook {
        pad: cell_pad(cols, NOTE_W),
        ..grid_look(look)
    };
    let active = edit
        .and_then(|e| e.at)
        .filter(|c| c.table == at && access.is_some());
    let aligns = column_aligns(t);
    let shown = t.rows.len().min(MAX_DRAWN_ROWS);
    let sizes = column_sizes(
        // Markdown has no place for a width, so these columns always fit what's in them.
        &vec![None; cols],
        std::iter::once(&t.header)
            .chain(t.rows[..shown].iter())
            .flat_map(|r| {
                r.iter()
                    .take(cols)
                    .enumerate()
                    .map(|(c, s)| (c, s.as_str()))
            }),
        NOTE_W,
    );
    let cell = |row: usize, c: usize, md: &str| -> El {
        let header = row == 0;
        let content =
            if let Some(e) = edit.filter(|_| active.is_some_and(|a| a.row == row && a.col == c)) {
                editing_cell(&e.edit, look, access, header)
            } else {
                let el = cell_text(md, look, header);
                match access {
                    Some(acc) => el
                        .key(format!("c{row}-{c}"))
                        .role("button")
                        .label(if md.is_empty() { "Empty cell" } else { md }.to_string())
                        .on_press(move |s: &mut S| {
                            acc(s).open_cell(at, row, c);
                        }),
                    None => el,
                }
            };
        grid_cell(content, sizes[c], aligns[c], &g)
    };
    let header: Vec<El> = t
        .header
        .iter()
        .enumerate()
        .map(|(c, md)| cell(0, c, md))
        .collect();
    let body: Vec<Vec<El>> = t.rows[..shown]
        .iter()
        .enumerate()
        .map(|(r, cells)| {
            // Cells past the header's count aren't shown (GitHub doesn't either); they stay
            // in the note.
            (0..cols)
                .map(|c| cell(r + 1, c, cells.get(c).map_or("", String::as_str)))
                .collect()
        })
        .collect();
    let mut out = col()
        .key(format!("{key_prefix}{}", grid_key(at)))
        .w_full()
        .py(look.z(6.0))
        .gap(look.z(6.0))
        .child(grid("grid", header, body, &g));
    let hidden = t.rows.len() - shown;
    if hidden > 0 {
        out = out.child(block::quiet(
            format!(
                "{hidden} more row{} not shown here; they stay in the note.",
                if hidden == 1 { "" } else { "s" }
            ),
            look,
        ));
    }
    if let (Some(a), Some(acc)) = (active, access) {
        out = out.child(bar(a.row, t, look, acc));
    }
    out
}

/// The field of the cell being edited.
fn editing_cell<S: 'static>(
    edit: &TextEdit,
    look: &Look,
    access: Option<fn(&mut S) -> &mut Editor>,
    header: bool,
) -> El {
    let dark = look.dark;
    let zoom = look.zoom;
    let mut f = text_input(edit, look.font(BODY))
        .key(CELL_KEY)
        .label("Table cell")
        .w_full()
        .color(look.text)
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: look.code_bg,
            code_block_bg: look.code_block_bg,
            link: look.text,
            quote_bar: look.secondary,
            marker: Some(look.secondary),
        })
        .pill_inline_image(move |id| task_state(id).map(|done| checkbox(dark, done, zoom)));
    if header {
        f = f.spans(vec![Span::new(0, edit.text.len()).weight(HEADER_WEIGHT)]);
    }
    if let Some(acc) = access {
        f = f
            .on_edit(move |s: &mut S| &mut acc(s).cell.edit)
            .on_key_preview(move |s: &mut S, ev, _| acc(s).cell_key(ev));
    }
    f
}

/// The table's actions while one of its cells is being edited.
fn bar<S: 'static>(row_at: usize, t: &Table, look: &Look, acc: fn(&mut S) -> &mut Editor) -> El {
    let op = move |op: TableOp| {
        move |s: &mut S| {
            acc(s).table_op(op);
        }
    };
    let mut r = row()
        .key("table-bar")
        .gap(look.z(8.0))
        .items_center()
        .wrap()
        .child(block::button(
            "table-row".into(),
            "Add row",
            look,
            op(TableOp::RowBelow),
        ))
        .child(block::button(
            "table-column".into(),
            "Add column",
            look,
            op(TableOp::ColumnRight),
        ));
    if row_at > 0 {
        r = r.child(block::button(
            "table-delete-row".into(),
            "Delete row",
            look,
            op(TableOp::DeleteRow),
        ));
    }
    if t.columns() > 1 {
        r = r.child(block::button(
            "table-delete-column".into(),
            "Delete column",
            look,
            op(TableOp::DeleteColumn),
        ));
    }
    let r = r.child(block::button(
        "table-delete".into(),
        "Delete table",
        look,
        op(TableOp::DeleteTable),
    ));
    col().gap(look.z(4.0)).child(r).child(
        text("Tab moves to the next cell, Return adds a row, Esc goes back to the text.")
            .font(look.font(rune::TextStyle::new(12.0, 400.0).lh(16.0)))
            .color(look.secondary)
            .wrap(),
    )
}
