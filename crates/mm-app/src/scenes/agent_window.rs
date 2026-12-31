//! The `agent-window*` scenes: the agent window a right-click opens on a line and on an answer,
//! the one over a busy note, the one picking an agent with @ opens under the caret, and the one a
//! slash command opens for its words.

use super::asks::{NOTE, answered};
use super::commands::commands_menu;
use super::mentions::mention_picker;
use crate::State;
use crate::notes::Notes;

/// The agent window open on the trip note: on its question line (right-clicked, "Ask Claude
/// Code…" picked) or, with `follow_up`, on the answer block, a request half typed.
pub(super) fn agent_window(s: &mut State, dark: bool, follow_up: bool) {
    use crate::agent_window::{AgentWindow, Target};
    crate::in_memory(s);
    let (at, target) = if follow_up {
        let id = answered(s);
        ((300.0, 236.0), Target::Answer(id))
    } else {
        s.sidebar = false;
        s.notes = Notes::from_markdown(&[NOTE]);
        let line = NOTE.rfind('\n').map_or(0, |i| i + 1);
        ((300.0, 136.0), Target::Line(line))
    };
    s.dark = Some(dark);
    s.agent_window = Some(AgentWindow {
        at,
        line_h: 0.0,
        target,
        note: s.notes.open_id(),
        command: None,
    });
    s.agent_text = rune::TextEdit::new(if follow_up {
        "Make it a checklist"
    } else {
        "Keep it to a carry-on"
    });
    s.agent_text.focused = true;
    let end = s.agent_text.text.len();
    s.agent_text.set_caret(end);
}

/// A note with a code block and a list under its question, and the agent window open on the
/// question line, over them.
pub(super) fn agent_window_busy(s: &mut State, dark: bool) {
    use crate::agent_window::{AgentWindow, Target};
    crate::in_memory(s);
    s.sidebar = false;
    s.notes = Notes::from_markdown(&[BUSY]);
    let line = BUSY.find("What should").unwrap_or(0);
    s.dark = Some(dark);
    s.agent_window = Some(AgentWindow {
        at: (300.0, 112.0),
        line_h: 0.0,
        target: Target::Line(line),
        note: s.notes.open_id(),
        command: None,
    });
    s.agent_text = rune::TextEdit::new("Keep it to a carry-on");
    s.agent_text.focused = true;
    let end = s.agent_text.text.len();
    s.agent_text.set_caret(end);
}

const BUSY: &str = "# Weekend in Lisbon\n\
What should I pack for three days there in March?\n\
```\n\
pack --bag carry-on --days 3 --city lisbon --weather march\n\
book tram-28 --date 2027-03-12 --time 09:30 --people 2\n\
```\n\
- A light rain jacket and a small umbrella\n\
- Shoes with grip for the hills and the stone pavements\n\
- A warm layer for the evenings by the river\n\
\n\
Before we go: book the tram tickets and the Belém tour, and check the ferry times.";

/// The agent window that picking `@Codex` in the @mention picker opens, just under the caret,
/// a request half typed. The typed `@cod` is gone, so the line reads as before the `@`.
pub(super) fn agent_window_mention(s: &mut State, dark: bool) {
    use crate::agent_window::{AgentWindow, Target};
    crate::in_memory(s);
    mention_picker(s, "Compare flights with ");
    s.dark = Some(dark);
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.focused = false;
    let at = ed.doc.text.len();
    s.agent_window = Some(AgentWindow {
        at: AT_CARET,
        line_h: CARET_H,
        target: Target::Mention(at, "codex".into()),
        note: s.notes.open_id(),
        command: None,
    });
    s.agent_text = rune::TextEdit::new("Which one is cheapest on Friday?");
    s.agent_text.focused = true;
    let end = s.agent_text.text.len();
    s.agent_text.set_caret(end);
}

/// The top of the caret line after `with ` in [`agent_window_mention`]'s note, and its height:
/// the window opens under it.
const AT_CARET: (f32, f32) = (345.0, 116.0);
const CARET_H: f32 = 22.0;

/// The agent window `/canvas` opens on an empty line of the trip note.
pub(super) fn command_window(s: &mut State, dark: bool) {
    use crate::agent_window::{AgentWindow, Target};
    commands_menu(s, "And one more thing", dark);
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.insert("\n");
    ed.doc.focused = false;
    let at = ed.doc.text.len();
    let canvas = s.commands().into_iter().find(|c| c.name == "canvas");
    s.agent_window = Some(AgentWindow {
        at: (160.0, 138.0),
        line_h: CARET_H,
        target: Target::Mention(at, "claude-code".into()),
        note: s.notes.open_id(),
        command: canvas.map(|c| (c, at)),
    });
    s.agent_text = rune::TextEdit::new("");
    s.agent_text.focused = true;
}
