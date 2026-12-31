//! History, resuming a session after a restart, Recently Deleted.

use rune::Key;
use serde_json::json;

use super::harness::{World, card, cmd, show};
use crate::ask::Status;

#[test]
fn history_is_written_and_the_next_run_loads_the_session_again() {
    let mut w = World::new(json!({"load_session": true}), json!({}));
    w.write("Trip.md", "Trip\n\nWhere to eat?\n\nAnd tomorrow?\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("eat?");
    assert_eq!(app.answer(&id).body, "You asked: Where to eat?");
    app.click(&format!("{id}/keep"));
    app.quit();

    let file = {
        let mut store = mm_store::Store::open(w.notes()).unwrap();
        let note = store
            .list()
            .unwrap()
            .into_iter()
            .find(|n| n.title == "Trip")
            .expect("Trip in the store");
        let events = store.history(&note.id).unwrap().read().unwrap().events;
        assert!(!events.is_empty(), "the ask was recorded");
        let all = serde_json::to_string(&events).unwrap();
        assert!(all.contains("Where to eat?"), "{all}");
        assert!(all.contains("fake-1"), "the session is recorded: {all}");
        note.id
    };

    // Another run: History shows the ask, and the first new ask loads the earlier session.
    let mut app = w.start();
    app.open("Trip");
    app.key(Key::Command('y'), cmd());
    assert!(app.has("history/list/entry-0"), "the earlier ask is listed");
    app.key(Key::Command('y'), cmd());
    let id = app.ask_after("tomorrow?");
    assert_eq!(
        app.answer(&id).body,
        "You asked: And tomorrow?",
        "the replayed history stays out of the answer"
    );
    let loads = w.received("session/load");
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0]["sessionId"], "fake-1");
    assert_eq!(
        w.received("session/new").len(),
        1,
        "the second run opened no new session"
    );
    app.quit();
    let store = mm_store::Store::open(w.notes()).unwrap();
    let events = store.history(&file).unwrap().read().unwrap().events;
    assert!(
        serde_json::to_string(&events)
            .unwrap()
            .contains("And tomorrow?"),
        "the second ask is in the same history"
    );
}

#[test]
fn a_lost_session_starts_over_with_a_summary_of_the_earlier_asks() {
    let mut w = World::new(
        json!({"load_session": true, "lost_sessions": ["fake-1"]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nWhere to eat?\n\nAnd tomorrow?\n");
    let mut app = w.start();
    app.open("Trip");
    app.ask_after("eat?");
    app.quit();
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("tomorrow?");
    assert_eq!(app.answer(&id).status, Status::Done);
    assert_eq!(
        w.received("session/load").len(),
        1,
        "it tried the old session"
    );
    assert_eq!(w.received("session/new").len(), 2, "then opened a new one");
    let prompts = w.prompts();
    assert!(
        prompts[1].contains("Where to eat?"),
        "the new session hears what was asked before: {}",
        prompts[1]
    );
    app.quit();
}

#[test]
fn reopen_in_history_puts_the_answer_back_under_its_ask() {
    let mut w = World::new(json!({}), json!({}));
    w.write("Trip.md", "Trip\n\nWhere to eat?\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("eat?");
    app.click(&format!("{id}/discard"));
    app.quit();
    let mut app = w.start();
    app.open("Trip");
    app.key(Key::Command('y'), cmd());
    app.click("history/list/entry-0/actions/reopen");
    assert!(app.rt.state.history_view.is_none(), "back on the note");
    let id = format!("answer:{}", app.newest());
    assert_eq!(app.answer(&id).body, "You asked: Where to eat?");
    assert!(app.has(&format!("{id}/block")));
    app.quit();
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nWhere to eat?\n",
        "reopening writes nothing"
    );
}

#[test]
fn a_deleted_note_comes_back_with_its_history_and_kept_card() {
    let mut w = World::new(
        json!({"load_session": true,
            "default": [show(json!([card("packing", None)])), {"say": "Here."}]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nPack for Lisbon?\n");
    w.write("Other.md", "Other\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("Lisbon?");
    app.click(&format!("{id}/keep"));
    app.quit();
    let text = w.read("Trip.md");

    let mut app = w.start();
    app.open("Trip");
    let id = app.id_of("Trip");
    app.rt.update(move |s, _| s.select(id));
    app.rt.focus_by_role_in("list", "option", "Trip");
    app.frames();
    app.key(Key::Backspace, cmd());
    assert_eq!(w.files(), ["Other.md"], "the file left the folder");
    app.click("recently-deleted");
    app.click("recover");
    assert_eq!(app.rt.state.notes.open().title(), "Trip");
    assert_eq!(w.read("Trip.md"), text, "back as it was");
    assert!(app.has("ui/packing"), "with its kept card");
    app.caret_after("Lisbon?");
    app.typ("\nAgain?");
    let again = app.ask_after("Again?");
    assert_eq!(app.answer(&again).status, Status::Done);
    let loads = w.received("session/load");
    assert_eq!(
        loads.last().map(|l| l["sessionId"].clone()),
        Some(json!("fake-1")),
        "its history came back too, so the agent picks up where it was"
    );
    app.quit();
}
