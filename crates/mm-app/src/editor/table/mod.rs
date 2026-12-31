//! Tables in a note: GitHub-flavoured Markdown tables, shown and edited as a grid.
//!
//! In the editor a table is one atomic pill alone on its line, like a kept card: its id is
//! `table:` and the table's Markdown, and the grid is drawn under that line. A table read from a
//! file keeps its Markdown exactly as written until a cell is edited; then it is written in
//! mindmirror's own form:
//!
//! ```text
//! | Date | Amount |
//! | --- | ---: |
//! | Dec 23 | 12.50 |
//! ```
//!
//! Reading is lenient where agents and other apps slip: a stray empty cell at the end of the
//! delimiter row (`|---|---||`) is ignored, rows with too few cells are padded and extra cells
//! dropped (as GitHub does). A header row must be followed by a delimiter row with as many
//! columns; otherwise the lines stay text.
//!
//! Cells hold inline Markdown (bold, italic, code, links). A `|` inside a cell is written `\|`.
//!
//! This file is the table itself: reading it, changing it and writing it back. Editing one in
//! the note (the cell's field, keys, rows and columns) is in [`editing`].

mod editing;
#[cfg(test)]
#[path = "../table_model_tests.rs"]
mod tests;

use std::ops::Range;

use mm_ui::CellAlign;

#[cfg(test)]
pub use editing::CellAt;
pub use editing::{CellEdit, TableOp};

/// Prefix of a table's pill id; the rest is the table's Markdown.
pub const TABLE_PREFIX: &str = "table:";
/// Label of a table's pill: what copy and screen readers get for the line the grid hangs from.
pub const TABLE_MARK: &str = "▦";
/// Most columns a table may have; a wider one stays text.
pub const MAX_COLUMNS: usize = 30;
/// Most body rows drawn; the rest are counted under the grid and stay in the file.
pub const MAX_DRAWN_ROWS: usize = 1000;

/// A table's pill id for its Markdown.
pub fn pill_id(md: &str) -> String {
    format!("{TABLE_PREFIX}{md}")
}

/// The Markdown of a table's pill id.
pub fn markdown_of(id: &str) -> Option<&str> {
    id.strip_prefix(TABLE_PREFIX)
}

pub fn is_table(id: &str) -> bool {
    id.starts_with(TABLE_PREFIX)
}

/// A table: a header row and body rows of cells, each cell inline Markdown with table escapes
/// (`\|`) undone.
///
/// The table remembers its lines as they were read. Writing it back keeps every line nobody
/// changed byte for byte; an edited cell is replaced in its own line, so the rest of that line
/// stays as written too. Only a new row, or a change of columns, writes lines anew.
#[derive(Clone, Debug)]
pub struct Table {
    pub header: Vec<String>,
    /// One per column: how the delimiter row lines it up (`None`: not said).
    pub aligns: Vec<Option<Align>>,
    /// Body rows. Each has at least a cell per column; cells past the header's count (which
    /// GitHub doesn't show) are kept, so they're written back.
    pub rows: Vec<Vec<String>>,
    /// The header, delimiter and body lines as read: `None` for one to write anew.
    lines: Vec<Option<String>>,
    /// Spaces before the table's lines (up to three), kept for lines written anew.
    indent: String,
    /// Whether rows written anew get outer pipes (`| a | b |`), as the header had.
    outer: bool,
}

impl PartialEq for Table {
    fn eq(&self, other: &Table) -> bool {
        self.header == other.header && self.aligns == other.aligns && self.rows == other.rows
    }
}

impl Eq for Table {}

/// A column's alignment, as `:--`, `:-:` and `--:` say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    pub fn cell_align(self) -> CellAlign {
        match self {
            Align::Left => CellAlign::Start,
            Align::Center => CellAlign::Center,
            Align::Right => CellAlign::End,
        }
    }
}

impl Table {
    /// An empty table: a header and `rows` body rows of `cols` blank cells.
    pub fn blank(cols: usize, rows: usize) -> Table {
        let cols = cols.clamp(1, MAX_COLUMNS);
        Table {
            header: vec![String::new(); cols],
            aligns: vec![None; cols],
            rows: vec![vec![String::new(); cols]; rows],
            lines: vec![None; rows + 2],
            indent: String::new(),
            outer: true,
        }
    }

