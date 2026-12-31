//! What happens to an answer after it is asked: its cards, follow-ups and card actions in the
//! same thread, Stop, Keep, Discard, Fold, reopening an earlier answer, asking again, and
//! signing in.

use std::ops::Range;

use mm_acp::PromptBlock;

use super::line::{mention_blocks, tidy_request};
use super::mark::Mark;
use super::{
    Action, Answer, AskEvent, AskId, Asks, CardAsk, Lookup, MARK, Mention, PREFIX, Status,
    ThreadId, ToAgent, prompt, without_cards,
};
use crate::editor::markdown::{self, task_id, task_state};
use crate::editor::{Editor, line_range};

/// The kept cards on the lines right under answer `id`'s ask line, in order: the ones inserted
/// from its preview so far, and any that were there before.
pub fn cards_below(ed: &Editor, id: &str) -> Vec<String> {
    let Some(r) = ed.doc.pills().find(|(_, p)| *p == id).map(|(r, _)| r) else {
        return Vec::new();
    };
    let end = below_cards(ed, r.end);
    ed.doc
        .pills()
        .filter(|(pr, pid)| pr.start > r.end && pr.end <= end && markdown::ui_body(pid).is_some())
        .map(|(_, pid)| pid.to_owned())
        .collect()
}

/// Where cards inserted under the line holding byte `at` go: the end of that line, or of the
/// card lines (lines holding only a kept card) right under it, so cards keep the order they were
/// inserted in.
fn below_cards(ed: &Editor, at: usize) -> usize {
    let text = &ed.doc.text;
    let mut end = text[at.min(text.len())..]
        .find('\n')
        .map_or(text.len(), |i| at + i);
    loop {
        let start = end + 1;
        if start > text.len() {
            return end;
        }
        let next = text[start..].find('\n').map_or(text.len(), |i| start + i);
        let card_line = ed
            .doc
            .pills()
            .any(|(r, id)| r.start == start && r.end == next && markdown::ui_body(id).is_some());
        if !card_line {
            return end;
        }
        end = next;
    }
}

/// What kind of line starts at byte `at`.
fn block_at(d: &rune::TextEdit, at: usize) -> Option<rune::Block> {
    d.paragraphs()
        .iter()
        .find(|p| p.range.start == at)
        .map(|p| p.block)
}

impl Asks {
    /// The answer a card made now in `thread` belongs to: the turn running there, else the
    /// thread's newest answer.
    pub fn current_ask(&self, thread: ThreadId) -> Option<AskId> {
        let number = |id: &str| id.strip_prefix(PREFIX).and_then(|n| n.parse::<u64>().ok());
        let of_thread = || {
            self.answers
                .iter()
                .filter(move |(_, a)| a.thread == thread)
                .filter_map(|(id, a)| Some((number(id)?, id, a)))
        };
        of_thread()
            .filter(|(_, _, a)| a.status.in_flight() && !a.queued)
            .max_by_key(|(n, _, _)| *n)
            .or_else(|| of_thread().max_by_key(|(n, _, _)| *n))
            .map(|(_, id, _)| id.clone())
    }

    /// Records that the agent showed or removed cards for answer `id`.
    pub fn log_ui(&mut self, id: &str, removed: bool, changes: serde_json::Value) {
        if self.answers.contains_key(id) {
            self.log.record(&AskEvent::Ui {
                ask: id.to_owned(),
                removed,
                changes,
            });
        }
    }

    /// Records a press on one of answer `id`'s cards: which card and which action, nothing the
    /// user typed into it.
    pub fn log_card_action(&mut self, id: &str, surface: &str, action: &str) {
        if self.answers.contains_key(id) {
            self.log.record(&AskEvent::CardAction {
                ask: id.to_owned(),
                surface: surface.to_owned(),
                action: action.to_owned(),
            });
        }
    }

    /// Answer `id` has a card in it. Its next text is a new message.
    pub fn mark_ui(&mut self, id: &str) {
        if let Some(a) = self.answers.get_mut(id) {
            a.has_ui = true;
            a.new_cards = true;
            a.after_tool = true;
        }
    }

