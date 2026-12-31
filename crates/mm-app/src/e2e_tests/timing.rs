//! Starting the agent with the window, loading a note's earlier session before its first ask, and
//! how long asks take.

use std::fs;
use std::time::{Duration, Instant};

use rune::{Key, Mods};
use serde_json::{Value, json};

use super::harness::{App, PATIENCE, World, card, prompt_texts, received, show};
use crate::ask::Status;

#[test]
fn the_agent_starts_with_the_window_and_a_session_waits_for_the_next_question() {
    let mut w = World::new(
        json!({"scenarios": [{"when": "Lisbon", "steps": [
            show(json!([card("packing", None)])),
            {"say": "Here's your list."}
        ]}]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nWhere to?\n");
    w.write("Work.md", "Work\n\nPack for Lisbon?\n");
    w.warm = true;
    let mut app = w.start();
    app.open("Trip");
    let deadline = Instant::now() + PATIENCE;
    while w.received("session/new").is_empty() {
        assert!(Instant::now() < deadline, "no session opened ahead");
        app.idle(Duration::from_millis(20));
    }
    assert_eq!(w.received("initialize").len(), 1);
    assert!(w.prompts().is_empty(), "nothing asked yet");
    let new = w.received("session/new");
    assert_eq!(
        new[0]["mcpServers"][0]["name"], "mindmirror",
        "with mindmirror's tools"
    );

    // Opened while Trip was open; asked from Work, it acts on Work.
    app.open("Work");
    let id = app.ask_after("Lisbon?");
    assert_eq!(app.answer(&id).body, "Here's your list.");
    assert!(app.has("ui/packing"), "the card is in the note that asked");
    let calls: Vec<Value> = w
        .log_of("agent.log")
        .into_iter()
        .filter(|l| l["mcp"] == "ui_show")
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["result"]["isError"], false, "{calls:?}");
    let prompts = received(&w.log_of("agent.log"), "session/prompt");
    assert_eq!(
        prompts[0]["sessionId"], "fake-1",
        "the session opened ahead"
    );

    // Once the answer is in, the next new question gets a session of its own, ready.
    while w.received("session/new").len() < 2 {
        assert!(Instant::now() < deadline, "no second session opened ahead");
        app.idle(Duration::from_millis(20));
    }
    assert_eq!(w.received("initialize").len(), 1, "the same agent");
    app.quit();

    let mut store = mm_store::Store::open(w.notes()).unwrap();
    let note = store
        .list()
        .unwrap()
        .into_iter()
        .find(|n| n.title == "Work")
        .expect("Work in the store");
    let events = store.history(&note.id).unwrap().read().unwrap().events;
    assert!(
        serde_json::to_string(&events).unwrap().contains("fake-1"),
        "the session is in Work's history"
    );
}

/// Asks in Trip in one run, then starts the next run warm with Trip open, and waits until the
/// agent was asked to load Trip's earlier session, before any ask of that run.
fn second_warm_run_with_trip_open(w: &mut World) -> App {
    w.write("Trip.md", "Trip\n\nWhere to eat?\n\nAnd tomorrow?\n");
    let mut app = w.start();
    app.open("Trip");
    app.ask_after("eat?");
    app.quit();
    // The next run's agent names its sessions on from this one's, as real agents' ids never
    // repeat: the session opened ahead mustn't take the earlier session's id.
    let mut script: Value =
        serde_json::from_str(&fs::read_to_string(w.path("script.json")).unwrap()).unwrap();
    script["first_session"] = json!(10);
    fs::write(w.path("script.json"), script.to_string()).unwrap();
    w.warm = true;
    let mut app = w.start();
    app.open("Trip");
    let deadline = Instant::now() + PATIENCE;
    while w.received("session/load").is_empty() {
        assert!(
            Instant::now() < deadline,
            "the earlier session wasn't loaded ahead"
        );
        app.idle(Duration::from_millis(20));
    }
    assert_eq!(w.prompts().len(), 1, "nothing asked in this run yet");
    app
}

#[test]
fn a_notes_earlier_session_loads_while_the_note_is_open_before_its_first_ask() {
    let mut w = World::new(json!({"load_session": true}), json!({}));
    let mut app = second_warm_run_with_trip_open(&mut w);
    let loads = w.received("session/load");
    assert_eq!(loads[0]["sessionId"], "fake-1");
    assert_eq!(
        loads[0]["mcpServers"][0]["name"], "mindmirror",
        "with mindmirror's tools"
    );

    let id = app.ask_after("tomorrow?");
    assert_eq!(
        app.answer(&id).body,
        "You asked: And tomorrow?",
        "the replayed history stays out of the answer"
    );
    assert_eq!(w.received("session/load").len(), 1, "loaded once");
    let prompts = received(&w.log_of("agent.log"), "session/prompt");
    assert_eq!(
        prompts[1]["sessionId"], "fake-1",
        "the ask went to the loaded session"
    );
    assert!(
        !w.prompts()[1].contains("Where to eat?"),
        "a loaded session gets no summary"
    );
    app.quit();
}

#[test]
fn an_earlier_session_that_cant_load_ahead_still_sends_the_summary_with_the_first_ask() {
    let mut w = World::new(
        json!({"load_session": true, "lost_sessions": ["fake-1"]}),
        json!({}),
    );
    let mut app = second_warm_run_with_trip_open(&mut w);
    let id = app.ask_after("tomorrow?");
    assert_eq!(app.answer(&id).status, Status::Done);
    assert_eq!(
        w.received("session/load").len(),
        1,
        "it tried the old session"
    );
    let prompts = w.prompts();
    assert!(
        prompts[1].contains("Where to eat?"),
        "the new session hears what was asked before: {}",
        prompts[1]
    );
    let sent = received(&w.log_of("agent.log"), "session/prompt");
    assert_ne!(sent[1]["sessionId"], "fake-1");
    app.quit();
}

#[test]
fn an_agent_that_dies_while_idle_doesnt_make_the_next_question_say_it_restarted() {
    let mut w = World::new(json!({}), json!({}));
    let marker = w.path("exited");
    fs::write(
        w.path("script.json"),
        json!({"exit_once_after_session": marker.display().to_string()}).to_string(),
    )
    .unwrap();
    w.write("Trip.md", "Trip\n\nWhere to?\n");
    w.warm = true;
    let mut app = w.start();
    app.open("Trip");
    // The session opens ahead, then the agent exits with nothing asked.
    let deadline = Instant::now() + PATIENCE;
    while !marker.exists() {
        assert!(
            Instant::now() < deadline,
            "the agent never opened a session"
        );
        app.idle(Duration::from_millis(20));
    }
    app.idle(Duration::from_millis(600));
    let id = app.ask_after("to?");
    assert_eq!(app.answer(&id).status, Status::Done);
    assert_eq!(app.answer(&id).body, "You asked: Where to?");
    assert!(
        app.answer(&id).notes.is_empty(),
        "no word of a restart: {:?}",
        app.answer(&id).notes
    );
    assert_eq!(w.received("initialize").len(), 2, "a new agent answered");
    app.quit();
}

#[test]
fn opening_another_note_closes_the_first_notes_unused_session_and_loads_its_own() {
    let mut w = World::new(json!({"load_session": true}), json!({}));
    w.write("Trip.md", "Trip\n\nWhere to eat?\n");
    w.write("Work.md", "Work\n\nWhat's due?\n\nAnd next week?\n");
    let mut app = w.start();
    app.open("Trip");
    app.ask_after("eat?");
    app.open("Work");
    app.ask_after("due?");
    app.quit();
    // Trip's session is fake-1, Work's fake-2; the next run's sessions start at fake-10.
    let mut script: Value =
        serde_json::from_str(&fs::read_to_string(w.path("script.json")).unwrap()).unwrap();
    script["first_session"] = json!(10);
    fs::write(w.path("script.json"), script.to_string()).unwrap();

    w.warm = true;
    let mut app = w.start();
    let deadline = Instant::now() + PATIENCE;
    let wait = |app: &mut App, what: &str, ok: &dyn Fn() -> bool| {
        while !ok() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            app.idle(Duration::from_millis(20));
        }
    };
    app.open("Trip");
    wait(&mut app, "Trip's session loads", &|| {
        w.received("session/load")
            .iter()
            .any(|l| l["sessionId"] == "fake-1")
    });
    app.open("Work");
    wait(&mut app, "Work's session loads", &|| {
        w.received("session/load")
            .iter()
            .any(|l| l["sessionId"] == "fake-2")
    });
    let closed = w.received("session/close");
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(
        closed[0]["sessionId"], "fake-1",
        "Trip's, which nobody asked in"
    );

    let id = app.ask_after("next week?");
    assert_eq!(app.answer(&id).body, "You asked: And next week?");
    let prompts = received(&w.log_of("agent.log"), "session/prompt");
    assert_eq!(prompts.last().unwrap()["sessionId"], "fake-2");
    assert_eq!(w.received("session/load").len(), 2, "each loaded once");
    app.quit();
}

#[test]
fn a_session_loaded_ahead_reads_no_note_until_the_notes_ask_takes_it() {
    let mut w = World::new(
        json!({"load_session": true, "scenarios": [{"when": "tomorrow", "steps": [
            {"mcp": {"tool": "note_read", "arguments": {}}},
            {"say": "Read it."}
        ]}]}),
        json!({}),
    );
    let mut app = second_warm_run_with_trip_open(&mut w);
    let thread = app
        .rt
        .state
        .asks
        .resumed_ahead_thread()
        .expect("loaded ahead");
    let mcp = app.rt.state.asks.mcp.as_ref().expect("the app's server");
    assert_eq!(mcp.note_of(thread), Some(""), "no note while it waits");

    let id = app.ask_after("tomorrow?");
    assert_eq!(app.answer(&id).body, "Read it.");
    let reads: Vec<Value> = w
        .log_of("agent.log")
        .into_iter()
        .filter(|l| l["mcp"] == "note_read")
        .collect();
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0]["result"]["isError"], false, "{reads:?}");
    assert!(
        reads[0]["result"].to_string().contains("Where to eat?"),
        "the ask's note: {reads:?}"
    );
    app.quit();
}

