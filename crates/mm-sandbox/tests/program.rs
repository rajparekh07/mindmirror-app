use mm_sandbox::{CanvasEvent, Limits, Program, SandboxError};
use serde_json::json;

const COUNTER: &str = r#"
function render(state, size) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size.width}" height="${size.height}"><text x="10" y="20">${state.n}</text></svg>`;
}
function onEvent(state, e) {
  if (e.type === "down") { state.n += 1; send("onDown", 1); return state; }
  if (e.type === "up" && state.n === 3) { send("three", {n: state.n}); }
  if (e.type === "move") { send("sneaky", 1); }
  return undefined;
}
"#;

const SIZE: [f32; 2] = [300.0, 200.0];

fn down() -> CanvasEvent {
    CanvasEvent::Down {
        x: 1.0,
        y: 2.0,
        button: 0,
    }
}

fn up() -> CanvasEvent {
    CanvasEvent::Up {
        x: 1.0,
        y: 2.0,
        button: 0,
    }
}

/// A full click: the press never sends, the release may.
fn click(p: &mut Program) -> Option<mm_sandbox::Sent> {
    assert_eq!(p.event(&down(), SIZE).unwrap(), None, "a press never sends");
    p.event(&up(), SIZE).unwrap()
}

#[test]
fn renders_with_state_and_size() {
    let mut p = Program::new(COUNTER, Some(&json!({"n": 4})), Limits::default()).unwrap();
    let svg = p.render([300.0, 120.0], false).unwrap();
    assert!(svg.contains(r#"width="300""#), "{svg}");
    assert!(svg.contains(">4</text>"), "{svg}");
}

#[test]
fn events_update_state_and_send_only_on_gestures() {
    let mut p = Program::new(COUNTER, Some(&json!({"n": 0})), Limits::default()).unwrap();
    assert_eq!(click(&mut p), None);
    assert_eq!(click(&mut p), None);
    let sent = click(&mut p).expect("sent on the third click");
    assert_eq!(sent.name, "three");
    assert_eq!(sent.data, json!({"n": 3}));
    assert_eq!(p.state(), &json!({"n": 3}));
    // A move isn't a gesture: its send is dropped, and it doesn't leak into the next call.
    assert_eq!(
        p.event(&CanvasEvent::Move { x: 0.0, y: 0.0 }, SIZE)
            .unwrap(),
        None
    );
    assert_eq!(p.event(&CanvasEvent::Leave, SIZE).unwrap(), None);
    assert!(p.render([10.0, 10.0], true).unwrap().contains(">3<"));
}

#[test]
fn send_during_render_is_dropped() {
    let src = r#"function render(s){ send("x", 1); return "<svg/>"; }
                 function onEvent(s, e){ return s; }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    p.render([1.0, 1.0], false).unwrap();
    assert_eq!(click(&mut p), None);
}

#[test]
fn send_twice_in_one_gesture_is_an_error() {
    let src = r#"function render(){ return "<svg/>"; }
                 function onEvent(s){ send("a"); send("b"); }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    let err = p.event(&up(), SIZE).unwrap_err();
    assert!(
        matches!(err, SandboxError::Script(ref m) if m.contains("once")),
        "{err:?}"
    );
    // The program still runs afterwards.
    assert!(p.render([1.0, 1.0], false).is_ok());
}

#[test]
fn a_forged_send_slot_cant_be_replaced() {
    let src = r#"globalThis.send = function(){}; globalThis.__mm_take = () => '["x",1]';
                 function render(){ return "<svg/>"; }"#;
    // Assigning to a read-only global throws in strict code, or is ignored; either way the real
    // send stays.
    let p = Program::new(src, None, Limits::default());
    if let Ok(mut p) = p {
        assert_eq!(
            p.event(&CanvasEvent::Move { x: 0.0, y: 0.0 }, SIZE)
                .unwrap(),
            None
        );
    }
}

#[test]
fn no_file_network_or_timer_apis() {
    let src = r#"
      const found = ["require","process","fetch","XMLHttpRequest","setTimeout","setInterval","std","os","Deno","import"]
        .filter(n => typeof globalThis[n] !== "undefined");
      function render(){ return "<svg>" + found.join(",") + "</svg>"; }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    assert_eq!(p.render([1.0, 1.0], false).unwrap(), "<svg></svg>");
}

#[test]
fn dynamic_import_fails() {
    let src = r#"let err = ""; import("fs").catch(e => { err = String(e); });
                 function render(){ return "<svg/>"; }"#;
    // Loads (the promise just rejects, with no module loader); nothing is read.
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    assert_eq!(p.render([1.0, 1.0], false).unwrap(), "<svg/>");
}

#[test]
fn an_endless_loop_times_out_and_stops_the_program() {
    let src = r#"function render(){ for(;;){} }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    let t = std::time::Instant::now();
    let err = p.render([1.0, 1.0], false).unwrap_err();
    assert!(matches!(err, SandboxError::TooSlow { ms: 50 }), "{err:?}");
    assert!(t.elapsed().as_millis() < 1000);
    assert!(p.broken().is_some());
    assert!(matches!(
        p.render([1.0, 1.0], false),
        Err(SandboxError::Stopped(_))
    ));
}

#[test]
fn an_endless_loop_at_load_times_out() {
    let err = Program::new("while(true){}", None, Limits::default()).unwrap_err();
    assert!(matches!(err, SandboxError::TooSlow { .. }), "{err:?}");
}

#[test]
fn too_much_memory_stops_the_program() {
    // Most of these end with QuickJS throwing null, as it does when it can't even make the
    // "out of memory" error; which ones depends on the allocator, so on the platform.
    for grow in [
        "new Array(100000).fill(1)",
        "new Array(1000).fill(1)",
        "new Array(10).fill(1)",
        "[1]",
        "{}",
        "'x' + a.length",
    ] {
        let src = format!("function render(){{ const a = []; for(;;){{ a.push({grow}); }} }}");
        let limits = Limits {
            call_ms: 10_000,
            ..Limits::default()
        };
        let mut p = Program::new(&src, None, limits).unwrap();
        let err = p.render([1.0, 1.0], false).unwrap_err();
        assert!(matches!(err, SandboxError::OutOfMemory), "{grow}: {err:?}");
        assert!(p.broken().is_some(), "{grow}: stopped for good");
    }
}

#[test]
fn deep_recursion_is_caught() {
    let src = r#"function f(n){ return f(n+1) + 1; } function render(){ return String(f(0)); }"#;
    let roomy = Limits {
        call_ms: 5_000,
        ..Limits::default()
    };
    let mut p = Program::new(src, None, roomy).unwrap();
    assert!(matches!(
        p.render([1.0, 1.0], false),
        Err(SandboxError::OutOfMemory)
    ));
    assert!(p.broken().is_some(), "a stack overflow stops the program");
}

#[test]
fn limits_on_sizes() {
    let big = "x".repeat(70 << 10);
    assert!(matches!(
        Program::new(&format!("/*{big}*/"), None, Limits::default()),
        Err(SandboxError::ScriptTooLarge { .. })
    ));
    let src = r#"function render(){ return "<svg>" + "a".repeat(2000000) + "</svg>"; }
                 function onEvent(s){ return {big: "b".repeat(20000)}; }"#;
    // Room to build the big strings on a slow machine: this is about sizes, not time.
    let roomy = Limits {
        call_ms: 5_000,
        ..Limits::default()
    };
    let mut p = Program::new(src, None, roomy).unwrap();
    assert!(matches!(
        p.render([1.0, 1.0], false),
        Err(SandboxError::BadOutput(_))
    ));
    assert!(matches!(
        p.event(&up(), SIZE),
        Err(SandboxError::BadOutput(_))
    ));
    assert_eq!(p.state(), &serde_json::Value::Null);
    let state = json!({"s": "c".repeat(20000)});
    assert!(
        Program::new(
            "function render(){return ''}",
            Some(&state),
            Limits::default()
        )
        .is_err()
    );
}

#[test]
fn bad_outputs_are_errors_not_panics() {
    let mut p = Program::new("function render(){ return 42; }", None, Limits::default()).unwrap();
    assert!(matches!(
        p.render([1.0, 1.0], false),
        Err(SandboxError::BadOutput(_))
    ));
    let mut p = Program::new("const x = 1;", None, Limits::default()).unwrap();
    assert!(matches!(
        p.render([1.0, 1.0], false),
        Err(SandboxError::Script(_))
    ));
    // No onEvent: events are ignored.
    assert_eq!(p.event(&down(), SIZE).unwrap(), None);
    assert!(matches!(
        Program::new("function (", None, Limits::default()),
        Err(SandboxError::Script(_))
    ));
    let mut p = Program::new(
        "function render(){return ''} function onEvent(){ return () => 1; }",
        None,
        Limits::default(),
    )
    .unwrap();
    // A function isn't JSON: JSON.stringify gives undefined, so the state stays.
    assert_eq!(p.event(&down(), SIZE).unwrap(), None);
    assert_eq!(p.state(), &serde_json::Value::Null);
    let mut p = Program::new(
        r#"function render(){return ''} function onEvent(){ send("", 1); }"#,
        None,
        Limits::default(),
    )
    .unwrap();
    assert!(matches!(
        p.event(&up(), SIZE),
        Err(SandboxError::BadOutput(_))
    ));
    let mut p = Program::new(
        r#"function render(){return ''} function onEvent(){ throw "plain"; }"#,
        None,
        Limits::default(),
    )
    .unwrap();
    assert!(matches!(
        p.event(&down(), SIZE),
        Err(SandboxError::Script(_))
    ));
}

#[test]
fn keys_reach_the_program() {
    let src = r#"function render(s){ return "<svg>" + s + "</svg>"; }
                 function onEvent(s, e){ if (e.type === "key") { send("key", e.key); return e.key; } }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    let sent = p
        .event(
            &CanvasEvent::Key {
                key: "ArrowLeft".into(),
                shift: false,
                alt: false,
                cmd: false,
            },
            SIZE,
        )
        .unwrap()
        .unwrap();
    assert_eq!(sent.data, json!("ArrowLeft"));
    assert_eq!(p.render([1.0, 1.0], false).unwrap(), "<svg>ArrowLeft</svg>");
}

#[test]
fn events_carry_the_canvas_size() {
    let src = r#"function render(){ return "<svg/>"; }
                 function onEvent(s, e){ return [e.width, e.height, e.x]; }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    p.event(&down(), SIZE).unwrap();
    assert_eq!(p.state(), &json!([300, 200, 1]));
}

#[test]
fn the_globals_are_the_language_and_nothing_else() {
    let src =
        r#"function render(){ return Object.getOwnPropertyNames(globalThis).sort().join(","); }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    let names = p.render([1.0, 1.0], false).unwrap();
    assert_eq!(
        names,
        "AggregateError,Array,AsyncDisposableStack,Boolean,Date,DisposableStack,Error,EvalError,\
Function,Infinity,InternalError,Iterator,JSON,Map,Math,NaN,Number,Object,Promise,RangeError,\
ReferenceError,Reflect,RegExp,Set,String,SuppressedError,Symbol,SyntaxError,TypeError,URIError,\
WeakMap,WeakSet,__mm_animates,__mm_event,__mm_frame,__mm_render,__mm_take,decodeURI,decodeURIComponent,encodeURI,\
encodeURIComponent,escape,eval,globalThis,isFinite,isNaN,parseFloat,parseInt,render,send,\
undefined,unescape"
    );
}

#[test]
fn a_send_while_loading_is_dropped() {
    let src = r#"send("atLoad", 1); function render(){ return "<svg/>"; }"#;
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    assert_eq!(click(&mut p), None);
}

/// A native built-in can't be interrupted mid-call; finishing late still counts as too slow.
const SLOW_BUT_FINISHES: &str =
    "const big = Array.from({length: 60000}, (_, i) => (i * 7919) % 60000);
function render(){ big.slice().sort(); return '<svg/>'; }";

#[test]
fn a_call_that_finishes_past_its_budget_is_too_slow() {
    let limits = Limits {
        call_ms: 1,
        ..Limits::default()
    };
    let mut p = Program::new(SLOW_BUT_FINISHES, None, limits).unwrap();
    assert!(matches!(
        p.render([100.0, 100.0], false),
        Err(SandboxError::TooSlow { .. })
    ));
    assert!(p.broken().is_some(), "it stops for good");
}

#[test]
fn a_load_that_finishes_past_its_budget_is_too_slow() {
    let limits = Limits {
        load_ms: 1,
        ..Limits::default()
    };
    let src = "const big = Array.from({length: 60000}, (_, i) => (i * 7919) % 60000); big.sort(); function render(){ return '<svg/>'; }";
    assert!(matches!(
        Program::new(src, None, limits),
        Err(SandboxError::TooSlow { .. })
    ));
}

const SNOW: &str = r#"
function onFrame(s, f) {
  if (s.y >= 100) return s; // landed: nothing moves
  send("nope", 1);
  return { y: Math.min(100, s.y + f.dt / 10), t: f.t, w: f.width };
}
function render(s) { return '<svg><circle cy="' + s.y + '" r="2"/></svg>'; }"#;

#[test]
fn a_script_with_on_frame_animates_and_rests_when_nothing_moves() {
    let mut p = Program::new(SNOW, Some(&json!({"y": 0})), Limits::default()).unwrap();
    assert!(p.animates());
    assert!(p.frame(16.0, 16.0, [320.0, 200.0]).unwrap());
    assert_eq!(p.state()["y"].as_f64(), Some(1.6));
    assert_eq!(p.state()["t"].as_f64(), Some(16.0));
    assert_eq!(p.state()["w"].as_f64(), Some(320.0));
    // Sends from a frame are dropped: a frame isn't a gesture.
    assert!(
        matches!(p.event(&up(), SIZE), Ok(None)),
        "the frame's send is gone"
    );
    let mut landed = Program::new(SNOW, Some(&json!({"y": 100})), Limits::default()).unwrap();
    assert!(
        !landed.frame(16.0, 16.0, SIZE).unwrap(),
        "the same state means rest"
    );
}

#[test]
fn a_script_without_on_frame_doesnt_animate() {
    let mut p = Program::new(COUNTER, Some(&json!({"n": 0})), Limits::default()).unwrap();
    assert!(!p.animates());
    assert!(!p.frame(16.0, 16.0, SIZE).unwrap());
}

#[test]
fn a_slow_frame_stops_the_program() {
    let src = "function onFrame(s){ for(;;){} } function render(){ return '<svg/>'; }";
    let mut p = Program::new(src, None, Limits::default()).unwrap();
    assert!(matches!(
        p.frame(16.0, 16.0, SIZE),
        Err(SandboxError::TooSlow { .. })
    ));
    assert!(p.broken().is_some());
    assert!(!p.animates(), "a stopped program wants no frames");
}
