//! The model and effort picker, headless: what it lists before and after the agent runs, picking
//! in Settings and in the agent window, what the agent link is told, and what settings keep.

use std::cell::RefCell;
use std::rc::Rc;

use mm_acp::{OptionKind, OptionValue, SessionOption};
use mm_settings::{CLAUDE_CODE_ID, Offer, Offered};
use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, PopupEntry, Runtime};

use super::*;
use crate::agent_window::Target;
use crate::ask::link::Outbox;
use crate::ask::{AgentLink, Asks, FromAgent, ToAgent};
use crate::notes::Notes;
use crate::{on_key, view};

type Sent = Rc<RefCell<Vec<ToAgent>>>;
type Out = Rc<RefCell<Option<Outbox>>>;

struct Rec(Sent);

impl AgentLink for Rec {
    fn send(&mut self, msg: ToAgent) {
        self.0.borrow_mut().push(msg);
    }
}

fn select(
    id: &str,
    name: &str,
    current: &str,
    values: &[(&str, &str)],
    kind: OptionKind,
) -> SessionOption {
    SessionOption {
        id: id.into(),
        name: name.into(),
        description: None,
        kind,
        current: current.into(),
        values: values
            .iter()
            .map(|(id, name)| OptionValue {
                id: (*id).into(),
                name: (*name).into(),
                description: None,
            })
            .collect(),
    }
}

/// What the fake Claude Code offers: two models, two efforts and a mode.
fn options(model: &str, effort: &str) -> Vec<SessionOption> {
    vec![
        select(
            "model",
            "Model",
            model,
            &[("sonnet", "Sonnet"), ("opus", "Opus")],
            OptionKind::Model,
        ),
        select(
            "effort",
            "Effort",
            effort,
            &[("low", "Low"), ("high", "High")],
            OptionKind::Effort,
        ),
        select(
            "mode",
            "Mode",
            "default",
            &[("default", "Ask")],
            OptionKind::Other,
        ),
    ]
}

/// The app with a note, Claude Code in settings and a link that records what it is sent; the
/// outbox lets a test answer as the agent.
fn app(md: &str) -> (Runtime<State>, Sent, Out) {
    let env = Env {
        system_dark: false,
        scale: 1.0,
    };
    app_with(md, env)
}

/// As [`app`], in the given light or dark and at the given scale.
fn app_with(md: &str, env: Env) -> (Runtime<State>, Sent, Out) {
    let sent: Sent = Rc::default();
    let out: Out = Rc::default();
    let (rec, keep) = (sent.clone(), out.clone());
    let mut notes = Notes::from_markdown(&[md]);
    let doc = &mut notes.open_mut().editor.doc;
    doc.focused = true;
    let first = doc.text.find('\n').unwrap_or(doc.text.len());
    doc.set_caret(first);
    let asks = Asks::new(Box::new(move |o| {
        *keep.borrow_mut() = Some(o);
        Box::new(Rec(rec.clone()))
    }));
    let mut s = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    s.apply_settings();
    let mut rt = Runtime::new(s, view, (1000.0, 900.0), env);
    rt.on_key = Some(on_key);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    (rt, sent, out)
}

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    for _ in 0..20 {
        rt.update_if(|s, _| {
            let a = s.asks.poll();
            let b = s.keep_offered();
            a || b
        });
        rt.frame(1.0 / 60.0);
    }
}

/// The agent says what a thread's session offers.
fn offer(rt: &mut Runtime<State>, out: &Out, thread: u64, options: Vec<SessionOption>) {
    let o = out.borrow().clone().expect("the link was started");
    o.send(FromAgent::Options { thread, options });
    settle(rt);
}

fn picks(sent: &Sent) -> Vec<Pick> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Pick(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

fn menu_ids(rt: &Runtime<State>) -> Vec<(String, bool)> {
    rt.popup_menu()
        .expect("a menu is open")
        .entries()
        .iter()
        .filter_map(|e| match e {
            PopupEntry::Item(i) => Some((i.id().to_owned(), i.is_checked())),
            _ => None,
        })
        .collect()
}

fn label(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.label.clone())
        .unwrap_or_else(|| panic!("{key} is on screen"))
}

fn open_settings(rt: &mut Runtime<State>) {
    rt.update(|s, _| s.open_agent_settings(&s.roster.default.clone()));
    settle(rt);
}

