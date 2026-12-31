//! Reading Markdown into the editor's parts, a line at a time: fences, tables, kept cards,
//! headings, quotes, list items and tasks. Each line's text goes through
//! [`super::read_inline`].

use rune::{Block, Mark, MarkRange};

use super::read_inline::parse_inline;
use super::{
    Doc, INDENT, MAX_LEVEL, TASK_DONE, TASK_OPEN, UI_MARK, normalize_marks, task_id, ui_id,
};
use crate::editor::table;

/// The editor's parts from Markdown. Never fails: what the editor has no format for reads as text.
/// An open code fence: its character (a backtick or a tilde) and how many of them it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fence {
    ch: u8,
    len: usize,
}

impl Fence {
    /// The fence `line` (without its line end) opens, and what follows it on the line (its
    /// info): at most 3 spaces in, 3 or more backticks or tildes, and a backtick fence's info
    /// has no backtick.
    pub(crate) fn opened_by(line: &str) -> Option<(Fence, &str)> {
        let t = line.trim_start_matches(' ');
        if line.len() - t.len() > 3 {
            return None;
        }
        let ch = t.bytes().next().unwrap_or(0);
        if ch != b'`' && ch != b'~' {
            return None;
        }
        let len = t.bytes().take_while(|&b| b == ch).count();
        let info = &t[len..];
        (len >= 3 && !(ch == b'`' && info.contains('`'))).then_some((Fence { ch, len }, info))
    }

    /// Whether `line` closes this fence: at most 3 spaces in, the same character at least as
    /// many times, and nothing after it.
    pub(crate) fn closed_by(self, line: &str) -> bool {
        let t = line.trim_start_matches(' ');
        let n = t.bytes().take_while(|&b| b == self.ch).count();
        line.len() - t.len() <= 3 && n >= self.len && t[n..].trim().is_empty()
    }
}

pub fn markdown_to_doc(md: &str) -> Doc {
    let md = md.replace("\r\n", "\n");
    let md = md.strip_suffix('\n').unwrap_or(&md);
    let mut doc = Doc::default();
    let mut task_n: u32 = 0;
    // List indent stack (columns of the open list items' markers).
    let mut stack: Vec<usize> = Vec::new();
    // The code fence the lines are in.
    let mut fence: Option<Fence> = None;
    // Inside a fenced `a2ui` block: its lines so far. It becomes one kept-card line.
    let mut card: Option<Vec<&str>> = None;
    // The previous line ended with a hard-break backslash: (block, content indent).
    let mut cont: Option<(Block, usize)> = None;
    let mut first = true;

    let all: Vec<&str> = md.split('\n').collect();
    let mut next = 0;
    while next < all.len() {
        let raw = all[next];
        next += 1;
        let mut push_line =
            |doc: &mut Doc, text: &str, marks: Vec<MarkRange>, block: Block, soft: bool| {
                if !first {
                    doc.text.push('\n');
                }
                let base = doc.text.len();
                let line = doc.blocks.len() as u32;
                doc.text.push_str(text);
                doc.marks.extend(
                    marks
                        .into_iter()
                        .map(|m| MarkRange::new(m.start + base..m.end + base, m.mark)),
                );
                doc.blocks.push(block);
                if soft && line > 0 {
                    doc.soft_breaks.push(line);
                }
                first = false;
            };

        if let Some(open) = fence {
            if open.closed_by(raw) {
                fence = None;
                if let Some(lines) = card.take() {
                    let id = ui_id(&lines.join("\n"));
                    let marks = vec![MarkRange::new(0..UI_MARK.len(), Mark::Pill(id))];
                    push_line(&mut doc, UI_MARK, marks, Block::Paragraph, false);
                }
            } else if let Some(lines) = &mut card {
                lines.push(raw);
            } else {
                push_line(&mut doc, raw, Vec::new(), Block::Code, false);
            }
            continue;
        }

        if let Some((block, indent)) = cont.take() {
            let (line, ends_soft) = strip_hard_break(raw);
            let lead = line.len() - line.trim_start_matches(' ').len();
            let line = &line[lead.min(indent)..];
            let (text, marks) = parse_inline(line);
            push_line(&mut doc, &text, marks, block, true);
            if ends_soft {
                cont = Some((block, indent));
            }
            continue;
        }

        let cols = raw.len() - raw.trim_start_matches(' ').len();

        // Fenced code.
        if let Some((open, info)) = Fence::opened_by(raw) {
            fence = Some(open);
            if info.trim() == "a2ui" {
                card = Some(Vec::new());
            }
            stack.clear();
            continue;
        }

        let (line, ends_soft) = strip_hard_break(raw);
        let t = &line[cols.min(line.len())..];

        // Heading.
        let hashes = t.bytes().take_while(|&b| b == b'#').count();
        if cols <= 3
            && (1..=6).contains(&hashes)
            && (t.len() == hashes || t[hashes..].starts_with(' '))
        {
            let body = t[hashes..].strip_prefix(' ').unwrap_or(&t[hashes..]);
            let (text, marks) = parse_inline(body);
            let block = Block::Heading(hashes as u8);
            push_line(&mut doc, &text, marks, block, false);
            stack.clear();
            if ends_soft {
                cont = Some((block, 0));
            }
            continue;
        }

        // Quote: one level, its text inline (see the module docs).
        if cols <= 3
            && let Some(body) = t.strip_prefix('>')
        {
            let body = body.strip_prefix(' ').unwrap_or(body);
            let (text, marks) = parse_inline(body);
            push_line(&mut doc, &text, marks, Block::Quote, false);
            stack.clear();
            if ends_soft {
                cont = Some((Block::Quote, 0));
            }
            continue;
        }

        // List item.
        if let Some((marker_len, numbered)) = list_marker(t) {
            let level = list_level(&mut stack, cols);
            let body = &t[marker_len..];
            let body = body.strip_prefix(' ').unwrap_or(body);
            let content_indent = cols + marker_len + 1;
            if !numbered && let Some((done, rest)) = task_box(body) {
                task_n += 1;
                let label = if done { TASK_DONE } else { TASK_OPEN };
                let (text, marks) = parse_inline(rest);
                let mut all = vec![MarkRange::new(
                    0..label.len(),
                    Mark::Pill(task_id(task_n, done)),
                )];
                all.extend(
                    marks.into_iter().map(|m| {
                        MarkRange::new(m.start + label.len()..m.end + label.len(), m.mark)
                    }),
                );
                push_line(
                    &mut doc,
                    &format!("{label}{text}"),
                    all,
                    Block::Paragraph,
                    false,
                );
                if ends_soft {
                    cont = Some((Block::Paragraph, content_indent + 4));
                }
                continue;
            }
            let block = if numbered {
                Block::Numbered(level)
            } else {
                Block::Bullet(level)
            };
            let (text, marks) = parse_inline(body);
            push_line(&mut doc, &text, marks, block, false);
            if ends_soft {
                cont = Some((block, content_indent));
            }
            continue;
        }

        // A table: its header, delimiter and rows become one line holding the table's pill.
        if let Some(n) = table::starts_table(&all[next - 1..]) {
            let md = all[next - 1..next - 1 + n].join("\n");
            let marks = vec![MarkRange::new(
                0..table::TABLE_MARK.len(),
                Mark::Pill(table::pill_id(&md)),
            )];
            push_line(&mut doc, table::TABLE_MARK, marks, Block::Paragraph, false);
            stack.clear();
            next += n - 1;
            continue;
        }

        // Paragraph (an empty line keeps a list's indents, anything else ends the list).
        if !line.is_empty() {
            stack.clear();
        }
        let (text, marks) = parse_inline(&line);
        push_line(&mut doc, &text, marks, Block::Paragraph, false);
        if ends_soft {
            cont = Some((Block::Paragraph, 0));
        }
    }
    // An `a2ui` block the file never closed stays as the code it is, so nothing is lost.
    for line in card.unwrap_or_default() {
        if !first {
            doc.text.push('\n');
        }
        doc.text.push_str(line);
        doc.blocks.push(Block::Code);
        first = false;
    }
    doc.marks = normalize_marks(doc.marks);
    doc
}

