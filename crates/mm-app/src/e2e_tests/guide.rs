//! The setup guide on a new install, followed as a new person would: an agent sets itself up while
//! the window is open, then ⌘Return on the guide's line asks that agent.

use std::fs;

use serde_json::{Value, json};

use super::harness::World;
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
