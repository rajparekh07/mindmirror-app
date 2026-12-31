//! Dynamic values, data bindings, function calls, actions and child lists.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::catalog::{self, ArgKind, Catalog, ReturnType};
use crate::error::{Cx, ErrorCode, ptr, type_name};
use crate::read::{Obj, component_id, list, number, short};

/// A JSON Pointer into the surface's data model. Absolute when it starts with `/`; otherwise
/// relative to the current list item inside a template.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DataPath(pub String);

impl DataPath {
    pub fn is_absolute(&self) -> bool {
        self.0.starts_with('/')
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A string literal, a binding, or a function call that gives a string.
#[derive(Debug, Clone, PartialEq)]
pub enum DynString {
    Literal(String),
    Path(DataPath),
    Call(FunctionCall),
}

/// A number literal, a binding, or a function call that gives a number.
#[derive(Debug, Clone, PartialEq)]
pub enum DynNumber {
    Literal(f64),
    Path(DataPath),
    Call(FunctionCall),
}

/// A boolean literal, a binding, or a function call that gives a boolean or validation result.
#[derive(Debug, Clone, PartialEq)]
pub enum DynBool {
    Literal(bool),
    Path(DataPath),
    Call(FunctionCall),
}

/// A literal list of strings, a binding, or a function call.
#[derive(Debug, Clone, PartialEq)]
pub enum DynStringList {
    Literal(Vec<String>),
    Path(DataPath),
    Call(FunctionCall),
}

/// Any literal JSON value, a binding, or a function call.
#[derive(Debug, Clone, PartialEq)]
pub enum DynValue {
    Literal(Value),
    Path(DataPath),
    Call(FunctionCall),
}

/// A call to a catalog function or the `@index` system function.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionCall {
    pub name: String,
    pub catalog_id: Option<String>,
    pub args: BTreeMap<String, FnArg>,
}

/// One checked function argument.
#[derive(Debug, Clone, PartialEq)]
pub enum FnArg {
    Any(DynValue),
    Str(DynString),
    Num(DynNumber),
    Bool(DynBool),
    Bools(Vec<DynBool>),
    Literal(Value),
}

/// What a button does when pressed.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Sends an event to the agent as a new prompt in the same session.
    Event {
        name: String,
        user_message: Option<DynString>,
        context: BTreeMap<String, DynValue>,
    },
    /// Runs a function in mindmirror, like `openUrl`.
    Call(FunctionCall),
}

/// A container's children.
#[derive(Debug, Clone, PartialEq)]
pub enum ChildList {
    /// Fixed component ids.
    Static(Vec<String>),
    /// One child per item of the array at `path`, each drawn from `component_id`.
    Template {
        component_id: String,
        path: DataPath,
    },
}

impl ChildList {
    pub fn ids(&self) -> Vec<&str> {
        match self {
            ChildList::Static(ids) => ids.iter().map(String::as_str).collect(),
            ChildList::Template { component_id, .. } => vec![component_id.as_str()],
        }
    }
}

/// A renderer-side validation rule on an input.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckRule {
    pub condition: DynBool,
    pub message: Option<String>,
}

/// Screen-reader attributes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Accessibility {
    pub label: Option<DynString>,
    pub description: Option<DynString>,
    pub live: Live,
    pub hidden: Option<DynBool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Live {
    #[default]
    Off,
    Polite,
    Assertive,
}

/// The type a position in the schema expects, used to check what a function call returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    String,
    Number,
    Boolean,
    StringList,
    Any,
}

impl Want {
    fn accepts(self, r: ReturnType) -> bool {
        match self {
            Want::String => r == ReturnType::String,
            Want::Number => r == ReturnType::Number,
            Want::Boolean => matches!(r, ReturnType::Boolean | ReturnType::Validation),
            Want::StringList => false,
            Want::Any => r != ReturnType::Void,
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Want::String => "a string",
            Want::Number => "a number",
            Want::Boolean => "a boolean",
            Want::StringList => "a list of strings",
            Want::Any => "a value",
        }
    }
}

