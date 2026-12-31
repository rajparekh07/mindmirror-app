//! Editing a table in the note: which cell is being edited and its field, the keys that move
//! between cells, and adding, removing and moving rows and columns, each written back into the
//! table's pill as one undoable edit.

use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;

use rune::{Block, Key, KeyEvent, TextEdit};

use super::{TABLE_MARK, Table, is_table, markdown_of, parse, pill_id, starts_table};
use crate::editor::Editor;
use crate::editor::markdown::{inline_markdown, parse_inline};

/// The cell being edited: which table (by its pill's first byte), row (0 is the header) and
/// column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAt {
    pub table: usize,
    pub row: usize,
    pub col: usize,
}

/// The cell being edited, as its own small field. What's typed there is written into the
/// table's pill (one undoable edit of the note each time it changes, see
/// [`Editor::sync_cell`]); a change to the table from elsewhere (undo, an agent, the file)
/// reloads it.
#[derive(Clone, Debug, Default)]
pub struct CellEdit {
    pub at: Option<CellAt>,
    pub edit: TextEdit,
    /// The cell's Markdown in the note when the field was last in step with it.
    source: String,
    /// The field's Markdown then.
    written: String,
    /// The table's pill id then: while it and the field are unchanged there's nothing to do,
    /// and it finds the table again when text above it moved it.
    pill: String,
    /// Which table it was then, among those that read exactly the same.
    place: Place,
}

/// Where a table is in its note, to tell it from others that read the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    /// It's the `nth` (from 0) of `same` tables with one pill id.
    nth: usize,
    same: usize,
    /// Hashes of the text just before the table and from it on (see [`NEAR`]): one of them stays
    /// when only text on the other side changes.
    before: u64,
    after: u64,
    /// The length of the text from the table on.
    from_end: usize,
}

/// How many bytes of text on each side of a table tell it from others: this is looked at every
/// frame while a cell is open, so never the whole of a long note.
const NEAR: usize = 512;

/// Hashes of the [`NEAR`] bytes before byte `at` of `text` and from it on. `None` when `at` isn't
/// a place in it.
fn hashes_at(text: &str, at: usize) -> Option<(u64, u64)> {
    if !text.is_char_boundary(at) {
        return None;
    }
    let hash = |part: &[u8]| {
        let mut h = std::hash::DefaultHasher::new();
        part.hash(&mut h);
        h.finish()
    };
    let (before, after) = text.as_bytes().split_at(at);
    let before = &before[before.len().saturating_sub(NEAR)..];
    Some((hash(before), hash(&after[..after.len().min(NEAR)])))
}

/// Changes to a whole table from its bar or keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOp {
    RowBelow,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    DeleteTable,
}

/// A field holding cell Markdown `md`, caret at its end.
fn cell_field(md: &str) -> TextEdit {
    let (text, marks) = parse_inline(md);
    let mut e = TextEdit::from_parts(text, marks, vec![Block::Paragraph]).rich();
    let end = e.text.len();
    e.set_caret(end);
    e.clear_history();
    e
}

impl Editor {
    /// The table whose pill starts at byte `at`: its range and contents.
    pub fn table_at(&self, at: usize) -> Option<(Range<usize>, Table)> {
        self.doc.pills().find_map(|(r, id)| {
            (r.start == at)
                .then(|| markdown_of(id).and_then(parse))
                .flatten()
                .map(|t| (r.clone(), t))
        })
    }

    /// Every table in the note: its pill's range and Markdown.
    #[cfg(test)]
    pub fn tables(&self) -> Vec<(Range<usize>, String)> {
        self.doc
            .pills()
            .filter_map(|(r, id)| markdown_of(id).map(|md| (r.clone(), md.to_owned())))
            .collect()
    }

    /// Writes `table` into the pill at `range`, as one undoable edit. The note's caret stays.
    fn write_table(&mut self, range: Range<usize>, table: &Table) {
        let (anchor, focus) = (self.doc.anchor, self.doc.focus);
        let id = pill_id(&table.to_markdown());
        self.doc
            .undo_group(|d| d.replace_with_pill(range, id, TABLE_MARK));
        // The label is the same length, so the note's selection is still valid.
        let len = self.doc.text.len();
        self.doc.set_selection(anchor.min(len), focus.min(len));
    }

