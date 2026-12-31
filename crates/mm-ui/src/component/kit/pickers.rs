//! The kit's pickers: Calendar, ColorPicker and TransferList.
//!
//! Each is an input: it writes what the user picks to its `value` (a binding, or a value of its
//! own when the agent gives a literal), and takes `checks` like any other input.

use serde_json::Value;

use super::data::{opt_short, plain};
use super::{KitKind, options};
use crate::component::ChoiceOption;
use crate::error::Cx;
use crate::eval::{days_in, parse_iso};
use crate::read::{Obj, short};
use crate::value::{DynString, DynStringList, DynValue, dyn_string, dyn_string_list, dyn_value};

/// Most suggested colours a ColorPicker shows.
pub const MAX_SWATCHES: usize = 12;
/// Most items a TransferList moves between its two lists.
pub const MAX_TRANSFER_ITEMS: usize = 200;

/// A civil date, `(year, month, day)`, as read from `YYYY-MM-DD`.
pub type Ymd = (i32, u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarMode {
    /// One date, written as `"YYYY-MM-DD"`.
    Single,
    /// A first and last date, written as `{"start": "YYYY-MM-DD", "end": "YYYY-MM-DD"}`.
    Range,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeekStart {
    Monday,
    Sunday,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Calendar {
    pub label: Option<DynString>,
    pub mode: CalendarMode,
    /// A date string (single) or a `{start, end}` object (range), or a binding to one.
    pub value: DynValue,
    pub min: Option<Ymd>,
    pub max: Option<Ymd>,
    /// The month shown while nothing is picked, `(year, month)`.
    pub month: Option<(i32, u32)>,
    pub week_start: WeekStart,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColorPicker {
    pub label: Option<DynString>,
    /// A `#rrggbb` code, or a binding to one.
    pub value: DynString,
    /// Suggested colours, as `#rrggbb` codes.
    pub swatches: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransferList {
    pub label: Option<DynString>,
    pub options: Vec<ChoiceOption>,
    /// The values on the chosen side, or a binding to them.
    pub value: DynStringList,
    /// The two lists' headings.
    pub titles: (String, String),
}

/// Reads a whole `YYYY-MM-DD` date that exists on the calendar.
pub fn ymd(s: &str) -> Option<Ymd> {
    let t = s.trim();
    if t.len() != 10 {
        return None;
    }
    let d = parse_iso(t)?;
    if d.time.is_some() {
        return None;
    }
    let (y, m, day) = d.date?;
    let ok = (1..=12).contains(&m) && day >= 1 && day <= days_in(y, m);
    ok.then_some((y, m, day))
}

/// A calendar's value, checked: `None` when nothing is picked yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    Day(Ymd),
    Range(Ymd, Ymd),
}

/// Checks a calendar's value against its mode. `null`, a missing value and `""` mean nothing
/// is picked; anything else must be a real date (single) or a `{start, end}` pair of them with
/// `start` on or before `end` (range).
pub fn picked(v: Option<&Value>, mode: CalendarMode) -> Result<Option<Picked>, String> {
    match (mode, v) {
        (_, None | Some(Value::Null)) => Ok(None),
        (CalendarMode::Single, Some(Value::String(s))) if s.is_empty() => Ok(None),
        (CalendarMode::Single, Some(Value::String(s))) => {
            ymd(s).map(|d| Some(Picked::Day(d))).ok_or_else(|| {
                format!(
                    "A calendar's value is a date as YYYY-MM-DD; got \"{}\".",
                    clip(s)
                )
            })
        }
        (CalendarMode::Range, Some(Value::Object(o))) => {
            let get = |k: &str| o.get(k).and_then(Value::as_str).and_then(ymd);
            match (get("start"), get("end")) {
                (Some(a), Some(b)) if a <= b => Ok(Some(Picked::Range(a, b))),
                (Some(_), Some(_)) => {
                    Err("A range's \"start\" comes on or before its \"end\".".into())
                }
                _ => Err("A range is {\"start\": \"YYYY-MM-DD\", \"end\": \"YYYY-MM-DD\"}.".into()),
            }
        }
        (CalendarMode::Single, Some(other)) => Err(format!(
            "A calendar's value is a date as YYYY-MM-DD; got {}.",
            short(other)
        )),
        (CalendarMode::Range, Some(other)) => Err(format!(
            "A range calendar's value is {{\"start\", \"end\"}}; got {}.",
            short(other)
        )),
    }
}

fn clip(s: &str) -> String {
    s.chars().take(40).collect()
}

/// A `#rrggbb` code, lowercased; `#rgb` is widened.
pub fn hex_code(s: &str) -> Option<String> {
    let h = s.strip_prefix('#')?;
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        6 => Some(format!("#{}", h.to_ascii_lowercase())),
        3 => Some(format!(
            "#{}",
            h.chars()
                .flat_map(|c| [c, c])
                .collect::<String>()
                .to_ascii_lowercase()
        )),
        _ => None,
    }
}

fn date_prop(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<Option<Ymd>> {
    match o.get(key) {
        None => Some(None),
        Some(Value::String(s)) if ymd(s).is_some() => Some(ymd(s)),
        Some(other) => {
            cx.invalid(
                o.at(key),
                format!("\"{key}\" is a date as YYYY-MM-DD; got {}.", short(other)),
            );
            None
        }
    }
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Calendar" => {
            let label = opt_short(cx, o, "label");
            let mode = match o.choice(cx, "mode", &["single", "range"], "single") {
                "range" => CalendarMode::Range,
                _ => CalendarMode::Single,
            };
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_value(cx, &o.at("value"), "value", v));
            let min = date_prop(cx, o, "min");
            let max = date_prop(cx, o, "max");
            let month = match o.get("month") {
                None => Some(None),
                Some(Value::String(s)) => match ymd(&format!("{s}-01")) {
                    Some((y, m, _)) => Some(Some((y, m))),
                    None => {
                        cx.invalid(o.at("month"), "\"month\" is YYYY-MM, like \"2026-03\".");
                        None
                    }
                },
                Some(other) => {
                    cx.invalid(
                        o.at("month"),
                        format!("\"month\" is YYYY-MM; got {}.", short(other)),
                    );
                    None
                }
            };
            let week_start = match o.choice(cx, "weekStart", &["monday", "sunday"], "monday") {
                "sunday" => WeekStart::Sunday,
                _ => WeekStart::Monday,
            };
            let (label, value, min, max, month) = (label?, value?, min?, max?, month?);
            if let (Some(a), Some(b)) = (min, max)
                && a > b
            {
                cx.invalid(o.at("min"), "\"min\" comes on or before \"max\".");
                return None;
            }
            if let DynValue::Literal(v) = &value
                && let Err(why) = picked(Some(v), mode)
            {
                cx.invalid(o.at("value"), why);
                return None;
            }
            KitKind::Calendar(Calendar {
                label,
                mode,
                value,
                min,
                max,
                month,
                week_start,
            })
        }
        "ColorPicker" => {
            let label = opt_short(cx, o, "label");
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string(cx, &o.at("value"), "value", v));
            let swatches = match o.get("swatches") {
                None => Some(Vec::new()),
                Some(Value::Array(a))
                    if a.len() <= MAX_SWATCHES
                        && a.iter().all(|s| s.as_str().and_then(hex_code).is_some()) =>
                {
                    Some(
                        a.iter()
                            .filter_map(|s| s.as_str().and_then(hex_code))
                            .collect(),
                    )
                }
                Some(other) => {
                    cx.invalid(
                        o.at("swatches"),
                        format!(
                            "\"swatches\" lists up to {MAX_SWATCHES} colours as #rrggbb; got {}.",
                            short(other)
                        ),
                    );
                    None
                }
            };
            let (label, value, swatches) = (label?, value?, swatches?);
            if let DynString::Literal(s) = &value
                && !s.is_empty()
                && hex_code(s).is_none()
            {
                cx.invalid(
                    o.at("value"),
                    format!("A colour is #rrggbb or #rgb; got \"{}\".", clip(s)),
                );
                return None;
            }
            KitKind::ColorPicker(ColorPicker {
                label,
                value,
                swatches,
            })
        }
        "TransferList" => {
            let label = opt_short(cx, o, "label");
            let opts = options(cx, o);
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string_list(cx, &o.at("value"), "value", v));
            let titles = match o.get("titles") {
                None => Some(("Available".to_string(), "Chosen".to_string())),
                Some(Value::Array(a))
                    if a.len() == 2 && a.iter().all(|t| t.as_str().is_some_and(plain)) =>
                {
                    let t: Vec<String> = a
                        .iter()
                        .filter_map(|t| t.as_str().map(String::from))
                        .collect();
                    Some((t[0].clone(), t[1].clone()))
                }
                Some(other) => {
                    cx.invalid(
                        o.at("titles"),
                        format!(
                            "\"titles\" names the two lists, like [\"Available\", \"Chosen\"]; got {}.",
                            short(other)
                        ),
                    );
                    None
                }
            };
            let (opts, value, titles) = (opts?, value?, titles?);
            if opts.len() > MAX_TRANSFER_ITEMS {
                cx.invalid(
                    o.at("options"),
                    format!(
                        "A TransferList holds at most {MAX_TRANSFER_ITEMS} options; this has {}.",
                        opts.len()
                    ),
                );
                return None;
            }
            let mut seen = std::collections::HashSet::new();
            if let Some(dup) = opts.iter().find(|op| !seen.insert(op.value.as_str())) {
                cx.invalid(
                    o.at("options"),
                    format!("Two options have the value \"{}\".", clip(&dup.value)),
                );
                return None;
            }
            KitKind::TransferList(TransferList {
                label: label?,
                options: opts,
                value,
                titles,
            })
        }
        _ => return None,
    })
}
