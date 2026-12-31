//! Reading the data model and working out dynamic values when a surface is drawn.
//!
//! Everything here is total: a binding to data that isn't there yet, a value of the wrong type
//! or a function that can't run gives `None`, and the renderer draws nothing for it. Nothing
//! panics on agent data.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{Number, Value};

use crate::value::{
    DataPath, DynBool, DynNumber, DynString, DynStringList, DynValue, FnArg, FunctionCall,
    is_web_url,
};

/// Longest string a function may produce, so a template can't grow without bound.
const MAX_STRING: usize = 16 * 1024;
/// Longest regex pattern `regex` compiles.
const MAX_PATTERN: usize = 512;

/// Where a component is drawn: the surface's data model and, inside a list template, the item.
#[derive(Clone, Debug)]
pub struct Scope<'a> {
    pub model: &'a Value,
    /// Pointer tokens of the current list item, from the model's root. Empty outside templates.
    pub base: Vec<String>,
    /// The current item's index in its list, for `@index`.
    pub index: Option<usize>,
}

impl<'a> Scope<'a> {
    pub fn root(model: &'a Value) -> Scope<'a> {
        Scope {
            model,
            base: Vec::new(),
            index: None,
        }
    }

    /// The scope of item `index` of the list at `tokens`.
    pub fn item(&self, tokens: Vec<String>, index: usize) -> Scope<'a> {
        Scope {
            model: self.model,
            base: tokens,
            index: Some(index),
        }
    }

    /// The absolute pointer tokens a binding points at.
    pub fn tokens(&self, path: &DataPath) -> Option<Vec<String>> {
        let s = path.as_str();
        if path.is_absolute() {
            if s == "/" {
                return Some(Vec::new());
            }
            return Some(split(&s[1..]));
        }
        let mut out = self.base.clone();
        if !s.is_empty() {
            out.extend(split(s));
        }
        Some(out)
    }

