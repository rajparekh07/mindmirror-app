//! Edits an agent proposes, which wait on a card, and the permission cards that answer the agent.

use std::fs;

use serde_json::{Value, json};

use super::harness::{App, World};

/// The Groceries note, an unsaved word typed in it, and an ask whose agent proposes swapping the
/// milk; the app and the answer's id once the edit's card is up.
fn milk_edit(w: &mut World) -> (App, String) {
    w.write(
        "Groceries.md",
        "Groceries\n\n- [ ] oat milk\n\nSwap the milk?\n",
    );
    let mut app = w.start();
    app.supervise();
    app.open("Groceries");
    app.caret_after("oat milk");
    app.typ(" and bread");
    let id = app.ask_after("milk?");
    let log = w.log_of("agent.log");
    let read = log
        .iter()
        .find(|l| l["mcp"] == "note_read")
        .expect("note_read was called");
    assert_eq!(read["result"]["isError"], false, "{read}");
    assert!(
        read["result"].to_string().contains("oat milk and bread"),
        "the agent reads what's typed, saved or not: {read}"
    );
    let edit = log
        .iter()
        .find(|l| l["mcp"] == "note_propose_edit")
        .expect("note_propose_edit was called");
    assert_eq!(edit["result"]["isError"], false, "{edit}");
    assert!(
        edit["result"].to_string().contains("Proposed"),
        "the agent hears the user decides: {edit}"
    );
    app.until("the edit's card", |s| {
        s.asks.answers[&id].permissions.len() == 1
    });
    assert!(
        app.md().contains("- [ ] oat milk and bread"),
        "nothing changes before a press"
    );
    (app, id)
}

fn edit_script() -> Value {
    json!({"default": [
        {"edit": {"old_text": "oat milk", "new_text": "soy milk", "summary": "Swap the milk"}},
        {"say": "Done."}
    ]})
}

#[test]
fn a_proposed_edit_waits_on_its_card_and_allow_once_makes_it() {
    let mut w = World::new(edit_script(), json!({}));
    let (mut app, id) = milk_edit(&mut w);
    let card = app.answer(&id).permissions[0].id;
    let key = format!("{id}/permission-{card}");
    assert!(
        app.has(&format!("{key}/detail")),
        "the card shows the change"
    );
    app.click(&format!("{key}/allow"));
    app.until("the edit", |s| {
        s.notes.open().editor.to_markdown().contains("soy milk")
    });
    assert!(!app.has(&key), "the card is gone");
    assert!(
        app.answer(&id)
            .notes
            .iter()
            .any(|n| n == "You allowed: Edit “Groceries”: Swap the milk."),
        "{:?}",
        app.answer(&id).notes
    );
    assert!(
        app.rt
            .state
            .notes
            .open()
            .editor
            .doc
            .pills()
            .any(|(_, p)| p == id),
        "the answer stays under its line"
    );
    // The change is in the note, so the prompt did its work: it goes with the answer.
    app.click(&format!("{id}/discard"));
    assert!(!app.md().contains("Swap the milk?"), "{}", app.md());
    app.undo();
    assert!(app.has(&format!("{id}/block")));
    app.quit();
    assert_eq!(
        w.read("Groceries.md"),
        "Groceries\n\n- [ ] soy milk and bread\n\nSwap the milk?\n"
    );
}

#[test]
fn a_denied_edit_leaves_the_note_alone() {
    let mut w = World::new(edit_script(), json!({}));
    let (mut app, id) = milk_edit(&mut w);
    let card = app.answer(&id).permissions[0].id;
    app.click(&format!("{id}/permission-{card}/deny"));
    app.until("the card closed", |s| {
        s.asks.answers[&id].permissions.is_empty()
    });
    assert!(
        app.answer(&id)
            .notes
            .iter()
            .any(|n| n == "You denied: Edit “Groceries”: Swap the milk."),
        "{:?}",
        app.answer(&id).notes
    );
    assert!(app.md().contains("- [ ] oat milk and bread"));
    app.quit();
    assert_eq!(
        w.read("Groceries.md"),
        "Groceries\n\n- [ ] oat milk and bread\n\nSwap the milk?\n"
    );
}

