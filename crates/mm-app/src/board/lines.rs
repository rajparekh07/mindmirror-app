//! A note as a list of lines, each with its own text, block and marks, so that whole lines can
//! be moved around and put back together as the editor's text.

use rune::{Block, MarkRange};

use crate::editor::markdown::{Doc, task_state};

/// One line of the editor: its text, block, marks (offsets within the line) and whether a soft
/// break joins it to the line before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub block: Block,
    pub marks: Vec<MarkRange>,
    pub soft: bool,
}

impl Line {
    pub(super) fn plain(text: &str, block: Block) -> Line {
        Line {
            text: text.to_owned(),
            block,
            marks: Vec::new(),
            soft: false,
        }
    }

    pub(super) fn is_blank(&self) -> bool {
        self.text.trim().is_empty() && self.block == Block::Paragraph && self.marks.is_empty()
    }

    /// The task pill at the start of the line: its id and label length.
    pub(super) fn task(&self) -> Option<(&str, usize, bool)> {
        self.marks.iter().find_map(|m| {
            let id = m.mark.pill_id()?;
            let done = task_state(id)?;
            (m.start == 0).then_some((id, m.end, done))
        })
    }

    /// A top-level list item: a card starts here.
    pub(super) fn starts_card(&self) -> bool {
        !self.soft
            && match self.block {
                Block::Bullet(0) | Block::Numbered(0) => true,
                Block::Paragraph => self.task().is_some(),
                _ => false,
            }
    }

    /// The text as the board shows it: pills (the checkbox, images, files, cards, answers)
    /// left out, as one trimmed line.
    pub fn shown(&self) -> String {
        let mut out = String::new();
        let mut at = 0;
        let mut pills: Vec<&MarkRange> = self
            .marks
            .iter()
            .filter(|m| m.mark.pill_id().is_some())
            .collect();
        pills.sort_by_key(|m| m.start);
        for p in pills {
            if p.start >= at && p.end <= self.text.len() {
                out.push_str(self.text.get(at..p.start).unwrap_or(""));
                at = p.end;
            }
        }
        out.push_str(self.text.get(at..).unwrap_or(""));
        mm_ui::board::clean(&out).unwrap_or_default()
    }

    /// Holds a mark other than its task's checkbox (a pill, bold, italic, code), which
    /// retyping as plain text would lose.
    pub(super) fn has_other_marks(&self) -> bool {
        self.marks
            .iter()
            .any(|m| !(m.start == 0 && m.mark.pill_id().and_then(task_state).is_some()))
    }

    /// Holds a pill other than its task's checkbox, which retyping would lose.
    pub(super) fn has_other_pills(&self) -> bool {
        self.marks.iter().any(|m| {
            m.mark
                .pill_id()
                .is_some_and(|id| !(m.start == 0 && task_state(id).is_some()))
        })
    }

    pub(super) fn heading_level(&self) -> Option<u8> {
        match self.block {
            Block::Heading(n) => Some(n),
            _ => None,
        }
    }
}

/// The editor's model as lines.
pub fn lines_of(doc: &Doc) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (i, text) in doc.text.split('\n').enumerate() {
        let end = start + text.len();
        // A mark across a line break is cut at it; each line keeps its own part.
        let marks = doc
            .marks
            .iter()
            .filter_map(|m| {
                let (s, e) = (m.start.max(start), m.end.min(end));
                (s < e).then(|| MarkRange::new(s - start..e - start, m.mark.clone()))
            })
            .collect();
        lines.push(Line {
            text: text.to_owned(),
            block: doc.blocks.get(i).copied().unwrap_or_default(),
            marks,
            soft: i > 0 && doc.soft_breaks.contains(&(i as u32)),
        });
        start = end + 1;
    }
    lines
}

/// Lines back into the editor's model.
pub fn doc_of(lines: &[Line]) -> Doc {
    let mut doc = Doc::default();
    let mut at = 0;
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            doc.text.push('\n');
            at += 1;
        }
        doc.text.push_str(&l.text);
        doc.marks.extend(
            l.marks
                .iter()
                .map(|m| MarkRange::new(m.start + at..m.end + at, m.mark.clone())),
        );
        doc.blocks.push(l.block);
        if l.soft && i > 0 {
            doc.soft_breaks.push(i as u32);
        }
        at += l.text.len();
    }
    if lines.is_empty() {
        doc.blocks.push(Block::Paragraph);
    }
    doc.marks = crate::editor::markdown::normalize_marks(doc.marks);
    doc
}
