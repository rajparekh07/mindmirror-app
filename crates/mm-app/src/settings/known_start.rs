//! How the agents people know start as ACP agents. Most are programs for a terminal that speak ACP
//! only when asked to: `cursor-agent` alone never answers, and `cursor-agent acp` does.
//!
//! Each start here is the one in the ACP registry (github.com/agentclientprotocol/registry at
//! `2715036`), except OpenHands', which isn't there and is from its own docs
//! (docs.openhands.dev/openhands/usage/cli/ide/overview). The ready-made agents' are the ones in
//! [`mm_settings::presets`].

use mm_settings::presets::{AGY_ID, CODEX_ID, GROK_BUILD_ID};
use mm_settings::{Agent, CLAUDE_CODE_ID, words};

use super::launch;
use crate::logos;

/// How one starts.
struct Known {
    /// What [`logos`] calls it. A ready-made agent's is its id.
    key: &'static str,
    /// Its name and start command. A ready-made agent has its own, and needs none here.
    start: Option<(&'static str, &'static str)>,
    /// What its program or its package needs after it. `None` when it can't speak ACP itself and
    /// another program does it.
    after: Option<&'static [&'static str]>,
}

const fn ready_made(key: &'static str, after: Option<&'static [&'static str]>) -> Known {
    Known {
        key,
        start: None,
        after,
    }
}

const fn known(
    key: &'static str,
    name: &'static str,
    start: &'static str,
    after: &'static [&'static str],
) -> Known {
    Known {
        key,
        start: Some((name, start)),
        after: Some(after),
    }
}

const KNOWN: [Known; 16] = [
    ready_made(CLAUDE_CODE_ID, None),
    ready_made(CODEX_ID, None),
    ready_made(AGY_ID, Some(&["acp"])),
    ready_made(GROK_BUILD_ID, Some(&["agent", "stdio"])),
    known("gemini", "Gemini CLI", "gemini --acp", &["--acp"]),
    known("copilot", "GitHub Copilot", "copilot --acp", &["--acp"]),
    known("opencode", "OpenCode", "opencode acp", &["acp"]),
    known("goose", "Goose", "goose acp", &["acp"]),
    known("cursor", "Cursor", "cursor-agent acp", &["acp"]),
    known("qwen", "Qwen Code", "qwen --acp", &["--acp"]),
    known("kimi", "Kimi", "kimi acp", &["acp"]),
    Known {
        key: "mistral",
        start: Some(("Mistral Vibe", "vibe-acp")),
        after: None,
    },
    known("cline", "Cline", "cline --acp", &["--acp"]),
    known("junie", "Junie", "junie --acp=true", &["--acp=true"]),
    known("openhands", "OpenHands", "openhands acp", &["acp"]),
    known("kiro", "Kiro", "kiro-cli acp", &["acp"]),
];

/// A known agent and the start command it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Completed {
    /// The agent's name.
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

impl Completed {
    pub fn line(&self) -> String {
        words::join_command(&self.command, &self.args)
    }
}

/// The start command `a` needs, when all it has is a known agent's name, or its program or
/// package with nothing after it. `None` for any other start command: whoever typed more than
/// that knows better.
pub fn completed(a: &Agent) -> Option<Completed> {
    if let Some(key) = logos::started_bare(&a.command, &a.args) {
        let known = KNOWN.iter().find(|k| k.key == key)?;
        if let Some(after) = known.after {
            // The program as it was given: its folder, or its package's version.
            let command = match a.command.contains(['/', '\\']) || !a.args.is_empty() {
                true => a.command.clone(),
                false => logos::program(&a.command),
            };
            let after = after.iter().map(|a| (*a).to_owned());
            return Some(Completed {
                name: start(known)?.name,
                command,
                args: a.args.iter().cloned().chain(after).collect(),
            });
        }
        return start(known).filter(|_| a.args.is_empty());
    }
    let line = a.command_line();
    let key = logos::named(&line).filter(|_| !line.contains(['/', '\\']))?;
    start(KNOWN.iter().find(|k| k.key == key)?)
}

