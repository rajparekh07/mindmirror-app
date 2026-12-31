//! The logos of the agents people know: the ones mindmirror offers ready-made, and others that
//! speak ACP, told by how they start or by their name. They belong to their owners: see
//! `assets/logos/README.md`.

use std::cell::RefCell;
use std::collections::HashMap;

use mm_settings::Agent;
use mm_settings::presets::{AGY_ID, CODEX_ID, GROK_BUILD_ID};
use rune::{ImageLimits, Pixels, SvgRasterOptions};

/// An agent mindmirror knows the logo of.
struct Known {
    /// What the rest of the app calls the logo. A ready-made agent's is its id.
    key: &'static str,
    file: File,
    /// The programs that start it, without a folder or `.exe`.
    programs: &'static [&'static str],
    /// The packages that `npx` and the like start it from.
    packages: &'static [&'static str],
    /// Its names, in lower case with only letters and digits.
    names: &'static [&'static str],
}

enum File {
    /// A drawing. What it draws in `currentColor` is black on light and white on dark.
    Svg(&'static str),
    Png(&'static [u8]),
}

macro_rules! svg {
    ($name:literal) => {
        File::Svg(include_str!(concat!("../assets/logos/", $name, ".svg")))
    };
}

static KNOWN: [Known; 16] = [
    Known {
        key: mm_settings::CLAUDE_CODE_ID,
        file: svg!("claude"),
        programs: &["claude", "claude-agent-acp", "claude-code-acp"],
        packages: &[
            "@agentclientprotocol/claude-agent-acp",
            "@zed-industries/claude-agent-acp",
            "@zed-industries/claude-code-acp",
        ],
        names: &["claude", "claudecode", "claudeagent"],
    },
    Known {
        key: CODEX_ID,
        file: svg!("openai"),
        programs: &["codex", "codex-acp"],
        packages: &[
            "@agentclientprotocol/codex-acp",
            "@zed-industries/codex-acp",
        ],
        names: &["codex", "codexcli", "openaicodex"],
    },
    Known {
        key: AGY_ID,
        file: File::Png(include_bytes!("../assets/logos/antigravity.png")),
        programs: &["agy"],
        packages: &[],
        names: &["agy", "antigravity", "antigravitycli", "googleantigravity"],
    },
    Known {
        key: GROK_BUILD_ID,
        file: svg!("grok"),
        programs: &["grok"],
        packages: &["@xai-official/grok"],
        names: &["grok", "grokbuild", "grokcli"],
    },
    Known {
        key: "gemini",
        file: svg!("gemini"),
        programs: &["gemini"],
        packages: &["@google/gemini-cli"],
        names: &["gemini", "geminicli", "googlegemini"],
    },
    Known {
        key: "copilot",
        file: svg!("copilot"),
        programs: &["copilot", "copilot-language-server"],
        packages: &["@github/copilot", "@github/copilot-language-server"],
        names: &["copilot", "copilotcli", "githubcopilot", "githubcopilotcli"],
    },
    Known {
        key: "opencode",
        file: svg!("opencode"),
        programs: &["opencode"],
        packages: &["opencode-ai"],
        names: &["opencode"],
    },
    Known {
        key: "goose",
        file: svg!("goose"),
        programs: &["goose"],
        packages: &[],
        names: &["goose"],
    },
    Known {
        key: "cursor",
        file: svg!("cursor"),
        programs: &["cursor-agent"],
        packages: &[],
        names: &["cursor", "cursoragent", "cursorcli"],
    },
    Known {
        key: "qwen",
        file: svg!("qwen"),
        programs: &["qwen"],
        packages: &["@qwen-code/qwen-code"],
        names: &["qwen", "qwencode"],
    },
    Known {
        key: "kimi",
        file: svg!("kimi"),
        programs: &["kimi"],
        packages: &["@moonshot-ai/kimi-code", "kimi-cli"],
        names: &["kimi", "kimicli", "kimicode"],
    },
    Known {
        key: "mistral",
        file: svg!("mistral"),
        programs: &["vibe", "vibe-acp"],
        packages: &["mistral-vibe"],
        names: &["mistral", "mistralvibe"],
    },
    Known {
        key: "cline",
        file: svg!("cline"),
        programs: &["cline"],
        packages: &["cline"],
        names: &["cline", "clinecli"],
    },
    Known {
        key: "junie",
        file: svg!("junie"),
        programs: &["junie"],
        packages: &[],
        names: &["junie", "jetbrainsjunie", "juniecli"],
    },
    Known {
        key: "openhands",
        file: svg!("openhands"),
        programs: &["openhands"],
        packages: &["openhands", "openhands-ai"],
        names: &["openhands", "openhandscli"],
    },
    Known {
        key: "kiro",
        file: svg!("kiro"),
        programs: &["kiro-cli"],
        packages: &[],
        names: &["kiro", "kirocli"],
    },
];

/// Programs that start a package named among their arguments.
const RUNNERS: [&str; 9] = [
    "npx", "npm", "pnpm", "pnpx", "yarn", "bunx", "bun", "uvx", "uv",
];

/// The logo of the ready-made agent `id`, whatever its start command says now. `None` for one
/// the user added.
pub(crate) fn ready_made(id: &str) -> Option<&'static str> {
    [mm_settings::CLAUDE_CODE_ID, CODEX_ID, GROK_BUILD_ID, AGY_ID]
        .into_iter()
        .find(|k| *k == id)
}

/// The logo of agent `a`: its own when it's ready-made, else the one of the agent its start
/// command runs, else of the one it's named after.
pub(crate) fn of(a: &Agent) -> Option<&'static str> {
    ready_made(&a.id)
        .or_else(|| started_by(&a.command, &a.args))
        .or_else(|| named(&a.name))
}

