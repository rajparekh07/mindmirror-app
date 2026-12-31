//! Asking an agent from the note: starting an ask, the note's history of asks and answers, the
//! cards an agent draws, and keeping an answer.

use std::time::Instant;

use rune::Tx;

use crate::answer_style::AnswerStyle;
use crate::ask::Asks;
use crate::history::sync::at_once;
use crate::history::view::HistoryView;
use crate::mention_app::look_up;
use crate::notes::{Note, NoteId, Notes};
use crate::state::{Disk, HISTORY_RETRY, State, WARM_RESUME_AFTER};
use crate::{agent_ui, agent_window, ask, board, history, proposal};

/// What [`State::ask_at`] asks with. The default is ⌘Return: the line is the question, and the
/// cards on it go along.
#[derive(Default)]
pub(crate) struct AskAt<'a> {
    /// The agent window's text or a slash command's prompt, with the mentions among its words;
    /// without it the line is the question.
    pub(crate) request: Option<ask::Request<'a>>,
    /// The agent that asks, whatever agents the line mentions.
    pub(crate) prefer: Option<&'a str>,
    pub(crate) cards: Cards,
    /// How to answer it; without it, as the note's asks are ([`State::answer_style`]).
    pub(crate) style: Option<AnswerStyle>,
}

impl<'a> AskAt<'a> {
    /// `request` is the question, and agent `prefer` asks it when there is one. The cards on
    /// the line go along, as with ⌘Return.
    pub(crate) fn request(request: impl Into<ask::Request<'a>>, prefer: Option<&'a str>) -> Self {
        AskAt {
            request: Some(request.into()),
            prefer,
            cards: Cards::OnLine,
            style: None,
        }
    }

    /// The same, answered in `style`.
    pub(crate) fn styled(self, style: AnswerStyle) -> Self {
        AskAt {
            style: Some(style),
            ..self
        }
    }
}

/// The cards an ask from a line hands the agent to change.
#[derive(Default)]
pub(crate) enum Cards {
    /// Every kept card on the line. What the user typed into the open note's cards is written
    /// into the note first.
    #[default]
    OnLine,
    /// This card alone, exactly as given: nothing is written into the note and the line's other
    /// cards stay behind. The agent window's ask about one card
    /// ([`State::ask_card`]), which writes the cards back itself
    /// before it reads the card.
    Only(ask::CardAsk),
}

impl State {
    /// The ask flow records into the notes' histories. Tests and scenes that bring their own
    /// [`Asks`] get the log on their first frame.
    fn ensure_log(&mut self) {
        if !self.asks.has_log() {
            self.asks.set_log(self.history.log());
        }
    }

    /// ⌘Return: ask from the open note's line. The note's first new thread in this run picks up
    /// where the note's last conversation left off: the agent loads that session again where it
    /// can, and is sent a summary of the earlier asks where it can't.
    pub(super) fn ask(&mut self) -> bool {
        let at = self.notes.open().editor.doc.focus;
        self.ask_at(at, AskAt::default())
    }

    /// The kept cards on the open note's line holding byte `at`, each once, for an ask from it.
    /// Those that would make the request too long stay behind: the agent can't change them.
    fn cards_on_line(&self, at: usize) -> Vec<ask::CardAsk> {
        let open = self.notes.open();
        let line = crate::editor::line_range(&open.editor.doc.text, at);
        let mut out: Vec<ask::CardAsk> = Vec::new();
        for (r, pill) in open.editor.doc.pills() {
            if r.start < line.start || r.end > line.end {
                continue;
            }
            // A whole-note view is the page itself, not a card on this line.
            if let Some(Ok(surface)) = open.ui.kept(pill)
                && !out.iter().any(|c| c.surface == *surface)
                && let Some(sf) = open.ui.ui.surfaces.get(surface)
                && sf.slot != mm_ui::Slot::WholeNote
            {
                let room = mm_ui::Limits::V1
                    .max_payload_bytes
                    .saturating_sub(out.iter().map(|c| c.json.len()).sum());
                out.extend(
                    agent_window::card_ask(&open.ui, surface, false)
                        .filter(|c| c.json.len() <= room),
                );
            }
        }
        out
    }

