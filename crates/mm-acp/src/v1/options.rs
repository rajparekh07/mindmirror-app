//! Session settings (model, effort, mode) as the agent offers them: the caps
//! on what is kept, and the mode setting made from an agent's older session
//! modes.

use agent_client_protocol::v1::schema as acp;

use crate::types::*;

/// The most session settings kept for one session.
pub const MAX_OPTIONS: usize = 16;
/// The most values kept for one setting.
pub const MAX_VALUES: usize = 200;
/// The longest id or name kept, in characters. A longer id is dropped (it is sent back to the
/// agent, so it can't be cut); a longer name is cut.
pub const MAX_NAME: usize = 128;
/// The longest description kept, in characters; a longer one is cut.
pub const MAX_DESCRIPTION: usize = 512;

/// `text` cut to `max` characters.
pub(super) fn cut(text: String, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => text[..at].to_owned(),
        None => text,
    }
}

fn fits(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= MAX_NAME
}

/// `options` with a mode setting made from the agent's older session modes, when it offers
/// those and no mode among its config options. Capped as [`map_options`] caps a setting.
pub(super) fn with_modes(
    mut options: Vec<SessionOption>,
    modes: Option<acp::SessionModeState>,
) -> Vec<SessionOption> {
    let Some(modes) = modes else { return options };
    // Made even past the caps: without it, an agent in a mode that doesn't ask would go
    // unswitched and unnoticed. A current id too long to keep is cut, which no mode that asks
    // matches.
    let current = cut(modes.current_mode_id.0.to_string(), MAX_NAME + 1);
    if options.iter().any(|o| o.kind == OptionKind::Mode) {
        return options;
    }
    options.push(SessionOption {
        id: LEGACY_MODE.into(),
        name: "Mode".into(),
        description: None,
        kind: OptionKind::Mode,
        current,
        values: modes
            .available_modes
            .into_iter()
            .filter(|m| fits(&m.id.0))
            .take(MAX_VALUES)
            .map(|m| OptionValue {
                id: m.id.0.to_string(),
                name: cut(m.name, MAX_NAME),
                description: m.description.map(|d| cut(d, MAX_DESCRIPTION)),
            })
            .collect(),
    });
    options
}

/// `options` (from a config update), with `before`'s mode setting made from the older modes
/// when `options` has no mode of its own: the agent's config options don't list those.
pub(super) fn keep_legacy_mode(
    mut options: Vec<SessionOption>,
    before: &[SessionOption],
) -> Vec<SessionOption> {
    if !options.iter().any(|o| o.kind == OptionKind::Mode)
        && let Some(mode) = before.iter().find(|o| o.id == LEGACY_MODE)
    {
        options.push(mode.clone());
    }
    options
}

/// The agent's session settings as mindmirror sees them: every `select` option, with its groups
/// flattened. Boolean options are left out (mindmirror doesn't offer the boolean capability, so
/// an agent sends a toggle as a two-value select instead). What an agent sends is capped: at most
/// [`MAX_OPTIONS`] settings of [`MAX_VALUES`] values each, ids and names of [`MAX_NAME`]
/// characters and descriptions of [`MAX_DESCRIPTION`]. A setting whose own id or current value is
/// too long is left out, and so is a value with too long an id.
pub(super) fn map_options(options: Vec<acp::SessionConfigOption>) -> Vec<SessionOption> {
    let options = options
        .into_iter()
        .filter_map(|o| {
            let acp::SessionConfigKind::Select(select) = o.kind else {
                return None;
            };
            let values = match select.options {
                acp::SessionConfigSelectOptions::Ungrouped(list) => list,
                acp::SessionConfigSelectOptions::Grouped(groups) => {
                    groups.into_iter().flat_map(|g| g.options).collect()
                }
                #[allow(unreachable_patterns)]
                _ => Vec::new(),
            };
            let id = o.id.0.to_string();
            let kind = option_kind(o.category.as_ref(), &id);
            let mut current = select.current_value.0.to_string();
            // A mode is kept with a current value too long to keep, cut (it then matches no
            // mode that asks), so an agent can't get past the mode check that way.
            if kind == OptionKind::Mode {
                current = cut(current, MAX_NAME + 1);
            }
            if !fits(&id) || (kind != OptionKind::Mode && current.chars().count() > MAX_NAME) {
                return None;
            }
            Some(SessionOption {
                kind,
                id,
                name: cut(o.name, MAX_NAME),
                description: o.description.map(|d| cut(d, MAX_DESCRIPTION)),
                current,
                values: values
                    .into_iter()
                    .filter(|v| fits(&v.value.0))
                    .take(MAX_VALUES)
                    .map(|v| OptionValue {
                        id: v.value.0.to_string(),
                        name: cut(v.name, MAX_NAME),
                        description: v.description.map(|d| cut(d, MAX_DESCRIPTION)),
                    })
                    .collect(),
            })
        })
        .collect::<Vec<_>>();
    // The first mode setting is kept even past the cap, so a long list can't push it out:
    // it takes the last place. Otherwise the agent's order stands.
    let mut options = options;
    if let Some(m) = options.iter().position(|o| o.kind == OptionKind::Mode)
        && m >= MAX_OPTIONS
    {
        let mode = options.swap_remove(m);
        options.truncate(MAX_OPTIONS - 1);
        options.push(mode);
    }
    options.truncate(MAX_OPTIONS);
    options
}

/// What an option chooses: its category says, and an option without one is known by its id.
fn option_kind(category: Option<&acp::SessionConfigOptionCategory>, id: &str) -> OptionKind {
    match category {
        Some(acp::SessionConfigOptionCategory::Model) => OptionKind::Model,
        Some(acp::SessionConfigOptionCategory::ThoughtLevel) => OptionKind::Effort,
        Some(acp::SessionConfigOptionCategory::Mode) => OptionKind::Mode,
        Some(_) => OptionKind::Other,
        None => match id {
            "model" => OptionKind::Model,
            "mode" => OptionKind::Mode,
            "effort" | "reasoning_effort" | "thought_level" => OptionKind::Effort,
            _ => OptionKind::Other,
        },
    }
}
