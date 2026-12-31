//! Small helpers for walking JSON with good error messages.

use serde_json::{Map, Value};

use crate::error::{Cx, ptr, type_name};

/// Reads the keys of one JSON object, and reports any key nobody asked for.
pub(crate) struct Obj<'v> {
    map: &'v Map<String, Value>,
    path: String,
    what: String,
    allowed: Vec<&'static str>,
}

impl<'v> Obj<'v> {
    /// `what` names the object in messages, like `a Text component`.
    pub fn new(cx: &mut Cx, path: &str, v: &'v Value, what: &str) -> Option<Self> {
        match v {
            Value::Object(map) => Some(Obj {
                map,
                path: path.to_string(),
                what: what.to_string(),
                allowed: Vec::new(),
            }),
            other => {
                cx.invalid(
                    path,
                    format!("{what} must be a JSON object, not {}.", type_name(other)),
                );
                None
            }
        }
    }

    /// Path of a key in this object.
    pub fn at(&self, key: &str) -> String {
        ptr(&self.path, key)
    }

    /// Marks `key` as known and returns its value if present.
    pub fn get(&mut self, key: &'static str) -> Option<&'v Value> {
        if !self.allowed.contains(&key) {
            self.allowed.push(key);
        }
        self.map.get(key)
    }

    /// Like [`Obj::get`], but reports a missing key.
    pub fn require(&mut self, cx: &mut Cx, key: &'static str) -> Option<&'v Value> {
        let v = self.get(key);
        if v.is_none() {
            cx.invalid(
                self.path.clone(),
                format!("{} needs a \"{key}\" property.", self.what),
            );
        }
        v
    }

    /// Optional string property.
    pub fn string(&mut self, cx: &mut Cx, key: &'static str) -> Option<String> {
        let v = self.get(key)?;
        match v {
            Value::String(s) => Some(s.clone()),
            other => {
                cx.invalid(
                    self.at(key),
                    format!("\"{key}\" must be a string, not {}.", type_name(other)),
                );
                None
            }
        }
    }

    /// Optional boolean property.
    pub fn boolean(&mut self, cx: &mut Cx, key: &'static str) -> Option<bool> {
        let v = self.get(key)?;
        match v {
            Value::Bool(b) => Some(*b),
            other => {
                cx.invalid(
                    self.at(key),
                    format!("\"{key}\" must be true or false, not {}.", type_name(other)),
                );
                None
            }
        }
    }

    /// Optional finite number property.
    pub fn number(&mut self, cx: &mut Cx, key: &'static str) -> Option<f64> {
        let v = self.get(key)?;
        number(cx, &self.at(key), key, v)
    }

    /// Optional string property that must be one of `options`. Returns the default if absent.
    pub fn choice(
        &mut self,
        cx: &mut Cx,
        key: &'static str,
        options: &[&'static str],
        default: &'static str,
    ) -> &'static str {
        let Some(v) = self.get(key) else {
            return default;
        };
        if let Value::String(s) = v
            && let Some(o) = options.iter().find(|o| **o == s.as_str())
        {
            return o;
        }
        cx.invalid(
            self.at(key),
            format!(
                "\"{key}\" must be one of {}; got {}.",
                list(options),
                short(v)
            ),
        );
        default
    }

    /// Reports keys that were never asked for.
    pub fn finish(self, cx: &mut Cx) {
        for key in self.map.keys() {
            if !self.allowed.contains(&key.as_str()) {
                let mut allowed: Vec<&str> = self.allowed.clone();
                allowed.sort_unstable();
                cx.invalid(
                    ptr(&self.path, key),
                    format!(
                        "{} has no \"{key}\" property. Allowed: {}.",
                        self.what,
                        allowed.join(", ")
                    ),
                );
            }
        }
    }
}

pub(crate) fn number(cx: &mut Cx, path: &str, key: &str, v: &Value) -> Option<f64> {
    match v.as_f64() {
        Some(n) if v.is_number() && n.is_finite() => Some(n),
        _ => {
            cx.invalid(
                path,
                format!("\"{key}\" must be a number, not {}.", type_name(v)),
            );
            None
        }
    }
}

/// `"a", "b" or "c"`.
pub(crate) fn list(options: &[&str]) -> String {
    match options {
        [] => String::new(),
        [one] => format!("\"{one}\""),
        [rest @ .., last] => {
            let head: Vec<String> = rest.iter().map(|o| format!("\"{o}\"")).collect();
            format!("{} or \"{last}\"", head.join(", "))
        }
    }
}

/// A value shortened for an error message.
pub(crate) fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 60 {
        let cut: String = s.chars().take(57).collect();
        format!("{cut}...")
    } else {
        s
    }
}

/// True if `s` is a valid A2UI component id (a Unicode identifier, UAX #31).
pub fn is_component_id(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c == '_' || unicode_ident::is_xid_start(c) => {}
        _ => return false,
    }
    chars.all(unicode_ident::is_xid_continue)
}

/// Reads a component id reference.
pub(crate) fn component_id(cx: &mut Cx, path: &str, v: &Value) -> Option<String> {
    match v {
        Value::String(s) if is_component_id(s) => Some(s.clone()),
        Value::String(s) => {
            cx.invalid(
                path,
                format!(
                    "\"{s}\" is not a valid component id. Ids start with a letter or _ and use only letters, digits and _ (\"user_card\", not \"user-card\" or \"1st\")."
                ),
            );
            None
        }
        other => {
            cx.invalid(
                path,
                format!("A component id must be a string, not {}.", type_name(other)),
            );
            None
        }
    }
}
