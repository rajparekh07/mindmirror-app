//! The card preview: cards wait in a floating window, each one inserts on its own or all at
//! once, undo brings them back, and the window hides and comes back.

use std::cell::RefCell;
use std::rc::Rc;

use mm_acp::StopReason;
use rune::Runtime;

use crate::State;
use crate::agent_ui::agent_of;
use crate::ask::{Asks, FromAgent};
use crate::notes::Notes;
use crate::test_support::{Rec, app_window, has, polled_frames};

const EXPENSE: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "expense", "components": [
  {"id": "root", "component": "Column", "children": ["title", "what"]},
  {"id": "title", "component": "Text", "text": "Today's expense"},
  {"id": "what", "component": "TextField", "label": "What was it for?", "value": {"@path": "/what"}}
], "dataModel": {"what": ""}}}"#;

const CATEGORY: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "category", "components": [
  {"id": "root", "component": "CheckBox", "label": "Food", "value": {"@path": "/food"}}
], "dataModel": {"food": false}}}"#;

fn app(md: &str) -> Runtime<State> {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut asks = Asks::new(Box::new(move |_| Box::new(Rec(sent.clone()))));
    asks.default_access = crate::ask::Access::Supervised;
    let mut notes = Notes::from_markdown(&[md]);
    notes.open_mut().editor.doc.focused = true;
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    let mut rt = app_window(state, (1100.0, 900.0), 2.0);
    polled_frames(&mut rt);
    rt
}

/// Asks from the end of line `line` (0-based); the answer's id.
fn ask(rt: &mut Runtime<State>, line: usize) -> String {
    rt.update(move |s, _| {
        let note = s.notes.open_mut();
        let text = &note.editor.doc.text;
        let end = text
            .match_indices('\n')
            .nth(line)
            .map_or(text.len(), |(i, _)| i);
        note.editor.doc.set_caret(end);
        s.asks.note = note.id.key();
        s.asks.ask(&mut note.editor);
    });
    polled_frames(rt);
    let n = rt.state.asks.answers.len();
    format!("answer:{n}")
}

fn show(rt: &mut Runtime<State>, id: &str, card: &str) {
    let (id, card) = (id.to_owned(), card.to_owned());
    rt.update(move |s, _| {
        let thread = s.asks.answers[&id].thread;
        let p = mm_ui::parse_text(&card, &mm_ui::Limits::V1).unwrap();
        s.notes
            .open_mut()
            .ui
            .show(&agent_of(thread), &id, &p)
            .unwrap();
        s.asks.mark_ui(&id);
    });
    polled_frames(rt);
}

fn done(rt: &mut Runtime<State>, id: &str) {
    let id = id.to_owned();
    rt.update(move |s, _| {
        s.asks.receive(FromAgent::Done {
            ask: id,
            stop: StopReason::EndTurn,
        })
    });
    polled_frames(rt);
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

fn undo(rt: &mut Runtime<State>) {
    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(rt);
}

fn redo(rt: &mut Runtime<State>) {
    rt.update(|s, _| s.notes.open_mut().editor.doc.redo());
    polled_frames(rt);
}

/// The surfaces of the cards waiting in answer `id`'s preview.
fn waiting(rt: &Runtime<State>, id: &str) -> Vec<String> {
    rt.state.notes.open().ui.cards_of(id, mm_ui::Slot::Inline)
}

/// Where `needle` starts in the saved note.
fn at(md: &str, needle: &str) -> usize {
    md.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} in {md}"))
}

#[test]
fn cards_wait_in_the_preview_and_nothing_is_in_the_note() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    assert!(has(&rt, "card-preview"), "it opens with the first card");
    assert!(has(&rt, "card-preview/ui/expense"), "the card in its frame");
    assert!(
        has(&rt, "ui/expense/what"),
        "and it works: its field is there"
    );
    assert!(
        !has(&rt, "card-preview-insert-all"),
        "one card has only its own Insert"
    );
    assert!(
        has(&rt, &format!("{id}/ready")),
        "the block says it's ready"
    );
    assert!(
        !has(&rt, &format!("{id}/show-cards")),
        "no Show cards while it shows"
    );
    show(&mut rt, &id, CATEGORY);
    assert!(has(&rt, "card-preview-insert-all"), "two cards: Insert all");
    done(&mut rt, &id);
    assert_eq!(md(&rt), "make a card here for today's expense\n");
    assert!(
        rt.find("card-preview/ui/expense")
            .zip(rt.find("card-preview/ui/category"))
            .is_some_and(|(a, b)| a.1 < b.1),
        "in the order they were made"
    );
}

