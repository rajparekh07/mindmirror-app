//! The note page editor: one rich Rune `TextEdit` for the whole note.
//!
//! Formats: headings, bullet and numbered lists, block quotes, checkboxes (tasks), bold, italic,
//! underline, strikethrough, inline code and code blocks. Headings, lists and code blocks are Rune blocks; bold, italic and code are
//! Rune marks; a task is an atomic pill at the start of a line (`task:<n>:open|done`), drawn as a
//! round checkbox and toggled by a click or ⇧⌘U.
//!
//! An agent's answer block (see [`crate::ask`]) has a pill in the text as its anchor and is drawn
//! under that line by `El::line_widget_auto`. [`page`] takes the field and lets the caller add
//! those before it's placed.
//!
//! Images and attachments are pills too (see [`media`]): an image drawn full width on its own
//! line, a file as a chip that opens it. Paste or drop them in; [`attach`] copies each file into
//! the note's assets folder first. [`copy_image`] copies a picture out of the note.
//!
//! Ways to format, besides ⌘B and ⌘I (Rune's own):
//! - Markdown as you type, at the start of a line: `# ` `## ` `### ` headings, `- ` `* ` bullets,
//!   `1. ` numbered, `[] ` or `[ ] ` a task, ```` ``` ```` then Return a code block. ⌘Z after the
//!   change brings back what you typed.
//! - Tables (see [`table`]): ⌥⌘T makes one, as in Notes (Ctrl+Shift+D on Linux), and so does
//!   Return after a typed header row and its `|---|---|` line. In a cell, Tab and ⇧Tab move along,
//!   Return adds a row, ↑ and ↓ move between rows, and Escape goes back to the text.
//! - Apple Notes' keys: ⇧⌘T title, ⇧⌘H heading, ⇧⌘J subheading, ⇧⌘B body, ⇧⌘M code block,
//!   ⇧⌘L checklist, ⇧⌘U check or uncheck, ⇧⌘7 bullets, ⇧⌘9 numbers, ⌘' block quote, ⌘U
//!   underline (Rune's own), ⇧⌘X strikethrough, ⌘E inline code.
//! - The toolbar over the note (see [`crate::toolbar`]) and its Aa menu ([`format`]).

pub mod attach;
pub mod attachments;
pub mod copy_image;
#[cfg(test)]
mod copy_image_tests;
pub mod format;
#[cfg(test)]
mod format_tests;
pub mod markdown;
pub mod media;
#[cfg(test)]
mod media_tests;
mod style;
pub mod table;
#[cfg(test)]
mod table_tests;
pub mod table_view;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

use rune::{Block, Key, KeyEvent, Mark, TextEdit};

pub use markdown::{TASK_DONE, TASK_OPEN, task_id, task_state};
#[cfg(test)]
pub use style::checkbox_box;
pub use style::{BODY, Look, attach_at_caret, checkbox, heading_spans, page};

