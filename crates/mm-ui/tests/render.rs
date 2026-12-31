//! Drawing surfaces headless with `rune::Runtime`: every component, missing parts, user input,
//! button events, links and images.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crate::common::gallery::{SURFACE, fixtures};
use crate::common::page::{Page, Rng, a11y, k, model, settle, typ, ui_of};
use crate::common::*;
use mm_ui::render::{self, FileImages, Look, MAX_TEMPLATE_ITEMS, UiEvent, UiState, resolve_image};
use mm_ui::{Limits, parse_ui_show};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, col};
use serde_json::{Value, json};

struct S {
    ui: UiState,
    dark: bool,
    note_dir: Option<PathBuf>,
    images: Option<Rc<FileImages>>,
}

impl Page for S {
    const SETTLE_FRAMES: usize = 8;

    fn ui(&self) -> &UiState {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut UiState {
        &mut self.ui
    }
}

fn view(s: &S, _: &mut Cx<S>) -> El {
    let mut look = Look::new(s.dark);
    if let Some(d) = &s.note_dir {
        look = look.note_dir(d.clone());
    }
    if let Some(i) = &s.images {
        look = look.images(i.clone());
    }
    col()
        .key("page")
        .w_full()
        .h_full()
        .padding(16.0)
        .child(render::surface(&s.ui, SURFACE, &look, ui_of::<S>))
}

fn runtime(payload: Value) -> Runtime<S> {
    runtime_with(payload, None)
}

fn runtime_with(payload: Value, note_dir: Option<PathBuf>) -> Runtime<S> {
    let mut ui = UiState::new(Limits::default());
    ui.apply(&agent(), &parse(payload))
        .expect("fixture applies");
    let images = note_dir
        .as_ref()
        .map(|_| Rc::new(FileImages::new(Arc::new(|| {}))));
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let mut rt = Runtime::new(
        S {
            ui,
            dark: false,
            note_dir,
            images,
        },
        view,
        (720.0, 900.0),
        env,
    );
    settle(&mut rt);
    rt
}

fn agent_sends(rt: &mut Runtime<S>, payload: Value) {
    let p = parse(payload);
    rt.state.ui.apply(&agent(), &p).expect("payload applies");
    rt.invalidate();
    settle(rt);
}

fn data(path: &str, value: Value) -> Value {
    json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": path, "value": value}})
}

fn click(rt: &mut Runtime<S>, key: &str) {
    rt.click(key);
    settle(rt);
}

/// Clicks the editable box of a labelled field: the bottom strip of the field.
fn click_field(rt: &mut Runtime<S>, key: &str) {
    let r = rt
        .presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
        .0;
    let (x, y) = (r[0] + r[2] - 24.0, r[1] + r[3] - 12.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

// ---------------------------------------------------------------------------------------------
// Every component draws
// ---------------------------------------------------------------------------------------------

/// Ids each fixture draws under their own key. A Button's Text or Icon child becomes the
/// button's label, so it has no key of its own.
fn drawn_ids(payload: &Value) -> Vec<String> {
    let comps = payload["createSurface"]["components"].as_array().unwrap();
    let labels: Vec<&str> = comps
        .iter()
        .filter(|c| c["component"] == "Button")
        .filter_map(|c| c["child"].as_str())
        .collect();
    let templated: Vec<&str> = comps
        .iter()
        .filter_map(|c| c["children"]["componentId"].as_str())
        .collect();
    // Kit sections that start closed (an Accordion's, a Tab's or a Collapsible's) aren't drawn
    // until the user opens them.
    let mut hidden: Vec<&str> = Vec::new();
    for c in comps {
        let open: Vec<u64> = c["open"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let selected = c["selected"].as_u64().unwrap_or(0);
        match c["component"].as_str() {
            Some("Accordion") => {
                for (i, item) in c["items"].as_array().into_iter().flatten().enumerate() {
                    if !open.contains(&(i as u64)) {
                        hidden.extend(item["child"].as_str());
                    }
                }
            }
            Some("Tabs") => {
                for (i, tab) in c["tabs"].as_array().into_iter().flatten().enumerate() {
                    if i as u64 != selected {
                        hidden.extend(tab["child"].as_str());
                    }
                }
            }
            Some("Collapsible") if c["open"] != json!(true) => hidden.extend(c["child"].as_str()),
            Some("Dialog") | Some("Sheet") if c["open"] != json!(true) => {
                hidden.extend(c["child"].as_str());
                for a in c["actions"].as_array().into_iter().flatten() {
                    hidden.extend(a.as_str());
                }
            }
            Some("Popover") => hidden.extend(c["child"].as_str()),
            Some("HoverCard") => hidden.extend(c["card"].as_str()),
            // A Carousel shows its first slide until the user moves on.
            Some("Carousel") => {
                for ch in c["children"].as_array().into_iter().flatten().skip(1) {
                    hidden.extend(ch.as_str());
                }
            }
            _ => {}
        }
    }
    // What's inside a hidden part is hidden too.
    loop {
        let before = hidden.len();
        for c in comps {
            if c["id"].as_str().is_some_and(|id| hidden.contains(&id)) {
                let inner = c["child"].as_str().into_iter().chain(
                    c["children"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|ch| ch.as_str()),
                );
                for id in inner.collect::<Vec<_>>() {
                    if !hidden.contains(&id) {
                        hidden.push(id);
                    }
                }
            }
        }
        if hidden.len() == before {
            break;
        }
    }
    comps
        .iter()
        .filter_map(|c| c["id"].as_str())
        .filter(|id| !labels.contains(id) && !hidden.contains(id))
        .filter(|id| {
            // Template parts and what's inside them are drawn once per item, as `id@i`.
            !templated.contains(id) && !matches!(*id, "pin" | "name" | "when")
        })
        .map(String::from)
        .collect()
}

#[test]
fn every_component_in_every_fixture_is_drawn_light_and_dark() {
    for (name, payload) in fixtures() {
        if name == "image" {
            continue; // needs a note folder; see the image tests
        }
        for dark in [false, true] {
            let mut rt = runtime(payload.clone());
            rt.state.dark = dark;
            rt.invalidate();
            settle(&mut rt);
            for id in drawn_ids(&payload) {
                assert!(
                    rt.find(&k(&id)).is_some(),
                    "{name} (dark: {dark}): {id} isn't drawn"
                );
            }
        }
    }
}

#[test]
fn a_list_template_draws_one_copy_per_item() {
    let (_, payload) = fixtures().into_iter().find(|(n, _)| *n == "list").unwrap();
    let mut rt = runtime(payload);
    for i in 0..3 {
        assert!(rt.find(&k(&format!("stop@{i}"))).is_some(), "item {i}");
        assert!(rt.find(&k(&format!("name@{i}"))).is_some(), "name {i}");
    }
    assert!(rt.find(&k("stop@3")).is_none());
    assert!(a11y(&rt).contains("Tram 28"));

    // A new item from the agent adds a copy.
    agent_sends(
        &mut rt,
        data("/stops/-", json!({"name": "LX Factory", "time": "19:00"})),
    );
    assert!(rt.find(&k("stop@3")).is_some());
    assert!(a11y(&rt).contains("LX Factory"));
}

#[test]
fn a_huge_list_is_capped() {
    let n = MAX_TEMPLATE_ITEMS + 300;
    let items: Vec<Value> = (0..n).map(|i| json!(i)).collect();
    let mut rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": [
            {"id": "root", "component": "List", "children": {"componentId": "t", "path": "/items"}},
            {"id": "t", "component": "Text", "text": {"@call": "formatString", "args": {"value": "row ${/x}"}}}
        ],
        "dataModel": {"items": items, "x": 1}
    }}));
    settle(&mut rt);
    assert!(
        rt.find(&k(&format!("t@{}", MAX_TEMPLATE_ITEMS - 1)))
            .is_some()
    );
    assert!(rt.find(&k(&format!("t@{MAX_TEMPLATE_ITEMS}"))).is_none());
}

