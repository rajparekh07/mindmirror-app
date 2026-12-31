//! The setup guide on a new install, followed as a new person would: an agent sets itself up while
//! the window is open, then ⌘Return on the guide's line asks that agent.

use std::fs;

use serde_json::{Value, json};

use super::harness::{App, World};
use crate::ask::Status;

#[test]
fn a_new_person_follows_the_guide() {
    let mut w = World::new(
        json!({}),
        json!({"scenarios": [
            {"when": "What can I cook with eggs, rice and spinach?",
             "steps": [{"say": "Egg fried rice."}]}
        ]}),
    );
    w.first_launch = true;
    let mut app = w.start();
    assert_eq!(w.files(), ["Set up mindmirror.md"]);

    // The agent they pasted the prompt to makes itself the one ⌘Return asks.
    let file = w.path("config/settings.json");
    let mut settings: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    settings["default_agent"] = "second".into();
    fs::write(&file, settings.to_string()).unwrap();
    app.until("the agent to be picked up", |s| {
        s.prefs.settings().default_agent.as_deref() == Some("second")
    });

    // The caret is on the line already: ⌘Return, and nothing else.
    app.ask();
    app.wait_done("answer:1");
    assert_eq!(app.answer("answer:1").status, Status::Done);
    app.click("answer:1/keep");
    app.quit();
    let saved = w.read("Set up mindmirror.md");
    assert!(
        saved.contains("What can I cook with eggs, rice and spinach?\nEgg fried rice."),
        "{saved}"
    );
    assert!(
        saved.contains("[Copy the prompt](mindmirror:copy-prompt)"),
        "{saved}"
    );
    let after: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(after["default_agent"], "second");

    // The next launch finds the note as it was left, once.
    w.first_launch = false;
    let app = w.start();
    assert_eq!(w.files(), ["Set up mindmirror.md"]);
    assert!(app.md().contains("Egg fried rice."));
}

/// What the agent has to find in its folder when a session starts.
fn the_card_guide() -> Value {
    json!([
        ".agents/skills/mindmirror-ui",
        ".claude/skills/mindmirror-ui"
    ])
}

#[test]
fn the_first_session_on_a_new_install_already_has_the_card_guide() {
    let mut w = World::new(json!({"default": [{"say": "Here."}]}), json!({}));
    w.brand_new();
    let mut app = w.start();
    assert_eq!(w.files(), ["Set up mindmirror.md"]);
    app.ask();
    app.wait_done("answer:1");
    app.quit();
    let found = w.skills();
    assert!(!found.is_empty(), "a session started");
    assert!(found.iter().all(|s| *s == the_card_guide()), "{found:?}");
}

/// A new install with no agent yet. `add` puts the first one in, with the window open.
fn first_agent_added(add: impl FnOnce(&mut App, &World, Value)) {
    let mut w = World::new(json!({"default": [{"say": "Here."}]}), json!({}));
    w.brand_new();
    let file = w.path("config/settings.json");
    let mut settings: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let agent = settings["agents"][0].clone();
    settings["agents"] = json!([]);
    settings["default_agent"] = Value::Null;
    fs::write(&file, settings.to_string()).unwrap();
    let mut app = w.start();
    app.frames();
    assert!(app.rt.state.prefs.settings().agents.is_empty());
    assert!(w.skills().is_empty(), "no agent ran");

    add(&mut app, &w, agent);
    app.until("the agent to be picked up", |s| {
        !s.prefs.settings().agents.is_empty()
    });
    app.ask();
    app.wait_done("answer:1");
    assert_eq!(app.answer("answer:1").status, Status::Done);
    app.quit();
    let found = w.skills();
    assert!(!found.is_empty(), "a session started");
    assert!(found.iter().all(|s| *s == the_card_guide()), "{found:?}");
}

#[test]
fn a_first_agent_that_sets_itself_up_has_the_card_guide() {
    // What the copied prompt has an agent do: write itself into the settings file.
    first_agent_added(|_, w, agent| {
        let file = w.path("config/settings.json");
        let mut settings: Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        settings["agents"] = json!([agent]);
        settings["default_agent"] = "fake".into();
        fs::write(&file, settings.to_string()).unwrap();
    });
}

#[test]
fn a_first_agent_added_in_settings_has_the_card_guide() {
    first_agent_added(|app, _, agent| {
        app.rt.update(|s, _| {
            s.open_settings();
            let settings = &mut s.prefs.file.settings;
            settings
                .agents
                .push(serde_json::from_value(agent).expect("an agent"));
            settings.tidy();
            s.save_settings();
            s.apply_settings();
            s.close_settings();
        });
    });
}

/// Someone who has notes types as soon as the window opens, with no click first. It goes on at
/// the note's end, while the page still shows its top.
#[test]
fn an_app_opened_again_is_ready_to_type_in() {
    let mut w = World::new(json!({}), json!({}));
    let lines = "One more line\n".repeat(200);
    w.write("Trip.md", &format!("Trip\n{lines}"));
    let mut app = w.start();
    let top = app.rt.presented("note").expect("the note").0[1];
    assert!(top > 0.0, "the note's top is on screen: {top}");
    app.typ(" here");
    assert!(app.md().ends_with("One more line here\n"));
    assert!(app.md().starts_with("Trip\n"));
}
