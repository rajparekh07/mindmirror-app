//! The user's own slash commands as the settings file keeps them: a name and the prompt it
//! sends.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::lenient;

/// Longest name of a slash command.
pub const MAX_COMMAND_NAME: usize = 24;
/// Longest prompt of a slash command, in characters.
pub const MAX_COMMAND_PROMPT: usize = 8000;

/// A slash command the user made with `/custom`: typing `/name` in a note sends `prompt` to an
/// agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// What follows the `/`, as [`command_name`] writes names.
    #[serde(default, deserialize_with = "lenient")]
    pub name: String,
    /// What the agent is sent. `{input}` in it stands for the words typed after the command.
    #[serde(default, deserialize_with = "lenient")]
    pub prompt: String,
    /// Fields this version doesn't know, kept as they were.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Command {
    pub fn new(name: impl Into<String>, prompt: impl Into<String>) -> Command {
        Command {
            name: name.into(),
            prompt: prompt.into(),
            extra: Map::new(),
        }
    }
}

/// `typed` as a command's name: lower case, a leading `/` dropped, spaces as `-`. `None` when
/// nothing is left, when it holds anything but letters, digits, `-` and `_`, or when it's over
/// [`MAX_COMMAND_NAME`] characters.
pub fn command_name(typed: &str) -> Option<String> {
    let t = typed.trim();
    let t = t.strip_prefix('/').unwrap_or(t).trim();
    let name = t
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    let ok = !name.is_empty()
        && name.chars().count() <= MAX_COMMAND_NAME
        && name.starts_with(char::is_alphanumeric)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'));
    ok.then_some(name)
}

/// Reads the commands, leaving out entries that aren't objects: one bad entry never makes the
/// whole file, with its agents, unreadable.
pub(super) fn commands<'de, D>(d: D) -> Result<Vec<Command>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let Value::Array(all) = Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(all
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_names_are_one_plain_lower_case_word() {
        for (typed, name) in [
            ("standup", "standup"),
            (" /Weekly Review ", "weekly-review"),
            ("résumé", "résumé"),
            ("v2_notes", "v2_notes"),
        ] {
            assert_eq!(command_name(typed).as_deref(), Some(name), "{typed}");
        }
        for bad in [
            "",
            "/",
            "  ",
            "a/b",
            "hey!",
            "-x",
            "a\u{202e}b",
            &"x".repeat(25),
        ] {
            assert_eq!(command_name(bad), None, "{bad:?}");
        }
    }
}