#[test]
fn insert_puts_one_card_in_and_undo_and_redo_move_it_back_and_forth() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    show(&mut rt, &id, CATEGORY);
    done(&mut rt, &id);
    let before = md(&rt);

    // The card's data changes before it goes in; the note keeps it as it is.
    show(
        &mut rt,
        &id,
        r#"{"version": "1.0", "updateDataModel": {"surfaceId": "expense", "path": "/what", "value": "Lunch"}}"#,
    );
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(
        saved.starts_with("make a card here for today's expense\n```a2ui\n"),
        "{saved}"
    );
    assert!(
        saved.contains("\"surfaceId\": \"expense\"") && saved.contains("Lunch"),
        "{saved}"
    );
    assert!(!saved.contains("\"category\""), "the other card waits");
    assert_eq!(waiting(&rt, &id), ["category"]);
    assert!(has(&rt, &format!("{id}/block")), "the answer stays for it");
    assert!(has(&rt, "card-preview/ui/category"));
    assert!(!has(&rt, "card-preview/ui/expense"));
    assert!(has(&rt, "ui/expense"), "drawn in the note now");
    let ui = &rt.state.notes.open().ui.ui;
    assert_eq!(
        ui.surfaces.get("expense").map(|s| s.owner.0.clone()),
        Some(crate::agent_ui::KEPT.to_owned()),
        "the note owns it"
    );

    undo(&mut rt);
    assert_eq!(md(&rt), before);
    assert_eq!(waiting(&rt, &id), ["category", "expense"]);
    assert!(has(&rt, "card-preview/ui/expense"), "back in the preview");
    let ui = &rt.state.notes.open().ui.ui;
    assert_eq!(
        ui.surfaces.get("expense").map(|s| s.owner.clone()),
        Some(agent_of(1)),
        "the agent's again"
    );
    assert_eq!(
        ui.surfaces.get("expense").unwrap().data_model["what"],
        "Lunch"
    );

    redo(&mut rt);
    assert_eq!(md(&rt), saved, "redo puts it back in");
    assert_eq!(waiting(&rt, &id), ["category"]);
    assert!(has(&rt, "ui/expense") && !has(&rt, "card-preview/ui/expense"));
}

#[test]
fn cards_go_in_in_the_order_inserted_and_the_last_one_ends_the_answer() {
    let mut rt = app("make a card here for today's expense\nAfter");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    show(&mut rt, &id, CATEGORY);
    done(&mut rt, &id);
    rt.click("card-preview/ui/category/insert");
    polled_frames(&mut rt);
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(
        at(&saved, "\"category\"") < at(&saved, "\"expense\""),
        "{saved}"
    );
    assert!(
        saved.starts_with("```a2ui\n"),
        "in place of the prompt: {saved}"
    );
    assert!(saved.ends_with("```\nAfter\n"), "{saved}");
    assert!(!has(&rt, &format!("{id}/block")), "the answer is done");
    assert!(!has(&rt, "card-preview"));
    assert!(
        rt.state
            .notes
            .open()
            .editor
            .doc
            .pills()
            .all(|(_, p)| p != id),
        "no anchor left"
    );

    // One undo brings back the last card and the answer with it; the first stays in.
    undo(&mut rt);
    assert!(has(&rt, &format!("{id}/block")));
    assert_eq!(waiting(&rt, &id), ["expense"]);
    assert!(md(&rt).contains("\"category\""));
}