    pub fn columns(&self) -> usize {
        self.header.len()
    }

    /// The cell at `row` (0 is the header) and `col`.
    pub fn cell(&self, row: usize, col: usize) -> Option<&str> {
        if col >= self.columns() {
            return None;
        }
        let r = if row == 0 {
            &self.header
        } else {
            self.rows.get(row - 1)?
        };
        r.get(col).map(String::as_str)
    }

    /// The line index of `row` (0 is the header) in [`Table::lines`].
    fn line_of(row: usize) -> usize {
        if row == 0 { 0 } else { row + 1 }
    }

    pub fn set_cell(&mut self, row: usize, col: usize, md: &str) -> bool {
        if col >= self.columns() {
            return false;
        }
        let md = one_line(md);
        let r = if row == 0 {
            &mut self.header
        } else {
            match self.rows.get_mut(row - 1) {
                Some(r) => r,
                None => return false,
            }
        };
        let Some(c) = r.get_mut(col) else {
            return false;
        };
        if *c == md {
            return true;
        }
        *c = md.clone();
        // Replace just this cell in its line as read, when the line has it.
        let at = Table::line_of(row);
        let patched = self
            .lines
            .get(at)
            .and_then(Option::as_ref)
            .and_then(|line| {
                let regions = cell_regions(line)?;
                let region = regions.get(col)?.clone();
                let esc = escape_cell(&md);
                let inside = &line[region.clone()];
                let replacement = if inside.trim_matches([' ', '\t']).is_empty() {
                    if esc.is_empty() {
                        inside.to_owned()
                    } else {
                        format!(" {esc} ")
                    }
                } else {
                    let lead = inside.len() - inside.trim_start_matches([' ', '\t']).len();
                    let tail = inside.len() - inside.trim_end_matches([' ', '\t']).len();
                    format!("{}{esc}{}", &inside[..lead], &inside[inside.len() - tail..])
                };
                Some(format!(
                    "{}{replacement}{}",
                    &line[..region.start],
                    &line[region.end..]
                ))
            });
        // A patched line that reads back as other cells (a blank first cell in a table without
        // outer pipes reads as an outer pipe) is written anew instead.
        let patched = patched.filter(|l| self.reads_back(l, row));
        if let Some(slot) = self.lines.get_mut(at) {
            *slot = patched;
        }
        true
    }

    /// The cells of line `row` (0: the header) in the model.
    fn model_row(&self, row: usize) -> &[String] {
        if row == 0 {
            &self.header
        } else {
            self.rows.get(row - 1).map_or(&[], Vec::as_slice)
        }
    }

    /// Whether `line`, read back, gives line `row`'s cells, so a save and a reload keep them.
    fn reads_back(&self, line: &str, row: usize) -> bool {
        let Some(got) = split_row(line) else {
            return false;
        };
        let mut got: Vec<String> = got.iter().map(|c| as_read(c)).collect();
        let mut want: Vec<String> = self.model_row(row).iter().map(|c| as_read(c)).collect();
        if row == 0 {
            // A header must have exactly the table's columns, and read as a table's first line
            // in a note: one that starts like a heading, a list item or a fence is read as that.
            return got == want && opens_table(line, self.columns());
        }
        let n = got.len().max(want.len()).max(self.columns());
        got.resize(n, String::new());
        want.resize(n, String::new());
        got == want
    }

