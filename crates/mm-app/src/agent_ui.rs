//! Agent-made UI in the note: cards an agent shows with `ui_show`, where they sit, and what
//! happens when the user presses their buttons.
//!
//! - **Getting the tools to the agent.** [`Mcp`] owns mindmirror's [`AppListener`]. Each answer
//!   thread (one ACP session) gets its own [`SessionGrant`], and its `session/new` carries
//!   `mindmirror mcp` with that grant's token ([`Mcp::setup`]). Tool calls come back on the
//!   listener's channel and the app answers them on its own thread, each frame ([`handle`]).
//! - **Ownership.** A thread's agent is [`agent_of`] that thread, so one session can change only
//!   the cards it made, and two sessions of the same agent stay apart. Kept cards belong to the
//!   note ([`KEPT`]), so no agent can change them any more, but for one the user hands over:
//!   the edit button or a right-click on a card, or an ask from the card's own line, lends that
//!   card to the answer ([`crate::ask::CardAsk`]). The agent is sent the card as it is now, and
//!   its `ui_show` for that card changes it where it is ([`NoteUi::edit`]). The turn's change is
//!   written into the note as one undoable edit when the turn ends.
//! - **Where cards go.** A card appears in the answer block of the ask that was running when the
//!   agent made it (inline), or in the column beside the page when the agent asks for the
//!   margin, or in place of the page when it asks for a whole-note view: a Board, which is the
//!   note's own text drawn as columns ([`crate::board`]).
//! - **Discard, Keep and undo.** A card is drawn only while its answer's anchor is in the note.
//!   When the anchor leaves (Discard, Keep) the card is set aside, and undo brings it back with
//!   the anchor ([`NoteUi::sync`]). Keep writes each card into the note as a fenced `a2ui` block
//!   (a `ui:` pill in the editor), which loads back as the same card owned by the note.
//! - **Presses.** A Button's event goes back to the agent that owns the card as a new turn in
//!   the same session, shown in the same answer block ([`action_prompt`]). A link is never
//!   opened from here: the block shows the address and opens it only when the user says so.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use mm_acp::{McpServerSpec, NewSession, PromptBlock};
use mm_mcp::{
    AppError, AppListener, AppReply, AppRequest, Incoming, NoteSnapshot, SessionGrant, SocketError,
};
use mm_ui::{AgentId, Change, Limits, Message, Payload, Slot, UiEvent, UiState, parse_text};
use serde_json::{Map, Value, json};

use crate::ask::{AskId, Asks, ThreadId};
use crate::editor::Editor;
use crate::editor::markdown::ui_body;
use crate::notes::Notes;

/// Owner of the cards a user kept: the note itself.
pub const KEPT: &str = "note";

/// The owner of the cards made in answer thread `thread`.
pub fn agent_of(thread: ThreadId) -> AgentId {
    AgentId::new(format!("thread:{thread}"))
}

/// The thread a card owner stands for, when it is one.
pub fn thread_of(agent: &AgentId) -> Option<ThreadId> {
    agent.0.strip_prefix("thread:")?.parse().ok()
}

/// The MCP server's name in `session/new`; agents see its tools as `mcp__mindmirror__<tool>`.
pub const SERVER_NAME: &str = "mindmirror";

/// `session/new`'s `_meta` for a thread with mindmirror's tools. Claude Code asks for permission
/// before every MCP tool call, which would put a permission card in front of every
/// card the agent draws. So the Claude Code adapter is told up front that mindmirror's own tools
/// are allowed. They only draw cards in this note, read it, or propose an edit the
/// user must keep; none touches a file. Other agents ignore this.
pub fn session_meta() -> Map<String, Value> {
    let tools: Vec<String> = mm_mcp::tools::TOOL_NAMES
        .iter()
        .map(|t| format!("mcp__{SERVER_NAME}__{t}"))
        .collect();
    let mut meta = Map::new();
    meta.insert(
        "claudeCode".into(),
        json!({"options": {"allowedTools": tools}}),
    );
    meta
}

/// mindmirror's MCP server for agent sessions: the app's socket and one grant per thread.
pub struct Mcp {
    listener: AppListener,
    rx: Receiver<Incoming>,
    /// The binary that runs `mcp` (`mindmirror mcp`).
    command: PathBuf,
    grants: HashMap<ThreadId, SessionGrant>,
}

impl Mcp {
    /// Listens at `socket`; sessions start `command mcp`.
    pub fn bind(
        socket: impl Into<PathBuf>,
        command: impl Into<PathBuf>,
    ) -> Result<Mcp, SocketError> {
        let (listener, rx) = AppListener::bind(socket)?;
        Ok(Mcp {
            listener,
            rx,
            command: command.into(),
            grants: HashMap::new(),
        })
    }

