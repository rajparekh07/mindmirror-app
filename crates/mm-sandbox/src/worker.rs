//! The helper side: what runs in the helper process, and the requests and answers between it
//! and its [`Program`](crate::Program) handle, one JSON line each.

use std::ffi::OsStr;
use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::Engine;
use crate::{CanvasEvent, Limits, SandboxError, Sent};

/// The first argument that makes a program a sandbox helper ([`run_worker_if_asked`]).
pub const WORKER_FLAG: &str = "--mm-sandbox-worker";

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Req {
    Load {
        script: String,
        state: Value,
        limits: Limits,
    },
    Render {
        size: [f32; 2],
        dark: bool,
    },
    Event {
        event: CanvasEvent,
        size: [f32; 2],
    },
    Frame {
        dt: f64,
        t: f64,
        size: [f32; 2],
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Resp {
    Loaded { animates: bool },
    Svg(String),
    Event { state: Value, sent: Option<Sent> },
    Frame { state: Value, changed: bool },
    Err(SandboxError),
}

/// Answers one request with the engine, starting it on `Load`.
pub(crate) fn serve(req: Req, engine: &mut Option<Engine>) -> Resp {
    match req {
        Req::Load {
            script,
            state,
            limits,
        } => match Engine::new(&script, Some(&state), limits) {
            Ok(e) => {
                let animates = e.animates();
                *engine = Some(e);
                Resp::Loaded { animates }
            }
            Err(e) => Resp::Err(e),
        },
        Req::Render { size, dark } => match engine {
            Some(e) => match e.render(size, dark) {
                Ok(svg) => Resp::Svg(svg),
                Err(err) => Resp::Err(err),
            },
            None => Resp::Err(SandboxError::Stopped("it never loaded".into())),
        },
        Req::Frame { dt, t, size } => match engine {
            Some(e) => match e.frame(dt, t, size) {
                Ok(changed) => Resp::Frame {
                    state: e.state().clone(),
                    changed,
                },
                Err(err) => Resp::Err(err),
            },
            None => Resp::Err(SandboxError::Stopped("it never loaded".into())),
        },
        Req::Event { event, size } => match engine {
            Some(e) => match e.event(&event, size) {
                Ok(sent) => Resp::Event {
                    state: e.state().clone(),
                    sent,
                },
                Err(err) => Resp::Err(err),
            },
            None => Resp::Err(SandboxError::Stopped("it never loaded".into())),
        },
    }
}

/// Call first thing in `main`, before anything else reads the arguments. When this process was
/// started as a sandbox helper (its first argument is [`WORKER_FLAG`]), it serves one program
/// over stdin and stdout until stdin closes, then returns true: `main` should return. Otherwise
/// it returns false at once.
pub fn run_worker_if_asked() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(OsStr::new(WORKER_FLAG)) {
        return false;
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut engine = None;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let resp = match serde_json::from_str::<Req>(&line) {
            Ok(req) => serve(req, &mut engine),
            Err(e) => Resp::Err(SandboxError::HelperFailed(format!("bad request: {e}"))),
        };
        let Ok(text) = serde_json::to_string(&resp) else {
            break;
        };
        if writeln!(out, "{text}").and_then(|()| out.flush()).is_err() {
            break;
        }
    }
    true
}
