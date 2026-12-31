//! Programs in a helper process that is killed when a call runs over. Covers native built-ins
//! that QuickJS can't interrupt, which would otherwise freeze the caller.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use mm_sandbox::{CanvasEvent, Limits, Program, SandboxError, use_helper_process};
use serde_json::json;

fn helper() {
    use_helper_process(PathBuf::from(env!("CARGO_BIN_EXE_mm-sandbox-worker")));
}

/// The most a stuck call may hold the caller: twice the budget plus the round trip.
const MOST: Duration = Duration::from_millis(1500);

fn stops_in_time(body: &str) {
    helper();
    let src = format!("function render(){{ {body}; return '<svg/>'; }}");
    let mut p = Program::new(&src, None, Limits::default()).unwrap();
    assert!(p.in_helper_process());
    let t = Instant::now();
    let err = p.render([1.0, 1.0], false).unwrap_err();
    assert!(
        t.elapsed() < MOST,
        "{body}: held the caller {:?}",
        t.elapsed()
    );
    assert!(
        matches!(
            err,
            SandboxError::TooSlow { .. } | SandboxError::OutOfMemory
        ),
        "{body}: {err:?}"
    );
    assert!(p.broken().is_some());
    assert!(matches!(
        p.render([1.0, 1.0], false),
        Err(SandboxError::Stopped(_))
    ));
}

#[test]
fn a_huge_join_is_killed() {
    stops_in_time("Array.prototype.join.call({length: 2**40}, '')");
}

#[test]
fn a_huge_sort_is_killed() {
    stops_in_time("var a = []; a.length = 2**32 - 1; a.sort()");
}

#[test]
fn a_huge_bigint_isnt_there_or_is_killed() {
    helper();
    // BigInt is removed from the globals; a BigInt literal still parses, so its native
    // printing must be stopped too.
    stops_in_time("(2n ** 1000000n).toString()");
}

#[test]
fn an_endless_loop_is_stopped_in_the_helper() {
    stops_in_time("for(;;){}");
}

#[test]
fn a_program_works_in_the_helper() {
    helper();
    let src = r#"function render(s, z){ return `<svg width="${z.width}">${s.n}</svg>`; }
                 function onEvent(s, e){ if (e.type === "down") s.n++; if (e.type === "up") send("hit", s.n); return s; }"#;
    let mut p = Program::new(src, Some(&json!({"n": 1})), Limits::default()).unwrap();
    assert!(p.in_helper_process());
    assert_eq!(
        p.render([40.0, 10.0], false).unwrap(),
        r#"<svg width="40">1</svg>"#
    );
    let at = |up: bool| {
        if up {
            CanvasEvent::Up {
                x: 1.0,
                y: 1.0,
                button: 0,
            }
        } else {
            CanvasEvent::Down {
                x: 1.0,
                y: 1.0,
                button: 0,
            }
        }
    };
    assert_eq!(p.event(&at(false), [40.0, 10.0]).unwrap(), None);
    let sent = p.event(&at(true), [40.0, 10.0]).unwrap().unwrap();
    assert_eq!((sent.name.as_str(), sent.data), ("hit", json!(2)));
    assert_eq!(p.state(), &json!({"n": 2}));
}

#[test]
fn a_bad_script_fails_to_load_in_the_helper() {
    helper();
    assert!(matches!(
        Program::new("function (", None, Limits::default()),
        Err(SandboxError::Script(_))
    ));
    let t = Instant::now();
    assert!(matches!(
        Program::new("while(true){}", None, Limits::default()),
        Err(SandboxError::TooSlow { .. })
    ));
    assert!(t.elapsed() < Duration::from_secs(3));
}

#[test]
fn starting_a_hostile_script_never_blocks_the_caller() {
    helper();
    for body in [
        "Array.prototype.join.call({length: 2**40}, '')",
        "var a = []; a.length = 2**32 - 1; a.sort()",
        "(2n ** 1000000n).toString()",
    ] {
        let src = format!("{body}; function render(){{ return '<svg/>'; }}");
        let t = Instant::now();
        let mut p = Program::start(&src, None, Limits::default()).unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(150),
            "{body}: start took {:?}",
            t.elapsed()
        );
        // Asking while it loads answers at once.
        let t = Instant::now();
        assert!(!p.ready().unwrap());
        assert!(matches!(
            p.render([1.0, 1.0], false),
            Err(SandboxError::Loading)
        ));
        assert!(
            t.elapsed() < Duration::from_millis(50),
            "{body}: polling blocked"
        );
        // It never finishes loading: past its deadline it's stopped as too slow.
        assert!(matches!(p.wait_loaded(), Err(SandboxError::TooSlow { .. })));
        assert!(p.broken().is_some());
    }
}

#[test]
fn a_started_program_becomes_ready_and_wakes_the_app() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    helper();
    static WOKEN: AtomicUsize = AtomicUsize::new(0);
    mm_sandbox::set_waker(Arc::new(|| {
        WOKEN.fetch_add(1, Ordering::SeqCst);
    }));
    let before = WOKEN.load(Ordering::SeqCst);
    let mut p = Program::start(
        "function render(){ return '<svg/>'; }",
        None,
        Limits::default(),
    )
    .unwrap();
    let t = Instant::now();
    while !p.ready().unwrap() {
        assert!(t.elapsed() < Duration::from_secs(3), "never loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(WOKEN.load(Ordering::SeqCst) > before, "the waker ran");
    assert_eq!(p.render([1.0, 1.0], false).unwrap(), "<svg/>");

    // A load that never finishes wakes the app too, without anyone polling, so it's stopped.
    let before = WOKEN.load(Ordering::SeqCst);
    let mut stuck = Program::start("for(;;){}", None, Limits::default()).unwrap();
    let t = Instant::now();
    while WOKEN.load(Ordering::SeqCst) == before {
        assert!(t.elapsed() < Duration::from_secs(3), "never woken");
        std::thread::sleep(Duration::from_millis(5));
    }
    let t = Instant::now();
    loop {
        match stuck.ready() {
            Ok(false) => assert!(t.elapsed() < Duration::from_secs(3), "never stopped"),
            Err(SandboxError::TooSlow { .. }) => break,
            other => panic!("{other:?}"),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_late_answer_from_the_helper_is_too_slow() {
    helper();
    let limits = Limits {
        call_ms: 1,
        ..Limits::default()
    };
    let src = "const big = Array.from({length: 60000}, (_, i) => (i * 7919) % 60000);
function render(){ big.slice().sort(); return '<svg/>'; }";
    let mut p = Program::new(src, None, limits).unwrap();
    assert!(matches!(
        p.render([100.0, 100.0], false),
        Err(SandboxError::TooSlow { .. })
    ));
    assert!(p.broken().is_some());
}
