//! The QuickJS engine itself: one runtime and context per program, with its limits. It runs
//! wherever its owner puts it: in the helper process ([`crate::worker`]) or, for tests, on a
//! thread of its own. Never on the UI thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use rquickjs::context::intrinsic;
use rquickjs::{CatchResultExt, CaughtError, Context, Runtime};
use serde_json::Value;

use crate::{CanvasEvent, Limits, SandboxError, Sent};

/// Wraps the agent's script. `render` and `onEvent` are looked up at each call, so the script
/// can define them any way it likes; `send` only records, and Rust decides whether it counts.
const PRELUDE: &str = r#"
"use strict";
(function () {
  let sent = null;
  const g = globalThis;
  for (const name of ["BigInt", "BigInt64Array", "BigUint64Array", "Atomics", "SharedArrayBuffer",
                      "WeakRef", "FinalizationRegistry", "performance", "queueMicrotask"]) {
    try { delete g[name]; } catch (e) {}
  }
  Object.defineProperty(g, "send", {
    value: function (name, data) {
      if (sent !== null) throw new Error("send() works once per click or key");
      sent = JSON.stringify([String(name), data === undefined ? null : data]);
    },
    writable: false,
    configurable: false,
  });
  Object.defineProperty(g, "__mm_take", {
    value: function () { const s = sent; sent = null; return s; },
    writable: false,
    configurable: false,
  });
  Object.defineProperty(g, "__mm_render", {
    value: function (stateJson, w, h, dark) {
      if (typeof g.render !== "function") throw new Error("The script has no render(state, size) function.");
      return g.render(JSON.parse(stateJson), { width: w, height: h, dark: dark });
    },
    writable: false,
    configurable: false,
  });
  Object.defineProperty(g, "__mm_frame", {
    value: function (stateJson, frameJson) {
      if (typeof g.onFrame !== "function") return undefined;
      const next = g.onFrame(JSON.parse(stateJson), JSON.parse(frameJson));
      return next === undefined ? undefined : JSON.stringify(next);
    },
    writable: false,
    configurable: false,
  });
  Object.defineProperty(g, "__mm_animates", {
    value: function () { return typeof g.onFrame === "function"; },
    writable: false,
    configurable: false,
  });
  Object.defineProperty(g, "__mm_event", {
    value: function (stateJson, eventJson) {
      if (typeof g.onEvent !== "function") return undefined;
      const next = g.onEvent(JSON.parse(stateJson), JSON.parse(eventJson));
      return next === undefined ? undefined : JSON.stringify(next);
    },
    writable: false,
    configurable: false,
  });
})();
"#;

/// Deadline as nanoseconds since the program's start; `u64::MAX` when nothing is running.
const NO_DEADLINE: u64 = u64::MAX;