    /// The app's own server, at the default socket, starting this binary. `None` (and a line on
    /// stderr) when it can't listen: answers still work, without cards.
    pub fn start() -> Option<Mcp> {
        let command = match std::env::current_exe() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("mindmirror: agents won't get mindmirror's tools: {e}");
                return None;
            }
        };
        match Mcp::bind(mm_mcp::default_socket_path(), command) {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("mindmirror: agents won't get mindmirror's tools: {e}");
                None
            }
        }
    }

    /// How `thread`'s session opens for the note keyed `note`: mindmirror's server with the
    /// thread's own token, and [`session_meta`]. The grant lives as long as the app does, so a
    /// session the agent reopens after a restart keeps its cards.
    pub fn setup(&mut self, thread: ThreadId, note: &str) -> std::io::Result<NewSession> {
        let grant = match self.grants.get(&thread) {
            Some(g) => g,
            None => {
                let g = self.listener.open_session(agent_of(thread), note)?;
                self.grants.entry(thread).or_insert(g)
            }
        };
        let launch = grant.launch(&self.command);
        Ok(NewSession {
            cwd: None,
            mcp_servers: vec![McpServerSpec::Stdio {
                name: SERVER_NAME.into(),
                command: launch.command,
                args: launch.args,
                env: launch.env,
            }],
            meta: Some(session_meta()),
        })
    }

    /// The note `thread`'s grant acts on, for tests.
    #[cfg(test)]
    pub fn note_of(&self, thread: ThreadId) -> Option<&str> {
        self.grants
            .get(&thread)
            .map(|g| g.session().note_id.as_str())
    }

    /// Drops `thread`'s grant: its session's tools stop working.
    pub fn forget(&mut self, thread: ThreadId) {
        self.grants.remove(&thread);
    }

    /// Points `thread`'s session, opened ahead of its first ask, at the note keyed `note`.
    pub fn move_to(&mut self, thread: ThreadId, note: &str) {
        if let Some(g) = self.grants.get_mut(&thread) {
            g.set_note(note);
        }
    }

    /// Tool calls waiting for the app.
    pub fn calls(&self) -> Vec<Incoming> {
        self.rx.try_iter().collect()
    }
}

/// A note's cards: the surfaces, where each live one belongs, and what is set aside.
#[derive(Default)]
pub struct NoteUi {
    pub ui: UiState,
    /// The answer each live card belongs to.
    pub places: HashMap<String, AskId>,
    /// Cards of answers whose anchor left the note: their owner and snapshots, to bring back
    /// when the anchor does (undo of Discard or Keep).
    aside: HashMap<AskId, (AgentId, Vec<Value>)>,
    /// Kept cards by pill id: the surface each one made, or why it couldn't be shown.
    kept: HashMap<String, Result<String, String>>,
    /// Each shown kept card as the note last stored it ([`UiState::snapshot`]), to tell when the
    /// user has changed something in it.
    kept_base: HashMap<String, Value>,
    /// Cards inserted one at a time from the preview ([`NoteUi::take_for_insert`]), one record
    /// per surface (the newest insert): what to bring back to the preview when undo takes its
    /// pill out. A record goes when the agent deletes the card or its answer leaves the note.
    inserted: HashMap<String, Inserted>,
    /// The thread that made each card this run, kept ones too: an edit goes back to the agent
    /// and session that know the card.
    made_by: HashMap<String, ThreadId>,
    /// Kept cards an agent changed in a turn that is still running, with the answer: written
    /// into the note once the turn ends, so one turn is one undo step.
    editing: HashMap<String, AskId>,
    /// A link a card asked to open, waiting for the user: surface and address.
    pub link: Option<(String, String)>,
    /// The whole-note view (see [`crate::board`]).
    pub whole: crate::board::WholeNote,
    /// [`UiState::revision`] at the last write-back, so an unchanged card isn't snapshotted.
    seen_rev: Option<u64>,
    /// A kept card the user is typing in and when the pause ends: it's written back once the
    /// typing stops, so one run of typing is one undo step.
    pause: Option<(String, Instant)>,
}

/// A card the user inserted on its own, while its answer stays: enough to put it back in the
/// preview if undo takes its pill out of the note.
#[derive(Clone, Debug)]
struct Inserted {
    /// The pill the card became in the note.
    pill: String,
    ask: AskId,
    owner: AgentId,
    snapshot: Value,
}

/// How long typing in a kept card has to stop before the card is written into the note.
pub const TYPING_PAUSE: Duration = Duration::from_millis(1000);

impl NoteUi {
    pub fn new() -> NoteUi {
        NoteUi {
            ui: UiState::new(Limits::V1),
            ..NoteUi::default()
        }
    }