    /// The value a binding points at, if it's there.
    pub fn get(&self, path: &DataPath) -> Option<&'a Value> {
        let tokens = self.tokens(path)?;
        lookup(self.model, &tokens)
    }

    pub fn string(&self, d: &DynString) -> Option<String> {
        match d {
            DynString::Literal(s) => Some(s.clone()),
            DynString::Path(p) => self.get(p).and_then(as_text),
            DynString::Call(c) => self.call(c).as_ref().and_then(as_text),
        }
    }

    pub fn number(&self, d: &DynNumber) -> Option<f64> {
        match d {
            DynNumber::Literal(n) => Some(*n),
            DynNumber::Path(p) => self.get(p).and_then(as_number),
            DynNumber::Call(c) => self.call(c).as_ref().and_then(as_number),
        }
        .filter(|n| n.is_finite())
    }

    pub fn boolean(&self, d: &DynBool) -> Option<bool> {
        match d {
            DynBool::Literal(b) => Some(*b),
            DynBool::Path(p) => self.get(p).and_then(Value::as_bool),
            DynBool::Call(c) => self.call(c).as_ref().and_then(Value::as_bool),
        }
    }

    pub fn strings(&self, d: &DynStringList) -> Option<Vec<String>> {
        match d {
            DynStringList::Literal(v) => Some(v.clone()),
            DynStringList::Path(p) => self.get(p).and_then(as_strings),
            DynStringList::Call(c) => self.call(c).as_ref().and_then(as_strings),
        }
    }

    pub fn value(&self, d: &DynValue) -> Option<Value> {
        match d {
            DynValue::Literal(v) => Some(v.clone()),
            DynValue::Path(p) => self.get(p).cloned(),
            DynValue::Call(c) => self.call(c),
        }
    }

    fn arg(&self, f: &FunctionCall, name: &str) -> Option<Value> {
        match f.args.get(name)? {
            FnArg::Any(v) => self.value(v),
            FnArg::Str(s) => self.string(s).map(Value::String),
            FnArg::Num(n) => self.number(n).and_then(Number::from_f64).map(Value::Number),
            FnArg::Bool(b) => self.boolean(b).map(Value::Bool),
            // For `and` and `or`, a value that isn't there (yet) counts as false.
            FnArg::Bools(list) => Some(Value::Array(
                list.iter()
                    .map(|b| Value::Bool(self.boolean(b).unwrap_or(false)))
                    .collect(),
            )),
            FnArg::Literal(v) => Some(v.clone()),
        }
    }

    fn arg_str(&self, f: &FunctionCall, name: &str) -> Option<String> {
        self.arg(f, name).as_ref().and_then(as_text)
    }

    fn arg_num(&self, f: &FunctionCall, name: &str) -> Option<f64> {
        self.arg(f, name)
            .as_ref()
            .and_then(as_number)
            .filter(|n| n.is_finite())
    }

    fn arg_bool(&self, f: &FunctionCall, name: &str) -> Option<bool> {
        self.arg(f, name).as_ref().and_then(Value::as_bool)
    }

    /// Runs a catalog function. `openUrl` gives the checked address as a string; it never opens
    /// anything here.
    pub fn call(&self, f: &FunctionCall) -> Option<Value> {
        let s = |v: String| Some(Value::String(cap(v)));
        match f.name.as_str() {
            "@index" => {
                let offset = self.arg_num(f, "offset").unwrap_or(0.0);
                let i = self.index? as f64 + offset;
                Number::from_f64(i).map(Value::Number)
            }
            "required" => {
                let ok = match self.arg(f, "value") {
                    None | Some(Value::Null) => false,
                    Some(Value::String(s)) => !s.trim().is_empty(),
                    Some(Value::Array(a)) => !a.is_empty(),
                    Some(Value::Object(o)) => !o.is_empty(),
                    Some(_) => true,
                };
                Some(Value::Bool(ok))
            }
            "regex" => {
                let value = self.arg_str(f, "value").unwrap_or_default();
                let pattern = self.arg_str(f, "pattern")?;
                regex_match(&pattern, &value).map(Value::Bool)
            }
            "length" => {
                let n = match self.arg(f, "value") {
                    Some(Value::String(s)) => s.chars().count(),
                    Some(Value::Array(a)) => a.len(),
                    None | Some(Value::Null) => 0,
                    Some(_) => return None,
                } as f64;
                let min = self.arg_num(f, "min");
                let max = self.arg_num(f, "max");
                Some(Value::Bool(
                    min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m),
                ))
            }
            "numeric" => {
                let Some(n) = self.arg_num(f, "value") else {
                    return Some(Value::Bool(false));
                };
                let min = self.arg_num(f, "min");
                let max = self.arg_num(f, "max");
                Some(Value::Bool(
                    min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m),
                ))
            }
            "email" => {
                let v = self.arg_str(f, "value").unwrap_or_default();
                Some(Value::Bool(looks_like_email(&v)))
            }
            "formatString" => s(self.format_string(&self.arg_str(f, "value")?)),
            "formatNumber" => {
                let n = self.arg_num(f, "value")?;
                let decimals = self.arg_num(f, "decimals");
                let grouping = self.arg_bool(f, "grouping").unwrap_or(true);
                s(format_number(n, decimals, grouping))
            }
            "formatCurrency" => {
                let n = self.arg_num(f, "value")?;
                let currency = self.arg_str(f, "currency")?;
                let decimals = self.arg_num(f, "decimals").or(Some(2.0));
                let grouping = self.arg_bool(f, "grouping").unwrap_or(true);
                s(format_currency(n, &currency, decimals, grouping))
            }
            "formatDate" => {
                let value = self.arg_str(f, "value")?;
                let format = self.arg_str(f, "format")?;
                s(format_date(&value, &format)?)
            }
            "pluralize" => {
                let n = self.arg_num(f, "value")?;
                let pick = |k: &str| self.arg_str(f, k);
                let word = if n == 0.0 {
                    pick("zero").or_else(|| pick("other"))
                } else if n == 1.0 {
                    pick("one").or_else(|| pick("other"))
                } else if n == 2.0 {
                    pick("two").or_else(|| pick("other"))
                } else {
                    pick("other")
                }?;
                s(word)
            }
            "openUrl" => {
                let url = self.arg_str(f, "url")?;
                is_web_url(&url).then_some(Value::String(url))
            }
            "and" => {
                let all = self.arg(f, "values")?;
                let items = all.as_array()?;
                Some(Value::Bool(items.iter().all(|v| v.as_bool() == Some(true))))
            }
            "or" => {
                let all = self.arg(f, "values")?;
                let items = all.as_array()?;
                Some(Value::Bool(items.iter().any(|v| v.as_bool() == Some(true))))
            }
            "not" => Some(Value::Bool(!self.arg_bool(f, "value")?)),
            _ => None,
        }
    }

    /// `formatString`: `${/abs/path}` and `${relative/path}` are replaced by the data they point
    /// at (empty when missing). `\${` writes a literal `${`.
    pub fn format_string(&self, template: &str) -> String {
        let mut out = String::new();
        let mut rest = template;
        while let Some(i) = rest.find("${") {
            if rest[..i].ends_with('\\') {
                out.push_str(&rest[..i - 1]);
                out.push_str("${");
                rest = &rest[i + 2..];
                continue;
            }
            out.push_str(&rest[..i]);
            let after = &rest[i + 2..];
            let Some(end) = after.find('}') else {
                out.push_str(&rest[i..]);
                rest = "";
                break;
            };
            let expr = after[..end].trim();
            if !expr.is_empty() {
                let path = DataPath(expr.to_string());
                if let Some(v) = self.get(&path).and_then(as_text) {
                    out.push_str(&v);
                }
            }
            rest = &after[end + 1..];
            if out.len() > MAX_STRING {
                break;
            }
        }
        out.push_str(rest);
        cap(out)
    }
}

