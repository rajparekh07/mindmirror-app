//! Asking an agent and what reaches the disk: an answer streaming in, Keep, Discard and Fold, and
//! the images and tables that end up in the note.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use rune::{Key, Mods};
use serde_json::json;

use super::harness::{PATIENCE, World, built, cmd, show};
use crate::ask::Status;
use crate::*;

// ---------------------------------------------------------------------------------------------
// Asking, streaming, Keep, Discard, Fold, and what reaches the disk
// ---------------------------------------------------------------------------------------------

#[test]
fn an_answer_streams_from_the_agent_process_and_keep_saves_it() {
    let mut w = World::new(
        json!({"scenarios": [{"when": "pack", "steps": [
            {"say": "Pack "}, {"sleep_ms": 100}, {"say": "**layers**."}
        ]}]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nWhat should I pack?\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("pack?");
    assert_eq!(app.answer(&id).status, Status::Done);
    assert_eq!(app.answer(&id).body, "Pack **layers**.");
    assert!(app.has(&format!("{id}/keep")));
    assert_eq!(
        app.rt.state.asks.agent, "Fake agent",
        "the agent's own name"
    );

    // The agent was launched from settings, in the notes folder, with mindmirror's server.
    assert_eq!(w.received("initialize").len(), 1);
    let new = w.received("session/new");
    assert_eq!(new.len(), 1);
    assert_eq!(
        Path::new(new[0]["cwd"].as_str().unwrap())
            .canonicalize()
            .ok(),
        w.notes().canonicalize().ok()
    );
    let server = &new[0]["mcpServers"][0];
    assert_eq!(server["name"], "mindmirror");
    assert_eq!(server["command"], built("mm-app").display().to_string());
    let prompts = w.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("What should I pack?"), "{prompts:?}");

    // An answer isn't note text: nothing is written until Keep.
    let mtime = w.modified("Trip.md");
    app.idle(Duration::from_millis(200));
    app.rt.update(|s, _| {
        let now = Instant::now();
        s.sync(now);
        s.save(now, true);
    });
    assert_eq!(w.read("Trip.md"), "Trip\n\nWhat should I pack?\n");
    assert_eq!(w.modified("Trip.md"), mtime, "the file wasn't rewritten");

    app.click(&format!("{id}/keep"));
    assert!(!app.has(&format!("{id}/block")));
    app.quit();
    assert_eq!(w.read("Trip.md"), "Trip\n\nPack **layers**.\n");
}

#[test]
fn discard_stops_the_agents_turn_and_fold_shrinks_the_block() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "slow", "steps": [{"say": "Thinking"}, {"wait_for_cancel": 20000}, {"say": " never"}]},
            {"when": "long", "steps": [{"say": "## Pack light\n\nOne bag.\n\n- Shoes\n- Umbrella"}]}
        ]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nA slow one\n\nA long one\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("slow one");
    app.ask();
    app.until("the first words", |s| {
        s.asks.answers["answer:1"].body == "Thinking"
    });
    app.click("answer:1/discard");
    assert_eq!(app.answer("answer:1").status, Status::Stopped);
    assert!(!app.has("answer:1/block"));
    // The agent hears the stop and ends its turn as cancelled.
    let deadline = Instant::now() + PATIENCE;
    while w.received("session/cancel").is_empty() {
        assert!(Instant::now() < deadline, "the agent never heard the stop");
        app.idle(Duration::from_millis(20));
    }

    let id = app.ask_after("long one");
    assert_eq!(app.answer(&id).status, Status::Done);
    assert!(app.has(&format!("{id}/body")));
    app.click(&format!("{id}/fold"));
    assert!(app.answer(&id).folded);
    assert!(!app.has(&format!("{id}/body")));
    assert!(
        !app.answer(&id).body.contains("never"),
        "the stopped turn's late text stayed out"
    );
    app.quit();
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nA slow one\n\nA long one\n",
        "discarded and folded answers never reach the file"
    );
}