    /// Starts editing a cell: the note's caret leaves for the cell's own field. False when
    /// there's no such table or cell.
    pub fn open_cell(&mut self, table: usize, row: usize, col: usize) -> bool {
        self.sync_cell();
        let Some((_, t)) = self.table_at(table) else {
            return false;
        };
        let Some(md) = t.cell(row, col).map(str::to_owned) else {
            return false;
        };
        let edit = cell_field(&md);
        let written = inline_markdown(&edit);
        let pill = self.pill_at(table).unwrap_or_default();
        self.cell = CellEdit {
            at: Some(CellAt { table, row, col }),
            edit,
            source: md,
            written,
            pill,
            place: Place::default(),
        };
        self.cell.place = self.place_of(table);
        self.cell.edit.focused = true;
        self.doc.focused = false;
        self.doc.break_history_group();
        true
    }

    /// Stops editing the cell, writing what was typed.
    pub fn close_cell(&mut self) {
        self.sync_cell();
        self.cell.at = None;
        self.cell.edit.focused = false;
        self.doc.break_history_group();
    }

    /// Brings the cell being edited and its table in step, every frame: what was typed goes
    /// into the table, and a table changed from elsewhere reloads the cell. The cell closes when
    /// its table or cell is gone, or when the note's own text takes the caret. True when
    /// anything changed.
    pub fn sync_cell(&mut self) -> bool {
        let Some(mut at) = self.cell.at else {
            return false;
        };
        let typed = inline_markdown(&self.cell.edit);
        let mut changed = false;
        let Some(table) = self.find_cell_table(at.table) else {
            self.cell.at = None;
            return true;
        };
        if table != at.table {
            at.table = table;
            self.cell.at = Some(at);
            changed = true;
        } else if self.pill_at(table).as_deref() == Some(self.cell.pill.as_str())
            && typed == self.cell.written
            && !self.doc.focused
        {
            // Nothing changed on either side, but text around the table may have.
            self.cell.place = self.place_of(table);
            return false;
        }
        let Some((range, mut t)) = self.table_at(at.table) else {
            self.cell.at = None;
            return true;
        };
        let Some(source) = t.cell(at.row, at.col).map(str::to_owned) else {
            self.cell.at = None;
            return true;
        };
        if typed != self.cell.written {
            // What the user typed.
            let typed = typed.replace(['\n', '\r'], " ");
            t.set_cell(at.row, at.col, &typed);
            self.write_table(range, &t);
            self.cell.source = t.cell(at.row, at.col).unwrap_or_default().to_owned();
            self.cell.written = inline_markdown(&self.cell.edit);
            changed = true;
        } else if source != self.cell.source {
            // Changed from elsewhere: show what the note has now.
            let focused = self.cell.edit.focused;
            self.cell.edit = cell_field(&source);
            self.cell.edit.focused = focused;
            self.cell.written = inline_markdown(&self.cell.edit);
            self.cell.source = source;
            changed = true;
        }
        self.cell.pill = self.pill_at(at.table).unwrap_or_default();
        self.cell.place = self.place_of(at.table);
        if self.doc.focused && self.cell.at.is_some() {
            self.cell.at = None;
            self.cell.edit.focused = false;
            self.doc.break_history_group();
            changed = true;
        }
        changed
    }

