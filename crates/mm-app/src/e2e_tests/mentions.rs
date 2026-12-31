//! @mentions.

use rune::{Key, Mods};
use serde_json::json;

use super::harness::{App, World, prompt_texts, received};
use crate::ask::Status;
use crate::*;

#[test]
fn mentions_send_a_notes_text_and_an_agent_mention_starts_that_agent() {
    let mut w = World::new(
        json!({}),
        json!({"name": "Second fake", "default": [{"echo": true}]}),
    );
    w.write("Trip plan.md", "Trip plan\n\nFly on the 4th.\n");
    w.write(
        "Ask.md",
        "Ask\n\nAsk [@Second agent](mindmirror:agent/second) about the weather\n",
    );
    let mut app = w.start();
    app.open("Ask");
    app.caret_after("Ask");
    app.typ("\nWhen do I fly @trip");
    assert!(app.has("mentions"), "the picker shows");
    app.key(Key::Enter, Mods::default());
    let id = app.ask_after("@Trip plan ");
    let prompt = &w.received("session/prompt")[0]["prompt"];
    let all = prompt.to_string();
    assert!(
        all.contains("Fly on the 4th."),
        "the note's text went along: {all}"
    );
    assert!(
        all.contains("resource_link"),
        "and a link to its file: {all}"
    );
    assert_eq!(app.answer(&id).status, Status::Done);

    // A line that names another agent with a pill (as Markdown saves it) starts that agent's
    // own process.
    let id = app.ask_after("about the weather");
    assert_eq!(app.answer(&id).body, "You asked: Ask about the weather");
    // Shown by its name in settings, not by the one it gives itself ("Second fake").
    assert_eq!(app.rt.state.asks.agent_of(&id), "Second agent");
    let second = w.log_of("second.log");
    assert_eq!(received(&second, "session/prompt").len(), 1);
    assert_eq!(w.prompts().len(), 1, "the default agent wasn't asked");
    app.quit();
    let saved = w.read("Ask.md");
    assert!(saved.contains("(mindmirror:agent/second)"), "{saved}");
    assert!(saved.contains("(mindmirror:note/"), "{saved}");
}

#[test]
fn agents_that_call_themselves_mindmirror_show_by_their_settings_names() {
    let mut w = World::new(
        json!({"name": "mindmirror", "default": [{"say": "Layers."}]}),
        json!({"name": "mindmirror", "default": [{"echo": true}]}),
    );
    w.write("Trip.md", "Trip\n\nWhat to pack?\n");
    let mut app = w.start();
    app.open("Trip");
    let first = app.ask_after("pack?");
    assert_eq!(app.rt.state.asks.agent_of(&first), "Fake agent");
    let label = |app: &App, key: &str| {
        app.rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.label)
    };
    assert_eq!(
        label(&app, &format!("{first}/block")).as_deref(),
        Some("Answer from Fake agent")
    );

    // An agent named with @ too, asked from its floating window.
    app.caret_after("pack?");
    app.typ("\nAsk @second");
    app.key(Key::Enter, Mods::default());
    assert!(app.has("agent-window"), "the agent window opened");
    app.typ("about rain");
    app.key(Key::Enter, Mods::default());
    let second = "answer:2".to_owned();
    app.until("the second agent answers", |s| {
        s.asks
            .answers
            .get("answer:2")
            .is_some_and(|a| a.status == Status::Done)
    });
    assert_eq!(app.rt.state.asks.agent_of(&second), "Second agent");
    assert_eq!(
        label(&app, &format!("{second}/block")).as_deref(),
        Some("Answer from Second agent")
    );
    let said: Vec<String> = app
        .rt
        .elements()
        .into_iter()
        .filter(|e| e.path.contains("%2Fblock"))
        .flat_map(|e| [e.label, e.text])
        .flatten()
        .filter(|t| t.contains("mindmirror"))
        .collect();
    assert!(said.is_empty(), "{said:?}");
    app.quit();
}

#[test]
fn picking_an_agent_with_at_asks_it_from_the_floating_window() {
    let mut w = World::new(
        json!({}),
        json!({"name": "Second fake", "default": [{"echo": true}]}),
    );
    w.write("Trip.md", "Trip\n\nLisbon in May\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("Lisbon in May");
    // A bare @, Down to the second agent, Return picks it and opens its window at the caret.
    app.typ(" @");
    assert!(app.has("mentions"), "the picker shows");
    app.key(Key::Down, Mods::default());
    app.key(Key::Enter, Mods::default());
    assert!(app.has("agent-window"), "the agent window opened");
    assert!(!app.has("mentions"));
    assert_eq!(
        app.rt.presented_focus_key(),
        Some(agent_window::FIELD),
        "typing goes to the window"
    );
    app.typ("will it rain?");
    app.key(Key::Enter, Mods::default());
    assert!(!app.has("agent-window"), "Send closed it");
    let id = "answer:1".to_owned();
    app.until("the second agent answers", |s| {
        s.asks
            .answers
            .get("answer:1")
            .is_some_and(|a| a.status == Status::Done)
    });
    assert_eq!(app.answer(&id).body, "You asked: will it rain?");
    assert_eq!(app.rt.state.asks.agent_of(&id), "Second agent");
    let prompts = prompt_texts(&w.log_of("second.log"));
    assert_eq!(prompts.len(), 1);
    assert!(
        prompts[0].contains("Lisbon in May"),
        "the line went along: {}",
        prompts[0]
    );
    assert!(w.prompts().is_empty(), "the default agent wasn't asked");
    app.quit();
    let saved = w.read("Trip.md");
    assert!(
        saved.contains("Lisbon in May") && !saved.contains("mindmirror:agent/"),
        "the typed @ is gone and no pill was left: {saved}"
    );
}