// ---------------------------------------------------------------------------------------------
// Parts that haven't arrived
// ---------------------------------------------------------------------------------------------

#[test]
fn parts_not_sent_yet_draw_nothing_and_appear_when_they_arrive() {
    let mut rt = runtime(create(
        SURFACE,
        json!([
            {"id": "root", "component": "Column", "children": ["here", "later", "box", "btn", "bound", "pic", "items"]},
            {"id": "here", "component": "Text", "text": "Here now"},
            {"id": "box", "component": "Card", "child": "inside"},
            {"id": "btn", "component": "Button", "child": "btn_label", "action": {"event": {"name": "go"}}},
            {"id": "bound", "component": "Text", "text": {"@path": "/not/yet"}},
            {"id": "pic", "component": "Image", "url": "assets/none.png"},
            {"id": "items", "component": "List", "children": {"componentId": "item", "path": "/rows"}}
        ]),
    ));
    assert!(rt.find(&k("root")).is_some());
    assert!(rt.find(&k("here")).is_some());
    for missing in ["later", "box", "btn", "bound", "pic", "item@0"] {
        assert!(
            rt.find(&k(missing)).is_none(),
            "{missing} should draw nothing"
        );
    }

    agent_sends(
        &mut rt,
        json!({"version": "1.0", "updateComponents": {"surfaceId": SURFACE, "components": [
            {"id": "later", "component": "Text", "text": "Arrived"},
            {"id": "inside", "component": "Text", "text": "In the card"},
            {"id": "btn_label", "component": "Text", "text": "Go"},
            {"id": "item", "component": "Text", "text": {"@path": "label"}}
        ]}}),
    );
    agent_sends(&mut rt, data("/not", json!({"yet": "Bound text"})));
    agent_sends(&mut rt, data("/rows", json!([{"label": "first"}])));
    for now in ["later", "box", "inside", "btn", "bound", "item@0"] {
        assert!(rt.find(&k(now)).is_some(), "{now} should draw now");
    }
    assert!(a11y(&rt).contains("Bound text"));
}

