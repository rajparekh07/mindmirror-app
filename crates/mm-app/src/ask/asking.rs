//! Starting an ask: ⌘Return and the agent window's asks, the prompt that goes to the agent,
//! sending a thread's turns one at a time, and the sessions opened ahead of the next ask.

use std::path::Path;

use mm_acp::PromptBlock;
use mm_mcp::tools::UI_GUIDE;

use super::agents::short_name;
use super::launch::ready_folder;
use super::line::{mention_blocks, tidy_request};
use super::mark::Mark;
use super::{
    Answer, AskEvent, Asks, CardAsk, Earlier, LINE_LEAD, Lookup, MARK, NoLookup, PREFIX, Request,
    ThreadId, ToAgent, permissions, prompt_with, without_cards,
};
use crate::answer_style::AnswerStyle;
use crate::editor::{Editor, floor_char, line_range};

/// Installs the mindmirror-ui skill in the notes folder `folder` ([`mm_mcp::skill::install`]),
/// only where an Always rule for edits could cover it: never in `/`, a volume root, the home
/// folder or one of its parents, or a folder holding mindmirror's settings, where `.claude` and
/// `.agents` are the agents' global settings. True when it was tried. Problems are logged; the
/// first prompt teaches the same rule, so the agent still gets it.
pub(crate) fn install_skill(guard: &permissions::Guard, folder: &Path) -> bool {
    if !guard.edit_folder_ok(folder) {
        eprintln!(
            "mindmirror: not installing the mindmirror-ui skill in {}: agents' global settings live there",
            folder.display()
        );
        return false;
    }
    match mm_mcp::skill::install(folder) {
        Ok(done) => {
            for d in done {
                if let mm_mcp::skill::Installed::Failed(file, e) = d {
                    eprintln!(
                        "mindmirror: couldn't install the mindmirror-ui skill at {}: {e}",
                        file.display()
                    );
                }
            }
        }
        Err(e) => eprintln!("mindmirror: couldn't install the mindmirror-ui skill: {e}"),
    }
    true
}

/// What an ask is asked from and with. The default is ⌘Return: the caret's line is the question,
/// and nothing goes along.
pub struct AskFrom<'a> {
    /// A byte of the line to ask from; the caret's line without it. The answer lands under that
    /// line, in the thread ⌘Return would use there.
    pub at: Option<usize>,
    /// Without it the line is the question. With it (the agent window's text, a slash command's
    /// prompt) it is the question and the line goes along with it. An empty one asks nothing.
    pub request: Option<Request<'a>>,
    /// The agent (an id) that asks, whatever agents the line mentions: the agent window opened
    /// by picking `@agent` asks the agent that was picked.
    pub prefer: Option<&'a str>,
    /// Cards on the line, handed to the agent to change. A card with `only` goes to the thread
    /// that made it, when that can still be asked.
    pub cards: &'a [CardAsk],
    /// Goes with the turn when it starts a new thread, so the agent knows what was asked in the
    /// note before: its earlier session is loaded again where the agent can, and otherwise the
    /// summary goes with the turn.
    pub earlier: Option<Earlier>,
    /// Finds the notes and files the line mentions.
    pub lookup: &'a dyn Lookup,
}

impl Default for AskFrom<'_> {
    fn default() -> Self {
        AskFrom {
            at: None,
            request: None,
            prefer: None,
            cards: &[],
            earlier: None,
            lookup: &NoLookup,
        }
    }
}

impl Asks {
    /// ⌘Return: ask from the caret's line. Returns whether an ask was sent.
    pub fn ask(&mut self, ed: &mut Editor) -> bool {
        self.ask_from(ed, AskFrom::default())
    }

