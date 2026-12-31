//! The whole-note board in the window: an agent's board arranging the note, moves written to
//! the note and sent to the agent, switching back to the text, Keep, and the save rules.

use std::rc::Rc;

use mm_acp::{PromptBlock, StopReason};
use rune::{Key, KeyEvent, Mods, Runtime};

use crate::agent_ui::{KEPT, agent_of};
use crate::ask::{Asks, FromAgent, ToAgent};
use crate::notes::Notes;
use crate::test_support::{Rec, Sent, app_window, has, polled_frames};
use crate::{State, board};

const NOTE: &str = "Groceries\n\n- [ ] oat milk\n- [ ] coffee beans\n- [x] lemons\n\nAs a board";

fn spec(action: bool) -> String {
    let action = if action {
        r#""action": {"event": {"name": "boardChanged", "context": {"list": "groceries"}}},"#
    } else {
        ""
    };
    format!(
        r#"{{"version": "1.0", "createSurface": {{"surfaceId": "shop",
  "metadata": {{"extensions": {{"mindmirror": {{"slot": "wholeNote"}}}}}},
  "components": [{{"id": "root", "component": "Board", {action}
    "columns": [
      {{"key": "buy", "title": "To buy", "cards": [{{"key": "m", "text": "Oat milk"}}, {{"key": "c", "text": "Coffee beans"}}]}},
      {{"key": "got", "title": "Got", "cards": [{{"key": "l", "text": "Lemons"}}]}}
    ]}}]}}}}"#
    )
}

const ARRANGED: &str = "Groceries\n\nAs a board\n\n## To buy\n- [ ] oat milk\n- [ ] coffee beans\n\n## Got\n- [x] lemons\n";

/// A note that has the board's columns already, with two cards in the wrong one.
const MIXED: &str = "Groceries\n\n## To buy\n- [ ] oat milk\n- [x] lemons\n\n## Got\n- [ ] coffee beans\n\nAs a board";

/// The agent finishes the turn a board change started.
fn turn_done(rt: &mut Runtime<State>) {
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::EndTurn,
        })
    });
    polled_frames(rt);
}

/// Presses "Add them" on the agent's suggested columns.
fn use_layout(rt: &mut Runtime<State>) {
    assert!(
        has(rt, "board/suggested"),
        "the agent's columns are offered"
    );
    rt.click("board/suggested/use-layout");
    polled_frames(rt);
    assert_eq!(md(rt), ARRANGED);
    assert!(!has(rt, "board/suggested"), "nothing left to offer");
}

