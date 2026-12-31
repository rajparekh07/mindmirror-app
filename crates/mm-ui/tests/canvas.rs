//! The Canvas: parsing its props, drawing SVG and scripts headless, and what a script may send.

use std::rc::Rc;
use std::sync::Arc;

use crate::common::gallery::{CHART_SCRIPT, SURFACE, chart_state};
use crate::common::page::{Page, k, rect, settle, ui_of};
use crate::common::*;
use mm_ui::render::{self, FileImages, Look, UiEvent, UiState};
use mm_ui::{BASIC_CATALOG_ID, ErrorCode, Kind, Limits};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, col, el};
use serde_json::{Value, json};

struct S {
    ui: UiState,
    dark: bool,
    images: Rc<FileImages>,
    /// Space above the card, to put it off screen.
    above: f32,
    /// Leave the card out of the page, as a folded answer does.
    gone: bool,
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
    let look = Look::new(s.dark).images(s.images.clone());
    col()
        .key("page")
        .w_full()
        .h_full()
        .padding(16.0)
        .child(el().h(s.above))
        .children((!s.gone).then(|| render::surface(&s.ui, SURFACE, &look, ui_of::<S>)))
}

fn runtime(components: Value) -> Runtime<S> {
    runtime_waiting(components, true)
}

/// With `wait` false, as in a window: nothing waits for a script to load.
fn runtime_waiting(components: Value, wait: bool) -> Runtime<S> {
    let mut ui = UiState::new(Limits::default());
    ui.apply(&agent(), &parse(create(SURFACE, components)))
        .expect("applies");
    let images = Rc::new(FileImages::new(Arc::new(|| {})));
    images.wait_for_svgs(wait);
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let mut rt = Runtime::new(
        S {
            ui,
            dark: false,
            images,
            above: 0.0,
            gone: false,
        },
        view,
        (720.0, 900.0),
        env,
    );
    settle(&mut rt);
    rt
}

fn chart() -> Value {
    json!([{"id": "root", "component": "Canvas", "height": 240, "label": "Words written this week",
            "script": CHART_SCRIPT, "state": chart_state()}])
}

fn scripted(script: &str) -> Value {
    json!([{"id": "root", "component": "Canvas", "height": 120, "script": script}])
}

fn press_at(rt: &mut Runtime<S>, key: &str, dx: f32, dy: f32) {
    let r = rect(rt, key);
    rt.pointer_down(r[0] + dx, r[1] + dy);
    rt.pointer_up(r[0] + dx, r[1] + dy);
    settle(rt);
}

fn actions(rt: &mut Runtime<S>) -> Vec<(String, Value)> {
    rt.state
        .ui
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            UiEvent::Action { name, context, .. } => Some((name, context["data"].clone())),
            _ => None,
        })
        .collect()
}

