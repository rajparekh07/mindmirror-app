//! The kit's data components: Chart, Gauge, Sparkline, DescriptionList, Timeline, Carousel and
//! TreeView.
//!
//! Charts and timelines often show what's in the data model, so `data` and `items` may be bound
//! with `{"@path"}`. What a binding gives is checked when it's drawn, as a literal is when it's
//! read, and anything over the limits isn't drawn.

use serde_json::Value;

use super::super::{event_action, optional_string, required_string};
use super::display::Tone;
use super::layout::id_list;
use super::{KitKind, whole};
use crate::error::Cx;
use crate::read::{Obj, short};
use crate::value::{Action, DynNumber, DynString, DynValue, dyn_number, dyn_value, hides_text};

/// Most points (bars, or values on each line) in a Chart.
pub const MAX_CHART_POINTS: usize = 100;
/// Most lines in a line Chart.
pub const MAX_CHART_SERIES: usize = 4;
/// Most slices in a pie or donut Chart, and rings in a radial one.
pub const MAX_SLICES: usize = 8;
/// Fewest and most values in a Sparkline.
pub const SPARK_POINTS: (usize, usize) = (2, 100);
/// Most items in a Timeline or a DescriptionList.
pub const MAX_ITEMS: usize = 50;
/// Most slides in a Carousel.
pub const MAX_SLIDES: usize = 20;
/// Most items in a TreeView, counting every level.
pub const MAX_TREE_ITEMS: usize = 200;
/// Deepest a TreeView nests.
pub const MAX_TREE_DEPTH: usize = 4;
/// Longest label, term, detail or title in these components.
pub const MAX_TEXT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKind {
    Bar,
    Line,
    /// Lines with the space under each filled.
    Area,
    /// Parts of a whole, as slices of a circle.
    Pie,
    /// A pie with a hole in the middle.
    Donut,
    /// Each row as a ring around the centre, as long as its share of the largest.
    Radial,
}

impl ChartKind {
    /// Whether it shows parts of one series around a circle (pie, donut, radial).
    pub fn round(self) -> bool {
        matches!(self, ChartKind::Pie | ChartKind::Donut | ChartKind::Radial)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub kind: ChartKind,
    /// What the chart shows, for screen readers and as its caption.
    pub label: DynString,
    /// Rows of the data: an array of objects, or a binding to one.
    pub data: DynValue,
    /// The field of each row that names it, like `"month"`.
    pub x: String,
    /// The fields drawn: one for a bar chart, up to four lines for a line chart.
    pub series: Vec<String>,
    /// Bars run sideways.
    pub horizontal: bool,
    /// Height in points.
    pub height: u32,
}

/// A chart's data, checked: the label of each row, and each series' values in row order.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartRows {
    pub labels: Vec<String>,
    pub values: Vec<Vec<f32>>,
}

/// Checks `data` against a chart's `x` and `series`: an array of up to [`MAX_CHART_POINTS`]
/// objects, each with a short text (or number) under `x` and a finite number under every series.
pub fn chart_rows(data: &Value, x: &str, series: &[String]) -> Result<ChartRows, String> {
    let Value::Array(rows) = data else {
        return Err(format!(
            "\"data\" must be an array of rows; got {}.",
            short(data)
        ));
    };
    if rows.is_empty() || rows.len() > MAX_CHART_POINTS {
        return Err(format!(
            "\"data\" holds 1 to {MAX_CHART_POINTS} rows; this has {}.",
            rows.len()
        ));
    }
    let mut labels = Vec::with_capacity(rows.len());
    let mut values = vec![Vec::with_capacity(rows.len()); series.len()];
    for (i, row) in rows.iter().enumerate() {
        let Value::Object(o) = row else {
            return Err(format!("Row {i} of \"data\" must be an object."));
        };
        let label = match o.get(x) {
            Some(Value::String(s)) if plain(s) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => {
                return Err(format!(
                    "Row {i} of \"data\" needs \"{x}\": a short label or a number."
                ));
            }
        };
        labels.push(label);
        for (j, name) in series.iter().enumerate() {
            match o.get(name).and_then(Value::as_f64) {
                Some(v) if v.is_finite() && v.abs() <= f64::from(f32::MAX) => {
                    values[j].push(v as f32);
                }
                _ => {
                    return Err(format!(
                        "Row {i} of \"data\" needs \"{name}\": a finite number."
                    ));
                }
            }
        }
    }
    Ok(ChartRows { labels, values })
}

