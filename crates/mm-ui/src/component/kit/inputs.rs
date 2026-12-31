//! Inputs: Switch, Select, Combobox, RadioGroup, ToggleGroup, Toggle, ButtonGroup, RangeSlider,
//! NumberField and Rating.

use serde_json::Value;

use super::super::{Direction, IconName, direction, optional_string, required_string};
use super::{KitKind, opt_icon, options, req_bool, req_number, whole};
use crate::component::ChoiceOption;
use crate::error::Cx;
use crate::read::{Obj, component_id, short};
use crate::value::{DynBool, DynNumber, DynString, DynStringList, dyn_string_list};

#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    pub label: DynString,
    pub value: DynBool,
    pub description: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Select {
    pub label: Option<DynString>,
    pub options: Vec<ChoiceOption>,
    pub value: DynString,
    pub placeholder: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Combobox {
    pub label: Option<DynString>,
    pub options: Vec<ChoiceOption>,
    pub value: DynStringList,
    pub multiple: bool,
    pub placeholder: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadioGroup {
    pub label: Option<DynString>,
    pub options: Vec<ChoiceOption>,
    pub value: DynString,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToggleGroup {
    pub label: Option<DynString>,
    pub options: Vec<ChoiceOption>,
    pub value: DynStringList,
    pub multiple: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toggle {
    pub label: DynString,
    pub value: DynBool,
    pub icon: Option<IconName>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ButtonGroup {
    pub children: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangeSlider {
    pub label: Option<DynString>,
    pub min: f64,
    pub max: f64,
    pub low: DynNumber,
    pub high: DynNumber,
    pub steps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NumberField {
    pub label: DynString,
    pub value: DynNumber,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rating {
    pub label: Option<DynString>,
    pub value: DynNumber,
    pub max: u32,
    pub read_only: bool,
}

/// Most buttons in a ButtonGroup.
pub const MAX_GROUP_BUTTONS: usize = 12;
/// Most stars a Rating draws.
pub const MAX_STARS: u32 = 10;

/// Reads kit component `name`. `None` when it has problems (already reported) or isn't a kit
/// component.
pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Switch" => {
            let label = required_string(cx, o, "label");
            let value = req_bool(cx, o, "value");
            let description = optional_string(cx, o, "description");
            KitKind::Switch(Switch {
                label: label?,
                value: value?,
                description,
            })
        }
        "Select" => {
            let label = optional_string(cx, o, "label");
            let options = options(cx, o);
            let value = required_string(cx, o, "value");
            let placeholder = optional_string(cx, o, "placeholder");
            KitKind::Select(Select {
                label,
                options: options?,
                value: value?,
                placeholder,
            })
        }
        "Combobox" => {
            let label = optional_string(cx, o, "label");
            let options = options(cx, o);
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string_list(cx, &o.at("value"), "value", v));
            let multiple = o.boolean(cx, "multiple").unwrap_or(false);
            let placeholder = optional_string(cx, o, "placeholder");
            KitKind::Combobox(Combobox {
                label,
                options: options?,
                value: value?,
                multiple,
                placeholder,
            })
        }
        "RadioGroup" => {
            let label = optional_string(cx, o, "label");
            let options = options(cx, o);
            let value = required_string(cx, o, "value");
            let direction = direction(cx, o);
            KitKind::RadioGroup(RadioGroup {
                label,
                options: options?,
                value: value?,
                direction,
            })
        }
        "ToggleGroup" => {
            let label = optional_string(cx, o, "label");
            let options = options(cx, o);
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_string_list(cx, &o.at("value"), "value", v));
            let multiple = o.boolean(cx, "multiple").unwrap_or(false);
            let options = options?;
            if options.len() > MAX_GROUP_BUTTONS {
                cx.invalid(
                    o.at("options"),
                    format!(
                        "A ToggleGroup draws at most {MAX_GROUP_BUTTONS} buttons; use a Select or Combobox for {} options.",
                        options.len()
                    ),
                );
                return None;
            }
            KitKind::ToggleGroup(ToggleGroup {
                label,
                options,
                value: value?,
                multiple,
            })
        }
        "Toggle" => {
            let label = required_string(cx, o, "label");
            let value = req_bool(cx, o, "value");
            let icon = opt_icon(cx, o, "icon")?;
            KitKind::Toggle(Toggle {
                label: label?,
                value: value?,
                icon,
            })
        }
        "ButtonGroup" => {
            let v = o.require(cx, "children")?;
            let at = o.at("children");
            let Value::Array(items) = v else {
                cx.invalid(
                    at,
                    format!(
                        "A ButtonGroup's \"children\" must be an array of Button ids; got {}.",
                        short(v)
                    ),
                );
                return None;
            };
            if items.is_empty() || items.len() > MAX_GROUP_BUTTONS {
                cx.invalid(
                    at,
                    format!(
                        "A ButtonGroup holds 1 to {MAX_GROUP_BUTTONS} buttons; this has {}.",
                        items.len()
                    ),
                );
                return None;
            }
            let before = cx.errors.len();
            let mut children = Vec::new();
            for (i, item) in items.iter().enumerate() {
                if let Some(id) = component_id(cx, &crate::error::ptr(&at, i), item) {
                    children.push(id);
                }
            }
            if cx.errors.len() > before {
                return None;
            }
            KitKind::ButtonGroup(ButtonGroup { children })
        }
        "RangeSlider" => {
            let label = optional_string(cx, o, "label");
            let min = o.number(cx, "min").unwrap_or(0.0);
            let max = o.require(cx, "max").and_then(|_| o.number(cx, "max"));
            let low = req_number(cx, o, "low");
            let high = req_number(cx, o, "high");
            let steps = whole(cx, o, "steps", 1, u32::MAX as u64)?;
            let max = max?;
            if max <= min {
                cx.invalid(
                    o.at("max"),
                    format!("\"max\" ({max}) must be greater than \"min\" ({min})."),
                );
                return None;
            }
            KitKind::RangeSlider(RangeSlider {
                label,
                min,
                max,
                low: low?,
                high: high?,
                steps,
            })
        }
        "NumberField" => {
            let label = required_string(cx, o, "label");
            let value = req_number(cx, o, "value");
            let min = o.number(cx, "min");
            let max = o.number(cx, "max");
            let step = o.number(cx, "step").unwrap_or(1.0);
            if step <= 0.0 {
                cx.invalid(o.at("step"), "\"step\" must be greater than 0.");
                return None;
            }
            if let (Some(lo), Some(hi)) = (min, max)
                && hi < lo
            {
                cx.invalid(
                    o.at("max"),
                    format!("\"max\" ({hi}) can't be less than \"min\" ({lo})."),
                );
                return None;
            }
            KitKind::NumberField(NumberField {
                label: label?,
                value: value?,
                min,
                max,
                step,
            })
        }
        "Rating" => {
            let label = optional_string(cx, o, "label");
            let value = req_number(cx, o, "value");
            let max = whole(cx, o, "max", 1, MAX_STARS as u64)?.unwrap_or(5);
            let read_only = o.boolean(cx, "readOnly").unwrap_or(false);
            KitKind::Rating(Rating {
                label,
                value: value?,
                max,
                read_only,
            })
        }
        _ => return None,
    })
}