#[test]
fn opening_a_note_with_nothing_to_load_still_closes_the_last_notes_unused_session() {
    let mut w = World::new(json!({"load_session": true}), json!({}));
    w.write("Inbox.md", "Inbox\n\nNothing asked here.\n");
    let mut app = second_warm_run_with_trip_open(&mut w);
    app.open("Inbox");
    let deadline = Instant::now() + PATIENCE;
    while w.received("session/close").is_empty() {
        assert!(Instant::now() < deadline, "Trip's session was never closed");
        app.idle(Duration::from_millis(20));
    }
    assert_eq!(w.received("session/close")[0]["sessionId"], "fake-1");
    assert_eq!(app.rt.state.asks.resumed_ahead_note(), None);
    app.quit();
}

/// Trip open, warm, with the second agent picked with @: its window waits for the question.
fn second_agent_picked(w: &mut World) -> App {
    w.write("Trip.md", "Trip\n\nLisbon in May\n");
    w.warm = true;
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("Lisbon in May");
    app.typ(" @");
    app.key(Key::Down, Mods::default());
    app.key(Key::Enter, Mods::default());
    assert!(app.has("agent-window"), "the agent window opened");
    let deadline = Instant::now() + PATIENCE;
    while received(&w.log_of("second.log"), "session/new").is_empty() {
        assert!(Instant::now() < deadline, "the second agent never started");
        app.idle(Duration::from_millis(20));
    }
    assert!(
        prompt_texts(&w.log_of("second.log")).is_empty(),
        "nothing asked yet"
    );
    app
}