/// One running program with its own runtime. Not `Send`: it lives on the thread that made it,
/// in the helper process or on a thread of its own, never the UI thread.
pub(crate) struct Engine {
    // Field order matters: the context must drop before its runtime.
    context: Context,
    runtime: Runtime,
    limits: Limits,
    start: Instant,
    deadline: Arc<AtomicU64>,
    state: Value,
    state_json: String,
    broken: Option<SandboxError>,
    /// Whether the script has `onFrame`, so it wants a frame clock.
    animates: bool,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("state", &self.state)
            .field("broken", &self.broken)
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Loads `script` with `state` as its first state (`null` when `None`).
    pub(crate) fn new(
        script: &str,
        state: Option<&Value>,
        limits: Limits,
    ) -> Result<Engine, SandboxError> {
        if script.len() > limits.max_script_bytes {
            return Err(SandboxError::ScriptTooLarge {
                bytes: script.len(),
                max: limits.max_script_bytes,
            });
        }
        let state = state.cloned().unwrap_or(Value::Null);
        let state_json = state.to_string();
        if state_json.len() > limits.max_state_bytes {
            return Err(SandboxError::BadOutput(format!(
                "The starting state is {} bytes as JSON; the most is {}.",
                state_json.len(),
                limits.max_state_bytes
            )));
        }
        let runtime = Runtime::new().map_err(|e| SandboxError::Script(e.to_string()))?;
        runtime.set_memory_limit(limits.memory_bytes);
        runtime.set_max_stack_size(limits.stack_bytes);
        let start = Instant::now();
        let deadline = Arc::new(AtomicU64::new(NO_DEADLINE));
        let watch = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let d = watch.load(Ordering::Relaxed);
            d != NO_DEADLINE && elapsed_ns(start) > d
        })));
        // Only the language: no Performance, WeakRef, typed arrays (and with them no
        // SharedArrayBuffer or Atomics), Proxy or DOMException.
        let context = Context::custom::<(
            intrinsic::Date,
            intrinsic::Eval,
            intrinsic::RegExpCompiler,
            intrinsic::RegExp,
            intrinsic::Json,
            intrinsic::MapSet,
            intrinsic::Promise,
        )>(&runtime)
        .map_err(|e| SandboxError::Script(e.to_string()))?;
        let mut program = Engine {
            context,
            runtime,
            limits,
            start,
            deadline,
            state,
            state_json,
            broken: None,
            animates: false,
        };
        program.run(limits.load_ms, |ctx| {
            ctx.eval::<(), _>(PRELUDE).catch(&ctx).map_err(caught)?;
            ctx.eval::<(), _>(script).catch(&ctx).map_err(caught)
        })?;
        // A send at load time isn't a gesture.
        program.take_sent();
        program.animates = program.context.with(|ctx| {
            ctx.globals()
                .get::<_, rquickjs::Function>("__mm_animates")
                .and_then(|f| f.call::<_, bool>(()))
                .unwrap_or(false)
        });
        Ok(program)
    }

    /// The program's state now.
    pub(crate) fn state(&self) -> &Value {
        &self.state
    }

    /// Whether the script has `onFrame` and so wants frames while it's shown.
    pub(crate) fn animates(&self) -> bool {
        self.animates
    }

    /// Hands the program one frame of time: `dt` milliseconds since its last frame and `t` since
    /// its first. True when its state changed; an `onFrame` that returns `undefined` or the same
    /// state says nothing moves, and the app stops asking until the next input.
    pub(crate) fn frame(&mut self, dt: f64, t: f64, size: [f32; 2]) -> Result<bool, SandboxError> {
        if !self.animates {
            return Ok(false);
        }
        let state = self.state_json.clone();
        let [w, h] = size.map(|v| {
            if v.is_finite() {
                f64::from(v.max(0.0))
            } else {
                0.0
            }
        });
        let frame = serde_json::json!({"dt": dt, "t": t, "width": w, "height": h}).to_string();
        let next = self.run(self.limits.call_ms, |ctx| {
            let f: rquickjs::Function = ctx
                .globals()
                .get("__mm_frame")
                .catch(&ctx)
                .map_err(caught)?;
            let out: rquickjs::Value = f.call((state, frame)).catch(&ctx).map_err(caught)?;
            if out.is_undefined() {
                return Ok(None);
            }
            match out.as_string() {
                Some(s) => s.to_string().map(Some).map_err(conversion),
                None => Err(SandboxError::BadOutput(
                    "onFrame() must return a JSON value or undefined.".into(),
                )),
            }
        });
        // A frame isn't a gesture: anything sent is dropped.
        self.take_sent();
        match next? {
            Some(next) if next != self.state_json => {
                self.set_state_json(next)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Asks the program for its drawing at `size` (points).
    pub(crate) fn render(&mut self, size: [f32; 2], dark: bool) -> Result<String, SandboxError> {
        let state = self.state_json.clone();
        let [w, h] = size.map(|v| {
            if v.is_finite() {
                f64::from(v.max(0.0))
            } else {
                0.0
            }
        });
        let max = self.limits.max_svg_bytes;
        let svg = self.run(self.limits.call_ms, |ctx| {
            let f: rquickjs::Function = ctx
                .globals()
                .get("__mm_render")
                .catch(&ctx)
                .map_err(caught)?;
            let out: rquickjs::Value = f.call((state, w, h, dark)).catch(&ctx).map_err(caught)?;
            match out.as_string() {
                Some(s) => s.to_string().map_err(conversion),
                None => Err(SandboxError::BadOutput(format!(
                    "render() must return an SVG string; it returned {}.",
                    out.type_name()
                ))),
            }
        });
        // Anything sent outside a gesture doesn't count.
        self.take_sent();
        let svg = svg?;
        if svg.len() > max {
            return Err(SandboxError::BadOutput(format!(
                "render() returned {} bytes of SVG; the most is {max}.",
                svg.len()
            )));
        }
        Ok(svg)
    }

    /// Hands the program an event on a canvas of `size` points. Returns what it sent, when the
    /// event is a gesture.
    pub(crate) fn event(
        &mut self,
        event: &CanvasEvent,
        size: [f32; 2],
    ) -> Result<Option<Sent>, SandboxError> {
        let state = self.state_json.clone();
        let ev = event.to_json(size).to_string();
        let next = self.run(self.limits.call_ms, |ctx| {
            let f: rquickjs::Function = ctx
                .globals()
                .get("__mm_event")
                .catch(&ctx)
                .map_err(caught)?;
            let out: rquickjs::Value = f.call((state, ev)).catch(&ctx).map_err(caught)?;
            if out.is_undefined() {
                return Ok(None);
            }
            match out.as_string() {
                Some(s) => s.to_string().map(Some).map_err(conversion),
                // JSON.stringify gives undefined for functions and symbols.
                None => Err(SandboxError::BadOutput(
                    "onEvent() must return a JSON value or undefined.".into(),
                )),
            }
        });
        let sent = self.take_sent();
        if let Some(next) = next? {
            self.set_state_json(next)?;
        }
        let sent = match sent {
            Some(raw) if event.is_gesture() => Some(self.check_sent(&raw)?),
            _ => None,
        };
        Ok(sent)
    }

    fn set_state_json(&mut self, next: String) -> Result<(), SandboxError> {
        if next.len() > self.limits.max_state_bytes {
            return Err(SandboxError::BadOutput(format!(
                "The new state is {} bytes as JSON; the most is {}.",
                next.len(),
                self.limits.max_state_bytes
            )));
        }
        let value: Value = serde_json::from_str(&next)
            .map_err(|e| SandboxError::BadOutput(format!("The new state isn't JSON: {e}")))?;
        self.state = value;
        self.state_json = next;
        Ok(())
    }

    fn check_sent(&self, raw: &str) -> Result<Sent, SandboxError> {
        if raw.len() > self.limits.max_send_bytes + self.limits.max_name_len + 8 {
            return Err(SandboxError::BadOutput(format!(
                "send() data is over {} bytes as JSON.",
                self.limits.max_send_bytes
            )));
        }
        let v: Value = serde_json::from_str(raw)
            .map_err(|e| SandboxError::BadOutput(format!("send() data isn't JSON: {e}")))?;
        let (name, data) = match v {
            Value::Array(mut a) if a.len() == 2 => {
                let data = a.pop().unwrap_or(Value::Null);
                let name = a.pop().and_then(|n| n.as_str().map(str::to_string));
                (name.unwrap_or_default(), data)
            }
            _ => return Err(SandboxError::BadOutput("send() was called oddly.".into())),
        };
        let name = name.trim().to_string();
        if name.is_empty() || name.chars().count() > self.limits.max_name_len {
            return Err(SandboxError::BadOutput(format!(
                "send() needs an event name of 1 to {} characters.",
                self.limits.max_name_len
            )));
        }
        if data.to_string().len() > self.limits.max_send_bytes {
            return Err(SandboxError::BadOutput(format!(
                "send() data is over {} bytes as JSON.",
                self.limits.max_send_bytes
            )));
        }
        Ok(Sent { name, data })
    }

    /// What `send` recorded during the last call, cleared.
    fn take_sent(&mut self) -> Option<String> {
        if self.broken.is_some() {
            return None;
        }
        self.context.with(|ctx| {
            let f: rquickjs::Function = ctx.globals().get("__mm_take").ok()?;
            let out: Option<String> = f.call(()).ok()?;
            out
        })
    }

    /// Runs `f` with a time budget. Time-outs and memory failures stop the program for good.
    fn run<T>(
        &mut self,
        ms: u64,
        f: impl FnOnce(rquickjs::Ctx<'_>) -> Result<T, SandboxError>,
    ) -> Result<T, SandboxError> {
        if let Some(e) = &self.broken {
            return Err(SandboxError::Stopped(e.to_string()));
        }
        let budget = ms.saturating_mul(1_000_000);
        let deadline = elapsed_ns(self.start).saturating_add(budget);
        self.deadline.store(deadline, Ordering::Relaxed);
        let out = self.context.with(f);
        let late = elapsed_ns(self.start) > deadline;
        self.deadline.store(NO_DEADLINE, Ordering::Relaxed);
        let out = match out {
            // Past its budget counts as too slow even when it finished: a built-in like a big
            // sort can't be interrupted, and a late answer still held the app up.
            _ if late => Err(SandboxError::TooSlow { ms }),
            Err(SandboxError::Script(m)) if m.contains("interrupted") => {
                Err(SandboxError::TooSlow { ms })
            }
            // When even the "out of memory" error can't be made, QuickJS throws null instead,
            // which is how most scripts that eat memory end. A script that throws null itself is
            // stopped the same way: rare, and the safe side.
            Err(SandboxError::Script(m))
                if m.contains("out of memory")
                    || m == "threw null"
                    || m.contains("stack overflow")
                    || m.contains("Maximum call stack size exceeded") =>
            {
                Err(SandboxError::OutOfMemory)
            }
            other => other,
        };
        if let Err(e @ (SandboxError::TooSlow { .. } | SandboxError::OutOfMemory)) = &out {
            self.broken = Some(e.clone());
            self.runtime.run_gc();
        }
        out
    }
}

/// A JavaScript string that couldn't become a Rust one: out of memory, or not text.
fn conversion(e: rquickjs::Error) -> SandboxError {
    let m = e.to_string();
    if matches!(e, rquickjs::Error::Allocation) || m.contains("memory") {
        SandboxError::OutOfMemory
    } else {
        SandboxError::BadOutput(m)
    }
}

fn elapsed_ns(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX - 1)
}

/// Turns a JavaScript error into a short message, without the engine's internals.
fn caught(e: CaughtError<'_>) -> SandboxError {
    let msg = match e {
        CaughtError::Exception(ex) => {
            let m = ex.message().unwrap_or_default();
            match ex.stack() {
                Some(s) if m.is_empty() => s,
                _ => m,
            }
        }
        CaughtError::Value(v) => format!("threw {}", v.type_name()),
        CaughtError::Error(e) => e.to_string(),
    };
    let msg: String = msg.chars().take(300).collect();
    SandboxError::Script(if msg.is_empty() {
        "unknown error".into()
    } else {
        msg
    })
}