/// Where a value sits, which decides whether a binding or call is allowed and what it must give.
enum Bound {
    Path(DataPath),
    Call(FunctionCall),
}

/// If `v` is `{"@path": ...}` or `{"@call": ...}`, reads it. Returns `None` when `v` is neither
/// (and reports nothing); returns `Some(None)` when it is one but is broken (and reports it).
fn bound(cx: &mut Cx, path: &str, v: &Value, want: Want) -> Option<Option<Bound>> {
    let Value::Object(map) = v else {
        return None;
    };
    if map.contains_key("@path") {
        return Some(data_binding(cx, path, v).map(Bound::Path));
    }
    if map.contains_key("@call") {
        return Some(function_call(cx, path, v, want, false).map(Bound::Call));
    }
    None
}

/// Reads `{"@path": "/x"}`.
pub(crate) fn data_binding(cx: &mut Cx, path: &str, v: &Value) -> Option<DataPath> {
    let mut o = Obj::new(cx, path, v, "A data binding")?;
    let p = o.require(cx, "@path");
    let at = o.at("@path");
    o.finish(cx);
    match p? {
        Value::String(s) => {
            if let Err(why) = check_pointer(s) {
                cx.invalid(at, why);
                return None;
            }
            Some(DataPath(s.clone()))
        }
        other => {
            cx.invalid(
                at,
                format!(
                    "\"@path\" must be a string JSON Pointer like \"/user/name\", not {}.",
                    type_name(other)
                ),
            );
            None
        }
    }
}

/// Checks the `~` escapes of a JSON Pointer (absolute or relative).
pub(crate) fn check_pointer(s: &str) -> Result<(), String> {
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '~' && !matches!(chars.next(), Some('0') | Some('1')) {
            return Err(format!(
                "\"{s}\" is not a valid JSON Pointer: \"~\" must be followed by 0 or 1 (\"~0\" is ~, \"~1\" is /)."
            ));
        }
    }
    Ok(())
}

/// Splits an absolute JSON Pointer into unescaped tokens. `""` and `"/"` mean the root.
pub fn pointer_tokens(s: &str) -> Result<Vec<String>, String> {
    check_pointer(s)?;
    if s.is_empty() || s == "/" {
        return Ok(Vec::new());
    }
    if !s.starts_with('/') {
        return Err(format!(
            "\"{s}\" must be an absolute JSON Pointer starting with \"/\"."
        ));
    }
    Ok(s[1..]
        .split('/')
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect())
}

pub(crate) fn dyn_string(cx: &mut Cx, path: &str, key: &str, v: &Value) -> Option<DynString> {
    if let Value::String(s) = v {
        return Some(DynString::Literal(s.clone()));
    }
    match bound(cx, path, v, Want::String) {
        Some(Some(Bound::Path(p))) => Some(DynString::Path(p)),
        Some(Some(Bound::Call(c))) => Some(DynString::Call(c)),
        Some(None) => None,
        None => {
            cx.invalid(path, expected(key, "a string", v));
            None
        }
    }
}

pub(crate) fn dyn_number(cx: &mut Cx, path: &str, key: &str, v: &Value) -> Option<DynNumber> {
    if v.is_number() {
        return number(cx, path, key, v).map(DynNumber::Literal);
    }
    match bound(cx, path, v, Want::Number) {
        Some(Some(Bound::Path(p))) => Some(DynNumber::Path(p)),
        Some(Some(Bound::Call(c))) => Some(DynNumber::Call(c)),
        Some(None) => None,
        None => {
            cx.invalid(path, expected(key, "a number", v));
            None
        }
    }
}

pub(crate) fn dyn_bool(cx: &mut Cx, path: &str, key: &str, v: &Value) -> Option<DynBool> {
    if let Value::Bool(b) = v {
        return Some(DynBool::Literal(*b));
    }
    match bound(cx, path, v, Want::Boolean) {
        Some(Some(Bound::Path(p))) => Some(DynBool::Path(p)),
        Some(Some(Bound::Call(c))) => Some(DynBool::Call(c)),
        Some(None) => None,
        None => {
            cx.invalid(path, expected(key, "true or false", v));
            None
        }
    }
}

