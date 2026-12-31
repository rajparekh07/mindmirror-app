//! Settings opening and closing while an answer runs.
//!
//! Rune 7f958c3 could end the app here: when many elements left at once it painted the next frame
//! in an order that still named them. Whether it did hung on how many elements stayed on screen
//! and on the moment words came in, so the tests go through a few lengths of the note list.

use serde_json::{Value, json};

use super::harness::{App, World};
use crate::ask::Status;

/// An answer that keeps coming for about a second, a word at a time.
fn slow_answer() -> Value {
    let words = (1..=25).flat_map(|n| [json!({"say": format!("{n} ")}), json!({"sleep_ms": 40})]);
    json!({"default": words.collect::<Vec<_>>()})
}

/// The window with `notes` notes besides the open one, three agents, and an answer on its way
/// from the default agent.
fn asking(w: &mut World, notes: usize) -> (App, String) {
    w.write("Trip.md", "Trip\n\nWhat to pack?\nAnd wear?\n");
    for n in 1..=notes {
        w.write(&format!("Note {n}.md"), &format!("Note {n}\n\nWords\n"));
    }
    let mut app = w.start();
    app.rt.update(|s, _| {
        let third = json!({"id": "third", "name": "Third agent", "command": "third", "args": []});
        let third = serde_json::from_value(third).expect("an agent");
        s.prefs.file.settings.agents.push(third);
    });
    app.open("Trip");
    app.caret_after("pack?");
    app.ask();
    let id = format!("answer:{}", app.newest());
    (app, id)
}

/// What closing Settings leaves behind goes on: the caret moves, words go in.
fn write_on(app: &mut App) {
    app.caret_after("wear?");
    app.typ(" Socks.");
    assert!(app.md().contains("And wear? Socks."), "{}", app.md());
}

/// Every word of the slow answer came, under the name of the agent that was asked.
fn finishes(app: &mut App, id: &str) {
    app.wait_done(id);
    let answer = app.answer(id);
    assert_eq!(answer.status, Status::Done);
    assert!(answer.body.trim_end().ends_with("24 25"), "{}", answer.body);
    assert_eq!(app.rt.state.asks.agent_of(id), "Fake agent");
}

#[test]
fn the_default_agent_changes_while_it_answers_and_only_the_next_ask_goes_to_the_new_one() {
    for notes in 7..=8 {
        let mut w = World::new(slow_answer(), json!({"default": [{"say": "Second here."}]}));
        let (mut app, id) = asking(&mut w, notes);
        app.rt.update(|s, _| s.open_settings());
        app.frames();
        app.click("agent-second");
        app.click("agent-default/make-default");
        app.click("settings-done");
        write_on(&mut app);
        finishes(&mut app, &id);
        let next = app.ask_after("Socks.");
        assert_eq!(app.answer(&next).body, "Second here.");
        assert_eq!(app.rt.state.asks.agent_of(&next), "Second agent");
        app.quit();
    }
}

#[test]
fn settings_open_and_close_while_an_answer_comes() {
    for notes in 4..=9 {
        let mut w = World::new(slow_answer(), json!({}));
        let (mut app, id) = asking(&mut w, notes);
        app.rt.update(|s, _| s.open_settings());
        app.frames();
        app.click("settings-done");
        write_on(&mut app);
        finishes(&mut app, &id);
        app.quit();
    }
}

#[test]
fn the_agent_that_is_answering_can_be_removed() {
    for notes in 7..=8 {
        let mut w = World::new(slow_answer(), json!({}));
        let (mut app, id) = asking(&mut w, notes);
        app.rt.update(|s, _| s.open_settings());
        app.frames();
        app.click("agent-fake");
        app.click("remove-agent");
        app.click("remove-confirm");
        app.click("settings-done");
        write_on(&mut app);
        finishes(&mut app, &id);
        app.quit();
    }
}
