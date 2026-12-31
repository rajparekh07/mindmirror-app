//! Ready-made agents: the ACP agents mindmirror knows how to start without the user typing a
//! command. Settings lists each one that isn't there yet under "Add an agent".
//!
//! Each command is the one its maker documents for ACP:
//!
//! - Claude Code: Anthropic's agent through the `claude-agent-acp` adapter, run with `npx`.
//! - Codex: OpenAI's agent through the `codex-acp` adapter, run with `npx`
//!   (github.com/agentclientprotocol/codex-acp).
//! - Agy: Google's Antigravity CLI, whose `agy acp` runs it as an ACP agent
//!   (antigravity.google/docs/cli/acp). It is installed on its own; there is no npm package.
//! - Grok Build: xAI's `grok` CLI, whose `grok agent stdio` runs it as an ACP agent over stdio
//!   (github.com/xai-org/grok-build, "Agent mode"). Run with `npx` from xAI's npm package, as
//!   the ACP agent registry lists it. Its `--always-approve` flag is left off so mindmirror's
//!   permission cards still ask.
//!
//! The `npx` ones are pinned to one version so an update can't change them under the user;
//! [`crate::Settings::refresh_presets`] moves an untouched older pin to the version here.

use crate::Agent;

/// One ready-made agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    /// Whose it is, in a few words, for the row that adds it.
    pub about: &'static str,
    pub command: &'static str,
    pub args: &'static [&'static str],
    /// What to do when its program isn't found, in a sentence or two for the answer block.
    pub install: &'static str,
    /// What to do when it says it needs you to sign in, for the answer block.
    pub sign_in: &'static str,
}

impl Preset {
    /// The preset as a settings entry.
    pub fn agent(&self) -> Agent {
        Agent::new(self.id, self.name, self.command).args(self.args.iter().copied())
    }
}

/// The npm package that runs Claude Code over ACP. mm-acp's `AgentCommand::claude_code` uses
/// the same one.
pub const CLAUDE_AGENT_ACP_PACKAGE: &str = "@agentclientprotocol/claude-agent-acp@0.119.2";
/// The npm package that runs Codex over ACP.
pub const CODEX_ACP_PACKAGE: &str = "@agentclientprotocol/codex-acp@2.17.0";
/// xAI's npm package for the `grok` CLI.
pub const GROK_PACKAGE: &str = "@xai-official/grok@1.0.116";

pub const CODEX_ID: &str = "codex";
pub const AGY_ID: &str = "agy";
pub const GROK_BUILD_ID: &str = "grok-build";

const NODE: &str = "It runs with npx, so it needs Node.js: install it from nodejs.org or with \
                    Homebrew, then try again.";

/// Every ready-made agent, in the order settings offers them.
pub const PRESETS: &[Preset] = &[
    Preset {
        id: crate::CLAUDE_CODE_ID,
        name: "Claude Code",
        about: "Anthropic's coding agent",
        command: "npx",
        args: &["-y", CLAUDE_AGENT_ACP_PACKAGE],
        install: NODE,
        sign_in: "Run claude in Terminal once, then try again.",
    },
    Preset {
        id: CODEX_ID,
        name: "Codex",
        about: "OpenAI's coding agent",
        command: "npx",
        args: &["-y", CODEX_ACP_PACKAGE],
        install: NODE,
        sign_in: "Sign in below, or put CODEX_API_KEY=your key in its Environment in \
                  Settings (⌘,), then try again.",
    },
    Preset {
        id: AGY_ID,
        name: "Agy",
        about: "Google's Antigravity CLI",
        command: "agy",
        args: &["acp"],
        install: "Agy is Google's Antigravity CLI. Install it from antigravity.google, then \
                  try again.",
        sign_in: "Run agy in Terminal once to sign in with Google, then try again.",
    },
    Preset {
        id: GROK_BUILD_ID,
        name: "Grok Build",
        about: "xAI's coding agent",
        command: "npx",
        args: &["-y", GROK_PACKAGE, "agent", "stdio"],
        install: NODE,
        sign_in: "Run npx @xai-official/grok in Terminal once to sign in with your xAI \
                  account, then try again.",
    },
];

/// The ready-made agent with id `id`.
pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_every_preset_can_start() {
        let mut ids: Vec<_> = PRESETS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len());
        for p in PRESETS {
            let a = p.agent();
            assert_eq!(a.problem(), None, "{}", p.id);
            assert_eq!(crate::slug(p.id), p.id, "ids are slugs");
            assert!(!p.install.is_empty() && !p.sign_in.is_empty());
            assert_eq!(preset(p.id), Some(p));
        }
        assert_eq!(preset("nope"), None);
    }

    #[test]
    fn grok_asks_before_it_acts() {
        for p in PRESETS {
            assert!(
                !p.args
                    .iter()
                    .any(|a| a.contains("approve") || a.contains("yolo")),
                "{} must leave permission requests to mindmirror's cards",
                p.id
            );
        }
        let g = preset(GROK_BUILD_ID).unwrap().agent();
        assert_eq!(
            g.command_line(),
            format!("npx -y {GROK_PACKAGE} agent stdio")
        );
    }
}