#[test]
fn while_the_agent_works_inserting_its_last_card_leaves_the_answer() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    assert!(has(&rt, &format!("{id}/block")), "more may come");
    assert!(!has(&rt, "card-preview"), "nothing to preview now");
    show(&mut rt, &id, CATEGORY);
    assert!(has(&rt, "card-preview/ui/category"), "the next card shows");
    done(&mut rt, &id);
    rt.click("card-preview/ui/category/insert");
    polled_frames(&mut rt);
    assert!(!has(&rt, &format!("{id}/block")));
    let saved = md(&rt);
    assert!(
        at(&saved, "\"expense\"") < at(&saved, "\"category\""),
        "{saved}"
    );
}

#[test]
fn insert_all_puts_in_the_rest_below_the_cards_already_in() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "I'll add two cards.".into(),
        })
    });
    show(&mut rt, &id, EXPENSE);
    show(&mut rt, &id, CATEGORY);
    done(&mut rt, &id);
    rt.click("card-preview/ui/category/insert");
    polled_frames(&mut rt);
    show(&mut rt, &id, &EXPENSE.replace("\"expense\"", "\"lunch\""));
    rt.click("card-preview-insert-all");
    polled_frames(&mut rt);
    let saved = md(&rt);
    let (c, e, l) = (
        at(&saved, "\"category\""),
        at(&saved, "\"expense\""),
        at(&saved, "\"lunch\""),
    );
    assert!(c < e && e < l, "{saved}");
    assert!(!saved.contains("two cards"), "never the agent's words");
    assert!(!has(&rt, &format!("{id}/block")));
    assert!(!has(&rt, "card-preview"));
}

#[test]
fn closing_hides_the_preview_until_more_cards_come_or_show_cards() {
    let mut rt = app("First\nSecond");
    let first = ask(&mut rt, 0);
    show(&mut rt, &first, EXPENSE);
    done(&mut rt, &first);
    rt.click("card-preview-close");
    polled_frames(&mut rt);
    assert!(!has(&rt, "card-preview"));
    assert!(has(&rt, &format!("{first}/show-cards")));
    assert_eq!(waiting(&rt, &first), ["expense"], "closing keeps the card");

    rt.click(&format!("{first}/show-cards"));
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview/ui/expense"));
    rt.click("card-preview-close");
    polled_frames(&mut rt);

    // A newer answer's cards show, and the older one's come back when asked for.
    let second = ask(&mut rt, 1);
    show(&mut rt, &second, CATEGORY);
    assert_eq!(rt.state.previewing(), Some(second.clone()));
    rt.click(&format!("{first}/show-cards"));
    polled_frames(&mut rt);
    assert_eq!(rt.state.previewing(), Some(first.clone()));
    assert!(has(&rt, "card-preview/ui/expense"));
    assert!(has(&rt, &format!("{second}/show-cards")));

    // Closed again, then the agent shows another card: it opens by itself.
    rt.click("card-preview-close");
    polled_frames(&mut rt);
    assert_eq!(rt.state.previewing(), Some(second.clone()));
    rt.click("card-preview-close");
    polled_frames(&mut rt);
    assert_eq!(rt.state.previewing(), None);
    show(
        &mut rt,
        &first,
        &EXPENSE.replace("\"expense\"", "\"lunch\""),
    );
    assert_eq!(rt.state.previewing(), Some(first));
}

#[test]
fn the_preview_steps_aside_for_the_agent_window_and_a_folded_answer() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    done(&mut rt, &id);
    assert!(has(&rt, "card-preview"));
    let ix = id.clone();
    rt.update(move |s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 10.0, y: 10.0 },
            crate::agent_window::Target::Answer(ix),
            tx,
        )
    });
    polled_frames(&mut rt);
    assert!(!has(&rt, "card-preview"), "one floating window at a time");
    rt.update(|s, tx| s.close_agent_window(tx));
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"), "back once it closes");

    rt.click(&format!("{id}/fold"));
    polled_frames(&mut rt);
    assert!(!has(&rt, "card-preview") && !has(&rt, &format!("{id}/ready")));
    rt.click(&format!("{id}/fold"));
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"));
}

