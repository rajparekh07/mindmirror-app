//! The `ask-*` and `history*` scenes: the trip note and its question, an answer block in each of
//! its states, a permission card, and the History view of a note with three asks. No agent runs:
//! the scenes feed the answer in as the agent would. The other scenes that need an answered
//! question start from [`asked`] too.

use mm_acp::StopReason;
use mm_settings::presets::CODEX_ID;
use mm_store::HistoryEvent;
use serde_json::json;

use crate::State;
use crate::answer_style::AnswerStyle;
use crate::ask::{Access, AskError, Asks, Choice, FromAgent, Grant, NullLink, PermissionAsk};
use crate::history::view::HistoryView;
use crate::history::{kind, now_ms};
use crate::mention::{Roster, RosterAgent};
use crate::notes::Notes;

pub(super) const NOTE: &str = "# Weekend in Lisbon\n\
Flights from Vienna on Friday evening, back on Monday.\n\
What should I pack for three days there in March?";

pub(super) const ANSWER: &str = "March in Lisbon is mild but changeable, so plan on layers and one wet day.\n\n\
- A light rain jacket and a small umbrella\n\
- Shoes with grip for the hills and the stone pavements\n\
- A warm layer for the evenings by the river\n\n\
Everything fits in a cabin bag.";

pub(super) const FOLLOW_UP: &str =
    "- [ ] Rain jacket\n- [ ] Umbrella\n- [ ] Shoes with grip\n- [ ] Warm layer";

/// The trip note with the caret at the end of its question, and asks that reach no agent.
pub(super) fn ask_here(s: &mut State) -> String {
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.focused = true;
    let before: Vec<String> = s.asks.answers.keys().cloned().collect();
    s.asks.ask(ed);
    s.asks
        .answers
        .keys()
        .find(|k| !before.contains(k))
        .cloned()
        .unwrap_or_default()
}

/// Codex is the one agent in settings, before anything is asked.
pub(super) fn only_codex(s: &mut State) {
    s.roster = Roster {
        agents: vec![RosterAgent::new(CODEX_ID, "Codex")],
        default: CODEX_ID.into(),
    };
    s.asks.set_roster(&s.roster);
}

/// The trip note with its question, and asks that reach no agent.
fn trip(s: &mut State) {
    s.dark = Some(false);
    s.sidebar = false;
    s.notes = Notes::from_markdown(&[NOTE]);
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
}

/// The trip note, its question ready to ask and answers in `style`.
pub(super) fn styled(s: &mut State, style: AnswerStyle) {
    trip(s);
    only_codex(s);
    s.notes.open_mut().editor.doc.focused = true;
    s.set_answer_style(style);
}

pub(super) fn asked(s: &mut State) -> String {
    trip(s);
    s.asks.receive(FromAgent::Agent {
        name: "Claude Code".into(),
    });
    ask_here(s)
}

pub(super) fn text(s: &mut State, id: &str, chunk: &str) {
    s.asks.receive(FromAgent::Text {
        ask: id.to_owned(),
        chunk: chunk.to_owned(),
    });
}

pub(super) fn answered(s: &mut State) -> String {
    answered_with(s, ANSWER)
}

/// An answer that holds a table, as agents write them.
pub(super) const TABLE_ANSWER: &str = "Here's a packing budget for the three days.\n\n\
| Item | Where | Cost |\n\
|---|---|---:|\n\
| Rain jacket | Already have | 0 |\n\
| Tram day pass | Carris | 6.80 |\n\
| Pastéis de nata | Manteigaria | 4.20 |\n\n\
About €11 all in.";

/// The trip note answered with `answer`, finished.
pub(super) fn answered_with(s: &mut State, answer: &str) -> String {
    let id = asked(s);
    text(s, &id, answer);
    s.asks.receive(FromAgent::Done {
        ask: id.clone(),
        stop: StopReason::EndTurn,
    });
    id
}

/// An answer from Codex that failed because it needs sign-in, with its two sign-in buttons.
pub(super) fn needs_sign_in(s: &mut State) -> String {
    crate::in_memory(s);
    trip(s);
    only_codex(s);
    let id = ask_here(s);
    s.asks.receive(FromAgent::Failed {
        ask: id.clone(),
        error: AskError::SignIn(crate::ask::SignIn {
            why: "Authentication required".into(),
            hint: mm_settings::preset(CODEX_ID)
                .map(|p| crate::desktop::words(p.sign_in).into_owned()),
            methods: vec![
                crate::ask::SignInOption {
                    id: "chatgpt".into(),
                    name: "Login with ChatGPT".into(),
                },
                crate::ask::SignInOption {
                    id: "codex-api-key".into(),
                    name: "Use CODEX_API_KEY".into(),
                },
            ],
        }),
    });
    id
}

