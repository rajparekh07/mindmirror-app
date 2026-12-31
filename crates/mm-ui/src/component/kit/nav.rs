//! The kit's navigation components: Breadcrumbs, Pagination, Stepper, BottomNavigation,
//! NavigationMenu, Sidebar, Menu, ContextMenu, Menubar, Command, SpeedDial and Fab.
//!
//! A component the user picks something in takes an `action` event. mindmirror sends it when the
//! user picks, with the picked item's `value` added to its context as `"value"`. Components that
//! keep a current item (Pagination, Stepper, BottomNavigation, Sidebar) can also bind it with
//! `value`, which mindmirror updates as the user moves.

use serde_json::Value;

use super::super::basic::icon_name;
use super::super::{IconName, child, event_action, optional_string, required_string};
use super::{KitKind, opt_icon};
use crate::error::{Cx, ptr};
use crate::read::{Obj, short};
use crate::value::{Action, DynNumber, DynString, action, dyn_number, dyn_string};

/// Most items in one list of a navigation component.
pub const MAX_NAV_ITEMS: usize = 50;
/// Longest Command group heading.
pub const MAX_GROUP_CHARS: usize = 40;
/// Most menus in a Menubar.
pub const MAX_MENUS: usize = 8;
/// Most pages a Pagination counts.
pub const MAX_PAGES: u64 = 100_000;
/// Most steps in a Stepper.
pub const MAX_STEPS: usize = 12;

/// One thing the user can pick.
#[derive(Debug, Clone, PartialEq)]
pub struct NavItem {
    pub label: DynString,
    /// Sent back as `"value"` in the action's context.
    pub value: String,
    pub icon: Option<IconName>,
    /// A shortcut shown beside it, like "⌘K" (shown only; mindmirror binds no keys).
    pub shortcut: Option<String>,
    /// Drawn in the danger colour, for things like Delete.
    pub danger: bool,
    pub disabled: bool,
    /// A heading this item is listed under (Command only).
    pub group: Option<String>,
    /// Items under this one (NavigationMenu only; one level).
    pub items: Vec<NavItem>,
}