#[test]
fn discard_drops_the_waiting_cards_and_keeps_the_ones_inserted() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    show(&mut rt, &id, CATEGORY);
    done(&mut rt, &id);
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    rt.click(&format!("{id}/discard"));
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(saved.contains("\"expense\"") && !saved.contains("\"category\""));
    assert!(!has(&rt, "card-preview"));
    assert!(has(&rt, "ui/expense"), "the inserted card is the note's");
}

#[test]
fn insert_does_nothing_for_a_card_that_is_not_waiting() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    let before = md(&rt);
    let id2 = id.clone();
    rt.update(move |s, _| {
        assert!(!s.insert_card(&id2, "nope"));
        assert!(!s.insert_card("answer:99", "expense"));
    });
    assert_eq!(md(&rt), before);
    assert_eq!(waiting(&rt, &id), ["expense"]);
}

#[test]
fn undo_never_brings_back_a_card_the_agent_deleted() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    show(&mut rt, &id, CATEGORY);
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    undo(&mut rt);
    assert_eq!(waiting(&rt, &id), ["category", "expense"]);
    // Back in the preview, the agent deletes it.
    show(
        &mut rt,
        &id,
        r#"{"version": "1.0", "deleteSurface": {"surfaceId": "expense"}}"#,
    );
    for _ in 0..3 {
        polled_frames(&mut rt);
        assert_eq!(waiting(&rt, &id), ["category"], "it stays deleted");
    }
    assert!(!has(&rt, "card-preview/ui/expense"));
    // Redo of the insert still puts the copy the user chose into the note; it's theirs.
    redo(&mut rt);
    assert!(md(&rt).contains("\"expense\""));
    // And undo of that doesn't bring the deleted card back either.
    undo(&mut rt);
    assert_eq!(waiting(&rt, &id), ["category"]);
}

#[test]
fn undo_brings_back_the_newest_version_of_a_card_inserted_twice() {
    let update = |v: &str| {
        format!(
            r#"{{"version": "1.0", "updateDataModel": {{"surfaceId": "expense", "path": "/what", "value": "{v}"}}}}"#
        )
    };
    // Several runs, as a map's order differs from run to run.
    for _ in 0..8 {
        let mut rt = app("make a card here for today's expense");
        let id = ask(&mut rt, 0);
        show(&mut rt, &id, EXPENSE);
        show(&mut rt, &id, &update("old"));
        rt.click("card-preview/ui/expense/insert");
        polled_frames(&mut rt);
        undo(&mut rt);
        show(&mut rt, &id, &update("new"));
        rt.click("card-preview/ui/expense/insert");
        polled_frames(&mut rt);
        assert!(md(&rt).contains("\"new\""), "{}", md(&rt));
        undo(&mut rt);
        let model = &rt
            .state
            .notes
            .open()
            .ui
            .ui
            .surfaces
            .get("expense")
            .unwrap()
            .data_model;
        assert_eq!(model["what"], "new");
        assert_eq!(waiting(&rt, &id), ["expense"]);
    }
}

#[test]
fn the_preview_never_covers_a_permission_card() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    assert!(has(&rt, "card-preview"));
    let ix = id.clone();
    rt.update(move |s, _| {
        s.asks.receive(FromAgent::Permission {
            ask: ix,
            request: crate::ask::PermissionAsk {
                id: 3,
                title: "`ls -la`".into(),
                kind: Some("execute".into()),
                paths: Vec::new(),
                command: Some("ls -la".into()),
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        })
    });
    polled_frames(&mut rt);
    assert!(
        has(&rt, &format!("{id}/permission-3/allow")),
        "the real card"
    );
    assert!(!has(&rt, "card-preview"), "no agent-drawn window over it");
    assert!(
        has(&rt, &format!("{id}/ready")),
        "the block still says cards wait"
    );
    assert!(
        !has(&rt, &format!("{id}/show-cards")),
        "and can't bring them up"
    );
    rt.click(&format!("{id}/permission-3/deny"));
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"), "back once it's answered");
}

