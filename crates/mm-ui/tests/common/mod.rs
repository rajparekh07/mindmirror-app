#![allow(dead_code)]

use mm_ui::{AgentId, Change, ErrorCode, Limits, NoteSurfaces, Payload, UiErrors, parse_ui_show};
use serde_json::{Value, json};

pub fn agent() -> AgentId {
    AgentId::new("claude")
}

pub fn other_agent() -> AgentId {
    AgentId::new("gemini")
}

pub fn parse(v: Value) -> Payload {
    match parse_ui_show(&v, &Limits::default()) {
        Ok(p) => p,
        Err(e) => panic!("expected {v} to parse, got:\n{e}"),
    }
}

pub fn parse_err(v: Value) -> UiErrors {
    match parse_ui_show(&v, &Limits::default()) {
        Ok(p) => panic!("expected an error for {v}, got {p:?}"),
        Err(e) => e,
    }
}

/// Asserts some problem has `code` and a message containing `needle`.
pub fn assert_has(errors: &UiErrors, code: ErrorCode, needle: &str) {
    assert!(
        errors
            .errors()
            .iter()
            .any(|e| e.code == code && e.message.contains(needle)),
        "expected {code} containing {needle:?}, got:\n{errors}"
    );
}

/// Asserts some problem has `code` at `path`.
pub fn assert_at(errors: &UiErrors, code: ErrorCode, path: &str) {
    assert!(
        errors
            .errors()
            .iter()
            .any(|e| e.code == code && e.path == path),
        "expected {code} at {path:?}, got:\n{errors}"
    );
}

pub fn create(surface: &str, components: Value) -> Value {
    json!({"version": "1.0", "createSurface": {"surfaceId": surface, "components": components}})
}

pub fn create_in(surface: &str, slot: &str, components: Value) -> Value {
    json!({"version": "1.0", "createSurface": {
        "surfaceId": surface,
        "components": components,
        "metadata": {"extensions": {"mindmirror": {"slot": slot}}}
    }})
}

pub fn update(surface: &str, components: Value) -> Value {
    json!({"version": "1.0", "updateComponents": {"surfaceId": surface, "components": components}})
}

pub fn text(id: &str) -> Value {
    json!({"id": id, "component": "Text", "text": "hi"})
}

/// A component nested in a single component, for testing other parts of a message.
pub fn one(component: Value) -> Value {
    create("s", json!([component]))
}

pub fn apply(note: &mut NoteSurfaces, who: &AgentId, v: Value) -> Result<Vec<Change>, UiErrors> {
    note.apply(who, &parse(v))
}
pub mod gallery;
pub mod page;