#[test]
fn always_keep_from_the_check_menu_puts_later_answers_in_the_file_unasked() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "pack", "steps": [{"say": "Layers."}]},
            {"when": "shoes", "steps": [{"say": "Trainers."}]},
            {"when": "rain", "steps": [{"say": "An umbrella."}]}
        ]}),
        json!({}),
    );
    w.write(
        "Trip.md",
        "Trip\n\nWhat to pack?\n\nWhich shoes?\n\nAnd rain?\n",
    );
    let mut app = w.start();
    app.open("Trip");
    let first = app.ask_after("pack?");
    // The ✓'s menu: Always Keep keeps this answer and remembers the choice for the agent.
    app.click(&format!("{first}/keep-menu"));
    let menu = app.rt.popup_menu().expect("the ✓ menu").clone();
    let titles: Vec<String> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            rune::PopupEntry::Item(i) => Some(i.title().to_owned()),
            _ => None,
        })
        .collect();
    assert!(
        titles.contains(&"Always Keep Answers from Fake agent".to_owned()),
        "{titles:?}"
    );
    app.rt
        .resolve_popup(Some(ask::block::MENU_ALWAYS_KEEP))
        .expect("picked");
    app.frames();
    assert!(!app.has(&format!("{first}/block")), "kept at once");
    let rules = fs::read_to_string(w.path("config/permissions.json")).expect("saved");
    assert!(
        rules.contains("\"fake\"") && rules.contains("\"keep_answers\": true"),
        "{rules}"
    );

    // The next answer lands in the note when the agent ends its turn, with no press.
    let second = app.ask_after("shoes?");
    app.idle(Duration::from_millis(100));
    assert!(
        !app.has(&format!("{second}/block")),
        "no block left to press"
    );
    assert!(app.md().contains("\nTrainers.\n"), "{}", app.md());
    app.quit();
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nLayers.\n\nTrainers.\n\nAnd rain?\n"
    );

    // The choice outlives the run: the next launch keeps answers too.
    let mut app = w.start();
    app.open("Trip");
    let third = app.ask_after("rain?");
    app.idle(Duration::from_millis(100));
    assert!(!app.has(&format!("{third}/block")));
    app.quit();
    assert!(w.read("Trip.md").ends_with("Trainers.\n\nAn umbrella.\n"));
}

#[test]
fn an_always_kept_answer_that_ends_with_another_note_open_goes_in_its_own_file() {
    let script = json!({"default": [
        {"say": "Pack "}, {"wait_for_file": "go"}, {"say": "light."}
    ]});
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nWhat to pack?\n");
    w.write("Other.md", "Other\n");
    let mut app = w.start();
    app.rt.update(|s, _| {
        let _ = s
            .asks
            .rules
            .allow_always("fake", &ask::permissions::Grant::KeepAnswers);
    });
    app.open("Trip");
    app.caret_after("pack?");
    app.ask();
    let id = format!("answer:{}", app.newest());
    let of = id.clone();
    app.until("it starts", move |s| s.asks.answers[&of].body == "Pack ");
    app.open("Other");
    fs::write(w.path("go"), "").unwrap();
    app.wait_done(&id);
    app.frames();
    app.quit();
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nPack light.\n",
        "never opened again, and still kept"
    );
    assert_eq!(w.read("Other.md"), "Other\n");
    let mut store = mm_store::Store::open(w.notes()).unwrap();
    let kept_in = |title: &str, store: &mut mm_store::Store| {
        let notes = store.list().unwrap();
        let note = notes.iter().find(|n| n.title == title).unwrap();
        let events = store.history(&note.id).unwrap().read().unwrap().events;
        events.iter().filter(|e| e.kind == "keep").count()
    };
    assert_eq!(kept_in("Trip", &mut store), 1, "its history says so");
    assert_eq!(kept_in("Other", &mut store), 0);
}