fn started_by(command: &str, args: &[String]) -> Option<&'static str> {
    let program = program(command);
    if RUNNERS.contains(&program.as_str()) {
        let package = without_version(&args[package_at(args)?]);
        return find(|k| k.packages.contains(&package));
    }
    find(|k| k.programs.contains(&program.as_str()))
}

/// Where a runner's arguments name what it runs: the first word that's neither an option nor the
/// runner's own command.
fn package_at(args: &[String]) -> Option<usize> {
    let own = ["dlx", "exec", "x", "run", "tool"];
    args.iter()
        .position(|a| !a.starts_with('-') && !own.contains(&a.as_str()))
}

/// The known agent this starts, when nothing comes after its program or package to make it speak
/// ACP. The ones named `…-acp` do nothing else, so they need nothing.
pub(crate) fn started_bare(command: &str, args: &[String]) -> Option<&'static str> {
    let key = started_by(command, args)?;
    let name = program(command);
    let (last, runs) = match RUNNERS.contains(&name.as_str()) {
        true => {
            let at = package_at(args)?;
            (at + 1 == args.len(), without_version(&args[at]).to_owned())
        }
        false => (args.is_empty(), name),
    };
    (last && !runs.ends_with("-acp")).then_some(key)
}

/// What every known agent is called here.
#[cfg(test)]
pub(crate) fn keys() -> impl Iterator<Item = &'static str> {
    KNOWN.iter().map(|k| k.key)
}

/// The program's own name: `/opt/bin/gemini` and `gemini.exe` are both `gemini`.
pub(crate) fn program(command: &str) -> String {
    let file = command.rsplit(['/', '\\']).next().unwrap_or(command).trim();
    let file = file.to_lowercase();
    let end = [".exe", ".cmd"].iter().find_map(|e| file.strip_suffix(e));
    end.unwrap_or(&file).to_owned()
}

/// `@google/gemini-cli@1.2.3` and `kimi-cli==1.0` without their versions.
fn without_version(package: &str) -> &str {
    let package = package.split("==").next().unwrap_or(package);
    // An @ at the start is part of the name.
    match package.char_indices().skip(1).find(|(_, c)| *c == '@') {
        Some((at, _)) => &package[..at],
        None => package,
    }
}

/// The logo of the agent that goes by `name`.
pub(crate) fn named(name: &str) -> Option<&'static str> {
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    find(|k| k.names.contains(&name.as_str()))
}

fn find(is: impl Fn(&Known) -> bool) -> Option<&'static str> {
    KNOWN.iter().find(|k| is(k)).map(|k| k.key)
}