pub(crate) fn dyn_string_list(
    cx: &mut Cx,
    path: &str,
    key: &str,
    v: &Value,
) -> Option<DynStringList> {
    if let Value::Array(items) = v {
        let mut out = Vec::with_capacity(items.len());
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            match item {
                Value::String(s) => out.push(s.clone()),
                other => {
                    ok = false;
                    cx.invalid(
                        ptr(path, i),
                        format!(
                            "Items of \"{key}\" must be strings, not {}.",
                            type_name(other)
                        ),
                    );
                }
            }
        }
        return ok.then_some(DynStringList::Literal(out));
    }
    match bound(cx, path, v, Want::StringList) {
        Some(Some(Bound::Path(p))) => Some(DynStringList::Path(p)),
        Some(Some(Bound::Call(c))) => Some(DynStringList::Call(c)),
        Some(None) => None,
        None => {
            cx.invalid(path, expected(key, "an array of strings", v));
            None
        }
    }
}

pub(crate) fn dyn_value(cx: &mut Cx, path: &str, key: &str, v: &Value) -> Option<DynValue> {
    match bound(cx, path, v, Want::Any) {
        Some(Some(Bound::Path(p))) => Some(DynValue::Path(p)),
        Some(Some(Bound::Call(c))) => Some(DynValue::Call(c)),
        Some(None) => None,
        None => {
            if let Value::Object(map) = v {
                for k in map.keys() {
                    if k.starts_with('@') && !k.starts_with("@@") {
                        cx.invalid(
                            ptr(path, k),
                            format!(
                                "\"{key}\" is a literal object, and keys starting with @ are reserved (only \"@path\" or \"@call\" may be used, on their own)."
                            ),
                        );
                        return None;
                    }
                }
            }
            if v.is_null() {
                cx.invalid(path, format!("\"{key}\" can't be null."));
                return None;
            }
            Some(DynValue::Literal(v.clone()))
        }
    }
}

fn expected(key: &str, what: &str, v: &Value) -> String {
    format!(
        "\"{key}\" must be {what}, a binding like {{\"@path\": \"/x\"}}, or a function call like {{\"@call\": \"formatString\", \"args\": {{...}}}}; got {}.",
        short(v)
    )
}