/// The trip question asked, a first line of answer, and the agent asking for permission: with
/// Supervised access, since Full access (the default) would let it go ahead without a card.
pub(super) fn permission(s: &mut State, card: PermissionAsk) -> String {
    let id = asked(s);
    s.asks.default_access = Access::Supervised;
    text(
        s,
        &id,
        "I'll write the packing list into a note of its own.",
    );
    let edit = card.kind.as_deref() == Some("edit");
    let pid = card.id;
    s.asks.receive(FromAgent::Permission {
        ask: id.clone(),
        request: card,
    });
    // The scene has no notes folder on disk; offer Always as a file inside it would.
    if edit && let Some(a) = s.asks.answers.get_mut(&id) {
        a.always
            .insert(pid, Grant::EditIn("/Users/me/mindmirror".into()));
    }
    id
}

pub(super) fn edit_card() -> PermissionAsk {
    PermissionAsk {
        id: 1,
        title: "Write Lisbon packing.md".into(),
        kind: Some("edit".into()),
        paths: vec!["~/mindmirror/Lisbon packing.md".into()],
        command: None,
        can_allow: true,
        input: None,
        once: true,
        grants: false,
    }
}

pub(super) fn command_card() -> PermissionAsk {
    PermissionAsk {
        id: 1,
        title: "Find last year's trip notes".into(),
        kind: Some("execute".into()),
        paths: vec![],
        command: Some("grep -ril \"lisbon\" ~/mindmirror --include='*.md'".into()),
        can_allow: true,
        input: None,
        once: true,
        grants: false,
    }
}

/// The trip note with three earlier asks in its history, and the History view open.
pub(super) fn with_history(s: &mut State) {
    s.sidebar = false;
    s.notes = Notes::from_markdown(&[NOTE]);
    let now = now_ms();
    let min = 60_000;
    let ev = |ago: u64, k: &str, data: serde_json::Value| HistoryEvent {
        at_ms: now - ago * min,
        kind: k.into(),
        data,
    };
    let (a, b, c) = ("scene-1", "scene-2", "scene-3");
    let events = vec![
        ev(
            26,
            kind::ASK,
            json!({"ask": a, "thread": "t1", "question": "What should I pack for three days there in March?"}),
        ),
        ev(
            26,
            kind::TOOL,
            json!({"ask": a, "title": "Read Weekend in Lisbon.md"}),
        ),
        ev(25, kind::TEXT, json!({"ask": a, "text": ANSWER})),
        ev(
            25,
            kind::END,
            json!({"ask": a, "status": "done", "agent": "Claude Code"}),
        ),
        ev(24, kind::DISCARD, json!({"ask": a})),
        ev(
            20,
            kind::ASK,
            json!({"ask": b, "thread": "t1", "question": "Make it a checklist"}),
        ),
        ev(20, kind::TEXT, json!({"ask": b, "text": FOLLOW_UP})),
        ev(
            20,
            kind::END,
            json!({"ask": b, "status": "done", "agent": "Claude Code"}),
        ),
        ev(
            20,
            kind::UI,
            json!({"ask": b, "removed": false, "changes": [{"created": "packing"}]}),
        ),
        ev(
            19,
            kind::CARD_ACTION,
            json!({"ask": b, "surface": "packing", "action": "add item"}),
        ),
        ev(19, kind::KEEP, json!({"ask": b})),
        ev(
            3,
            kind::ASK,
            json!({"ask": c, "thread": "t2", "question": "Find a quiet dinner place near Alfama for Saturday",
                   "context": "Flights from Vienna on Friday evening, back on Monday."}),
        ),
        ev(
            3,
            kind::SESSION,
            json!({"ask": c, "session": "scene-session", "resumed": true, "agent": "claude-code"}),
        ),
        ev(
            3,
            kind::TOOL,
            json!({"ask": c, "title": "Web search: dinner Alfama quiet"}),
        ),
        ev(
            3,
            kind::PERMISSION,
            json!({"ask": c, "tool": "Fetch timeout.com", "answer": "denied"}),
        ),
        ev(
            2,
            kind::END,
            json!({"ask": c, "status": "failed", "agent": "Claude Code",
                   "message": "Claude Code stopped unexpectedly."}),
        ),
    ];
    let open = s.notes.open_id();
    s.history.unwritten.insert(open, events);
    s.history_view = Some(HistoryView::new(open));
    s.refresh_history_view();
}
/// The first words of the answer, still coming in.
pub(super) fn streaming(s: &mut State) {
    let id = asked(s);
    text(s, &id, &ANSWER[..120]);
}