    /// Asks from a line of the note, as [`AskFrom`] says: ⌘Return when it is the default, the
    /// agent window's Send, a slash command or an ask about a card otherwise. Returns whether an
    /// ask was sent.
    pub fn ask_from(&mut self, ed: &mut Editor, from: AskFrom<'_>) -> bool {
        let AskFrom {
            at,
            request,
            prefer,
            cards,
            earlier,
            lookup,
        } = from;
        let at = at.unwrap_or(ed.doc.focus);
        use crate::mention::Kind;
        let carried = request.map_or(&[][..], |r| r.mentions);
        let request = match request.map(|r| tidy_request(r.text)) {
            Some(r) if r.is_empty() => return false,
            r => r,
        };
        let at = floor_char(&ed.doc.text, at);
        let line = line_range(&ed.doc.text, at);
        let line_text = Self::question(ed, &line);
        let (question, line_context) = match request {
            Some(r) => (r, (!line_text.is_empty()).then_some(line_text)),
            None => (line_text, None),
        };
        let context = Self::context(ed, &line);
        let mut mentions = Self::mentions(ed, &line);
        for m in carried {
            if !mentions.iter().any(|(k, t, _)| *k == m.0 && *t == m.1) {
                mentions.push(m.clone());
            }
        }
        let mentions = mentions;
        let has_context = mentions.iter().any(|(k, _, _)| *k != Kind::Agent);
        if question.is_empty() && context.is_none() && !has_context {
            return false;
        }
        // The agent that asks: `prefer` (the agent picked with @) whether or not the line names
        // it, else the first one the line mentions. `None` when there is neither, `Some(None)`
        // for the default one.
        let agents = || mentions.iter().filter(|(k, _, _)| *k == Kind::Agent);
        let named = |id: &str| -> (String, String) {
            let label = agents()
                .find(|(_, a, _)| a == id)
                .map(|(_, _, label)| label.trim_start_matches('@').to_owned())
                .or_else(|| self.agent_names.get(id).cloned())
                .unwrap_or_else(|| id.to_owned());
            (id.to_owned(), label)
        };
        let mentioned = prefer
            .or_else(|| agents().next().map(|(_, id, _)| id.as_str()))
            .map(|id| (id != self.running_default()).then(|| named(id)));
        // Asking again on a line that has an answer replaces it, in the same thread; so does a
        // follow-up. A line that names another agent than the thread's starts a new thread.
        let existing = self.anchor_on_line(ed, line.start);
        let made_by = cards.iter().find(|c| c.only).and_then(|c| c.made_by);
        let thread = match &existing {
            Some((_, id)) => self.answers.get(id).map(|a| a.thread),
            None => self
                .usable(made_by)
                .or_else(|| self.thread_above(ed, &line)),
        }
        .filter(|t| match &mentioned {
            None => true,
            Some(want) => self.thread_agent.get(t) == want.as_ref().map(|(id, _)| id),
        });
        let agent = match &mentioned {
            Some(want) => want.clone(),
            None => thread
                .and_then(|t| self.thread_agent.get(&t))
                .map(|id| (id.clone(), id.clone())),
        };
        if let Some((_, id)) = &existing
            && self.answers.get(id).is_some_and(|a| a.status.in_flight())
        {
            // That line's answer is still coming in; asking again would race it.
            return false;
        }
        let first = thread.is_none();
        // A history can be edited or synced from elsewhere: only a plausible id goes to the agent.
        let earlier = earlier.map(|mut e| {
            e.session = e.session.filter(|s| session_id_ok(s));
            e
        });
        // A new thread to the default agent takes the session opened ahead, unless it reopens an
        // earlier session (that one loads its own).
        let resuming = earlier
            .as_ref()
            .and_then(|e| e.session.as_deref())
            .is_some_and(|s| !s.trim().is_empty());
        let wanted = earlier.as_ref().and_then(|e| e.session.as_deref());
        let loaded_ahead = match (first, &agent, &self.resumed_ahead) {
            (true, None, Some((note, t, session)))
                if *note == self.note && wanted == Some(session.as_str()) =>
            {
                Some(*t)
            }
            _ => None,
        };
        if let Some(t) = loaded_ahead {
            self.resumed_ahead = None;
            // Loaded for no note, so its tools read nothing before the ask: this note's now.
            self.thread_notes.insert(t, self.note.clone());
            if let Some(mcp) = &mut self.mcp {
                mcp.move_to(t, &self.note);
            }
        }
        let spare = match (first, &agent, resuming) {
            (true, None, false) => self.spare.take(),
            (true, Some((id, _)), _) => self
                .spare_named
                .take_if(|(agent, _)| agent == id)
                .map(|(_, t)| t),
            _ => None,
        };
        let thread = thread.or(loaded_ahead).or(spare).unwrap_or_else(|| {
            let t = self.next_thread;
            self.next_thread += 1;
            t
        });
        if spare.is_some() {
            // Opened for whichever note was open then: this note's now.
            self.thread_notes.insert(thread, self.note.clone());
            if let Some(mcp) = &mut self.mcp {
                mcp.move_to(thread, &self.note);
            }
            // The default agent's was taken: open the next.
            self.rewarm |= agent.is_none();
        }
        self.thread_notes
            .entry(thread)
            .or_insert_with(|| self.note.clone());
        if let Some((id, name)) = &agent {
            self.thread_agent.insert(thread, id.clone());
            // The mention's label is note text: shown on one clean line, like a settings name.
            self.agent_names
                .entry(id.clone())
                .or_insert_with(|| short_name(name));
        }
        // A reopened answer's thread has no session yet: its first turn carries the answer.
        let primer = if first {
            let Earlier { summary, session } = earlier.unwrap_or_default();
            let summary = summary.filter(|e| !e.trim().is_empty());
            // `earlier.session` is the default agent's: an @mentioned agent can't load it, so
            // its new thread gets the summary only.
            let session = session.filter(|_| agent.is_none());
            match session.filter(|s| !s.trim().is_empty()) {
                // Loaded already ([`Asks::warm_resume`]), with the summary for the link to send
                // if it couldn't be.
                Some(_) if loaded_ahead.is_some() => None,
                Some(session) => {
                    // The link sends the summary only if the session can't be loaded.
                    self.send(ToAgent::Resume {
                        thread,
                        session,
                        fallback: summary.into_iter().map(PromptBlock::Text).collect(),
                    });
                    None
                }
                None => summary,
            }
        } else {
            self.primers.remove(&thread)
        };
        let mut prompt = prompt_with(
            &question,
            context.as_deref(),
            first || primer.is_some(),
            primer.as_deref(),
        );
        let (mut extra, missing) = mention_blocks(&mentions, lookup);
        if let Some(l) = line_context {
            extra.insert(0, PromptBlock::Text(format!("{LINE_LEAD}{l}")));
        }
        extra.splice(0..0, cards.iter().map(CardAsk::prompt));
        // Context goes before the question, which stays last.
        let at = prompt.len().saturating_sub(1);
        prompt.splice(at..at, extra);

        // How to answer goes last of all, right before the question. A card to change is its own
        // answer.
        let style = if cards.iter().any(|c| c.only) {
            AnswerStyle::Auto
        } else {
            self.style
        };
        self.say_style(thread, style, &mut prompt);

        let id = format!("{PREFIX}{}", self.next_answer);
        self.next_answer += 1;
        let mark = Mark::of(&ed.doc, &line);
        let mut own_line = existing.is_none() && matches!(mark, Mark::Below(_));
        let mut at = line.end;
        ed.doc.break_history_group();
        ed.doc.undo_group(|d| match &existing {
            Some((r, _)) => {
                at = r.start;
                d.set_selection(r.start, r.end);
                d.insert_pill(id.clone(), MARK);
            }
            None => at = mark.put(d, &id),
        });
        ed.doc.break_history_group();
        ed.doc.set_caret(at + MARK.len());

        let mut answer = Answer::new(thread, prompt.clone());
        answer.notes = missing;
        answer.text_only = style == AnswerStyle::Text;
        for c in cards {
            answer.lend(c);
        }
        if let Some((_, was)) = &existing {
            own_line = self.answers.get(was).is_some_and(|a| a.own_line);
        }
        answer.own_line = own_line;
        self.answers.insert(id.clone(), answer);
        self.answer_agent.insert(id.clone(), self.rule_agent(&id));
        self.log.record(&AskEvent::Asked {
            ask: id.clone(),
            thread,
            prompt: without_cards(&prompt),
        });
        self.dispatch(&id);
        true
    }