    /// Asks from the open note's line holding byte `at`, as `with` says: ⌘Return when it is the
    /// default, the agent window's Send or a slash command with a request (see
    /// [`ask::AskFrom`]).
    pub(super) fn ask_at(&mut self, at: usize, with: AskAt<'_>) -> bool {
        let AskAt {
            request,
            prefer,
            cards,
            style,
        } = with;
        let cards = match cards {
            Cards::OnLine => {
                // What the user did in those cards goes into the note first.
                self.flush_cards(Instant::now());
                self.cards_on_line(at)
            }
            Cards::Only(card) => vec![card],
        };
        self.ensure_log();
        // A new answer's cards show before the ones asked for earlier.
        self.preview.pick = None;
        let open = self.notes.open_id();
        self.asks.note = open.key();
        self.history.set_note(open);
        let first = self.history.wants_summary(open);
        let earlier = if first {
            let events = self.history_events(open).0;
            self.recall_answer_style(&events);
            Some(ask::Earlier {
                summary: history::summary(&history::entries(&events)),
                session: history::last_session(&events, &self.asks.agent_id),
            })
        } else {
            None
        };
        let mut mentions = Asks::mentions_on(&self.notes.open().editor, at);
        mentions.extend(request.iter().flat_map(|r| r.mentions).cloned());
        let found = look_up(self, &mentions);
        self.asks.style = style.unwrap_or_else(|| self.answer_style());
        let ed = &mut self.notes.open_mut().editor;
        let asked = self.asks.ask_from(
            ed,
            ask::AskFrom {
                at: Some(at),
                request,
                prefer,
                cards: &cards,
                earlier,
                lookup: &found,
            },
        );
        if first && !asked {
            self.history.unmark_summary(open);
        }
        // The note's first ask went another way (to an agent named with @): its earlier session,
        // loaded ahead, won't be asked in.
        if first && asked && self.asks.resumed_ahead_note() == Some(&open.key()) {
            self.asks.release_resumed();
        }
        asked
    }