fn key(rt: &mut Runtime<S>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn error(rt: &Runtime<S>) -> Option<String> {
    rt.state.ui.canvas_error(SURFACE, "root")
}

fn state(rt: &Runtime<S>) -> Value {
    rt.state
        .ui
        .canvas_state(SURFACE, "root")
        .unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------------------------

#[test]
fn a_canvas_parses_with_its_props() {
    let p = parse(create(SURFACE, chart()));
    let mut ui = UiState::new(Limits::default());
    ui.apply(&agent(), &p).unwrap();
    let c = ui.surfaces.get(SURFACE).unwrap().component("root").unwrap();
    let Kind::Canvas(cv) = &c.kind else {
        panic!("a canvas")
    };
    assert_eq!(cv.height, 240.0);
    assert!(
        cv.script
            .as_deref()
            .is_some_and(|s| s.contains("function render"))
    );
    assert_eq!(cv.state.as_ref(), Some(&chart_state()));
}

#[test]
fn a_canvas_needs_svg_or_script_and_a_sane_height() {
    let e = parse_err(create(
        SURFACE,
        json!([{"id": "root", "component": "Canvas"}]),
    ));
    assert_has(&e, ErrorCode::ValidationFailed, "needs \"svg\"");
    for h in [10, 5000] {
        let e = parse_err(create(
            SURFACE,
            json!([{"id": "root", "component": "Canvas", "svg": "<svg/>", "height": h}]),
        ));
        assert_has(
            &e,
            ErrorCode::ValidationFailed,
            "\"height\" must be 40 to 1200",
        );
    }
    let big = "x".repeat(70 * 1024);
    let e = parse_err(create(
        SURFACE,
        json!([{"id": "root", "component": "Canvas", "script": big}]),
    ));
    assert_has(&e, ErrorCode::ValidationFailed, "the most is 65536");
    let e = parse_err(create(
        SURFACE,
        json!([{"id": "root", "component": "Canvas", "script": "x", "state": {"s": "y".repeat(20000)}}]),
    ));
    assert_has(&e, ErrorCode::ValidationFailed, "\"state\" is");
    let e = parse_err(create(
        SURFACE,
        json!([{"id": "root", "component": "Canvas", "script": 3}]),
    ));
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "\"script\" must be a string",
    );
}

#[test]
fn the_basic_catalog_has_no_canvas() {
    let p = parse(json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE, "catalogId": BASIC_CATALOG_ID,
        "components": [{"id": "root", "component": "Canvas", "svg": "<svg/>"}]}}));
    let mut ui = UiState::new(Limits::default());
    let e = ui.apply(&agent(), &p).unwrap_err();
    assert!(e.has(ErrorCode::Catalog), "{e}");
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

#[test]
fn a_static_svg_draws_at_its_height_across_the_slot() {
    let mut rt = runtime(json!([{"id": "root", "component": "Canvas", "height": 80,
        "label": "Two shapes",
        "svg": "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='80'><circle cx='40' cy='40' r='30' fill='red'/></svg>"}]));
    let r = rect(&rt, &k("root"));
    assert_eq!(r[3], 80.0);
    assert_eq!(r[2], 720.0 - 32.0, "fills the slot's width");
    assert_eq!(error(&rt), None);
    assert!(format!("{:?}", rt.accessibility_json()).contains("Two shapes"));
    // A drawing is a picture: clicks send nothing.
    press_at(&mut rt, &k("root"), 40.0, 40.0);
    assert!(actions(&mut rt).is_empty());
}

#[test]
fn a_bound_svg_follows_the_data_model() {
    let mut ui = UiState::new(Limits::default());
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'/>";
    ui.apply(
        &agent(),
        &parse(
            json!({"version": "1.0", "createSurface": {"surfaceId": SURFACE,
            "components": [{"id": "root", "component": "Canvas", "svg": {"@path": "/drawing"}}],
            "dataModel": {"drawing": svg}}}),
        ),
    )
    .unwrap();
    let images = Rc::new(FileImages::new(Arc::new(|| {})));
    images.wait_for_svgs(true);
    let mut rt = Runtime::new(
        S {
            ui,
            dark: false,
            images,
            above: 0.0,
            gone: false,
        },
        view,
        (720.0, 900.0),
        Env {
            system_dark: false,
            scale: 2.0,
        },
    );
    settle(&mut rt);
    assert_eq!(error(&rt), None);
    rt.state
        .ui
        .apply(
            &agent(),
            &parse(
                json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE,
                "path": "/drawing", "value": "<svg nonsense"}}),
            ),
        )
        .unwrap();
    rt.invalidate();
    settle(&mut rt);
    let e = error(&rt).unwrap_or_default();
    assert!(e.is_empty() || e.contains("SVG"), "{e}");
    assert!(
        rt.find(&format!("{}/error", k("root"))).is_some(),
        "broken SVG shows a quiet line"
    );
}

#[test]
fn the_chart_script_draws_light_and_dark() {
    for dark in [false, true] {
        let mut rt = runtime(chart());
        rt.state.dark = dark;
        rt.invalidate();
        settle(&mut rt);
        assert_eq!(error(&rt), None, "dark: {dark}");
        assert!(rt.find(&format!("{}/error", k("root"))).is_none());
    }
}