#[test]
fn a_crash_mid_answer_fails_calmly_and_the_next_ask_starts_the_agent_again() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "crash", "steps": [{"say": "Starting"}, {"exit": 3}]},
            {"when": "refuse", "steps": [{"fail": "I can't do that"}]}
        ]}),
        json!({}),
    );
    w.write(
        "Trip.md",
        "Trip\n\nPlease crash\n\nPlease refuse\n\nAnd again\n",
    );
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("crash");
    assert!(
        matches!(app.answer(&id).status, Status::Failed { .. }),
        "{:?}",
        app.answer(&id).status
    );
    let id = app.ask_after("refuse");
    match &app.answer(&id).status {
        Status::Failed { detail, .. } => assert!(
            detail
                .as_deref()
                .is_some_and(|d| d.contains("I can't do that")),
            "the agent's own words: {detail:?}"
        ),
        other => panic!("{other:?}"),
    }
    let id = app.ask_after("again");
    assert_eq!(app.answer(&id).body, "You asked: And again");
    assert_eq!(
        w.received("initialize").len(),
        2,
        "the agent started again after the crash"
    );
    app.quit();
}

#[test]
fn notes_nobody_edited_are_never_written_whatever_the_agent_does() {
    let mut w = World::new(
        json!({"default": [{"say": "Sure."}, {"mcp": {"tool": "note_read", "arguments": {}}}]}),
        json!({}),
    );
    // Markdown the editor can't show exactly as written.
    let odd = [
        (
            "Numbers.md",
            "Numbers\n\n3. three\n4. four\n\n```rust\nfn main() {}\n```\n\nAsk here\n",
        ),
        ("Spaces.md", "Spaces  \n\n*  starred\n+ plus\n\nAsk here\n"),
        (
            "Tasks.md",
            "Tasks\n\n  - [ ] indented\n- [X] big x\n\nAsk here\n",
        ),
    ];
    for (name, text) in odd {
        w.write(name, text);
    }
    let times: Vec<SystemTime> = odd.iter().map(|(n, _)| w.modified(n)).collect();
    let mut app = w.start();
    for title in ["Numbers", "Spaces", "Tasks"] {
        app.open(title);
        let id = app.ask_after("Ask here");
        assert_eq!(app.answer(&id).body, "Sure.");
        app.click(&format!("{id}/discard"));
    }
    app.open("Numbers");
    app.quit();
    for ((name, text), t) in odd.iter().zip(times) {
        assert_eq!(&w.read(name), text, "{name} is byte for byte the same");
        assert_eq!(w.modified(name), t, "{name} wasn't rewritten");
    }
    assert_eq!(w.files(), ["Numbers.md", "Spaces.md", "Tasks.md"]);
}

// ---------------------------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------------------------

#[test]
fn a_dropped_image_is_copied_beside_the_note_and_comes_back_next_run() {
    let mut w = World::new(json!({}), json!({}));
    w.write("Trip.md", "Trip\n\nThe beach\n");
    let src = w.path("sea.png");
    fs::write(&src, rune::encode_png_rgba8(4, 2, &[200; 32]).unwrap()).unwrap();
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("beach");
    let note = app.rt.presented("note").expect("note drawn").0;
    app.rt.drop_files(
        vec![src.clone()],
        Some((note[0] + 1.0, note[1] + note[3] - 2.0)),
    );
    app.frames();
    assert!(
        app.md().contains("\n![sea.png](Trip.assets/sea.png)\n"),
        "the image is on a line of its own: {}",
        app.md()
    );
    assert_eq!(app.rt.state.notes.open().title(), "Trip");
    let copied = w.notes().join("Trip.assets/sea.png");
    assert!(copied.is_file(), "copied into the note's assets folder");
    assert_eq!(fs::read(&copied).unwrap(), fs::read(&src).unwrap());
    // An ask from the note still works with the image in it.
    let id = app.ask_after("beach");
    assert_eq!(app.answer(&id).status, Status::Done);
    app.quit();
    let saved = w.read("Trip.md");
    assert!(saved.contains("](Trip.assets/sea.png)"), "{saved}");
    let app = w.start();
    let md = app
        .rt
        .state
        .notes
        .iter()
        .find(|n| n.title() == "Trip")
        .unwrap()
        .markdown();
    assert_eq!(md, saved, "the image link reads back the same");
    app.quit();
}

