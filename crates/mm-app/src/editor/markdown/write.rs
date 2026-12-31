//! Writing a note's blocks as Markdown lines: block markers, list numbering and indents, code
//! fences, tables and kept cards, and the escapes that keep text from reading back as a block
//! marker or a table row.

use std::fmt::Write as _;

use rune::Block;

use super::write_inline::write_inline_checked;
use super::{Doc, INDENT, task_state, ui_body, ui_fence};
use crate::editor::table;

/// [`to_markdown_with`] on plain parts.
pub fn doc_to_markdown(doc: &Doc, pill: &dyn Fn(&str, &str) -> Option<String>) -> String {
    let mut out = String::new();
    // An empty note is an empty file.
    if doc.text.is_empty() && doc.blocks.iter().all(|b| *b == Block::Paragraph) {
        return out;
    }
    let mut lines: Vec<(usize, usize)> = Vec::with_capacity(doc.line_count());
    let mut start = 0;
    for (i, b) in doc.text.bytes().enumerate() {
        if b == b'\n' {
            lines.push((start, i));
            start = i + 1;
        }
    }
    lines.push((start, doc.text.len()));
    let block_of = |i: usize| doc.blocks.get(i).copied().unwrap_or(Block::Paragraph);
    let soft = |i: usize| i > 0 && doc.soft_breaks.contains(&(i as u32));

    // Numbering per list level; a non-list line ends every list.
    let mut numbers: Vec<u32> = Vec::new();
    // Byte ranges of `out` written as tables, code and cards: left alone by `guard_pipes`.
    let mut protected: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (ls, le) = lines[i];
        let block = block_of(i);
        if block == Block::Code {
            let mut j = i;
            while j < lines.len() && block_of(j) == Block::Code {
                j += 1;
            }
            let body: Vec<&str> = (i..j).map(|k| &doc.text[lines[k].0..lines[k].1]).collect();
            let fence = code_fence(&body);
            let at = out.len();
            out.push_str(&fence);
            out.push('\n');
            for line in body {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str(&fence);
            protected.push((at, out.len()));
            out.push('\n');
            numbers.clear();
            i = j;
            continue;
        }

        // A kept agent card: its pill alone on the line is the whole fenced block. A pill after
        // it that writes nothing (an answer about the card) doesn't count.
        let nothing_after = |mut at: usize| {
            while at < le {
                let Some(m) = doc.marks.iter().find(|m| {
                    m.start == at
                        && m.end <= le
                        && m.end > at
                        && m.mark.pill_id().is_some_and(|id| {
                            pill(id, &doc.text[m.start..m.end]).is_some_and(|w| w.is_empty())
                        })
                }) else {
                    return false;
                };
                at = m.end;
            }
            true
        };
        if let Some(body) = doc
            .marks
            .iter()
            .find(|m| {
                m.start == ls
                    && ls < m.end
                    && m.mark.pill_id().and_then(ui_body).is_some()
                    && nothing_after(m.end)
            })
            .and_then(|m| m.mark.pill_id())
            .and_then(ui_body)
        {
            let at = out.len();
            out.push_str(&ui_fence(body));
            protected.push((at, out.len()));
            out.push('\n');
            numbers.clear();
            i += 1;
            continue;
        }

        // A table: its pill alone on the line is the whole table.
        if let Some(md) = doc
            .marks
            .iter()
            .find(|m| m.start == ls && m.end == le && ls < le)
            .and_then(|m| m.mark.pill_id())
            .and_then(table::markdown_of)
        {
            let at = out.len();
            out.push_str(md);
            protected.push((at, out.len()));
            out.push('\n');
            numbers.clear();
            i += 1;
            continue;
        }

        // A task line: a task pill at the very start of the line.
        let task = doc
            .marks
            .iter()
            .find(|m| {
                m.start == ls
                    && m.end <= le
                    && m.mark.pill_id().is_some_and(|id| task_state(id).is_some())
            })
            .map(|m| {
                (
                    m.end,
                    task_state(m.mark.pill_id().unwrap_or_default()) == Some(true),
                )
            });
        let content_start = task.map_or(ls, |(end, _)| end);

        let mut prefix = String::new();
        let mut line_kind = LineKind::Paragraph;
        if soft(i) {
            // Continuation of the line before: indent to its content column.
            prefix.push_str(&" ".repeat(continuation_indent(doc, &lines, i, &block_of)));
            line_kind = LineKind::Continuation;
        } else if let Some((_, done)) = task {
            let level = block.list_level().unwrap_or(0) as usize;
            prefix.push_str(&" ".repeat(level * INDENT));
            prefix.push_str(if done { "- [x] " } else { "- [ ] " });
            line_kind = LineKind::ListItem;
            numbers.clear();
        } else {
            match block {
                Block::Heading(n) => {
                    let n = n.clamp(1, 6) as usize;
                    prefix.push_str(&"#".repeat(n));
                    if ls < le {
                        prefix.push(' ');
                    }
                    line_kind = LineKind::Heading;
                    numbers.clear();
                }
                Block::Bullet(l) => {
                    let l = l as usize;
                    prefix.push_str(&" ".repeat(l * INDENT));
                    prefix.push_str("- ");
                    numbers.truncate(l + 1);
                    if let Some(n) = numbers.get_mut(l) {
                        *n = 0;
                    }
                    line_kind = LineKind::ListItem;
                }
                Block::Quote => {
                    prefix.push('>');
                    if ls < le {
                        prefix.push(' ');
                    }
                    numbers.clear();
                }
                Block::Numbered(l) => {
                    let l = l as usize;
                    numbers.resize(numbers.len().max(l + 1), 0);
                    numbers.truncate(l + 1);
                    numbers[l] += 1;
                    prefix.push_str(&" ".repeat(l * INDENT));
                    let _ = write!(prefix, "{}. ", numbers[l]);
                    line_kind = LineKind::ListItem;
                }
                _ => {
                    // Paragraph (and anything outside v1, written as a paragraph). An empty line
                    // doesn't end a list, so a list split by a blank line keeps its numbers.
                    if ls < le {
                        numbers.clear();
                    }
                }
            }
        }

        let mut body = write_inline_checked(doc, content_start, le, pill);
        escape_line_start(&mut body, line_kind, task.is_some());
        for md in tables_in(doc, ls, le) {
            part_from_table(&mut body, md, prefix.is_empty());
        }

        out.push_str(&prefix);
        out.push_str(&body);
        // A soft break follows: end this line with CommonMark's hard-break backslash.
        if i + 1 < lines.len() && soft(i + 1) && block_of(i + 1) != Block::Code {
            out.push('\\');
        }
        out.push('\n');
        i += 1;
    }
    let tables: Vec<&str> = doc
        .marks
        .iter()
        .filter_map(|m| m.mark.pill_id().and_then(table::markdown_of))
        .collect();
    guard_pipes(out, &protected, &tables)
}