#[test]
fn a_surface_that_isnt_open_or_has_no_root_draws_an_empty_frame() {
    let mut rt = runtime(create(
        SURFACE,
        json!([{"id": "orphan", "component": "Text", "text": "No root yet"}]),
    ));
    assert!(rt.find(&format!("ui/{SURFACE}")).is_some());
    assert!(rt.find(&k("orphan")).is_none());
    rt.state.ui.remove(SURFACE);
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&k("orphan")).is_none());
}

#[test]
fn data_of_the_wrong_type_draws_nothing_rather_than_failing() {
    let rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": [
            {"id": "root", "component": "Column", "children": ["obj", "list", "ok"]},
            {"id": "obj", "component": "Text", "text": {"@path": "/thing"}},
            {"id": "list", "component": "List", "children": {"componentId": "x", "path": "/thing/name"}},
            {"id": "x", "component": "Text", "text": "item"},
            {"id": "ok", "component": "Text", "text": {"@path": "/n"}}
        ],
        "dataModel": {"thing": {"name": "an object, not text"}, "n": 3}
    }}));
    assert!(rt.find(&k("obj")).is_none());
    assert!(rt.find(&k("x@0")).is_none());
    assert!(rt.find(&k("ok")).is_some());
}

// ---------------------------------------------------------------------------------------------
// User input
// ---------------------------------------------------------------------------------------------

#[test]
fn ticking_a_checkbox_writes_the_data_model() {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "checkbox")
        .unwrap();
    let mut rt = runtime(payload);
    assert_eq!(model(&rt, "/packed/charger"), json!(false));
    click(&mut rt, &k("c1"));
    assert_eq!(model(&rt, "/packed/charger"), json!(true));
    click(&mut rt, &k("c1"));
    assert_eq!(model(&rt, "/packed/charger"), json!(false));
    // An unbound box keeps its own value and still responds.
    click(&mut rt, &k("c2"));
    assert!(
        rt.state.ui.events().is_empty(),
        "ticking sends nothing by itself"
    );
}

#[test]
fn picking_choices_writes_arrays() {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "choicepicker")
        .unwrap();
    let mut rt = runtime(payload);
    click(&mut rt, &k("pace#fast"));
    assert_eq!(model(&rt, "/pace"), json!(["fast"]));
    click(&mut rt, &k("likes#tiles"));
    assert_eq!(model(&rt, "/likes"), json!(["food", "fado", "tiles"]));
    click(&mut rt, &k("likes#food"));
    assert_eq!(model(&rt, "/likes"), json!(["fado", "tiles"]));
}