    /// Note `id`'s history events: what's on disk and what isn't written yet. With the lines that
    /// couldn't be read, and why the file couldn't be read at all.
    fn history_events(&self, id: NoteId) -> (Vec<mm_store::HistoryEvent>, usize, Option<String>) {
        let mut events = Vec::new();
        let (mut skipped, mut problem) = (0, None);
        let file = self
            .notes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.file.clone());
        if let (Disk::Open(lib), Some(file)) = (&self.disk, file) {
            match lib.history(&file).and_then(|h| h.read()) {
                Ok(read) => {
                    events = read.events;
                    skipped = read.skipped_lines;
                }
                Err(e) => problem = Some(format!("This note's history couldn't be read: {e}")),
            }
        }
        events.extend(self.history.pending(id).iter().cloned());
        (events, skipped, problem)
    }

    /// Note `id`'s history, one entry per ask.
    pub(super) fn history_of(&self, id: NoteId) -> (Vec<history::Entry>, usize, Option<String>) {
        let (events, skipped, problem) = self.history_events(id);
        (history::entries(&events), skipped, problem)
    }

    /// Takes what the ask flow recorded, writes it to each note's history file, and keeps the
    /// History view current.
    pub(super) fn record_history(&mut self, now: Instant) -> bool {
        self.ensure_log();
        let open = self.notes.open_id();
        let touched = self.history.take(open, &self.asks.agent);
        self.write_history(now);
        let stale = match &self.history_view {
            Some(v) => v.note != open || touched.contains(&v.note),
            None => false,
        };
        if stale {
            self.refresh_history_view();
        }
        stale
    }

    /// Appends each note's waiting events to its history file, once the note has a file. A
    /// failed write keeps the rest and tries again a few seconds later.
    pub(super) fn write_history(&mut self, now: Instant) {
        let Disk::Open(lib) = &self.disk else {
            return;
        };
        if self.history_retry.is_some_and(|t| t > now) {
            return;
        }
        self.history_retry = None;
        let alive: std::collections::HashSet<NoteId> = self.notes.iter().map(|n| n.id).collect();
        self.history.retain(|n| alive.contains(&n));
        let mut failed = None;
        for note in self.notes.iter() {
            let Some(file) = &note.file else { continue };
            let Some(events) = self.history.unwritten.get_mut(&note.id) else {
                continue;
            };
            if events.is_empty() {
                continue;
            }
            // Written events leave the queue, so a failure keeps only the rest.
            let (count, at_once) = (events.len(), events.iter().any(at_once));
            let result = lib.history(file).and_then(|h| {
                let written = h.append_all(events);
                if events.len() < count {
                    self.history_syncs.written(h, at_once, now);
                }
                written
            });
            if let Err(e) = result {
                failed = Some((note.title(), e));
                break;
            }
        }
        if let Some((title, e)) = failed {
            self.history_retry = Some(now + HISTORY_RETRY);
            self.say(
                format!("Couldn't save the history of “{title}”: {e}. mindmirror will try again."),
                true,
            );
        }
    }

    /// Note `id` has history that isn't on disk yet and has to get there. A new note nobody wrote
    /// in has no file to keep a history beside, so what waits for it (how its asks are to be
    /// answered) holds nothing up.
    pub(super) fn history_waits(&self, id: NoteId) -> bool {
        let blank = |n: &Note| {
            n.file.is_none()
                && n.markdown().trim().is_empty()
                && n.editor.doc.text.trim().is_empty()
        };
        !self.history.pending(id).is_empty() && !self.notes.iter().any(|n| n.id == id && blank(n))
    }

    /// Lets go of every note, for another notes folder. Its notes' ids start over, so what's kept
    /// by id and won't be written goes too.
    pub(super) fn let_go_of_notes(&mut self) {
        let ids: Vec<NoteId> = self.notes.iter().map(|n| n.id).collect();
        for id in ids {
            if !self.history_waits(id) {
                self.history.unwritten.remove(&id);
            }
        }
        self.answer_styles.clear();
        self.notes = Notes::default();
    }

    /// Reads the open note's history into the History view.
    pub(super) fn refresh_history_view(&mut self) {
        let open = self.notes.open_id();
        let (entries, skipped, problem) = self.history_of(open);
        let Some(v) = &mut self.history_view else {
            return;
        };
        if v.note != open {
            *v = HistoryView::new(open);
        }
        v.entries = entries;
        v.skipped = skipped;
        v.problem = problem;
        let keys: Vec<String> = v.entries.iter().map(|e| e.key.clone()).collect();
        v.expanded.retain(|k, _| keys.contains(k));
    }

    /// ⌘Y: show or hide the open note's history.
    pub(super) fn toggle_history(&mut self) {
        if self.history_view.take().is_some() {
            self.notes.open_mut().editor.doc.focused = true;
            return;
        }
        self.ensure_log();
        self.trash.shown = false;
        let open = self.notes.open_id();
        self.history.take(open, &self.asks.agent);
        self.history_view = Some(HistoryView::new(open));
        self.refresh_history_view();
    }

    /// Reopen in the History view: the answer goes back in the note under its ask.
    pub(super) fn reopen(&mut self, key: &str) {
        let Some(e) = self
            .history_view
            .as_ref()
            .and_then(|v| v.entries.iter().find(|e| e.key == key))
            .cloned()
        else {
            return;
        };
        if !e.can_reopen() {
            return;
        }
        self.history_view = None;
        self.ensure_log();
        let open = self.notes.open_id();
        self.history.set_note(open);
        self.history.reopening(&e.key);
        self.asks.note = open.key();
        let ed = &mut self.notes.open_mut().editor;
        let agent = e.agent_id.as_deref();
        if self
            .asks
            .reopen(ed, &e.question, &e.answer, agent)
            .is_some()
        {
            ed.doc.focused = true;
        }
    }

    /// Loads the open note's earlier session ahead of its first ask this run, once the note has
    /// been open for [`WARM_RESUME_AFTER`] (flipping through notes loads nothing). The ask then
    /// doesn't wait for the agent to load it. Returns when to look again.
    pub(super) fn warm_resume(&mut self, now: Instant) -> Option<Instant> {
        if !self.asks.warm {
            return None;
        }
        let open = self.notes.open_id();
        match self.open_since {
            Some((id, _, _)) if id == open => {}
            _ => self.open_since = Some((open, now, false)),
        }
        let (_, since, tried) = self.open_since?;
        if tried {
            return None;
        }
        let at = since + WARM_RESUME_AFTER;
        if now < at {
            return Some(at);
        }
        // Another note is open now: the loaded session of the one before goes, whether or not
        // this one has a session to load.
        if self
            .asks
            .resumed_ahead_note()
            .is_some_and(|n| n != open.key())
        {
            self.asks.release_resumed();
        }
        if self.history.summarized(open) || self.asks.resumed_ahead_note() == Some(&open.key()) {
            self.open_since = Some((open, since, true));
            return None;
        }
        // While an answer streams, look again later; only then read the history.
        if !self.asks.can_warm_resume() {
            return Some(now + WARM_RESUME_AFTER);
        }
        self.open_since = Some((open, since, true));
        let events = self.history_events(open).0;
        self.recall_answer_style(&events);
        let session = history::last_session(&events, &self.asks.agent_id)?;
        let summary = history::summary(&history::entries(&events));
        self.asks.warm_resume(&open.key(), session, summary);
        None
    }

    /// Agents' tool calls, the open note's cards brought in line with its text, and presses on
    /// cards sent on. True when anything the window shows changed.
    pub(super) fn cards(&mut self) -> bool {
        let mut changed = false;
        let calls = self
            .asks
            .mcp
            .as_ref()
            .map(|m| m.calls())
            .unwrap_or_default();
        let disk = &self.disk;
        let path_of = |file: &mm_store::NoteId| match disk {
            Disk::Open(lib) => lib.path(file),
            _ => None,
        };
        for call in calls {
            changed |= agent_ui::handle(call, &mut self.notes, &mut self.asks, &path_of);
        }
        // Edits agents proposed, allowed or not on their cards.
        for d in self.asks.take_decided() {
            if !d.allow {
                continue;
            }
            let Some(note) = self.notes.iter_mut().find(|n| n.id.key() == d.note) else {
                self.asks
                    .edit_failed(&d.ask, "its note isn't open in mindmirror any more.");
                continue;
            };
            match proposal::apply(&mut note.editor, &d.edits, &d.ask) {
                Ok(()) => changed = true,
                Err(why) => self.asks.edit_failed(&d.ask, &why),
            }
        }
        // Cards agents changed in turns that have ended are written into their notes, whichever
        // note is open.
        let asks = &self.asks;
        let elsewhere = settle_cards(&mut self.notes, Instant::now(), |ask| {
            asks.answers
                .get(ask)
                .is_some_and(|a| a.status.in_flight() || a.ending)
        });
        for id in elsewhere {
            changed |= self.sync_note(id, Instant::now());
        }
        let note = self.notes.open_mut();
        for ask in self.asks.discarded.drain(..) {
            note.ui.drop_edits(&ask);
            note.ui.forget_inserted(&ask);
        }
        changed |= note.ui.sync(&note.editor);
        changed |= note.ui.write_back(&mut note.editor, Instant::now(), false);
        self.asks
            .follow_cards(&note.editor, |surface| note.ui.pill_of(surface));
        for ev in note.ui.ui.take_events() {
            changed = true;
            match &ev {
                mm_ui::UiEvent::Action {
                    surface_id,
                    component_id,
                    name,
                    ..
                } => {
                    // Kept cards belong to the note: no agent is listening.
                    let Some(ask) = note.ui.places.get(surface_id).cloned() else {
                        continue;
                    };
                    // A drawing's script can send on every click or key: its turns go only while
                    // the answer is idle, so it can't queue up a pile of agent turns.
                    let from_canvas = note
                        .ui
                        .ui
                        .surfaces
                        .get(surface_id)
                        .and_then(|s| s.component(component_id))
                        .is_some_and(|c| matches!(c.kind, mm_ui::Kind::Canvas(_)));
                    if from_canvas && !self.asks.answer_idle(&ask) {
                        continue;
                    }
                    self.asks.log_card_action(&ask, surface_id, name);
                    if let Some(prompt) = agent_ui::action_prompt(&ev) {
                        self.asks.act(&ask, prompt);
                    }
                }
                mm_ui::UiEvent::OpenUrl {
                    surface_id, url, ..
                } => note.ui.link = Some((surface_id.clone(), url.clone())),
                mm_ui::UiEvent::FollowUp { surface_id, at } => {
                    // The same as a right-click on a card without a ContextMenu.
                    self.follow_up = Some((surface_id.clone(), *at));
                }
                mm_ui::UiEvent::Board {
                    surface_id, edit, ..
                } => {
                    let before = board::view_of(&note.ui, &note.editor);
                    if !board::edit(&mut note.ui, &mut note.editor, edit) {
                        continue;
                    }
                    // A kept board belongs to the note: no agent is listening.
                    let Some(ask) = note.ui.places.get(surface_id).cloned() else {
                        continue;
                    };
                    let after = board::view_of(&note.ui, &note.editor);
                    let prompt = note
                        .ui
                        .ui
                        .surfaces
                        .get(surface_id)
                        .and_then(|sf| board::prompt(sf, edit, &before, &after));
                    if let Some(prompt) = prompt {
                        self.asks.act(&ask, prompt);
                    }
                }
            }
        }
        changed
    }

    /// Writes what the user typed into the open note's kept cards now, without waiting for the
    /// typing pause.
    pub(super) fn flush_cards(&mut self, now: Instant) {
        let note = self.notes.open_mut();
        note.ui.write_back(&mut note.editor, now, true);
    }
}