    /// Applies `owner`'s payload, made while answer `ask` was running: new cards belong to that
    /// answer, removed ones are forgotten.
    pub fn show(
        &mut self,
        owner: &AgentId,
        ask: &str,
        payload: &Payload,
    ) -> Result<Vec<Change>, mm_ui::UiErrors> {
        let changes = self.ui.apply(owner, payload)?;
        for c in &changes {
            match c {
                Change::Created { surface_id } => {
                    self.places.insert(surface_id.clone(), ask.to_owned());
                    if let Some(thread) = thread_of(owner) {
                        self.made_by.insert(surface_id.clone(), thread);
                    }
                    // Its card offers a follow-up with its agent while its answer is there.
                    self.ui.set_follow_up(surface_id, !ask.is_empty());
                }
                Change::Deleted { surface_id } => {
                    self.places.remove(surface_id);
                    // The agent deleted it: undo of an earlier insert doesn't bring it back.
                    self.inserted.remove(surface_id);
                }
                _ => {}
            }
        }
        Ok(changes)
    }

    /// The live cards of answer `ask` in `slot`, in the order they were made.
    pub fn cards_of(&self, ask: &str, slot: Slot) -> Vec<String> {
        self.ui
            .surfaces
            .surfaces()
            .iter()
            .filter(|s| s.slot == slot && self.places.get(&s.id).is_some_and(|a| a == ask))
            .map(|s| s.id.clone())
            .collect()
    }

    /// Insert on one card in the preview: the A2UI block the note will hold for live card
    /// `surface` of answer `ask`, as Keep writes it. The live card leaves the answer (its pill
    /// in the note takes its place once [`NoteUi::sync`] reads it), and is remembered so undo
    /// brings it back to the preview. `None`, with nothing changed, when it isn't one of the
    /// answer's live cards or wouldn't read back.
    pub fn take_for_insert(&mut self, ask: &str, surface: &str) -> Option<String> {
        if self.places.get(surface).is_none_or(|a| a != ask) {
            return None;
        }
        let s = self.ui.surfaces.get(surface)?;
        let owner = s.owner.clone();
        let snap = crate::board::kept_snapshot(&self.ui, s)?;
        let body = serde_json::to_string_pretty(&snap).ok()?;
        if let Err(e) = parse_text(&body, &Limits::V1) {
            eprintln!("mindmirror: a card is too big to keep: {e}");
            return None;
        }
        // The undo copy is what the agent last showed, as the user left it but with password
        // fields emptied (the redacted snapshot); the note gets the kept snapshot.
        let live = self.ui.snapshot(surface)?;
        self.places.remove(surface);
        self.ui.remove(surface);
        self.inserted.insert(
            surface.to_owned(),
            Inserted {
                pill: crate::editor::markdown::ui_id(&body),
                ask: ask.to_owned(),
                owner,
                snapshot: live,
            },
        );
        Some(body)
    }

    /// The kept card `surface`'s pill in the note.
    pub fn pill_of(&self, surface: &str) -> Option<&str> {
        self.kept
            .iter()
            .find(|(_, k)| k.as_ref().is_ok_and(|s| s == surface))
            .map(|(p, _)| p.as_str())
    }

    /// The thread that made card `surface` this run, if one did.
    pub fn made_by(&self, surface: &str) -> Option<ThreadId> {
        self.made_by.get(surface).copied()
    }

    /// Card `surface` as it is now, as the JSON an agent asked to change it gets: what the note
    /// would keep, without a scripted canvas's saved picture (its script draws it) and pause.
    pub fn json_for_agent(&self, surface: &str) -> Option<String> {
        let mut snap = self.ui.snapshot(surface)?;
        if let Some(Value::Array(parts)) = snap.pointer_mut("/createSurface/components") {
            for part in parts.iter_mut().filter_map(Value::as_object_mut) {
                if part.contains_key("script") {
                    part.remove("svg");
                    part.remove("paused");
                }
            }
        }
        serde_json::to_string(&snap).ok().map(escape_line_ends)
    }

    /// Whether an agent speaking for `owner` in answer `ask` could be handed card `surface`: a
    /// kept card, or its own live one.
    fn can_edit(&self, owner: &AgentId, surface: &str) -> bool {
        self.ui
            .surfaces
            .get(surface)
            .is_some_and(|s| s.owner.0 == KEPT || s.owner == *owner)
    }

    /// Changes card `surface` where it is, for answer `ask`, which the user asked to change it.
    /// Nothing changes when the card would no longer fit in the note.
    pub fn edit(
        &mut self,
        ask: &str,
        surface: &str,
        payload: &Payload,
    ) -> Result<Vec<Change>, mm_ui::UiErrors> {
        let kept = self.pill_of(surface).is_some();
        if kept {
            let mut trial = self.ui.surfaces.clone();
            trial.edit(surface, payload)?;
            if let Some(s) = trial.get(surface) {
                parse_text(&s.snapshot().to_string(), &Limits::V1)?;
            }
        }
        if kept {
            // Whatever script the change brings waits for the user's Run.
            self.ui.pause_scripts(surface);
        }
        let changes = self.ui.edit(surface, payload)?;
        if kept {
            self.editing.insert(surface.to_owned(), ask.to_owned());
        }
        Ok(changes)
    }