#[test]
fn undo_after_a_redo_brings_back_the_card_as_the_agent_last_changed_it() {
    let update = |v: &str| {
        format!(
            r#"{{"version": "1.0", "updateDataModel": {{"surfaceId": "expense", "path": "/what", "value": "{v}"}}}}"#
        )
    };
    let what = |rt: &Runtime<State>| {
        rt.state
            .notes
            .open()
            .ui
            .ui
            .surfaces
            .get("expense")
            .map(|s| s.data_model["what"].clone())
    };
    // Several runs, as a map's order differs from run to run.
    for _ in 0..8 {
        let mut rt = app("make a card here for today's expense");
        let id = ask(&mut rt, 0);
        show(&mut rt, &id, EXPENSE);
        show(&mut rt, &id, &update("Lunch"));
        rt.click("card-preview/ui/expense/insert");
        polled_frames(&mut rt);
        undo(&mut rt);
        assert_eq!(what(&rt).unwrap(), "Lunch");
        // The agent changes the card while it waits again.
        show(&mut rt, &id, &update("Dinner"));
        redo(&mut rt);
        assert!(
            waiting(&rt, &id).is_empty(),
            "redo takes the live card out again"
        );
        undo(&mut rt);
        assert_eq!(
            what(&rt).unwrap(),
            "Dinner",
            "the newest card, not the first one"
        );
        assert_eq!(waiting(&rt, &id), ["expense"]);
    }
}

#[test]
fn a_card_with_a_masked_field_never_reaches_the_preview() {
    // mindmirror draws no masked fields, so a card that asks for a password is refused whole,
    // by the note reader and by the agent's tool alike.
    const LOGIN: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "login", "components": [
      {"id": "root", "component": "TextField", "label": "Password", "variant": "obscured", "value": "hunter2"}
    ]}}"#;
    let err = mm_ui::parse_text(LOGIN, &mm_ui::Limits::V1).unwrap_err();
    assert!(
        err.errors()
            .iter()
            .any(|e| e.message.contains("doesn't draw masked fields")),
        "{err}"
    );
    // The agent's own way in, the MCP ui_show tool, reads the call with `parse_ui_show`:
    // it refuses the card there, so nothing reaches the note or the preview.
    let call: serde_json::Value = serde_json::from_str(LOGIN).expect("LOGIN is JSON");
    let err = mm_ui::parse_ui_show(&call, &mm_ui::Limits::V1).unwrap_err();
    assert!(
        err.errors()
            .iter()
            .any(|e| e.message.contains("doesn't draw masked fields")),
        "{err}"
    );
}

#[test]
fn the_preview_never_covers_a_sign_in_button() {
    let mut rt = app("make a card here for today's expense\nand another ask");
    let first = ask(&mut rt, 0);
    show(&mut rt, &first, EXPENSE);
    assert!(has(&rt, "card-preview"));
    let second = ask(&mut rt, 99);
    assert_ne!(first, second);
    let ix = second.clone();
    rt.update(move |s, _| {
        s.asks.receive(FromAgent::Failed {
            ask: ix,
            error: crate::ask::AskError::SignIn(crate::ask::SignIn {
                why: "Authentication required".into(),
                hint: None,
                methods: vec![crate::ask::SignInOption {
                    id: "chatgpt".into(),
                    name: "Login with ChatGPT".into(),
                }],
            }),
        })
    });
    polled_frames(&mut rt);
    assert!(
        has(&rt, &format!("{second}/sign-in-0")),
        "mindmirror's own button"
    );
    assert!(!has(&rt, "card-preview"), "no agent-drawn window over it");
    assert!(
        has(&rt, &format!("{first}/ready")),
        "the block still says cards wait"
    );
    assert!(
        !has(&rt, &format!("{first}/show-cards")),
        "and can't bring them up"
    );
    // Once the failed answer is gone, the preview comes back.
    let ix = second.clone();
    rt.update(move |s, _| {
        s.asks.discard(&ix, &mut s.notes.open_mut().editor);
    });
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"), "back once the sign-in is gone");
}

