//! The export's Markdown as blocks, a line at a time: headings, list items, tasks, quotes, code
//! fences, tables, rules and images on a line of their own. Fences and tables are read as the
//! editor reads them.

use mm_ui::CellAlign;

use crate::editor::markdown::Fence;
use crate::editor::{media, table, table_view};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    Heading(usize, String),
    Para(String),
    Bullet(usize, String),
    Numbered(usize, String, String),
    Task(usize, bool, String),
    Quote(String),
    Code(Vec<String>),
    /// How each column lines up; the header, then the rows, each cell inline Markdown; and the
    /// columns' widths in percent, none when nobody set any.
    Table(Vec<CellAlign>, Vec<Vec<String>>, Vec<Option<f64>>),
    /// A line that is only an image: its label and link target.
    Image(String, String),
    Rule,
    Blank,
}

pub(super) fn blocks(md: &str) -> Vec<Block> {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut widths = Vec::new();
    while i < lines.len() {
        let line = lines[i];
        if let Some(w) = mm_ui::table_widths(line) {
            widths = w;
            i += 1;
            continue;
        }
        let widths = std::mem::take(&mut widths);
        if let Some((fence, _)) = Fence::opened_by(line) {
            let code = lines[i + 1..].iter().take_while(|l| !fence.closed_by(l));
            let code: Vec<String> = code.map(|l| (*l).to_owned()).collect();
            i += code.len() + 2;
            out.push(Block::Code(code));
            continue;
        }
        let block = line_block(line);
        // A line that reads as something else (a heading, a list item) starts no table.
        if matches!(block, Block::Para(_))
            && let Some(n) = table::starts_table(&lines[i..])
            && let Some(t) = table::parse(&lines[i..i + n].join("\n"))
        {
            let cols = t.columns();
            let aligns = table_view::column_aligns(&t);
            let rows = std::iter::once(t.header).chain(t.rows);
            // Cells past the header's count aren't shown, as in the editor.
            out.push(Block::Table(
                aligns,
                rows.map(|mut r| {
                    r.truncate(cols);
                    r
                })
                .collect(),
                widths,
            ));
            i += n;
            continue;
        }
        out.push(block);
        i += 1;
    }
    out
}

fn line_block(line: &str) -> Block {
    // A trailing `\` is a soft break; each line is printed on its own anyway.
    let line = line.strip_suffix('\\').unwrap_or(line);
    let spaces = line.chars().take_while(|c| *c == ' ').count();
    let level = spaces / 4;
    let t = line.trim_start();
    if t.trim().is_empty() {
        return Block::Blank;
    }
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
        return Block::Heading(hashes, t[hashes + 1..].to_owned());
    }
    if t.starts_with("![") {
        let chars: Vec<char> = t.trim_end().chars().collect();
        if let Some(link) = media::parse_link(&chars, 0)
            && link.end == chars.len()
        {
            return Block::Image(link.label, link.dest);
        }
    }
    if matches!(t.trim_end(), "---" | "***" | "* * *" | "___" | "- - -") {
        return Block::Rule;
    }
    for (open, done) in [("- [ ] ", false), ("- [x] ", true), ("- [X] ", true)] {
        if let Some(rest) = t.strip_prefix(open) {
            return Block::Task(level, done, rest.to_owned());
        }
    }
    for b in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(b) {
            return Block::Bullet(level, rest.to_owned());
        }
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 10 && t[digits..].starts_with(". ") {
        return Block::Numbered(level, t[..digits].to_owned(), t[digits + 2..].to_owned());
    }
    if let Some(rest) = t.strip_prefix("> ").or_else(|| t.strip_prefix('>')) {
        return Block::Quote(rest.to_owned());
    }
    Block::Para(line.trim().to_owned())
}
