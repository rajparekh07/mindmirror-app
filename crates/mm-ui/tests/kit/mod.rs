//! mindmirror's component kit: every spec's example works, bad input is refused with a clear
//! message, and each component responds to the user the way it says.

use crate::common::gallery::{KIT_SCENES, SURFACE, fixtures};
use crate::common::page::{Page, a11y, k, model, rect, settle, typ, ui_of};
use crate::common::*;
use mm_ui::kit::{KIT, KitKind, MAX_GROUP_BUTTONS, MAX_OPTIONS};
use mm_ui::render::{self, Look, UiEvent, UiState};
use mm_ui::{BASIC_CATALOG_ID, ErrorCode, Kind, Limits, NoteSurfaces, parse_ui_show};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, PopupEntry, Runtime, col};
use serde_json::{Value, json};

mod agent;
mod bad_input;
mod charts;
mod data;
mod display;
mod forms;
mod inputs;
mod labels_and_fit;
mod layout;
mod nav;
mod overlay;
mod pickers;
mod specs;

fn one(c: Value) -> Value {
    let mut c = c;
    c["id"] = json!("root");
    create("s", json!([c]))
}

fn opts(n: usize) -> Value {
    Value::Array(
        (0..n)
            .map(|i| json!({"label": format!("Option {i}"), "value": format!("o{i}")}))
            .collect(),
    )
}

struct S {
    ui: UiState,
    dark: bool,
    /// Draws the surface as narrow as a margin card.
    narrow: bool,
    /// The note's zoom.
    zoom: f32,
    /// Draws the surface as a card in the page this wide, its look told so.
    wide: Option<f32>,
}

impl Page for S {
    const SETTLE_FRAMES: usize = 60;

    fn ui(&self) -> &UiState {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut UiState {
        &mut self.ui
    }
}

/// The page: the agent's surface, then a stand-in for one of mindmirror's own permission cards
/// right under it, which nothing the agent draws may cover.
fn view(s: &S, _: &mut Cx<S>) -> El {
    let mut look = Look::new(s.dark).zoomed(s.zoom);
    if let Some(w) = s.wide {
        look = look.width(w);
    }
    col()
        .key("page")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(0.0)
        .child({
            let surface = render::surface(&s.ui, SURFACE, &look, ui_of::<S>);
            if s.narrow {
                col().w(236.0).child(surface)
            } else if let Some(w) = s.wide {
                col().w(w).child(surface)
            } else {
                surface
            }
        })
        .child(
            col()
                .key("permission-card")
                .w_full()
                .h(120.0)
                .role("group")
                .label("Allow the agent to edit this note?"),
        )
}

fn runtime(payload: Value) -> Runtime<S> {
    let mut ui = UiState::new(Limits::default());
    ui.name_agent(&agent(), "Claude");
    ui.apply(&agent(), &parse(payload)).expect("applies");
    let mut rt = Runtime::new(
        S {
            ui,
            dark: false,
            narrow: false,
            zoom: 1.0,
            wide: None,
        },
        view,
        (720.0, 900.0),
        Env {
            system_dark: false,
            scale: 2.0,
        },
    );
    settle(&mut rt);
    rt
}

fn scene(name: &str) -> Runtime<S> {
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("fixture {name}"));
    runtime(payload)
}

fn click(rt: &mut Runtime<S>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is drawn");
    rt.click(key);
    settle(rt);
}

fn surface_of(components: Value, data: Value) -> Value {
    json!({"version": "1.0", "createSurface": {"surfaceId": SURFACE, "components": components, "dataModel": data}})
}

/// Rects are `[x, y, width, height]`; `inner` lies wholly inside `outer`.
fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.5
        && inner[1] >= outer[1] - 0.5
        && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
        && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
}

/// The events queued so far, as `name:value`.
fn picks(rt: &mut Runtime<S>) -> Vec<String> {
    rt.state
        .ui
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            UiEvent::Action { name, context, .. } => Some(format!(
                "{name}:{}",
                context
                    .get("value")
                    .map(|v| v
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| v.to_string()))
                    .unwrap_or_default()
            )),
            _ => None,
        })
        .collect()
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] - 0.5
        && b[0] < a[0] + a[2] - 0.5
        && a[1] < b[1] + b[3] - 0.5
        && b[1] < a[1] + a[3] - 0.5
}

/// Presses at window point `(x, y)`, as a user's click would land.
fn click_at(rt: &mut Runtime<S>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

/// 40 Buttons in a Column, for boxes too small to hold them.
fn tall_column() -> Vec<Value> {
    let mut v = vec![json!({"id": "tall", "component": "Column",
        "children": (0..40).map(|i| format!("b{i}")).collect::<Vec<_>>()})];
    for i in 0..40 {
        v.push(
            json!({"id": format!("b{i}"), "component": "Button", "child": format!("t{i}"),
            "action": {"event": {"name": format!("press{i}")}}}),
        );
        v.push(json!({"id": format!("t{i}"), "component": "Text", "text": format!("Row {i}")}));
    }
    v
}

/// Every control the agent drew lies inside its surface, and the surface is clear of the
/// permission card under it.
fn every_control_inside(rt: &Runtime<S>, what: &str) {
    let frame = rect(rt, &format!("ui/{SURFACE}"));
    let card = rect(rt, "permission-card");
    assert!(!overlaps(frame, card), "{what}: {frame:?} over {card:?}");
    let prefix = format!("ui/{SURFACE}/");
    // rune-kit's own inner elements carry the surface in their path, not their key.
    let inner = format!("#!ui%2F{SURFACE}/");
    let mut seen = 0;
    for e in rt.elements() {
        let key = e.key.as_deref().unwrap_or(&e.path);
        let ours = key.starts_with(&prefix) || e.path.contains(&inner);
        if !ours || !e.focusable || e.rect[2] <= 0.0 {
            continue;
        }
        seen += 1;
        assert!(
            inside(e.rect, frame),
            "{what}: {key} {:?} lies outside {frame:?}",
            e.rect
        );
    }
    assert!(seen > 0, "{what}: no controls found");
}

fn narrow(payload: Value) -> Runtime<S> {
    let mut rt = runtime(payload);
    rt.state.narrow = true;
    rt.invalidate();
    settle(&mut rt);
    rt
}

fn day(d: &str) -> String {
    format!("{}-day-{d}", k("root#cal"))
}

fn shares() -> Value {
    json!([{"via": "Email", "n": 40}, {"via": "Ads", "n": 35}, {"via": "Friends", "n": 25}])
}