    /// Inserts a blank body row at body index `at` (0: first row under the header).
    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.columns()]);
        self.lines.insert(at + 2, None);
    }

    /// Removes body row `at`. False when there's no such row.
    pub fn remove_row(&mut self, at: usize) -> bool {
        if at < self.rows.len() {
            self.rows.remove(at);
            self.lines.remove(at + 2);
            true
        } else {
            false
        }
    }

    /// Inserts a blank column at `at`. False when the table is already at [`MAX_COLUMNS`].
    /// Every line is written anew.
    pub fn insert_column(&mut self, at: usize) -> bool {
        if self.columns() >= MAX_COLUMNS {
            return false;
        }
        let at = at.min(self.columns());
        self.header.insert(at, String::new());
        self.aligns.insert(at, None);
        for r in &mut self.rows {
            if r.len() < at {
                r.resize(at, String::new());
            }
            r.insert(at, String::new());
        }
        self.lines.iter_mut().for_each(|l| *l = None);
        true
    }

    /// Removes column `at`. False when it's the last column or there's no such column. Every
    /// line is written anew.
    pub fn remove_column(&mut self, at: usize) -> bool {
        if self.columns() <= 1 || at >= self.columns() {
            return false;
        }
        self.header.remove(at);
        self.aligns.remove(at);
        for r in &mut self.rows {
            if at < r.len() {
                r.remove(at);
            }
        }
        self.lines.iter_mut().for_each(|l| *l = None);
        true
    }

    /// Line `row`'s cells (0: the header) written anew, with the table's indent and pipe style.
    /// Without outer pipes, a line that wouldn't read back as its cells (a blank first cell
    /// would read as an outer pipe) gets them anyway.
    fn write_row(&self, row: usize) -> String {
        let line = self.write_cells(self.model_row(row), self.outer);
        if self.outer || self.reads_back(&line, row) {
            line
        } else {
            self.write_cells(self.model_row(row), true)
        }
    }

    fn write_cells(&self, cells: &[String], outer: bool) -> String {
        let cells: Vec<String> = cells.iter().map(|c| escape_cell(c)).collect();
        let mut s = self.indent.clone();
        if outer {
            s.push('|');
            for c in &cells {
                if c.is_empty() {
                    s.push_str("  |");
                } else {
                    s.push(' ');
                    s.push_str(c);
                    s.push_str(" |");
                }
            }
        } else {
            s.push_str(&cells.join(" | "));
        }
        s
    }

    fn write_delimiter(&self) -> String {
        let cells: Vec<&str> = self
            .aligns
            .iter()
            .map(|a| match a {
                None => "---",
                Some(Align::Left) => ":--",
                Some(Align::Center) => ":-:",
                Some(Align::Right) => "--:",
            })
            .collect();
        let outer = |cells: &[&str]| format!("{}| {} |", self.indent, cells.join(" | "));
        if self.outer {
            return outer(&cells);
        }
        // Without outer pipes one column is a bare `---`, which isn't a delimiter row.
        let plain = format!("{}{}", self.indent, cells.join(" | "));
        if delimiter(&plain, self.columns()).is_some() {
            plain
        } else {
            outer(&cells)
        }
    }

    /// The table as Markdown: lines as they were read where nothing changed, the rest in
    /// mindmirror's own form (see the module docs).
    pub fn to_markdown(&self) -> String {
        let mut out: Vec<String> = Vec::with_capacity(self.rows.len() + 2);
        let line = |i: usize| self.lines.get(i).cloned().flatten();
        out.push(line(0).unwrap_or_else(|| self.write_row(0)));
        out.push(line(1).unwrap_or_else(|| self.write_delimiter()));
        for k in 0..self.rows.len() {
            out.push(line(k + 2).unwrap_or_else(|| self.write_row(k + 1)));
        }
        out.join("\n")
    }
}

/// A cell's Markdown on one line, as a table cell must be.
fn one_line(md: &str) -> String {
    md.replace(['\n', '\r'], " ")
}

/// Whether `header`, with a delimiter row for `cols` columns under it, reads as a table in a
/// note (and not as a heading, a list item, a fence or indented code).
fn opens_table(header: &str, cols: usize) -> bool {
    let md = format!("{header}\n|{}", "---|".repeat(cols));
    let doc = super::markdown::from_markdown(&md);
    doc.text == TABLE_MARK && doc.pills().any(|(_, id)| is_table(id))
}

