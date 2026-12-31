//! The `mention*` scenes: the @mention picker under the caret, and an ask that mentions an agent
//! and a note. The slash commands' menu and the agent window picking an agent opens start from
//! the same note.

use mm_acp::StopReason;

use super::asks::text;
use crate::State;
use crate::ask::{Asks, FromAgent, NullLink};
use crate::notes::Notes;

/// The trip note open with `line` (Markdown) under it and the caret at its end, beside a few
/// other notes, with three agents to pick from: the @mention scenes.
pub(super) fn mention_picker(s: &mut State, line: &str) {
    use crate::mention::{Roster, RosterAgent};
    s.sidebar = false;
    let note = format!("# Weekend in Lisbon\nFlights from Vienna on Friday evening.\n{line}");
    let mut texts = vec![note.as_str()];
    texts.extend(crate::MORE_NOTES);
    s.notes = Notes::from_markdown(&texts);
    let agent = |id: &str, name: &str| RosterAgent::new(id, name);
    s.roster = Roster {
        agents: vec![
            agent("claude-code", "Claude Code"),
            agent("gemini", "Gemini CLI"),
            agent("codex", "Codex"),
        ],
        default: "claude-code".into(),
    };
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    s.asks.set_roster(&s.roster);
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.focused = true;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
}
/// A line that mentions Gemini CLI and the Groceries note, asked and answered by that agent.
pub(super) fn ask(s: &mut State) {
    mention_picker(
        s,
        "[@Gemini CLI](mindmirror:agent/gemini) what's still open on \
         [@Groceries](mindmirror:note/note-1)?",
    );
    s.asks.named = Some(Box::new(|_, _| Box::new(NullLink)));
    let found = crate::mentioned(s, s.notes.open().editor.doc.focus);
    let from = crate::ask::AskFrom {
        lookup: &found,
        ..Default::default()
    };
    s.asks.ask_from(&mut s.notes.open_mut().editor, from);
    let id = "answer:1";
    text(
        s,
        id,
        "Oat milk and coffee beans are still open; the lemons are done.",
    );
    s.asks.receive(FromAgent::Done {
        ask: id.into(),
        stop: StopReason::EndTurn,
    });
}

/// The trip note with four questions, each to another agent. Claude Code, the default, Codex and
/// Gemini CLI, which the user added, have answered, and an agent nobody else has is writing.
pub(super) fn four_agents(s: &mut State) {
    use crate::mention::{Roster, RosterAgent};
    s.sidebar = false;
    s.notes = Notes::from_markdown(&["# Weekend in Lisbon\n\
Flights from Vienna on Friday evening, back on Monday.\n\
What should I pack for three days there in March?\n\
[@Codex](mindmirror:agent/codex) what will a tram pass cost me?\n\
[@Gemini CLI](mindmirror:agent/gemini-cli) is the castle open on Sunday?\n\
[@Trip Scout](mindmirror:agent/trip-scout) where can we eat outside on Saturday?"]);
    let agent = |id: &str, name: &str| RosterAgent::new(id, name);
    s.roster = Roster {
        agents: vec![
            agent("claude-code", "Claude Code"),
            agent("codex", "Codex"),
            agent("gemini-cli", "Gemini CLI"),
            agent("trip-scout", "Trip Scout").emoji("🧭"),
        ],
        default: "claude-code".into(),
    };
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    s.asks.set_roster(&s.roster);
    s.asks.named = Some(Box::new(|_, _| Box::new(NullLink)));
    let answers = [
        (
            "What should",
            "Layers, a light rain jacket and shoes with grip for the hills.",
            true,
        ),
        (
            "what will",
            "A day pass is €6.80, so about €20 for the three days.",
            true,
        ),
        (
            "is the castle",
            "Yes, from nine. Go early, since the line is long by eleven.",
            true,
        ),
        (
            "where can",
            "Two places by the river have tables outside",
            false,
        ),
    ];
    for (i, (line, answer, done)) in answers.into_iter().enumerate() {
        let ed = &mut s.notes.open_mut().editor;
        let at = ed.doc.text.find(line).unwrap_or_default() + line.len();
        ed.doc.set_caret(at);
        let found = crate::mentioned(s, at);
        let from = crate::ask::AskFrom {
            lookup: &found,
            ..Default::default()
        };
        s.asks.ask_from(&mut s.notes.open_mut().editor, from);
        let id = format!("answer:{}", i + 1);
        text(s, &id, answer);
        if done {
            s.asks.receive(FromAgent::Done {
                ask: id,
                stop: StopReason::EndTurn,
            });
        }
    }
}
