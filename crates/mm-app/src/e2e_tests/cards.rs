//! An agent's cards: inline, in the margin and kept, presses going back to the agent, and the
//! whole-note board.

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};

use super::harness::{World, card, show};
use crate::ask::Status;

#[test]
fn cards_show_inline_and_in_the_margin_and_a_press_goes_back_to_the_agent() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "userAction", "steps": [
                {"mcp": {"tool": "ui_show", "arguments": {"messages": [{"version": "1.0",
                    "updateDataModel": {"surfaceId": "packing", "path": "/socks", "value": true}}]}}},
                {"say": "Marked as packed."}
            ]},
            {"when": "Lisbon", "steps": [
                show(json!([card("packing", None)])),
                show(json!([card("side", Some("margin"))])),
                {"say": "Here's your list."}
            ]}
        ]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nPack for Lisbon?\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("Lisbon?");
    assert_eq!(app.answer(&id).body, "Here's your list.");
    assert!(app.has("ui/packing"), "the inline card");
    assert!(app.has("ui/side"), "the margin card");
    let calls: Vec<Value> = w
        .log_of("agent.log")
        .into_iter()
        .filter(|l| l["mcp"] == "ui_show")
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(
        calls.iter().all(|c| c["result"]["isError"] == false),
        "{calls:?}"
    );

    app.click("ui/packing/go");
    app.until("the press's turn", |s| {
        s.asks.answers["answer:1"].body.contains("Marked")
            && s.asks.answers["answer:1"].status == Status::Done
    });
    let prompts = w.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("\"userAction\""), "{}", prompts[1]);
    let model = &app
        .rt
        .state
        .notes
        .open()
        .ui
        .ui
        .surfaces
        .get("packing")
        .expect("the card")
        .data_model;
    assert_eq!(model["socks"], true, "the agent's update reached the card");
    assert_eq!(
        w.received("session/new").len(),
        1,
        "one session for both turns"
    );
    app.quit();
}

#[test]
fn agents_are_taught_guided_ui_and_their_words_around_a_card_stay_out_of_the_note() {
    let mut w = World::new(
        json!({"default": [
            {"say": "I'll add an expense card to this note."},
            show(json!([card("expense", None)])),
            {"say": "Added today's expense card."}
        ]}),
        json!({}),
    );
    w.write(
        "Money.md",
        "Money\n\nmake a card here for today's expense\n",
    );
    let mut app = w.start();
    app.open("Money");
    let id = app.ask_after("expense");

    // The agent got the rule in its first prompt and as a skill in its working folder.
    let prompts = w.prompts();
    assert!(
        prompts[0].contains(mm_mcp::tools::UI_GUIDE),
        "{}",
        prompts[0]
    );
    for place in mm_mcp::skill::PLACES {
        let file = mm_mcp::skill::file_in(&w.notes(), place);
        let text = fs::read_to_string(&file).unwrap_or_default();
        assert_eq!(text, mm_mcp::skill::text(), "{}", file.display());
    }
    assert_eq!(w.files(), ["Money.md"], "the skill isn't a note");

    // The two messages around the tool call don't run together, and stay out of sight.
    assert_eq!(
        app.answer(&id).body,
        "I'll add an expense card to this note.\n\nAdded today's expense card."
    );
    assert!(app.has("ui/expense"));
    assert!(!app.has(&format!("{id}/body")));
    app.click(&format!("{id}/keep"));
    app.quit();
    let saved = w.read("Money.md");
    assert!(
        saved.starts_with("Money\n\nmake a card here for today's expense\n```a2ui\n"),
        "{saved}"
    );
    assert!(!saved.contains("Added today"), "{saved}");

    // A second run leaves the current skill as it is and keeps the user's own edit.
    let mine = mm_mcp::skill::file_in(&w.notes(), mm_mcp::skill::PLACES[1]);
    fs::write(&mine, "my own rules").unwrap();
    let mut app = w.start();
    app.open("Money");
    app.ask_after("expense");
    app.quit();
    assert_eq!(fs::read_to_string(&mine).unwrap(), "my own rules");
}

