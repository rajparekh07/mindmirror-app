//! Choosing an agent's model and effort, end to end against `mm-fake-agent`, which offers them
//! as ACP session settings the way Claude Code and Codex do (see its docs).

use std::fs;

use serde_json::{Value, json};

use super::harness::{App, World, label};
use crate::ask::Status;

/// Two models with efforts of their own; every prompt says the session's model and effort, and
/// "fallback" has the agent change its own model first.
fn script() -> Value {
    json!({
        "models": [
            {"id": "quick", "name": "Quick", "efforts": ["low", "high"]},
            {"id": "deep", "name": "Deep", "efforts": ["low", "high", "max"]}
        ],
        "scenarios": [{"when": "fallback", "steps": [{"switch_model": "deep"}, {"config": true}]}],
        "default": [{"config": true}]
    })
}

/// The settings file's entry for the default agent.
fn saved_agent(w: &World) -> Value {
    let text = fs::read_to_string(w.path("config/settings.json")).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "fake")
        .cloned()
        .unwrap()
}

/// Every `session/set_config_option` the default agent received: option and value.
fn sets(w: &World) -> Vec<(String, String)> {
    w.received("session/set_config_option")
        .iter()
        .map(|p| {
            (
                p["configId"].as_str().unwrap_or("").to_owned(),
                p["value"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

/// Picks `value` in the pop-up `key` (Settings or the agent window).
fn pick(app: &mut App, key: &str, value: &str) {
    app.click(key);
    let menu = app.rt.popup_menu().expect("the pop-up opens").clone();
    assert!(
        menu.entries()
            .iter()
            .any(|e| matches!(e, rune::PopupEntry::Item(i) if i.id() == value)),
        "{value} is offered: {:?}",
        menu.entries()
    );
    app.rt.resolve_popup(Some(value)).expect("picked");
    app.frames();
}

#[test]
fn the_model_and_effort_picked_reach_the_agent_and_stay_picked() {
    let mut w = World::new(script(), json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n\nSecond ask\n\nThird ask\n");
    let mut app = w.start();
    app.open("Trip");

    // Before any pick the agent keeps its own, and nothing is set.
    let first = app.ask_after("First ask");
    assert_eq!(app.answer(&first).body, "[model quick, effort low]");
    assert!(sets(&w).is_empty());
    // What it offered is kept in settings, for Settings to list next time.
    app.until("the offer is saved", |_| {
        saved_agent(&w)["offered"]["models"]
            .as_array()
            .map(Vec::len)
            == Some(2)
    });
    let saved = saved_agent(&w);
    assert_eq!(
        saved["offered"]["models"][1],
        json!({"id": "deep", "name": "Deep"})
    );
    assert_eq!(
        saved["offered"]["efforts"][1],
        json!({"id": "high", "name": "High"})
    );

    // Pick in Settings.
    app.rt
        .update(|s, _| s.open_agent_settings(&s.roster.default.clone()));
    app.frames();
    assert_eq!(label(&app, "settings-pick-model"), "Model: Default (Quick)");
    pick(&mut app, "settings-pick-model", "deep");
    pick(&mut app, "settings-pick-effort", "high");
    app.rt.update(|s, _| s.close_settings());
    app.frames();
    assert_eq!(saved_agent(&w)["model"], "deep");
    assert_eq!(saved_agent(&w)["effort"], "high");

    // The next turn (a follow-up of the first, in its session) is set before its prompt: the
    // model first, then the effort.
    let second = app.ask_after("Second ask");
    assert_eq!(app.answer(&second).body, "[model deep, effort high]");
    assert_eq!(
        sets(&w),
        [
            ("model".into(), "deep".into()),
            ("reasoning_effort".into(), "high".into())
        ]
    );
    let log = w.log_of("agent.log");
    let at = |method: &str, nth: usize| {
        log.iter()
            .enumerate()
            .filter(|(_, l)| l["in"]["method"] == method)
            .nth(nth)
            .map(|(i, _)| i)
            .unwrap()
    };
    assert!(at("session/set_config_option", 1) < at("session/prompt", 1));

    // Deep's own efforts are listed now; a follow-up from the window picks one and runs on it.
    app.until("Deep's efforts are known", |s| {
        s.asks
            .offered
            .get("fake")
            .and_then(|o| mm_acp::option_of(o, mm_acp::OptionKind::Effort))
            .is_some_and(|e| e.offers("max"))
    });
    let id = second.clone();
    app.rt.update(move |s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 300.0, y: 300.0 },
            crate::agent_window::Target::Answer(id),
            tx,
        )
    });
    app.frames();
    assert_eq!(label(&app, "agent-window-pick-model"), "Model: Deep");
    pick(&mut app, "agent-window-pick-effort", "max");
    app.rt.update(|s, tx| {
        s.agent_text = rune::TextEdit::new("once more");
        s.send_agent_window(tx);
    });
    let id = second.clone();
    app.until("the follow-up runs on max", move |s| {
        s.asks.answers[&id]
            .body
            .contains("[model deep, effort max]")
    });
    // Same session: only the effort moved.
    assert_eq!(sets(&w).len(), 3);
    assert_eq!(sets(&w)[2], ("reasoning_effort".into(), "max".into()));
    assert_eq!(w.received("session/new").len(), 1);
    app.quit();
    assert_eq!(saved_agent(&w)["effort"], "max");

    // The next run remembers: its new session is set before its first prompt.
    let mut app = w.start();
    app.open("Trip");
    let third = app.ask_after("Third ask");
    assert_eq!(app.answer(&third).body, "[model deep, effort max]");
    assert_eq!(w.received("session/new").len(), 2);
    assert_eq!(
        sets(&w)[3..],
        [
            ("model".into(), "deep".into()),
            ("reasoning_effort".into(), "max".into())
        ]
    );
    app.quit();
}

#[test]
fn the_agents_own_change_shows_and_a_value_it_doesnt_offer_is_left_alone() {
    let mut w = World::new(script(), json!({}));
    w.write("Trip.md", "Trip\n\nTry the fallback\n");
    let mut app = w.start();
    app.open("Trip");
    // A model this agent doesn't have (say, from another machine's settings).
    app.rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut("fake").unwrap();
        a.model = Some("gpt-9".into());
        s.apply_settings();
    });
    let id = app.ask_after("fallback");
    assert!(
        sets(&w).is_empty(),
        "nothing the agent doesn't offer is sent"
    );
    // The agent switched itself mid-turn and said so.
    assert_eq!(app.answer(&id).body, "[model deep, effort low]");
    let now = app
        .rt
        .state
        .asks
        .options_of(&id)
        .and_then(|o| mm_acp::option_of(o, mm_acp::OptionKind::Model))
        .map(|o| o.current.clone());
    assert_eq!(now.as_deref(), Some("deep"));
    let target = id.clone();
    app.rt.update(move |s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 300.0, y: 300.0 },
            crate::agent_window::Target::Answer(target),
            tx,
        )
    });
    app.frames();
    // The pick it can't honour is named as it is.
    assert_eq!(label(&app, "agent-window-pick-model"), "Model: gpt-9");
    assert_eq!(
        label(&app, "agent-window-pick-effort"),
        "Effort: Default (Low)"
    );
    app.quit();
}

