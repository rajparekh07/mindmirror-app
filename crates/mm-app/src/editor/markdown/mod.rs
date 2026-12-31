//! Markdown in and out of the note editor, for the formats the editor has and no others.
//!
//! The editor's model is a [`TextEdit`]: one `\n`-separated line per paragraph, a [`Block`] per
//! line, inline [`Mark`]s as byte ranges, and soft breaks (Shift+Return). This module maps that
//! model to and from a small, predictable Markdown dialect:
//!
//! | Editor | Markdown |
//! | --- | --- |
//! | `Heading(n)` | `#`×n then a space |
//! | `Bullet(l)` | 4 spaces × l, `- ` |
//! | `Numbered(l)` | 4 spaces × l, `1. `, `2. `, ... (numbers are rewritten on save) |
//! | task pill at the start of a line | `- [ ] ` / `- [x] ` |
//! | `Code` lines | a fenced block (```` ``` ````) |
//! | `Bold` / `Italic` / `Code` marks | `**b**` / `*i*` / `` `c` `` |
//! | `Strike` / `Underline` marks | `~~s~~` (GFM), or `<s>s</s>` where `~~` can't open or close / `<u>u</u>` (Markdown has no underline); `<del>` reads as strikethrough too |
//! | `Quote` | `> ` |
//! | soft break | a `\` at the end of the line before (CommonMark's hard break) |
//! | image pill (`img:<target>`) | `![label](target)` |
//! | attachment pill (`file:<target>`) | `[label](target)` |
//! | mention pill (`at:<kind>:<target>`, see [`crate::mention`]) | `[@label](mindmirror:<kind>/<target>)` |
//! | one of the setup guide's links (`open:<address>`, see [`crate::guide`]) | `[label](address)` |
//! | kept agent card: a `ui:<body>` pill alone on its line | a fenced ```` ```a2ui ```` block holding `<body>` |
//! | table: a `table:<markdown>` pill alone on its line | the table's lines (see [`super::table`]) |
//! | empty line | empty line |
//!
//! Every editor line is one Markdown line (tables and kept cards aside), so a note's lines stay where the user put them (as
//! in Obsidian and Bear). Reading follows CommonMark for inline emphasis and code spans, so notes
//! written elsewhere read sensibly; anything the editor has no format for reads as plain text.
//!
//! What doesn't survive a trip through Markdown (all documented in the tests):
//! - A numbered list's first number (the editor numbers from 1).
//! - A code fence's language tag.
//! - Bold, italic, strikethrough or underline on leading or trailing spaces (the spaces move
//!   outside the delimiters).
//! - A quote's nesting (`> > a` reads as one quote holding `> a`) and block markers inside a
//!   quote (`> - a` reads as a quote line holding `- a`): the editor's quote is one level of plain
//!   lines.
//! - An indented or numbered task item reads back as a top-level task.
//! - Bold or italic whose edge sits between punctuation and a letter (`**a.**b`): CommonMark
//!   can't express it, so it reads back as plain text.
//! - A link or image title (`[a](b.pdf "title")`), and an image's or link's empty text (it reads
//!   back as the file name). Links to web pages and absolute paths stay plain text.
//!
//! Text with pipes that would read back as part of a table (a header followed by what reads as
//! a delimiter row, or a line right under a table) is written with its `|`s escaped, so it stays
//! text.
//!
//! Plain text that would read as a link to a local file (`[a](b.pdf)` typed as text) or as a
//! mention (`[@a](mindmirror:note/x)`) is written with its `[` escaped, so it stays text.
//!
//! Writing is in [`write`] (blocks and lines) and [`write_inline`] (a line's marks); reading in
//! [`read`] (lines to blocks) and [`read_inline`] (a line's marks). This file holds the parts
//! they share: [`Doc`], the ids of task and kept-card pills, and the entry points.

mod read;
mod read_inline;
mod write;
mod write_inline;

use rune::{Block, Mark, MarkRange, TextEdit};

pub(crate) use read::Fence;
pub use read::markdown_to_doc;
pub use read_inline::parse_inline;
pub(crate) use read_inline::parse_inline_with;
use write::code_fence;
pub use write::doc_to_markdown;
use write_inline::write_inline_checked;

/// Label of an open task's pill. The pill's id carries the state too (`task:<n>:open`).
pub const TASK_OPEN: &str = "☐";
/// Label of a done task's pill (`task:<n>:done`).
pub const TASK_DONE: &str = "☑";

/// Label of a kept agent card's pill (`ui:<A2UI body>`); the card is drawn under its line.
pub const UI_MARK: &str = "▦";
/// Prefix of a kept agent card's pill id. The rest of the id is the card's A2UI, as the note
/// stores it inside a fenced `a2ui` block.
pub const UI_PREFIX: &str = "ui:";