/// ⌘Return on the note's first line, the way an ask starts.
fn ask(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        },
    });
    settle(rt);
}

fn none_line(rt: &Runtime<State>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("settings-pick-none"))
        .and_then(|e| e.label.or(e.text))
        .expect("a line instead of the picker")
}

#[test]
fn before_the_agent_has_answered_settings_say_where_models_will_come_from() {
    let (mut rt, sent, _) = app("Trip\n");
    open_settings(&mut rt);
    assert!(rt.find("settings-pick-model").is_none());
    let why = none_line(&rt);
    assert!(why.contains("once it's ready"), "{why}");
    assert!(sent.borrow().is_empty(), "no agent was started to find out");
}

#[test]
fn models_offered_last_time_are_listed_and_picking_one_keeps_it_in_settings() {
    let (mut rt, sent, _) = app("Trip\n");
    rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut(CLAUDE_CODE_ID).unwrap();
        a.offered = Offered {
            models: vec![Offer::new("sonnet", "Sonnet"), Offer::new("opus", "Opus")],
            efforts: vec![Offer::new("low", "Low"), Offer::new("high", "High")],
        };
    });
    open_settings(&mut rt);
    assert_eq!(label(&rt, "settings-pick-model"), "Model: Default");
    assert_eq!(label(&rt, "settings-pick-effort"), "Effort: Default");

    rt.click("settings-pick-model");
    settle(&mut rt);
    assert_eq!(
        menu_ids(&rt),
        [
            (DEFAULT.to_owned(), true),
            ("sonnet".to_owned(), false),
            ("opus".to_owned(), false)
        ]
    );
    rt.resolve_popup(Some("opus")).expect("picked");
    settle(&mut rt);
    assert_eq!(label(&rt, "settings-pick-model"), "Model: Opus");
    let a = rt
        .state
        .prefs
        .settings()
        .agent(CLAUDE_CODE_ID)
        .unwrap()
        .clone();
    assert_eq!(a.model.as_deref(), Some("opus"));
    assert_eq!(a.effort, None);
    assert!(
        rt.state
            .prefs
            .settings()
            .to_json()
            .contains("\"model\": \"opus\"")
    );
    // The agent isn't running: nothing is sent until it starts.
    assert!(sent.borrow().is_empty());

    // Its first ask tells it first.
    rt.update(|s, _| s.close_settings());
    settle(&mut rt);
    ask(&mut rt);
    let first = sent.borrow().first().cloned();
    assert_eq!(
        first,
        Some(ToAgent::Pick(Pick {
            model: Some("opus".into()),
            effort: None,
            ..Pick::default()
        })),
        "the pick goes before the session's setup and the ask"
    );

    // Back to Default.
    open_settings(&mut rt);
    rt.click("settings-pick-model");
    settle(&mut rt);
    assert!(menu_ids(&rt).contains(&("opus".to_owned(), true)));
    rt.resolve_popup(Some(DEFAULT)).expect("picked");
    settle(&mut rt);
    assert_eq!(
        rt.state
            .prefs
            .settings()
            .agent(CLAUDE_CODE_ID)
            .unwrap()
            .model,
        None
    );
    assert_eq!(picks(&sent).last(), Some(&Pick::default()));
    // A dismissed menu changes nothing.
    rt.click("settings-pick-effort");
    settle(&mut rt);
    let _ = rt.resolve_popup(None);
    settle(&mut rt);
    assert_eq!(picks(&sent).len(), 2);
}

