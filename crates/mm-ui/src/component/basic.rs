//! Reads the components of the A2UI basic catalog, and mindmirror's Board, Table and Canvas,
//! from JSON. Anything else is handed to the kit.

use serde_json::Value;

use super::board::{Board, board_columns};
use super::canvas::canvas;
use super::dates::date_bound;
use super::{
    Axis, Button, ButtonVariant, CheckBox, ChoiceOption, ChoicePicker, ChoiceStyle, ChoiceVariant,
    DateTimeInput, Flex, IconName, Image, ImageFit, ImageSource, ImageVariant, Justify, Kind,
    ListView, Slider, Text, TextField, TextFieldVariant, TextVariant, align, available,
    check_local_image_path, child, children, direction, event_action, kit, optional_string,
    required_string,
};
use crate::catalog;
use crate::error::{Cx, ErrorCode, ptr, type_name};
use crate::read::{Obj, short};
use crate::value::{
    DynString, action, data_binding, dyn_bool, dyn_number, dyn_string, dyn_string_list,
};

pub(super) fn kind(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<Kind> {
    Some(match name {
        "Text" => {
            let text = required_string(cx, o, "text");
            let variant = match o.choice(cx, "variant", &["caption", "body"], "body") {
                "caption" => TextVariant::Caption,
                _ => TextVariant::Body,
            };
            Kind::Text(Text {
                text: text?,
                variant,
            })
        }
        "Row" | "Column" => {
            let children = children(cx, o);
            let justify = match o.choice(
                cx,
                "justify",
                &[
                    "start",
                    "center",
                    "end",
                    "spaceBetween",
                    "spaceAround",
                    "spaceEvenly",
                    "stretch",
                ],
                "start",
            ) {
                "center" => Justify::Center,
                "end" => Justify::End,
                "spaceBetween" => Justify::SpaceBetween,
                "spaceAround" => Justify::SpaceAround,
                "spaceEvenly" => Justify::SpaceEvenly,
                "stretch" => Justify::Stretch,
                _ => Justify::Start,
            };
            let align = align(cx, o);
            let flex = Flex {
                children: children?,
                justify,
                align,
            };
            if name == "Row" {
                Kind::Row(flex)
            } else {
                Kind::Column(flex)
            }
        }
        "Card" => Kind::Card {
            child: child(cx, o, "child")?,
        },
        "Divider" => Kind::Divider {
            axis: match o.choice(cx, "axis", &["horizontal", "vertical"], "horizontal") {
                "vertical" => Axis::Vertical,
                _ => Axis::Horizontal,
            },
        },
        "Icon" => {
            let v = o.require(cx, "name")?;
            let at = o.at("name");
            Kind::Icon(icon_name(cx, &at, v)?)
        }
        "Button" => {
            let child = child(cx, o, "child");
            let variant = match o.choice(
                cx,
                "variant",
                &["default", "primary", "borderless"],
                "default",
            ) {
                "primary" => ButtonVariant::Primary,
                "borderless" => ButtonVariant::Borderless,
                _ => ButtonVariant::Default,
            };
            let action = o
                .require(cx, "action")
                .and_then(|a| action(cx, &o.at("action"), a));
            Kind::Button(Button {
                child: child?,
                variant,
                action: action?,
            })
        }
        "CheckBox" => {
            let label = required_string(cx, o, "label");
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_bool(cx, &o.at("value"), "value", v));
            Kind::CheckBox(CheckBox {
                label: label?,
                value: value?,
            })
        }
        "ChoicePicker" => {
            let label = optional_string(cx, o, "label");
            let variant = match o.choice(
                cx,
                "variant",
                &["multipleSelection", "mutuallyExclusive"],
                "mutuallyExclusive",
            ) {
                "multipleSelection" => ChoiceVariant::MultipleSelection,
                _ => ChoiceVariant::MutuallyExclusive,
            };
            let options = o
                .require(cx, "options")
                .and_then(|v| choice_options(cx, &o.at("options"), v));
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string_list(cx, &o.at("value"), "value", v));
            let display_style =
                match o.choice(cx, "displayStyle", &["checkbox", "chips"], "checkbox") {
                    "chips" => ChoiceStyle::Chips,
                    _ => ChoiceStyle::Checkbox,
                };
            let filterable = o.boolean(cx, "filterable").unwrap_or(false);
            Kind::ChoicePicker(ChoicePicker {
                label,
                variant,
                options: options?,
                value: value?,
                display_style,
                filterable,
            })
        }
        "TextField" => {
            let label = required_string(cx, o, "label");
            let value = required_string(cx, o, "value");
            let placeholder = optional_string(cx, o, "placeholder");
            // No masked fields: a card that asks for a password or a code is how phishing
            // works, so an agent's card never draws one.
            if o.get("variant").and_then(Value::as_str) == Some("obscured") {
                cx.invalid(
                    o.at("variant"),
                    "mindmirror doesn't draw masked fields (\"obscured\"): never ask for a password, a code or another secret in a card.",
                );
                return None;
            }
            let variant = match o.choice(
                cx,
                "variant",
                &["longText", "number", "shortText"],
                "shortText",
            ) {
                "longText" => TextFieldVariant::LongText,
                "number" => TextFieldVariant::Number,
                _ => TextFieldVariant::ShortText,
            };
            Kind::TextField(TextField {
                label: label?,
                value: value?,
                placeholder,
                variant,
            })
        }
        "Slider" => {
            let label = optional_string(cx, o, "label");
            let min = o.number(cx, "min").unwrap_or(0.0);
            let max = o.require(cx, "max").and_then(|_| o.number(cx, "max"));
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_number(cx, &o.at("value"), "value", v));
            let steps = match o.get("steps") {
                None => None,
                Some(v) => match v.as_u64() {
                    Some(n) if n >= 1 && n <= u32::MAX as u64 => Some(n as u32),
                    _ => {
                        cx.invalid(
                            o.at("steps"),
                            "\"steps\" must be a whole number, 1 or more.",
                        );
                        None
                    }
                },
            };
            let max = max?;
            if max <= min {
                cx.invalid(
                    o.at("max"),
                    format!("\"max\" ({max}) must be greater than \"min\" ({min})."),
                );
                return None;
            }
            Kind::Slider(Slider {
                label,
                min,
                max,
                value: value?,
                steps,
            })
        }
        "DateTimeInput" => {
            let value = required_string(cx, o, "value");
            let enable_date = o.boolean(cx, "enableDate").unwrap_or(false);
            let enable_time = o.boolean(cx, "enableTime").unwrap_or(false);
            let min = date_bound(cx, o, "min");
            let max = date_bound(cx, o, "max");
            let label = optional_string(cx, o, "label");
            Kind::DateTimeInput(DateTimeInput {
                value: value?,
                enable_date,
                enable_time,
                min,
                max,
                label,
            })
        }
        "List" => {
            let children = children(cx, o);
            let direction = direction(cx, o);
            let align = align(cx, o);
            Kind::List(ListView {
                children: children?,
                direction,
                align,
            })
        }
        "Image" => {
            let url = o.require(cx, "url");
            let url_at = o.at("url");
            let fit = match o.choice(
                cx,
                "fit",
                &["contain", "cover", "fill", "none", "scaleDown"],
                "fill",
            ) {
                "contain" => ImageFit::Contain,
                "cover" => ImageFit::Cover,
                "none" => ImageFit::None,
                "scaleDown" => ImageFit::ScaleDown,
                _ => ImageFit::Fill,
            };
            let variant = match o.choice(
                cx,
                "variant",
                &[
                    "icon",
                    "avatar",
                    "smallFeature",
                    "mediumFeature",
                    "largeFeature",
                    "header",
                ],
                "mediumFeature",
            ) {
                "icon" => ImageVariant::Icon,
                "avatar" => ImageVariant::Avatar,
                "smallFeature" => ImageVariant::SmallFeature,
                "largeFeature" => ImageVariant::LargeFeature,
                "header" => ImageVariant::Header,
                _ => ImageVariant::MediumFeature,
            };
            let source = match dyn_string(cx, &url_at, "url", url?)? {
                DynString::Literal(s) => {
                    if let Err(why) = check_local_image_path(&s) {
                        cx.invalid(url_at, why);
                        return None;
                    }
                    ImageSource::Local(s)
                }
                DynString::Path(p) => ImageSource::Path(p),
                DynString::Call(c) => ImageSource::Call(c),
            };
            Kind::Image(Image {
                source,
                fit,
                variant,
            })
        }
        "Board" => {
            let columns = match o.get("columns") {
                Some(v) => Some(board_columns(cx, &o.at("columns"), v)?),
                None => None,
            };
            let action = event_action(
                cx,
                o,
                "action",
                false,
                format_args!(
                    "A Board's action must be an event ({{\"event\": {{\"name\": ...}}}}); it can't call a function."
                ),
            )?;
            Kind::Board(Board { columns, action })
        }
        "Table" => Kind::Table(crate::table::table(cx, o)?),
        "Canvas" => canvas(cx, o)?,
        other if kit::spec(other).is_some() => Kind::Kit(kit::parse(cx, o, other)?),
        other => {
            cx.push(
                ErrorCode::Catalog,
                o.at("component"),
                format!("Unknown component \"{other}\". Use {}.", available()),
            );
            return None;
        }
    })
}