/// Checks a pie, donut or radial chart's rows further: at most [`MAX_SLICES`] of them, none below
/// zero and not all zero, so every slice and ring stands for a real share.
pub fn round_rows(rows: &ChartRows) -> Result<(), String> {
    if rows.labels.len() > MAX_SLICES {
        return Err(format!(
            "A pie, donut or radial chart shows 1 to {MAX_SLICES} rows; this has {}.",
            rows.labels.len()
        ));
    }
    let values = rows.values.first().map(Vec::as_slice).unwrap_or_default();
    if values.iter().any(|v| *v < 0.0) {
        return Err("A pie, donut or radial chart's values can't be below zero.".into());
    }
    if !values.iter().any(|v| *v > 0.0) {
        return Err("A pie, donut or radial chart needs at least one value above zero.".into());
    }
    Ok(())
}

/// A dial showing one value between a low and a high end.
#[derive(Debug, Clone, PartialEq)]
pub struct Gauge {
    /// What it measures, for screen readers and as its caption.
    pub label: DynString,
    pub value: DynNumber,
    pub min: f64,
    pub max: f64,
    /// Words shown in the middle in place of the number, like "72%" or "3 of 5".
    pub value_text: Option<DynString>,
    /// Width in points.
    pub size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SparkKind {
    Line,
    Bar,
}

/// A small chart with no axes, for a trend beside other words.
#[derive(Debug, Clone, PartialEq)]
pub struct Sparkline {
    /// What it shows, for screen readers.
    pub label: DynString,
    /// An array of numbers, or a binding to one.
    pub data: DynValue,
    pub kind: SparkKind,
    /// Height in points.
    pub height: u32,
}

/// The most characters a Gauge shows in its middle.
pub const MAX_VALUE_TEXT: usize = 40;

/// Checks a Sparkline's numbers: [`SPARK_POINTS`] of them, each finite.
pub fn spark_values(data: &Value) -> Result<Vec<f32>, String> {
    let (lo, hi) = SPARK_POINTS;
    let Value::Array(a) = data else {
        return Err(format!(
            "\"data\" is an array of numbers; got {}.",
            short(data)
        ));
    };
    if a.len() < lo || a.len() > hi {
        return Err(format!(
            "\"data\" holds {lo} to {hi} numbers; this has {}.",
            a.len()
        ));
    }
    a.iter()
        .map(|v| match v.as_f64() {
            Some(n) if n.is_finite() && n.abs() <= f64::from(f32::MAX) => Ok(n as f32),
            _ => Err(format!(
                "\"data\" holds only finite numbers; got {}.",
                short(v)
            )),
        })
        .collect()
}

/// One short line with nothing hidden in it.
pub(super) fn plain(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= MAX_TEXT
        && !s.chars().any(|c| c == '\n' || hides_text(c))
}

#[derive(Debug, Clone, PartialEq)]
pub struct DescriptionItem {
    pub term: DynString,
    pub detail: DynString,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DescriptionList {
    pub items: Vec<DescriptionItem>,
    /// Terms beside their details (`true`) or above them.
    pub inline: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineItem {
    pub title: DynString,
    pub time: Option<DynString>,
    pub description: Option<DynString>,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    pub items: Vec<TimelineItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Carousel {
    /// The slides, one shown at a time.
    pub children: Vec<String>,
    /// What the slides are, for screen readers.
    pub label: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeItem {
    pub label: DynString,
    /// Sent back as `"value"` in the action's context.
    pub value: String,
    pub children: Vec<TreeItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeView {
    pub items: Vec<TreeItem>,
    /// Values of the items open at first.
    pub open: Vec<String>,
    /// Sent with the picked item's value; with none, picking only shows it as selected.
    pub action: Option<Action>,
}

fn text_list(
    cx: &mut Cx,
    o: &mut Obj,
    key: &'static str,
    what: &str,
    mut each: impl FnMut(&mut Cx, &mut Obj) -> Option<()>,
) -> Option<()> {
    let v = o.require(cx, key)?;
    let at = o.at(key);
    let Value::Array(items) = v else {
        cx.invalid(
            at,
            format!("\"{key}\" must be an array of {what}; got {}.", short(v)),
        );
        return None;
    };
    if items.is_empty() || items.len() > MAX_ITEMS {
        cx.invalid(
            at,
            format!(
                "\"{key}\" holds 1 to {MAX_ITEMS} {what}; this has {}.",
                items.len()
            ),
        );
        return None;
    }
    let before = cx.errors.len();
    for (i, x) in items.iter().enumerate() {
        let iat = format!("{at}/{i}");
        let Some(mut io) = Obj::new(cx, &iat, x, what) else {
            continue;
        };
        each(cx, &mut io);
        io.finish(cx);
    }
    (cx.errors.len() == before).then_some(())
}

pub(super) fn short_string(
    cx: &mut Cx,
    o: &mut Obj,
    key: &'static str,
    required: bool,
) -> Option<DynString> {
    let s = if required {
        required_string(cx, o, key)
    } else {
        optional_string(cx, o, key)
    }?;
    if let DynString::Literal(t) = &s
        && !plain(t)
    {
        cx.invalid(
            o.at(key),
            format!("\"{key}\" is one line of 1 to {MAX_TEXT} characters with nothing hidden."),
        );
        return None;
    }
    Some(s)
}

/// An optional [`short_string`]: `Some(None)` when it's left out, `None` when it's bad.
pub(super) fn opt_short(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<Option<DynString>> {
    if o.get(key).is_none() {
        return Some(None);
    }
    short_string(cx, o, key, true).map(Some)
}

fn tree_items(
    cx: &mut Cx,
    at: &str,
    v: &Value,
    depth: usize,
    count: &mut usize,
) -> Option<Vec<TreeItem>> {
    let Value::Array(items) = v else {
        cx.invalid(
            at,
            format!("Tree items must be an array; got {}.", short(v)),
        );
        return None;
    };
    if depth > MAX_TREE_DEPTH {
        cx.invalid(
            at,
            format!("A TreeView nests at most {MAX_TREE_DEPTH} levels."),
        );
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, x) in items.iter().enumerate() {
        *count += 1;
        if *count > MAX_TREE_ITEMS {
            cx.invalid(
                at,
                format!("A TreeView holds at most {MAX_TREE_ITEMS} items."),
            );
            return None;
        }
        let iat = format!("{at}/{i}");
        let mut io = Obj::new(cx, &iat, x, "A tree item")?;
        let label = short_string(cx, &mut io, "label", true);
        let value = match io.require(cx, "value") {
            Some(Value::String(s)) if plain(s) && s.chars().count() <= 80 => Some(s.clone()),
            Some(other) => {
                cx.invalid(
                    io.at("value"),
                    format!("\"value\" is a short text; got {}.", short(other)),
                );
                None
            }
            None => None,
        };
        let children = match io.get("children") {
            Some(cv) => {
                let cat = io.at("children");
                tree_items(cx, &cat, cv, depth + 1, count)
            }
            None => Some(Vec::new()),
        };
        io.finish(cx);
        out.push(TreeItem {
            label: label?,
            value: value?,
            children: children?,
        });
    }
    Some(out)
}

fn tree_values<'a>(items: &'a [TreeItem], out: &mut Vec<&'a str>) {
    for it in items {
        out.push(&it.value);
        tree_values(&it.children, out);
    }
}

fn tone_of(cx: &mut Cx, o: &mut Obj) -> Option<Tone> {
    match o.string(cx, "tone").as_deref() {
        None | Some("neutral") => Some(Tone::Neutral),
        Some("info") => Some(Tone::Info),
        Some("success") => Some(Tone::Success),
        Some("warning") => Some(Tone::Warning),
        Some("danger") => Some(Tone::Danger),
        Some(other) => {
            cx.invalid(
                o.at("tone"),
                format!(
                    "\"tone\" must be one of neutral, info, success, warning or danger; got \"{other}\"."
                ),
            );
            None
        }
    }
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Chart" => {
            let kind = match o.string(cx, "kind").as_deref() {
                None | Some("bar") => Some(ChartKind::Bar),
                Some("line") => Some(ChartKind::Line),
                Some("area") => Some(ChartKind::Area),
                Some("pie") => Some(ChartKind::Pie),
                Some("donut") => Some(ChartKind::Donut),
                Some("radial") => Some(ChartKind::Radial),
                Some(other) => {
                    cx.invalid(
                        o.at("kind"),
                        format!(
                            "\"kind\" must be bar, line, area, pie, donut or radial; got \"{other}\"."
                        ),
                    );
                    None
                }
            };
            let label = short_string(cx, o, "label", true);
            let x = match o.require(cx, "x") {
                Some(Value::String(s)) if plain(s) => Some(s.clone()),
                Some(other) => {
                    cx.invalid(
                        o.at("x"),
                        format!("\"x\" names a field of each row; got {}.", short(other)),
                    );
                    None
                }
                None => None,
            };
            let series: Option<Vec<String>> = match o.require(cx, "series") {
                Some(Value::Array(a))
                    if !a.is_empty()
                        && a.len() <= MAX_CHART_SERIES
                        && a.iter().all(|s| s.as_str().is_some_and(plain)) =>
                {
                    Some(
                        a.iter()
                            .filter_map(|s| s.as_str().map(String::from))
                            .collect(),
                    )
                }
                Some(other) => {
                    cx.invalid(
                        o.at("series"),
                        format!(
                            "\"series\" lists 1 to {MAX_CHART_SERIES} fields of each row to draw; got {}.",
                            short(other)
                        ),
                    );
                    None
                }
                None => None,
            };
            let horizontal = o.boolean(cx, "horizontal").unwrap_or(false);
            let height = whole(cx, o, "height", 80, 400)?.unwrap_or(160);
            let data = o
                .require(cx, "data")
                .and_then(|v| dyn_value(cx, &o.at("data"), "data", v));
            let (kind, x, series, data) = (kind?, x?, series?, data?);
            if (kind == ChartKind::Bar || kind.round()) && series.len() != 1 {
                let what = if kind == ChartKind::Bar {
                    "A bar chart draws one series."
                } else {
                    "A pie, donut or radial chart draws one series."
                };
                cx.invalid(o.at("series"), what);
                return None;
            }
            if kind != ChartKind::Bar && horizontal {
                cx.invalid(o.at("horizontal"), "Only a bar chart can be horizontal.");
                return None;
            }
            if let DynValue::Literal(d) = &data {
                let checked = chart_rows(d, &x, &series)
                    .and_then(|r| if kind.round() { round_rows(&r) } else { Ok(()) });
                if let Err(why) = checked {
                    cx.invalid(o.at("data"), why);
                    return None;
                }
            }
            KitKind::Chart(Chart {
                kind,
                label: label?,
                data,
                x,
                series,
                horizontal,
                height,
            })
        }
        "DescriptionList" => {
            let mut items = Vec::new();
            let ok = text_list(cx, o, "items", "{term, detail} items", |cx, io| {
                let term = short_string(cx, io, "term", true);
                let detail = short_string(cx, io, "detail", true);
                items.push(DescriptionItem {
                    term: term?,
                    detail: detail?,
                });
                Some(())
            });
            let inline = o.boolean(cx, "inline").unwrap_or(true);
            ok?;
            KitKind::DescriptionList(DescriptionList { items, inline })
        }
        "Timeline" => {
            let mut items = Vec::new();
            let ok = text_list(
                cx,
                o,
                "items",
                "{title, time, description} items",
                |cx, io| {
                    let title = short_string(cx, io, "title", true);
                    let time = short_string(cx, io, "time", false);
                    let description = short_string(cx, io, "description", false);
                    let tone = tone_of(cx, io);
                    items.push(TimelineItem {
                        title: title?,
                        time,
                        description,
                        tone: tone?,
                    });
                    Some(())
                },
            );
            ok?;
            KitKind::Timeline(Timeline { items })
        }
        "Carousel" => {
            let children = id_list(cx, o, "children", MAX_SLIDES)?;
            if children.len() < 2 {
                cx.invalid(
                    o.at("children"),
                    format!("A Carousel has 2 to {MAX_SLIDES} slides."),
                );
                return None;
            }
            let label = short_string(cx, o, "label", false);
            KitKind::Carousel(Carousel { children, label })
        }
        "TreeView" => {
            let v = o.require(cx, "items")?;
            let at = o.at("items");
            let mut count = 0;
            let items = tree_items(cx, &at, v, 1, &mut count)?;
            if items.is_empty() {
                cx.invalid(at, "A TreeView has at least one item.");
                return None;
            }
            let mut values = Vec::new();
            tree_values(&items, &mut values);
            let mut seen = std::collections::HashSet::new();
            if let Some(dup) = values.iter().find(|v| !seen.insert(**v)) {
                cx.invalid(at, format!("Two items have the value \"{dup}\"."));
                return None;
            }
            // Each open value is an item's, once: at most one entry per item.
            let known: std::collections::HashSet<&str> = values.iter().copied().collect();
            let open: Vec<String> = match o.get("open") {
                None => Vec::new(),
                Some(Value::Array(a))
                    if a.len() <= MAX_TREE_ITEMS
                        && a.iter()
                            .all(|x| x.as_str().is_some_and(|s| known.contains(s))) =>
                {
                    let mut once = std::collections::HashSet::new();
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .filter(|s| once.insert(*s))
                        .map(String::from)
                        .collect()
                }
                Some(other) => {
                    cx.invalid(
                        o.at("open"),
                        format!(
                            "\"open\" lists values of items open at first; got {}.",
                            short(other)
                        ),
                    );
                    return None;
                }
            };
            let act = event_action(
                cx,
                o,
                "action",
                false,
                format_args!("A TreeView's \"action\" must be an event."),
            )?;
            KitKind::TreeView(TreeView {
                items,
                open,
                action: act,
            })
        }
        "Gauge" => {
            let label = short_string(cx, o, "label", true);
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_number(cx, &o.at("value"), "value", v));
            let end = |cx: &mut Cx, o: &mut Obj, key: &'static str, dflt: f64| match o.get(key) {
                None => Some(dflt),
                Some(v) => match v.as_f64() {
                    Some(n) if n.is_finite() && n.abs() <= 1e12 => Some(n),
                    _ => {
                        cx.invalid(
                            o.at(key),
                            format!("\"{key}\" is a number; got {}.", short(v)),
                        );
                        None
                    }
                },
            };
            let (min, max) = (end(cx, o, "min", 0.0), end(cx, o, "max", 100.0));
            let value_text = match o.get("valueText") {
                None => Some(None),
                Some(_) => match short_string(cx, o, "valueText", true) {
                    Some(DynString::Literal(t)) if t.chars().count() > MAX_VALUE_TEXT => {
                        cx.invalid(
                            o.at("valueText"),
                            format!("\"valueText\" is at most {MAX_VALUE_TEXT} characters."),
                        );
                        None
                    }
                    other => other.map(Some),
                },
            };
            let size = whole(cx, o, "size", 80, 240)?.unwrap_or(140);
            let (label, value, min, max, value_text) = (label?, value?, min?, max?, value_text?);
            if min >= max {
                cx.invalid(o.at("max"), "\"max\" must be above \"min\".");
                return None;
            }
            KitKind::Gauge(Gauge {
                label,
                value,
                min,
                max,
                value_text,
                size,
            })
        }
        "Sparkline" => {
            let label = short_string(cx, o, "label", true);
            let kind = match o.choice(cx, "kind", &["line", "bar"], "line") {
                "bar" => SparkKind::Bar,
                _ => SparkKind::Line,
            };
            let height = whole(cx, o, "height", 24, 80)?.unwrap_or(32);
            let data = o
                .require(cx, "data")
                .and_then(|v| dyn_value(cx, &o.at("data"), "data", v));
            let (label, data) = (label?, data?);
            if let DynValue::Literal(d) = &data
                && let Err(why) = spark_values(d)
            {
                cx.invalid(o.at("data"), why);
                return None;
            }
            KitKind::Sparkline(Sparkline {
                label,
                data,
                kind,
                height,
            })
        }
        _ => return None,
    })
}