/// The name of the known agent that `a` starts, for one the user gave no name.
pub fn name(a: &Agent) -> Option<String> {
    let key = logos::of(a)?;
    Some(start(KNOWN.iter().find(|k| k.key == key)?)?.name)
}

/// How `known` starts when only its name is given.
fn start(known: &Known) -> Option<Completed> {
    let Some((name, line)) = known.start else {
        let a = match known.key {
            CLAUDE_CODE_ID => launch::preset(),
            id => mm_settings::preset(id)?.agent(),
        };
        return Some(Completed {
            name: a.name,
            command: a.command,
            args: a.args,
        });
    };
    let line = words::split_command(line).ok()?;
    Some(Completed {
        name: name.into(),
        command: line.command,
        args: line.args,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(line: &str) -> Agent {
        let line = words::split_command(line).unwrap();
        Agent::new("mine", "", line.command).args(line.args)
    }

    fn full(line: &str) -> Option<String> {
        completed(&agent(line)).map(|c| c.line())
    }

    /// A known agent's name or bare program becomes the start command it needs, and that one is
    /// left as it is.
    #[test]
    fn a_name_or_a_bare_program_gets_the_rest() {
        for (typed, line) in [
            ("cursor", "cursor-agent acp"),
            ("Cursor", "cursor-agent acp"),
            ("cursor-agent", "cursor-agent acp"),
            ("/opt/bin/cursor-agent", "/opt/bin/cursor-agent acp"),
            ("Gemini CLI", "gemini --acp"),
            ("Goose", "goose acp"),
            ("GitHub Copilot", "copilot --acp"),
            ("copilot-language-server", "copilot-language-server --acp"),
            ("kiro", "kiro-cli acp"),
            ("vibe", "vibe-acp"),
            ("junie", "junie --acp=true"),
            ("agy", "agy acp"),
            ("grok", "grok agent stdio"),
            (
                "npx -y @google/gemini-cli@0.74.1",
                "npx -y @google/gemini-cli@0.74.1 --acp",
            ),
            ("uvx kimi-cli", "uvx kimi-cli acp"),
        ] {
            assert_eq!(full(typed).as_deref(), Some(line), "{typed}");
            assert_eq!(full(line), None, "{line} is whole");
        }
        for (typed, id) in [
            ("claude", CLAUDE_CODE_ID),
            ("codex", CODEX_ID),
            ("Grok Build", GROK_BUILD_ID),
        ] {
            let ready = mm_settings::preset(id).unwrap().agent().command_line();
            assert_eq!(full(typed).as_ref(), Some(&ready), "{typed}");
            assert_eq!(full(&ready), None, "{ready} is whole");
        }
    }

    #[test]
    fn anything_else_is_left_alone() {
        for line in [
            "",
            "my-agent",
            "gemini --experimental-acp",
            "gemini -m quick",
            "codex-acp",
            "npx @zed-industries/claude-code-acp",
            "uvx mistral-vibe",
            "/opt/bin/claude-agent-acp",
            "my-agent gemini",
        ] {
            assert_eq!(full(line), None, "{line}");
        }
    }

    /// Every agent with a logo has a start command, which shows the same logo.
    #[test]
    fn every_known_agent_has_a_start() {
        assert_eq!(logos::keys().count(), KNOWN.len());
        for key in logos::keys() {
            let known = KNOWN.iter().find(|k| k.key == key).expect(key);
            let c = start(known).expect(key);
            let a = Agent::new("mine", "", c.command.clone()).args(c.args.clone());
            assert_eq!(logos::of(&a), Some(key));
            assert_eq!(completed(&a), None, "{key}");
            assert_eq!(name(&a), Some(c.name));
        }
    }
}