#[test]
fn what_the_agent_offers_is_listed_live_and_kept_for_next_time() {
    let (mut rt, sent, out) = app("Trip\n");
    ask(&mut rt);
    let thread = rt.state.asks.answers["answer:1"].thread;
    offer(&mut rt, &out, thread, options("sonnet", "low"));

    // Kept in settings, without the mode.
    let kept = rt
        .state
        .prefs
        .settings()
        .agent(CLAUDE_CODE_ID)
        .unwrap()
        .offered
        .clone();
    assert_eq!(
        kept.models,
        [Offer::new("sonnet", "Sonnet"), Offer::new("opus", "Opus")]
    );
    assert_eq!(
        kept.efforts,
        [Offer::new("low", "Low"), Offer::new("high", "High")]
    );

    open_settings(&mut rt);
    assert_eq!(label(&rt, "settings-pick-model"), "Model: Default (Sonnet)");
    assert_eq!(label(&rt, "settings-pick-effort"), "Effort: Default (Low)");
    rt.click("settings-pick-effort");
    settle(&mut rt);
    rt.resolve_popup(Some("high")).expect("picked");
    settle(&mut rt);
    // The running link hears at once.
    assert_eq!(
        picks(&sent).last(),
        Some(&Pick {
            model: None,
            effort: Some("high".into()),
            ..Pick::default()
        })
    );
    assert_eq!(label(&rt, "settings-pick-effort"), "Effort: High");

    // A model with no effort setting: the effort picker goes.
    offer(
        &mut rt,
        &out,
        thread,
        vec![select(
            "model",
            "Model",
            "opus",
            &[("opus", "Opus")],
            OptionKind::Model,
        )],
    );
    assert!(rt.find("settings-pick-effort").is_none());
    assert_eq!(label(&rt, "settings-pick-model"), "Model: Default (Opus)");
}

#[test]
fn an_agent_that_offers_nothing_says_so() {
    let (mut rt, _, out) = app("Trip\n");
    ask(&mut rt);
    let thread = rt.state.asks.answers["answer:1"].thread;
    offer(&mut rt, &out, thread, Vec::new());
    open_settings(&mut rt);
    assert!(rt.find("settings-pick-model").is_none());
    let line = none_line(&rt);
    assert!(line.contains("doesn't offer a choice"), "{line}");
}

#[test]
fn a_pick_the_agent_no_longer_offers_is_named_and_left_to_the_agent() {
    let (mut rt, _, _) = app("Trip\n");
    rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut(CLAUDE_CODE_ID).unwrap();
        a.model = Some("claude-old".into());
        a.offered.models = vec![Offer::new("sonnet", "Sonnet")];
        s.apply_settings();
    });
    open_settings(&mut rt);
    assert_eq!(label(&rt, "settings-pick-model"), "Model: claude-old");
    assert!(rt.find("settings-pick-gone").is_some());
}

#[test]
fn the_agent_window_picks_for_the_answer_it_follows_up() {
    let (mut rt, sent, out) = app("Trip\n");
    ask(&mut rt);
    let thread = rt.state.asks.answers["answer:1"].thread;
    offer(&mut rt, &out, thread, options("sonnet", "low"));

    rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Answer("answer:1".into()),
            tx,
        )
    });
    settle(&mut rt);
    assert_eq!(
        label(&rt, "agent-window-pick-model"),
        "Model: Default (Sonnet)"
    );
    rt.click("agent-window-pick-model");
    settle(&mut rt);
    rt.resolve_popup(Some("opus")).expect("picked");
    settle(&mut rt);
    assert_eq!(
        picks(&sent).last(),
        Some(&Pick {
            model: Some("opus".into()),
            effort: None,
            ..Pick::default()
        }),
        "the follow-up's turn sets it"
    );
    // The window shows the choice, and the agent keeps it.
    assert_eq!(label(&rt, "agent-window-pick-model"), "Model: Opus");
    assert_eq!(
        rt.state
            .prefs
            .settings()
            .agent(CLAUDE_CODE_ID)
            .unwrap()
            .model
            .as_deref(),
        Some("opus"),
        "remembered for the agent"
    );
    // The agent moved: the window follows the session.
    offer(&mut rt, &out, thread, options("opus", "high"));
    assert_eq!(
        label(&rt, "agent-window-pick-effort"),
        "Effort: Default (High)"
    );
}

#[test]
fn a_new_ask_in_the_window_picks_for_the_default_agent() {
    let (mut rt, _, _) = app("Trip\n\nWhat to pack?\n");
    rt.update(|s, _| {
        let a = s.prefs.file.settings.agent_mut(CLAUDE_CODE_ID).unwrap();
        a.offered.models = vec![Offer::new("sonnet", "Sonnet")];
    });
    rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Line(0),
            tx,
        )
    });
    settle(&mut rt);
    assert_eq!(label(&rt, "agent-window-pick-model"), "Model: Default");
    // No efforts known: no effort button.
    assert!(rt.find("agent-window-pick-effort").is_none());
}