#[test]
fn cards_wait_in_the_preview_and_only_the_ones_inserted_reach_the_file() {
    let mut w = World::new(
        json!({"default": [
            show(json!([card("first", None)])),
            show(json!([card("second", None)])),
            {"say": "Two lists."}
        ]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nPack for Lisbon?\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("Lisbon?");
    assert!(app.has("card-preview/ui/first") && app.has("card-preview/ui/second"));
    app.idle(Duration::from_millis(100));
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nPack for Lisbon?\n",
        "nothing is in the note until it's inserted"
    );
    app.click("card-preview/ui/second/insert");
    assert!(
        app.has(&format!("{id}/block")),
        "the first card still waits"
    );
    app.quit();
    let saved = w.read("Trip.md");
    assert!(
        saved.contains("\"surfaceId\": \"second\"") && !saved.contains("\"first\""),
        "{saved}"
    );
    assert!(!saved.contains("Two lists"), "{saved}");
}

#[test]
fn a_kept_card_is_saved_in_the_note_and_comes_back_with_its_ticks() {
    let mut w = World::new(
        json!({"default": [show(json!([card("packing", None)])), {"say": "Here."}]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nPack for Lisbon?\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("Lisbon?");
    assert!(app.has("ui/packing"));
    app.click(&format!("{id}/keep"));
    app.quit();
    let saved = w.read("Trip.md");
    assert!(saved.contains("```a2ui\n"), "{saved}");
    assert!(saved.contains("Packing list"), "{saved}");

    // Opened again: the card is drawn from the file, owned by the note, and a tick saves.
    let mut app = w.start();
    app.open("Trip");
    assert!(app.has("ui/packing"), "the kept card is back");
    app.click("ui/packing/socks");
    app.quit();
    let ticked = w.read("Trip.md");
    assert_ne!(ticked, saved, "the tick was written");
    let mut app = w.start();
    app.open("Trip");
    let model = &app
        .rt
        .state
        .notes
        .open()
        .ui
        .ui
        .surfaces
        .get("packing")
        .expect("the card")
        .data_model;
    assert_eq!(model["socks"], true, "the tick came back");
    app.quit();
    assert_eq!(w.prompts().len(), 1, "kept cards never call the agent");
}

// ---------------------------------------------------------------------------------------------
// The whole-note board
// ---------------------------------------------------------------------------------------------

fn board() -> Value {
    json!({"version": "1.0", "createSurface": {"surfaceId": "shop",
    "metadata": {"extensions": {"mindmirror": {"slot": "wholeNote"}}},
    "components": [{"id": "root", "component": "Board",
      "action": {"event": {"name": "boardChanged", "context": {"list": "groceries"}}},
      "columns": [
        {"key": "buy", "title": "To buy", "cards": [{"key": "m", "text": "Oat milk"}, {"key": "c", "text": "Coffee beans"}]},
        {"key": "got", "title": "Got", "cards": [{"key": "l", "text": "Lemons"}]}
      ]}]}})
}

#[test]
fn a_board_from_the_agent_edits_the_note_as_markdown_and_tells_the_agent() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "boardChanged", "steps": [{"say": "Noted."}]},
            {"when": "board", "steps": [show(json!([board()])), {"say": "Here's a board."}]}
        ]}),
        json!({}),
    );
    w.write(
        "Groceries.md",
        "Groceries\n\n- [ ] oat milk\n- [ ] coffee beans\n- [x] lemons\n\nAs a board\n",
    );
    let mut app = w.start();
    app.open("Groceries");
    app.ask_after("a board");
    assert!(app.has("board"), "the board takes the page");
    app.click("board/suggested/use-layout");
    let arranged = "Groceries\n\nAs a board\n\n## To buy\n- [ ] oat milk\n- [ ] coffee beans\n\n## Got\n- [x] lemons\n";
    assert_eq!(app.md(), arranged);
    app.until("the agent hears about the layout", |s| {
        s.asks.answers["answer:1"].status == Status::Done
    });
    app.click("card-0-0/check");
    assert!(app.md().contains("- [x] oat milk"), "{}", app.md());
    app.until("the tick's turn ends", |s| {
        s.asks.answers["answer:1"].status == Status::Done
    });
    let prompts = w.prompts();
    assert!(
        prompts.iter().any(|p| p.contains("useLayout")),
        "the agent heard its layout was used: {prompts:?}"
    );
    app.quit();
    let saved = w.read("Groceries.md");
    assert_eq!(
        saved,
        "Groceries\n\nAs a board\n\n## To buy\n- [x] oat milk\n- [ ] coffee beans\n\n## Got\n- [x] lemons\n",
        "the board saved as plain Markdown"
    );
    // The next run reads the same note.
    let app = w.start();
    assert_eq!(
        app.rt
            .state
            .notes
            .iter()
            .find(|n| n.title() == "Groceries")
            .unwrap()
            .markdown(),
        saved
    );
    app.quit();
}