fn split(s: &str) -> Vec<String> {
    s.split('/')
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect()
}

/// The value at `tokens` in `root`, if every step exists.
pub fn lookup<'v>(root: &'v Value, tokens: &[String]) -> Option<&'v Value> {
    let mut cur = root;
    for t in tokens {
        cur = match cur {
            Value::Object(m) => m.get(t)?,
            Value::Array(a) => {
                if t != "0" && t.starts_with('0') {
                    return None;
                }
                a.get(t.parse::<usize>().ok()?)?
            }
            _ => return None,
        };
    }
    Some(cur)
}

fn cap(mut s: String) -> String {
    if s.len() > MAX_STRING {
        let mut end = MAX_STRING;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

/// A value as text: strings as they are, numbers and booleans written out. Objects, arrays and
/// null have no text.
pub fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(
            n.as_f64()
                .and_then(whole_text)
                .unwrap_or_else(|| n.to_string()),
        ),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A whole number written without `.0`. `None` for a fraction, and for a number too large to
/// be written exactly.
fn whole_text(f: f64) -> Option<String> {
    (f.fract() == 0.0 && f.abs() < 1e15).then(|| format!("{}", f as i64))
}

/// A number as people write and type it: no `.0` on whole numbers, no grouping.
pub(crate) fn plain_number(v: f64) -> String {
    whole_text(v).unwrap_or_else(|| format!("{v}"))
}

pub fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn as_strings(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::Array(a) => a.iter().map(as_text).collect(),
        Value::String(s) => Some(vec![s.clone()]),
        _ => None,
    }
}

fn looks_like_email(s: &str) -> bool {
    let Some((user, domain)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && !domain.contains('@')
}

thread_local! {
    static REGEXES: RefCell<HashMap<String, Option<regex_lite::Regex>>> =
        RefCell::new(HashMap::new());
}

/// Whether `value` matches `pattern` in full. `None` when the pattern is too long or doesn't
/// compile, so a broken rule neither passes nor fails a form.
fn regex_match(pattern: &str, value: &str) -> Option<bool> {
    if pattern.len() > MAX_PATTERN {
        return None;
    }
    REGEXES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 64 {
            cache.clear();
        }
        let re = cache
            .entry(pattern.to_string())
            .or_insert_with(|| {
                regex_lite::RegexBuilder::new(&format!("^(?:{pattern})$"))
                    .size_limit(1 << 20)
                    .build()
                    .ok()
            })
            .clone()?;
        Some(re.is_match(value))
    })
}

