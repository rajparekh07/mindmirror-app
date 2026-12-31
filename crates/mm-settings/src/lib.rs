//! mm-settings: mindmirror's settings, kept in one JSON file.
//!
//! The settings hold the ACP agents mindmirror can start, which one ⌘Return asks, and the notes
//! folder. What each agent is always allowed to do lives in `permissions.json` beside this file,
//! kept by the permission cards (`mm-app`'s `ask::permissions`), so there is one store for it.
//! The file's format is documented in this crate's `README.md`; [`Settings`] is the same shape in
//! Rust.
//!
//! - [`SettingsFile`] loads the file, keeps what it read, and saves changes atomically. A file it
//!   can't read is never overwritten: it is set aside first. A file from a newer mindmirror is
//!   used but never saved over.
//! - Fields this version doesn't know are kept and written back unchanged, so a newer app, or a
//!   person editing the file by hand, never loses anything to an older one.
//! - [`words`] turns arguments and environment variables into one editable line and back.
//!
//! No UI code and no process code live here; mm-app turns an [`Agent`] into an
//! `mm_acp::AgentCommand`.

mod commands;
mod file;
mod path;
pub mod presets;
pub mod words;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use commands::{Command, MAX_COMMAND_NAME, MAX_COMMAND_PROMPT, command_name};
pub use file::{Problem, SettingsFile, default_path, path_from};
pub use path::{
    agent_path, extra_path_dirs, find_program, from_home, merge_paths, nvm_dirs, path_between_marks,
};
pub use presets::{PRESETS, Preset, preset};

/// The file format version this crate reads and writes.
pub const VERSION: u32 = 1;

/// The environment variable that names the settings file, for tests and headless runs.
pub const SETTINGS_ENV: &str = "MINDMIRROR_SETTINGS";

/// The environment variable that names mindmirror's settings folder (settings.json and
/// permissions.json), shared with the permission cards.
pub const CONFIG_ENV: &str = "MINDMIRROR_CONFIG";

/// The preset agent's id: Claude Code through the `claude-agent-acp` adapter.
pub const CLAUDE_CODE_ID: &str = "claude-code";

/// Everything in the settings file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The format version. Files without one are read as version 1.
    #[serde(default = "version_one")]
    pub version: u32,
    /// The notes folder. `None` means the default, `~/mindmirror`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_folder: Option<PathBuf>,
    /// The id of the agent ⌘Return asks. `None`, or an id that isn't in `agents`, means the first
    /// agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    /// The agents, in the order the settings screen lists them.
    #[serde(default)]
    pub agents: Vec<Agent>,
    /// The user's own slash commands, in the order the / menu lists them.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "commands::commands"
    )]
    pub commands: Vec<Command>,
    /// Look for a newer mindmirror when it opens and once a day. On unless the user turned it off,
    /// which is the only value written.
    #[serde(
        default = "yes",
        skip_serializing_if = "Clone::clone",
        deserialize_with = "yes_or_no"
    )]
    pub look_for_updates: bool,
    /// Fields this version doesn't know, kept as they were.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn version_one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

/// Reads a switch. Anything but `true` is off: whoever wrote it didn't want it on.
fn yes_or_no<'de, D>(d: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(d)? == Value::Bool(true))
}

/// One ACP agent mindmirror can start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// A stable id, used by `default_agent` and kept when the agent is renamed.
    pub id: String,
    /// The name shown on answers and in settings.
    pub name: String,
    /// The emoji an agent the user added shows as. `None`: mindmirror picks. A ready-made agent
    /// shows its logo instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// The program that starts the agent, such as `npx` or `/usr/local/bin/gemini`. A name
    /// without a `/` is looked up on the `PATH` the agent gets (see [`agent_path`]).
    pub command: String,
    /// Arguments after the program, each one word.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Environment variables added for the agent (on top of mindmirror's own).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The model the agent answers with, by the agent's own id for it (one of
    /// [`Offered::models`]). `None`: the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How hard the model thinks (its reasoning effort), by the agent's own id for it.
    /// `None`: the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// How much the agent may do without asking (see [`Access`]). Full access unless the user
    /// chose Supervised, which is the only value written.
    #[serde(
        default,
        skip_serializing_if = "Access::is_full",
        deserialize_with = "access_or_supervised"
    )]
    pub access: Access,
    /// The models and efforts the agent offered the last time it opened a session, so settings
    /// can list them before it runs again. Written by mindmirror, not by hand.
    /// A cache, so one that doesn't read is dropped rather than making the file unreadable.
    #[serde(
        default,
        skip_serializing_if = "Offered::is_empty",
        deserialize_with = "lenient"
    )]
    pub offered: Offered,
    /// Fields this version doesn't know, kept as they were.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// How much an agent may do without asking, as in T3 Code's two runtime modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// The agent runs without permission cards: mindmirror allows what it asks itself.
    /// Requests that reach mindmirror's own settings, rules or folders, version control or the
    /// agents' own configuration still ask.
    #[default]
    Full,
    /// Every request the agent makes waits for the user's answer on a card.
    Supervised,
}