    /// Puts `style` into `prompt`, a turn of `thread`, right before the question. An ask for text
    /// only leaves the guide to mindmirror's components out; the thread's first ask that may use
    /// them brings it along then.
    pub(super) fn say_style(
        &mut self,
        thread: ThreadId,
        style: AnswerStyle,
        prompt: &mut Vec<PromptBlock>,
    ) {
        let guide = |b: &PromptBlock| matches!(b, PromptBlock::Text(t) if t == UI_GUIDE);
        let guided = prompt.iter().any(guide);
        if style == AnswerStyle::Text {
            if guided {
                prompt.retain(|b| !guide(b));
                self.unguided.insert(thread);
            }
        } else if self.unguided.remove(&thread) && !guided {
            prompt.insert(0, PromptBlock::Text(UI_GUIDE.into()));
        }
        if let Some(s) = style.prompt() {
            prompt.insert(prompt.len().saturating_sub(1), PromptBlock::Text(s.into()));
        }
    }

    /// A turn of `thread`, other than `except`'s, is with the agent now.
    pub(super) fn thread_busy(&self, thread: ThreadId, except: Option<&str>) -> bool {
        self.answers.iter().any(|(id, a)| {
            Some(id.as_str()) != except
                && a.thread == thread
                && ((a.status.in_flight() && !a.queued) || a.ending)
        })
    }

