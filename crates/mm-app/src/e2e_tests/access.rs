//! Full access and Supervised, end to end against `mm-fake-agent`, which offers a mode setting
//! the way Claude Code does, starting in `bypassPermissions` here (the first one listed).

use std::fs;

use rune::{Key, Mods};
use serde_json::{Value, json};

use super::harness::{App, World, label};
use crate::ask::{Access, Status};

/// Every prompt asks to run `ls -la`, then says the session's settings.
fn script() -> Value {
    json!({
        "modes": ["bypassPermissions", "default", "acceptEdits", "plan"],
        "default": [
            {"permission": {"title": "Run ls", "kind": "execute", "command": "ls -la"}},
            {"config": true}
        ]
    })
}

/// Every `session/set_config_option` for the mode: its value.
fn mode_sets(w: &World) -> Vec<String> {
    w.received("session/set_config_option")
        .iter()
        .filter(|p| p["configId"] == "mode")
        .map(|p| p["value"].as_str().unwrap_or("").to_owned())
        .collect()
}

/// What the agent was told about each permission request: title and outcome.
fn outcomes(w: &World) -> Vec<(String, String)> {
    w.log_of("agent.log")
        .iter()
        .filter(|l| l.get("permission").is_some())
        .map(|l| {
            (
                l["permission"].as_str().unwrap_or("").to_owned(),
                l["outcome"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

fn saved_access(w: &World) -> Value {
    let text = fs::read_to_string(w.path("config/settings.json")).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "fake")
        .map(|a| a["access"].clone())
        .unwrap_or(Value::Null)
}

#[test]
fn full_access_is_the_default_and_mindmirror_answers_for_the_agent() {
    let mut w = World::new(script(), json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("First ask");
    // No card: the request went ahead. The agent was moved out of bypassPermissions first, so
    // the request reached mindmirror at all.
    assert_eq!(outcomes(&w), [("Run ls".into(), "allow-once".into())]);
    assert!(app.answer(&id).permissions.is_empty());
    assert_eq!(mode_sets(&w), ["default"]);
    assert!(
        app.answer(&id).body.contains("mode default"),
        "{}",
        app.answer(&id).body
    );
    assert_eq!(
        app.answer(&id).notes,
        ["Full access: Fake agent went ahead with Run ls without asking."]
    );
    // Nothing is written for the default.
    assert_eq!(saved_access(&w), Value::Null);
    app.quit();
}

#[test]
fn supervised_from_the_agent_window_asks_on_cards() {
    let mut w = World::new(script(), json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n\nSecond ask\n");
    let mut app = w.start();
    app.open("Trip");
    let first = app.ask_after("First ask");
    assert_eq!(mode_sets(&w), ["default"]);

    // The window on the answer shows the access, and Supervised is picked there.
    let id = first.clone();
    app.rt.update(move |s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 300.0, y: 300.0 },
            crate::agent_window::Target::Answer(id),
            tx,
        )
    });
    app.frames();
    assert_eq!(
        label(&app, "agent-window-pick-access"),
        "Access: Full access"
    );
    app.click("agent-window-pick-access");
    let menu = app.rt.popup_menu().expect("the pop-up opens").clone();
    let ids: Vec<String> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            rune::PopupEntry::Item(i) => Some(i.id().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["full", "supervised"]);
    app.rt.resolve_popup(Some("supervised")).expect("picked");
    app.frames();
    assert_eq!(
        label(&app, "agent-window-pick-access"),
        "Access: Supervised"
    );
    assert_eq!(saved_access(&w), "supervised");
    app.key(Key::Escape, Mods::default());

    // The next ask: the request waits on a card, and the agent stays in its asking mode.
    app.caret_after("Second ask");
    app.ask();
    app.until("the card", |s| {
        s.asks
            .answers
            .get("answer:2")
            .is_some_and(|a| a.permissions.len() == 1)
    });
    assert_eq!(mode_sets(&w), ["default"]);
    let p = app.answer("answer:2").permissions[0].id;
    app.click(&format!("answer:2/permission-{p}/allow"));
    app.wait_done("answer:2");
    assert!(
        app.answer("answer:2").body.contains("mode default"),
        "{}",
        app.answer("answer:2").body
    );
    assert_eq!(
        outcomes(&w),
        [
            ("Run ls".into(), "allow-once".into()),
            ("Run ls".into(), "allow-once".into())
        ]
    );
    app.quit();

    // The next run remembers Supervised, in Settings too.
    let mut app = w.start();
    app.rt
        .update(|s, _| s.open_agent_settings(&s.roster.default.clone()));
    app.frames();
    assert_eq!(label(&app, "settings-pick-access"), "Access: Supervised");
    app.quit();
}

/// Under Full access, mindmirror's own files still get a card for an agent that starts in its
/// no-asking mode: Claude Code's `bypassPermissions` and Codex's `full-access`. The agent is
/// moved to the mode that asks first, so its requests reach mindmirror at all.
#[test]
fn full_access_still_asks_before_mindmirrors_own_files_for_each_agent() {
    // As claude-agent-acp 0.119.2 and codex-acp 2.17.0 offer them, each starting in a mode that
    // doesn't ask.
    for (modes, asking) in [
        (
            json!([
                "bypassPermissions",
                "default",
                "acceptEdits",
                "plan",
                "auto"
            ]),
            "default",
        ),
        (
            json!([
                "auto",
                "default",
                "acceptEdits",
                "plan",
                "bypassPermissions"
            ]),
            "default",
        ),
        (
            json!(["agent", "read-only", "workspace-write", "agent-full-access"]),
            "read-only",
        ),
        (
            json!(["agent-full-access", "read-only", "workspace-write", "agent"]),
            "read-only",
        ),
    ] {
        let script = json!({
            "modes": modes,
            "default": [
                {"permission": {"title": "Edit history", "kind": "edit",
                                "paths": [".mindmirror/history/Trip.jsonl"]}},
                {"permission": {"title": "Run ls", "kind": "execute", "command": "ls -la"}},
                {"permission": {"title": "Run cat", "kind": "execute",
                                "command": "cat .mindmirror/permissions.json"}},
                {"config": true}
            ]
        });
        let mut w = World::new(script, json!({}));
        w.write("Trip.md", "Trip\n\nFirst ask\n");
        let mut app = w.start();
        app.open("Trip");
        app.caret_after("First ask");
        app.ask();
        app.until("the card for the history file", |s| {
            s.asks
                .answers
                .get("answer:1")
                .is_some_and(|a| a.permissions.len() == 1)
        });
        assert_eq!(mode_sets(&w), [asking], "{modes}");
        let p = app.answer("answer:1").permissions[0].clone();
        assert_eq!(p.title, "Edit history");
        app.click(&format!("answer:1/permission-{}/deny", p.id));
        // `ls` goes ahead; the command naming .mindmirror waits on a card too.
        app.until("the card for cat", |s| {
            s.asks
                .answers
                .get("answer:1")
                .is_some_and(|a| a.permissions.iter().any(|p| p.title == "Run cat"))
        });
        let p = app.answer("answer:1").permissions[0].id;
        app.click(&format!("answer:1/permission-{p}/deny"));
        app.wait_done("answer:1");
        assert_eq!(
            outcomes(&w),
            [
                ("Edit history".into(), "reject".into()),
                ("Run ls".into(), "allow-once".into()),
                ("Run cat".into(), "reject".into()),
            ],
            "{modes}"
        );
        assert!(
            app.answer("answer:1")
                .body
                .contains(&format!("mode {asking}")),
            "{}",
            app.answer("answer:1").body
        );
        app.quit();
    }
}

/// An agent that offers no mode that asks, and starts in one that doesn't: the turn doesn't
/// run, since mindmirror couldn't see what it does.
#[test]
fn an_agent_stuck_in_a_mode_that_doesnt_ask_doesnt_run() {
    let script = json!({
        "modes": ["bypassPermissions", "acceptEdits"],
        "default": [{"echo": true}]
    });
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("First ask");
    app.ask();
    app.until("the error", |s| {
        s.asks
            .answers
            .get("answer:1")
            .is_some_and(|a| matches!(a.status, Status::Failed { .. }))
    });
    let why = format!("{:?}", app.answer("answer:1").status);
    assert!(why.contains("doesn't ask before it acts"), "{why}");
    assert!(w.received("session/prompt").is_empty(), "no turn ran");
    app.quit();
}

/// An agent that offers its modes only the older way (`modes`, `session/set_mode`) is moved to
/// the mode that asks the same way, so the guard holds for it too.
#[test]
fn older_session_modes_are_switched_with_set_mode() {
    let script = json!({
        "modes": ["bypassPermissions", "default"],
        "legacy_modes": true,
        "default": [
            {"permission": {"title": "Edit history", "kind": "edit",
                            "paths": [".mindmirror/history/Trip.jsonl"]}},
            {"config": true}
        ]
    });
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("First ask");
    app.ask();
    app.until("the card", |s| {
        s.asks
            .answers
            .get("answer:1")
            .is_some_and(|a| a.permissions.len() == 1)
    });
    let sets: Vec<Value> = w
        .received("session/set_mode")
        .iter()
        .map(|p| p["modeId"].clone())
        .collect();
    assert_eq!(sets, [json!("default")]);
    assert!(mode_sets(&w).is_empty(), "not as a config option");
    let p = app.answer("answer:1").permissions[0].id;
    app.click(&format!("answer:1/permission-{p}/deny"));
    app.wait_done("answer:1");
    assert!(
        app.answer("answer:1").body.contains("mode default"),
        "{}",
        app.answer("answer:1").body
    );
    // It offers a mode that asks: no note in its window.
    app.rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 300.0, y: 300.0 },
            crate::agent_window::Target::Answer("answer:1".into()),
            tx,
        )
    });
    app.frames();
    assert!(!app.has("agent-window-pick-unguarded"));
    app.quit();
}