#[test]
fn typing_writes_the_data_model_and_shows_checks_after_a_change() {
    let mut rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": [
            {"id": "root", "component": "Column", "children": ["age"]},
            {"id": "age", "component": "TextField", "label": "Age", "value": {"@path": "/age"},
             "@checks": [{"condition": {"@call": "numeric", "args": {"value": {"@path": "/age"}, "min": 1, "max": 12}},
                          "message": "Between 1 and 12."}]}
        ],
        "dataModel": {"age": ""}
    }}));
    assert!(
        !a11y(&rt).contains("Between 1 and 12."),
        "no message before the user types:\n{}",
        a11y(&rt)
    );
    click_field(&mut rt, &k("age"));
    typ(&mut rt, "99");
    assert_eq!(model(&rt, "/age"), json!("99"));
    assert!(a11y(&rt).contains("Between 1 and 12."));

    // The agent changes the value: the field follows the data model.
    agent_sends(&mut rt, data("/age", json!("7")));
    assert!(a11y(&rt).contains('7'));
    assert!(!a11y(&rt).contains("Between 1 and 12."));
}

/// One `DateTimeInput` bound to `/when`, holding `value`.
fn date_field(value: &str, props: Value) -> Runtime<S> {
    let mut field = json!({"id": "root", "component": "DateTimeInput", "label": "When",
                           "value": {"@path": "/when"}});
    let (Some(field_props), Some(props)) = (field.as_object_mut(), props.as_object()) else {
        panic!("props are an object");
    };
    field_props.extend(props.clone());
    runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE, "components": [field], "dataModel": {"when": value}
    }}))
}

/// Clicks a segment, such as `month`, of the field [`date_field`] draws.
fn click_segment(rt: &mut Runtime<S>, name: &str) {
    click(rt, &format!("{}-{name}", k("root#field")));
}

fn press(rt: &mut Runtime<S>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

#[test]
fn the_first_click_on_a_date_or_time_is_enough_to_type() {
    let when = "2026-12-20T10:30:00";
    let mut rt = date_field(when, json!({"enableDate": true}));
    click_segment(&mut rt, "day");
    typ(&mut rt, "08");
    assert_eq!(model(&rt, "/when"), json!("2026-12-08"));
    let mut rt = date_field(when, json!({"enableTime": true}));
    click_segment(&mut rt, "hour");
    typ(&mut rt, "08");
    assert_eq!(model(&rt, "/when"), json!("08:30:00"));
    let mut rt = date_field(when, json!({"enableDate": true, "enableTime": true}));
    click_segment(&mut rt, "hour");
    typ(&mut rt, "08");
    assert_eq!(model(&rt, "/when"), json!("2026-12-20T08:30:00"));
}

#[test]
fn a_date_field_keeps_to_its_earliest_and_latest_date() {
    let mut rt = date_field(
        "2026-12-20",
        json!({"enableDate": true, "min": "2026-12-10", "max": "2026-12-24"}),
    );
    click_segment(&mut rt, "day");
    typ(&mut rt, "28");
    assert_eq!(
        model(&rt, "/when"),
        json!("2026-12-20"),
        "a date past the latest isn't taken"
    );
    press(&mut rt, Key::Enter);
    assert_eq!(model(&rt, "/when"), json!("2026-12-24"), "the latest is");
    press(&mut rt, Key::Up);
    assert_eq!(model(&rt, "/when"), json!("2026-12-24"), "nor stepped past");
    click_segment(&mut rt, "month");
    typ(&mut rt, "03");
    press(&mut rt, Key::Enter);
    assert_eq!(model(&rt, "/when"), json!("2026-12-10"), "nor too early");
    click_segment(&mut rt, "day");
    typ(&mut rt, "15");
    assert_eq!(model(&rt, "/when"), json!("2026-12-15"));
}

#[test]
fn a_time_field_keeps_to_its_earliest_and_latest_time() {
    // A date with the time doesn't matter to a time field.
    let mut rt = date_field(
        "10:30:00",
        json!({"enableTime": true, "min": "09:00", "max": "2026-12-24T17:30:00Z"}),
    );
    click_segment(&mut rt, "hour");
    typ(&mut rt, "19");
    press(&mut rt, Key::Enter);
    assert_eq!(model(&rt, "/when"), json!("17:30:00"));
    click_segment(&mut rt, "hour");
    typ(&mut rt, "07");
    press(&mut rt, Key::Enter);
    assert_eq!(model(&rt, "/when"), json!("09:00:00"));
}

#[test]
fn a_date_and_time_field_takes_in_the_whole_of_a_day_it_ends_on() {
    let both = |min: &str, max: &str| {
        date_field(
            "2026-12-24T10:30:00",
            json!({"enableDate": true, "enableTime": true, "min": min, "max": max}),
        )
    };
    let mut rt = both("2026-12-24", "2026-12-24");
    click_segment(&mut rt, "hour");
    typ(&mut rt, "22");
    assert_eq!(
        model(&rt, "/when"),
        json!("2026-12-24T22:30:00"),
        "late on the last day"
    );
    click_segment(&mut rt, "day");
    press(&mut rt, Key::Up);
    assert_eq!(model(&rt, "/when"), json!("2026-12-24T23:59:00"));
    press(&mut rt, Key::Down);
    assert_eq!(model(&rt, "/when"), json!("2026-12-24T00:00:00"));
    let mut rt = both("2026-12-24T09:00", "2026-12-24T17:00");
    click_segment(&mut rt, "hour");
    typ(&mut rt, "22");
    press(&mut rt, Key::Enter);
    assert_eq!(model(&rt, "/when"), json!("2026-12-24T17:00:00"));
}

#[test]
fn a_date_fields_bounds_can_come_from_the_data_model_and_change() {
    let mut rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": [{"id": "root", "component": "DateTimeInput", "label": "Until",
            "enableDate": true, "value": {"@path": "/when"}, "min": {"@path": "/from"}}],
        "dataModel": {"when": "2026-12-20", "from": "2026-12-18"}
    }}));
    click_segment(&mut rt, "day");
    typ(&mut rt, "11");
    press(&mut rt, Key::Enter);
    assert_eq!(model(&rt, "/when"), json!("2026-12-18"));
    agent_sends(&mut rt, data("/from", json!("2026-12-01")));
    click_segment(&mut rt, "day");
    typ(&mut rt, "11");
    assert_eq!(model(&rt, "/when"), json!("2026-12-11"));
}

