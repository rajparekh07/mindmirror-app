//! Reading the note for an ask: the answer anchors and the lines they sit on, the question,
//! mentions and selection a line carries, and which thread and agent a line belongs to.

use std::ops::Range;

use mm_acp::PromptBlock;
use rune::{Key, KeyEvent};

use super::agents::short_name;
use super::{AskId, Asks, Lookup, Mention, ThreadId, UNKNOWN_AGENT, is_answer};
use crate::editor::markdown::task_state;
use crate::editor::{Editor, line_range};

/// A request as it's sent: runs of spaces as one, except in a prompt of several lines (a slash
/// command's), whose layout may mean something.
pub(super) fn tidy_request(request: &str) -> String {
    let r = request.trim();
    if r.contains('\n') {
        r.to_owned()
    } else {
        collapse_spaces(r)
    }
}

impl Asks {
    /// The answer anchors in the note, in order: pill range and id.
    pub fn anchors<'a>(&'a self, ed: &'a Editor) -> impl Iterator<Item = (Range<usize>, &'a str)> {
        ed.doc
            .pills()
            .filter(|(_, id)| is_answer(id) && self.answers.contains_key(*id))
    }

    /// The answer anchored on the line holding `at`, if any.
    pub(super) fn anchor_on_line(&self, ed: &Editor, at: usize) -> Option<(Range<usize>, AskId)> {
        let line = line_range(&ed.doc.text, at);
        self.anchors(ed)
            .find(|(r, _)| r.start >= line.start && r.end <= line.end)
            .map(|(r, id)| (r, id.to_owned()))
    }

    /// The thread to follow up in: the answer on the nearest non-empty line above `line`.
    pub(super) fn thread_above(&self, ed: &Editor, line: &Range<usize>) -> Option<ThreadId> {
        let text = &ed.doc.text;
        let mut end = line.start.checked_sub(1)?;
        loop {
            let above = line_range(text, end);
            if !text[above.clone()].trim().is_empty() {
                let (_, id) = self.anchor_on_line(ed, above.start)?;
                return self.answers.get(&id).map(|a| a.thread);
            }
            end = above.start.checked_sub(1)?;
        }
    }

    /// The text of `line` (a line, or part of one), as an ask sends it: without pills but with the labels of mentioned notes and files
    /// (an `@agent` only says who to ask).
    pub fn question(ed: &Editor, line: &Range<usize>) -> String {
        let mut q = String::new();
        let mut at = line.start;
        let mut after_mention = false;
        for (r, id) in ed.doc.pills() {
            if r.start >= line.start && r.end <= line.end {
                q.push_str(trim_before_punct(&ed.doc.text[at..r.start], after_mention));
                after_mention = crate::mention::parse_id(id)
                    .is_some_and(|(k, _)| k != crate::mention::Kind::Agent);
                if after_mention {
                    q.push_str(&ed.doc.text[r.clone()]);
                }
                at = r.end;
            }
        }
        q.push_str(trim_before_punct(&ed.doc.text[at..line.end], after_mention));
        collapse_spaces(q.trim())
    }

    /// The mentions an ask from the line holding byte `at` would send (see
    /// [`Asks::ask_from`]).
    pub fn mentions_on(ed: &Editor, at: usize) -> Vec<Mention> {
        Self::mentions(ed, &line_range(&ed.doc.text, at))
    }

    /// The answer anchored on the line holding byte `at`, if any.
    pub fn answer_on_line(&self, ed: &Editor, at: usize) -> Option<AskId> {
        self.anchor_on_line(ed, at).map(|(_, id)| id)
    }

    /// The agent an ask from the line holding byte `at` goes to, when it isn't the default one:
    /// its id and name. The line's `@agent` decides, else the thread the ask would follow up in.
    pub fn agent_for_line(&self, ed: &Editor, at: usize) -> Option<(String, String)> {
        self.agent_for_card(ed, at, None)
    }

    /// As [`Asks::agent_for_line`], for an ask about the card on that line that thread `made_by`
    /// made: it goes back to that thread's agent unless the line names another.
    pub fn agent_for_card(
        &self,
        ed: &Editor,
        at: usize,
        made_by: Option<ThreadId>,
    ) -> Option<(String, String)> {
        use crate::mention::Kind;
        let line = line_range(&ed.doc.text, at);
        let name = |id: &str| self.settings_name(id).map(str::to_owned);
        let mentions = Self::mentions(ed, &line);
        if let Some((_, id, label)) = mentions.iter().find(|(k, _, _)| *k == Kind::Agent) {
            if id == self.running_default() {
                return None;
            }
            // A label typed by hand is cleaned up as a Settings name would be.
            let label = short_name(label.trim_start_matches('@'));
            return Some((id.clone(), name(id).unwrap_or(label)));
        }
        let thread = match self.anchor_on_line(ed, line.start) {
            Some((_, id)) => self.answers.get(&id).map(|a| a.thread),
            None => self
                .usable(made_by)
                .or_else(|| self.thread_above(ed, &line)),
        }?;
        let id = self.thread_agent.get(&thread)?;
        Some((
            id.clone(),
            name(id).unwrap_or_else(|| UNKNOWN_AGENT.to_owned()),
        ))
    }

    /// `thread`, when it can still be asked in: its agent hasn't left settings.
    pub(super) fn usable(&self, thread: Option<ThreadId>) -> Option<ThreadId> {
        thread.filter(|t| {
            self.thread_notes.contains_key(t)
                && self
                    .thread_agent
                    .get(t)
                    .is_none_or(|a| self.settings_names.contains_key(a))
        })
    }

    /// The mentions on the ask line and in the selection: kind, target and label, each once.
    pub fn mentions(ed: &Editor, line: &Range<usize>) -> Vec<Mention> {
        let (a, b) = (
            ed.doc.anchor.min(ed.doc.focus),
            ed.doc.anchor.max(ed.doc.focus),
        );
        let mut out: Vec<Mention> = Vec::new();
        for (r, id) in ed.doc.pills() {
            let on_line = r.start >= line.start && r.end <= line.end;
            let selected = a != b && r.start >= a && r.end <= b;
            if !(on_line || selected) {
                continue;
            }
            if let Some((kind, target)) = crate::mention::parse_id(id)
                && !out.iter().any(|(k, t, _)| *k == kind && t == target)
            {
                out.push((kind, target.to_owned(), ed.doc.text[r].to_owned()));
            }
        }
        out
    }

    /// The selected text, without pills, when it is more than part of the ask line.
    pub fn context(ed: &Editor, line: &Range<usize>) -> Option<String> {
        let (a, b) = (
            ed.doc.anchor.min(ed.doc.focus),
            ed.doc.anchor.max(ed.doc.focus),
        );
        if a >= line.start && b <= line.end {
            return None;
        }
        Self::selected(ed)
    }

    /// The selected text, without pills but with the labels of mentions and tasks' boxes.
    pub fn selected(ed: &Editor) -> Option<String> {
        let (a, b) = (
            ed.doc.anchor.min(ed.doc.focus),
            ed.doc.anchor.max(ed.doc.focus),
        );
        if a == b {
            return None;
        }
        let r = a..b.min(ed.doc.text.len());
        let mut s = String::new();
        let mut at = r.start;
        for (p, id) in ed.doc.pills() {
            if p.start >= r.start && p.end <= r.end {
                s.push_str(&ed.doc.text[at..p.start]);
                if let Some(done) = task_state(id) {
                    s.push_str(if done { "[x] " } else { "[ ] " });
                }
                if crate::mention::parse_id(id).is_some() {
                    s.push_str(&ed.doc.text[p.clone()]);
                }
                at = p.end;
            }
        }
        s.push_str(&ed.doc.text[at..r.end]);
        let s = s.trim().to_owned();
        (!s.is_empty()).then_some(s)
    }

    /// `line`'s text as a prompt an answer can take the place of ([`Answer::prompt_line`]): the
    /// part before the answer anchored on it, if any, with the `@agent`, `@note` and `@file` it
    /// mentions. `None` where the line is more than what was asked: code, a heading, the note's
    /// title (its first line with text), a to-do, a line with a card, a table, or an image or file
    /// attached on it, or any line while text is selected, as that is the note's own text.
    pub(super) fn prompt_line(ed: &Editor, line: &Range<usize>) -> Option<String> {
        let doc = &ed.doc;
        let block = doc
            .paragraphs()
            .iter()
            .find(|p| p.range.start == line.start)
            .map(|p| p.block);
        let title = doc.text[..line.start].trim().is_empty();
        if doc.anchor != doc.focus
            || title
            || matches!(block, Some(rune::Block::Code | rune::Block::Heading(_)))
        {
            return None;
        }
        let mut end = line.end;
        for (r, id) in doc.pills() {
            if r.start < line.start || r.end > line.end {
                continue;
            }
            if is_answer(id) {
                end = end.min(r.start);
            } else if crate::mention::parse_id(id).is_none() {
                return None;
            }
        }
        Some(doc.text[line.start..end].to_owned())
    }

    /// Where the prompt that answer `id` takes the place of is in the note: from its line's start
    /// to the answer's mark. `None` when the line isn't one to replace, or the user changed it
    /// since asking.
    pub fn prompt_range(&self, id: &str, ed: &Editor) -> Option<Range<usize>> {
        let asked = self.answers.get(id)?.prompt_line.as_deref()?;
        let (r, _) = ed.doc.pills().find(|(_, p)| *p == id)?;
        let start = line_range(&ed.doc.text, r.start).start;
        (ed.doc.text[start..r.start] == *asked).then_some(start..r.start)
    }

    /// The prompts out of sight: those whose answer is there in their place. One the caret or the
    /// selection is at shows, so nobody edits or deletes text they can't see.
    pub fn hidden_prompts(&self, ed: &Editor) -> Vec<Range<usize>> {
        let (a, b) = (
            ed.doc.anchor.min(ed.doc.focus),
            ed.doc.anchor.max(ed.doc.focus),
        );
        self.anchors(ed)
            .filter(|(_, id)| self.answers.get(*id).is_some_and(|a| a.answered))
            .filter_map(|(_, id)| self.prompt_range(id, ed))
            .filter(|r| r.start < r.end && (b < r.start || a > r.end))
            .collect()
    }

    /// A key that deletes, before the note takes it: Rune deletes text it hides as one piece, so
    /// a prompt in `drawn` (those hidden in the last frame) could go without anyone seeing it.
    /// True when the key was taken: at the prompt itself nothing is deleted, as the caret there
    /// makes it show, and a key that deletes more than a letter takes only what's visible beside
    /// it, the answer's mark or the line break.
    pub fn delete_beside_hidden(drawn: &[Range<usize>], ed: &mut Editor, ev: &KeyEvent) -> bool {
        let back = match ev.key {
            Key::Backspace => true,
            Key::Delete => false,
            _ => return false,
        };
        let at = ed.doc.focus;
        if ed.doc.anchor != at {
            return false;
        }
        if drawn.iter().any(|h| h.start <= at && at <= h.end) {
            return true;
        }
        let m = ev.mods;
        if !(m.cmd || m.alt || m.ctrl) {
            return false;
        }
        let beside = drawn.iter().find_map(|h| {
            if back {
                let mark = ed.doc.pills().find(|(r, _)| r.start == h.end)?.0;
                (mark.end == at).then_some(mark)
            } else {
                (at + 1 == h.start).then_some(at..h.start)
            }
        });
        let Some(r) = beside else { return false };
        ed.doc.break_history_group();
        ed.doc.undo_group(|d| {
            d.set_selection(r.start, r.end);
            d.insert("");
        });
        ed.doc.break_history_group();
        true
    }

    /// Ranges to dim: each answered ask line, up to its anchor.
    pub fn dimmed(&self, ed: &Editor) -> Vec<Range<usize>> {
        self.anchors(ed)
            .map(|(r, _)| line_range(&ed.doc.text, r.start).start..r.start)
            .filter(|r| r.start < r.end)
            .collect()
    }
}