#[test]
fn an_agent_picked_with_at_starts_while_the_question_is_typed() {
    let mut w = World::new(
        json!({}),
        json!({"scenarios": [{"when": "rain", "steps": [
            {"mcp": {"tool": "note_read", "arguments": {}}},
            {"say": "Read it."}
        ]}]}),
    );
    let mut app = second_agent_picked(&mut w);
    app.typ("will it rain?");
    app.key(Key::Enter, Mods::default());
    app.until("the second agent answers", |s| {
        s.asks
            .answers
            .get("answer:1")
            .is_some_and(|a| a.status == Status::Done)
    });
    assert_eq!(app.answer("answer:1").body, "Read it.");
    let log = w.log_of("second.log");
    assert_eq!(
        received(&log, "session/new").len(),
        1,
        "the session opened ahead"
    );
    let reads: Vec<&Value> = log.iter().filter(|l| l["mcp"] == "note_read").collect();
    assert_eq!(reads.len(), 1);
    assert!(
        reads[0]["result"].to_string().contains("Lisbon in May"),
        "its tools act on the note that asked: {reads:?}"
    );
    assert!(w.prompts().is_empty(), "the default agent wasn't asked");
    app.quit();
}

#[test]
fn an_agent_started_for_a_window_nobody_sent_from_ends_with_the_window() {
    let mut w = World::new(json!({}), json!({"default": [{"echo": true}]}));
    let mut app = second_agent_picked(&mut w);
    assert!(app.rt.state.asks.has_named_link("second"));
    app.key(Key::Escape, Mods::default());
    assert!(!app.has("agent-window"));
    assert!(!app.rt.state.asks.has_named_link("second"));

    // Picked again, it starts again and answers.
    app.typ(" @");
    app.key(Key::Down, Mods::default());
    app.key(Key::Enter, Mods::default());
    app.typ("will it rain?");
    app.key(Key::Enter, Mods::default());
    app.until("the second agent answers", |s| {
        s.asks
            .answers
            .get("answer:1")
            .is_some_and(|a| a.status == Status::Done)
    });
    assert_eq!(app.answer("answer:1").body, "You asked: will it rain?");

    // Once it has answered, a window closed without Send leaves it running for follow-ups.
    app.rt.state.asks.warm_named("second");
    app.rt.state.asks.release_named_spare();
    assert!(app.rt.state.asks.has_named_link("second"));

    // A change of agents in Settings ends one opened ahead under the old settings.
    app.rt.state.asks.warm_named("second");
    let roster = app.rt.state.roster.clone();
    app.rt.state.asks.set_roster(&roster);
    assert!(!app.rt.state.asks.has_named_link("second"));
    app.quit();
}