/// The answer folded to one line.
pub(super) fn folded(s: &mut State) {
    let id = answered(s);
    s.asks.toggle_fold(&id);
}

/// The answer kept: its text in the note, the block gone.
pub(super) fn kept(s: &mut State) {
    let id = answered(s);
    s.asks.keep(&id, &mut s.notes.open_mut().editor);
}

/// The answer with a table, kept: the table in the note.
pub(super) fn table_kept(s: &mut State) {
    let id = answered_with(s, TABLE_ANSWER);
    s.asks.keep(&id, &mut s.notes.open_mut().editor);
}

/// The answer stopped by the user part of the way.
pub(super) fn stopped(s: &mut State) {
    let id = asked(s);
    text(s, &id, &ANSWER[..120]);
    s.asks.stop(&id);
}

/// An answer that failed because Claude Code needs sign-in, with the hint for it.
pub(super) fn sign_in_hint(s: &mut State) {
    let id = asked(s);
    s.asks.receive(FromAgent::Failed {
        ask: id,
        error: AskError::SignIn(crate::ask::SignIn {
            why: "Authentication required".into(),
            hint: mm_settings::preset(mm_settings::CLAUDE_CODE_ID)
                .map(|p| crate::desktop::words(p.sign_in).into_owned()),
            methods: Vec::new(),
        }),
    });
}

/// The user pressed a sign-in button and the browser is open.
pub(super) fn signing_in(s: &mut State) {
    let id = needs_sign_in(s);
    s.asks.sign_in(&id, "chatgpt");
}

/// The agent's process ended after the first words of the answer.
pub(super) fn crashed(s: &mut State) {
    let id = asked(s);
    text(s, &id, &ANSWER[..60]);
    s.asks.receive(FromAgent::Failed {
        ask: id,
        error: AskError::Crashed(Some("the agent process exited with code 1".into())),
    });
}

/// A second question asked from a line typed under the first answer, answered too.
pub(super) fn follow_up(s: &mut State) {
    answered(s);
    // A line typed under the block, asked from.
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.insert("\nMake it a checklist");
    let id = ask_here(s);
    text(s, &id, FOLLOW_UP);
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
}

/// The History view with its newest entry opened.
pub(super) fn history_expanded(s: &mut State) {
    with_history(s);
    if let Some(v) = &mut s.history_view
        && let Some(first) = v.entries.first().map(|e| e.key.clone())
    {
        v.toggle(&first);
    }
}

/// The History view of a note nothing was asked from.
pub(super) fn history_empty(s: &mut State) {
    s.sidebar = false;
    s.notes = Notes::from_markdown(&[NOTE]);
    s.history_view = Some(HistoryView::new(s.notes.open_id()));
    s.refresh_history_view();
}

/// A permission card for a command too long to show whole.
pub(super) fn permission_long(s: &mut State) {
    let mut card = command_card();
    card.command = Some(format!(
        "{} && printf '%s\\n' {}",
        "cat ~/mindmirror/*.md | grep -i lisbon",
        "\"packing\" ".repeat(60)
    ));
    permission(s, card);
}

/// The agent proposing a change to the note itself: the card shows the edit.
pub(super) fn permission_edit(s: &mut State) {
    let id = asked(s);
    // Supervised: with Full access the edit would go ahead without a card.
    s.asks.default_access = Access::Supervised;
    text(
        s,
        &id,
        "Here's the list. I can also fix the dates in your note.",
    );
    let key = s.notes.open().id.key();
    s.asks.propose(
        &id,
        key,
        "Weekend in Lisbon",
        None,
        mm_mcp::ProposedEdit {
            old_text: "Flights from Vienna on Friday evening, back on Monday.".into(),
            new_text: "Flights from Vienna on Friday 13 March at 18:40, back on Monday 16 March."
                .into(),
            version: None,
            summary: Some("Add the flight dates".into()),
        },
        true,
    );
}

/// The edit card answered with Always, and the answer finished.
pub(super) fn permission_allowed(s: &mut State) {
    let id = permission(s, edit_card());
    s.asks.permit(&id, 1, Choice::Always);
    text(
        s,
        &id,
        "\n\nI saved the list as **Lisbon packing.md** next to this note.",
    );
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
}
