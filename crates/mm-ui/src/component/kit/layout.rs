//! The kit's layout and surface components: Accordion, Collapsible, Tabs, Grid, Box,
//! Container, AspectRatio, ScrollArea, Resizable, AppBar and Empty.

use serde_json::Value;

use super::super::basic::icon_name;
use super::super::{IconName, child, optional_string, required_string};
use super::{KitKind, whole};
use crate::error::{Cx, ptr};
use crate::read::{Obj, component_id, short};
use crate::value::{ChildList, DynString, child_list, dyn_string};

/// Most sections in one Accordion, or tabs in one Tabs.
pub const MAX_SECTIONS: usize = 24;
/// Most columns in a Grid.
pub const MAX_GRID_COLUMNS: u32 = 12;
/// Most actions in an AppBar.
pub const MAX_BAR_ACTIONS: usize = 6;

/// One titled part of an Accordion or Tabs.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title: DynString,
    pub child: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Accordion {
    pub items: Vec<Section>,
    /// Several sections may be open at once.
    pub multiple: bool,
    /// Indexes open when first drawn.
    pub open: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Collapsible {
    pub title: DynString,
    pub child: String,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tabs {
    pub tabs: Vec<Section>,
    /// The tab shown first.
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub children: ChildList,
    pub columns: u32,
    pub gap: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxFill {
    None,
    Subtle,
    Raised,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoxEl {
    pub child: String,
    pub padding: f64,
    pub fill: BoxFill,
    pub border: bool,
    pub radius: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerWidth {
    Small,
    Medium,
    Large,
}

impl ContainerWidth {
    pub fn points(self) -> f32 {
        match self {
            ContainerWidth::Small => 420.0,
            ContainerWidth::Medium => 560.0,
            ContainerWidth::Large => 720.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub child: String,
    pub max_width: ContainerWidth,
    pub center: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AspectRatio {
    pub child: String,
    pub ratio: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScrollArea {
    pub child: String,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resizable {
    pub start: String,
    pub end: String,
    pub direction: SplitDirection,
    /// The start pane's share when first drawn, 0.1 to 0.9.
    pub split: f64,
    /// Height of the whole, in points.
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppBar {
    pub title: DynString,
    pub subtitle: Option<DynString>,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Empty {
    pub title: DynString,
    pub text: Option<DynString>,
    pub icon: Option<IconName>,
    pub action: Option<String>,
}

fn sections(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<Vec<Section>> {
    let v = o.require(cx, key)?;
    let at = o.at(key);
    let Value::Array(items) = v else {
        cx.invalid(
            at,
            format!(
                "\"{key}\" must be an array of {{title, child}}; got {}.",
                short(v)
            ),
        );
        return None;
    };
    if items.is_empty() || items.len() > MAX_SECTIONS {
        cx.invalid(
            at,
            format!(
                "\"{key}\" holds 1 to {MAX_SECTIONS} sections; this has {}.",
                items.len()
            ),
        );
        return None;
    }
    let before = cx.errors.len();
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let iat = ptr(&at, i);
        let Some(mut so) = Obj::new(cx, &iat, item, "A section") else {
            continue;
        };
        let title = required_string(cx, &mut so, "title");
        let ch = child(cx, &mut so, "child");
        so.finish(cx);
        if let (Some(title), Some(child)) = (title, ch) {
            out.push(Section { title, child });
        }
    }
    (cx.errors.len() == before).then_some(out)
}

fn ranged(
    cx: &mut Cx,
    o: &mut Obj,
    key: &'static str,
    lo: f64,
    hi: f64,
    default: f64,
) -> Option<f64> {
    match o.number(cx, key) {
        None if o.get(key).is_some() => None,
        None => Some(default),
        Some(n) if (lo..=hi).contains(&n) => Some(n),
        Some(n) => {
            cx.invalid(
                o.at(key),
                format!("\"{key}\" must be from {lo} to {hi}; got {n}."),
            );
            None
        }
    }
}

pub(super) fn id_list(
    cx: &mut Cx,
    o: &mut Obj,
    key: &'static str,
    max: usize,
) -> Option<Vec<String>> {
    let Some(v) = o.get(key) else {
        return Some(Vec::new());
    };
    let at = o.at(key);
    let Value::Array(items) = v else {
        cx.invalid(
            at,
            format!(
                "\"{key}\" must be an array of component ids; got {}.",
                short(v)
            ),
        );
        return None;
    };
    if items.len() > max {
        cx.invalid(
            at,
            format!("\"{key}\" holds at most {max}; this has {}.", items.len()),
        );
        return None;
    }
    let before = cx.errors.len();
    let ids: Vec<String> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| component_id(cx, &ptr(&at, i), item))
        .collect();
    (cx.errors.len() == before).then_some(ids)
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Accordion" => {
            let items = sections(cx, o, "items");
            let multiple = o.boolean(cx, "multiple").unwrap_or(false);
            let open: Vec<usize> = match o.get("open") {
                None => Vec::new(),
                Some(Value::Array(a)) if a.iter().all(|x| x.as_u64().is_some()) => a
                    .iter()
                    .filter_map(|x| x.as_u64())
                    .map(|x| x as usize)
                    .collect(),
                Some(other) => {
                    cx.invalid(
                        o.at("open"),
                        format!(
                            "\"open\" lists the indexes of the sections open at first, like [0]; got {}.",
                            short(other)
                        ),
                    );
                    return None;
                }
            };
            let items = items?;
            if let Some(bad) = open.iter().find(|i| **i >= items.len()) {
                cx.invalid(
                    o.at("open"),
                    format!(
                        "\"open\" names section {bad}, but there are {} (counting from 0).",
                        items.len()
                    ),
                );
                return None;
            }
            let mut seen = std::collections::HashSet::new();
            if !open.iter().all(|i| seen.insert(*i)) {
                cx.invalid(o.at("open"), "\"open\" names each section once.");
                return None;
            }
            if !multiple && open.len() > 1 {
                cx.invalid(
                    o.at("open"),
                    "Only one section can be open unless \"multiple\" is true.",
                );
                return None;
            }
            KitKind::Accordion(Accordion {
                items,
                multiple,
                open,
            })
        }
        "Collapsible" => {
            let title = required_string(cx, o, "title");
            let ch = child(cx, o, "child");
            let open = o.boolean(cx, "open").unwrap_or(false);
            KitKind::Collapsible(Collapsible {
                title: title?,
                child: ch?,
                open,
            })
        }
        "Tabs" => {
            let tabs = sections(cx, o, "tabs");
            let selected = whole(cx, o, "selected", 0, (MAX_SECTIONS - 1) as u64)?;
            let tabs = tabs?;
            let selected = selected.unwrap_or(0) as usize;
            if selected >= tabs.len() {
                cx.invalid(
                    o.at("selected"),
                    format!(
                        "\"selected\" is tab {selected}, but there are {} (counting from 0).",
                        tabs.len()
                    ),
                );
                return None;
            }
            KitKind::Tabs(Tabs { tabs, selected })
        }
        "Grid" => {
            let children = o
                .require(cx, "children")
                .and_then(|v| child_list(cx, &o.at("children"), v));
            let columns = whole(cx, o, "columns", 1, MAX_GRID_COLUMNS as u64)?.unwrap_or(2);
            let gap = ranged(cx, o, "gap", 0.0, 48.0, 12.0)?;
            KitKind::Grid(Grid {
                children: children?,
                columns,
                gap,
            })
        }
        "Box" => {
            let ch = child(cx, o, "child");
            let padding = ranged(cx, o, "padding", 0.0, 64.0, 12.0)?;
            let fill = match o.choice(cx, "fill", &["none", "subtle", "raised"], "none") {
                "subtle" => BoxFill::Subtle,
                "raised" => BoxFill::Raised,
                _ => BoxFill::None,
            };
            let border = o.boolean(cx, "border").unwrap_or(false);
            let radius = ranged(cx, o, "radius", 0.0, 32.0, 10.0)?;
            KitKind::Box(BoxEl {
                child: ch?,
                padding,
                fill,
                border,
                radius,
            })
        }
        "Container" => {
            let ch = child(cx, o, "child");
            let max_width = match o.choice(cx, "maxWidth", &["small", "medium", "large"], "medium")
            {
                "small" => ContainerWidth::Small,
                "large" => ContainerWidth::Large,
                _ => ContainerWidth::Medium,
            };
            let center = o.boolean(cx, "center").unwrap_or(true);
            KitKind::Container(Container {
                child: ch?,
                max_width,
                center,
            })
        }
        "AspectRatio" => {
            let ch = child(cx, o, "child");
            let ratio = o.require(cx, "ratio").and_then(|_| o.number(cx, "ratio"));
            let ratio = ratio?;
            if !(0.1..=10.0).contains(&ratio) {
                cx.invalid(
                    o.at("ratio"),
                    format!("\"ratio\" is width over height, from 0.1 to 10 (16:9 is 1.78); got {ratio}."),
                );
                return None;
            }
            KitKind::AspectRatio(AspectRatio { child: ch?, ratio })
        }
        "ScrollArea" => {
            let ch = child(cx, o, "child");
            let height = ranged(cx, o, "height", 40.0, 1200.0, 240.0)?;
            KitKind::ScrollArea(ScrollArea { child: ch?, height })
        }
        "Resizable" => {
            let start = child(cx, o, "start");
            let end = child(cx, o, "end");
            let direction =
                match o.choice(cx, "direction", &["horizontal", "vertical"], "horizontal") {
                    "vertical" => SplitDirection::Vertical,
                    _ => SplitDirection::Horizontal,
                };
            let split = ranged(cx, o, "split", 0.1, 0.9, 0.5)?;
            let height = ranged(cx, o, "height", 80.0, 1200.0, 240.0)?;
            let (start, end) = (start?, end?);
            if start == end {
                cx.invalid(
                    o.at("end"),
                    "\"start\" and \"end\" must be different components.",
                );
                return None;
            }
            KitKind::Resizable(Resizable {
                start,
                end,
                direction,
                split,
                height,
            })
        }
        "AppBar" => {
            let title = required_string(cx, o, "title");
            let subtitle = optional_string(cx, o, "subtitle");
            let actions = id_list(cx, o, "actions", MAX_BAR_ACTIONS)?;
            KitKind::AppBar(AppBar {
                title: title?,
                subtitle,
                actions,
            })
        }
        "Empty" => {
            let title = required_string(cx, o, "title");
            let text = match o.get("text") {
                Some(v) => Some(dyn_string(cx, &o.at("text"), "text", v)?),
                None => None,
            };
            let icon = match o.get("icon") {
                Some(v) => {
                    let at = o.at("icon");
                    Some(icon_name(cx, &at, v)?)
                }
                None => None,
            };
            let action = match o.get("action") {
                Some(v) => Some(component_id(cx, &o.at("action"), v)?),
                None => None,
            };
            KitKind::Empty(Empty {
                title: title?,
                text,
                icon,
                action,
            })
        }
        _ => return None,
    })
}