    /// Kept cards changed in a turn that has ended (`running` says of an answer whether its turn
    /// goes on) are due to be written into the note. True when there are any.
    pub fn settle_edits(&mut self, running: impl Fn(&str) -> bool) -> bool {
        let before = self.editing.len();
        self.editing.retain(|_, ask| running(ask));
        let settled = self.editing.len() < before;
        if settled {
            // The card may not have changed since it was last looked at: look again.
            self.seen_rev = None;
        }
        settled
    }

    /// Answer `ask` was discarded: what its running turn changed in kept cards goes, and they
    /// are read from the note again.
    pub fn drop_edits(&mut self, ask: &str) {
        let dropped: Vec<String> = self
            .editing
            .iter()
            .filter(|(_, a)| *a == ask)
            .map(|(s, _)| s.clone())
            .collect();
        for surface in dropped {
            self.editing.remove(&surface);
            if let Some(pill) = self.pill_of(&surface).map(str::to_owned) {
                self.kept.remove(&pill);
                self.kept_base.remove(&pill);
                self.ui.remove(&surface);
            }
        }
    }

    /// A card sits in the margin, so the page shares the window with the margin column.
    pub fn has_margin(&self) -> bool {
        self.ui.surfaces.surfaces().iter().any(|s| {
            s.slot == Slot::Margin && (s.owner.0 == KEPT || self.places.contains_key(&s.id))
        })
    }

    /// The kept card a pill draws: its surface, or why it can't be drawn.
    pub fn kept(&self, pill: &str) -> Option<&Result<String, String>> {
        self.kept.get(pill)
    }

    /// Snapshots of answer `ask`'s live cards, for Keep: one A2UI block each, as the note
    /// will store it.
    pub fn keep_bodies(&self, ask: &str) -> Vec<String> {
        self.ui
            .surfaces
            .surfaces()
            .iter()
            .filter(|s| self.places.get(&s.id).is_some_and(|a| a == ask))
            .filter_map(|s| crate::board::kept_snapshot(&self.ui, s))
            .filter_map(|v| serde_json::to_string_pretty(&v).ok())
            // A card that wouldn't read back (it grew past the limits) isn't written: it would
            // only show as an error when the note opens again.
            .filter(|body| match parse_text(body, &Limits::V1) {
                Ok(_) => true,
                Err(e) => {
                    eprintln!("mindmirror: a card is too big to keep: {e}");
                    false
                }
            })
            .collect()
    }

    /// Writes what the user changed in kept cards (ticks, picks, typed text, slider values)
    /// back into the note, so a card reloads as they left it. Each change replaces the card's
    /// pill with one holding its new block, as an undoable edit; undo puts the card back as it
    /// was. Password fields never reach the note ([`UiState::snapshot`]). True when the note
    /// changed.
    ///
    /// Ticks and picks are written at once. Typing is written when it pauses for
    /// [`TYPING_PAUSE`] (or another input changes), so one run of typing is one undo step;
    /// `flush` writes everything now, for leaving the note or quitting. A card an agent is
    /// changing is written when its turn ends ([`NoteUi::settle_edits`]), even with `flush`, so
    /// the whole turn is one undo step. A card whose pill is in
    /// the note more than once is updated in every copy, in one step. Nothing is snapshotted
    /// when nothing changed since the last call.
    pub fn write_back(&mut self, ed: &mut Editor, now: Instant, flush: bool) -> bool {
        let rev = self.ui.revision();
        let fresh = self.seen_rev != Some(rev);
        if fresh {
            self.seen_rev = Some(rev);
            self.pause = self
                .ui
                .typing_in()
                .map(|s| (s.to_owned(), now + TYPING_PAUSE));
        }
        let paused = self.pause.as_ref().is_some_and(|(_, at)| now >= *at);
        if !fresh && !flush && !paused {
            return false;
        }
        let waiting = match &self.pause {
            Some((s, at)) if !flush && now < *at => Some(s.clone()),
            _ => None,
        };
        if waiting.is_none() {
            self.pause = None;
        }
        let mut changed = false;
        let shown: Vec<(String, String)> = self
            .kept
            .iter()
            .filter_map(|(p, k)| k.as_ref().ok().map(|s| (p.clone(), s.clone())))
            .filter(|(_, s)| waiting.as_ref() != Some(s))
            .filter(|(_, s)| !self.editing.contains_key(s))
            .collect();
        for (pill, surface) in shown {
            let Some(now) = self.ui.snapshot(&surface) else {
                continue;
            };
            if self.kept_base.get(&pill) == Some(&now) {
                continue;
            }
            // Only a block that reads back as a card replaces the one in the note.
            let Ok(body) = serde_json::to_string_pretty(&now) else {
                continue;
            };
            if parse_text(&body, &Limits::V1).is_err() {
                continue;
            }
            let ranges: Vec<_> = ed
                .doc
                .pills()
                .filter(|(_, id)| *id == pill)
                .map(|(r, _)| r)
                .collect();
            if ranges.is_empty() {
                continue;
            }
            let id = crate::editor::markdown::ui_id(&body);
            let (anchor, focus) = (ed.doc.anchor, ed.doc.focus);
            ed.doc.break_history_group();
            ed.doc.undo_group(|d| {
                // Last first, so earlier ranges stay where they are.
                for range in ranges.into_iter().rev() {
                    d.replace_with_pill(range, id.clone(), crate::editor::markdown::UI_MARK);
                }
            });
            ed.doc.break_history_group();
            // The pill keeps its length, so the user's place in the text doesn't move.
            ed.doc.set_selection(anchor, focus);
            self.kept.remove(&pill);
            self.kept_base.remove(&pill);
            if let Some(i) = self.inserted.values_mut().find(|i| i.pill == pill) {
                i.pill = id.clone();
            }
            self.kept.insert(id.clone(), Ok(surface));
            self.kept_base.insert(id, now);
            changed = true;
        }
        changed
    }