    /// Where the table being edited is now, given it was at `was` when last looked at. `None`
    /// when it's gone.
    ///
    /// Text above it may have changed length, or an agent rewritten the note, so its own pill is
    /// looked for first. When other tables read the same, it's the one with the same text above
    /// or below it as before, or else, if there are as many as before, the one in the same order
    /// among them. A different table in its place is this one changed from elsewhere (an undo)
    /// when nothing after it changed. Otherwise it's the next table, moved up because this one
    /// was taken out.
    fn find_cell_table(&self, was: usize) -> Option<usize> {
        let place = self.cell.place;
        let alike = self.tables_like(&self.cell.pill);
        let text = &self.doc.text;
        let near = |at: usize| hashes_at(text, at);
        if alike.contains(&was) && near(was).is_some_and(|(before, _)| before == place.before) {
            return Some(was);
        }
        // The table whose text from there on is what it was.
        let below = text
            .len()
            .checked_sub(place.from_end)
            .filter(|at| near(*at).is_some_and(|(_, after)| after == place.after));
        if let Some(at) = below.filter(|at| alike.contains(at)) {
            return Some(at);
        }
        if alike.len() == place.same {
            return alike.get(place.nth).copied();
        }
        if below == Some(was) && self.pill_at(was).is_some() {
            return Some(was);
        }
        // More of them than before: this one is among them, most likely the nearest.
        (alike.len() > place.same)
            .then(|| alike.iter().copied().min_by_key(|at| at.abs_diff(was)))
            .flatten()
    }

    /// The table at byte `at`, as [`Place`] has it.
    fn place_of(&self, at: usize) -> Place {
        let alike = self
            .pill_at(at)
            .map(|id| self.tables_like(&id))
            .unwrap_or_default();
        let (before, after) = hashes_at(&self.doc.text, at).unwrap_or_default();
        Place {
            nth: alike.iter().position(|p| *p == at).unwrap_or_default(),
            same: alike.len(),
            before,
            after,
            from_end: self.doc.text.len().saturating_sub(at),
        }
    }

    /// The first byte of every table with the pill id `id`, in order.
    fn tables_like(&self, id: &str) -> Vec<usize> {
        self.doc
            .pills()
            .filter(|(_, other)| *other == id)
            .map(|(r, _)| r.start)
            .collect()
    }

    /// The id of the table pill starting at byte `at`.
    fn pill_at(&self, at: usize) -> Option<String> {
        self.doc
            .pills()
            .find(|(r, id)| r.start == at && is_table(id))
            .map(|(_, id)| id.to_owned())
    }

    /// Changes the table of the cell being edited, then edits the cell that makes sense after
    /// it. False when no cell is being edited or nothing changed.
    pub fn table_op(&mut self, op: TableOp) -> bool {
        self.sync_cell();
        let Some(at) = self.cell.at else {
            return false;
        };
        let Some((range, mut t)) = self.table_at(at.table) else {
            return false;
        };
        self.doc.break_history_group();
        let (row, col) = match op {
            TableOp::RowBelow => {
                t.insert_row(at.row);
                (at.row + 1, at.col)
            }
            TableOp::ColumnRight => {
                if !t.insert_column(at.col + 1) {
                    return false;
                }
                (at.row, at.col + 1)
            }
            TableOp::DeleteRow => {
                if at.row == 0 || !t.remove_row(at.row - 1) {
                    return false;
                }
                (at.row.min(t.rows.len()), at.col)
            }
            TableOp::DeleteColumn => {
                if !t.remove_column(at.col) {
                    return false;
                }
                (at.row, at.col.min(t.columns() - 1))
            }
            TableOp::DeleteTable => {
                self.cell.at = None;
                self.cell.edit.focused = false;
                let line = self.line_range(range.start);
                // The table's whole line, and the line break before it when there is one.
                let cut = if line.start > 0 {
                    line.start - 1..line.end
                } else if line.end < self.doc.text.len() {
                    line.start..line.end + 1
                } else {
                    line
                };
                let caret = cut.start;
                self.doc.undo_group(|d| {
                    d.set_selection(cut.start, cut.end);
                    d.insert("");
                    d.set_block(Block::Paragraph);
                });
                self.doc.break_history_group();
                self.doc.set_caret(caret.min(self.doc.text.len()));
                self.doc.focused = true;
                return true;
            }
        };
        self.write_table(range, &t);
        self.doc.break_history_group();
        self.cell.at = None;
        self.open_cell(at.table, row, col)
    }