/// Reads a function call. `in_action` is true only for a button's `action.functionCall`, the
/// one place a function that needs a user's click (like `openUrl`) may run.
pub(crate) fn function_call(
    cx: &mut Cx,
    path: &str,
    v: &Value,
    want: Want,
    in_action: bool,
) -> Option<FunctionCall> {
    let mut o = Obj::new(cx, path, v, "A function call")?;
    let name = o.require(cx, "@call");
    let catalog_id = o.string(cx, "catalogId");
    let args_v = o.get("args");
    let args_at = o.at("args");
    let name_at = o.at("@call");
    o.finish(cx);

    let name = match name? {
        Value::String(s) => s.clone(),
        other => {
            cx.invalid(
                name_at,
                format!(
                    "\"@call\" must be a function name, not {}.",
                    type_name(other)
                ),
            );
            return None;
        }
    };
    if let Some(id) = &catalog_id
        && Catalog::resolve(id).is_none()
    {
        cx.push(
            ErrorCode::Catalog,
            ptr(path, "catalogId"),
            format!(
                "Unknown catalog \"{id}\". Use {}.",
                catalog::known_catalogs()
            ),
        );
        return None;
    }
    let Some(spec) = catalog::function(&name) else {
        cx.push(
            ErrorCode::Catalog,
            name_at,
            format!(
                "Unknown function \"{name}\". Available: {}, and @index inside list templates.",
                catalog::function_names()
            ),
        );
        return None;
    };
    if spec.user_activation && !in_action {
        cx.push(
            ErrorCode::Expression,
            name_at,
            format!(
                "\"{name}\" only runs when the user presses a button, so it can only be used as a Button's action: {{\"functionCall\": {{\"@call\": \"{name}\", ...}}}}."
            ),
        );
        return None;
    }
    if !in_action && !want.accepts(spec.returns) {
        cx.invalid(
            name_at,
            format!(
                "\"{name}\" gives {}, but {} is needed here.",
                spec.returns.describe(),
                want.describe()
            ),
        );
        return None;
    }

    let mut args = BTreeMap::new();
    let empty = Value::Object(Default::default());
    let args_v = match args_v {
        Some(a) => a,
        None if spec.required.is_empty() => &empty,
        None => {
            cx.invalid(
                path,
                format!("\"{name}\" needs \"args\" with {}.", list(spec.required)),
            );
            return None;
        }
    };
    let Value::Object(map) = args_v else {
        cx.invalid(
            args_at,
            format!("\"args\" must be an object, not {}.", type_name(args_v)),
        );
        return None;
    };
    let before = cx.errors.len();
    for req in spec.required {
        if !map.contains_key(*req) {
            cx.invalid(
                args_at.clone(),
                format!("\"{name}\" needs the argument \"{req}\"."),
            );
        }
    }
    if !spec.one_of.is_empty() && !spec.one_of.iter().any(|k| map.contains_key(*k)) {
        cx.invalid(
            args_at.clone(),
            format!("\"{name}\" needs at least one of {}.", list(spec.one_of)),
        );
    }
    for (k, av) in map {
        let at = ptr(&args_at, k);
        let Some((_, kind)) = spec.args.iter().find(|(a, _)| a == k) else {
            let names: Vec<&str> = spec.args.iter().map(|(a, _)| *a).collect();
            cx.invalid(
                at,
                format!(
                    "\"{name}\" has no argument \"{k}\". Allowed: {}.",
                    names.join(", ")
                ),
            );
            continue;
        };
        if let Some(arg) = fn_arg(cx, &at, k, av, *kind) {
            args.insert(k.clone(), arg);
        }
    }
    if cx.errors.len() > before {
        return None;
    }
    Some(FunctionCall {
        name,
        catalog_id,
        args,
    })
}

fn fn_arg(cx: &mut Cx, at: &str, key: &str, v: &Value, kind: ArgKind) -> Option<FnArg> {
    match kind {
        ArgKind::Any => dyn_value(cx, at, key, v).map(FnArg::Any),
        ArgKind::Str => dyn_string(cx, at, key, v).map(FnArg::Str),
        ArgKind::Num => dyn_number(cx, at, key, v).map(FnArg::Num),
        ArgKind::Bool => dyn_bool(cx, at, key, v).map(FnArg::Bool),
        ArgKind::BoolList => {
            let Value::Array(items) = v else {
                cx.invalid(
                    at,
                    format!("\"{key}\" must be an array of two or more booleans."),
                );
                return None;
            };
            if items.len() < 2 {
                cx.invalid(at, format!("\"{key}\" needs at least two values."));
                return None;
            }
            let mut out = Vec::new();
            for (i, item) in items.iter().enumerate() {
                out.push(dyn_bool(cx, &ptr(at, i), key, item)?);
            }
            Some(FnArg::Bools(out))
        }
        ArgKind::StrLit => match v {
            Value::String(_) => Some(FnArg::Literal(v.clone())),
            _ => {
                cx.invalid(at, format!("\"{key}\" must be a literal string."));
                None
            }
        },
        ArgKind::IntLit => match v.as_u64() {
            Some(_) => Some(FnArg::Literal(v.clone())),
            None => {
                cx.invalid(at, format!("\"{key}\" must be a whole number, 0 or more."));
                None
            }
        },
        ArgKind::NumLit => number(cx, at, key, v).map(|_| FnArg::Literal(v.clone())),
        ArgKind::StrOrArray => match v {
            Value::String(_) | Value::Array(_) => Some(FnArg::Literal(v.clone())),
            _ => match bound(cx, at, v, Want::Any) {
                Some(Some(Bound::Path(p))) => Some(FnArg::Any(DynValue::Path(p))),
                Some(Some(Bound::Call(c))) => Some(FnArg::Any(DynValue::Call(c))),
                Some(None) => None,
                None => {
                    cx.invalid(at, expected(key, "a string or an array", v));
                    None
                }
            },
        },
        ArgKind::Url => match v {
            Value::String(s) => {
                if is_web_url(s) {
                    Some(FnArg::Str(DynString::Literal(s.clone())))
                } else {
                    cx.invalid(
                        at,
                        format!("\"{key}\" must be an http, https or mailto address; got \"{s}\"."),
                    );
                    None
                }
            }
            _ => dyn_string(cx, at, key, v).map(FnArg::Str),
        },
    }
}