    /// Sends answer `id`'s prompt, or queues it behind the turn its session is running.
    pub(super) fn dispatch(&mut self, id: &str) {
        let Some(a) = self.answers.get(id) else {
            return;
        };
        let thread = a.thread;
        if self.thread_busy(thread, Some(id)) {
            if let Some(a) = self.answers.get_mut(id) {
                a.queued = true;
            }
            return;
        }
        let prompt = a.prompt.clone();
        if let Some(a) = self.answers.get_mut(id) {
            a.queued = false;
        }
        crate::timing::start(id);
        self.set_up(thread);
        crate::timing::mark(id, "session setup ready");
        self.send(ToAgent::Ask {
            ask: id.to_owned(),
            thread,
            prompt,
        });
    }

    /// The note keyed `note` is open and its first new thread this run will reopen the default
    /// agent's earlier `session` ([`Earlier`]): load it now, so that ask doesn't wait for it. Where
    /// it can't be loaded, the thread's first turn starts with `summary`, as without this. One
    /// note at a time: each loaded session keeps an agent process of its own open.
    pub fn warm_resume(&mut self, note: &str, session: String, summary: Option<String>) {
        if !self.can_warm_resume() || !session_id_ok(&session) {
            return;
        }
        // Another note's loaded session nobody asked in: close it, so one stays open at most.
        if self
            .resumed_ahead
            .as_ref()
            .is_some_and(|(n, _, _)| n != note)
        {
            self.release_resumed();
        }
        if self.resumed_ahead.is_some() {
            return;
        }
        let thread = self.next_thread;
        self.next_thread += 1;
        // Like the spare session, it holds no note until the note's ask takes it.
        self.thread_notes.insert(thread, String::new());
        self.set_up(thread);
        if self.mcp.is_some() && !self.set_up.contains(&thread) {
            return;
        }
        let fallback = summary
            .filter(|s| !s.trim().is_empty())
            .into_iter()
            .map(PromptBlock::Text)
            .collect();
        self.send(ToAgent::Resume {
            thread,
            session: session.clone(),
            fallback,
        });
        self.send(ToAgent::Warm { thread });
        self.resumed_ahead = Some((note.to_owned(), thread, session));
    }

    /// Whether [`Asks::warm_resume`] would load anything now: warming is on and no answer of the
    /// default agent is running (loading takes a moment of the machine, as in [`Asks::warm_up`]).
    pub fn can_warm_resume(&self) -> bool {
        self.warm && self.idle()
    }

    /// The thread whose earlier session is loaded ahead, for tests.
    #[cfg(test)]
    pub fn resumed_ahead_thread(&self) -> Option<ThreadId> {
        self.resumed_ahead.as_ref().map(|(_, t, _)| *t)
    }

    /// The note whose earlier session is loaded ahead, waiting for its first ask.
    pub fn resumed_ahead_note(&self) -> Option<&str> {
        self.resumed_ahead.as_ref().map(|(n, _, _)| n.as_str())
    }

    /// Closes the earlier session loaded ahead ([`Asks::warm_resume`]) that no ask took: its note
    /// was asked from another way, or another note is open now.
    pub fn release_resumed(&mut self) {
        let Some((_, thread, _)) = self.resumed_ahead.take() else {
            return;
        };
        self.thread_notes.remove(&thread);
        self.set_up.remove(&thread);
        if let Some(mcp) = &mut self.mcp {
            mcp.forget(thread);
        }
        self.send(ToAgent::Release { thread });
    }

