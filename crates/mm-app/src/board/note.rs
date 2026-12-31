//! Reading a note's lines as a title, columns and cards, what the board shows of them, and the
//! changes the user makes on the board (move, add, rename, tick), written back as lines.

use mm_ui::{BoardEdit, BoardView, CardAt, ViewCard, ViewColumn};
use rune::{Block, Mark, MarkRange};

use super::lines::Line;
use crate::editor::markdown::{TASK_OPEN, task_id};

/// Heading level for a note's first columns, when it has no headings yet: `##`.
const NEW_LEVEL: u8 = 2;

/// Where a card was before an arrangement: its body and its index there.
pub(super) type Origin = (Place, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Lead,
    Column(usize),
}

/// A run of lines holding cards. A card is its list item's line and the lines that continue
/// it: nested items, soft breaks and a code block right under it. Every other line (a
/// paragraph, a blank line, an image) is loose: it stays where it is when cards move, kept with
/// the number of cards before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Body {
    pub(super) cards: Vec<Vec<Line>>,
    /// Loose lines, in order, each with how many cards come before it.
    loose: Vec<(usize, Line)>,
}

impl Line {
    /// Continues the card above: a nested item, a soft break, or a code block line.
    fn continues_card(&self) -> bool {
        self.soft
            || matches!(self.block, Block::Bullet(l) | Block::Numbered(l) if l > 0)
            || self.block == Block::Code
            || self.pills_only()
    }

    /// Holds nothing but pills (an image, a file, a kept card): it belongs to the item above.
    fn pills_only(&self) -> bool {
        self.block == Block::Paragraph
            && self.task().is_none()
            && self.marks.iter().any(|m| m.mark.pill_id().is_some())
            && self.shown().is_empty()
    }
}

impl Body {
    fn read(lines: &[Line]) -> Body {
        let mut b = Body::default();
        let mut in_card = false;
        for l in lines {
            if l.starts_card() {
                b.cards.push(vec![l.clone()]);
                in_card = true;
            } else if in_card && l.continues_card() {
                if let Some(card) = b.cards.last_mut() {
                    card.push(l.clone());
                }
            } else {
                in_card = false;
                b.loose.push((b.cards.len(), l.clone()));
            }
        }
        b
    }

    pub(super) fn write(&self, out: &mut Vec<Line>) {
        let mut loose = self.loose.iter().peekable();
        for k in 0..=self.cards.len() {
            while let Some((_, l)) = loose.next_if(|(n, _)| (*n).min(self.cards.len()) == k) {
                out.push(l.clone());
            }
            if let Some(card) = self.cards.get(k) {
                out.extend(card.iter().cloned());
            }
        }
    }

    fn remove_card(&mut self, j: usize) -> Vec<Line> {
        for (n, _) in self.loose.iter_mut() {
            if *n > j {
                *n -= 1;
            }
        }
        self.cards.remove(j)
    }

    /// Puts `card` before card `j`, or after the last card when `j` is past the end: before
    /// the lines that follow the list, such as the blank line ahead of the next heading.
    fn insert_card(&mut self, j: usize, card: Vec<Line>) {
        let len = self.cards.len();
        let j = j.min(len);
        let empty = len == 0;
        if empty {
            // No list yet: the card goes after the column's own text, before its blank lines.
            let text_end = self.loose.iter().rposition(|(_, l)| !l.is_blank());
            for (i, (n, _)) in self.loose.iter_mut().enumerate() {
                if text_end.is_none_or(|e| i > e) {
                    *n = 1;
                }
            }
        } else {
            for (n, _) in self.loose.iter_mut() {
                if *n > j || (j == len && *n == len) {
                    *n += 1;
                }
            }
        }
        self.cards.insert(j, card);
    }

    /// Replaces the cards with `cards`, each with where it came from, for [`arrange`]. Loose
    /// lines stay with the card they followed while it is still here (or the nearest earlier
    /// one that is), lines before the first card stay first, and blank lines at the very end
    /// stay last. `me` names this body among the places cards come from.
    pub(super) fn rebuild(&mut self, me: Place, cards: Vec<(Origin, Vec<Line>)>) {
        let old_len = self.cards.len();
        let mut new_pos = vec![None; old_len];
        for (p, ((place, j), _)) in cards.iter().enumerate() {
            if *place == me && *j < old_len {
                new_pos[*j] = Some(p);
            }
        }
        let n = cards.len();
        let mut loose: Vec<(usize, usize, Line)> = self
            .loose
            .drain(..)
            .map(|(k, l)| {
                // Text after the whole list stays after it, even when the last card left.
                let key = if k >= old_len && old_len > 0 {
                    n
                } else if k == 0 {
                    0
                } else {
                    (0..k.min(old_len))
                        .rev()
                        .find_map(|j| new_pos[j])
                        .map_or(0, |p| p + 1)
                };
                (key, k, l)
            })
            .collect();
        loose.sort_by_key(|(key, _, _)| *key);
        // Two blank lines that a removed card stood between: keep one.
        let mut i = 0;
        while i + 1 < loose.len() {
            let (a, b) = (&loose[i], &loose[i + 1]);
            if a.0 == b.0 && a.1 != b.1 && a.2.is_blank() && b.2.is_blank() {
                loose.remove(i + 1);
            } else {
                i += 1;
            }
        }
        self.loose = loose.into_iter().map(|(key, _, l)| (key, l)).collect();
        self.cards = cards.into_iter().map(|(_, c)| c).collect();
    }

