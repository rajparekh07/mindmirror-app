//! The kit's display and feedback components: Typography, Badge, Chip, Avatar, Kbd, Alert,
//! Progress, Spinner, Skeleton, Tooltip, Link and CodeBlock.

use serde_json::Value;

use super::super::basic::icon_name;
use super::super::{
    IconName, ImageSource, check_local_image_path, event_action, optional_string, required_string,
};
use super::{KitKind, whole};
use crate::error::Cx;
use crate::read::{Obj, component_id, short};
use crate::value::{
    Action, DynNumber, DynString, action, dyn_number, dyn_string, hides_text, is_web_url,
};

/// Most keys in one Kbd.
pub const MAX_KEYS: usize = 6;
/// Longest key name in a Kbd.
pub const MAX_KEY_CHARS: usize = 24;
/// Most lines a CodeBlock shows; the rest is left out with a note.
pub const MAX_CODE_LINES: usize = 400;
/// Most characters a CodeBlock holds; longer code isn't shown or copied.
pub const MAX_CODE_CHARS: usize = 20_000;
/// Most characters in a Tooltip's hint.
pub const MAX_TIP_CHARS: usize = 200;

/// A Tooltip's hint is one short line with nothing hidden in it, so it stays small and reads as
/// what it is.
pub fn tip_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= MAX_TIP_CHARS && !s.chars().any(hides_text)
}

/// Code is shown and copied only when what's copied is what's shown: no control characters
/// but tab and line feed, no bidi or zero-width characters, and not too long.
/// Windows line endings (`\r\n`) count as plain line feeds.
pub fn code_ok(s: &str) -> bool {
    let s = s.replace("\r\n", "\n");
    s.chars().count() <= MAX_CODE_CHARS
        && !s.chars().any(|c| c != '\t' && c != '\n' && hides_text(c))
}

/// Most lines a text Skeleton draws.
pub const MAX_SKELETON_LINES: u32 = 12;
/// Largest Skeleton width or height, in points.
pub const MAX_SKELETON_SIZE: f64 = 2000.0;

/// Text styles, as MUI's Typography and shadcn's typography page name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypographyVariant {
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
    Subtitle,
    Lead,
    Body,
    Small,
    Muted,
    Caption,
    Overline,
    Blockquote,
    Code,
}

impl TypographyVariant {
    pub const NAMES: &[&str] = &[
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "subtitle",
        "lead",
        "body",
        "small",
        "muted",
        "caption",
        "overline",
        "blockquote",
        "code",
    ];

    fn from_name(s: &str) -> TypographyVariant {
        match s {
            "h1" => TypographyVariant::H1,
            "h2" => TypographyVariant::H2,
            "h3" => TypographyVariant::H3,
            "h4" => TypographyVariant::H4,
            "h5" => TypographyVariant::H5,
            "h6" => TypographyVariant::H6,
            "subtitle" => TypographyVariant::Subtitle,
            "lead" => TypographyVariant::Lead,
            "small" => TypographyVariant::Small,
            "muted" => TypographyVariant::Muted,
            "caption" => TypographyVariant::Caption,
            "overline" => TypographyVariant::Overline,
            "blockquote" => TypographyVariant::Blockquote,
            "code" => TypographyVariant::Code,
            _ => TypographyVariant::Body,
        }
    }
}

/// A status colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Subtle,
    Info,
    Success,
    Warning,
    Danger,
}