/// `s` without its leading space when it follows a mention and goes on with punctuation: the
/// picker adds a space after a pick, and "@Groceries ?" reads better as "@Groceries?".
fn trim_before_punct(s: &str, after_mention: bool) -> &str {
    match s.strip_prefix(' ') {
        Some(rest) if after_mention && rest.starts_with(['?', '!', '.', ',', ';', ':', ')']) => {
            rest
        }
        _ => s,
    }
}

/// Runs of spaces in `s` as one, as an `@agent` taken out of a line leaves two.
fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == ' ' && out.ends_with(' ') {
            continue;
        }
        out.push(c);
    }
    out
}

/// What mentioned notes and files add to the prompt, and a quiet note for each one that couldn't
/// be found.
pub(super) fn mention_blocks(
    mentions: &[Mention],
    lookup: &dyn Lookup,
) -> (Vec<PromptBlock>, Vec<String>) {
    use crate::mention::{Kind, MAX_NOTE_BYTES, MAX_NOTES_BYTES, file_uri};
    let mut blocks = Vec::new();
    let mut missing = Vec::new();
    let mut sent = 0;
    for (kind, target, label) in mentions {
        match kind {
            Kind::Agent => {}
            Kind::Note => match lookup.note(target) {
                Some(n) => {
                    let mut md = n.markdown.trim_end().to_owned();
                    if md.len() > MAX_NOTE_BYTES {
                        let mut cut = MAX_NOTE_BYTES;
                        while !md.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        md.truncate(cut);
                        md.push_str("\n\n(The rest of this note was left out: it's long.)");
                    }
                    if sent + md.len() > MAX_NOTES_BYTES {
                        missing.push(format!(
                            "{label} wasn't sent: the notes this ask mentions are too long \
                             together."
                        ));
                        continue;
                    }
                    sent += md.len();
                    blocks.push(PromptBlock::Text(format!(
                        "The note “{}” I mentioned as {label}:\n\n{md}",
                        n.title
                    )));
                    if let Some(path) = n.path {
                        blocks.push(PromptBlock::Link {
                            uri: file_uri(&path),
                            name: n.title,
                        });
                    }
                }
                None => missing.push(format!("{label} wasn't found, so it wasn't sent.")),
            },
            Kind::File => match lookup.file(target) {
                Some(path) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| label.trim_start_matches('@').to_owned());
                    blocks.push(PromptBlock::Link {
                        uri: file_uri(&path),
                        name,
                    });
                }
                None => missing.push(format!("{label} wasn't found, so it wasn't sent.")),
            },
        }
    }
    (blocks, missing)
}