#[test]
fn the_preview_never_covers_the_open_link_question_of_a_card_in_the_note() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    show(&mut rt, &id, CATEGORY);
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"), "the category card still waits");
    // A card in the preview asks in the preview itself, so it stays.
    rt.update(|s, _| {
        s.notes.open_mut().ui.link = Some(("category".into(), "https://example.com/".into()))
    });
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"));
    // The inserted card in the note asks under itself, where the preview would sit.
    let kept = rt
        .state
        .notes
        .open()
        .ui
        .ui
        .surfaces
        .surfaces()
        .iter()
        .map(|s| s.id.clone())
        .find(|s| s != "category")
        .unwrap();
    rt.update(move |s, _| s.notes.open_mut().ui.link = Some((kept, "https://example.com/".into())));
    polled_frames(&mut rt);
    assert!(!has(&rt, "card-preview"));
    rt.update(|s, _| s.notes.open_mut().ui.link = None);
    polled_frames(&mut rt);
    assert!(has(&rt, "card-preview"));
}

#[test]
fn a_press_on_a_previewed_card_goes_to_the_agent_and_inserts_nothing() {
    let mut rt = app("make a card here for today's expense");
    let id = ask(&mut rt, 0);
    let card = r#"{"version": "1.0", "createSurface": {"surfaceId": "go", "components": [
      {"id": "root", "component": "Button", "child": "label", "action": {"event": {"name": "save"}}},
      {"id": "label", "component": "Text", "text": "Save"}
    ], "dataModel": {}}}"#;
    show(&mut rt, &id, card);
    done(&mut rt, &id);
    let before = md(&rt);
    rt.click("ui/go/root");
    polled_frames(&mut rt);
    assert_eq!(md(&rt), before, "a card's own button never inserts");
    assert_eq!(waiting(&rt, &id), ["go"]);
    assert!(
        rt.state.asks.answers[&id].status.in_flight(),
        "the press went back to the agent"
    );
}

#[test]
fn a_note_switch_takes_the_preview_with_its_note() {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let asks = Asks::new(Box::new(move |_| Box::new(Rec(sent.clone()))));
    let notes = Notes::from_markdown(&["make a card here", "Other note"]);
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    let mut rt = app_window(state, (1100.0, 900.0), 2.0);
    polled_frames(&mut rt);
    let id = ask(&mut rt, 0);
    show(&mut rt, &id, EXPENSE);
    assert!(has(&rt, "card-preview"));
    let other = rt.state.notes.iter().nth(1).map(|n| n.id).unwrap();
    rt.update(move |s, _| {
        s.notes.select(other);
    });
    polled_frames(&mut rt);
    assert!(
        !has(&rt, "card-preview"),
        "the other note has no cards waiting"
    );
}

#[test]
fn a_long_note_scrolls_far_enough_to_show_the_whole_preview_under_its_last_answer() {
    let mut long: String = (1..=60).map(|i| format!("Line {i}\n")).collect();
    long.push_str("make a card here for today's expense");
    let mut rt = app(&long);
    let id = ask(&mut rt, 99);
    show(&mut rt, &id, EXPENSE);
    assert!(has(&rt, "card-preview"));
    // Scroll down as far as the page goes.
    for _ in 0..80 {
        rt.wheel(500.0, 450.0, -400.0);
        rt.frame(1.0 / 60.0);
    }
    polled_frames(&mut rt);
    let view = rt.presented("page-scroll").expect("page scroll drawn").0;
    let block = rt.presented(&format!("{id}/block")).expect("block drawn").0;
    let preview = rt.presented("card-preview").expect("preview drawn").0;
    let insert = rt
        .presented("card-preview/ui/expense/insert")
        .expect("insert drawn")
        .0;
    assert!(
        preview[1] + preview[3] <= view[1] + view[3] + 0.5,
        "the whole preview {preview:?} fits in the page's view {view:?}"
    );
    assert!(
        insert[1] + insert[3] <= view[1] + view[3] + 0.5,
        "its Insert button {insert:?} can be reached in {view:?}"
    );
    assert!(preview[1] >= block[1] + block[3], "still under its block");
    // Once the cards are in, the page has no room left over.
    rt.click("card-preview/ui/expense/insert");
    polled_frames(&mut rt);
    assert!(!has(&rt, "card-preview"));
    assert_eq!(crate::card_preview::room(&rt.state), 0.0);
}