    /// When a kept card's typing pause ends, for the app's next wake.
    pub fn due(&self) -> Option<Instant> {
        self.pause.as_ref().map(|(_, at)| *at)
    }

    /// Brings the cards in line with the note's text. True when anything changed.
    ///
    /// 1. Kept cards whose pill left the text go.
    /// 2. Live cards whose answer anchor left the text are set aside.
    /// 3. Set-aside cards whose anchor is back return.
    /// 4. Kept pills new to the text are read and shown. A card inserted from the preview whose
    ///    pill is back (redo) leaves the preview first, so its kept copy can take its id.
    /// 5. A card inserted from the preview whose pill left (undo) goes back to the preview, when
    ///    its answer is still in the note and nothing else holds its id.
    pub fn sync(&mut self, ed: &Editor) -> bool {
        let pills: HashSet<&str> = ed.doc.pills().map(|(_, id)| id).collect();
        let mut changed = false;

        // Undo took out the answer that is changing a kept card: its change goes too.
        let undone: HashSet<AskId> = self
            .editing
            .values()
            .filter(|ask| !pills.contains(ask.as_str()))
            .cloned()
            .collect();
        for ask in undone {
            self.drop_edits(&ask);
            changed = true;
        }

        let gone: Vec<String> = self
            .kept
            .keys()
            .filter(|p| !pills.contains(p.as_str()))
            .cloned()
            .collect();
        for pill in gone {
            self.kept_base.remove(&pill);
            if let Some(Ok(surface)) = self.kept.remove(&pill) {
                self.editing.remove(&surface);
                self.ui.remove(&surface);
            }
            changed = true;
        }

        let away: Vec<(String, AskId)> = self
            .places
            .iter()
            .filter(|(_, ask)| !pills.contains(ask.as_str()))
            .map(|(s, a)| (s.clone(), a.clone()))
            .collect();
        for (surface, ask) in away {
            self.places.remove(&surface);
            self.ui.set_follow_up(&surface, false);
            if let Some(s) = self.ui.surfaces.get(&surface) {
                let entry = self
                    .aside
                    .entry(ask)
                    .or_insert_with(|| (s.owner.clone(), Vec::new()));
                entry.1.push(s.snapshot());
            }
            self.ui.remove(&surface);
            changed = true;
        }

        let back: Vec<AskId> = self
            .aside
            .keys()
            .filter(|a| pills.contains(a.as_str()))
            .cloned()
            .collect();
        for ask in back {
            let Some((owner, snaps)) = self.aside.remove(&ask) else {
                continue;
            };
            for snap in snaps {
                match parse_text(&snap.to_string(), &Limits::V1)
                    .and_then(|p| self.ui.apply(&owner, &p))
                {
                    Ok(changes) => {
                        for c in changes {
                            if let Change::Created { surface_id } = c {
                                // Back with its answer, the card can be followed up again.
                                self.ui.set_follow_up(&surface_id, !ask.is_empty());
                                self.places.insert(surface_id, ask.clone());
                            }
                        }
                    }
                    // The note is full now, or a kept copy took its id: the card stays gone.
                    Err(e) => eprintln!("mindmirror: a card couldn't come back: {e}"),
                }
            }
            changed = true;
        }

        let new: Vec<String> = pills
            .iter()
            .filter(|p| ui_body(p).is_some() && !self.kept.contains_key(**p))
            .map(|p| p.to_string())
            .collect();
        for (surface, i) in &mut self.inserted {
            if new.contains(&i.pill) && self.places.get(surface) == Some(&i.ask) {
                // Redo put the pill back while the agent's card was live again, maybe changed
                // since: keep that version, so the next undo brings back the newest card.
                if let Some(s) = self.ui.surfaces.get(surface) {
                    i.owner = s.owner.clone();
                }
                if let Some(snap) = self.ui.snapshot(surface) {
                    i.snapshot = snap;
                }
                self.places.remove(surface);
                self.ui.remove(surface);
            }
        }
        for pill in new {
            let body = ui_body(&pill).unwrap_or_default();
            let shown = parse_text(body, &Limits::V1)
                .map_err(|e| e.to_string())
                .and_then(|p| {
                    let id = created_surface(&p)?;
                    // Whoever wrote the note file, its scripts wait for the user's Run: paused
                    // before anything draws, and every surface the block made, to be sure.
                    self.ui.pause_scripts(&id);
                    let changes = self
                        .ui
                        .apply(&AgentId::new(KEPT), &p)
                        .map_err(|e| e.to_string())?;
                    for c in changes {
                        if let Change::Created { surface_id } = c {
                            self.ui.pause_scripts(&surface_id);
                        }
                    }
                    Ok(id)
                });
            if let Ok(surface) = &shown {
                // A card with a menu of its own offers "Ask about this…" in it, as a
                // right-click on any other card in the note opens the agent window.
                self.ui.set_follow_up(surface, true);
            }
            if let Some(base) = shown.as_ref().ok().and_then(|s| self.ui.snapshot(s)) {
                self.kept_base.insert(pill.clone(), base);
            }
            self.kept.insert(pill, shown);
            changed = true;
        }

        let undone: Vec<String> = self
            .inserted
            .iter()
            .filter(|(surface, i)| {
                !pills.contains(i.pill.as_str())
                    && pills.contains(i.ask.as_str())
                    && self.ui.surfaces.get(surface.as_str()).is_none()
            })
            .map(|(surface, _)| surface.clone())
            .collect();
        for surface in undone {
            let Some(i) = self.inserted.get(&surface) else {
                continue;
            };
            match parse_text(&i.snapshot.to_string(), &Limits::V1)
                .and_then(|p| self.ui.apply(&i.owner, &p))
            {
                Ok(_) => {
                    self.places.insert(surface, i.ask.clone());
                    changed = true;
                }
                Err(e) => eprintln!("mindmirror: a card couldn't go back to the preview: {e}"),
            }
        }
        changed
    }