/// Writes `n` with `decimals` places (as many as needed when `None`, up to 6) and, with
/// `grouping`, a comma every three digits.
pub fn format_number(n: f64, decimals: Option<f64>, grouping: bool) -> String {
    let places = decimals.map(|d| d.clamp(0.0, 10.0) as usize);
    let body = match places {
        Some(p) => format!("{:.*}", p, n.abs()),
        None => {
            let s = format!("{:.6}", n.abs());
            let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
            if s.is_empty() { "0".into() } else { s }
        }
    };
    let (int, frac) = match body.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (body.clone(), None),
    };
    let int = if grouping { group(&int) } else { int };
    let sign = if n < 0.0 && body.chars().any(|c| c.is_ascii_digit() && c != '0') {
        "-"
    } else {
        ""
    };
    match frac {
        Some(f) => format!("{sign}{int}.{f}"),
        None => format!("{sign}{int}"),
    }
}

fn group(digits: &str) -> String {
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn format_currency(n: f64, currency: &str, decimals: Option<f64>, grouping: bool) -> String {
    let code = currency.trim().to_ascii_uppercase();
    let symbol = match code.as_str() {
        "USD" => Some("$"),
        "EUR" => Some("€"),
        "GBP" => Some("£"),
        "JPY" => Some("¥"),
        "INR" => Some("₹"),
        _ => None,
    };
    let num = format_number(n.abs(), decimals, grouping);
    let sign = if n < 0.0 { "-" } else { "" };
    match symbol {
        Some(sym) => format!("{sign}{sym}{num}"),
        None => format!("{sign}{num} {}", code.chars().take(8).collect::<String>()),
    }
}

/// A calendar date and an optional time of day, read from ISO 8601 text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    pub date: Option<(i32, u32, u32)>,
    pub time: Option<(u32, u32, u32)>,
}

/// Reads `YYYY-MM-DD`, `HH:MM[:SS]` or `YYYY-MM-DDTHH:MM[:SS]` (seconds' fractions and a zone
/// suffix are ignored).
pub fn parse_iso(s: &str) -> Option<DateTime> {
    let s = s.trim();
    let (d, t) = match s.find(['T', ' ']) {
        Some(i) => (Some(&s[..i]), Some(&s[i + 1..])),
        None if s.contains(':') => (None, Some(s)),
        None => (Some(s), None),
    };
    let date = match d {
        Some(d) => Some(parse_date(d)?),
        None => None,
    };
    let time = match t {
        Some(t) => Some(parse_time(t)?),
        None => None,
    };
    Some(DateTime { date, time })
}

fn parse_date(s: &str) -> Option<(i32, u32, u32)> {
    let mut it = s.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || d < 1 || d > days_in(y, m) {
        return None;
    }
    if !(1..=9999).contains(&y) {
        return None;
    }
    Some((y, m, d))
}

fn parse_time(s: &str) -> Option<(u32, u32, u32)> {
    let end = s.find(['Z', '+', '-']).unwrap_or(s.len());
    let s = &s[..end];
    let mut it = s.split(':');
    let h: u32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let sec = match it.next() {
        Some(x) => x.split('.').next()?.parse().ok()?,
        None => 0,
    };
    if it.next().is_some() || h > 23 || m > 59 || sec > 59 {
        return None;
    }
    Some((h, m, sec))
}