/// Settles the kept cards agents changed, in every note: those of a turn that has ended
/// (`running` says of an answer whether its turn goes on) are due to be written into their
/// note. Notes other than the open one are written now, and come back for the caller to queue
/// for saving; the open note's cards are written by its own write-back.
pub(super) fn settle_cards(
    notes: &mut Notes,
    now: Instant,
    running: impl Fn(&str) -> bool,
) -> Vec<NoteId> {
    let open = notes.open_id();
    let mut elsewhere = Vec::new();
    for note in notes.iter_mut() {
        if note.ui.settle_edits(&running) && note.id != open {
            note.ui.write_back(&mut note.editor, now, true);
            elsewhere.push(note.id);
        }
    }
    elsewhere
}

/// Keep on an answer block: its text and its cards go into the note.
pub(super) fn keep_answer(s: &mut State, id: &str) {
    let note = s.notes.open_mut();
    let bodies = note.ui.keep_bodies(id);
    s.asks.keep_with(id, &mut note.editor, &bodies);
}

/// The ✓ menu's Agent Settings…: the settings page, open at the answer's agent, where its
/// Always rules are listed with Forget.
pub(super) fn answer_settings(s: &mut State, id: &str, tx: &mut Tx) {
    let agent = s.asks.agent_id_of(id);
    s.open_agent_settings(&agent);
    tx.focus("settings-done", false);
}