#[test]
fn an_agents_own_default_value_isnt_offered_twice() {
    let (mut rt, _, out) = app("Trip\n");
    ask(&mut rt);
    let thread = rt.state.asks.answers["answer:1"].thread;
    offer(
        &mut rt,
        &out,
        thread,
        vec![select(
            "model",
            "Model",
            "default",
            &[("default", "Default (recommended)"), ("opus", "Opus")],
            OptionKind::Model,
        )],
    );
    open_settings(&mut rt);
    assert_eq!(label(&rt, "settings-pick-model"), "Model: Default");
    rt.click("settings-pick-model");
    settle(&mut rt);
    assert_eq!(
        menu_ids(&rt),
        [(DEFAULT.to_owned(), true), ("opus".to_owned(), false)]
    );
    let _ = rt.resolve_popup(None);
}

#[test]
fn labels_say_what_is_picked_or_what_the_agent_has() {
    let mut c = Choice {
        kind: OptionKind::Model,
        values: vec![Offer::new("a", "Alpha"), Offer::new("b", "Beta")],
        picked: None,
        now: None,
    };
    assert_eq!(c.label(), "Default");
    c.now = Some("b".into());
    assert_eq!(c.label(), "Default (Beta)");
    c.now = Some("zzz".into());
    assert_eq!(c.label(), "Default");
    c.picked = Some("a".into());
    assert_eq!(c.label(), "Alpha");
    assert!(!c.unavailable());
    c.picked = Some("gone".into());
    assert_eq!(c.label(), "gone");
    assert!(c.unavailable());
    assert_eq!(c.title(), "Model");
}

#[test]
fn a_window_opened_by_picking_an_agent_with_at_picks_for_that_agent() {
    let (mut rt, _, _) = app("Trip\n\nWhat to pack?\n");
    rt.update(|s, _| {
        if let Some(a) = s.prefs.file.settings.agent_mut(CLAUDE_CODE_ID) {
            a.offered.models = vec![Offer::new("sonnet", "Sonnet")];
        }
        let codex = mm_settings::preset(mm_settings::presets::CODEX_ID)
            .expect("Codex is a ready-made agent")
            .agent();
        let id = s.prefs.file.settings.add_preset(codex);
        if let Some(a) = s.prefs.file.settings.agent_mut(&id) {
            a.offered.models = vec![Offer::new("gpt-5", "GPT-5")];
        }
        s.apply_settings();
    });
    rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Mention(0, mm_settings::presets::CODEX_ID.into()),
            tx,
        )
    });
    settle(&mut rt);
    rt.click("agent-window-pick-model");
    settle(&mut rt);
    rt.resolve_popup(Some("gpt-5")).expect("picked");
    settle(&mut rt);
    let settings = rt.state.prefs.settings();
    assert_eq!(
        settings
            .agent(mm_settings::presets::CODEX_ID)
            .unwrap()
            .model
            .as_deref(),
        Some("gpt-5"),
        "Codex keeps the pick"
    );
    assert_eq!(
        settings.agent(CLAUDE_CODE_ID).unwrap().model,
        None,
        "the default agent is left alone"
    );
}

/// What the agent window's buttons show, from the shortest the row gets to the longest.
#[derive(Clone, Copy, Debug)]
enum Values {
    /// As it opens before any choice: Default, Default and Full access.
    Defaults,
    /// A long model name, Extra high and Supervised.
    Longest,
    /// As `Longest`, from a session whose modes mindmirror can't guard, so the note under the
    /// buttons shows too.
    Unguarded,
    /// A model name with no space, too long for a whole line: it is cut short with "…".
    Unbroken,
}

const LONG_MODEL: &str = "Opus 4.5 with a 1M token context window (beta)";
/// A name too long for a whole line, with no space to wrap at: the button cuts it short.
const UNBROKEN_MODEL: &str = "Opus-4.5-with-a-1M-token-context-window-for-very-long-sessions-in-big-repositories-and-notes-that-never-end-and-keep-going-for-ever-and-ever";