#[test]
fn an_agent_that_refuses_a_pick_still_answers_on_its_own() {
    let mut script = script();
    script["config_refuse"] = json!(true);
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nWhat to pack?\n");
    let mut app = w.start();
    app.open("Trip");
    app.rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut("fake").unwrap();
        a.model = Some("deep".into());
        s.apply_settings();
    });
    let id = app.ask_after("pack?");
    assert_eq!(app.answer(&id).status, Status::Done);
    assert_eq!(app.answer(&id).body, "[model quick, effort low]");
    assert_eq!(
        sets(&w),
        [("model".into(), "deep".into())],
        "it was asked once"
    );
    app.quit();
}

#[test]
fn an_agent_that_dies_on_a_pick_fails_the_answer_and_starts_again_next_time() {
    let mut script = script();
    script["config_exit"] = json!(3);
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nWhat to pack?\n\nAnd shoes?\n");
    let mut app = w.start();
    app.open("Trip");
    app.rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut("fake").unwrap();
        a.model = Some("deep".into());
        s.apply_settings();
    });
    let id = app.ask_after("pack?");
    assert!(
        matches!(app.answer(&id).status, Status::Failed { .. }),
        "{:?}",
        app.answer(&id).status
    );
    assert!(w.prompts().is_empty(), "the turn never reached the agent");
    // Without the pick, the next ask starts the agent again and is answered.
    app.rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut("fake").unwrap();
        a.model = None;
        s.apply_settings();
    });
    let next = app.ask_after("shoes?");
    assert_eq!(app.answer(&next).status, Status::Done);
    assert_eq!(w.received("initialize").len(), 2, "started again");
    app.quit();
}