#[test]
fn bounds_that_say_nothing_leave_a_date_field_free() {
    for (what, min, max) in [
        (
            "the wrong way round",
            json!("2026-12-24"),
            json!("2026-12-10"),
        ),
        (
            "not dates",
            json!({"@path": "/gone"}),
            json!({"@path": "/when/x"}),
        ),
        ("times for a date", json!("09:00"), json!("10:00")),
    ] {
        let mut rt = date_field(
            "2026-12-20",
            json!({"enableDate": true, "min": min, "max": max}),
        );
        click_segment(&mut rt, "day");
        typ(&mut rt, "28");
        assert_eq!(model(&rt, "/when"), json!("2026-12-28"), "{what}");
    }
}

#[test]
fn dragging_a_slider_writes_a_number() {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "slider")
        .unwrap();
    let mut rt = runtime(payload);
    let key = k("budget#slider");
    let r = rt.presented(&key).expect("slider drawn").0;
    let (x, y) = (r[0] + r[2] * 0.9, r[1] + r[3] * 0.5);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    let v = model(&rt, "/budget").as_f64().expect("a number");
    assert!(v > 1500.0 && v <= 2000.0, "budget is {v}");
    assert_eq!(v % 50.0, 0.0, "40 steps of 50");
}

// ---------------------------------------------------------------------------------------------
// Buttons, events and links
// ---------------------------------------------------------------------------------------------