fn show_values(s: &mut State, values: Values) {
    let a = s
        .prefs
        .file
        .settings
        .agent_mut(CLAUDE_CODE_ID)
        .expect("Claude Code is set up");
    a.offered.models = vec![
        Offer::new("sonnet", "Sonnet"),
        Offer::new("opus-1m", LONG_MODEL),
        Offer::new("unbroken", UNBROKEN_MODEL),
    ];
    a.offered.efforts = vec![Offer::new("low", "Low"), Offer::new("xhigh", "Extra high")];
    if !matches!(values, Values::Defaults) {
        a.model = Some("opus-1m".into());
        a.effort = Some("xhigh".into());
        a.access = mm_settings::Access::Supervised;
    }
    if matches!(values, Values::Unbroken) {
        a.model = Some("unbroken".into());
    }
    if matches!(values, Values::Unguarded) {
        let options = vec![
            select(
                "model",
                "Model",
                "opus-1m",
                &[("sonnet", "Sonnet"), ("opus-1m", LONG_MODEL)],
                OptionKind::Model,
            ),
            select(
                "effort",
                "Effort",
                "xhigh",
                &[("low", "Low"), ("xhigh", "Extra high")],
                OptionKind::Effort,
            ),
            select(
                "mode",
                "Mode",
                "yolo",
                &[("yolo", "Yolo")],
                OptionKind::Mode,
            ),
        ];
        s.asks.offered.insert(CLAUDE_CODE_ID.into(), options);
    }
    s.apply_picks();
}

/// Every element of the agent window, the picker row's buttons, their text and the note under
/// them included, lies inside the window's own rectangle.
fn assert_inside_the_window(rt: &Runtime<State>, what: &str) {
    let elements = rt.elements();
    let window = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("agent-window"))
        .unwrap_or_else(|| panic!("{what}: the window is open"));
    let [x, y, w, h] = window.rect;
    let inside = format!("{}/", window.path);
    let mut checked = 0;
    for e in elements.iter().filter(|e| e.path.starts_with(&inside)) {
        let [ex, ey, ew, eh] = e.rect;
        let slack = 0.5;
        assert!(
            ex >= x - slack
                && ey >= y - slack
                && ex + ew <= x + w + slack
                && ey + eh <= y + h + slack,
            "{what}: {} at {:?} runs past the window at {:?}",
            e.path,
            e.rect,
            window.rect
        );
        checked += 1;
    }
    assert!(checked > 10, "{what}: only {checked} elements checked");
    for key in [
        "agent-window-pick-model",
        "agent-window-pick-effort",
        "agent-window-pick-access",
    ] {
        assert!(
            elements.iter().any(|e| e.key.as_deref() == Some(key)),
            "{what}: {key} is shown"
        );
    }
}