impl Access {
    pub fn is_full(&self) -> bool {
        *self == Access::Full
    }

    /// What the agent window and Settings call it.
    pub fn name(self) -> &'static str {
        match self {
            Access::Full => "Full access",
            Access::Supervised => "Supervised",
        }
    }

    /// Its id in settings.json and the picker's menu.
    pub fn id(self) -> &'static str {
        match self {
            Access::Full => "full",
            Access::Supervised => "supervised",
        }
    }

    /// The access with id `id`.
    pub fn from_id(id: &str) -> Option<Access> {
        [Access::Full, Access::Supervised]
            .into_iter()
            .find(|a| a.id() == id)
    }
}

/// Reads an [`Access`]; a value this version doesn't know (a typo of `supervised`, say) reads as
/// [`Access::Supervised`], the one that asks, never as the one that gives the agent the most.
fn access_or_supervised<'de, D>(d: D) -> Result<Access, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or(Access::Supervised))
}

/// Reads `T`, or its default when the JSON there isn't a `T`.
fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// What an agent said it offers over ACP (its session settings), as last seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Offer>,
    /// The efforts of the model the agent had then: another model may offer others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<Offer>,
}

impl Offered {
    pub fn is_empty(&self) -> bool {
        self.models.is_empty() && self.efforts.is_empty()
    }
}

/// One model or effort an agent offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The agent's id for it, as it is sent back.
    pub id: String,
    /// The agent's name for it.
    pub name: String,
}

impl Offer {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Offer {
        Offer {
            id: id.into(),
            name: name.into(),
        }
    }
}

impl Agent {
    /// A new agent with `command` and nothing else.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        command: impl Into<String>,
    ) -> Agent {
        Agent {
            id: id.into(),
            name: name.into(),
            emoji: None,
            command: command.into(),
            args: Vec::new(),
            env: BTreeMap::new(),
            model: None,
            effort: None,
            access: Access::default(),
            offered: Offered::default(),
            extra: Map::new(),
        }
    }

    pub fn args<I, S>(mut self, args: I) -> Agent
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Why this agent can't be started as it is, in a sentence for the settings screen and the
    /// answer block. `None` when it can.
    pub fn problem(&self) -> Option<String> {
        if self.command.trim().is_empty() {
            return Some(format!("{} has no start command.", self.display_name()));
        }
        if self.command.contains('\0') || self.args.iter().any(|a| a.contains('\0')) {
            return Some(format!(
                "{}'s command holds a NUL character.",
                self.display_name()
            ));
        }
        if let Some(k) = self.env.keys().find(|k| !words::valid_variable(k)) {
            return Some(format!(
                "{}'s environment has a variable named “{k}”, which can't be used.",
                self.display_name()
            ));
        }
        None
    }

    /// The name, or "Untitled agent" when it is blank.
    pub fn display_name(&self) -> &str {
        let n = self.name.trim();
        if n.is_empty() { "Untitled agent" } else { n }
    }

    /// The command line as one line of text, for showing under the agent's name.
    pub fn command_line(&self) -> String {
        words::join_command(&self.command, &self.args)
    }
}

impl Settings {
    /// First-run settings: `preset` (Claude Code, as mm-app builds it) as the only agent and the
    /// default.
    pub fn first_run(preset: Agent) -> Settings {
        Settings {
            version: VERSION,
            notes_folder: None,
            default_agent: Some(preset.id.clone()),
            agents: vec![preset],
            commands: Vec::new(),
            look_for_updates: true,
            extra: Map::new(),
        }
    }