/// The Markdown of the tables on the line from `ls` to `le`, in order.
fn tables_in(doc: &Doc, ls: usize, le: usize) -> impl Iterator<Item = &str> {
    doc.marks
        .iter()
        .filter(move |m| ls <= m.start && m.end <= le)
        .filter_map(|m| m.mark.pill_id().and_then(table::markdown_of))
}

/// In `body`, a line where table `md` shares its place with text: an empty line after the table,
/// so other apps don't read the text as one more row, and none before it when nothing is there
/// (`starts`: nothing comes before `body` on its line).
fn part_from_table(body: &mut String, md: &str, starts: bool) {
    let Some(at) = body.find(&format!("\n{md}\n")) else {
        return;
    };
    let end = at + md.len() + 2;
    if end == body.len() {
        body.pop();
    } else {
        body.insert(end, '\n');
    }
    if at == 0 && starts {
        body.remove(0);
    }
}

/// Escapes pipes in text lines that would read back as part of a table: a line that a table
/// would start at (a header followed by what reads as a delimiter row), and a line with a `|`
/// right under a table, which would read as one more row. Lines in `protected` (tables, code and
/// cards, as byte ranges of `md`) are left alone.
fn guard_pipes(md: String, protected: &[(usize, usize)], tables: &[&str]) -> String {
    if !md.contains('|') {
        return md;
    }
    let mut starts = Vec::new();
    let mut at = 0;
    for line in md.split('\n') {
        starts.push(at);
        at += line.len() + 1;
    }
    let lines: Vec<&str> = md.split('\n').collect();
    let inside = |k: usize| {
        protected
            .iter()
            .any(|&(s, e)| s <= starts[k] && starts[k] <= e)
    };
    let table_end = |k: usize| {
        protected
            .iter()
            .any(|&(s, e)| s <= starts[k] && starts[k] + lines[k].len() == e)
            && lines[k].contains('|')
    };
    let mut fixed: Vec<String> = Vec::with_capacity(lines.len());
    let mut changed = false;
    // Lines of a table the note holds, written where it shares a line with text.
    let mut table_lines = 0;
    let mut last_table_end: Option<usize> = None;
    for k in 0..lines.len() {
        let line = lines[k];
        if table_lines > 0 {
            table_lines -= 1;
            if table_lines == 0 {
                last_table_end = Some(k);
            }
            fixed.push(line.to_owned());
            continue;
        }
        if inside(k) || !line.contains('|') {
            fixed.push(line.to_owned());
            continue;
        }
        if let Some(n) = table::starts_table(&lines[k..])
            && tables.contains(&lines[k..k + n].join("\n").as_str())
        {
            table_lines = n - 1;
            if table_lines == 0 {
                last_table_end = Some(k);
            }
            fixed.push(line.to_owned());
            continue;
        }
        let after_table =
            k > 0 && (table_end(k - 1) || last_table_end == Some(k - 1)) && !line.trim().is_empty();
        let opens = table::starts_table(&lines[k..]).is_some();
        if after_table || opens {
            fixed.push(escape_pipes(line));
            changed = true;
        } else {
            fixed.push(line.to_owned());
        }
    }
    if changed { fixed.join("\n") } else { md }
}