pub(super) fn icon_name(cx: &mut Cx, path: &str, v: &Value) -> Option<IconName> {
    match v {
        Value::String(s) if catalog::ICON_NAMES.contains(&s.as_str()) => {
            Some(IconName::Named(s.clone()))
        }
        Value::String(s) => {
            cx.invalid(
                path,
                format!(
                    "\"{s}\" is not an icon name. Use one of: {}; or {{\"svgPath\": \"M...\"}}.",
                    catalog::ICON_NAMES.join(", ")
                ),
            );
            None
        }
        Value::Object(map) if map.contains_key("@path") => {
            data_binding(cx, path, v).map(IconName::Path)
        }
        Value::Object(_) => {
            let mut o = Obj::new(cx, path, v, "An icon")?;
            let svg = o.require(cx, "svgPath");
            let at = o.at("svgPath");
            o.finish(cx);
            dyn_string(cx, &at, "svgPath", svg?).map(IconName::SvgPath)
        }
        other => {
            cx.invalid(
                path,
                format!(
                    "An icon \"name\" must be an icon name, {{\"svgPath\": ...}} or a binding; got {}.",
                    short(other)
                ),
            );
            None
        }
    }
}

pub(super) fn choice_options(cx: &mut Cx, path: &str, v: &Value) -> Option<Vec<ChoiceOption>> {
    let Value::Array(items) = v else {
        cx.invalid(
            path,
            format!("\"options\" must be an array, not {}.", type_name(v)),
        );
        return None;
    };
    let mut out: Vec<ChoiceOption> = Vec::new();
    let before = cx.errors.len();
    for (i, item) in items.iter().enumerate() {
        let at = ptr(path, i);
        let Some(mut o) = Obj::new(cx, &at, item, "An option") else {
            continue;
        };
        let label = required_string(cx, &mut o, "label");
        let value = o.require(cx, "value");
        let value_at = o.at("value");
        o.finish(cx);
        let value = match value {
            Some(Value::String(s)) => Some(s.clone()),
            Some(other) => {
                cx.invalid(
                    value_at,
                    format!(
                        "An option's \"value\" must be a string, not {}.",
                        type_name(other)
                    ),
                );
                None
            }
            None => None,
        };
        if let (Some(label), Some(value)) = (label, value) {
            if out.iter().any(|x| x.value == value) {
                cx.invalid(at, format!("Two options have the value \"{value}\"."));
                continue;
            }
            out.push(ChoiceOption { label, value });
        }
    }
    (cx.errors.len() == before).then_some(out)
}