#[test]
fn a_press_queues_the_action_with_context_read_at_the_press() {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "button")
        .unwrap();
    let mut rt = runtime(payload);
    for _ in 0..5 {
        settle(&mut rt);
    }
    assert!(
        rt.state.ui.events().is_empty(),
        "drawing alone sends nothing"
    );

    agent_sends(&mut rt, data("/items/-", json!("umbrella")));
    click(&mut rt, &k("save"));
    let events = rt.state.ui.take_events();
    assert_eq!(
        events,
        vec![UiEvent::Action {
            surface_id: SURFACE.into(),
            agent: agent(),
            component_id: "save".into(),
            name: "save".into(),
            user_message: None,
            context: json!({"items": ["passport", "charger", "umbrella"]})
                .as_object()
                .unwrap()
                .clone(),
            data_model: None,
        }]
    );
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn send_data_model_attaches_the_whole_model() {
    let mut rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "sendDataModel": true,
        "components": [
            {"id": "root", "component": "Button", "child": "t",
             "action": {"event": {"name": "done", "userMessage": {"@call": "formatString", "args": {"value": "Done with ${/n}"}}}}},
            {"id": "t", "component": "Text", "text": "Done"}
        ],
        "dataModel": {"n": "packing"}
    }}));
    click(&mut rt, &k("root"));
    match rt.state.ui.take_events().as_slice() {
        [
            UiEvent::Action {
                data_model,
                user_message,
                ..
            },
        ] => {
            assert_eq!(data_model.as_ref(), Some(&json!({"n": "packing"})));
            assert_eq!(user_message.as_deref(), Some("Done with packing"));
        }
        other => panic!("expected one action, got {other:?}"),
    }
}

#[test]
fn a_button_whose_checks_fail_does_nothing() {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "button")
        .unwrap();
    let mut rt = runtime(payload);
    click(&mut rt, &k("send"));
    assert!(rt.state.ui.events().is_empty());
    agent_sends(&mut rt, data("/email", json!("sam@example.com")));
    click(&mut rt, &k("send"));
    assert!(matches!(
        rt.state.ui.take_events().as_slice(),
        [UiEvent::Action { name, .. }] if name == "send"
    ));
}

