//! The kit's overlay components: Dialog, AlertDialog, Popover, HoverCard, Sheet, Toast and
//! Backdrop.
//!
//! None of them is a window-level overlay. Each opens inside the agent's own surface, in the
//! page's flow, so it can never cover mindmirror's chrome, its permission cards or another
//! agent's surface. The dialog-like ones (Dialog, AlertDialog, Sheet, Toast) also say which
//! agent they come from, so they can't pass for mindmirror's own prompts.

use super::super::{child, event_action, optional_string, required_string};
use super::KitKind;
use super::display::Tone;
use crate::error::Cx;
use crate::read::Obj;
use crate::value::{Action, DynBool, DynString, dyn_bool};

/// Most actions in a Dialog's footer.
pub const MAX_DIALOG_ACTIONS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    /// The label of the button that opens it.
    pub trigger: DynString,
    pub title: DynString,
    pub description: Option<DynString>,
    pub child: Option<String>,
    /// Ids of the buttons in its footer.
    pub actions: Vec<String>,
    /// Whether it's open: a binding lets the agent open it; mindmirror writes `false` when the
    /// user closes it.
    pub open: Option<DynBool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlertDialog {
    pub trigger: DynString,
    pub title: DynString,
    pub description: Option<DynString>,
    pub confirm: Option<DynString>,
    pub cancel: Option<DynString>,
    /// Danger makes the confirm button red, for things that can't be undone.
    pub tone: Tone,
    /// Sent when the user confirms.
    pub action: Action,
    pub open: Option<DynBool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Popover {
    pub trigger: DynString,
    pub child: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HoverCard {
    /// What the user points at.
    pub child: String,
    /// What shows while they do.
    pub card: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetSide {
    Bottom,
    Right,
    Left,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub trigger: DynString,
    pub title: DynString,
    pub description: Option<DynString>,
    pub child: String,
    pub side: SheetSide,
    pub open: Option<DynBool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub message: DynString,
    pub title: Option<DynString>,
    pub tone: Tone,
    /// One action button, like Undo.
    pub action: Option<Action>,
    pub action_label: Option<DynString>,
    /// Whether it shows; a binding lets the agent show it again. mindmirror writes `false`
    /// when the user closes it.
    pub open: Option<DynBool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Backdrop {
    pub child: String,
    /// While true, the child is dimmed and can't be used, with a spinner over it.
    pub open: DynBool,
    pub label: Option<DynString>,
}

fn opt_bool(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<Option<DynBool>> {
    match o.get(key) {
        Some(v) => Some(Some(dyn_bool(cx, &o.at(key), key, v)?)),
        None => Some(None),
    }
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Dialog" => {
            let trigger = required_string(cx, o, "trigger");
            let title = required_string(cx, o, "title");
            let description = optional_string(cx, o, "description");
            let ch = match o.get("child") {
                Some(_) => Some(child(cx, o, "child")?),
                None => None,
            };
            let actions = super::layout::id_list(cx, o, "actions", MAX_DIALOG_ACTIONS)?;
            let open = opt_bool(cx, o, "open")?;
            KitKind::Dialog(Dialog {
                trigger: trigger?,
                title: title?,
                description,
                child: ch,
                actions,
                open,
            })
        }
        "AlertDialog" => {
            let trigger = required_string(cx, o, "trigger");
            let title = required_string(cx, o, "title");
            let description = optional_string(cx, o, "description");
            let confirm = optional_string(cx, o, "confirm");
            let cancel = optional_string(cx, o, "cancel");
            let t = Tone::read(cx, o, &["neutral", "danger"], "neutral");
            let act = event_action(
                cx,
                o,
                "action",
                true,
                format_args!(
                    "An AlertDialog's \"action\" must be an event ({{\"event\": {{\"name\": ...}}}})."
                ),
            )?;
            let open = opt_bool(cx, o, "open")?;
            KitKind::AlertDialog(AlertDialog {
                trigger: trigger?,
                title: title?,
                description,
                confirm,
                cancel,
                tone: t,
                action: act?,
                open,
            })
        }
        "Popover" => {
            let trigger = required_string(cx, o, "trigger");
            let ch = child(cx, o, "child");
            KitKind::Popover(Popover {
                trigger: trigger?,
                child: ch?,
            })
        }
        "HoverCard" => {
            let ch = child(cx, o, "child");
            let card = child(cx, o, "card");
            let (ch, card) = (ch?, card?);
            if ch == card {
                cx.invalid(
                    o.at("card"),
                    "\"child\" and \"card\" must be different components.",
                );
                return None;
            }
            KitKind::HoverCard(HoverCard { child: ch, card })
        }
        "Sheet" => {
            let trigger = required_string(cx, o, "trigger");
            let title = required_string(cx, o, "title");
            let description = optional_string(cx, o, "description");
            let ch = child(cx, o, "child");
            let side = match o.choice(cx, "side", &["bottom", "right", "left"], "bottom") {
                "right" => SheetSide::Right,
                "left" => SheetSide::Left,
                _ => SheetSide::Bottom,
            };
            let open = opt_bool(cx, o, "open")?;
            KitKind::Sheet(Sheet {
                trigger: trigger?,
                title: title?,
                description,
                child: ch?,
                side,
                open,
            })
        }
        "Toast" => {
            let message = required_string(cx, o, "message");
            let title = optional_string(cx, o, "title");
            let t = Tone::read(
                cx,
                o,
                &["neutral", "info", "success", "warning", "danger"],
                "neutral",
            );
            let act = event_action(
                cx,
                o,
                "action",
                false,
                format_args!(
                    "A Toast's \"action\" must be an event ({{\"event\": {{\"name\": ...}}}})."
                ),
            )?;
            let action_label = optional_string(cx, o, "actionLabel");
            if act.is_some() != action_label.is_some() {
                cx.invalid(
                    o.at("action"),
                    "A Toast's \"action\" and \"actionLabel\" go together: give both or neither.",
                );
                return None;
            }
            let open = opt_bool(cx, o, "open")?;
            KitKind::Toast(Toast {
                message: message?,
                title,
                tone: t,
                action: act,
                action_label,
                open,
            })
        }
        "Backdrop" => {
            let ch = child(cx, o, "child");
            let open = o
                .require(cx, "open")
                .and_then(|v| dyn_bool(cx, &o.at("open"), "open", v));
            let label = optional_string(cx, o, "label");
            KitKind::Backdrop(Backdrop {
                child: ch?,
                open: open?,
                label,
            })
        }
        _ => return None,
    })
}