impl Tone {
    /// Reads `tone`, one of `allowed`.
    pub(super) fn read(
        cx: &mut Cx,
        o: &mut Obj,
        allowed: &[&'static str],
        default: &'static str,
    ) -> Tone {
        match o.choice(cx, "tone", allowed, default) {
            "accent" => Tone::Accent,
            "subtle" => Tone::Subtle,
            "info" => Tone::Info,
            "success" => Tone::Success,
            "warning" => Tone::Warning,
            "danger" => Tone::Danger,
            _ => Tone::Neutral,
        }
    }
}

const BADGE_TONES: &[&str] = &[
    "neutral", "accent", "subtle", "success", "warning", "danger",
];
const ALERT_TONES: &[&str] = &["info", "success", "warning", "danger", "neutral"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

fn size(cx: &mut Cx, o: &mut Obj) -> Size {
    match o.choice(cx, "size", &["small", "medium", "large"], "medium") {
        "small" => Size::Small,
        "large" => Size::Large,
        _ => Size::Medium,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Typography {
    pub text: DynString,
    pub variant: TypographyVariant,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub text: DynString,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    pub label: DynString,
    pub icon: Option<IconName>,
    pub tone: Tone,
    /// Pressing the chip: an event, or `openUrl`.
    pub action: Option<Action>,
    /// Pressing its × button: an event.
    pub remove_action: Option<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Avatar {
    pub name: DynString,
    pub image: Option<ImageSource>,
    pub size: Size,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kbd {
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub title: Option<DynString>,
    pub text: DynString,
    pub tone: Tone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressVariant {
    Linear,
    Circular,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// 0 to 100; `None` while it can't be known (a moving bar).
    pub value: Option<DynNumber>,
    pub label: Option<DynString>,
    pub variant: ProgressVariant,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spinner {
    pub label: Option<DynString>,
    pub size: Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkeletonShape {
    Text,
    Rect,
    Circle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub shape: SkeletonShape,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub lines: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tooltip {
    pub child: String,
    pub text: DynString,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub text: DynString,
    pub url: DynString,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CodeBlock {
    pub code: DynString,
    pub language: Option<String>,
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Typography" => {
            let text = required_string(cx, o, "text");
            let variant = TypographyVariant::from_name(o.choice(
                cx,
                "variant",
                TypographyVariant::NAMES,
                "body",
            ));
            KitKind::Typography(Typography {
                text: text?,
                variant,
            })
        }
        "Badge" => {
            let text = required_string(cx, o, "text");
            let tone = Tone::read(cx, o, BADGE_TONES, "neutral");
            KitKind::Badge(Badge { text: text?, tone })
        }
        "Chip" => {
            let label = required_string(cx, o, "label");
            let icon = match o.get("icon") {
                Some(v) => {
                    let at = o.at("icon");
                    Some(icon_name(cx, &at, v)?)
                }
                None => None,
            };
            let tone = Tone::read(cx, o, BADGE_TONES, "neutral");
            let act = match o.get("action") {
                Some(v) => Some(action(cx, &o.at("action"), v)?),
                None => None,
            };
            let remove_action = event_action(
                cx,
                o,
                "removeAction",
                false,
                format_args!(
                    "A Chip's \"removeAction\" must be an event ({{\"event\": {{\"name\": ...}}}}); it can't call a function."
                ),
            )?;
            KitKind::Chip(Chip {
                label: label?,
                icon,
                tone,
                action: act,
                remove_action,
            })
        }
        "Avatar" => {
            let name = required_string(cx, o, "name");
            let image = match o.get("image") {
                Some(v) => {
                    let at = o.at("image");
                    Some(match dyn_string(cx, &at, "image", v)? {
                        DynString::Literal(s) => {
                            if let Err(why) = check_local_image_path(&s) {
                                cx.invalid(at, why);
                                return None;
                            }
                            ImageSource::Local(s)
                        }
                        DynString::Path(p) => ImageSource::Path(p),
                        DynString::Call(c) => ImageSource::Call(c),
                    })
                }
                None => None,
            };
            let size = size(cx, o);
            KitKind::Avatar(Avatar {
                name: name?,
                image,
                size,
            })
        }
        "Kbd" => {
            let v = o.require(cx, "keys")?;
            let at = o.at("keys");
            let keys: Option<Vec<String>> = match v {
                Value::Array(items) if !items.is_empty() && items.len() <= MAX_KEYS => items
                    .iter()
                    .map(|k| match k {
                        Value::String(s)
                            if !s.trim().is_empty()
                                && s.chars().count() <= MAX_KEY_CHARS
                                && !s.chars().any(char::is_control) =>
                        {
                            Some(s.clone())
                        }
                        _ => None,
                    })
                    .collect(),
                _ => None,
            };
            let Some(keys) = keys else {
                cx.invalid(
                    at,
                    format!(
                        "\"keys\" must be 1 to {MAX_KEYS} key names, each a short string like \"⌘\" or \"K\"; got {}.",
                        short(v)
                    ),
                );
                return None;
            };
            KitKind::Kbd(Kbd { keys })
        }
        "Alert" => {
            let title = optional_string(cx, o, "title");
            let text = required_string(cx, o, "text");
            let tone = Tone::read(cx, o, ALERT_TONES, "info");
            KitKind::Alert(Alert {
                title,
                text: text?,
                tone,
            })
        }
        "Progress" => {
            let value = match o.get("value") {
                Some(v) => Some(dyn_number(cx, &o.at("value"), "value", v)?),
                None => None,
            };
            if let Some(DynNumber::Literal(n)) = &value
                && !(0.0..=100.0).contains(n)
            {
                cx.invalid(
                    o.at("value"),
                    format!("\"value\" is a percentage from 0 to 100; got {n}."),
                );
                return None;
            }
            let label = optional_string(cx, o, "label");
            let variant = match o.choice(cx, "variant", &["linear", "circular"], "linear") {
                "circular" => ProgressVariant::Circular,
                _ => ProgressVariant::Linear,
            };
            KitKind::Progress(Progress {
                value,
                label,
                variant,
            })
        }
        "Spinner" => {
            let label = optional_string(cx, o, "label");
            let size = size(cx, o);
            KitKind::Spinner(Spinner { label, size })
        }
        "Skeleton" => {
            let shape = match o.choice(cx, "shape", &["text", "rect", "circle"], "text") {
                "rect" => SkeletonShape::Rect,
                "circle" => SkeletonShape::Circle,
                _ => SkeletonShape::Text,
            };
            let width = o.number(cx, "width");
            let height = o.number(cx, "height");
            for (key, v) in [("width", width), ("height", height)] {
                if let Some(n) = v
                    && !(1.0..=MAX_SKELETON_SIZE).contains(&n)
                {
                    cx.invalid(
                        o.at(key),
                        format!("\"{key}\" must be from 1 to {MAX_SKELETON_SIZE} points; got {n}."),
                    );
                    return None;
                }
            }
            let lines = whole(cx, o, "lines", 1, MAX_SKELETON_LINES as u64)?.unwrap_or(3);
            KitKind::Skeleton(Skeleton {
                shape,
                width,
                height,
                lines,
            })
        }
        "Tooltip" => {
            let child = o
                .require(cx, "child")
                .and_then(|v| component_id(cx, &o.at("child"), v));
            let text = required_string(cx, o, "text");
            if let Some(DynString::Literal(t)) = &text
                && !tip_ok(t)
            {
                cx.invalid(
                    o.at("text"),
                    format!(
                        "A Tooltip's \"text\" is one line of at most {MAX_TIP_CHARS} characters, with no line breaks or hidden characters."
                    ),
                );
                return None;
            }
            KitKind::Tooltip(Tooltip {
                child: child?,
                text: text?,
            })
        }
        "Link" => {
            let text = required_string(cx, o, "text");
            let url = required_string(cx, o, "url");
            if let Some(DynString::Literal(u)) = &url
                && !is_web_url(u)
            {
                cx.invalid(
                    o.at("url"),
                    format!(
                        "A Link opens http, https or mailto addresses only; \"{u}\" isn't one."
                    ),
                );
                return None;
            }
            KitKind::Link(Link {
                text: text?,
                url: url?,
            })
        }
        "CodeBlock" => {
            let code = required_string(cx, o, "code");
            if let Some(DynString::Literal(c)) = &code
                && !code_ok(c)
            {
                cx.invalid(
                    o.at("code"),
                    format!(
                        "\"code\" has at most {MAX_CODE_CHARS} characters and no control characters other than tab and line feed, and no bidi or zero-width characters, so what's copied is what's shown."
                    ),
                );
                return None;
            }
            let language = o.string(cx, "language");
            if let Some(l) = &language
                && (l.chars().count() > 32 || l.chars().any(char::is_control))
            {
                cx.invalid(
                    o.at("language"),
                    "\"language\" is a short name like \"rust\" or \"sql\".",
                );
                return None;
            }
            KitKind::CodeBlock(CodeBlock {
                code: code?,
                language,
            })
        }
        _ => return None,
    })
}