    pub(super) fn ends_blank(&self) -> bool {
        let mut out = Vec::new();
        self.write(&mut out);
        out.last().is_some_and(Line::is_blank)
    }

    pub(super) fn push_blank(&mut self) {
        self.loose
            .push((self.cards.len(), Line::plain("", Block::Paragraph)));
    }

    /// Drops blank lines at the very end.
    pub(super) fn trim_end(&mut self) {
        let len = self.cards.len();
        while self
            .loose
            .last()
            .is_some_and(|(n, l)| *n >= len && l.is_blank())
        {
            self.loose.pop();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Column {
    pub(super) heading: Line,
    pub(super) body: Body,
}

/// A note read as a board.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Note {
    /// Lines up to and including the title.
    pub(super) title: Vec<Line>,
    /// What comes between the title and the first column.
    pub(super) lead: Body,
    pub(super) columns: Vec<Column>,
    /// The columns' heading level.
    pub(super) level: u8,
}

impl Note {
    pub(super) fn read(lines: &[Line]) -> Note {
        let title_end = lines
            .iter()
            .position(|l| !l.text.trim().is_empty())
            .map_or(lines.len(), |i| i + 1);
        let level = lines[title_end..]
            .iter()
            .filter_map(Line::heading_level)
            .min();
        let Some(level) = level else {
            return Note {
                title: lines[..title_end].to_vec(),
                lead: Body::read(&lines[title_end..]),
                columns: Vec::new(),
                level: NEW_LEVEL,
            };
        };
        let starts: Vec<usize> = (title_end..lines.len())
            .filter(|&i| lines[i].heading_level().is_some_and(|n| n <= level))
            .collect();
        let first = starts.first().copied().unwrap_or(lines.len());
        let columns = starts
            .iter()
            .enumerate()
            .map(|(k, &s)| {
                let end = starts.get(k + 1).copied().unwrap_or(lines.len());
                Column {
                    heading: lines[s].clone(),
                    body: Body::read(&lines[s + 1..end]),
                }
            })
            .collect();
        Note {
            title: lines[..title_end].to_vec(),
            lead: Body::read(&lines[title_end..first]),
            columns,
            level,
        }
    }

    pub(super) fn write(&self) -> Vec<Line> {
        let mut out = self.title.clone();
        self.lead.write(&mut out);
        for c in &self.columns {
            out.push(c.heading.clone());
            c.body.write(&mut out);
        }
        out
    }

    /// Items before the first heading are a column of their own on the board, first and with
    /// no title, while there are any: every card in the note shows somewhere.
    pub(super) fn lead_shown(&self) -> bool {
        !self.lead.cards.is_empty()
    }

    /// The heading column that board column `i` is, or `None` for the untitled one.
    fn heading_index(&self, i: usize) -> Option<Option<usize>> {
        match (self.lead_shown(), i) {
            (true, 0) => Some(None),
            (true, i) => (i - 1 < self.columns.len()).then_some(Some(i - 1)),
            (false, i) => (i < self.columns.len()).then_some(Some(i)),
        }
    }

    /// The board's columns: a title ("" for the untitled one) and the lines under it.
    fn board_columns(&self) -> Vec<(String, &Body)> {
        let lead = self.lead_shown().then(|| (String::new(), &self.lead));
        lead.into_iter()
            .chain(self.columns.iter().map(|c| (c.heading.shown(), &c.body)))
            .collect()
    }

    fn body_mut(&mut self, i: usize) -> Option<&mut Body> {
        match self.heading_index(i)? {
            None => Some(&mut self.lead),
            Some(h) => Some(&mut self.columns[h].body),
        }
    }

    /// The card drawn at `at`, if its text is still what the board showed.
    fn card(&self, at: &CardAt) -> Option<&Vec<Line>> {
        let body = match self.heading_index(at.column)? {
            None => &self.lead,
            Some(h) => &self.columns[h].body,
        };
        let card = body.cards.get(at.card)?;
        (card[0].shown() == at.text).then_some(card)
    }

    /// Before a new column goes at the end: a blank line after the last text, so the heading
    /// doesn't run into it.
    pub(super) fn space_for_column(&mut self) {
        let last_blank = self.write().last().is_none_or(Line::is_blank);
        if last_blank {
            return;
        }
        match self.columns.last_mut() {
            Some(c) => c.body.push_blank(),
            None => self.lead.push_blank(),
        }
    }
}

pub(super) fn heading(title: &str, level: u8) -> Line {
    Line::plain(title, Block::Heading(level))
}

/// What the board shows of `lines`. `arranged_by` names who arranged it, when Undo can still
/// take that back.
pub fn view(lines: &[Line], arranged_by: Option<String>) -> BoardView {
    let note = Note::read(lines);
    BoardView {
        columns: note
            .board_columns()
            .into_iter()
            .map(|(title, body)| ViewColumn {
                title,
                cards: body
                    .cards
                    .iter()
                    .map(|card| ViewCard {
                        text: card[0].shown(),
                        done: card[0].task().map(|(_, _, done)| done),
                        more: card[1..].iter().filter(|l| !l.is_blank()).count(),
                        editable: !card[0].has_other_marks(),
                    })
                    .collect(),
                suggested: Vec::new(),
            })
            .collect(),
        arranged_by,
        ..BoardView::default()
    }
}

/// A new card's line, shaped like the column's other cards: a task when they are tasks, a
/// numbered item when they're numbered, else a bullet. `task` numbers a new task.
fn new_card(text: &str, like: Option<&Line>, task: &mut u32) -> Line {
    match like {
        Some(l) if l.task().is_some() => {
            let id = task_id(*task, false);
            *task += 1;
            Line {
                text: format!("{TASK_OPEN}{text}"),
                block: Block::Paragraph,
                marks: vec![MarkRange::new(0..TASK_OPEN.len(), Mark::Pill(id))],
                soft: false,
            }
        }
        Some(l) if l.block == Block::Numbered(0) => Line::plain(text, Block::Numbered(0)),
        _ => Line::plain(text, Block::Bullet(0)),
    }
}

/// `lines` after `edit`, or `None` when it changes nothing or no longer fits the note (the card
/// it names isn't where the board showed it). `task` is the next free task number. A tick
/// (`Check`) and Undo aren't line edits; the caller does those.
pub fn apply(lines: &[Line], edit: &BoardEdit, mut task: u32) -> Option<Vec<Line>> {
    let mut note = Note::read(lines);
    match edit {
        BoardEdit::Move {
            card: at,
            column,
            title,
            index,
        } => {
            note.card(at)?;
            let to = note.heading_index(*column)?;
            let to_title = to.map_or_else(String::new, |h| note.columns[h].heading.shown());
            if to_title != *title {
                return None;
            }
            let from = note.heading_index(at.column)?;
            let mut index = *index;
            if to == from && index > at.card {
                index -= 1;
            }
            let moved = note.body_mut(at.column)?.remove_card(at.card);
            match to {
                None => note.lead.insert_card(index, moved),
                Some(h) => note.columns[h].body.insert_card(index, moved),
            }
        }
        BoardEdit::Add {
            column,
            title,
            text,
        } => {
            let text = mm_ui::board::clean(text)?;
            let h = note.heading_index(*column)?;
            if h.map_or_else(String::new, |h| note.columns[h].heading.shown()) != *title {
                return None;
            }
            let body = note.body_mut(*column)?;
            let like = body.cards.last().map(|c| c[0].clone());
            let card = vec![new_card(&text, like.as_ref(), &mut task)];
            body.insert_card(usize::MAX, card);
        }
        BoardEdit::Edit { card: at, text } => {
            let text = mm_ui::board::clean(text)?;
            let line = note.card(at)?[0].clone();
            if line.has_other_marks() {
                return None;
            }
            let mut new = line.clone();
            match line.task() {
                Some((_, label, _)) => {
                    new.text = format!("{}{text}", &line.text[..label]);
                    new.marks.retain(|m| m.start == 0 && m.end == label);
                }
                None => {
                    new.text = text;
                    new.marks.clear();
                }
            }
            note.body_mut(at.column)?.cards[at.card][0] = new;
        }
        BoardEdit::AddColumn { title } => {
            let title = mm_ui::board::clean(title)?;
            note.space_for_column();
            let level = note.level;
            note.columns.push(Column {
                heading: heading(&title, level),
                body: Body::default(),
            });
        }
        BoardEdit::Rename { column, old, title } => {
            let title = mm_ui::board::clean(title)?;
            let h = note.heading_index(*column)??;
            let col = &mut note.columns[h];
            if col.heading.shown() != *old || col.heading.has_other_pills() {
                return None;
            }
            col.heading.text = title;
            col.heading.marks.clear();
        }
        BoardEdit::Check { .. } | BoardEdit::UndoArrange | BoardEdit::UseLayout => return None,
    }
    let out = note.write();
    (out != lines).then_some(out)
}

/// The task pill of the card at `at`, for a tick.
pub fn task_of(lines: &[Line], at: &CardAt) -> Option<String> {
    let note = Note::read(lines);
    note.card(at)?[0].task().map(|(id, _, _)| id.to_owned())
}