#[test]
fn an_edit_to_text_that_isnt_there_is_refused_with_a_reason() {
    let mut w = World::new(
        json!({"default": [
            {"edit": {"old_text": "rice", "new_text": "pasta"}},
            {"say": "Done."}
        ]}),
        json!({}),
    );
    w.write(
        "Groceries.md",
        "Groceries\n\n- [ ] oat milk\n\nSwap the milk?\n",
    );
    let mut app = w.start();
    app.open("Groceries");
    let id = app.ask_after("milk?");
    let edit = w
        .log_of("agent.log")
        .into_iter()
        .find(|l| l["mcp"] == "note_propose_edit")
        .expect("note_propose_edit was called");
    assert_eq!(edit["result"]["isError"], true, "{edit}");
    assert!(
        edit["result"].to_string().contains("isn't in the note"),
        "{edit}"
    );
    assert!(app.answer(&id).permissions.is_empty(), "no card");
    app.quit();
    assert_eq!(
        w.read("Groceries.md"),
        "Groceries\n\n- [ ] oat milk\n\nSwap the milk?\n"
    );
}

// ---------------------------------------------------------------------------------------------
// Permission cards
// ---------------------------------------------------------------------------------------------

#[test]
fn permission_cards_answer_the_agent_and_always_is_remembered() {
    let mut w = World::new(json!({}), json!({}));
    let target = w.notes().join("packing.md").display().to_string();
    fs::write(
        w.path("script.json"),
        json!({"scenarios": [
            {"when": "first", "steps": [
                {"permission": {"title": "Write packing.md", "kind": "edit", "paths": [target]}},
                {"permission": {"title": "Run ls", "kind": "execute", "command": "ls -la"}},
                {"say": " done"}
            ]},
            {"when": "again", "steps": [
                {"permission": {"title": "Write packing.md", "kind": "edit", "paths": [target]}},
                {"say": " done"}
            ]}
        ]})
        .to_string(),
    )
    .unwrap();
    w.write(
        "Trip.md",
        "Trip\n\nThe first ask\n\nAsk again\n\nAnd again later\n",
    );
    let mut app = w.start();
    app.supervise();
    app.open("Trip");
    app.caret_after("first ask");
    app.ask();
    app.until("the first card", |s| {
        s.asks.answers["answer:1"].permissions.len() == 1
    });
    let p = app.answer("answer:1").permissions[0].clone();
    assert_eq!(p.title, "Write packing.md");
    assert_eq!(p.kind.as_deref(), Some("edit"));
    app.click(&format!("answer:1/permission-{}/allow", p.id));
    app.until("the second card", |s| {
        s.asks.answers["answer:1"]
            .permissions
            .first()
            .is_some_and(|p| p.title == "Run ls")
    });
    let p = app.answer("answer:1").permissions[0].clone();
    assert_eq!(
        p.command.as_deref(),
        Some("ls -la"),
        "the card shows the command"
    );
    app.click(&format!("answer:1/permission-{}/deny", p.id));
    app.wait_done("answer:1");
    let outcomes: Vec<(String, String)> = w
        .log_of("agent.log")
        .iter()
        .filter(|l| l.get("permission").is_some())
        .map(|l| {
            (
                l["permission"].as_str().unwrap().to_owned(),
                l["outcome"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("Write packing.md".to_owned(), "allow-once".to_owned()),
            ("Run ls".to_owned(), "reject".to_owned())
        ]
    );

    // Always: remembered in the rules file, and the next same request needs no card.
    app.caret_after("Ask again");
    app.ask();
    let id = format!("answer:{}", app.newest());
    let id2 = id.clone();
    app.until("the card", move |s| {
        !s.asks.answers[&id2].permissions.is_empty()
    });
    let p = app.answer(&id).permissions[0].clone();
    app.click(&format!("{id}/permission-{}/always", p.id));
    app.wait_done(&id);
    assert!(
        fs::read_to_string(w.path("config/permissions.json")).is_ok_and(|t| t.contains("fake")),
        "the rule is kept under the agent's id in settings"
    );
    app.quit();

    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("again later");
    assert!(
        app.answer(&id).permissions.is_empty(),
        "no card for what's always allowed"
    );
    let last = w
        .log_of("agent.log")
        .iter()
        .rev()
        .find(|l| l.get("permission").is_some())
        .cloned()
        .unwrap();
    assert_ne!(last["outcome"], "reject", "{last}");
    assert_ne!(last["outcome"], "cancelled", "{last}");
    app.quit();
}