#[test]
fn open_url_is_only_an_event_and_only_for_web_and_mail_addresses() {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "button")
        .unwrap();
    let mut rt = runtime(payload);
    click(&mut rt, &k("link"));
    assert_eq!(
        rt.state.ui.take_events(),
        vec![UiEvent::OpenUrl {
            surface_id: SURFACE.into(),
            component_id: "link".into(),
            url: "https://example.com/hotel".into()
        }]
    );

    // An address from the data model is checked at the press, whatever it says.
    let mut rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": [
            {"id": "root", "component": "Button", "child": "t",
             "action": {"functionCall": {"@call": "openUrl", "args": {"url": {"@path": "/url"}}}}},
            {"id": "t", "component": "Text", "text": "Open"}
        ],
        "dataModel": {"url": "javascript:alert(1)"}
    }}));
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,hi",
        "https:///nohost",
        "ftp://example.com",
        "",
    ] {
        agent_sends(&mut rt, data("/url", json!(bad)));
        click(&mut rt, &k("root"));
        assert!(
            rt.state.ui.take_events().is_empty(),
            "{bad:?} must not become a link"
        );
    }
    for good in ["mailto:sam@example.com", "http://example.com/a?b=c"] {
        agent_sends(&mut rt, data("/url", json!(good)));
        click(&mut rt, &k("root"));
        assert!(
            matches!(rt.state.ui.take_events().as_slice(), [UiEvent::OpenUrl { url, .. }] if url == good),
            "{good} is allowed"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------------------------

/// A note folder with `assets/pic.png`, and a PNG outside it.
fn note_folder(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("mm-ui-render-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let note = root.join("note");
    std::fs::create_dir_all(note.join("assets")).unwrap();
    let (w, h, rgba) = crate::common::gallery::harbour_rgba();
    let png = rune::Pixels::from_rgba(w, h, rgba).to_png().unwrap();
    std::fs::write(note.join("assets/pic.png"), &png).unwrap();
    let outside = root.join("secret.png");
    std::fs::write(&outside, &png).unwrap();
    (note, outside)
}

fn image_runtime(note: &Path, url: Value) -> Runtime<S> {
    let mut rt = runtime_with(
        json!({"version": "1.0", "createSurface": {
            "surfaceId": SURFACE,
            "components": [
                {"id": "root", "component": "Column", "children": ["pic"]},
                {"id": "pic", "component": "Image", "url": url}
            ],
            "dataModel": {"p": "assets/pic.png"}
        }}),
        Some(note.to_path_buf()),
    );
    if let Ok(path) = resolve_image(Some(note), "assets/pic.png") {
        rt.state.images.as_ref().unwrap().load_now(&path);
    }
    settle(&mut rt);
    rt
}

#[test]
fn an_image_in_the_note_folder_is_drawn() {
    let (note, _) = note_folder("ok");
    let rt = image_runtime(&note, json!("assets/pic.png"));
    assert!(rt.find(&k("pic")).is_some());
    let rt = image_runtime(&note, json!({"@path": "/p"}));
    assert!(rt.find(&k("pic")).is_some());
}

#[test]
fn an_image_from_data_outside_the_folder_is_not_drawn() {
    let (note, outside) = note_folder("escape");
    let mut rt = image_runtime(&note, json!({"@path": "/p"}));
    for bad in [
        "../secret.png".to_string(),
        outside.display().to_string(),
        "assets/../../secret.png".to_string(),
        "file:///etc/passwd".to_string(),
        "https://example.com/x.png".to_string(),
        "assets".to_string(),
    ] {
        agent_sends(&mut rt, data("/p", json!(bad)));
        assert!(rt.find(&k("pic")).is_none(), "{bad} must not be drawn");
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_out_of_the_folder_is_not_drawn() {
    let (note, outside) = note_folder("symlink");
    std::os::unix::fs::symlink(&outside, note.join("assets/link.png")).unwrap();
    std::os::unix::fs::symlink(note.parent().unwrap(), note.join("up")).unwrap();
    let rt = image_runtime(&note, json!("assets/link.png"));
    assert!(rt.find(&k("pic")).is_none());
    let rt = image_runtime(&note, json!("up/secret.png"));
    assert!(rt.find(&k("pic")).is_none());
    // A symlink that stays inside is fine.
    std::os::unix::fs::symlink(note.join("assets/pic.png"), note.join("inside.png")).unwrap();
    assert!(resolve_image(Some(&note), "inside.png").is_ok());
}

#[test]
fn an_unsaved_note_draws_no_images() {
    let rt = runtime(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": [{"id": "root", "component": "Image", "url": "assets/pic.png"}]
    }}));
    assert!(rt.find(&k("root")).is_none());
}

#[test]
fn every_fixture_parses() {
    for (name, payload) in fixtures() {
        assert!(
            parse_ui_show(&payload, &Limits::default()).is_ok(),
            "{name} doesn't parse"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Garbage data
// ---------------------------------------------------------------------------------------------

impl Rng {
    /// A random data model: the gallery's keys holding values of every shape.
    fn value(&mut self, depth: u32) -> Value {
        match self.below(if depth > 2 { 6 } else { 8 }) {
            0 => Value::Null,
            1 => json!(self.below(2) == 0),
            2 => json!(self.below(5000) as f64 - 2500.5),
            3 => json!(
                [
                    "",
                    "x",
                    "../a.png",
                    "javascript:x",
                    "2027-13-40",
                    "08:61",
                    "fast",
                    "  "
                ][self.below(8) as usize]
            ),
            4 => json!("é".repeat(self.below(40) as usize)),
            5 => json!(1e300),
            6 => Value::Array((0..self.below(4)).map(|_| self.value(depth + 1)).collect()),
            _ => {
                let keys = [
                    "items", "packed", "pace", "likes", "name", "notes", "pin", "people", "budget",
                    "days", "leave", "train", "checkin", "stops", "email", "left", "time",
                ];
                let mut m = serde_json::Map::new();
                for _ in 0..self.below(6) {
                    m.insert(
                        keys[self.below(keys.len() as u64) as usize].into(),
                        self.value(depth + 1),
                    );
                }
                Value::Object(m)
            }
        }
    }
}

#[test]
fn random_data_models_never_break_drawing_or_presses() {
    let mut rng = Rng(7);
    for (name, payload) in fixtures() {
        if name == "image" {
            continue;
        }
        let mut rt = runtime(payload.clone());
        for _ in 0..6 {
            let mut v = rng.value(0);
            if !v.is_object() {
                v = json!({"items": v});
            }
            agent_sends(&mut rt, data("/", v));
            for id in drawn_ids(&payload) {
                if rt.find(&k(&id)).is_some() {
                    let _ = rt.try_click(&k(&id));
                }
            }
            settle(&mut rt);
            let _ = rt.state.ui.take_events();
        }
    }
}
