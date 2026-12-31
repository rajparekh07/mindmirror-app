//! Random and mangled input must come back as errors, never a crash.

use crate::common::page::Rng;
use crate::common::*;
use mm_ui::{Limits, NoteSurfaces, find_a2ui_blocks, parse_text, parse_ui_show};
use serde_json::{Map, Value, json};

const WORDS: &[&str] = &[
    "version",
    "1.0",
    "createSurface",
    "updateComponents",
    "updateDataModel",
    "deleteSurface",
    "surfaceId",
    "components",
    "component",
    "id",
    "root",
    "children",
    "child",
    "text",
    "Text",
    "Column",
    "Row",
    "Card",
    "Button",
    "Board",
    "List",
    "Image",
    "@path",
    "@call",
    "args",
    "action",
    "event",
    "name",
    "value",
    "path",
    "/a",
    "-",
    "~",
    "slot",
    "metadata",
    "extensions",
    "mindmirror",
    "wholeNote",
    "componentId",
    "openUrl",
    "formatString",
    "",
];

fn random_value(r: &mut Rng, depth: u32) -> Value {
    let pick = if depth > 5 { r.below(5) } else { r.below(8) };
    match pick {
        0 => Value::Null,
        1 => Value::Bool(r.below(2) == 0),
        2 => json!(r.below(1000) as i64 - 500),
        3 | 4 => Value::String(WORDS[r.below(WORDS.len() as u64) as usize].to_string()),
        5 => Value::Array(
            (0..r.below(4))
                .map(|_| random_value(r, depth + 1))
                .collect(),
        ),
        _ => {
            let mut m = Map::new();
            for _ in 0..r.below(5) {
                let k = WORDS[r.below(WORDS.len() as u64) as usize].to_string();
                m.insert(k, random_value(r, depth + 1));
            }
            Value::Object(m)
        }
    }
}

/// Replaces one random node of `v` with a random value.
fn mutate(r: &mut Rng, v: &mut Value) {
    match v {
        Value::Array(items) if !items.is_empty() && r.below(3) > 0 => {
            let i = r.below(items.len() as u64) as usize;
            mutate(r, &mut items[i]);
        }
        Value::Object(m) if !m.is_empty() && r.below(3) > 0 => {
            let keys: Vec<String> = m.keys().cloned().collect();
            let k = &keys[r.below(keys.len() as u64) as usize];
            if r.below(5) == 0 {
                m.remove(k);
            } else if let Some(x) = m.get_mut(k) {
                mutate(r, x);
            }
        }
        _ => *v = random_value(r, 3),
    }
}

fn good() -> Value {
    json!([
        create_in("s", "margin", json!([
            {"id": "root", "component": "Column", "children": ["t", "b", "l"]},
            {"id": "t", "component": "Text", "text": {"@call": "formatString", "args": {"value": "Hi ${/n}"}}},
            {"id": "b", "component": "Button", "child": "bl", "action": {"event": {"name": "go", "context": {"x": {"@path": "/x"}}}}},
            {"id": "bl", "component": "Text", "text": "Go"},
            {"id": "l", "component": "List", "children": {"componentId": "item", "path": "/items"}},
            {"id": "item", "component": "CheckBox", "label": {"@path": "name"}, "value": {"@path": "done"}}
        ])),
        {"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/items", "value": [{"name": "a", "done": true}]}},
        update("s", json!([text("t")])),
        {"version": "1.0", "deleteSurface": {"surfaceId": "s"}}
    ])
}

#[test]
fn the_unmutated_payload_is_valid() {
    let mut n = NoteSurfaces::new(Limits::default());
    apply(&mut n, &agent(), good()).unwrap();
}

#[test]
fn mutated_payloads_never_panic() {
    let mut r = Rng(42);
    let mut rejected = 0;
    for _ in 0..5000 {
        let mut v = good();
        for _ in 0..1 + r.below(3) {
            mutate(&mut r, &mut v);
        }
        let mut n = NoteSurfaces::new(Limits::default());
        match parse_ui_show(&v, &Limits::default()) {
            Ok(p) => {
                if n.apply(&agent(), &p).is_err() {
                    rejected += 1;
                }
            }
            Err(e) => {
                rejected += 1;
                assert!(!e.to_tool_error().is_empty());
            }
        }
    }
    assert!(
        rejected > 1000,
        "mutations should mostly be caught: {rejected}"
    );
}

#[test]
fn random_values_never_panic() {
    let mut r = Rng(7);
    for _ in 0..5000 {
        let v = random_value(&mut r, 0);
        let _ = parse_ui_show(&v, &Limits::default());
    }
}

#[test]
fn random_text_never_panics() {
    let mut r = Rng(99);
    let alphabet: Vec<char> = "{}[]\":,`~ \n\r\t\\a2uiA2UI0189-_/@é✓".chars().collect();
    for _ in 0..3000 {
        let len = r.below(200) as usize;
        let s: String = (0..len)
            .map(|_| alphabet[r.below(alphabet.len() as u64) as usize])
            .collect();
        let _ = parse_text(&s, &Limits::default());
        for b in find_a2ui_blocks(&s) {
            let _ = parse_text(b.body, &Limits::default());
        }
    }
}