/// A line in a menu: an item, or a separator.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "nearly every entry of a menu is an Item, so a smaller Separator would save little"
)]
pub enum MenuEntry {
    Item(NavItem),
    Separator,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Breadcrumbs {
    /// The trail, outermost first; the last is where the user is.
    pub items: Vec<NavItem>,
    pub action: Option<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pagination {
    pub count: DynNumber,
    /// The current page, from 1.
    pub value: DynNumber,
    pub action: Option<Action>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub label: DynString,
    pub description: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stepper {
    pub steps: Vec<Step>,
    /// The step the user is on, from 0. Steps before it show as done.
    pub active: DynNumber,
    pub orientation: Orientation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BottomNavigation {
    pub items: Vec<NavItem>,
    pub value: DynString,
    pub action: Option<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NavigationMenu {
    pub items: Vec<NavItem>,
    pub action: Option<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SidebarSection {
    pub title: Option<DynString>,
    pub items: Vec<NavItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    pub sections: Vec<SidebarSection>,
    pub value: DynString,
    pub action: Option<Action>,
    /// The page beside the sidebar.
    pub child: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub label: DynString,
    pub icon: Option<IconName>,
    pub items: Vec<MenuEntry>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextMenu {
    pub child: String,
    pub items: Vec<MenuEntry>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenubarMenu {
    pub label: DynString,
    pub items: Vec<MenuEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Menubar {
    pub menus: Vec<MenubarMenu>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub placeholder: Option<DynString>,
    pub items: Vec<NavItem>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpeedDial {
    pub label: DynString,
    pub icon: Option<IconName>,
    pub items: Vec<NavItem>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fab {
    pub label: DynString,
    pub icon: IconName,
    /// Show the label beside the icon (MUI's extended FAB).
    pub extended: bool,
    pub action: Action,
}

/// What each list of items may hold.
#[derive(Clone, Copy)]
struct Allow {
    shortcut: bool,
    danger: bool,
    group: bool,
    sub: bool,
}

const PLAIN: Allow = Allow {
    shortcut: false,
    danger: false,
    group: false,
    sub: false,
};

fn item(cx: &mut Cx, at: &str, v: &Value, allow: Allow) -> Option<NavItem> {
    let mut o = Obj::new(cx, at, v, "An item")?;
    let label = required_string(cx, &mut o, "label");
    let value = match o.require(cx, "value") {
        Some(Value::String(s)) if !s.is_empty() && s.len() <= 200 => Some(s.clone()),
        Some(other) => {
            cx.invalid(
                o.at("value"),
                format!(
                    "An item's \"value\" must be a non-empty string of at most 200 characters; got {}.",
                    short(other)
                ),
            );
            None
        }
        None => None,
    };
    let icon = match o.get("icon") {
        Some(iv) => {
            let iat = o.at("icon");
            Some(icon_name(cx, &iat, iv)?)
        }
        None => None,
    };
    let shortcut = if allow.shortcut {
        let s = o.string(cx, "shortcut");
        if let Some(sc) = &s
            && (sc.chars().count() > 16 || sc.chars().any(char::is_control))
        {
            cx.invalid(
                o.at("shortcut"),
                "\"shortcut\" is a few characters, like \"⌘K\".",
            );
            return None;
        }
        s
    } else {
        None
    };
    let danger = allow.danger && o.boolean(cx, "danger").unwrap_or(false);
    let disabled = o.boolean(cx, "disabled").unwrap_or(false);
    let group = if allow.group {
        let g = o.string(cx, "group");
        if let Some(g) = &g
            && (g.trim().is_empty()
                || g.chars().count() > MAX_GROUP_CHARS
                || g.chars().any(char::is_control))
        {
            cx.invalid(
                o.at("group"),
                format!("A \"group\" heading is one line of 1 to {MAX_GROUP_CHARS} characters."),
            );
            return None;
        }
        g
    } else {
        None
    };
    let items = if allow.sub {
        match o.get("items") {
            Some(sv) => {
                let sat = o.at("items");
                items_at(cx, &sat, sv, PLAIN)?
            }
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };
    o.finish(cx);
    Some(NavItem {
        label: label?,
        value: value?,
        icon,
        shortcut,
        danger,
        disabled,
        group,
        items,
    })
}

fn items_at(cx: &mut Cx, at: &str, v: &Value, allow: Allow) -> Option<Vec<NavItem>> {
    let Value::Array(list) = v else {
        cx.invalid(
            at,
            format!(
                "\"items\" must be an array of {{label, value}}; got {}.",
                short(v)
            ),
        );
        return None;
    };
    if list.is_empty() || list.len() > MAX_NAV_ITEMS {
        cx.invalid(
            at,
            format!(
                "A list holds 1 to {MAX_NAV_ITEMS} items; this has {}.",
                list.len()
            ),
        );
        return None;
    }
    let before = cx.errors.len();
    let mut out: Vec<NavItem> = Vec::new();
    for (i, x) in list.iter().enumerate() {
        let iat = ptr(at, i);
        if let Some(it) = item(cx, &iat, x, allow) {
            if out.iter().any(|o| o.value == it.value) {
                cx.invalid(iat, format!("Two items have the value \"{}\".", it.value));
                continue;
            }
            out.push(it);
        }
    }
    (cx.errors.len() == before).then_some(out)
}

fn items(cx: &mut Cx, o: &mut Obj, key: &'static str, allow: Allow) -> Option<Vec<NavItem>> {
    let v = o.require(cx, key)?;
    let at = o.at(key);
    items_at(cx, &at, v, allow)
}

fn menu_entries(cx: &mut Cx, at: &str, v: &Value) -> Option<Vec<MenuEntry>> {
    let Value::Array(list) = v else {
        cx.invalid(
            at,
            format!(
                "\"items\" must be an array of {{label, value}} or {{\"separator\": true}}; got {}.",
                short(v)
            ),
        );
        return None;
    };
    if list.is_empty() || list.len() > MAX_NAV_ITEMS {
        cx.invalid(
            at,
            format!(
                "A menu holds 1 to {MAX_NAV_ITEMS} entries; this has {}.",
                list.len()
            ),
        );
        return None;
    }
    let allow = Allow {
        shortcut: true,
        danger: true,
        group: false,
        sub: false,
    };
    let before = cx.errors.len();
    let mut out = Vec::new();
    let mut values: Vec<String> = Vec::new();
    for (i, x) in list.iter().enumerate() {
        let iat = ptr(at, i);
        if x.get("separator").is_some() {
            if x != &serde_json::json!({"separator": true}) {
                cx.invalid(iat, "A separator is exactly {\"separator\": true}.");
            } else {
                out.push(MenuEntry::Separator);
            }
            continue;
        }
        if let Some(it) = item(cx, &iat, x, allow) {
            if values.contains(&it.value) {
                cx.invalid(iat, format!("Two items have the value \"{}\".", it.value));
                continue;
            }
            values.push(it.value.clone());
            out.push(MenuEntry::Item(it));
        }
    }
    if cx.errors.len() == before && values.is_empty() {
        cx.invalid(at, "A menu needs at least one item, not only separators.");
        return None;
    }
    (cx.errors.len() == before).then_some(out)
}

/// The `action` a picked item goes to: an event, required or optional.
fn pick_action(cx: &mut Cx, o: &mut Obj, required: bool, what: &str) -> Option<Option<Action>> {
    event_action(
        cx,
        o,
        "action",
        required,
        format_args!(
            "{what}'s \"action\" must be an event ({{\"event\": {{\"name\": ...}}}}); the picked item's value is added to its context as \"value\"."
        ),
    )
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Breadcrumbs" => {
            let items = items(cx, o, "items", PLAIN);
            let act = pick_action(cx, o, false, "Breadcrumbs")?;
            KitKind::Breadcrumbs(Breadcrumbs {
                items: items?,
                action: act,
            })
        }
        "Pagination" => {
            let count = o
                .require(cx, "count")
                .and_then(|v| dyn_number(cx, &o.at("count"), "count", v));
            if let Some(DynNumber::Literal(n)) = &count
                && !(n.fract() == 0.0 && *n >= 1.0 && *n <= MAX_PAGES as f64)
            {
                cx.invalid(
                    o.at("count"),
                    format!("\"count\" is a whole number of pages from 1 to {MAX_PAGES}; got {n}."),
                );
                return None;
            }
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_number(cx, &o.at("value"), "value", v));
            let act = pick_action(cx, o, false, "A Pagination")?;
            KitKind::Pagination(Pagination {
                count: count?,
                value: value?,
                action: act,
            })
        }
        "Stepper" => {
            let v = o.require(cx, "steps")?;
            let at = o.at("steps");
            let Value::Array(list) = v else {
                cx.invalid(
                    at,
                    format!("\"steps\" must be an array of {{label}}; got {}.", short(v)),
                );
                return None;
            };
            if list.is_empty() || list.len() > MAX_STEPS {
                cx.invalid(
                    at,
                    format!(
                        "A Stepper has 1 to {MAX_STEPS} steps; this has {}.",
                        list.len()
                    ),
                );
                return None;
            }
            let before = cx.errors.len();
            let mut steps = Vec::new();
            for (i, x) in list.iter().enumerate() {
                let iat = ptr(&at, i);
                let Some(mut so) = Obj::new(cx, &iat, x, "A step") else {
                    continue;
                };
                let label = required_string(cx, &mut so, "label");
                let description = optional_string(cx, &mut so, "description");
                so.finish(cx);
                if let Some(label) = label {
                    steps.push(Step { label, description });
                }
            }
            if cx.errors.len() > before {
                return None;
            }
            let active = o
                .require(cx, "active")
                .and_then(|v| dyn_number(cx, &o.at("active"), "active", v));
            let orientation =
                match o.choice(cx, "orientation", &["horizontal", "vertical"], "horizontal") {
                    "vertical" => Orientation::Vertical,
                    _ => Orientation::Horizontal,
                };
            KitKind::Stepper(Stepper {
                steps,
                active: active?,
                orientation,
            })
        }
        "BottomNavigation" => {
            let items = items(cx, o, "items", PLAIN);
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string(cx, &o.at("value"), "value", v));
            let act = pick_action(cx, o, false, "A BottomNavigation")?;
            let items = items?;
            if !(2..=6).contains(&items.len()) {
                cx.invalid(
                    o.at("items"),
                    format!(
                        "A BottomNavigation shows 2 to 6 items; this has {}.",
                        items.len()
                    ),
                );
                return None;
            }
            KitKind::BottomNavigation(BottomNavigation {
                items,
                value: value?,
                action: act,
            })
        }
        "NavigationMenu" => {
            let allow = Allow { sub: true, ..PLAIN };
            let items = items(cx, o, "items", allow);
            let act = pick_action(cx, o, false, "A NavigationMenu")?;
            KitKind::NavigationMenu(NavigationMenu {
                items: items?,
                action: act,
            })
        }
        "Sidebar" => {
            let v = o.require(cx, "sections")?;
            let at = o.at("sections");
            let Value::Array(list) = v else {
                cx.invalid(
                    at,
                    format!(
                        "\"sections\" must be an array of {{title, items}}; got {}.",
                        short(v)
                    ),
                );
                return None;
            };
            if list.is_empty() || list.len() > 12 {
                cx.invalid(
                    at,
                    format!("A Sidebar has 1 to 12 sections; this has {}.", list.len()),
                );
                return None;
            }
            let before = cx.errors.len();
            let mut sections = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for (i, x) in list.iter().enumerate() {
                let iat = ptr(&at, i);
                let Some(mut so) = Obj::new(cx, &iat, x, "A sidebar section") else {
                    continue;
                };
                let title = optional_string(cx, &mut so, "title");
                let its = items(cx, &mut so, "items", PLAIN);
                so.finish(cx);
                if let Some(its) = its {
                    for it in &its {
                        if seen.contains(&it.value) {
                            cx.invalid(
                                iat.clone(),
                                format!("Two items have the value \"{}\".", it.value),
                            );
                        }
                        seen.push(it.value.clone());
                    }
                    sections.push(SidebarSection { title, items: its });
                }
            }
            if cx.errors.len() > before {
                return None;
            }
            if seen.len() > MAX_NAV_ITEMS {
                cx.invalid(
                    at,
                    format!(
                        "A Sidebar has at most {MAX_NAV_ITEMS} items across all its sections; this has {}.",
                        seen.len()
                    ),
                );
                return None;
            }
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string(cx, &o.at("value"), "value", v));
            let act = pick_action(cx, o, false, "A Sidebar")?;
            let ch = match o.get("child") {
                Some(_) => Some(child(cx, o, "child")?),
                None => None,
            };
            KitKind::Sidebar(Sidebar {
                sections,
                value: value?,
                action: act,
                child: ch,
            })
        }
        "Menu" => {
            let label = required_string(cx, o, "label");
            let icon = opt_icon(cx, o, "icon")?;
            let entries = o
                .require(cx, "items")
                .and_then(|v| menu_entries(cx, &o.at("items"), v));
            let act = pick_action(cx, o, true, "A Menu")?;
            KitKind::Menu(Menu {
                label: label?,
                icon,
                items: entries?,
                action: act?,
            })
        }
        "ContextMenu" => {
            let ch = child(cx, o, "child");
            let entries = o
                .require(cx, "items")
                .and_then(|v| menu_entries(cx, &o.at("items"), v));
            let act = pick_action(cx, o, true, "A ContextMenu")?;
            KitKind::ContextMenu(ContextMenu {
                child: ch?,
                items: entries?,
                action: act?,
            })
        }
        "Menubar" => {
            let v = o.require(cx, "menus")?;
            let at = o.at("menus");
            let Value::Array(list) = v else {
                cx.invalid(
                    at,
                    format!(
                        "\"menus\" must be an array of {{label, items}}; got {}.",
                        short(v)
                    ),
                );
                return None;
            };
            if list.is_empty() || list.len() > MAX_MENUS {
                cx.invalid(
                    at,
                    format!(
                        "A Menubar has 1 to {MAX_MENUS} menus; this has {}.",
                        list.len()
                    ),
                );
                return None;
            }
            let before = cx.errors.len();
            let mut menus = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for (i, x) in list.iter().enumerate() {
                let iat = ptr(&at, i);
                let Some(mut mo) = Obj::new(cx, &iat, x, "A menu") else {
                    continue;
                };
                let label = required_string(cx, &mut mo, "label");
                let entries = mo
                    .require(cx, "items")
                    .and_then(|v| menu_entries(cx, &mo.at("items"), v));
                mo.finish(cx);
                if let (Some(label), Some(entries)) = (label, entries) {
                    for e in &entries {
                        if let MenuEntry::Item(it) = e {
                            if seen.contains(&it.value) {
                                cx.invalid(
                                    iat.clone(),
                                    format!(
                                        "Two items in the Menubar have the value \"{}\".",
                                        it.value
                                    ),
                                );
                            }
                            seen.push(it.value.clone());
                        }
                    }
                    menus.push(MenubarMenu {
                        label,
                        items: entries,
                    });
                }
            }
            if cx.errors.len() > before {
                return None;
            }
            let act = pick_action(cx, o, true, "A Menubar")?;
            KitKind::Menubar(Menubar {
                menus,
                action: act?,
            })
        }
        "Command" => {
            let placeholder = optional_string(cx, o, "placeholder");
            let allow = Allow {
                shortcut: true,
                group: true,
                ..PLAIN
            };
            let items = items(cx, o, "items", allow);
            let act = pick_action(cx, o, true, "A Command")?;
            KitKind::Command(Command {
                placeholder,
                items: items?,
                action: act?,
            })
        }
        "SpeedDial" => {
            let label = required_string(cx, o, "label");
            let icon = opt_icon(cx, o, "icon")?;
            let items = items(cx, o, "items", PLAIN);
            let act = pick_action(cx, o, true, "A SpeedDial")?;
            let items = items?;
            if items.len() > 8 {
                cx.invalid(
                    o.at("items"),
                    format!(
                        "A SpeedDial holds 1 to 8 actions; this has {}.",
                        items.len()
                    ),
                );
                return None;
            }
            KitKind::SpeedDial(SpeedDial {
                label: label?,
                icon,
                items,
                action: act?,
            })
        }
        "Fab" => {
            let label = required_string(cx, o, "label");
            let icon = o
                .require(cx, "icon")
                .and_then(|v| icon_name(cx, &o.at("icon"), v));
            let extended = o.boolean(cx, "extended").unwrap_or(false);
            let act = o
                .require(cx, "action")
                .and_then(|v| action(cx, &o.at("action"), v));
            KitKind::Fab(Fab {
                label: label?,
                icon: icon?,
                extended,
                action: act?,
            })
        }
        _ => return None,
    })
}
