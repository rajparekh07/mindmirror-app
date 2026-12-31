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
    show_whole(
        s,
        "Here's the trip as a board. Drag cards as things move along.",
        BOARD,
    );
    let note = s.notes.open_mut();
    if add {
        crate::board::edit(&mut note.ui, &mut note.editor, &mm_ui::BoardEdit::UseLayout);
    }
    note.ui.whole.showing = showing;
}

/// Asks from the end of the open note, and answers with `answer` and the whole-note view in
/// `payload`.
fn show_whole(s: &mut State, answer: &str, payload: &str) {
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
        chunk: answer.into(),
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
    match mm_ui::parse_text(payload, &mm_ui::Limits::V1) {
        Ok(p) => match note.ui.show(&owner, &id, &p) {
            Ok(changes) => {
                crate::board::shown(&mut note.ui, &mut note.editor, &agent, &changes);
            }
            Err(e) => eprintln!("scene board: {e}"),
        },
        Err(e) => eprintln!("scene board: {e}"),
    }
    s.asks.mark_ui(&id);
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
}

/// The photos note laid out as a page, as an agent would send it with `ui_show`.
const PHOTOS: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "photo-page",
  "metadata": {"extensions": {"mindmirror": {"slot": "wholeNote"}}},
  "components": [
    {"id": "root", "component": "Column", "children": ["title", "photo", "words", "when", "print"]},
    {"id": "title", "component": "Text", "text": "Lisbon, the first evening"},
    {"id": "photo", "component": "Image", "url": "Lisbon photos.assets/Sea view.png",
     "variant": "header"},
    {"id": "words", "component": "Text", "text": "The view from the hotel, an hour before the ferry came in."},
    {"id": "when", "component": "Text", "text": "Friday, 7:40 PM", "variant": "caption"},
    {"id": "print", "component": "CheckBox", "label": "Print this one for the wall", "value": true}
  ]}}"#;

/// The media note (its picture in the notes folder) shown as a page an agent laid out, at `zoom`.
pub fn photos(s: &mut State, dark: bool, zoom: f32) {
    s.dark = Some(dark);
    super::media::load(s);
    s.open_disk();
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_caret(doc.text.len());
    doc.insert("\nShow the evening as a page");
    show_whole(s, "Here's the evening as a page.", PHOTOS);
    s.notes.open_mut().ui.whole.showing = true;
    super::zoom_to(s, zoom);
}

/// The board zoomed in: its text and its columns grow.
pub fn zoomed(s: &mut State, dark: bool) {
    boarded(s, dark, true, true);
    super::zoom_to(s, 1.5);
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
