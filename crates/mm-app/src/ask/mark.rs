//! Where an answer's mark goes: the end of its ask line, or, as code would take the mark for more
//! code, right under the code block that line is in.

use std::ops::Range;

use rune::{Block, TextEdit};

use super::{Asks, MARK};
use crate::editor::{Editor, line_range};

/// Where a new answer's mark goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// At this byte.
    At(usize),
    /// On a new line after the one that ends at this byte, the last of a code block.
    Below(usize),
}

impl Mark {
    /// For an ask from `line` of `doc`.
    pub(super) fn of(doc: &TextEdit, line: &Range<usize>) -> Mark {
        let lines = doc.paragraphs();
        let code = |i: usize| lines.get(i).is_some_and(|p| p.block == Block::Code);
        let Some(mut i) = lines.iter().position(|p| p.range.start == line.start) else {
            return Mark::At(line.end);
        };
        if !code(i) {
            return Mark::At(line.end);
        }
        while code(i + 1) {
            i += 1;
        }
        let end = line_range(&doc.text, lines[i].range.start).end;
        // The empty line that's often there will do.
        match lines.get(i + 1) {
            Some(next) if line_range(&doc.text, next.range.start).is_empty() => {
                Mark::At(next.range.start)
            }
            _ => Mark::Below(end),
        }
    }

    /// Puts answer `id`'s mark there. The byte it starts at.
    pub(super) fn put(self, d: &mut TextEdit, id: &str) -> usize {
        let at = match self {
            Mark::At(at) => {
                d.set_selection(at, at);
                at
            }
            Mark::Below(end) => {
                d.set_selection(end, end);
                d.insert("\n");
                d.set_block(Block::Paragraph);
                end + 1
            }
        };
        d.insert_pill(id.to_owned(), MARK);
        at
    }
}

impl Asks {
    /// What leaves the note with answer `id`'s mark at `r`: the line it was given too, when
    /// there's still nothing else on it.
    pub(super) fn mark_and_line(&self, id: &str, ed: &Editor, r: Range<usize>) -> Range<usize> {
        let own = self.answers.get(id).is_some_and(|a| a.own_line);
        if own && r.start > 0 && line_range(&ed.doc.text, r.start) == r {
            r.start - 1..r.end
        } else {
            r
        }
    }

    /// Takes the lines answers were given out of the note, as mindmirror quits: its answers go
    /// too, and an empty line nobody typed would stay. True when there were any.
    pub fn take_own_lines(&self, ed: &mut Editor) -> bool {
        let lines: Vec<_> = self
            .anchors(ed)
            .filter_map(|(r, id)| {
                let line = self.mark_and_line(id, ed, r.clone());
                (line != r).then_some(line)
            })
            .collect();
        for r in lines.iter().rev() {
            ed.doc.set_selection(r.start, r.end);
            ed.doc.insert("");
        }
        !lines.is_empty()
    }
}