    /// Opens the next new thread's session ahead of its ask ([`Asks::warm`]), starting the default
    /// agent if it isn't running.
    pub(super) fn warm_up(&mut self) {
        self.rewarm = false;
        if !self.warm || self.spare.is_some() {
            return;
        }
        let thread = self.next_thread;
        self.next_thread += 1;
        // No note until a question takes the session: its tools act on none while it waits.
        self.thread_notes.insert(thread, String::new());
        self.set_up(thread);
        // Without its setup the session would open without mindmirror's tools.
        if self.mcp.is_some() && !self.set_up.contains(&thread) {
            return;
        }
        self.send(ToAgent::Warm { thread });
        self.spare = Some(thread);
    }

    /// The agent window opened for `agent` and the user is typing: start that agent and open the
    /// session its next new thread takes, so Send doesn't wait for either. The default agent has
    /// its own ([`Asks::warm_up`]). One agent at a time, while its window is open.
    pub fn warm_named(&mut self, agent: &str) {
        if !self.warm
            || agent == self.running_default()
            || self.spare_named.as_ref().is_some_and(|(a, _)| a == agent)
        {
            return;
        }
        self.release_named_spare();
        let thread = self.next_thread;
        self.next_thread += 1;
        self.thread_agent.insert(thread, agent.to_owned());
        // No note until the ask takes it, like the default agent's.
        self.thread_notes.insert(thread, String::new());
        self.set_up(thread);
        if self.mcp.is_some() && !self.set_up.contains(&thread) {
            self.forget_spare(thread);
            return;
        }
        self.send(ToAgent::Warm { thread });
        self.spare_named = Some((agent.to_owned(), thread));
    }

    /// The agent window closed: closes the session [`Asks::warm_named`] opened for it, if no ask
    /// took it. An agent started only for it ends too.
    pub(crate) fn release_named_spare(&mut self) {
        let Some((agent, thread)) = self.spare_named.take() else {
            return;
        };
        let asked = self
            .answers
            .values()
            .any(|a| self.thread_agent.get(&a.thread) == Some(&agent));
        if asked {
            self.send(ToAgent::Release { thread });
        } else {
            self.named_links.remove(&agent);
        }
        self.forget_spare(thread);
    }

    /// Drops what the app keeps for `thread`, opened ahead and never asked in.
    fn forget_spare(&mut self, thread: ThreadId) {
        self.thread_agent.remove(&thread);
        self.thread_notes.remove(&thread);
        self.set_up.remove(&thread);
        if let Some(mcp) = &mut self.mcp {
            mcp.forget(thread);
        }
    }

    /// Before `thread`'s first ask reaches the link: how to open its session, with
    /// mindmirror's MCP server when there is one.
    pub(super) fn set_up(&mut self, thread: ThreadId) {
        if self.set_up.contains(&thread) {
            return;
        }
        let note = self.thread_notes.get(&thread).cloned().unwrap_or_default();
        if self.mcp.is_none() && self.mcp_auto {
            self.mcp_auto = false;
            self.mcp = crate::agent_ui::Mcp::start();
        }
        let Some(mcp) = &mut self.mcp else {
            return;
        };
        // Agents look for workspace skills in the folder they work in: teach them mindmirror's
        // components there, once per run and folder, before the first session opens. On a first
        // launch that's before the window has made the folder, so it's made here; one that can't
        // be made yet is tried again with the next session.
        if let Some(folder) = &self.notes_folder
            && self.skill_folder.as_ref() != Some(folder)
            && ready_folder(folder).is_ok()
        {
            self.skill_folder = Some(folder.clone());
            install_skill(&self.rules.guard, folder);
        }
        match mcp.setup(thread, &note) {
            Ok(session) => {
                self.set_up.insert(thread);
                self.send(ToAgent::Setup { thread, session });
            }
            // The agent still answers, without cards.
            Err(e) => eprintln!("mindmirror: no card tools for this answer: {e}"),
        }
    }
}

/// The longest session id [`Asks::warm_resume`] sends the agent.
const MAX_SESSION_ID: usize = 256;

/// Whether `id`, read from a note's history file, looks like a session id: ASCII letters, digits
/// and `.` `_` `:` `-` only, starting with a letter or digit (so never `.`, `..` or something an
/// agent's command line could take for a flag, like `--resume`). A history can be edited or
/// synced from elsewhere, and an agent may use the id as a file name or a CLI argument.
pub(super) fn session_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_SESSION_ID
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}