/// True for addresses mindmirror may offer to open: http, https and mailto.
///
/// So that an address is what it looks like, it holds no whitespace, hidden characters or
/// backslashes, a web address names no user before its host and its host is plain ASCII (an
/// international name is given in its `xn--` form), and a mail address takes only `to`, `cc`,
/// `bcc`, `subject` and `body`, so no file rides along.
pub fn is_web_url(s: &str) -> bool {
    if s.chars()
        .any(|c| c.is_whitespace() || c == '\\' || hides_text(c))
    {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else if let Some(r) = lower.strip_prefix("mailto:") {
        let (to, query) = r.split_once('?').unwrap_or((r, ""));
        let fields_ok = query.is_empty()
            || query.split('&').all(|kv| {
                let name = percent_decode(kv.split('=').next().unwrap_or(""));
                matches!(
                    name.as_deref(),
                    Some("to" | "cc" | "bcc" | "subject" | "body")
                )
            });
        return !r.is_empty() && !to.contains('%') && fields_ok;
    } else {
        return false;
    };
    // The host part, up to the path, query or fragment: in `https://real-site@evil.example/`
    // the real host is `evil.example`, so a user name isn't allowed.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !authority.contains('@') && authority.is_ascii()
}

/// `s` with its `%XX` escapes decoded, when that gives valid UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A character that can make text read differently from what it is: control characters
/// (C0 and C1), bidi embeddings, overrides and isolates, and zero-width and other format
/// characters. Text that's copied or opened mustn't hold any of them.
pub fn hides_text(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                // Blank-looking letters and joiners that draw nothing.
                | '\u{034F}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FFA0}'
                // Variation selectors and tag characters.
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

pub(crate) fn action(cx: &mut Cx, path: &str, v: &Value) -> Option<Action> {
    let mut o = Obj::new(cx, path, v, "An action")?;
    let event = o.get("event");
    let call = o.get("functionCall");
    let event_at = o.at("event");
    let call_at = o.at("functionCall");
    o.finish(cx);
    match (event, call) {
        (Some(_), Some(_)) => {
            cx.invalid(
                path,
                "An action has either \"event\" or \"functionCall\", not both.",
            );
            None
        }
        (None, None) => {
            cx.invalid(
                path,
                "An action needs \"event\" (sent to you as a new prompt) or \"functionCall\" (like openUrl).",
            );
            None
        }
        (Some(e), None) => event_action(cx, &event_at, e),
        (None, Some(c)) => function_call(cx, &call_at, c, Want::Any, true).map(Action::Call),
    }
}

fn event_action(cx: &mut Cx, path: &str, v: &Value) -> Option<Action> {
    let mut o = Obj::new(cx, path, v, "An event")?;
    let name = o.require(cx, "name");
    let name_at = o.at("name");
    let user_message = o
        .get("userMessage")
        .and_then(|m| dyn_string(cx, &ptr(path, "userMessage"), "userMessage", m));
    let context_v = o.get("context");
    let context_at = o.at("context");
    o.finish(cx);

    let name = match name? {
        Value::String(s) if !s.is_empty() => s.clone(),
        other => {
            cx.invalid(
                name_at,
                format!(
                    "The event \"name\" must be a non-empty string; got {}.",
                    short(other)
                ),
            );
            return None;
        }
    };
    let mut context = BTreeMap::new();
    if let Some(cv) = context_v {
        let Value::Object(map) = cv else {
            cx.invalid(
                context_at,
                format!("\"context\" must be an object, not {}.", type_name(cv)),
            );
            return None;
        };
        for (k, item) in map {
            let item = dyn_value(cx, &ptr(&context_at, k), k, item)?;
            context.insert(k.clone(), item);
        }
    }
    Some(Action::Event {
        name,
        user_message,
        context,
    })
}

pub(crate) fn child_list(cx: &mut Cx, path: &str, v: &Value) -> Option<ChildList> {
    match v {
        Value::Array(items) => {
            let mut ids = Vec::with_capacity(items.len());
            let mut ok = true;
            for (i, item) in items.iter().enumerate() {
                let at = ptr(path, i);
                match component_id(cx, &at, item) {
                    Some(id) if ids.contains(&id) => {
                        ok = false;
                        cx.invalid(
                            at,
                            format!(
                                "\"{id}\" is listed twice. Each component can appear only once; make a second component with its own id."
                            ),
                        );
                    }
                    Some(id) => ids.push(id),
                    None => ok = false,
                }
            }
            ok.then_some(ChildList::Static(ids))
        }
        Value::Object(_) => {
            let mut o = Obj::new(cx, path, v, "A child template")?;
            let id = o.require(cx, "componentId");
            let p = o.require(cx, "path");
            let id_at = o.at("componentId");
            let p_at = o.at("path");
            o.finish(cx);
            let component_id = component_id(cx, &id_at, id?)?;
            let path = match p? {
                Value::String(s) => {
                    if let Err(why) = check_pointer(s) {
                        cx.invalid(p_at, why);
                        return None;
                    }
                    DataPath(s.clone())
                }
                other => {
                    cx.invalid(
                        p_at,
                        format!(
                            "\"path\" must be a JSON Pointer string, not {}.",
                            type_name(other)
                        ),
                    );
                    return None;
                }
            };
            Some(ChildList::Template { component_id, path })
        }
        other => {
            cx.invalid(
                path,
                format!(
                    "\"children\" must be an array of component ids or a template {{\"componentId\": ..., \"path\": ...}}, not {}.",
                    type_name(other)
                ),
            );
            None
        }
    }
}

pub(crate) fn checks(cx: &mut Cx, path: &str, v: &Value) -> Option<Vec<CheckRule>> {
    let Value::Array(items) = v else {
        cx.invalid(
            path,
            format!("\"@checks\" must be an array, not {}.", type_name(v)),
        );
        return None;
    };
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = ptr(path, i);
        let mut o = Obj::new(cx, &at, item, "A check")?;
        let cond = o.require(cx, "condition");
        let cond_at = o.at("condition");
        let message = o.string(cx, "message");
        o.finish(cx);
        let cond = cond?;
        let condition = match bound(cx, &cond_at, cond, Want::Boolean) {
            Some(Some(Bound::Path(p))) => DynBool::Path(p),
            Some(Some(Bound::Call(c))) => DynBool::Call(c),
            Some(None) => return None,
            None => {
                cx.invalid(
                    cond_at,
                    "A check's \"condition\" must be a binding {\"@path\": ...} or a function call {\"@call\": ...}.",
                );
                return None;
            }
        };
        out.push(CheckRule { condition, message });
    }
    Some(out)
}

pub(crate) fn accessibility(cx: &mut Cx, path: &str, v: &Value) -> Option<Accessibility> {
    let mut o = Obj::new(cx, path, v, "\"@accessibility\"")?;
    let label = o
        .get("label")
        .and_then(|x| dyn_string(cx, &ptr(path, "label"), "label", x));
    let description = o
        .get("description")
        .and_then(|x| dyn_string(cx, &ptr(path, "description"), "description", x));
    let live = match o.choice(cx, "live", &["off", "polite", "assertive"], "off") {
        "polite" => Live::Polite,
        "assertive" => Live::Assertive,
        _ => Live::Off,
    };
    let hidden = o
        .get("hidden")
        .and_then(|x| dyn_bool(cx, &ptr(path, "hidden"), "hidden", x));
    o.finish(cx);
    Some(Accessibility {
        label,
        description,
        live,
        hidden,
    })
}