/// `line` without a trailing hard-break backslash, and whether it had one (an odd run of
/// backslashes at the end: an even run is escaped backslashes).
fn strip_hard_break(line: &str) -> (String, bool) {
    let n = line.bytes().rev().take_while(|&b| b == b'\\').count();
    if n % 2 == 1 {
        (line[..line.len() - 1].to_owned(), true)
    } else {
        (line.to_owned(), false)
    }
}

/// `(marker length, numbered)` when `t` starts with a list marker followed by a space or the end.
fn list_marker(t: &str) -> Option<(usize, bool)> {
    let b = t.as_bytes();
    let after = |n: usize| t.len() == n || b[n] == b' ';
    if matches!(b.first(), Some(b'-' | b'*' | b'+')) && after(1) {
        return Some((1, false));
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && matches!(b.get(digits), Some(b'.' | b')')) && after(digits + 1)
    {
        return Some((digits + 1, true));
    }
    None
}

/// The level of a list item whose marker is at column `cols`. A list that starts indented (after
/// a paragraph broke the list) counts 4 columns per level, as the writer indents.
fn list_level(stack: &mut Vec<usize>, cols: usize) -> u8 {
    if stack.is_empty() {
        let level = (cols / INDENT).min(MAX_LEVEL as usize);
        stack.extend((0..level).map(|l| l * INDENT));
        stack.push(cols);
        return level as u8;
    }
    while stack.last().is_some_and(|&top| top >= cols) {
        stack.pop();
    }
    let level = stack.len().min(MAX_LEVEL as usize);
    stack.push(cols);
    level as u8
}

/// `Some((done, rest))` when a list item's text starts with a task box.
fn task_box(body: &str) -> Option<(bool, &str)> {
    let done = match body.get(..3)? {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    let rest = &body[3..];
    if rest.is_empty() {
        return Some((done, rest));
    }
    rest.strip_prefix(' ').map(|r| (done, r))
}