pub fn days_in(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Day of the week, 0 = Monday.
fn weekday(y: i32, m: u32, d: u32) -> u32 {
    // Sakamoto's method, shifted so Monday is 0.
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let w = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d as i32).rem_euclid(7);
    ((w + 6) % 7) as u32
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// `formatDate` with Unicode date-pattern letters: `yyyy yy MMMM MMM MM M dd d EEEE EEE HH H hh
/// h mm ss a`. Text in single quotes is written as is. `None` when the value isn't a date or
/// time, or the pattern asks for a part the value doesn't have.
pub fn format_date(value: &str, pattern: &str) -> Option<String> {
    let dt = parse_iso(value)?;
    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            i += 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        i += n;
        match c {
            'y' => {
                let (y, _, _) = dt.date?;
                if n == 2 {
                    out.push_str(&format!("{:02}", y % 100));
                } else {
                    out.push_str(&format!("{y:04}"));
                }
            }
            'M' => {
                let (_, m, _) = dt.date?;
                match n {
                    1 => out.push_str(&m.to_string()),
                    2 => out.push_str(&format!("{m:02}")),
                    3 => out.push_str(&MONTHS[(m - 1) as usize][..3]),
                    _ => out.push_str(MONTHS[(m - 1) as usize]),
                }
            }
            'd' => {
                let (_, _, d) = dt.date?;
                if n == 1 {
                    out.push_str(&d.to_string());
                } else {
                    out.push_str(&format!("{d:02}"));
                }
            }
            'E' => {
                let (y, m, d) = dt.date?;
                let name = DAYS[weekday(y, m, d) as usize];
                out.push_str(if n >= 4 { name } else { &name[..3] });
            }
            'H' => {
                let (h, _, _) = dt.time?;
                out.push_str(&if n == 1 {
                    h.to_string()
                } else {
                    format!("{h:02}")
                });
            }
            'h' => {
                let (h, _, _) = dt.time?;
                let h12 = if h % 12 == 0 { 12 } else { h % 12 };
                out.push_str(&if n == 1 {
                    h12.to_string()
                } else {
                    format!("{h12:02}")
                });
            }
            'm' => {
                let (_, m, _) = dt.time?;
                out.push_str(&format!("{m:02}"));
            }
            's' => {
                let (_, _, s) = dt.time?;
                out.push_str(&format!("{s:02}"));
            }
            'a' => {
                let (h, _, _) = dt.time?;
                out.push_str(if h < 12 { "AM" } else { "PM" });
            }
            _ => {
                for _ in 0..n {
                    out.push(c);
                }
            }
        }
        if out.len() > MAX_STRING {
            return Some(cap(out));
        }
    }
    Some(out)
}