/// `line` with the `|`s that would separate table cells ([`table::separators`]) written `\|`.
/// Pipes in code spans are left as they are: tables don't count them either.
fn escape_pipes(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 4);
    let mut from = 0;
    for p in table::separators(line) {
        out.push_str(&line[from..p]);
        out.push_str("\\|");
        from = p + 1;
    }
    out.push_str(&line[from..]);
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Paragraph,
    Heading,
    ListItem,
    Continuation,
}

/// The column a soft-break line is indented to: the content column of the list item it
/// continues, or 0.
fn continuation_indent(
    doc: &Doc,
    lines: &[(usize, usize)],
    i: usize,
    block_of: &dyn Fn(usize) -> Block,
) -> usize {
    // Walk back to the line that started this block.
    let mut k = i;
    while k > 0 && doc.soft_breaks.contains(&(k as u32)) {
        k -= 1;
    }
    let (ls, le) = lines[k];
    let is_task = doc.marks.iter().any(|m| {
        m.start == ls && m.end <= le && m.mark.pill_id().is_some_and(|id| task_state(id).is_some())
    });
    let block = block_of(k);
    let level = block.list_level().unwrap_or(0) as usize;
    if is_task {
        return level * INDENT + 6;
    }
    match block {
        Block::Bullet(_) => level * INDENT + 2,
        Block::Numbered(_) => {
            // Width of this item's own number: count the numbered items before it at its level.
            let mut n = 0u32;
            let mut j = k as isize;
            while j >= 0 {
                let b = block_of(j as usize);
                let soft = j > 0 && doc.soft_breaks.contains(&(j as u32));
                if soft {
                    j -= 1;
                    continue;
                }
                match b {
                    Block::Numbered(l) if l as usize == level => n += 1,
                    Block::Numbered(l) | Block::Bullet(l) if (l as usize) > level => {}
                    Block::Paragraph if lines[j as usize].0 == lines[j as usize].1 => {}
                    _ => break,
                }
                j -= 1;
            }
            level * INDENT + n.max(1).to_string().len() + 2
        }
        _ => 0,
    }
}

/// A fence longer than any backtick run that starts a line of the block.
pub(super) fn code_fence(body: &[&str]) -> String {
    let mut longest = 0;
    for line in body {
        let t = line.trim_start_matches(' ');
        let n = t.bytes().take_while(|&b| b == b'`').count();
        longest = longest.max(n);
    }
    "`".repeat(longest.max(2) + 1)
}

/// Escape what would read as a block marker at the start of a written line.
fn escape_line_start(body: &mut String, kind: LineKind, task: bool) {
    if kind == LineKind::Heading {
        return;
    }
    let lead = body.len() - body.trim_start_matches([' ', '\t']).len();
    let rest = &body[lead..];
    let followed_by_space = |n: usize| rest[n..].is_empty() || rest[n..].starts_with([' ', '\t']);
    let mut at: Option<usize> = None;
    if kind == LineKind::ListItem || kind == LineKind::Continuation || task {
        // After a list marker, a task box would read as a task, and another marker as a
        // nested list (in CommonMark).
        let boxlike = ["[ ]", "[x]", "[X]"]
            .iter()
            .any(|b| rest.starts_with(b) && followed_by_space(3));
        if boxlike {
            at = Some(lead);
        }
    }
    if at.is_none() {
        let hashes = rest.bytes().take_while(|&b| b == b'#').count();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let marker = (1..=6).contains(&hashes) && followed_by_space(hashes)
            || (rest.starts_with('-') || rest.starts_with('+')) && followed_by_space(1);
        if marker {
            at = Some(lead);
        } else if (1..=9).contains(&digits)
            && rest[digits..].starts_with(['.', ')'])
            && followed_by_space(digits + 1)
        {
            at = Some(lead + digits);
        } else if rest.starts_with('>') || rest.starts_with("~~~") {
            at = Some(lead);
        } else if !rest.is_empty()
            && (rest.chars().all(|c| c == '=' || c == ' ')
                || (rest.chars().filter(|&c| c == '-').count() >= 3
                    && rest.chars().all(|c| c == '-' || c == ' ')))
        {
            // A setext underline or a thematic break.
            at = Some(lead);
        }
    }
    if let Some(at) = at {
        body.insert(at, '\\');
    }
}