/// `at`, moved back to the start of the character it falls in, and kept inside `text`.
pub(crate) fn floor_char(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The byte range of the line holding byte `at` in `text`, without the line's `\n`. An `at`
/// inside a character or past the end counts as the nearest place before it.
pub(crate) fn line_range(text: &str, at: usize) -> std::ops::Range<usize> {
    let at = floor_char(text, at);
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}

/// The note being edited.
#[derive(Clone, Debug)]
pub struct Editor {
    pub doc: TextEdit,
    /// The table cell being edited, if any (see [`table`]).
    pub cell: table::CellEdit,
    /// The picture the pointer is pressed on (see [`copy_image`]).
    pub pressed_picture: Option<String>,
    /// The caret was on an empty line right under a table when last looked at: that line's first
    /// byte (see [`Editor::part_written_under_table`]).
    pub under_table: Option<usize>,
}

impl Default for Editor {
    fn default() -> Self {
        Editor::from_markdown("")
    }
}

/// The marks the editor keeps: bold, italic, underline, strikethrough, code and pills (tasks,
/// images, attachments, answers and mentions). Links and colour are dropped on paste.
fn allowed_marks() -> [Mark; 6] {
    [
        Mark::Bold,
        Mark::Italic,
        Mark::Underline,
        Mark::Strike,
        Mark::Code,
        Mark::Pill(String::new()),
    ]
}

fn allowed_blocks() -> [Block; 11] {
    [
        Block::Paragraph,
        Block::Bullet(0),
        Block::Numbered(0),
        Block::Quote,
        Block::Code,
        Block::Heading(1),
        Block::Heading(2),
        Block::Heading(3),
        Block::Heading(4),
        Block::Heading(5),
        Block::Heading(6),
    ]
}

impl Editor {
    /// An editor holding the note `md`, caret at the start, no undo history.
    pub fn from_markdown(md: &str) -> Editor {
        let mut doc = markdown::from_markdown(md)
            .allow_marks(allowed_marks())
            .allow_blocks(allowed_blocks())
            .with_return_inserts_newline(true);
        doc.set_caret(0);
        doc.clear_history();
        Editor {
            doc,
            cell: table::CellEdit::default(),
            pressed_picture: None,
            under_table: None,
        }
    }

    /// The note as Markdown, as mm-store saves it. Answer anchors (`answer:<n>` pills) are not
    /// note text: they write nothing, so an unkept answer never reaches the file.
    pub fn to_markdown(&self) -> String {
        markdown::to_markdown_with(&self.doc, &|id, _| {
            crate::ask::is_answer(id).then(String::new)
        })
    }

    /// Replaces byte ranges of the text, all as one undoable edit: a rename's link fixes. Ranges
    /// must be sorted and not overlap; ones that touch code (a code block line or inline code) or
    /// don't fall on character boundaries are skipped, as code shows text, not links. The caret
    /// stays on the same text. Returns how many were applied.
    pub fn replace_ranges(&mut self, edits: &[(std::ops::Range<usize>, String)]) -> usize {
        let text = &self.doc.text;
        let code_lines: Vec<std::ops::Range<usize>> = self
            .doc
            .paragraphs()
            .iter()
            .filter(|p| p.block == Block::Code)
            .map(|p| p.range.clone())
            .collect();
        let code_marks: Vec<std::ops::Range<usize>> = self
            .doc
            .marks()
            .iter()
            .filter(|m| m.mark == Mark::Code)
            .map(|m| m.start..m.end)
            .collect();
        let touches = |r: &std::ops::Range<usize>, c: &std::ops::Range<usize>| {
            r.start < c.end.max(c.start + 1) && c.start < r.end.max(r.start + 1)
        };
        let mut ok: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut last_end = 0;
        for (r, s) in edits {
            let fits = r.start >= last_end
                && r.start <= r.end
                && r.end <= text.len()
                && text.is_char_boundary(r.start)
                && text.is_char_boundary(r.end);
            if !fits || code_lines.iter().chain(&code_marks).any(|c| touches(r, c)) {
                continue;
            }
            last_end = r.end;
            ok.push((r.clone(), s.clone()));
        }
        if ok.is_empty() {
            return 0;
        }
        let moved = |at: usize| -> usize {
            let mut shift: isize = 0;
            for (r, s) in &ok {
                if r.end <= at {
                    shift += s.len() as isize - (r.end - r.start) as isize;
                } else if r.start < at {
                    return (r.start as isize + shift) as usize + s.len();
                }
            }
            (at as isize + shift).max(0) as usize
        };
        let (anchor, focus) = (moved(self.doc.anchor), moved(self.doc.focus));
        self.doc.break_history_group();
        let edits = ok.clone();
        self.doc.undo_group(|d| {
            for (r, s) in edits.iter().rev() {
                d.set_selection(r.start, r.end);
                d.insert(s);
            }
        });
        self.doc.break_history_group();
        let len = self.doc.text.len();
        self.doc.set_selection(anchor.min(len), focus.min(len));
        ok.len()
    }

    /// Replaces the whole note with `doc` as one undoable edit: the board's moves and an agent's
    /// arrangement. The caret goes to the start of the line it was on, or the end. Returns
    /// false when `doc` is what the note already holds.
    pub fn replace_doc(&mut self, doc: markdown::Doc) -> bool {
        if markdown::Doc::from_edit(&self.doc) == doc {
            return false;
        }
        let caret = self.line_range(self.doc.focus).start.min(doc.text.len());
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            let len = d.text.len();
            d.set_selection(0, len);
            d.insert(&doc.text);
            d.set_marks(doc.marks.clone());
            d.set_blocks(doc.blocks.clone());
            d.set_soft_breaks(doc.soft_breaks.clone());
        });
        self.doc.break_history_group();
        let caret = if self.doc.text.is_char_boundary(caret) {
            caret
        } else {
            self.doc.text.len()
        };
        self.doc.set_caret(caret);
        true
    }

    /// Byte range of the line holding byte `at`.
    fn line_range(&self, at: usize) -> std::ops::Range<usize> {
        line_range(&self.doc.text, at)
    }

    /// The task pill at the start of the line holding `at`: its range, id and state.
    pub fn task_at_line(&self, at: usize) -> Option<(std::ops::Range<usize>, String, bool)> {
        let line = self.line_range(at);
        self.doc.pills().find_map(|(r, id)| {
            (r.start == line.start)
                .then(|| task_state(id).map(|done| (r.clone(), id.to_owned(), done)))
                .flatten()
        })
    }

    pub(crate) fn next_task_number(&self) -> u32 {
        self.doc
            .pills()
            .filter_map(|(_, id)| markdown::task_number(id))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Check or uncheck the task with pill `id`, as one undoable edit. The caret stays put.
    pub fn toggle_task(&mut self, id: &str) -> bool {
        let Some((range, done)) = self
            .doc
            .pills()
            .find(|(_, p)| *p == id)
            .and_then(|(r, p)| task_state(p).map(|d| (r, d)))
        else {
            return false;
        };
        let n = markdown::task_number(id).unwrap_or_else(|| self.next_task_number());
        let (anchor, focus) = (self.doc.anchor, self.doc.focus);
        let label = if done { TASK_OPEN } else { TASK_DONE };
        self.doc.undo_group(|d| {
            d.replace_with_pill(range, task_id(n, !done), label);
        });
        // Both labels are the same length, so the old selection is still valid.
        self.doc.set_selection(anchor, focus);
        true
    }

    /// Lines touched by the selection, as their start offsets (last first, so edits at one
    /// don't move the next).
    fn selected_line_starts(&self) -> Vec<usize> {
        let (a, b) = (
            self.doc.anchor.min(self.doc.focus),
            self.doc.anchor.max(self.doc.focus),
        );
        let mut starts = vec![self.line_range(a).start];
        let mut at = a;
        while let Some(i) = self.doc.text[at..b.min(self.doc.text.len())].find('\n') {
            at += i + 1;
            starts.push(at);
        }
        starts.reverse();
        starts
    }

    /// ⇧⌘L: lines with a task lose it; otherwise every selected line becomes an open task.
    pub fn toggle_checklist(&mut self) {
        let starts = self.selected_line_starts();
        let all_tasks = starts.iter().all(|&s| self.task_at_line(s).is_some());
        let mut n = self.next_task_number();
        let (anchor, focus) = (self.doc.anchor, self.doc.focus);
        let mut shift: isize = 0;
        self.doc.break_history_group();
        let ops: Vec<(usize, Option<std::ops::Range<usize>>)> = starts
            .iter()
            .map(|&s| (s, self.task_at_line(s).map(|t| t.0)))
            .collect();
        self.doc.undo_group(|d| {
            for (s, task) in ops {
                match (all_tasks, task) {
                    (true, Some(r)) => {
                        shift -= (r.end - r.start) as isize;
                        d.set_selection(r.start, r.end);
                        d.insert("");
                    }
                    (false, None) => {
                        d.set_caret(s);
                        d.set_block(Block::Paragraph);
                        d.set_caret(s);
                        d.insert_pill(task_id(n, false), TASK_OPEN);
                        shift += TASK_OPEN.len() as isize;
                        n += 1;
                    }
                    _ => {}
                }
            }
        });
        // Keep the caret on the same text when there was a single caret.
        if anchor == focus {
            let at = (focus as isize + shift).clamp(0, self.doc.text.len() as isize) as usize;
            let line = self.line_range(at.min(self.doc.text.len()));
            let at = at.max(
                self.task_at_line(line.start)
                    .map_or(line.start, |t| t.0.end),
            );
            self.doc.set_caret(at);
        }
    }

    /// ⇧⌘U: check or uncheck the task on the caret's line.
    pub fn toggle_task_at_caret(&mut self) -> bool {
        match self.task_at_line(self.doc.focus) {
            Some((_, id, _)) => self.toggle_task(&id),
            None => false,
        }
    }

    /// Set the block of the selected lines, as one undo step. A heading or code block takes a
    /// task's checkbox away.
    pub fn set_block(&mut self, block: Block) {
        let (anchor, focus) = (self.doc.anchor, self.doc.focus);
        let starts = self.selected_line_starts();
        let tasks: Vec<std::ops::Range<usize>> = if block == Block::Paragraph {
            Vec::new()
        } else {
            starts
                .iter()
                .filter_map(|&s| self.task_at_line(s).map(|t| t.0))
                .collect()
        };
        let removed: usize = tasks.iter().map(|r| r.end - r.start).sum();
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            for r in tasks {
                d.set_selection(r.start, r.end);
                d.insert("");
            }
            d.set_selection(
                anchor.saturating_sub(removed),
                focus.saturating_sub(removed),
            );
            d.set_block(block);
        });
    }

    /// Handle a key before the field does. True consumes it.
    pub fn key(&mut self, ev: &KeyEvent) -> bool {
        if !self.doc.focused {
            return false;
        }
        let m = ev.mods;
        if crate::desktop::is_table_key(ev) {
            return self.insert_table();
        }
        if let Key::Text(typed) = &ev.key
            && !m.cmd
            && !m.ctrl
            && self.part_from_table()
        {
            // Typed here and not by the field, which goes by the text as it last drew it.
            self.doc.insert(typed);
            return true;
        }
        match &ev.key {
            Key::Command(c) if m.shift && !m.alt => {
                let block = match c.to_ascii_lowercase() {
                    't' => Some(Block::Heading(1)),
                    'h' => Some(Block::Heading(2)),
                    'j' => Some(Block::Heading(3)),
                    'b' => Some(Block::Paragraph),
                    'm' => Some(Block::Code),
                    '7' | '&' => Some(Block::Bullet(0)),
                    '9' | '(' => Some(Block::Numbered(0)),
                    'l' => {
                        self.toggle_checklist();
                        return true;
                    }
                    'x' => {
                        self.toggle_inline(Mark::Strike);
                        return true;
                    }
                    'u' => {
                        self.toggle_task_at_caret();
                        return true;
                    }
                    _ => None,
                };
                match block {
                    Some(b) => {
                        // Pressing a list key on a list takes it off, as in Notes.
                        self.toggle_block(b);
                        true
                    }
                    None => false,
                }
            }
            Key::Command('\'') if !m.shift && !m.alt => {
                self.toggle_block(Block::Quote);
                true
            }
            Key::Command('e') if !m.shift && !m.alt => {
                self.doc.toggle_mark(Mark::Code);
                true
            }
            Key::Text(s) if s == " " && !m.cmd && !m.alt && !m.ctrl => self.markdown_shortcut(),
            Key::Enter if !m.cmd && !m.shift && !m.alt && !m.ctrl => self.enter(),
            _ => false,
        }
    }

    /// Space at the end of a Markdown marker typed at the start of a paragraph line.
    fn markdown_shortcut(&mut self) -> bool {
        if self.doc.anchor != self.doc.focus || self.doc.current_block() != Block::Paragraph {
            return false;
        }
        let caret = self.doc.focus;
        let line = self.line_range(caret);
        if self.task_at_line(caret).is_some() {
            return false;
        }
        let typed = &self.doc.text[line.start..caret];
        enum To {
            Block(Block),
            Task(bool),
        }
        let to = match typed {
            "#" => To::Block(Block::Heading(1)),
            "##" => To::Block(Block::Heading(2)),
            "###" => To::Block(Block::Heading(3)),
            "-" | "*" | "+" => To::Block(Block::Bullet(0)),
            "[]" | "[ ]" => To::Task(false),
            "[x]" | "[X]" => To::Task(true),
            t if t.ends_with(['.', ')'])
                && (2..=4).contains(&t.len())
                && t[..t.len() - 1].bytes().all(|b| b.is_ascii_digit()) =>
            {
                To::Block(Block::Numbered(0))
            }
            _ => return false,
        };
        // The space first, as its own undo step, so ⌘Z after the change gives back "# ".
        self.doc.insert(" ");
        self.doc.break_history_group();
        let n = self.next_task_number();
        let start = line.start;
        self.doc.undo_group(|d| {
            d.set_selection(start, caret + 1);
            d.insert("");
            match to {
                To::Block(b) => d.set_block(b),
                To::Task(done) => {
                    d.insert_pill(task_id(n, done), if done { TASK_DONE } else { TASK_OPEN })
                }
            }
        });
        self.doc.break_history_group();
        true
    }

    /// Return: ```` ``` ```` opens a code block, and a task line makes the next task (or, when
    /// empty, ends the checklist).
    fn enter(&mut self) -> bool {
        if self.doc.anchor != self.doc.focus {
            return false;
        }
        if self.typed_table() {
            return true;
        }
        let caret = self.doc.focus;
        let line = self.line_range(caret);
        let text = &self.doc.text[line.clone()];
        if self.doc.current_block() == Block::Paragraph
            && caret == line.end
            && text.starts_with("```")
            && !text[3..].contains('`')
            && self.task_at_line(caret).is_none()
        {
            self.doc.break_history_group();
            self.doc.undo_group(|d| {
                d.set_selection(line.start, line.end);
                d.insert("");
                d.set_block(Block::Code);
            });
            return true;
        }
        let Some((pill, _, _)) = self.task_at_line(caret) else {
            return false;
        };
        if caret < pill.end {
            return false; // Return before the checkbox: a plain new line above.
        }
        if self.doc.text[pill.end..line.end].trim().is_empty() {
            // Return on an empty task ends the checklist, as in Notes.
            self.doc.break_history_group();
            self.doc.undo_group(|d| {
                d.set_selection(pill.start, line.end);
                d.insert("");
            });
            return true;
        }
        let n = self.next_task_number();
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            d.insert("\n");
            d.set_block(Block::Paragraph);
            d.insert_pill(task_id(n, false), TASK_OPEN);
        });
        true
    }
}