/// An agent with modes but none that asks: its turns don't run, and its window says why it
/// can't be guarded.
#[test]
fn an_agent_with_no_mode_that_asks_says_so_in_its_window() {
    let script = json!({
        "modes": ["bypassPermissions", "yolo"],
        "legacy_modes": true,
        "default": [{"echo": true}]
    });
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.open("Trip");
    app.caret_after("First ask");
    app.ask();
    app.until("the error", |s| {
        s.asks
            .answers
            .get("answer:1")
            .is_some_and(|a| matches!(a.status, Status::Failed { .. }))
    });
    assert!(w.received("session/prompt").is_empty(), "no turn ran");
    app.rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 300.0, y: 300.0 },
            crate::agent_window::Target::Answer("answer:1".into()),
            tx,
        )
    });
    app.frames();
    assert!(app.has("agent-window-pick-unguarded"));
    app.quit();
}

/// Gemini CLI's modes come the older way, with ids of its own: `yolo` is switched to `default`.
#[test]
fn gemini_clis_yolo_mode_is_switched_with_set_mode() {
    let script = json!({
        "modes": ["yolo", "default", "autoEdit"],
        "legacy_modes": true,
        "default": [{"config": true}]
    });
    let mut w = World::new(script, json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.open("Trip");
    let id = app.ask_after("First ask");
    let sets: Vec<Value> = w
        .received("session/set_mode")
        .iter()
        .map(|p| p["modeId"].clone())
        .collect();
    assert_eq!(sets, [json!("default")]);
    assert!(
        app.answer(&id).body.contains("mode default"),
        "{}",
        app.answer(&id).body
    );
    app.quit();
}

/// Changes settings.json as something outside the app would.
fn write_settings(w: &World, change: impl Fn(&mut Value)) {
    let file = w.path("config/settings.json");
    let mut v: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    change(&mut v);
    fs::write(&file, v.to_string()).unwrap();
}

/// The access of agent `id`: in settings, and what its next request gets.
fn access(app: &App, id: &str) -> (Access, Access) {
    let s = &app.rt.state;
    let agent = s.prefs.settings().agent(id).expect("the agent");
    (agent.access, s.asks.pick(id).access)
}

const SUPERVISED: (Access, Access) = (Access::Supervised, Access::Supervised);
const FULL: (Access, Access) = (Access::Full, Access::Full);

/// A window with one card waiting, its agents on Supervised.
fn with_a_card(w: &mut World) -> (App, String) {
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    let mut app = w.start();
    app.supervise();
    app.open("Trip");
    app.caret_after("First ask");
    app.ask();
    app.until("the card", |s| {
        let a = s.asks.answers.get("answer:1");
        a.is_some_and(|a| a.permissions.len() == 1)
    });
    let p = app.answer("answer:1").permissions[0].id;
    (app, format!("answer:1/permission-{p}/allow"))
}

#[test]
fn a_file_change_never_raises_access_or_answers_a_card() {
    // Full access asked for, access left out, and the agent asked for under another default.
    let changes: [fn(&mut Value); 3] = [
        |v| v["agents"][0]["access"] = "full".into(),
        |v| drop(v["agents"][0].as_object_mut().unwrap().remove("access")),
        |v| {
            v["agents"][0].as_object_mut().unwrap().remove("access");
            v["default_agent"] = "second".into();
        },
    ];
    for change in changes {
        let mut w = World::new(script(), json!({}));
        let (mut app, allow) = with_a_card(&mut w);
        write_settings(&w, change);
        app.until("the change to be picked up", |s| {
            let said = s.status.as_ref().map_or("", |t| t.text.as_str());
            said == "Fake agent stays Supervised. You can change that in Settings (⌘,)."
        });
        app.idle(std::time::Duration::from_millis(300));
        assert_eq!(access(&app, "fake"), SUPERVISED);
        assert_eq!(saved_access(&w), "supervised", "the file says so again");
        assert!(app.has(&allow), "the card still waits");
        assert_eq!(outcomes(&w), []);

        // The user's own press answers it.
        app.click(&allow);
        app.wait_done("answer:1");
        assert_eq!(outcomes(&w), [("Run ls".into(), "allow-once".into())]);
        app.quit();
    }
}

#[test]
fn taking_an_agent_out_of_the_file_and_putting_it_back_doesnt_raise_its_access() {
    let mut w = World::new(script(), json!({}));
    let (mut app, allow) = with_a_card(&mut w);
    write_settings(&w, |v| {
        v["agents"].as_array_mut().unwrap().remove(0);
    });
    app.until("the agent to go", |s| {
        s.prefs.settings().agent("fake").is_none()
    });
    assert!(app.has(&allow));
    write_settings(&w, |v| {
        let entry = json!({"id": "fake", "name": "Fake agent", "command": "fake"});
        v["agents"].as_array_mut().unwrap().push(entry);
    });
    app.until("the agent to be back", |s| {
        s.prefs.settings().agent("fake").is_some()
    });
    assert_eq!(access(&app, "fake"), SUPERVISED);
    assert_eq!(outcomes(&w), []);
    app.quit();
}

#[test]
fn the_next_launch_doesnt_raise_access_either() {
    let mut w = World::new(script(), json!({}));
    w.write("Trip.md", "Trip\n\nFirst ask\n");
    // Set to Supervised before mindmirror kept a record of it.
    write_settings(&w, |v| v["agents"][0]["access"] = "supervised".into());
    let app = w.start();
    assert_eq!(access(&app, "fake"), SUPERVISED);
    assert_eq!(access(&app, "second"), FULL);
    app.quit();

    // While it's closed, the file goes back to saying nothing.
    write_settings(&w, |v| {
        v["agents"][0].as_object_mut().unwrap().remove("access");
    });
    let mut app = w.start();
    assert_eq!(access(&app, "fake"), SUPERVISED);
    assert_eq!(access(&app, "second"), FULL);
    assert_eq!(saved_access(&w), "supervised");
    let said = app.rt.state.status.as_ref().map(|t| t.text.clone());
    assert!(said.is_some_and(|t| t.starts_with("Fake agent stays Supervised.")));

    // Full access picked by the user lasts.
    app.rt.update(|s, _| s.set_access("fake", Access::Full));
    app.quit();
    let app = w.start();
    assert_eq!(access(&app, "fake"), FULL);
    assert!(app.rt.state.status.is_none());
    app.quit();
}

#[test]
fn an_agent_added_in_the_file_gets_what_one_added_in_settings_does() {
    let mut w = World::new(script(), json!({}));
    let mut app = w.start();
    app.supervise();
    // By hand, in Settings.
    app.rt.update(|s, _| s.add_ready_made("codex"));
    let by_hand = access(&app, "codex");
    write_settings(&w, |v| {
        let agents = v["agents"].as_array_mut().unwrap();
        for (id, access) in [
            ("a", Value::Null),
            ("b", "full".into()),
            ("c", "supervised".into()),
        ] {
            let mut agent = json!({"id": id, "name": id, "command": "x"});
            if !access.is_null() {
                agent["access"] = access;
            }
            agents.push(agent);
        }
    });
    app.until("the agents", |s| s.prefs.settings().agent("c").is_some());
    assert_eq!(access(&app, "a"), by_hand);
    assert_eq!(access(&app, "b"), by_hand);
    // Asking for less is fine, and then it stays that way.
    assert_eq!(access(&app, "c"), SUPERVISED);
    write_settings(&w, |v| {
        let agents = v["agents"].as_array_mut().unwrap();
        agents.last_mut().unwrap()["access"] = "full".into();
    });
    app.until("the change", |s| s.status.is_some());
    assert_eq!(access(&app, "c"), SUPERVISED);
    assert_eq!(access(&app, "fake"), SUPERVISED, "nobody else changed");
    app.quit();
}

#[test]
fn removing_an_agent_in_settings_forgets_it_was_supervised() {
    let mut w = World::new(script(), json!({}));
    let mut app = w.start();
    app.rt.update(|s, _| {
        s.add_ready_made("codex");
        s.set_access("codex", Access::Supervised);
    });
    assert!(app.rt.state.asks.rules.is_supervised("codex"));
    app.rt.update(|s, _| s.open_agent_settings("codex"));
    app.frames();
    app.rt.update(|s, _| s.remove_selected_agent());
    assert!(!app.rt.state.asks.rules.is_supervised("codex"));
    app.quit();
}