/// `|` written as `\|`, so it doesn't end the cell (inside code spans too, as GitHub reads
/// them).
fn escape_cell(md: &str) -> String {
    let b = md.as_bytes();
    let mut out = String::with_capacity(md.len() + 8);
    // For each length of backtick run: where the next run of that length starts, as found
    // from some point on (or `None`: there's none after it). Kept so a cell full of backticks
    // is read once per run length, not once per run.
    let mut next_run: std::collections::HashMap<usize, (usize, Option<usize>)> =
        std::collections::HashMap::new();
    let mut find = |from: usize, n: usize| -> Option<usize> {
        if let Some(&(seen_from, found)) = next_run.get(&n)
            && seen_from <= from
            && found.is_none_or(|p| p >= from)
        {
            return found;
        }
        let found = closing(&md[from..], n).map(|end| from + end - n);
        next_run.insert(n, (from, found));
        found
    };
    let mut i = 0;
    let mut plain = 0;
    while i < b.len() {
        match b[i] {
            // Keep an existing escape as it is.
            b'\\' => {
                i += 1 + md[i + 1..].chars().next().map_or(0, char::len_utf8);
            }
            b'|' | b'\n' | b'\r' => {
                out.push_str(&md[plain..i]);
                out.push_str(if b[i] == b'|' { "\\|" } else { " " });
                i += 1;
                plain = i;
            }
            b'`' => {
                out.push_str(&md[plain..i]);
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                if let Some(close) = find(i + n, n) {
                    // A code span: copied as it is, pipes still escaped (GitHub ends a cell
                    // at a pipe inside code too), an escaped pipe kept.
                    out.push_str(&md[i..i + n]);
                    let code = &md[i + n..close];
                    let cb = code.as_bytes();
                    let mut k = 0;
                    let mut from = 0;
                    while k < cb.len() {
                        match cb[k] {
                            b'\\' if cb.get(k + 1) == Some(&b'|') => {
                                k += 2;
                            }
                            b'|' | b'\n' | b'\r' => {
                                out.push_str(&code[from..k]);
                                out.push_str(if cb[k] == b'|' { "\\|" } else { " " });
                                k += 1;
                                from = k;
                            }
                            _ => k += 1,
                        }
                    }
                    out.push_str(&code[from..]);
                    out.push_str(&md[close..close + n]);
                    i = close + n;
                } else {
                    // A run with no closing run in this cell is plain text (GitHub splits
                    // cells first). Escaped, so it can't open code that runs into the next cell.
                    for _ in 0..n {
                        out.push_str("\\`");
                    }
                    i += n;
                }
                plain = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&md[plain.min(md.len())..]);
    out
}

/// Where the code span opened by `n` backticks ends in `rest` (the text after them): the byte
/// just past a run of exactly `n` backticks. `None` when no such run comes.
fn closing(rest: &str, n: usize) -> Option<usize> {
    let b = rest.as_bytes();
    let mut j = 0;
    while j < b.len() {
        if b[j] == b'`' {
            let m = b[j..].iter().take_while(|&&c| c == b'`').count();
            if m == n {
                return Some(j + m);
            }
            j += m;
        } else {
            j += 1;
        }
    }
    None
}

/// A cell's Markdown as a row line reads it back once written: spaces round it taken off, `\|`
/// undone, a backtick that opens no code escaped. Both sides of [`Table::reads_back`] go
/// through it, so a cell read as written compares equal to itself.
fn as_read(md: &str) -> String {
    unescape_pipes(escape_cell(md).trim_matches([' ', '\t']))
}

/// `\|` read as `|`. A backslash that is itself escaped (`\\|`) stays, with the pipe after it.
fn unescape_pipes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('|') => out.push('|'),
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Byte offsets of the `|`s in `line` that separate cells: not escaped, and not inside a code
/// span (a pipe in `` `a|b` `` belongs to the code, as people mean it). Text uses the same rule,
/// so a line the writer guards never reads back as a table.
pub fn separators(line: &str) -> Vec<usize> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => {
                i += 2;
                continue;
            }
            b'`' => {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                // The closing run: exactly `n` backticks.
                let mut j = i + n;
                let mut close = None;
                while j < b.len() {
                    if b[j] == b'`' {
                        let m = b[j..].iter().take_while(|&&c| c == b'`').count();
                        if m == n {
                            close = Some(j + m);
                            break;
                        }
                        j += m;
                    } else {
                        j += 1;
                    }
                }
                i = close.unwrap_or(i + n);
                continue;
            }
            b'|' => out.push(i),
            _ => {}
        }
        i += 1;
    }
    out
}