#[test]
fn the_agent_windows_picker_row_never_runs_past_the_window() {
    let shown = [
        Values::Defaults,
        Values::Longest,
        Values::Unguarded,
        Values::Unbroken,
    ];
    for values in shown {
        for dark in [false, true] {
            for scale in [1.0, 2.0] {
                for zoom in crate::zoom::STEPS {
                    let env = Env {
                        system_dark: dark,
                        scale,
                    };
                    let (mut rt, _, _) = app_with("Trip\n\nWhat to pack?\n", env);
                    rt.update(|s, tx| {
                        s.dark = Some(dark);
                        show_values(s, values);
                        while s.zoom.level() < zoom - 1e-3 && s.zoom.zoom_in() {}
                        while s.zoom.level() > zoom + 1e-3 && s.zoom.zoom_out() {}
                        // Near the window's right edge too, where it is pushed back inside.
                        s.open_agent_window(
                            rune::PointerPress { x: 900.0, y: 200.0 },
                            Target::Line(0),
                            tx,
                        );
                    });
                    settle(&mut rt);
                    let what = format!("{values:?}, dark {dark}, scale {scale}, zoom {zoom}");
                    assert_inside_the_window(&rt, &what);
                    if matches!(values, Values::Longest | Values::Unguarded) {
                        assert_eq!(
                            label(&rt, "agent-window-pick-model"),
                            format!("Model: {LONG_MODEL}"),
                            "{what}: a value cut short is still named in full"
                        );
                        assert_eq!(label(&rt, "agent-window-pick-access"), "Access: Supervised");
                    }
                    if matches!(values, Values::Unbroken) {
                        assert_eq!(
                            label(&rt, "agent-window-pick-model"),
                            format!("Model: {UNBROKEN_MODEL}"),
                            "{what}: a value cut short is still named in full"
                        );
                    }
                    if matches!(values, Values::Unguarded) {
                        assert!(
                            rt.find("agent-window-pick-unguarded").is_some(),
                            "{what}: the note is shown"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn model_effort_and_access_are_one_small_line_under_the_text_box() {
    let (mut rt, _, _) = app("Trip\n");
    rt.update(|s, tx| {
        show_values(s, Values::Defaults);
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Line(0),
            tx,
        );
    });
    settle(&mut rt);
    let rect_of = |key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("{key} is shown"))
    };
    let field = rect_of("box");
    let (model, effort, access) = (
        rect_of("agent-window-pick-model"),
        rect_of("agent-window-pick-effort"),
        rect_of("agent-window-pick-access"),
    );
    for (name, r) in [("Model", model), ("Effort", effort), ("Access", access)] {
        assert!(
            r[1] >= field[1] + field[3],
            "{name} is under the text box: {r:?} vs {field:?}"
        );
        assert!(r[3] <= 20.0, "{name} is a small line, not a pill: {r:?}");
    }
    assert_eq!(model[1], effort[1], "Model and Effort on one line");
    assert_eq!(effort[1], access[1], "Access on the same line");
    assert_eq!(
        label(&rt, "agent-window-pick-access"),
        "Access: Full access"
    );
    // Each still opens its own choices.
    rt.click("agent-window-pick-access");
    settle(&mut rt);
    assert_eq!(
        menu_ids(&rt),
        [("full".to_owned(), true), ("supervised".to_owned(), false)]
    );
    rt.resolve_popup(Some("supervised")).expect("picked");
    settle(&mut rt);
    assert_eq!(label(&rt, "agent-window-pick-access"), "Access: Supervised");
    rt.click("agent-window-pick-effort");
    settle(&mut rt);
    rt.resolve_popup(Some("xhigh")).expect("picked");
    settle(&mut rt);
    assert_eq!(label(&rt, "agent-window-pick-effort"), "Effort: Extra high");
}

#[test]
fn the_window_on_a_card_has_the_same_line_and_its_picks_reach_the_turn() {
    let card = r#"{"version": "1.0", "createSurface": {"surfaceId": "coin", "components": [{"id": "root", "component": "Text", "text": "Heads"}]}}"#;
    let (mut rt, sent, _) = app(&format!("Trip\n\n```a2ui\n{card}\n```\n"));
    rt.update(|s, tx| {
        let note = s.notes.open_mut();
        note.ui.sync(&note.editor);
        show_values(s, Values::Defaults);
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Card("coin".into()),
            tx,
        );
    });
    settle(&mut rt);
    let tops: Vec<f32> = ["model", "effort", "access"]
        .map(|k| format!("agent-window-pick-{k}"))
        .iter()
        .map(|key| {
            let found = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key));
            found.unwrap_or_else(|| panic!("{key} is shown")).rect[1]
        })
        .collect();
    assert!(tops.iter().all(|y| *y == tops[0]), "one line: {tops:?}");
    rt.click("agent-window-pick-effort");
    settle(&mut rt);
    rt.resolve_popup(Some("xhigh")).expect("picked");
    settle(&mut rt);
    assert_eq!(label(&rt, "agent-window-pick-effort"), "Effort: Extra high");
    rt.update(|s, _| assert!(s.ask_card("coin", "Count the flips")));
    settle(&mut rt);
    assert_eq!(
        picks(&sent).last().and_then(|p| p.effort.clone()),
        Some("xhigh".into())
    );
    assert!(
        sent.borrow()
            .iter()
            .any(|m| matches!(m, ToAgent::Ask { .. }))
    );
}

#[test]
fn names_from_an_agent_are_shown_as_one_line_of_plain_text() {
    let c = Choice {
        kind: OptionKind::Model,
        values: vec![
            Offer::new("a", "Opus\n4.5\u{202e}gnol\u{200b}"),
            Offer::new("b", "\u{202e}\u{200b}\n"),
        ],
        picked: Some("a".into()),
        now: None,
    };
    assert_eq!(
        c.label(),
        "Opus 4.5gnol",
        "no line break, reversal or hidden character"
    );
    let names: Vec<String> = c
        .menu()
        .entries()
        .iter()
        .filter_map(|e| match e {
            PopupEntry::Item(i) => Some(i.title().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        ["Default", "Opus 4.5gnol", "b"],
        "an empty name shows its id"
    );
    let gone = Choice {
        picked: Some("\u{202e}\n".into()),
        ..c
    };
    assert_eq!(gone.label(), "Unnamed", "nothing visible left");
}