thread_local! {
    /// Each logo drawn so far, by its side in pixels and for light or for dark.
    static DRAWN: RefCell<HashMap<(&'static str, u32, bool), Option<Pixels>>> =
        RefCell::default();
}

/// Logo `key` as a picture, to show `size` points square on light or on `dark`. It's drawn for a
/// 2x display at that size, since a small logo scaled down from a larger picture looks rough.
pub(crate) fn pixels(key: &str, size: f32, dark: bool) -> Option<Pixels> {
    let side = (size * 2.0).round().max(1.0) as u32;
    let known = KNOWN.iter().find(|k| k.key == key)?;
    DRAWN.with_borrow_mut(|drawn| {
        drawn
            .entry((known.key, side, dark))
            .or_insert_with(|| draw(&known.file, side, dark))
            .clone()
    })
}

fn draw(file: &File, side: u32, dark: bool) -> Option<Pixels> {
    let (w, h, rgba) = match file {
        File::Png(bytes) => {
            rune::raster_rgba_contain(bytes, side, side, ImageLimits::new()).ok()?
        }
        File::Svg(svg) => {
            let ink = if dark { "#fff" } else { "#000" };
            let svg = svg.replace("currentColor", ink);
            rune::svg_rgba_with_options(svg.as_bytes(), &SvgRasterOptions::new(side)).ok()?
        }
    };
    Some(Pixels::from_rgba(w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, line: &str) -> Agent {
        let mut words = line.split(' ').map(str::to_owned);
        let command = words.next().unwrap_or_default();
        Agent::new("mine", name, command).args(words)
    }

    #[test]
    fn every_ready_made_agent_has_its_logo() {
        for p in mm_settings::PRESETS {
            assert_eq!(ready_made(p.id), Some(p.id));
            // Its start command says the same.
            let added = Agent {
                id: "mine".into(),
                name: "Mine".into(),
                ..p.agent()
            };
            assert_eq!(of(&added), Some(p.id));
        }
        assert_eq!(ready_made("my-agent"), None);
    }

    #[test]
    fn every_logo_draws_on_light_and_on_dark() {
        for k in &KNOWN {
            for dark in [false, true] {
                let (w, h) = pixels(k.key, 16.0, dark).expect(k.key).size();
                assert!(w > 0 && h > 0 && w.max(h) == 32, "{}: {w}x{h}", k.key);
            }
        }
        assert!(pixels("my-agent", 16.0, false).is_none());
    }

    #[test]
    fn a_known_agent_is_told_by_how_it_starts() {
        for (line, key) in [
            ("gemini --acp", "gemini"),
            ("/opt/homebrew/bin/gemini --experimental-acp", "gemini"),
            ("npx -y @google/gemini-cli@0.74.1 --acp", "gemini"),
            ("npx @github/copilot --acp", "copilot"),
            ("cursor-agent acp", "cursor"),
            ("C:\\Tools\\OpenCode.exe acp", "opencode"),
            ("uvx kimi-cli==1.2 acp", "kimi"),
            ("pnpm dlx @qwen-code/qwen-code --acp", "qwen"),
            ("vibe-acp", "mistral"),
        ] {
            assert_eq!(of(&agent("Mine", line)), Some(key), "{line}");
        }
        // What it runs says more than what it's called.
        assert_eq!(of(&agent("Codex", "goose acp")), Some("goose"));
    }

    #[test]
    fn else_by_its_name() {
        assert_eq!(of(&agent("Gemini CLI", "start-it --acp")), Some("gemini"));
        assert_eq!(of(&agent("GitHub Copilot", "npx wrapper")), Some("copilot"));
    }

    #[test]
    fn any_other_agent_has_none() {
        for (name, line) in [
            ("Trip Scout", "trip-scout --acp"),
            ("Geminis", "my-gemini"),
            // A known name as an argument isn't what runs.
            ("Mine", "my-agent gemini"),
            ("Mine", "npx my-agent@1 --like @google/gemini-cli"),
            ("", ""),
        ] {
            assert_eq!(of(&agent(name, line)), None, "{name}: {line}");
        }
    }
}