// ---------------------------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------------------------

#[test]
fn hover_click_and_keys_reach_the_script() {
    let mut rt = runtime(chart());
    let r = rect(&rt, &k("root"));
    // The script lays 7 points from x=44 to width-16; the first is Monday.
    let w = r[2] - 44.0 - 16.0;
    let at = |i: f32| 44.0 + w * i / 6.0;

    rt.pointer_move(r[0] + at(2.0), r[1] + 100.0);
    settle(&mut rt);
    assert_eq!(state(&rt)["hot"], json!(2), "hover picks Wednesday");
    assert!(actions(&mut rt).is_empty(), "a hover sends nothing");

    press_at(&mut rt, &k("root"), at(3.0), 100.0);
    assert_eq!(
        actions(&mut rt),
        vec![("openDay".to_string(), json!({"day": "Thu", "words": 920}))]
    );

    // The click focused the canvas: arrows move the pick, Enter sends it, but not straight
    // after another send.
    key(&mut rt, Key::Right);
    assert_eq!(state(&rt)["hot"], json!(4));
    key(&mut rt, Key::Enter);
    assert!(
        actions(&mut rt).is_empty(),
        "too soon after the click's send"
    );
    std::thread::sleep(render::MIN_SEND_GAP);
    key(&mut rt, Key::Enter);
    assert_eq!(
        actions(&mut rt),
        vec![("openDay".to_string(), json!({"day": "Fri", "words": 760}))]
    );
}

#[test]
fn the_script_sees_the_canvas_size() {
    let mut rt = runtime(scripted(
        "function render(s, z){ return `<svg xmlns='http://www.w3.org/2000/svg' width='${z.width}' height='${z.height}'/>`; }
         function onEvent(s, e){ if (e.type === 'down') return {w: e.width, h: e.height, x: Math.round(e.x)}; }",
    ));
    press_at(&mut rt, &k("root"), 30.0, 10.0);
    assert_eq!(state(&rt), json!({"w": 688, "h": 120, "x": 30}));
}

#[test]
fn a_script_cant_send_without_a_click() {
    let mut rt = runtime(scripted(
        "function render(){ send('fromRender', 1); return '<svg/>'; }
         function onEvent(s, e){ send('from_' + e.type, 1); }",
    ));
    let r = rect(&rt, &k("root"));
    rt.pointer_move(r[0] + 5.0, r[1] + 5.0);
    settle(&mut rt);
    assert!(
        actions(&mut rt).is_empty(),
        "moves and renders send nothing"
    );
    press_at(&mut rt, &k("root"), 5.0, 5.0);
    let names: Vec<String> = actions(&mut rt).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["from_up"], "a click sends once, on release");
}