/// The byte range of each cell in a row line, between its pipes (spaces included), outer pipes
/// taken off. `None` when the line has no separating `|`.
fn cell_regions(line: &str) -> Option<Vec<Range<usize>>> {
    let seps = separators(line);
    if seps.is_empty() {
        return None;
    }
    // The pieces around each separator: before the first, between each two, after the last.
    let mut regions: Vec<Range<usize>> = Vec::with_capacity(seps.len() + 1);
    let mut from = 0;
    for &p in &seps {
        regions.push(from..p);
        from = p + 1;
    }
    regions.push(from..line.len());
    let blank = |r: &Range<usize>| line[r.clone()].trim_matches([' ', '\t']).is_empty();
    // Outer pipes: nothing but spaces before the first one or after the last one.
    if regions.last().is_some_and(blank) {
        regions.pop();
    }
    if regions.first().is_some_and(blank) {
        regions.remove(0);
    }
    Some(regions)
}

/// The cells of a table row: split on the `|`s [`separators`] finds, outer pipes and spaces
/// taken off, `\|` undone. `None` when the line has no such `|`.
pub fn split_row(line: &str) -> Option<Vec<String>> {
    let regions = cell_regions(line)?;
    Some(
        regions
            .into_iter()
            .map(|r| unescape_pipes(line[r].trim_matches([' ', '\t'])))
            .collect(),
    )
}

/// The alignments of a delimiter row, when `line` is one for a table of `cols` columns. Empty
/// cells at its end are ignored (`|---|---||`).
pub fn delimiter(line: &str, cols: usize) -> Option<Vec<Option<Align>>> {
    let mut cells = split_row(line)?;
    while cells.len() > cols && cells.last().is_some_and(|c| c.is_empty()) {
        cells.pop();
    }
    if cells.len() != cols {
        return None;
    }
    cells
        .iter()
        .map(|c| {
            let left = c.starts_with(':');
            let right = c.ends_with(':') && c.len() > 1;
            let dashes = c.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Some(Align::Center),
                (true, false) => Some(Align::Left),
                (false, true) => Some(Align::Right),
                (false, false) => None,
            })
        })
        .collect()
}

/// How many lines from `lines[0]` make a table, when they start one: a header row, a delimiter
/// row with as many columns, then every following line that has a `|` and isn't blank.
pub fn starts_table(lines: &[&str]) -> Option<usize> {
    let first = lines.first()?;
    let cols = header_columns(first)?;
    delimiter(lines.get(1)?, cols)?;
    let body = lines[2..]
        .iter()
        .take_while(|l| !l.trim().is_empty() && split_row(l).is_some())
        .count();
    Some(2 + body)
}

/// Spaces before a table line, when it can be one: up to three, and no tab (a tab-indented
/// line is code).
fn indent_of(line: &str) -> Option<usize> {
    let lead = line.len() - line.trim_start_matches(' ').len();
    (lead <= 3 && !line[lead..].starts_with('\t')).then_some(lead)
}

/// The column count of `line` read as a header row, when it can be one.
fn header_columns(line: &str) -> Option<usize> {
    indent_of(line)?;
    let cells = split_row(line)?;
    (1..=MAX_COLUMNS)
        .contains(&cells.len())
        .then_some(cells.len())
}

/// Reads a table's Markdown (its pill's body). `None` when it isn't a table.
pub fn parse(md: &str) -> Option<Table> {
    let lines: Vec<&str> = md.split('\n').collect();
    let n = starts_table(&lines)?;
    let header = split_row(lines[0])?;
    let cols = header.len();
    let aligns = delimiter(lines[1], cols)?;
    let rows = lines[2..n]
        .iter()
        .filter_map(|l| split_row(l))
        .map(|mut r| {
            if r.len() < cols {
                r.resize(cols, String::new());
            }
            r
        })
        .collect();
    let indent = " ".repeat(indent_of(lines[0]).unwrap_or(0));
    let outer = lines[0].trim_start().starts_with('|');
    Some(Table {
        header,
        aligns,
        rows,
        lines: lines[..n].iter().map(|l| Some((*l).to_owned())).collect(),
        indent,
        outer,
    })
}