/// Keeps every answer that ended well from an agent whose answers are always kept, in whichever
/// note it is: the same undoable edit Keep makes, with the note's caret left where the user had it.
pub(super) fn auto_keep(s: &mut State) -> bool {
    let ids = s.asks.take_auto_keep();
    let mut kept = false;
    for id in ids {
        let found = s.notes.iter_mut().find_map(|n| {
            let r = n.editor.doc.pills().find(|(_, p)| *p == id)?.0;
            Some((n, r))
        });
        let Some((note, r)) = found else {
            // Discarded, or its note is gone: nothing to keep.
            continue;
        };
        let ed = &note.editor.doc;
        let (anchor, focus, before) = (ed.anchor, ed.focus, ed.text.len());
        let bodies = note.ui.keep_bodies(&id);
        if !s.asks.keep_with(&id, &mut note.editor, &bodies) {
            continue;
        }
        kept = true;
        // The kept text replaced the anchor: places after it move by what was added, places
        // before it stay, and a caret at the anchor's end follows the answer as Keep's would.
        let doc = &mut note.editor.doc;
        let grown = doc.text.len() as isize - before as isize;
        let at_end = doc.focus;
        let moved = |p: usize| {
            if p < r.end {
                p.min(r.start)
            } else if p == r.end && anchor == focus {
                at_end
            } else {
                (p as isize + grown).max(0) as usize
            }
        };
        let (a, f) = (moved(anchor), moved(focus));
        let len = doc.text.len();
        doc.set_selection(a.min(len), f.min(len));
        // The open note's edits are noted every frame; another note's only here.
        let in_note = note.id;
        if in_note != s.notes.open_id() {
            s.sync_note(in_note, Instant::now());
        }
    }
    kept
}