/// A kept card's pill id for the A2UI `body` of its fenced block.
pub fn ui_id(body: &str) -> String {
    format!("{UI_PREFIX}{body}")
}

/// The A2UI body of a kept card's pill id.
pub fn ui_body(id: &str) -> Option<&str> {
    id.strip_prefix(UI_PREFIX)
}

/// A kept card's fenced block, with a fence no line of `body` can close.
fn ui_fence(body: &str) -> String {
    let lines: Vec<&str> = body.split('\n').collect();
    let fence = code_fence(&lines);
    format!("{fence}a2ui\n{body}\n{fence}")
}

/// Deepest list level the editor keeps (Rune's own limit).
const MAX_LEVEL: u8 = rune::MAX_LIST_LEVEL;
/// Spaces per list level when writing.
const INDENT: usize = 4;

/// A task pill's id: `task:<n>:open` or `task:<n>:done`.
pub fn task_id(n: u32, done: bool) -> String {
    format!("task:{n}:{}", if done { "done" } else { "open" })
}

/// `Some(done)` when `id` is a task pill's id.
pub fn task_state(id: &str) -> Option<bool> {
    let rest = id.strip_prefix("task:")?;
    let (n, state) = rest.split_once(':')?;
    n.parse::<u32>().ok()?;
    match state {
        "open" => Some(false),
        "done" => Some(true),
        _ => None,
    }
}

/// The number in a task pill's id.
pub fn task_number(id: &str) -> Option<u32> {
    id.strip_prefix("task:")?.split_once(':')?.0.parse().ok()
}

/// The editor's model as plain parts, one entry of `blocks` per line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    pub text: String,
    pub marks: Vec<MarkRange>,
    pub blocks: Vec<Block>,
    /// Lines (> 0) joined to the line before by a soft break.
    pub soft_breaks: Vec<u32>,
}

impl Doc {
    /// The parts of `edit`, with marks sorted and adjacent same-kind marks merged.
    pub fn from_edit(edit: &TextEdit) -> Doc {
        let paras = edit.paragraphs();
        let blocks = paras.iter().map(|p| p.block).collect();
        let soft_breaks = paras
            .iter()
            .filter(|p| p.soft_break)
            .map(|p| p.index as u32)
            .collect();
        Doc {
            text: edit.text.clone(),
            marks: normalize_marks(edit.marks().to_vec()),
            blocks,
            soft_breaks,
        }
    }

    /// A rich [`TextEdit`] holding these parts, with no undo history.
    pub fn into_edit(self) -> TextEdit {
        let mut edit = TextEdit::from_parts(self.text, self.marks, self.blocks).rich();
        if !self.soft_breaks.is_empty() {
            edit.set_soft_breaks(self.soft_breaks);
        }
        edit.clear_history();
        edit
    }

    fn line_count(&self) -> usize {
        1 + self.text.bytes().filter(|&b| b == b'\n').count()
    }
}

/// Sort marks and merge touching or overlapping ranges of the same mark.
pub fn normalize_marks(mut marks: Vec<MarkRange>) -> Vec<MarkRange> {
    marks.retain(|m| m.start < m.end);
    marks.sort_by(|a, b| {
        (a.start, a.end)
            .cmp(&(b.start, b.end))
            .then_with(|| format!("{:?}", a.mark).cmp(&format!("{:?}", b.mark)))
    });
    let mut out: Vec<MarkRange> = Vec::with_capacity(marks.len());
    for m in marks {
        let mergeable = !matches!(m.mark, Mark::Pill(_));
        if mergeable
            && let Some(prev) = out
                .iter_mut()
                .rev()
                .find(|p| p.mark == m.mark && p.end >= m.start)
        {
            prev.end = prev.end.max(m.end);
            continue;
        }
        out.push(m);
    }
    out.sort_by_key(|m| (m.start, m.end));
    out
}

/// The inline Markdown of a one-line field's text and marks: a table cell's contents.
pub fn inline_markdown(edit: &TextEdit) -> String {
    let doc = Doc::from_edit(edit);
    write_inline_checked(&doc, 0, doc.text.len(), &|_, _| None)
}

/// The note as Markdown; `pill(id, label)` gives the Markdown for a non-task pill (`None`: the
/// default, which is image and attachment syntax (`![…](…)` and `[…](…)`) for media pills and
/// the label as text for the rest; `Some("")`: nothing).
pub fn to_markdown_with(edit: &TextEdit, pill: &dyn Fn(&str, &str) -> Option<String>) -> String {
    doc_to_markdown(&Doc::from_edit(edit), pill)
}

/// A rich [`TextEdit`] from Markdown, with no undo history.
pub fn from_markdown(md: &str) -> TextEdit {
    markdown_to_doc(md).into_edit()
}
