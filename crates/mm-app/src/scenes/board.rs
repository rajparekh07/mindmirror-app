//! The `board*` scenes: an agent turns a trip note into a board in the whole-note view. They
//! run no agent: the answer and the agent's `ui_show` come in as the agent would send them.

use mm_acp::StopReason;

use crate::State;
use crate::ask::{Asks, FromAgent, NullLink};
use crate::notes::Notes;

/// A trip note with two headings already, and some items under the wrong one.
const NOTE: &str = concat!(
    "Lisbon trip\n\n",
    "Things to sort before Friday.\n\n",
    "## To do\n",
    "- [ ] Book the airport transfer\n",
    "- [x] Renew passport\n",
    "- Check the tile museum's hours\n",
    "- Pack the camera\n",
    "    - spare battery\n\n",
    "## Done\n",
    "- [ ] Buy a rain jacket\n\n",
    "Show this as a board",
);

/// The board the agent asks for, as it would send it with `ui_show`.
pub const BOARD: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "trip-board",
  "metadata": {"extensions": {"mindmirror": {"slot": "wholeNote"}}},
  "components": [{"id": "root", "component": "Board",
    "action": {"event": {"name": "boardChanged"}},
    "columns": [
      {"key": "todo", "title": "To do", "cards": [
        {"key": "transfer", "text": "Book the airport transfer"},
        {"key": "jacket", "text": "Buy a rain jacket"},
        {"key": "camera", "text": "Pack the camera"}]},
      {"key": "doing", "title": "Doing", "cards": [
        {"key": "museum", "text": "Check the tile museum's hours"}]},
      {"key": "done", "title": "Done", "cards": [
        {"key": "passport", "text": "Renew passport"}]}
    ]}]}}"#;

/// The trip note after the agent showed its board, with `dark` and the board on screen or not.
/// The agent's layout moves the note's own items; its Doing column waits for the user to add it,
/// which `add` does.
pub fn boarded(s: &mut State, dark: bool, showing: bool, add: bool) {
    crate::in_memory(s);
    s.dark = Some(dark);
    s.notes = Notes::from_markdown(&[NOTE]);
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    s.asks.receive(FromAgent::Agent {
        name: "Claude Code".into(),
    });
    let before: Vec<String> = s.asks.answers.keys().cloned().collect();
    s.asks.ask(ed);
    let Some(id) = s.asks.answers.keys().find(|k| !before.contains(k)).cloned() else {
        return;
    };
    s.asks.receive(FromAgent::Text {
        ask: id.clone(),
        chunk: "Here's the trip as a board. Drag cards as things move along.".into(),
    });
    let thread = s
        .asks
        .answers
        .get(&id)
        .map(|a| a.thread)
        .unwrap_or_default();
    let owner = crate::agent_ui::agent_of(thread);
    let agent = s.asks.agent.clone();
    let note = s.notes.open_mut();
    match mm_ui::parse_text(BOARD, &mm_ui::Limits::V1) {
        Ok(p) => match note.ui.show(&owner, &id, &p) {
            Ok(changes) => {
                crate::board::shown(&mut note.ui, &mut note.editor, &agent, &changes);
            }
            Err(e) => eprintln!("scene board: {e}"),
        },
        Err(e) => eprintln!("scene board: {e}"),
    }
    if add {
        crate::board::edit(&mut note.ui, &mut note.editor, &mm_ui::BoardEdit::UseLayout);
    }
    note.ui.whole.showing = showing;
    s.asks.mark_ui(&id);
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
}

/// The board with a card being added to its second column.
pub fn adding(s: &mut State, dark: bool) {
    boarded(s, dark, true, true);
    let ui = &mut s.notes.open_mut().ui.ui;
    let mut edit = rune::TextEdit::new("Buy a tram pass");
    edit.focused = true;
    let end = edit.text.len();
    edit.set_caret(end);
    ui.board.editing = Some((mm_ui::render::BoardSpot::NewCard(1, "Doing".into()), edit));
    ui.board.drop = Some((2, 0));
}
