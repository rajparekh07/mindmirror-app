//! The Canvas component: its type, its height limits and reading it from JSON.

use serde_json::Value;

use super::{Kind, optional_string};
use crate::error::Cx;
use crate::read::Obj;
use crate::value::DynString;

/// mindmirror's Canvas: a free-form drawing for anything the other components can't build
/// (charts, diagrams, small games, custom widgets).
///
/// The agent gives an SVG drawing, a script, or both. A script runs in mm-sandbox: its
/// `render(state, size)` returns the SVG, its `onEvent(state, event)` answers the user's pointer
/// and keys, and `send(name, data)` during a click or key sends an event to the agent. Without a
/// script, `svg` is drawn as it is (bind it to the data model to update it).
#[derive(Debug, Clone, PartialEq)]
pub struct Canvas {
    /// Height in points, 40 to 1200. The width fills the slot.
    pub height: f32,
    pub svg: Option<DynString>,
    pub script: Option<String>,
    /// The script's first state.
    pub state: Option<Value>,
    /// What the drawing shows, for VoiceOver.
    pub label: Option<DynString>,
    /// The script waits for the user's Run before it starts; until then `svg` (its last
    /// drawing) is shown. Kept cards come back paused, so opening a note runs nothing.
    pub paused: bool,
}

/// Canvas heights, in points.
pub const CANVAS_MIN_HEIGHT: f64 = 40.0;
pub const CANVAS_MAX_HEIGHT: f64 = 1200.0;
const CANVAS_DEFAULT_HEIGHT: f32 = 240.0;

pub(super) fn canvas(cx: &mut Cx, o: &mut Obj) -> Option<Kind> {
    let limits = mm_sandbox::Limits::default();
    let height = match o.number(cx, "height") {
        None => CANVAS_DEFAULT_HEIGHT,
        Some(h) if (CANVAS_MIN_HEIGHT..=CANVAS_MAX_HEIGHT).contains(&h) => h as f32,
        Some(h) => {
            cx.invalid(
                o.at("height"),
                format!(
                    "\"height\" must be {CANVAS_MIN_HEIGHT} to {CANVAS_MAX_HEIGHT} points; got {h}."
                ),
            );
            return None;
        }
    };
    let svg = optional_string(cx, o, "svg");
    let script = o.string(cx, "script");
    let state = o.get("state").cloned();
    let label = optional_string(cx, o, "label");
    let paused = o.boolean(cx, "paused").unwrap_or(false);
    if svg.is_none() && script.is_none() {
        cx.invalid(
            o.at("svg"),
            "A Canvas needs \"svg\" (an SVG drawing) or \"script\" (JavaScript whose render(state, size) returns SVG).",
        );
        return None;
    }
    if let Some(s) = &script
        && s.len() > limits.max_script_bytes
    {
        cx.invalid(
            o.at("script"),
            format!(
                "\"script\" is {} bytes; the most is {}.",
                s.len(),
                limits.max_script_bytes
            ),
        );
        return None;
    }
    if let Some(DynString::Literal(s)) = &svg
        && s.len() > limits.max_svg_bytes
    {
        cx.invalid(
            o.at("svg"),
            format!(
                "\"svg\" is {} bytes; the most is {}.",
                s.len(),
                limits.max_svg_bytes
            ),
        );
        return None;
    }
    if let Some(st) = &state {
        let n = st.to_string().len();
        if n > limits.max_state_bytes {
            cx.invalid(
                o.at("state"),
                format!(
                    "\"state\" is {n} bytes as JSON; the most is {}.",
                    limits.max_state_bytes
                ),
            );
            return None;
        }
    }
    Some(Kind::Canvas(Canvas {
        height,
        svg,
        script,
        state,
        label,
        paused,
    }))
}