// ---------------------------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------------------------

#[test]
fn an_agents_markdown_table_shows_as_a_table_and_keep_makes_it_an_editable_one() {
    // The agent writes a table the way Claude Code did in the bug report: Markdown pipes, a
    // stray pipe on the delimiter row, streamed in pieces.
    let mut w = World::new(
        json!({"default": [
            {"say": "Here you go.\n\n| Date | Description | Amount |\n|---|---"},
            {"sleep_ms": 50},
            {"say": "|---||\n| Dec 23 | Lunch | 12.50 |\n\nAdd rows as you spend."}
        ]}),
        json!({}),
    );
    w.write(
        "Expenses.md",
        "Expenses\n\nCan you add a table for expenses?\n",
    );
    let mut app = w.start();
    app.open("Expenses");
    let id = app.ask_after("expenses?");
    let at = app
        .answer(&id)
        .view
        .pills()
        .find(|(_, p)| editor::table::is_table(p))
        .map(|(r, _)| r.start)
        .expect("the answer holds a table");
    assert!(
        app.has(&format!("answer-{}", editor::table_view::grid_key(at))),
        "the answer draws the table as a grid"
    );

    app.click(&format!("{id}/keep"));
    let ed = &app.rt.state.notes.open().editor;
    assert_eq!(
        ed.doc
            .pills()
            .filter(|(_, p)| editor::table::is_table(p))
            .count(),
        1
    );

    // Edit a cell in the note: click it, type, Tab on, type.
    app.click("c1-1");
    app.key(Key::Text("!".into()), Mods::default());
    app.key(Key::Tab, Mods::default());
    app.key(Key::Text("0".into()), Mods::default());
    app.quit();
    let saved = w.read("Expenses.md");
    assert!(
        saved.contains(
            "| Date | Description | Amount |\n|---|---|---||\n| Dec 23 | Lunch! | 12.500 |\n"
        ),
        "{saved}"
    );

    // Opened again, it's still a table, and the agent reads it as Markdown.
    let app = w.start();
    let open = app.rt.state.notes.iter().find(|n| n.title() == "Expenses");
    let ed = &open.expect("the note").editor;
    assert_eq!(
        ed.doc
            .pills()
            .filter(|(_, p)| editor::table::is_table(p))
            .count(),
        1
    );
    assert!(ed.to_markdown().contains("| Dec 23 | Lunch! | 12.500 |"));
    app.quit();
}

#[test]
fn a_table_card_from_the_agent_draws_as_a_grid() {
    let table = json!({"version": "1.0", "createSurface": {"surfaceId": "spend", "components": [
        {"id": "root", "component": "Table",
         "columns": [{"key": "d", "title": "Date"}, {"key": "a", "title": "Amount"}],
         "rows": {"@path": "/rows"}}
    ], "dataModel": {"rows": [{"d": "Dec 23", "a": 12.5}, {"d": "Dec 24", "a": 30}]}}});
    let mut w = World::new(
        json!({"default": [show(json!([table])), {"say": "Your expenses."}]}),
        json!({}),
    );
    w.write("Expenses.md", "Expenses\n\nShow my expenses?\n");
    let mut app = w.start();
    app.open("Expenses");
    app.ask_after("expenses?");
    assert!(app.has("ui/spend/root"), "the table card");
    let a11y = format!("{:?}", app.rt.accessibility_json());
    for s in ["Date", "Amount", "Dec 24", "12.5", "30"] {
        assert!(a11y.contains(s), "{s} is shown");
    }
    app.quit();
}