/// Writes a date, time, or both as ISO 8601 text, the shape `DateTimeInput` keeps in the model.
pub fn write_iso(dt: DateTime) -> String {
    match (dt.date, dt.time) {
        (Some((y, m, d)), Some((h, mi, s))) => {
            format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}")
        }
        (Some((y, m, d)), None) => format!("{y:04}-{m:02}-{d:02}"),
        (None, Some((h, mi, s))) => format!("{h:02}:{mi:02}:{s:02}"),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn call(name: &str, args: Vec<(&str, FnArg)>) -> FunctionCall {
        FunctionCall {
            name: name.into(),
            catalog_id: None,
            args: args
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn lit(v: Value) -> FnArg {
        FnArg::Any(DynValue::Literal(v))
    }

    fn path(p: &str) -> FnArg {
        FnArg::Any(DynValue::Path(DataPath(p.into())))
    }

    #[test]
    fn bindings_read_absolute_and_relative_paths() {
        let model = json!({"a": {"b": [10, {"c": "deep"}]}, "x~y": 1, "s/t": 2});
        let root = Scope::root(&model);
        assert_eq!(root.get(&DataPath("/a/b/0".into())), Some(&json!(10)));
        assert_eq!(root.get(&DataPath("/x~0y".into())), Some(&json!(1)));
        assert_eq!(root.get(&DataPath("/s~1t".into())), Some(&json!(2)));
        assert_eq!(
            root.get(&DataPath("/a/b/01".into())),
            None,
            "no leading zeros"
        );
        assert_eq!(root.get(&DataPath("/a/b/9".into())), None);
        assert_eq!(root.get(&DataPath("/missing/deeper".into())), None);
        let item = root.item(vec!["a".into(), "b".into(), "1".into()], 1);
        assert_eq!(item.get(&DataPath("c".into())), Some(&json!("deep")));
        assert_eq!(item.get(&DataPath("/a/b/0".into())), Some(&json!(10)));
        assert_eq!(
            item.string(&DynString::Path(DataPath("c".into())))
                .as_deref(),
            Some("deep")
        );
        // Objects have no text.
        assert_eq!(root.string(&DynString::Path(DataPath("/a".into()))), None);
    }

    #[test]
    fn format_string_fills_in_paths() {
        let model = json!({"n": 3, "who": "Sam", "item": {"name": "tea"}});
        let s = Scope::root(&model);
        assert_eq!(s.format_string("${/n} left, ${/who}."), "3 left, Sam.");
        assert_eq!(s.format_string("missing: [${/nope}]"), "missing: []");
        assert_eq!(s.format_string(r"\${/n} is literal"), "${/n} is literal");
        assert_eq!(s.format_string("open ${/n"), "open ${/n");
        let item = s.item(vec!["item".into()], 0);
        assert_eq!(item.format_string("a ${name}"), "a tea");
        let big = "x".repeat(MAX_STRING * 2);
        assert!(s.format_string(&big).len() <= MAX_STRING);
    }

    #[test]
    fn numbers_and_currencies() {
        assert_eq!(format_number(1234567.891, Some(2.0), true), "1,234,567.89");
        assert_eq!(format_number(1234.5, None, false), "1234.5");
        assert_eq!(format_number(-0.0001, Some(2.0), true), "0.00");
        assert_eq!(format_number(-42.0, None, true), "-42");
        assert_eq!(format_number(0.0, None, true), "0");
        assert_eq!(format_currency(1999.5, "eur", None, true), "€1,999.5");
        assert_eq!(format_currency(-5.0, "USD", Some(2.0), true), "-$5.00");
        assert_eq!(format_currency(100.0, "CHF", Some(0.0), true), "100 CHF");
    }

    #[test]
    fn dates_parse_and_format() {
        assert_eq!(
            format_date("2027-03-14T15:05:09", "EEEE d MMMM yyyy, h:mm a").as_deref(),
            Some("Sunday 14 March 2027, 3:05 PM")
        );
        assert_eq!(
            format_date("2027-03-14", "EEE dd/MM/yy").as_deref(),
            Some("Sun 14/03/27")
        );
        assert_eq!(
            format_date("08:45", "HH:mm 'h'").as_deref(),
            Some("08:45 h")
        );
        assert_eq!(format_date("08:45", "yyyy"), None, "no date in a time");
        assert_eq!(format_date("2027-02-30", "d"), None);
        assert_eq!(format_date("not a date", "d"), None);
        assert_eq!(
            format_date("2024-02-29", "d MMM").as_deref(),
            Some("29 Feb")
        );
        let dt = parse_iso("2027-03-14T15:00:00+01:00").unwrap();
        assert_eq!(write_iso(dt), "2027-03-14T15:00:00");
        assert_eq!(parse_iso("25:00"), None);
    }

    #[test]
    fn validation_functions() {
        let model =
            json!({"email": "sam@example.com", "bad": "sam@", "code": "AB12", "list": [1, 2]});
        let s = Scope::root(&model);
        let ok = |f: FunctionCall| s.call(&f);
        assert_eq!(
            ok(call("required", vec![("value", path("/email"))])),
            Some(json!(true))
        );
        assert_eq!(
            ok(call("required", vec![("value", path("/nope"))])),
            Some(json!(false))
        );
        assert_eq!(
            ok(call("required", vec![("value", lit(json!("  ")))])),
            Some(json!(false))
        );
        assert_eq!(
            ok(call(
                "email",
                vec![(
                    "value",
                    FnArg::Str(DynString::Path(DataPath("/email".into())))
                )]
            )),
            Some(json!(true))
        );
        assert_eq!(
            ok(call(
                "email",
                vec![(
                    "value",
                    FnArg::Str(DynString::Path(DataPath("/bad".into())))
                )]
            )),
            Some(json!(false))
        );
        let re = |p: &str| {
            ok(call(
                "regex",
                vec![
                    (
                        "value",
                        FnArg::Str(DynString::Path(DataPath("/code".into()))),
                    ),
                    ("pattern", FnArg::Literal(json!(p))),
                ],
            ))
        };
        assert_eq!(re("[A-Z]{2}[0-9]{2}"), Some(json!(true)));
        assert_eq!(
            re("[A-Z]{2}"),
            Some(json!(false)),
            "the whole value must match"
        );
        assert_eq!(re("("), None, "a broken pattern neither passes nor fails");
        assert_eq!(re(&"a".repeat(MAX_PATTERN + 1)), None);
        assert_eq!(
            ok(call(
                "length",
                vec![("value", path("/list")), ("min", FnArg::Literal(json!(3)))]
            )),
            Some(json!(false))
        );
        assert_eq!(
            ok(call(
                "numeric",
                vec![
                    ("value", FnArg::Num(DynNumber::Literal(5.0))),
                    ("max", FnArg::Literal(json!(4)))
                ]
            )),
            Some(json!(false))
        );
        assert_eq!(
            ok(call(
                "and",
                vec![(
                    "values",
                    FnArg::Bools(vec![
                        DynBool::Literal(true),
                        DynBool::Path(DataPath("/nope".into()))
                    ])
                )]
            )),
            Some(json!(false))
        );
        assert_eq!(
            ok(call(
                "not",
                vec![("value", FnArg::Bool(DynBool::Literal(true)))]
            )),
            Some(json!(false))
        );
        assert_eq!(ok(call("unknownFn", vec![])), None);
    }

    #[test]
    fn pluralize_index_and_open_url() {
        let model = json!({"n": 1, "url": "javascript:alert(1)"});
        let s = Scope::root(&model).item(vec![], 4);
        let p = |n: f64| {
            s.call(&call(
                "pluralize",
                vec![
                    ("value", FnArg::Num(DynNumber::Literal(n))),
                    ("one", FnArg::Str(DynString::Literal("item".into()))),
                    ("other", FnArg::Str(DynString::Literal("items".into()))),
                ],
            ))
        };
        assert_eq!(p(1.0), Some(json!("item")));
        assert_eq!(p(0.0), Some(json!("items")));
        assert_eq!(p(7.0), Some(json!("items")));
        assert_eq!(
            s.call(&call(
                "@index",
                vec![("offset", FnArg::Num(DynNumber::Literal(1.0)))]
            )),
            Some(json!(5.0))
        );
        assert_eq!(
            s.call(&call(
                "openUrl",
                vec![("url", FnArg::Str(DynString::Path(DataPath("/url".into()))))]
            )),
            None
        );
        assert_eq!(
            s.call(&call(
                "openUrl",
                vec![(
                    "url",
                    FnArg::Str(DynString::Literal("https://a.example".into()))
                )]
            )),
            Some(json!("https://a.example"))
        );
    }

    #[test]
    fn numbers_must_be_finite() {
        let model = json!({"s": "NaN", "i": "inf", "ok": " 2.5 "});
        let s = Scope::root(&model);
        assert_eq!(s.number(&DynNumber::Path(DataPath("/s".into()))), None);
        assert_eq!(s.number(&DynNumber::Path(DataPath("/i".into()))), None);
        assert_eq!(
            s.number(&DynNumber::Path(DataPath("/ok".into()))),
            Some(2.5)
        );
    }
}