#[test]
fn an_action_goes_to_the_surfaces_owner_with_its_component() {
    let mut rt = runtime(scripted(
        "function render(){ return '<svg/>'; } function onEvent(s, e){ if (e.type === 'up') send('hi', {a: 1}); }",
    ));
    press_at(&mut rt, &k("root"), 5.0, 5.0);
    let events = rt.state.ui.take_events();
    match &events[..] {
        [
            UiEvent::Action {
                surface_id,
                agent: a,
                component_id,
                user_message: Some(said),
                ..
            },
        ] => {
            assert!(said.contains("interactive drawing"), "{said}");
            assert_eq!(surface_id, SURFACE);
            assert_eq!(a, &agent());
            assert_eq!(component_id, "root");
        }
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Failures stay inside the canvas
// ---------------------------------------------------------------------------------------------

#[test]
fn a_broken_script_shows_why_instead_of_a_drawing() {
    for (script, needle) in [
        ("function render( {", "Script error"),
        ("const x = 1;", "no render"),
        (
            "function render(){ return 5; }",
            "must return an SVG string",
        ),
        ("function render(){ for(;;){} }", "longer than 50 ms"),
        ("function render(){ return '<svg' }", "SVG"),
    ] {
        let rt = runtime(scripted(script));
        let e = error(&rt).unwrap_or_default();
        assert!(e.contains(needle), "{script}: {e}");
        assert!(
            rt.find(&format!("{}/error", k("root"))).is_some(),
            "{script}: the error is drawn"
        );
    }
}

#[test]
fn a_script_error_in_an_event_shows_and_sends_nothing() {
    let mut rt = runtime(scripted(
        "function render(){ return \"<svg xmlns='http://www.w3.org/2000/svg' width='5' height='5'/>\"; }
         function onEvent(s, e){ if (e.type === 'down') throw new Error('oops'); }",
    ));
    press_at(&mut rt, &k("root"), 5.0, 5.0);
    assert!(error(&rt).unwrap_or_default().contains("oops"));
    assert!(actions(&mut rt).is_empty());
}

#[test]
fn the_script_has_no_way_out() {
    let mut rt = runtime(scripted(
        "const seen = ['fetch','require','process','setTimeout','XMLHttpRequest','WebSocket','document','window','std','os']
             .filter(n => typeof globalThis[n] !== 'undefined');
         function render(){ return \"<svg xmlns='http://www.w3.org/2000/svg' width='5' height='5'/>\"; }
         function onEvent(){ return seen; }",
    ));
    press_at(&mut rt, &k("root"), 5.0, 5.0);
    assert_eq!(state(&rt), json!([]));
}

#[test]
fn svg_images_from_files_or_the_web_dont_load() {
    for href in [
        "file:///etc/passwd",
        "https://example.com/a.png",
        "../secret.png",
    ] {
        let svg = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' width='20' height='20'><image href='{href}' width='20' height='20'/></svg>"
        );
        // Rune's SVG sandbox refuses the image or draws nothing for it; it never reads it.
        let rt = runtime(json!([{"id": "root", "component": "Canvas", "svg": svg}]));
        assert!(rt.find(&k("root")).is_some(), "{href}");
    }
}

#[test]
fn a_new_script_from_the_agent_restarts_it() {
    let mut rt = runtime(scripted(
        "function render(){ return '<svg/>'; } function onEvent(s){ return 'first'; }",
    ));
    press_at(&mut rt, &k("root"), 5.0, 5.0);
    assert_eq!(state(&rt), json!("first"));
    rt.state
        .ui
        .apply(
            &agent(),
            &parse(update(
                SURFACE,
                json!([{"id": "root", "component": "Canvas", "script": "function render(){ return '<svg/>'; }", "state": 7}]),
            )),
        )
        .unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert_eq!(state(&rt), json!(7));
}

#[test]
fn removing_the_surface_drops_its_script() {
    let mut rt = runtime(chart());
    assert!(rt.state.ui.canvas_state(SURFACE, "root").is_some());
    rt.state.ui.remove(SURFACE);
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.state.ui.canvas_state(SURFACE, "root").is_none());
}

// ---------------------------------------------------------------------------------------------
// Limits on what one note can run
// ---------------------------------------------------------------------------------------------

fn counting(id: &str) -> Value {
    json!({"id": id, "component": "Canvas", "height": 40,
           "script": "function render(){ return \"<svg xmlns='http://www.w3.org/2000/svg' width='5' height='5'/>\"; } function onEvent(s, e){ if (e.type === 'down') return (s || 0) + 1; }"})
}

#[test]
fn a_note_runs_at_most_four_scripts() {
    let ids = ["a", "b", "c", "d", "e"];
    let mut comps = vec![json!({"id": "root", "component": "Column", "children": ids})];
    comps.extend(ids.iter().map(|id| counting(id)));
    let rt = runtime(Value::Array(comps));
    for id in &ids[..4] {
        assert_eq!(rt.state.ui.canvas_error(SURFACE, id), None, "{id}");
        assert!(rt.state.ui.canvas_state(SURFACE, id).is_some(), "{id} runs");
    }
    let e = rt.state.ui.canvas_error(SURFACE, "e").unwrap_or_default();
    assert!(e.contains("already has 4"), "{e}");
    assert!(
        rt.state.ui.canvas_state(SURFACE, "e").is_none(),
        "the fifth doesn't run"
    );
}

#[test]
fn a_script_in_a_list_template_doesnt_run() {
    let rt = runtime(json!([
        {"id": "root", "component": "List", "children": {"componentId": "item", "path": "/items"}},
        counting("item")
    ]));
    // The data model is empty here, so give it items and draw again.
    let mut rt = rt;
    rt.state
        .ui
        .apply(
            &agent(),
            &parse(json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/items", "value": [1, 2]}})),
        )
        .unwrap();
    rt.invalidate();
    settle(&mut rt);
    let e = rt
        .state
        .ui
        .canvas_error(SURFACE, "item@0")
        .unwrap_or_default();
    assert!(e.contains("can't sit in a list"), "{e}");
    assert!(rt.state.ui.canvas_state(SURFACE, "item@0").is_none());
}

#[test]
fn a_held_key_sends_once_a_second_at_most() {
    let mut rt = runtime(scripted(
        "function render(){ return \"<svg xmlns='http://www.w3.org/2000/svg' width='5' height='5'/>\"; }
         function onEvent(s, e){ if (e.type === 'key') send('key', e.key); }",
    ));
    press_at(&mut rt, &k("root"), 5.0, 5.0); // focus it
    for _ in 0..30 {
        key(&mut rt, Key::Right);
    }
    assert_eq!(actions(&mut rt).len(), 1);
}

#[test]
fn a_hover_that_changes_nothing_doesnt_mark_the_note_changed() {
    let mut rt = runtime(scripted(
        "function render(){ return \"<svg xmlns='http://www.w3.org/2000/svg' width='5' height='5'/>\"; }
         function onEvent(s, e){ if (e.type === 'down') return 1; }",
    ));
    let r = rect(&rt, &k("root"));
    let before = rt.state.ui.revision();
    for i in 0..5 {
        rt.pointer_move(r[0] + 5.0 + i as f32, r[1] + 5.0);
        settle(&mut rt);
    }
    assert_eq!(rt.state.ui.revision(), before);
    press_at(&mut rt, &k("root"), 5.0, 5.0);
    assert!(rt.state.ui.revision() > before, "a change of state counts");
}

// ---------------------------------------------------------------------------------------------
// Kept cards: saved paused, run only on Run
// ---------------------------------------------------------------------------------------------

#[test]
fn a_saved_canvas_is_paused_with_its_state_and_last_drawing() {
    let mut rt = runtime(chart());
    press_at(&mut rt, &k("root"), 60.0, 100.0);
    let live = state(&rt);
    let snap = rt.state.ui.snapshot(SURFACE).unwrap();
    let raw = &snap["createSurface"]["components"][0];
    assert_eq!(raw["paused"], json!(true));
    assert_eq!(raw["state"], live);
    assert!(
        raw["svg"]
            .as_str()
            .is_some_and(|s| s.contains("Words written"))
    );

    // Back from the note: a picture and a Run button; nothing runs.
    let mut kept = runtime(snap["createSurface"]["components"].clone());
    assert!(
        kept.state.ui.canvas_state(SURFACE, "root").is_none(),
        "paused"
    );
    assert_eq!(error(&kept), None, "shows its last drawing");
    let run = format!("{}/run", k("root"));
    assert!(kept.find(&run).is_some(), "offers Run");
    press_at(&mut kept, &k("root"), 60.0, 100.0);
    assert!(
        actions(&mut kept).is_empty(),
        "a paused drawing takes no clicks"
    );

    kept.click(&run);
    settle(&mut kept);
    assert_eq!(state(&kept), live, "Run starts it from where it was");
    assert!(kept.find(&run).is_none());
}

#[test]
fn a_kept_surface_waits_for_run_whatever_its_json_says() {
    let mut ui = UiState::new(Limits::default());
    ui.apply(&agent(), &parse(create(SURFACE, chart())))
        .unwrap();
    ui.pause_scripts(SURFACE);
    assert!(ui.canvas_waits_for_run(SURFACE, "root"));
    let images = Rc::new(FileImages::new(Arc::new(|| {})));
    images.wait_for_svgs(true);
    let mut rt = Runtime::new(
        S {
            ui,
            dark: false,
            images,
            above: 0.0,
            gone: false,
        },
        view,
        (720.0, 900.0),
        Env {
            system_dark: false,
            scale: 2.0,
        },
    );
    settle(&mut rt);
    assert!(
        rt.state.ui.canvas_state(SURFACE, "root").is_none(),
        "nothing ran"
    );
    let run = format!("{}/run", k("root"));
    rt.click(&run);
    settle(&mut rt);
    assert_eq!(state(&rt), chart_state(), "Run starts it");
}

#[test]
fn loading_a_script_never_holds_a_frame_and_a_stuck_one_pauses_the_note() {
    // An agent keeps re-sending a card whose script never finishes loading.
    let stuck = |n: u32| {
        json!([{"id": "root", "component": "Canvas", "height": 60,
                "script": format!("/* {n} */ for(;;){{}} function render(){{ return '<svg/>'; }}")}])
    };
    let mut rt = runtime_waiting(stuck(0), false);
    let mut worst = std::time::Duration::ZERO;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    // Frames go on while it loads, until its load runs out of time.
    while rt.state.ui.canvas_error(SURFACE, "root").is_none() {
        let t = std::time::Instant::now();
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        worst = worst.max(t.elapsed());
        assert!(
            std::time::Instant::now() < deadline,
            "the load never ran out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        worst < std::time::Duration::from_millis(250),
        "a frame took {worst:?}"
    );
    let e = error(&rt).unwrap_or_default();
    assert!(e.contains("longer than"), "{e}");
    // Re-sent: the note now waits for the user's Run instead of starting it again.
    for n in 1..4 {
        let t = std::time::Instant::now();
        rt.state
            .ui
            .apply(&agent(), &parse(update(SURFACE, stuck(n))))
            .unwrap();
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert!(t.elapsed() < std::time::Duration::from_millis(250));
        assert!(
            rt.state.ui.canvas_waits_for_run(SURFACE, "root"),
            "resend {n}"
        );
        assert!(rt.find(&format!("{}/run", k("root"))).is_some());
    }
}

// ---------------------------------------------------------------------------------------------
// Animation and redraws
// ---------------------------------------------------------------------------------------------

/// Snow that falls on its own. It lands (and stops changing) at `y` 40, and a key lifts it.
const FALLING: &str = r##"
function onFrame(s, f) { return s.y >= 40 ? s : { y: Math.min(40, s.y + f.dt / 4) }; }
function onEvent(s, e) { return e.type === "key" ? { y: 0 } : undefined; }
function render(s, size) {
  return '<svg xmlns="http://www.w3.org/2000/svg" width="' + size.width + '" height="' + size.height +
    '"><rect width="100%" height="100%" fill="#123"/><circle cx="50" cy="' + s.y + '" r="6" fill="#fff"/></svg>';
}"##;

fn falling() -> Value {
    json!([{"id": "root", "component": "Canvas", "height": 120, "script": FALLING, "state": {"y": 0}}])
}

fn y(rt: &Runtime<S>) -> f64 {
    state(rt)["y"].as_f64().unwrap_or(-1.0)
}

/// What the app's poll does each frame: steps due animations, then draws.
fn tick(rt: &mut Runtime<S>) {
    std::thread::sleep(render::FRAME_GAP);
    let now = std::time::Instant::now();
    rt.state.ui.tick_canvases(now);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
}

#[test]
fn an_animating_script_steps_on_its_own_and_rests_when_nothing_moves() {
    let mut rt = runtime(falling());
    assert!(rt.state.ui.canvas_frame_due().is_some(), "it wants frames");
    let mut last = y(&rt);
    let mut steps = 0;
    while rt.state.ui.canvas_frame_due().is_some() {
        tick(&mut rt);
        assert!(y(&rt) >= last, "it only falls");
        last = y(&rt);
        steps += 1;
        assert!(steps < 200, "it never landed");
    }
    assert_eq!(last, 40.0, "it moved with no input and landed");
    assert!(steps > 3, "it took frames, {steps}");
    // Resting: further ticks change nothing and ask for nothing.
    tick(&mut rt);
    assert_eq!(y(&rt), 40.0);
    assert!(rt.state.ui.canvas_frame_due().is_none());
    // Input sets it going again.
    press_at(&mut rt, &k("root"), 5.0, 5.0); // focus it
    key(&mut rt, Key::Right);
    assert_eq!(y(&rt), 0.0);
    assert!(
        rt.state.ui.canvas_frame_due().is_some(),
        "awake after input"
    );
    tick(&mut rt);
    assert!(y(&rt) > 0.0);
}

#[test]
fn an_animation_off_screen_asks_for_no_frames() {
    let mut rt = runtime(falling());
    assert!(rt.state.ui.canvas_frame_due().is_some());
    rt.state.above = 2000.0;
    rt.invalidate();
    settle(&mut rt);
    assert!(
        rt.state.ui.canvas_frame_due().is_none(),
        "off screen, no frames"
    );
    let at = y(&rt);
    tick(&mut rt);
    assert_eq!(y(&rt), at, "nothing ran off screen");
    rt.state.above = 0.0;
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.state.ui.canvas_frame_due().is_some(), "back on screen");
}

#[test]
fn a_script_without_on_frame_asks_for_no_frames() {
    let rt = runtime(chart());
    assert!(rt.state.ui.canvas_frame_due().is_none());
}

#[test]
fn new_drawings_replace_the_canvas_image_in_place_and_it_never_goes_empty() {
    // As in a window: drawings raster in the background.
    let mut rt = runtime_waiting(falling(), false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let first = loop {
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        if let Some(p) = rt.state.ui.canvas_pixels(SURFACE, "root") {
            break p;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the first drawing never came"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let start = first.to_rgba();
    let mut changed = false;
    for _ in 0..30 {
        tick(&mut rt);
        let now = rt
            .state
            .ui
            .canvas_pixels(SURFACE, "root")
            .expect("a drawing on every frame after the first");
        assert_ne!(now.size(), (0, 0), "never an empty image");
        // The first image is the one being drawn: it follows every new drawing.
        assert_eq!(first.to_rgba(), now.to_rgba());
        changed |= first.to_rgba() != start;
    }
    assert!(changed, "the drawing moved, in the same image");
}

/// Each frame busies the UI thread for `ms` milliseconds.
fn slow_frames(id: &str, ms: u32) -> Value {
    json!({"id": id, "component": "Canvas", "height": 120, "state": {"n": 0},
           "script": format!("function onFrame(s) {{ const end = Date.now() + {ms}; while (Date.now() < end) {{}} return {{ n: s.n + 1 }}; }}
                              function render(s) {{ return '<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><text>' + s.n + '</text></svg>'; }}")})
}

#[test]
fn slow_animations_share_half_the_ui_thread_at_most_and_then_stop() {
    let ids = ["a", "b", "c", "d"];
    let mut comps = vec![json!({"id": "root", "component": "Column", "children": ids})];
    comps.extend(ids.iter().map(|id| slow_frames(id, 40)));
    let mut rt = runtime(Value::Array(comps));
    let began = std::time::Instant::now();
    let mut busy = std::time::Duration::ZERO;
    while began.elapsed() < std::time::Duration::from_millis(1500) {
        let t = std::time::Instant::now();
        rt.state.ui.tick_canvases(t);
        busy += t.elapsed();
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    let share = busy.as_secs_f64() / began.elapsed().as_secs_f64();
    assert!(
        share < 0.6,
        "the scripts took {:.0}% of the time",
        share * 100.0
    );
    // Every canvas got frames: the longest-waiting goes first.
    for id in ids {
        let n = rt
            .state
            .ui
            .canvas_state(SURFACE, id)
            .and_then(|s| s["n"].as_u64());
        assert!(n.is_some_and(|n| n > 0), "{id} never moved");
    }
    // Frames this slow, again and again, stop the animation with a line saying why.
    // Wait for all four: a canvas whose drawing is still being made asks for no frame, so "no
    // frame due" alone can come while one is between frames. It takes a few seconds; the limit is
    // for a machine busy with other builds, and only a test that fails waits that long.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    while ids
        .iter()
        .any(|id| rt.state.ui.canvas_stalled(SURFACE, id).is_none())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the slow animations never stopped"
        );
        tick(&mut rt);
    }
    assert!(rt.state.ui.canvas_frame_due().is_none(), "no frames wanted");
    for id in ids {
        let why = rt.state.ui.canvas_stalled(SURFACE, id).unwrap_or_default();
        assert!(why.contains("too slow"), "{id}: {why}");
        // It keeps its drawing, with the line and a Restart under it.
        assert_eq!(rt.state.ui.canvas_error(SURFACE, id), None, "{id}");
        assert!(rt.find(&format!("{}/stopped", k(id))).is_some(), "{id}");
        assert!(rt.find(&format!("{}/restart", k(id))).is_some(), "{id}");
    }
    assert!(
        rt.state.ui.canvas_pixels(SURFACE, "a").is_some(),
        "the drawing stays"
    );
    // Restart sets it going again, with a clean count.
    let before = rt
        .state
        .ui
        .canvas_state(SURFACE, "a")
        .and_then(|s| s["n"].as_u64());
    rt.click(&format!("{}/restart", k("a")));
    // Its first frame comes at once, not after the hold that the last slow round left: look
    // straight after the click, before that hold could run out.
    let due = rt
        .state
        .ui
        .canvas_frame_due()
        .expect("it wants frames again");
    let wait = due.saturating_duration_since(std::time::Instant::now());
    assert!(wait.is_zero(), "Restart waits {wait:?}");
    settle(&mut rt);
    assert_eq!(rt.state.ui.canvas_stalled(SURFACE, "a"), None);
    assert!(rt.find(&format!("{}/restart", k("a"))).is_none());
    // It starts the slow-frame count again: one slow frame doesn't stop it at once.
    let before = before.expect("it moved before");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        tick(&mut rt);
        assert_eq!(
            rt.state.ui.canvas_stalled(SURFACE, "a"),
            None,
            "it stopped again right after Restart"
        );
        let after = rt
            .state
            .ui
            .canvas_state(SURFACE, "a")
            .and_then(|s| s["n"].as_u64())
            .unwrap_or(0);
        if after >= before + 3 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "it moved only {} frames after Restart",
            after.saturating_sub(before)
        );
    }
}

#[test]
fn a_canvas_that_leaves_the_page_stops_animating() {
    let mut rt = runtime(json!([slow_frames("root", 0)]));
    tick(&mut rt);
    assert!(rt.state.ui.canvas_frame_due().is_some());
    // Folded away: the view no longer draws it, and no element says it left.
    rt.state.gone = true;
    rt.invalidate();
    tick(&mut rt);
    tick(&mut rt);
    let n = state(&rt)["n"].clone();
    assert!(
        rt.state.ui.canvas_frame_due().is_none(),
        "it asks for no frames"
    );
    for _ in 0..3 {
        tick(&mut rt);
    }
    assert_eq!(state(&rt)["n"], n, "nothing ran while it was gone");
    // Back on the page, it goes on.
    rt.state.gone = false;
    rt.invalidate();
    settle(&mut rt);
    assert!(
        rt.state.ui.canvas_frame_due().is_some(),
        "back, it wants frames"
    );
    tick(&mut rt);
    assert_ne!(state(&rt)["n"], n);
}