    /// Reads settings from JSON text, then [`Settings::tidy`]s them.
    pub fn from_json(text: &str) -> Result<Settings, serde_json::Error> {
        let mut s: Settings = serde_json::from_str(text)?;
        s.tidy();
        Ok(s)
    }

    /// The settings as the file's JSON, pretty-printed with a newline at the end.
    pub fn to_json(&self) -> String {
        let mut out = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into());
        out.push('\n');
        out
    }

    /// Makes the settings usable without changing anything that was valid: every agent gets a
    /// unique, non-empty id, `default_agent` names an agent that exists (or `None` when there are
    /// none), and a relative `notes_folder` is dropped for the default.
    pub fn tidy(&mut self) {
        // A notes folder written by hand as a relative path, or with `..`, isn't used: it would
        // depend on where mindmirror started.
        if self.notes_folder.as_ref().is_some_and(|f| {
            !f.is_absolute() || f.components().any(|c| c == std::path::Component::ParentDir)
        }) {
            self.notes_folder = None;
        }
        let mut seen = std::collections::HashSet::new();
        for i in 0..self.agents.len() {
            let id = self.agents[i].id.trim().to_owned();
            if id.is_empty() || seen.contains(&id) {
                let base = if id.is_empty() {
                    slug(&self.agents[i].name)
                } else {
                    id
                };
                let fresh = unique_id(&base, |c| {
                    seen.contains(c) || self.agents.iter().any(|a| a.id == c)
                });
                self.agents[i].id = fresh;
            } else if id != self.agents[i].id {
                self.agents[i].id = id;
            }
            seen.insert(self.agents[i].id.clone());
        }
        let valid = self
            .default_agent
            .as_ref()
            .is_some_and(|d| self.agents.iter().any(|a| &a.id == d));
        if !valid {
            self.default_agent = self.agents.first().map(|a| a.id.clone());
        }
    }

    /// The agent ⌘Return asks: the default, else the first. `None` when there are no agents.
    pub fn default_agent(&self) -> Option<&Agent> {
        self.default_agent
            .as_ref()
            .and_then(|d| self.agents.iter().find(|a| &a.id == d))
            .or_else(|| self.agents.first())
    }

    pub fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// The user's command named `name`.
    pub fn command(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.name == name)
    }

    /// Keeps a command, in place of the one at `at` in `commands` when that is given, else at the
    /// end. Refused, changing nothing, when another command has the name.
    pub fn put_command(&mut self, at: Option<usize>, name: &str, prompt: &str) -> bool {
        let taken = |(i, c): (usize, &Command)| c.name == name && Some(i) != at;
        if self.commands.iter().enumerate().any(taken) {
            return false;
        }
        match at.and_then(|i| self.commands.get_mut(i)) {
            Some(c) => {
                c.name = name.to_owned();
                c.prompt = prompt.to_owned();
            }
            None => self.commands.push(Command::new(name, prompt)),
        }
        true
    }

    /// Takes the user's command at `at` in `commands` out. False when there's none.
    pub fn remove_command(&mut self, at: usize) -> bool {
        let there = at < self.commands.len();
        if there {
            self.commands.remove(at);
        }
        there
    }

    pub fn agent_mut(&mut self, id: &str) -> Option<&mut Agent> {
        self.agents.iter_mut().find(|a| a.id == id)
    }

    /// Makes `id` the agent ⌘Return asks. Returns false when there is no such agent.
    pub fn set_default(&mut self, id: &str) -> bool {
        if self.agent(id).is_some() {
            self.default_agent = Some(id.to_owned());
            true
        } else {
            false
        }
    }

    /// Adds an agent named `name` with no command yet, after the others, and returns its id.
    pub fn add_agent(&mut self, name: &str) -> String {
        let id = self.fresh_id(&slug(name));
        self.agents.push(Agent::new(id.clone(), name, ""));
        self.tidy();
        id
    }

    /// Adds `preset` back when no agent has its id. Returns the id either way.
    pub fn add_preset(&mut self, preset: Agent) -> String {
        let id = preset.id.clone();
        if self.agent(&id).is_none() {
            self.agents.push(preset);
            self.tidy();
        }
        id
    }

    /// Removes agent `id`. When it was the default, the first agent left becomes the default.
    /// Returns whether it was there.
    pub fn remove_agent(&mut self, id: &str) -> bool {
        let before = self.agents.len();
        self.agents.retain(|a| a.id != id);
        self.tidy();
        self.agents.len() != before
    }

    /// An id based on `base` that no agent uses yet, nor any ready-made one that could still be
    /// added.
    pub fn fresh_id(&self, base: &str) -> String {
        unique_id(base, |c| {
            preset(c).is_some() || self.agents.iter().any(|a| a.id == c)
        })
    }

    /// Brings a preset agent whose command is an older form of `preset`'s up to date (a newer
    /// pinned adapter version, after an app update). An agent the user changed is left alone:
    /// only one whose program and other arguments are the preset's, and whose pinned package
    /// is a lower version of the same package, is updated; a newer pin typed by hand stays. Returns whether anything changed.
    pub fn refresh_preset(&mut self, preset: &Agent) -> bool {
        let Some((at, pkg)) = preset
            .args
            .iter()
            .enumerate()
            .find_map(|(i, a)| package_and_version(a).map(|(p, _)| (i, p)))
        else {
            return false;
        };
        let Some(a) = self.agent_mut(&preset.id) else {
            return false;
        };
        let older = a.command == preset.command
            && a.args.len() == preset.args.len()
            && a.args
                .iter()
                .zip(&preset.args)
                .enumerate()
                .all(|(i, (mine, theirs))| i == at || mine == theirs)
            && package_and_version(&a.args[at]).is_some_and(|(p, v)| {
                p == pkg && newer(package_and_version(&preset.args[at]).map(|(_, v)| v), v)
            });
        if older && a.args != preset.args {
            a.args = preset.args.clone();
            true
        } else {
            false
        }
    }

    /// [`Settings::refresh_preset`] for every ready-made agent in [`presets::PRESETS`].
    pub fn refresh_presets(&mut self) -> bool {
        let mut changed = false;
        for p in presets::PRESETS {
            changed |= self.refresh_preset(&p.agent());
        }
        changed
    }
}