#[test]
#[ignore = "prints timings; run with MINDMIRROR_TIMING=1 -- --ignored --nocapture"]
fn timing_of_asks() {
    let mut steps = vec![];
    for i in 0..400 {
        steps.push(json!({"say": format!("word{i} ")}));
    }
    // About what Claude Code's adapter takes here: 1.5 s to start (npx, node, initialize) and
    // 0.7 s for each new session.
    let mut w = World::new(
        json!({"scenarios": [{"when": "long", "steps": steps}], "default": [{"echo": true}],
            "start_ms": 1500, "session_ms": 700}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nFirst one?\n\nFollow-up long one?\n");
    w.write("Work.md", "Work\n\nNew thread?\n");
    w.warm = std::env::var("WARM").is_ok_and(|v| v == "1");
    let mut app = w.start();
    for (note, line) in [
        ("Trip", "First one?"),
        ("Trip", "Follow-up long one?"),
        ("Work", "New thread?"),
    ] {
        // The user reads, or writes the next line.
        app.idle(Duration::from_millis(2500));
        app.open(note);
        let t = Instant::now();
        let id = app.ask_after(line);
        eprintln!("== {line} {id}: {:?} to the end", t.elapsed());
    }
    app.quit();

    // The next run: Trip's first ask reopens its earlier session.
    let mut script: Value =
        serde_json::from_str(&fs::read_to_string(w.path("script.json")).unwrap()).unwrap();
    script["first_session"] = json!(10);
    script["load_session"] = json!(true);
    fs::write(w.path("script.json"), script.to_string()).unwrap();
    let mut app = w.start();
    app.idle(Duration::from_millis(3500));
    app.open("Trip");
    app.idle(Duration::from_millis(2500));
    let t = Instant::now();
    let id = app.ask_after("First one?");
    eprintln!(
        "== next run, first ask in Trip {id}: {:?} to the end",
        t.elapsed()
    );
    app.quit();
}