/// The note, asked from its last line, the agent's answer done and its board shown.
fn boarded(md: &str, payload: &str) -> (Runtime<State>, Sent) {
    let sent: Sent = Rc::default();
    let s2 = sent.clone();
    let mut asks = Asks::new(Box::new(move |_| Box::new(Rec(s2.clone()))));
    asks.receive(FromAgent::Agent {
        name: "Claude".into(),
    });
    let mut notes = Notes::from_markdown(&[md]);
    notes.open_mut().editor.doc.focused = true;
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    let mut rt = app_window(state, (1100.0, 800.0), 2.0);
    rt.on_key = Some(crate::on_key);
    polled_frames(&mut rt);
    let payload = payload.to_owned();
    rt.update(move |s, _| {
        let note = s.notes.open_mut();
        let end = note.editor.doc.text.len();
        note.editor.doc.set_caret(end);
        s.asks.note = note.id.key();
        s.asks.ask(&mut note.editor);
        let id = "answer:1".to_string();
        let thread = s.asks.answers[&id].thread;
        let p = mm_ui::parse_text(&payload, &mm_ui::Limits::V1).unwrap();
        let agent = s.asks.agent.clone();
        let note = s.notes.open_mut();
        let changes = note.ui.show(&agent_of(thread), &id, &p).unwrap();
        board::shown(&mut note.ui, &mut note.editor, &agent, &changes);
        s.asks.mark_ui(&id);
        s.asks.receive(FromAgent::Done {
            ask: id,
            stop: StopReason::EndTurn,
        });
    });
    polled_frames(&mut rt);
    (rt, sent)
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

fn key(rt: &mut Runtime<State>, k: Key, alt: bool) {
    rt.key(KeyEvent {
        key: k,
        mods: Mods {
            alt,
            ..Mods::default()
        },
    });
    polled_frames(rt);
}

fn prompts(sent: &Sent) -> Vec<String> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Ask { prompt, .. } => match prompt.first() {
                Some(PromptBlock::Text(t)) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn an_agents_board_offers_new_columns_and_takes_the_page() {
    let (mut rt, _) = boarded(NOTE, &spec(false));
    assert_eq!(
        md(&rt),
        format!("{NOTE}\n"),
        "nothing is written until the user adds the columns"
    );
    assert!(has(&rt, "board") && has(&rt, "card-0-1"));
    assert!(!has(&rt, "answer:1/block"), "the text is out of the way");
    use_layout(&mut rt);
    assert!(
        has(&rt, "col-1"),
        "the note is the board, in plain Markdown"
    );
    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(&mut rt);
    assert_eq!(md(&rt), format!("{NOTE}\n"), "one undo step");
}

#[test]
fn a_layout_over_the_notes_own_columns_reorders_with_undo() {
    let (mut rt, _) = boarded(MIXED, &spec(false));
    assert_eq!(
        md(&rt),
        "Groceries\n\n## To buy\n- [ ] oat milk\n- [ ] coffee beans\n\n## Got\n- [x] lemons\n\nAs a board\n"
    );
    assert!(has(&rt, "board/arranged") && !has(&rt, "board/suggested"));
    rt.click("board/arranged/undo-arrange");
    polled_frames(&mut rt);
    assert_eq!(md(&rt), format!("{MIXED}\n"), "Undo gives the note back");
    assert!(!has(&rt, "board/arranged"));
    assert!(
        has(&rt, "board"),
        "the board stays, showing the note as it is now"
    );
}

#[test]
fn moving_a_card_edits_the_note_tells_the_agent_and_undoes_in_one_step() {
    let (mut rt, sent) = boarded(NOTE, &spec(true));
    use_layout(&mut rt);
    let p = prompts(&sent);
    assert!(
        p.last()
            .is_some_and(|t| t.contains("\"kind\": \"useLayout\"")),
        "the agent hears its columns were added: {p:?}"
    );
    let before = p.len();
    turn_done(&mut rt);
    rt.update(|_, tx| tx.focus("card-0-1", true));
    polled_frames(&mut rt);
    key(&mut rt, Key::Right, true);
    assert_eq!(
        md(&rt),
        "Groceries\n\nAs a board\n\n## To buy\n- [ ] oat milk\n\n## Got\n- [x] lemons\n- [ ] coffee beans\n"
    );
    let p = prompts(&sent);
    assert_eq!(p.len(), before + 1, "one turn for one move");
    let t = &p[p.len() - 1];
    assert!(
        t.starts_with("I moved \u{201c}coffee beans\u{201d} from To buy to Got"),
        "{t}"
    );
    assert!(t.contains("\"name\": \"boardChanged\""), "{t}");
    assert!(t.contains("\"kind\": \"moveCard\""), "{t}");
    assert!(
        t.contains("\"list\": \"groceries\""),
        "the action's context: {t}"
    );

    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(&mut rt);
    assert_eq!(md(&rt), ARRANGED);
}

#[test]
fn without_an_action_changes_stay_in_the_note() {
    let (mut rt, sent) = boarded(NOTE, &spec(false));
    let before = prompts(&sent).len();
    rt.click("card-0-0/check");
    polled_frames(&mut rt);
    assert!(md(&rt).contains("- [x] oat milk"), "{}", md(&rt));
    assert_eq!(prompts(&sent).len(), before, "no turn for the agent");
}

#[test]
fn esc_and_the_switch_go_back_to_the_text() {
    let (mut rt, _) = boarded(NOTE, &spec(false));
    assert!(has(&rt, "view/show-board"));
    key(&mut rt, Key::Escape, false);
    assert!(!has(&rt, "board") && has(&rt, "answer:1/block"));
    assert!(
        has(&rt, "view/show-text"),
        "the switch stays while the note has a board"
    );
    rt.click("view/show-board");
    polled_frames(&mut rt);
    assert!(has(&rt, "board"));
    rt.click("view/show-text");
    polled_frames(&mut rt);
    assert!(!has(&rt, "board"));
}

#[test]
fn discard_takes_the_board_away() {
    let (mut rt, _) = boarded(NOTE, &spec(false));
    use_layout(&mut rt);
    rt.click("view/show-text");
    polled_frames(&mut rt);
    rt.click("answer:1/discard");
    polled_frames(&mut rt);
    assert!(!has(&rt, "view"), "no board, no switch");
    assert_eq!(
        md(&rt),
        ARRANGED,
        "the arrangement is a note edit; ⌘Z takes it back"
    );
}

#[test]
fn keep_stores_the_board_and_it_comes_back_showing_the_note() {
    let (mut rt, sent) = boarded(NOTE, &spec(true));
    use_layout(&mut rt);
    turn_done(&mut rt);
    rt.click("view/show-text");
    polled_frames(&mut rt);
    rt.click("answer:1/keep");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(saved.contains("```a2ui\n"), "{saved}");
    assert!(saved.contains("\"component\": \"Board\""), "{saved}");
    assert!(
        !saved.contains("\"columns\"") && !saved.contains("boardChanged"),
        "a kept board has no layout to apply and no agent to tell: {saved}"
    );
    assert!(saved.contains("## To buy\n- [ ] oat milk"), "{saved}");

    // The note opened again: the board loads owned by the note.
    let mut notes = Notes::from_markdown(&[&saved]);
    let note = notes.open_mut();
    note.ui.sync(&note.editor);
    let live = board::live(&note.ui).expect("a kept board");
    assert_eq!(live.owner.0, KEPT);
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        ..State::default()
    };
    let mut rt2 = app_window(state, (1100.0, 800.0), 2.0);
    polled_frames(&mut rt2);
    assert!(
        has(&rt2, "view/show-text") && !has(&rt2, "board"),
        "it opens on the text: {:?}",
        rt2.state.notes.open().ui.kept(
            rt2.state
                .notes
                .open()
                .editor
                .doc
                .pills()
                .find(|(_, id)| crate::editor::markdown::ui_body(id).is_some())
                .map(|(_, id)| id)
                .unwrap_or_default()
        )
    );
    rt2.click("view/show-board");
    polled_frames(&mut rt2);
    assert!(has(&rt2, "card-1-0"));
    rt2.update(|_, tx| tx.focus("card-1-0", true));
    polled_frames(&mut rt2);
    key(&mut rt2, Key::Left, true);
    assert!(
        rt2.state
            .notes
            .open()
            .editor
            .to_markdown()
            .contains("- [ ] coffee beans\n- [x] lemons\n"),
        "a kept board still edits its note"
    );
    let _ = sent;
}

#[test]
fn a_board_the_note_already_matches_is_no_edit() {
    let (rt, _) = boarded(ARRANGED.trim_end(), &spec(false));
    assert!(has(&rt, "board") && !has(&rt, "board/arranged"));
    assert_eq!(md(&rt), ARRANGED, "no line changed, so nothing new to save");
}

#[test]
fn the_agent_windows_key_asks_about_the_board_that_shows() {
    let (mut rt, _) = boarded(NOTE, &spec(false));
    let mods = rune::Mods {
        shift: true,
        ..crate::test_support::cmd()
    };
    crate::test_support::key(&mut rt, Key::Enter, mods, 10);
    let w = rt.state.agent_window.as_ref().expect("the window opens");
    assert!(
        matches!(&w.target, crate::agent_window::Target::Card(_)),
        "{:?}",
        w.target
    );
    assert!(has(&rt, "agent-window"), "over the board");
}