    /// Moves to the next cell (Tab), or the one before (Shift+Tab). Tab in the last cell adds a
    /// row, as in Notes. Shift+Tab in the first cell stays.
    pub fn cell_step(&mut self, back: bool) -> bool {
        self.sync_cell();
        let Some(at) = self.cell.at else {
            return false;
        };
        let Some((_, t)) = self.table_at(at.table) else {
            return false;
        };
        let cols = t.columns();
        let last_row = t.rows.len();
        let (row, col) = if back {
            match (at.row, at.col) {
                (0, 0) => return true,
                (r, 0) => (r - 1, cols - 1),
                (r, c) => (r, c - 1),
            }
        } else if at.col + 1 < cols {
            (at.row, at.col + 1)
        } else if at.row < last_row {
            (at.row + 1, 0)
        } else {
            self.cell.at = Some(CellAt { col: 0, ..at });
            return self.table_op(TableOp::RowBelow);
        };
        self.open_cell(at.table, row, col)
    }

    /// Up or down a row in the same column. Past the table's edge the caret goes back to the
    /// note, on the line above or below the table.
    pub fn cell_vertical(&mut self, up: bool) -> bool {
        self.sync_cell();
        let Some(at) = self.cell.at else {
            return false;
        };
        let Some((range, t)) = self.table_at(at.table) else {
            return false;
        };
        if up && at.row > 0 {
            return self.open_cell(at.table, at.row - 1, at.col);
        }
        if !up && at.row < t.rows.len() {
            return self.open_cell(at.table, at.row + 1, at.col);
        }
        self.close_cell();
        let line = self.line_range(range.start);
        let to = if up {
            line.start.saturating_sub(1)
        } else {
            (line.end + 1).min(self.doc.text.len())
        };
        let to = if up && line.start == 0 { line.end } else { to };
        self.doc.set_caret(to);
        self.doc.focused = true;
        true
    }

    /// Whether `line` is a table's own: its mark and nothing else.
    fn table_on(&self, line: &Range<usize>) -> bool {
        let mut pills = self.doc.pills();
        pills.any(|(r, id)| r == *line && is_table(id))
    }

    /// Whether `line` is a paragraph right under a table.
    fn right_under_table(&self, line: &Range<usize>) -> bool {
        line.start > 0
            && self.doc.current_block() == Block::Paragraph
            && self.table_on(&self.line_range(line.start - 1))
    }

    /// Keeps text about to go in at the caret out of a table's own line: after a table it starts a
    /// paragraph with an empty line between them (other apps read text right under a table as one
    /// more row), before one it gets a line above. True when it moved the caret's place.
    pub fn part_from_table(&mut self) -> bool {
        self.type_beside_table("")
    }

    /// [`Editor::part_from_table`], with `typed` put in there: one step to undo. The field can't
    /// put it in itself, as it goes by the text it last drew. False when the caret is anywhere
    /// else, and nothing changed.
    pub fn type_beside_table(&mut self, typed: &str) -> bool {
        let caret = self.doc.focus;
        if caret != self.doc.anchor || self.doc.current_block() != Block::Paragraph {
            return false;
        }
        let line = self.line_range(caret);
        let on = self.table_on(&line);
        if !on && !(line.is_empty() && self.right_under_table(&line)) {
            return false;
        }
        self.doc.undo_group(|d| {
            if on && caret == line.start {
                d.insert("\n");
                d.set_caret(caret);
            } else {
                d.insert(if on { "\n\n" } else { "\n" });
            }
            d.insert(typed);
        });
        true
    }

    /// Every frame: does the same for text that came in without a key or a paste, from an input
    /// method, on the empty line under a table where the caret was. Text an undo or a redo puts
    /// there stays, as a change would end the redo. True when it changed the note.
    pub fn part_written_under_table(&mut self) -> bool {
        let caret = self.doc.focus;
        let line = self.line_range(caret);
        let under = self.doc.focused && caret == self.doc.anchor && self.right_under_table(&line);
        let was = self.under_table.take();
        if !under {
            return false;
        }
        if line.is_empty() {
            self.under_table = Some(line.start);
            return false;
        }
        let words = !self
            .doc
            .pills()
            .any(|(r, _)| r.start < line.end && line.start < r.end);
        let redo = self.doc.history_len().1 > 0;
        if was != Some(line.start) || !words || redo {
            return false;
        }
        self.doc.undo_group(|d| {
            d.set_caret(line.start);
            d.insert("\n");
        });
        self.doc.set_caret(caret + 1);
        true
    }