/// Settings are a panel over the note: an answer goes on behind them, and closing them gives the
/// keyboard back to the note.
#[test]
fn an_answer_goes_on_behind_settings() {
    let script = json!({"default": [
        {"say": "Pack "}, {"wait_for_file": "go"}, {"say": "light."}
    ]});
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("First ask");
    app.ask();
    let id = format!("answer:{}", app.newest());
    let of = id.clone();
    app.until("it starts", move |s| s.asks.answers[&of].body == "Pack ");
    app.key(Key::Command(','), cmd());
    app.frames();
    assert!(app.rt.state.prefs.open);
    assert!(app.has("settings") && app.has("note"));
    std::fs::write(w.path("go"), "").unwrap();
    app.wait_done(&id);
    assert_eq!(app.answer(&id).body, "Pack light.");
    assert!(app.rt.state.prefs.open, "settings stay open");
    app.key(Key::Escape, Mods::default());
    app.frames();
    assert!(!app.has("settings"));
    app.typ("!");
    app.frames();
    assert!(app.md().contains('!'), "{}", app.md());
    app.quit();
}

#[test]
fn a_prompt_out_of_sight_stays_in_the_file_until_keep() {
    let script = json!({"default": [{"say": "Layers."}]});
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nWhat to pack?\n");
    w.write("Other.md", "Other\n");
    let mut app = w.start();
    app.open("Trip");
    app.ask_after("pack?");
    let hidden = |app: &super::harness::App| {
        let s = &app.rt.state;
        s.asks.hidden_prompts(&s.notes.open().editor).len()
    };
    assert_eq!(hidden(&app), 1);

    // Quitting while the answer waits loses nothing.
    app.quit();
    assert_eq!(w.read("Trip.md"), "Trip\n\nWhat to pack?\n");
    let mut app = w.start();
    app.open("Trip");
    assert_eq!(app.md(), "Trip\n\nWhat to pack?\n");
    assert_eq!(hidden(&app), 0, "the prompt shows, with no answer there");

    // The file changes on disk while the answer waits.
    app.ask_after("pack?");
    assert_eq!(hidden(&app), 1);
    // Past the save that follows any edit; the mark was one.
    app.idle(Duration::from_millis(800));
    w.write("Trip.md", "Trip\n\nWhat to pack?\n\nFrom my phone\n");
    // The note's text is as it was, so opening it again reads the file as it is now.
    app.open("Other");
    app.open("Trip");
    assert_eq!(app.md(), "Trip\n\nWhat to pack?\n\nFrom my phone\n");
    assert_eq!(hidden(&app), 0);
    app.quit();
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nWhat to pack?\n\nFrom my phone\n"
    );
}

/// An answer to code sits on a line mindmirror adds. Quitting takes that line out again, in
/// every note, but not an empty line that was there or one with words on it.
#[test]
fn quitting_leaves_no_empty_line_where_an_answer_to_code_waited() {
    let script = json!({"default": [{"say": "It lists files."}]});
    let mut w = World::new(script, json!({}));
    let code = "List\n\n```\nls -la\n```\nAfter\n";
    let spaced = "Spaced\n\n```\nls -la\n```\n\nAfter\n";
    let typed = "Typed\n\n```\nls -la\n```\nAfter\n";
    for (name, md) in [("List", code), ("Spaced", spaced), ("Typed", typed)] {
        w.write(&format!("{name}.md"), md);
    }
    let mut app = w.start();
    for name in ["Typed", "List", "Spaced"] {
        app.open(name);
        app.ask_after("ls -la");
        if name == "Typed" {
            app.typ("mine");
        }
    }
    app.quit();
    assert_eq!(w.read("List.md"), code);
    assert_eq!(w.read("Spaced.md"), spaced);
    assert_eq!(
        w.read("Typed.md"),
        "Typed\n\n```\nls -la\n```\nmine\nAfter\n"
    );
}