/// Whether version `ours` is newer than `theirs`, comparing the dotted numbers before any `-`
/// (a release beats a preview of the same numbers). A version that doesn't read as numbers is
/// never older, so a pin the user typed in their own form is left alone.
fn newer(ours: Option<&str>, theirs: &str) -> bool {
    fn parts(v: &str) -> Option<(Vec<u64>, bool)> {
        let (nums, pre) = match v.split_once('-') {
            Some((n, _)) => (n, true),
            None => (v, false),
        };
        let nums = nums
            .split('.')
            .map(|n| n.parse::<u64>().ok())
            .collect::<Option<Vec<u64>>>()?;
        Some((nums, pre))
    }
    let (Some((a, a_pre)), Some((b, b_pre))) = (ours.and_then(parts), parts(theirs)) else {
        return false;
    };
    // Missing parts count as 0, so 2.17 and 2.17.0 are the same.
    let len = a.len().max(b.len());
    let pad = |v: &[u64]| {
        let mut v = v.to_vec();
        v.resize(len, 0);
        v
    };
    match pad(&a).cmp(&pad(&b)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => b_pre && !a_pre,
    }
}

/// `@scope/name@1.2.3` (or `name@1.2.3`) as (`@scope/name`, `1.2.3`).
fn package_and_version(spec: &str) -> Option<(&str, &str)> {
    let at = spec.rfind('@').filter(|&i| i > 0)?;
    let (pkg, version) = (&spec[..at], &spec[at + 1..]);
    (!version.is_empty() && version.starts_with(|c: char| c.is_ascii_digit()))
        .then_some((pkg, version))
}

/// `name` as an id: lower case letters, digits and `-`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "agent".into() } else { out }
}

fn unique_id(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = if base.trim().is_empty() {
        "agent"
    } else {
        base.trim()
    };
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !taken(c))
        .unwrap_or_else(|| base.to_owned())
}

#[cfg(test)]
mod tests;
