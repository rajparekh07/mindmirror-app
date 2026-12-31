//! Slash commands.

use std::fs;
use std::time::Duration;

use rune::{Key, Mods};
use serde_json::{Value, json};

use super::harness::{App, World, card, show};
use crate::ask::Status;
use crate::*;

#[test]
fn a_slash_command_has_the_default_agent_build_its_card() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "/checklist command: a weekend in Riga",
             "steps": [show(json!([card("riga", None)])), {"say": "Here it is."}]}
        ]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nFly on Friday\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("Friday");
    app.typ("\n/checklist a weekend in Riga");
    assert!(app.has("commands"));
    app.key(Key::Enter, Mods::default());
    app.until("the card", |s| {
        s.asks
            .answers
            .values()
            .any(|a| a.has_ui && a.status == Status::Done)
    });
    let prompts = w.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("`CheckBox`") && prompts[0].contains("`ui_show`"));
    app.click("card-preview/ui/riga/insert");
    app.quit();
    let saved = w.read("Trip.md");
    assert!(saved.contains("\"surfaceId\": \"riga\""), "{saved}");
    assert!(
        !saved.contains("/checklist") && !saved.contains("Here it is"),
        "only the card is in the note: {saved}"
    );
}

#[test]
fn fix_changes_the_line_it_was_typed_on_and_undo_puts_it_back() {
    let mut w = World::new(
        json!({"scenarios": [
            {"when": "/fix command", "steps": [
                {"edit": {"old_text": "Teh ferry leavs at 8", "new_text": "The ferry leaves at 8"}}
            ]}
        ]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nTeh ferry leavs at 8\nBring tea\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("at 8");
    app.typ(" /fix");
    app.key(Key::Tab, Mods::default());
    app.until("the edit", |s| {
        s.notes
            .open()
            .editor
            .to_markdown()
            .contains("The ferry leaves at 8")
    });
    app.until("the end of the answer", |s| {
        s.asks.answers.values().all(|a| a.status == Status::Done)
    });
    assert_eq!(app.md(), "Trip\n\nThe ferry leaves at 8\nBring tea\n");
    let doc = &app.rt.state.notes.open().editor.doc;
    let at = doc
        .pills()
        .find(|(_, id)| ask::is_answer(id))
        .map(|(r, _)| r.start)
        .expect("the answer stays");
    assert!(
        doc.text[..at].ends_with("The ferry leaves at 8"),
        "on the line it changed"
    );
    app.undo();
    assert_eq!(app.md(), "Trip\n\nTeh ferry leavs at 8\nBring tea\n");
    app.rt.update(|s, _| s.notes.open_mut().editor.doc.redo());
    app.caret_after("Bring tea");
    app.typ(" too");
    app.quit();
    assert_eq!(
        w.read("Trip.md"),
        "Trip\n\nThe ferry leaves at 8\nBring tea too\n",
        "and typing goes on in the note"
    );
}

#[test]
fn a_command_made_with_custom_is_there_in_the_next_run() {
    let mut w = World::new(json!({"default": [{"say": "Shipped."}]}), json!({}));
    w.write("Log.md", "Log\n\nShipped it\n");
    let mut app = w.start();
    app.open("Log");
    app.caret_after("Shipped it");
    app.typ("\n/custom");
    app.key(Key::Enter, Mods::default());
    app.typ("standup\nWrite my standup.");
    app.click("custom/custom-body/custom-buttons/custom-save");
    assert!(!app.has("custom"));
    app.quit();
    let settings = fs::read_to_string(w.path("config/settings.json")).unwrap();
    assert!(settings.contains("Write my standup."), "{settings}");

    let mut app = w.start();
    app.open("Log");
    app.caret_after("Shipped it");
    app.typ("\n/standup");
    app.key(Key::Enter, Mods::default());
    app.until("the answer", |s| {
        s.asks
            .answers
            .values()
            .any(|a| a.status == Status::Done && a.body == "Shipped.")
    });
    let last = w.prompts().pop().unwrap();
    assert!(last.ends_with("Write my standup."), "{last}");
}

const PLANS: &str = "Plans\n\nWe will be flying out at 8\nBring tea\nWe will be eating at home\n";

/// `/command` run on an empty line at the end of [`PLANS`], with full access (the default).
fn on_the_whole_note(w: &mut World, command: &str) -> App {
    w.write("Plans.md", PLANS);
    let mut app = w.start();
    app.open("Plans");
    app.caret_after("at home");
    app.typ(&format!("\n{command}"));
    app.key(Key::Enter, Mods::default());
    app
}

/// The note as Markdown, without the empty line the answer is on.
fn plans(app: &App) -> String {
    format!("{}\n", app.md().trim_end())
}

fn shorter(then: Value) -> Value {
    let mut steps = vec![
        json!({"edit": {"old_text": "We will be flying out at 8", "new_text": "Fly at 8"}}),
        json!({"edit": {"old_text": "We will be eating at home", "new_text": "Eat at home"}}),
    ];
    steps.extend(then.as_array().unwrap().iter().cloned());
    json!({"default": steps})
}

#[test]
fn a_command_on_the_whole_note_shows_its_change_once_and_makes_it_in_one_step() {
    let mut w = World::new(shorter(json!([])), json!({}));
    let mut app = on_the_whole_note(&mut w, "/shorten");
    app.wait_done("answer:1");
    app.idle(Duration::from_millis(100));
    assert_eq!(plans(&app), PLANS, "nothing changes before a press");
    let a = app.answer("answer:1");
    assert_eq!(a.permissions.len(), 1, "one card for both edits");
    let card = a.permissions[0].clone();
    assert_eq!(card.title, "Edit “Plans” in 2 places");
    assert!(
        card.command.as_deref()
            == Some(
                "- We will be flying out at 8\n+ Fly at 8\n…\n\
                 - We will be eating at home\n+ Eat at home"
            ),
        "{:?}",
        card.command
    );
    let key = format!("answer:1/permission-{}", card.id);
    assert!(app.has(&format!("{key}/detail")));
    assert!(
        !app.has(&format!("{key}/always")),
        "an Always wouldn't answer the next one"
    );
    // Neither switching access nor an Always for edits answers it.
    app.supervise();
    app.rt.update(|s, _| {
        let ids: Vec<String> = s
            .prefs
            .settings()
            .agents
            .iter()
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            s.set_access(&id, mm_settings::Access::Full);
        }
    });
    app.idle(Duration::from_millis(50));
    assert_eq!(plans(&app), PLANS);
    app.click(&format!("{key}/allow"));
    assert_eq!(plans(&app), "Plans\n\nFly at 8\nBring tea\nEat at home\n");
    app.undo();
    assert_eq!(plans(&app), PLANS, "one undo");
    app.quit();
}

#[test]
fn a_whole_note_change_the_user_denies_or_stops_never_happens() {
    let mut w = World::new(shorter(json!([])), json!({}));
    let mut app = on_the_whole_note(&mut w, "/tidy");
    app.wait_done("answer:1");
    let card = app.answer("answer:1").permissions[0].id;
    app.click(&format!("answer:1/permission-{card}/deny"));
    app.idle(Duration::from_millis(50));
    assert_eq!(plans(&app), PLANS);
    app.quit();

    // Stopped after the edits were proposed, before the turn ended.
    let mut w = World::new(shorter(json!([{"sleep_ms": 20000}])), json!({}));
    let mut app = on_the_whole_note(&mut w, "/tidy");
    app.until("both edits", |s| s.asks.held_edits("answer:1").len() == 2);
    app.rt.update(|s, _| s.asks.stop("answer:1"));
    app.idle(Duration::from_millis(50));
    let a = app.answer("answer:1");
    assert!(a.permissions.is_empty());
    assert!(
        a.notes
            .iter()
            .any(|n| n == "Denied: Edit “Plans” in 2 places, because you stopped the answer."),
        "{:?}",
        a.notes
    );
    assert_eq!(plans(&app), PLANS);
    app.quit();
}

#[test]
fn only_a_whole_note_command_that_rewrites_waits_with_full_access() {
    let went_ahead = |app: &App| app.answer("answer:1").permissions.is_empty();
    // One of the user's own does.
    let mut w = World::new(shorter(json!([])), json!({}));
    w.write("Plans.md", PLANS);
    let mut app = w.start();
    app.rt.update(|s, _| {
        let own = &mut s.prefs.file.settings;
        assert!(own.put_command(None, "terse", "Make this note terse."));
    });
    app.open("Plans");
    app.caret_after("at home");
    app.typ("\n/terse");
    app.key(Key::Enter, Mods::default());
    app.wait_done("answer:1");
    assert!(!went_ahead(&app));
    assert_eq!(plans(&app), PLANS);
    app.quit();

    // However little it changes.
    let mut w = World::new(
        json!({"default": [
            {"edit": {"old_text": "will be flying", "new_text": "will be flying not"}}
        ]}),
        json!({}),
    );
    let mut app = on_the_whole_note(&mut w, "/tidy");
    app.wait_done("answer:1");
    assert!(!went_ahead(&app));
    assert_eq!(plans(&app), PLANS);
    app.quit();

    // One that only adds lines goes ahead.
    let mut w = World::new(
        json!({"default": [
            {"edit": {"old_text": "Bring tea", "new_text": "Bring tea\nBring cake"}}
        ]}),
        json!({}),
    );
    let mut app = on_the_whole_note(&mut w, "/tidy");
    app.until("the edit", |s| {
        s.notes.open().editor.to_markdown().contains("cake")
    });
    app.wait_done("answer:1");
    assert!(went_ahead(&app));
    app.quit();

    // So do a command on a line, whatever it changes, and an ordinary ask.
    let mut w = World::new(shorter(json!([])), json!({}));
    w.write("Plans.md", PLANS);
    let mut app = w.start();
    app.open("Plans");
    app.caret_after("at home");
    app.typ(" /shorten");
    app.key(Key::Tab, Mods::default());
    app.wait_done("answer:1");
    assert!(went_ahead(&app));
    assert!(app.md().contains("Eat at home"), "{}", app.md());
    app.quit();
    let mut w = World::new(shorter(json!([])), json!({}));
    w.write("Plans.md", &format!("{PLANS}\nShorten this note\n"));
    let mut app = w.start();
    app.open("Plans");
    let id = app.ask_after("this note");
    assert!(app.answer(&id).permissions.is_empty());
    assert!(app.md().contains("Eat at home") && app.md().contains("Fly at 8"));
    app.quit();
}
