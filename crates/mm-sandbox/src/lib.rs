//! mm-sandbox: runs the small JavaScript programs agents put in a `Canvas`.
//!
//! A program defines two functions:
//!
//! ```js
//! function render(state, size) { return `<svg ...>...</svg>`; }   // required
//! function onEvent(state, event) { return newState; }             // optional
//! ```
//!
//! `size` is `{width, height, dark}`. `event` is one of
//! `{type: "down"|"up"|"move", x, y, button}`, `{type: "leave"}` or
//! `{type: "key", key, shift, alt, cmd}`, each with the canvas's `width` and `height`.
//! Returning `undefined` from `onEvent` keeps the state. While handling an `up` or a `key` (the
//! user's click or key press) the program may call `send(name, data)` once to send an event to
//! the agent that drew it; anything else it sends is dropped. The Rust side decides what counts,
//! so a program can't forge a gesture.
//!
//! The sandbox is QuickJS with only the language's own built-ins: no file, network, process,
//! timer or module APIs. Each program has its own runtime with a memory cap, a stack cap and a
//! time budget per call ([`Limits`]).
//!
//! QuickJS checks its time budget only between bytecode steps, so one native built-in (sorting
//! a huge array, printing a huge BigInt) can run on for minutes. So the engine never runs on the
//! caller's thread: each [`Program`] is a handle to an engine in a helper process
//! ([`use_helper_process`], [`run_worker_if_asked`]) that is killed when a call runs over, which
//! also contains any memory bug in the C engine. Without a helper (tests), the engine runs on a
//! thread of its own that is abandoned instead; an app with no helper calls [`refuse_scripts`].
//! Loading never blocks ([`Program::start`], [`Program::ready`]); each later call waits at most
//! twice its budget plus a little, and a program that breaks a limit stops for good
//! ([`Program::broken`]).
//!
//! No Rune here: mm-ui draws the SVG.

mod engine;
mod handle;
mod worker;

pub use handle::{Program, refuse_scripts, set_waker, use_helper_process};
pub use worker::{WORKER_FLAG, run_worker_if_asked};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What a program may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Memory the program's runtime may allocate.
    pub memory_bytes: usize,
    /// Native stack the runtime may use, which bounds recursion.
    pub stack_bytes: usize,
    /// Time for one call (render or event), in milliseconds.
    pub call_ms: u64,
    /// Time for loading the script (its top level), in milliseconds.
    pub load_ms: u64,
    /// Largest script.
    pub max_script_bytes: usize,
    /// Largest SVG one render may return.
    pub max_svg_bytes: usize,
    /// Largest state, as JSON.
    pub max_state_bytes: usize,
    /// Largest data one `send` may carry, as JSON.
    pub max_send_bytes: usize,
    /// Longest event name for `send`.
    pub max_name_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory_bytes: 32 << 20,
            stack_bytes: 512 << 10,
            call_ms: 50,
            load_ms: 200,
            max_script_bytes: 64 << 10,
            max_svg_bytes: 1 << 20,
            max_state_bytes: 16 << 10,
            max_send_bytes: 16 << 10,
            max_name_len: 64,
        }
    }
}

/// Why a program stopped or a call failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SandboxError {
    /// The script is bigger than [`Limits::max_script_bytes`].
    ScriptTooLarge { bytes: usize, max: usize },
    /// A call ran past its time budget.
    TooSlow { ms: u64 },
    /// The program ran out of memory or stack.
    OutOfMemory,
    /// The script threw, or has a syntax error. The message is the script's own.
    Script(String),
    /// The program gave back something it shouldn't (no `render`, a non-string SVG, a state that
    /// isn't JSON, something too big).
    BadOutput(String),
    /// The program stopped earlier and won't run again.
    Stopped(String),
    /// The helper the program runs in couldn't start or went away.
    HelperFailed(String),
    /// The program is still loading; ask again once the waker ([`set_waker`]) has run.
    Loading,
}

impl std::fmt::Display for SandboxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SandboxError::ScriptTooLarge { bytes, max } => {
                write!(f, "The script is {bytes} bytes; the most is {max}.")
            }
            SandboxError::TooSlow { ms } => write!(f, "The script took longer than {ms} ms."),
            SandboxError::OutOfMemory => f.write_str("The script ran out of memory."),
            SandboxError::Script(m) => write!(f, "Script error: {m}"),
            SandboxError::BadOutput(m) => f.write_str(m),
            SandboxError::Stopped(m) => write!(f, "The script stopped: {m}"),
            SandboxError::HelperFailed(m) => write!(f, "The script couldn't run: {m}"),
            SandboxError::Loading => f.write_str("The script is starting."),
        }
    }
}

impl std::error::Error for SandboxError {}

/// Something the user did on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CanvasEvent {
    Down {
        x: f32,
        y: f32,
        button: u8,
    },
    Up {
        x: f32,
        y: f32,
        button: u8,
    },
    Move {
        x: f32,
        y: f32,
    },
    Leave,
    Key {
        key: String,
        shift: bool,
        alt: bool,
        cmd: bool,
    },
}

impl CanvasEvent {
    /// A release (the end of a click) or a key: something the user meant, so the program may
    /// `send` once. A press isn't, so one click sends at most once.
    pub fn is_gesture(&self) -> bool {
        matches!(self, CanvasEvent::Up { .. } | CanvasEvent::Key { .. })
    }

    pub(crate) fn to_json(&self, size: [f32; 2]) -> Value {
        let n = |v: f32| -> Value {
            let v = if v.is_finite() { v } else { 0.0 };
            json!((f64::from(v) * 100.0).round() / 100.0)
        };
        let mut v = match self {
            CanvasEvent::Down { x, y, button } => {
                json!({"type": "down", "x": n(*x), "y": n(*y), "button": button})
            }
            CanvasEvent::Up { x, y, button } => {
                json!({"type": "up", "x": n(*x), "y": n(*y), "button": button})
            }
            CanvasEvent::Move { x, y } => json!({"type": "move", "x": n(*x), "y": n(*y)}),
            CanvasEvent::Leave => json!({"type": "leave"}),
            CanvasEvent::Key {
                key,
                shift,
                alt,
                cmd,
            } => json!({"type": "key", "key": key, "shift": shift, "alt": alt, "cmd": cmd}),
        };
        if let Value::Object(m) = &mut v {
            m.insert("width".into(), n(size[0]));
            m.insert("height".into(), n(size[1]));
        }
        v
    }
}

/// What a program sent to its agent while handling a gesture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    pub name: String,
    pub data: Value,
}