    /// Byte `at` of the text, or the end of the chip it's in.
    pub fn beside_pill(&self, at: usize) -> usize {
        let mut pills = self.doc.pills();
        pills
            .find(|(r, _)| r.start < at && at < r.end)
            .map_or(at, |(r, _)| r.end)
    }

    /// Out of any cell, the caret at the end of the note.
    pub fn caret_to_end(&mut self) {
        self.leave_table();
        self.doc.set_caret(self.doc.text.len());
        self.doc.focused = true;
    }

    /// Escape in a cell: back to the note, the caret just after the table.
    pub fn leave_table(&mut self) -> bool {
        let Some(at) = self.cell.at else {
            return false;
        };
        self.close_cell();
        let end = self
            .table_at(at.table)
            .map_or(at.table, |(r, _)| self.line_range(r.start).end);
        self.doc.set_caret(end.min(self.doc.text.len()));
        self.doc.focused = true;
        true
    }

    /// A key in the cell being edited. True consumes it.
    pub fn cell_key(&mut self, ev: &KeyEvent) -> bool {
        let m = ev.mods;
        let plain = !m.cmd && !m.alt && !m.ctrl;
        match &ev.key {
            Key::Tab if plain => self.cell_step(m.shift),
            Key::Enter if plain && !m.shift => self.table_op(TableOp::RowBelow),
            // Shift+Return would break the cell's line, which a Markdown table can't hold.
            Key::Enter if plain => true,
            Key::Escape => self.leave_table(),
            Key::Up if plain && !m.shift => self.cell_vertical(true),
            Key::Down if plain && !m.shift => self.cell_vertical(false),
            _ => crate::desktop::is_table_key(ev),
        }
    }

    /// The table keys ([`crate::desktop::table_keys`]): a new table (two columns, a header and one
    /// row) on a line of its own after the caret's line, or in place of the line when it's empty.
    /// The header's first cell takes the caret.
    pub fn insert_table(&mut self) -> bool {
        self.sync_cell();
        let line = self.line_range(self.doc.focus);
        let md = Table::blank(2, 1).to_markdown();
        let empty = line.start == line.end;
        let at = if empty { line.start } else { line.end + 1 };
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            if empty {
                d.set_caret(line.start);
                d.set_block(Block::Paragraph);
            } else {
                d.set_caret(line.end);
                d.insert("\n");
                d.set_block(Block::Paragraph);
            }
            d.insert_pill(pill_id(&md), TABLE_MARK);
        });
        self.doc.break_history_group();
        self.open_cell(at, 0, 0)
    }

    /// Return at the end of a typed delimiter row (`|---|---|`) under a typed header row: the
    /// two lines become a table with one empty row, and its first cell takes the caret.
    pub(crate) fn typed_table(&mut self) -> bool {
        let caret = self.doc.focus;
        let line = self.line_range(caret);
        if caret != line.end || line.start == 0 || self.doc.current_block() != Block::Paragraph {
            return false;
        }
        let head = self.line_range(line.start - 1);
        let head_text = &self.doc.text[head.clone()];
        let delim_text = &self.doc.text[line.clone()];
        let busy = self
            .doc
            .marks()
            .iter()
            .any(|m| m.start < line.end && head.start < m.end);
        if busy {
            return false;
        }
        let Some(n) = starts_table(&[head_text, delim_text]) else {
            return false;
        };
        let Some(mut t) = parse(&[head_text, delim_text][..n].join("\n")) else {
            return false;
        };
        t.insert_row(0);
        let md = t.to_markdown();
        let start = head.start;
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            d.set_selection(start, line.end);
            d.insert("");
            d.set_block(Block::Paragraph);
            d.insert_pill(pill_id(&md), TABLE_MARK);
        });
        self.doc.break_history_group();
        self.open_cell(start, 1, 0)
    }
}