    /// Answer `id`'s agent changed `surface`, a card the user handed it. Its text is then about
    /// the card, as for one it made.
    pub fn mark_edited(&mut self, id: &str, surface: &str) {
        if let Some(a) = self.answers.get_mut(id) {
            a.has_ui = true;
            a.after_tool = true;
            if let Some(l) = a.lent.iter_mut().find(|l| l.surface == surface) {
                l.changed = true;
            }
        }
    }

    /// The cards answer `id`'s agent may change now: those the user handed it for the turn that
    /// is running. None once that turn has ended or was stopped.
    pub fn cards_to_change(&self, id: &str) -> impl Iterator<Item = &str> {
        self.answers
            .get(id)
            .filter(|a| a.status.in_flight())
            .into_iter()
            .flat_map(|a| a.lent.iter().filter(|l| l.this_turn))
            .map(|l| l.surface.as_str())
    }

    /// The cards the user has handed answer `id` to change, in any of its turns.
    pub fn cards_lent(&self, id: &str) -> impl Iterator<Item = &str> {
        self.answers
            .get(id)
            .into_iter()
            .flat_map(|a| a.lent.iter().map(|l| l.surface.as_str()))
    }

    /// The one card answer `id`'s turn is to change, when the user asked for just that.
    pub fn only_card(&self, id: &str) -> Option<&str> {
        let a = self.answers.get(id)?;
        a.only_card.as_deref().filter(|_| a.status.in_flight())
    }

    /// An edit answer `id` proposed is in the note now.
    pub fn mark_note_edited(&mut self, id: &str) {
        if let Some(a) = self.answers.get_mut(id) {
            a.edited = true;
            // Its card can be answered after the turn.
            a.answered |= a.status == Status::Done;
        }
    }

