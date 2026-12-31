//! The kit's form parts: Item, Field and InputGroup.
//!
//! They arrange other components: a row with a title and its actions, a label and hint over an
//! input, and words or icons around an input. None of them is an input itself, and the kit has
//! no input for one-time codes or other secrets.

use super::super::{IconName, child, event_action};
use super::data::{opt_short, short_string};
use super::layout::id_list;
use super::{KitKind, opt_icon};
use crate::error::Cx;
use crate::read::Obj;
use crate::value::{Action, DynString};

/// Most buttons at the end of an Item.
pub const MAX_ITEM_ACTIONS: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub title: DynString,
    pub description: Option<DynString>,
    pub icon: Option<IconName>,
    /// Components at the row's end, usually buttons.
    pub actions: Vec<String>,
    /// Pressing the whole row sends this event.
    pub action: Option<Action>,
    pub outline: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub label: DynString,
    pub description: Option<DynString>,
    pub child: String,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputGroup {
    pub child: String,
    pub start: Option<DynString>,
    pub end: Option<DynString>,
    pub start_icon: Option<IconName>,
    pub end_icon: Option<IconName>,
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Item" => {
            let title = short_string(cx, o, "title", true);
            let description = opt_short(cx, o, "description");
            let icon = opt_icon(cx, o, "icon");
            let actions = id_list(cx, o, "actions", MAX_ITEM_ACTIONS);
            let act = event_action(
                cx,
                o,
                "action",
                false,
                format_args!("An Item's \"action\" must be an event."),
            );
            let outline = o.choice(cx, "variant", &["plain", "outline"], "plain") == "outline";
            let (title, description, icon, actions, act) =
                (title?, description?, icon?, actions?, act?);
            if act.is_some() && !actions.is_empty() {
                cx.invalid(
                    o.at("action"),
                    "An Item is pressed as a whole (\"action\") or has buttons (\"actions\"), not both.",
                );
                return None;
            }
            KitKind::Item(Item {
                title,
                description,
                icon,
                actions,
                action: act,
                outline,
            })
        }
        "Field" => {
            let label = short_string(cx, o, "label", true);
            let description = opt_short(cx, o, "description");
            let ch = child(cx, o, "child");
            let required = o.boolean(cx, "required").unwrap_or(false);
            KitKind::Field(Field {
                label: label?,
                description: description?,
                child: ch?,
                required,
            })
        }
        "InputGroup" => {
            let ch = child(cx, o, "child");
            let start = opt_short(cx, o, "start");
            let end = opt_short(cx, o, "end");
            let start_icon = opt_icon(cx, o, "startIcon");
            let end_icon = opt_icon(cx, o, "endIcon");
            let (ch, start, end, start_icon, end_icon) =
                (ch?, start?, end?, start_icon?, end_icon?);
            if start.is_none() && end.is_none() && start_icon.is_none() && end_icon.is_none() {
                cx.invalid(
                    o.at("child"),
                    "An InputGroup needs \"start\", \"end\", \"startIcon\" or \"endIcon\" around its child.",
                );
                return None;
            }
            KitKind::InputGroup(InputGroup {
                child: ch,
                start,
                end,
                start_icon,
                end_icon,
            })
        }
        _ => return None,
    })
}