    /// Answer `ask` was discarded: undo of an earlier insert from it no longer brings a card
    /// back to its preview, and the copies kept for that are dropped.
    pub fn forget_inserted(&mut self, ask: &str) {
        self.inserted.retain(|_, i| i.ask != ask);
    }
}

/// The one surface a kept block's `createSurface` makes. A kept block holds exactly one card,
/// as mindmirror writes it, so the pill can draw it and remove it again.
fn created_surface(p: &Payload) -> Result<String, String> {
    let mut ids = p.messages.iter().filter_map(|m| match m {
        Message::CreateSurface(c) => Some(c.surface_id.clone()),
        _ => None,
    });
    match (ids.next(), ids.next()) {
        (Some(id), None) => Ok(id),
        (None, _) => Err("The block doesn't create a card.".to_owned()),
        (Some(_), Some(_)) => {
            Err("A kept block holds one card, and this one makes more.".to_owned())
        }
    }
}

/// The note's version as `note_read` gives it: changes whenever its Markdown does.
pub fn version(markdown: &str) -> String {
    // FNV-1a: enough to tell two texts apart, not a security measure.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in markdown.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Answers one tool call against the notes and answers. `path_of` gives a note's file, for the
/// permission rules a proposed edit is checked against. True when anything the window shows
/// changed.
pub fn handle(
    call: Incoming,
    notes: &mut Notes,
    asks: &mut Asks,
    path_of: &dyn Fn(&mm_store::NoteId) -> Option<PathBuf>,
) -> bool {
    let session = call.session.clone();
    let tool = |m: &str| Err(AppError::Tool(m.to_owned()));
    if session.note_id.is_empty() {
        call.reply(tool(
            "This conversation has no note yet: it gets one when the user asks from a note.",
        ));
        return false;
    }
    let Some(note) = notes.iter_mut().find(|n| n.id.key() == session.note_id) else {
        call.reply(tool(
            "The note this conversation was for isn't open in mindmirror any more.",
        ));
        return false;
    };
    let result = match &call.request {
        AppRequest::UiShow(payload) | AppRequest::UiRemove(payload) => {
            let showing = matches!(call.request, AppRequest::UiShow(_));
            let ask = thread_of(&session.agent).and_then(|t| asks.current_ask(t));
            let anchored = ask
                .as_deref()
                .is_some_and(|a| note.editor.doc.pills().any(|(_, id)| id == a));
            if showing && !anchored {
                tool(
                    "The user discarded the answer this conversation belongs to, so mindmirror has nowhere to show a card. Answer in text instead.",
                )
            } else {
                // A removal with no answer left still reaches the agent's own cards.
                let ask = ask.unwrap_or_default();
                // The card the user handed this answer to change, when this call is about one.
                match lent(asks, &note.ui, &session.agent, &ask, anchored, payload) {
                    Ok(None) => {}
                    Ok(Some(surface)) => {
                        let result = note.ui.edit(&ask, &surface, payload);
                        let changed = result.is_ok();
                        call.reply(match result {
                            Ok(changes) => {
                                asks.mark_edited(&ask, &surface);
                                asks.log_ui(&ask, false, changes_json(&changes));
                                Ok(AppReply::Ui(changes))
                            }
                            Err(e) => Err(AppError::Ui(e)),
                        });
                        return changed;
                    }
                    Err(why) => {
                        call.reply(tool(&why));
                        return false;
                    }
                }
                if showing && asks.text_only(&ask) {
                    call.reply(tool(crate::answer_style::REFUSED));
                    return false;
                }
                // Cards that name their agent use the name the user gave it in settings, never
                // the name the agent reports for itself.
                if let Some(name) = asks.settings_name_given(&ask) {
                    note.ui.ui.name_agent(&session.agent, name);
                }
                match note.ui.show(&session.agent, &ask, payload) {
                    Ok(changes) => {
                        if note.ui.places.values().any(|p| *p == ask) {
                            asks.mark_ui(&ask);
                        }
                        asks.log_ui(&ask, !showing, changes_json(&changes));
                        crate::board::shown(&mut note.ui, &mut note.editor, &asks.agent, &changes);
                        Ok(AppReply::Ui(changes))
                    }
                    Err(e) => Err(AppError::Ui(e)),
                }
            }
        }
        AppRequest::NoteRead => {
            let markdown = note.editor.to_markdown();
            Ok(AppReply::Note(NoteSnapshot {
                note_id: session.note_id.clone(),
                title: note.title(),
                version: version(&markdown),
                markdown,
            }))
        }
        AppRequest::ProposeEdit(edit) => {
            let ask = thread_of(&session.agent).and_then(|t| asks.current_ask(t));
            let anchored = ask
                .as_deref()
                .is_some_and(|a| note.editor.doc.pills().any(|(_, id)| id == a));
            match ask {
                Some(ask) if anchored => {
                    match crate::proposal::check(&note.editor, edit, asks.held_edits(&ask), &ask) {
                        Ok(rewrites) => {
                            let path = note.file.as_ref().and_then(path_of);
                            let id = asks.propose(
                                &ask,
                                note.id.key(),
                                &note.title(),
                                path,
                                edit.clone(),
                                rewrites,
                            );
                            Ok(AppReply::Proposed {
                                proposal_id: id.to_string(),
                            })
                        }
                        Err(why) => tool(&why),
                    }
                }
                _ => tool(
                    "The user discarded the answer this conversation belongs to, so mindmirror has nowhere to ask about an edit. Put the change in your answer instead.",
                ),
            }
        }
    };
    let changed = matches!(
        (&call.request, &result),
        (
            AppRequest::UiShow(_) | AppRequest::UiRemove(_) | AppRequest::ProposeEdit(_),
            Ok(_)
        )
    );
    call.reply(result);
    changed
}

/// The card the user handed answer `ask` to change that `payload` is about, or `None` for a call
/// about the agent's own cards. Refused, saying what to do instead: a call that would make
/// another card when the user asked to change one, or that mixes that card with others.
fn lent(
    asks: &Asks,
    ui: &NoteUi,
    agent: &AgentId,
    ask: &str,
    anchored: bool,
    payload: &Payload,
) -> Result<Option<String>, String> {
    if !anchored {
        return Ok(None);
    }
    let about = |id: &str| payload.messages.iter().any(|m| m.surface_id() == id);
    let only_about = |id: &str| payload.messages.iter().all(|m| m.surface_id() == id);
    let only = asks.only_card(ask);
    let Some(card) = asks
        .cards_to_change(ask)
        .find(|c| about(c) && ui.can_edit(agent, c))
        .or(only)
    else {
        return Ok(None);
    };
    if ui.ui.surfaces.get(card).is_some() && !ui.can_edit(agent, card) {
        return Err(
            "The surfaceId the user asked about is now a card in another agent's answer, which only that agent can change. Say so in a few words."
                .to_owned(),
        );
    }
    if only_about(card) {
        return Ok(Some(card.to_owned()));
    }
    Err(if only == Some(card) {
        "The user asked you to change the card they sent you where it is, not to make another one. Send its changes to its surfaceId: updateComponents or updateDataModel, or createSurface with that surfaceId to replace it whole."
            .to_owned()
    } else {
        "One of these surfaces is a card already in the user's note. Send its changes in a call of their own."
            .to_owned()
    })
}

/// What a `ui_show` or `ui_remove` changed, for the note's history: which cards and which of
/// their parts, never the values in them (a card can hold what the user typed).
pub fn changes_json(changes: &[Change]) -> Value {
    Value::Array(
        changes
            .iter()
            .map(|c| match c {
                Change::Created { surface_id } => json!({"created": surface_id}),
                Change::ComponentsUpdated { surface_id, ids } => {
                    json!({"updated": surface_id, "components": ids})
                }
                Change::DataModelUpdated { surface_id, path } => {
                    json!({"data": surface_id, "path": path})
                }
                Change::Deleted { surface_id } => json!({"deleted": surface_id}),
                Change::Ignored { surface_id } => json!({"ignored": surface_id}),
            })
            .collect(),
    )
}

/// JSON text with the line ends that JSON leaves as they are (U+0085, U+2028, U+2029) escaped, so
/// nothing in a card can look like the end of the block it is sent in.
fn escape_line_ends(json: String) -> String {
    json.replace('\u{85}', "\\u0085")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// The turn a Button's event sends to the agent: the user's words when the card gave any, and
/// the A2UI `userAction` with its context and, when the card asked for it, its data.
pub fn action_prompt(ev: &UiEvent) -> Option<Vec<PromptBlock>> {
    let UiEvent::Action {
        surface_id,
        component_id,
        name,
        user_message,
        context,
        data_model,
        ..
    } = ev
    else {
        return None;
    };
    let mut action = json!({
        "name": name,
        "surfaceId": surface_id,
        "sourceComponentId": component_id,
        "timestamp": timestamp(),
        "context": context,
    });
    if let (Some(model), Some(obj)) = (data_model, action.as_object_mut()) {
        obj.insert("dataModel".into(), model.clone());
    }
    let event = json!({"version": "1.0", "userAction": action});
    let said = user_message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        // A fixed phrase: the surface id isn't the user's words. It's in the event below.
        .unwrap_or_else(|| "I pressed a button on your card.".to_owned());
    let pretty = escape_line_ends(
        serde_json::to_string_pretty(&event).unwrap_or_else(|_| event.to_string()),
    );
    Some(vec![PromptBlock::Text(format!(
        "{said}\n\nThe card sent this A2UI event:\n\n```json\n{pretty}\n```\n\nUpdate the card with ui_show if it should change, and answer in a line or two."
    ))])
}

/// Now, in RFC 3339 UTC.
pub(crate) fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (h, m, s) = (rem / 3600, rem % 3600 / 60, rem % 60);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_name_their_thread() {
        assert_eq!(thread_of(&agent_of(7)), Some(7));
        assert_eq!(thread_of(&AgentId::new(KEPT)), None);
        assert_eq!(thread_of(&AgentId::new("thread:x")), None);
    }

    #[test]
    fn claude_code_is_told_mindmirrors_tools_are_allowed() {
        let meta = Value::Object(session_meta());
        let tools = &meta["claudeCode"]["options"]["allowedTools"];
        assert_eq!(tools[0], "mcp__mindmirror__ui_show");
        assert_eq!(tools.as_array().map(Vec::len), Some(4));
    }

    #[test]
    fn versions_follow_the_text() {
        assert_eq!(version("a"), version("a"));
        assert_ne!(version("a"), version("b"));
        assert_eq!(version("").len(), 16);
    }

    #[test]
    fn a_press_becomes_a_turn_with_the_event() {
        let ev = UiEvent::Action {
            surface_id: "packing".into(),
            agent: agent_of(1),
            component_id: "go".into(),
            name: "done".into(),
            user_message: Some("Packed".into()),
            context: [("socks".to_string(), json!(true))].into_iter().collect(),
            data_model: Some(json!({"socks": true})),
        };
        let p = action_prompt(&ev).unwrap();
        let PromptBlock::Text(t) = &p[0] else {
            panic!("text")
        };
        assert!(t.starts_with("Packed\n"), "{t}");
        assert!(t.contains("\"userAction\""), "{t}");
        assert!(t.contains("\"sourceComponentId\": \"go\""), "{t}");
        assert!(t.contains("\"dataModel\""), "{t}");
        let open = UiEvent::OpenUrl {
            surface_id: "s".into(),
            component_id: "c".into(),
            url: "https://a.example".into(),
        };
        assert!(
            action_prompt(&open).is_none(),
            "links never reach the agent"
        );
    }

    #[test]
    fn timestamps_are_rfc3339() {
        let t = timestamp();
        assert_eq!(t.len(), 20, "{t}");
        assert!(t.ends_with('Z') && t.as_bytes()[10] == b'T', "{t}");
    }
}