    /// Follows the cards handed to answers to the pills they have in the note now (`pill_of` a
    /// surface), which change with every change written into the note.
    pub fn follow_cards<'a>(&mut self, ed: &Editor, pill_of: impl Fn(&str) -> Option<&'a str>) {
        let here: Vec<AskId> = self.anchors(ed).map(|(_, id)| id.to_owned()).collect();
        for id in here {
            let Some(a) = self.answers.get_mut(&id) else {
                continue;
            };
            for l in &mut a.lent {
                let now = pill_of(&l.surface);
                if l.now.as_deref() != now {
                    l.now = now.map(str::to_owned);
                }
            }
        }
    }

    /// Show text or Hide text on an answer with cards.
    pub fn toggle_text(&mut self, id: &str) {
        if let Some(a) = self.answers.get_mut(id) {
            a.show_text = !a.show_text;
        }
    }

    /// Whether answer `id` could take a card's turn now without waiting: nothing running or
    /// queued for it, and its thread free.
    pub fn answer_idle(&self, id: &str) -> bool {
        let Some(a) = self.answers.get(id) else {
            return false;
        };
        !(a.status.in_flight()
            || a.ending
            || self.thread_busy(a.thread, None)
            || self.actions.iter().any(|q| q.ask == id))
    }

    /// The user pressed a button on one of answer `id`'s cards: `prompt` goes to the agent as a
    /// new turn in the answer's session, and its reply streams into the same block. It waits
    /// while the thread is busy. True when it was sent or queued.
    pub fn act(&mut self, id: &str, prompt: Vec<PromptBlock>) -> bool {
        self.act_on(id, prompt, None)
    }

    fn act_on(&mut self, id: &str, prompt: Vec<PromptBlock>, card: Option<CardAsk>) -> bool {
        let Some(a) = self.answers.get(id) else {
            return false;
        };
        let thread = a.thread;
        if a.status.in_flight() || a.ending || self.thread_busy(thread, None) {
            self.actions.push_back(Action {
                ask: id.to_owned(),
                prompt,
                card,
                edits_first: false,
            });
            return true;
        }
        self.start_action(id, prompt, card);
        true
    }

    /// What was just asked in answer `id` works on the whole note, so the user sees its change
    /// before the note has it: the turn's edits wait until it ends and go on one card, which
    /// full access and Always don't answer. When they only add lines, that card goes the usual
    /// way: with full access they are made then.
    pub fn show_edits_first(&mut self, id: &str) {
        // The newest follow-up is the last one waiting, when any is.
        if let Some(q) = self.actions.iter_mut().rev().find(|q| q.ask == id) {
            q.edits_first = true;
        } else if let Some(a) = self.answers.get_mut(id) {
            a.edits_first = true;
        }
    }

    /// The edits answer `id` has proposed so far in a turn whose edits wait for its end.
    pub fn held_edits(&self, id: &str) -> &[mm_mcp::ProposedEdit] {
        self.answers
            .get(id)
            .and_then(|a| a.held.as_ref())
            .map_or(&[], |h| &h.edits)
    }

    /// The agent window's Send on answer `id`: `request` goes to the answer's session as a new
    /// turn, and the reply streams into the same block, as a press on one of its cards does. It
    /// waits while the thread is busy. Empty text, or an answer that's gone, sends nothing.
    pub fn follow_up(&mut self, id: &str, request: &str) -> bool {
        let request = tidy_request(request);
        if request.is_empty() || !self.answers.contains_key(id) {
            return false;
        }
        self.act(id, vec![PromptBlock::Text(request)])
    }

    /// As [`Asks::follow_up`], with the notes and files `mentions` name, found with `lookup`.
    pub fn follow_up_mentioning(
        &mut self,
        id: &str,
        request: &str,
        mentions: &[Mention],
        lookup: &dyn Lookup,
    ) -> bool {
        let request = tidy_request(request);
        if request.is_empty() || !self.answers.contains_key(id) {
            return false;
        }
        let (mut prompt, missing) = mention_blocks(mentions, lookup);
        prompt.push(PromptBlock::Text(request));
        if let Some(a) = self.answers.get_mut(id) {
            a.notes.extend(missing);
        }
        self.act(id, prompt)
    }

    /// As [`Asks::follow_up`], handing the agent `card` to change.
    pub fn follow_up_on(&mut self, id: &str, request: &str, card: CardAsk) -> bool {
        let request = tidy_request(request);
        if request.is_empty() || !self.answers.contains_key(id) {
            return false;
        }
        let prompt = vec![card.prompt(), PromptBlock::Text(request)];
        self.act_on(id, prompt, Some(card))
    }

    fn start_action(&mut self, id: &str, prompt: Vec<PromptBlock>, card: Option<CardAsk>) {
        let Some(a) = self.answers.get_mut(id) else {
            return;
        };
        let thread = a.thread;
        a.status = Status::Waiting;
        a.activity = None;
        // How the last turn failed says nothing about this one.
        a.setup = false;
        a.sign_in.clear();
        a.continued = true;
        a.proposed = false;
        a.edits_first = false;
        a.held = None;
        a.prompt = prompt.clone();
        a.only_card = None;
        for l in &mut a.lent {
            l.this_turn = false;
        }
        if let Some(c) = &card {
            a.lend(c);
        }
        // The press itself was recorded ([`Asks::log_card_action`]); its turn may carry what the
        // user typed into the card, so the prompt stays out of the history.
        self.log.record(&AskEvent::Continued { ask: id.to_owned() });
        crate::timing::start(id);
        self.set_up(thread);
        crate::timing::mark(id, "session setup ready");
        self.send(ToAgent::Ask {
            ask: id.to_owned(),
            thread,
            prompt,
        });
    }

    /// After a turn of `thread` ends: send the oldest follow-up waiting for it.
    pub(super) fn flush(&mut self, thread: ThreadId) {
        if self.thread_busy(thread, None) {
            return;
        }
        // A press waiting for this thread goes first: it is about the answer just given.
        if let Some(i) = self.actions.iter().position(|q| {
            self.answers
                .get(&q.ask)
                .is_some_and(|a| a.thread == thread && !a.status.in_flight() && !a.ending)
        }) && let Some(q) = self.actions.remove(i)
        {
            self.start_action(&q.ask, q.prompt, q.card);
            if let Some(a) = self.answers.get_mut(&q.ask) {
                a.edits_first = q.edits_first;
            }
            return;
        }
        let next = self
            .answers
            .iter()
            .filter(|(_, a)| a.thread == thread && a.queued && a.status.in_flight())
            .filter_map(|(id, _)| Some((id.strip_prefix(PREFIX)?.parse::<u64>().ok()?, id)))
            .min()
            .map(|(_, id)| id.clone());
        if let Some(id) = next {
            self.dispatch(&id);
        }
    }

    /// Esc: stop the newest answer still coming in. True when there was one.
    pub fn stop_newest(&mut self) -> bool {
        let newest = self
            .answers
            .iter()
            .filter(|(_, a)| a.status.in_flight())
            .filter_map(|(id, _)| Some((id.strip_prefix(PREFIX)?.parse::<u64>().ok()?, id)))
            .max()
            .map(|(_, id)| id.clone());
        match newest {
            Some(id) => {
                self.stop(&id);
                true
            }
            None => false,
        }
    }

    /// Stop `id`'s turn. The block keeps what came in and says it was stopped.
    pub fn stop(&mut self, id: &str) {
        let Some(a) = self.answers.get_mut(id) else {
            return;
        };
        if !a.status.in_flight() {
            return;
        }
        a.status = Status::Stopped;
        a.activity = None;
        let (status, queued) = (a.status.clone(), a.queued);
        a.queued = false;
        // The link denies them too when the Cancel reaches it; the cards go now.
        let open = std::mem::take(&mut a.permissions);
        for p in open {
            self.close_card(id, p, "because you stopped the answer");
        }
        if let Some(p) = self.held_card(id) {
            self.close_card(id, p, "because you stopped the answer");
        }
        self.log.record(&AskEvent::Ended {
            ask: id.to_owned(),
            status,
            agent: self.answered_by(id).to_owned(),
        });
        if queued {
            // It never reached the agent.
            return;
        }
        if let Some(a) = self.answers.get_mut(id) {
            a.ending = true;
        }
        self.send(ToAgent::Cancel { ask: id.to_owned() });
    }

    /// The agent says `id`'s turn is over after the user stopped it: its session is free.
    pub(super) fn ended(&mut self, id: &str) {
        if let Some(a) = self.answers.get_mut(id)
            && a.ending
        {
            a.ending = false;
            let thread = a.thread;
            self.flush(thread);
        }
    }

    /// Keep: the answer becomes note text under the ask line, as one undoable edit.
    pub fn keep(&mut self, id: &str, ed: &mut Editor) -> bool {
        self.keep_with(id, ed, &[])
    }

    /// Keep with the answer's cards: each of `cards` (an A2UI block, as
    /// [`crate::agent_ui::NoteUi::keep_bodies`] gives them) goes on a line of its own under the
    /// answer's text, as a kept card. Text and cards are one undoable edit.
    pub fn keep_with(&mut self, id: &str, ed: &mut Editor, cards: &[String]) -> bool {
        self.place(id, ed, cards, true)
    }

    /// Insert on one card in the preview: `card` (an A2UI block, as
    /// [`crate::agent_ui::NoteUi::take_for_insert`] gives it) goes on a line of its own under the
    /// ask line, below the cards already inserted from this answer, as one undoable edit. With
    /// `last` the answer is done too: its anchor leaves the note in the same edit, as Keep's
    /// does. The answer's text is never written.
    pub fn insert_card(&mut self, id: &str, ed: &mut Editor, card: &str, last: bool) -> bool {
        self.place(id, ed, &[card.to_owned()], last)
    }

    /// Whether answer `id` is in the note, so a card of it can be inserted.
    pub fn can_insert(&self, id: &str, ed: &Editor) -> bool {
        self.answers.contains_key(id) && ed.doc.pills().any(|(_, p)| p == id)
    }

    /// Writes answer `id`'s text (when Keep writes it and `finish`) and `cards` under its ask
    /// line, after any cards already put there, and with `finish` takes the anchor out, and the
    /// prompt with it when the answer takes its place ([`Asks::prompt_range`]): what was written
    /// moves up to its line, unless there's more text on it. One undoable edit.
    fn place(&mut self, id: &str, ed: &mut Editor, cards: &[String], finish: bool) -> bool {
        self.not_the_person();
        let Some(a) = self.answers.get(id) else {
            return false;
        };
        let text = finish && a.text_kept() && !a.body.trim().is_empty();
        if finish && !a.can_keep() {
            return false;
        }
        // Keep on a changed card writes nothing: the card is in the note already.
        if !text && cards.is_empty() && !(finish && a.changed_card()) {
            return false;
        }
        let Some(r) = ed.doc.pills().find(|(_, p)| *p == id).map(|(r, _)| r) else {
            return false;
        };
        let slice = if !text {
            None
        } else {
            // Tasks in the answer get numbers of their own in the note.
            let mut doc = markdown::Doc::from_edit(&a.view);
            let mut n = ed.next_task_number();
            for m in &mut doc.marks {
                if let Some(done) = m.mark.pill_id().and_then(task_state) {
                    m.mark = rune::Mark::Pill(task_id(n, done));
                    n += 1;
                }
            }
            let mut source = doc.into_edit();
            source.set_selection(0, source.text.len());
            let Some(slice) = source.extract_drag_slice() else {
                return false;
            };
            Some(slice)
        };
        let at = below_cards(ed, r.end);
        let prompt = self.prompt_range(id, ed).filter(|_| finish);
        // Nothing else is on the line, and something under it takes its place.
        let whole_line = prompt.is_some()
            && line_range(&ed.doc.text, r.end).end == r.end
            && (text || !cards.is_empty() || at > r.end);
        // An answer of one plain line stays the bullet, number or quote its prompt was.
        let kind = prompt
            .as_ref()
            .and_then(|p| block_at(&ed.doc, p.start))
            .filter(|b| {
                use rune::Block::{Bullet, Numbered, Quote};
                matches!(b, Bullet(_) | Numbered(_) | Quote)
                    && text
                    && cards.is_empty()
                    && !a.view.text.contains('\n')
                    && block_at(&a.view, 0) == Some(rune::Block::Paragraph)
            });
        let mut end = at;
        ed.doc.break_history_group();
        ed.doc.undo_group(|d| {
            if let Some(slice) = &slice {
                d.set_selection(end, end);
                d.insert("\n");
                // The new line starts as a plain paragraph whatever the ask line was.
                d.set_block(rune::Block::Paragraph);
                if let Some((_, e)) = d.insert_drag_slice_at(end + 1, slice) {
                    end = e;
                }
            }
            for body in cards {
                d.set_selection(end, end);
                d.insert("\n");
                d.set_block(rune::Block::Paragraph);
                d.insert_pill(markdown::ui_id(body), markdown::UI_MARK);
                end = d.focus;
            }
            if finish {
                // The anchor and the prompt sit before everything written above, so taking them
                // out last leaves those positions as they were until now.
                let from = prompt.map_or(r.start, |p| p.start);
                let to = r.end + usize::from(whole_line);
                let next = whole_line
                    .then(|| kind.or_else(|| block_at(d, to)))
                    .flatten();
                d.set_selection(from, to);
                d.insert("");
                end -= to - from;
                // The line that moved up is of its own kind, not the prompt's.
                if let Some(block) = next {
                    d.set_selection(from, from);
                    d.set_block(block);
                }
            }
        });
        ed.doc.break_history_group();
        ed.doc.set_caret(end.min(ed.doc.text.len()));
        if finish {
            self.log.record(&AskEvent::Kept { ask: id.to_owned() });
        }
        true
    }

    /// Discard: the anchor leaves the note (undo brings the block back), the prompt shows again,
    /// and a card the agent changed goes back to what it was when the user asked. A running turn
    /// stops. When the agent changed the note as asked, the prompt goes too: it did its work.
    pub fn discard(&mut self, id: &str, ed: &mut Editor) -> bool {
        self.not_the_person();
        let Some(r) = ed.doc.pills().find(|(_, p)| *p == id).map(|(r, _)| r) else {
            return false;
        };
        let done = self.answers.get(id).is_some_and(|a| a.edited && a.answered);
        let prompt = self.prompt_range(id, ed).filter(|_| done);
        self.stop(id);
        self.cancel_sign_in(id);
        let r = self.mark_and_line(id, ed, r);
        let back: Vec<(Range<usize>, String)> = self
            .answers
            .get(id)
            .into_iter()
            .flat_map(|a| &a.lent)
            .filter(|l| l.changed)
            .filter_map(|l| Some((l.now.as_deref()?, l.before.as_deref()?)))
            .filter(|(now, before)| now != before)
            .flat_map(|(now, before)| {
                ed.doc
                    .pills()
                    .filter(move |(_, p)| *p == now)
                    .map(move |(r, _)| (r, before.to_owned()))
            })
            .collect();
        // Its line goes with a prompt that is all there is on it, but never the note's only one.
        let gone = match prompt {
            Some(p) => {
                let end = line_range(&ed.doc.text, r.end).end;
                let newline = end == r.end && end < ed.doc.text.len();
                p.start..r.end + usize::from(newline)
            }
            None => r.clone(),
        };
        let next = (gone.end > r.end)
            .then(|| block_at(&ed.doc, gone.end))
            .flatten();
        let caret = ed.doc.focus;
        ed.doc.break_history_group();
        ed.doc.undo_group(|d| {
            // A card's pill keeps its length, so no place in the note moves.
            for (r, pill) in back {
                d.replace_with_pill(r, pill, markdown::UI_MARK);
            }
            d.set_selection(gone.start, gone.end);
            d.insert("");
            if let Some(block) = next {
                d.set_selection(gone.start, gone.start);
                d.set_block(block);
            }
        });
        ed.doc.break_history_group();
        let caret = if caret >= gone.end {
            caret - (gone.end - gone.start)
        } else {
            caret.min(gone.start)
        };
        ed.doc.set_caret(caret.min(ed.doc.text.len()));
        self.log.record(&AskEvent::Discarded { ask: id.to_owned() });
        self.discarded.push(id.to_owned());
        true
    }

    /// Puts an earlier answer back in the note, finished, under the line that asked `question`
    /// (the last such line with no answer on it). With no such line, the question goes on a new
    /// line at the end of the note first. Both are one undoable edit. A follow-up under it starts
    /// a new session that is told the question and the answer. `agent` is the id of the agent
    /// that wrote it, when the history says. Returns the new answer's id.
    pub fn reopen(
        &mut self,
        ed: &mut Editor,
        question: &str,
        body: &str,
        agent: Option<&str>,
    ) -> Option<AskId> {
        let question = question.trim();
        if body.trim().is_empty() {
            return None;
        }
        let text = ed.doc.text.clone();
        let mut found = None;
        let mut start = 0;
        while start <= text.len() {
            let line = line_range(&text, start);
            if !question.is_empty()
                && Self::question(ed, &line) == question
                && self.anchor_on_line(ed, line.start).is_none()
            {
                found = Some(Mark::of(&ed.doc, &line));
            }
            if line.end >= text.len() {
                break;
            }
            start = line.end + 1;
        }
        let id = format!("{PREFIX}{}", self.next_answer);
        self.next_answer += 1;
        let thread = self.next_thread;
        self.next_thread += 1;
        self.thread_notes.insert(thread, self.note.clone());
        let shown = if question.is_empty() {
            "An earlier answer"
        } else {
            question
        };
        ed.doc.break_history_group();
        ed.doc.undo_group(|d| match found {
            Some(mark) => {
                mark.put(d, &id);
            }
            None => {
                let end = d.text.len();
                d.set_selection(end, end);
                let line = if d.text.trim().is_empty() || d.text.ends_with('\n') {
                    shown.to_owned()
                } else {
                    format!("\n{shown}")
                };
                d.insert(&line);
                d.set_block(rune::Block::Paragraph);
                d.insert_pill(id.clone(), MARK);
            }
        });
        ed.doc.break_history_group();
        let end = ed.doc.pills().find(|(_, p)| *p == id).map(|(r, _)| r.end);
        if let Some(end) = end {
            ed.doc.set_caret(end);
        }
        let prompt = prompt(shown, None, true);
        let mut a = Answer::new(thread, prompt.clone());
        a.own_line = matches!(found, Some(Mark::Below(_)));
        a.push_text(body);
        a.status = Status::Done;
        a.answered = true;
        a.prompt_line = end.and_then(|end| Self::prompt_line(ed, &line_range(&ed.doc.text, end)));
        self.answers.insert(id.clone(), a);
        let agent = agent.map_or_else(|| self.rule_agent(&id), str::to_owned);
        self.answer_agent.insert(id.clone(), agent);
        self.primers.insert(
            thread,
            format!(
                "Earlier in this note I asked: {shown}\n\nYour answer then was:\n\n{}",
                body.trim()
            ),
        );
        self.log.record(&AskEvent::Reopened {
            ask: id.clone(),
            thread,
            prompt,
            body: body.to_owned(),
        });
        Some(id)
    }

    pub fn toggle_fold(&mut self, id: &str) {
        if let Some(a) = self.answers.get_mut(id) {
            a.folded = !a.folded;
        }
    }

    /// Try again after a failure or a stop: the same prompt, in the same thread.
    pub fn retry(&mut self, id: &str) -> bool {
        let Some(a) = self.answers.get(id) else {
            return false;
        };
        // A stopped turn the agent hasn't closed yet would answer under the same id.
        if a.status.in_flight() || a.ending {
            return false;
        }
        let (thread, prompt) = (a.thread, a.prompt.clone());
        let mut again = Answer::new(thread, prompt.clone());
        again.own_line = a.own_line;
        again.lent = a.lent.clone();
        again.only_card = a.only_card.clone();
        again.edits_first = a.edits_first;
        again.prompt_line = a.prompt_line.clone();
        self.answers.insert(id.to_owned(), again);
        self.answer_agent.insert(id.to_owned(), self.rule_agent(id));
        self.log.record(&AskEvent::Asked {
            ask: id.to_owned(),
            thread,
            prompt: without_cards(&prompt),
        });
        self.dispatch(id);
        true
    }

    /// Signs in with the agent's method `method`, from the buttons on answer `id`, which failed
    /// because the agent needs the user to sign in. The answer asks again once it works. False
    /// when the answer offers no such sign-in or one is already running.
    pub fn sign_in(&mut self, id: &str, method: &str) -> bool {
        let Some(a) = self.answers.get_mut(id) else {
            return false;
        };
        if a.signing_in
            || a.ending
            || !matches!(a.status, Status::Failed { .. })
            || !a.sign_in.iter().any(|m| m.id == method)
        {
            return false;
        }
        a.signing_in = true;
        self.send(ToAgent::SignIn {
            ask: id.to_owned(),
            method: method.to_owned(),
        });
        true
    }

    /// Stops the sign-in running from answer `id`: the answer offers its sign-in buttons and Try
    /// again as before. A late answer from the agent about it is ignored.
    pub fn cancel_sign_in(&mut self, id: &str) -> bool {
        let Some(a) = self.answers.get_mut(id) else {
            return false;
        };
        if !a.signing_in {
            return false;
        }
        a.signing_in = false;
        self.send(ToAgent::CancelSignIn { ask: id.to_owned() });
        true
    }
}
