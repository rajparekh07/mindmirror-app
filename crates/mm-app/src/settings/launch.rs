//! From an agent in the settings to something the ask flow can start: its preset, its program
//! found on the `PATH` (the login shell's too, which an app opened from the Finder doesn't get),
//! and the connector that starts it in the notes folder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use mm_settings::{Agent, CLAUDE_CODE_ID, Settings};

use super::wording::shown_name;
use crate::ask::link::Connector;
use crate::ask::{self, Launch};
use crate::desktop::words;

/// The ready-made agent `agent` still is: one of [`mm_settings::PRESETS`] with its id and
/// program. One the user pointed at another program keeps none of the preset's hints.
pub fn preset_of(agent: &Agent) -> Option<&'static mm_settings::Preset> {
    mm_settings::preset(&agent.id).filter(|p| p.command == agent.command)
}

/// Claude Code through the `claude-agent-acp` adapter: the first agent on a new install, and the
/// one "Add Claude Code" puts back.
pub fn preset() -> Agent {
    let c = mm_acp::AgentCommand::claude_code();
    Agent::new(
        CLAUDE_CODE_ID,
        ask::DEFAULT_AGENT,
        c.program.to_string_lossy(),
    )
    .args(c.args)
}

/// What each agent starts as, by id.
pub type Launches = Arc<Mutex<std::collections::HashMap<String, Result<Launch, String>>>>;

pub(super) fn launches(
    settings: &Settings,
    folder: Option<&Path>,
) -> std::collections::HashMap<String, Result<Launch, String>> {
    settings
        .agents
        .iter()
        .map(|a| (a.id.clone(), launch_agent(a, folder)))
        .collect()
}

/// Starts the agent with id `id` for an ask that names it with @.
pub fn named_link(launches: Launches) -> ask::NamedLink {
    Box::new(move |id, out| {
        let launch = launches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
            .unwrap_or_else(|| {
                let settings = words("Settings (⌘,)");
                Err(format!("There is no agent “{id}” in {settings}."))
            });
        ask::launch_link(launch, out)
    })
}

/// What ⌘Return starts: the default agent, run in `folder`. `Err` says why nothing can start, in
/// words for the answer block.
pub fn launch(settings: &Settings, folder: Option<&Path>) -> Result<Launch, String> {
    let agent = settings
        .default_agent()
        .ok_or_else(|| words("No agent is set up. Add one in Settings (⌘,)."))?;
    launch_agent(agent, folder)
}

/// What `agent` starts as, run in `folder`.
pub fn launch_agent(agent: &Agent, folder: Option<&Path>) -> Result<Launch, String> {
    if let Some(why) = agent.problem() {
        return Err(format!("{why} Fix it in {}.", words("Settings (⌘,)")));
    }
    let folder = folder.ok_or("There's no notes folder for the agent to work in.")?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let at_home = |w: &String| mm_settings::from_home(w, home.as_deref());
    let mut command =
        mm_acp::AgentCommand::new(at_home(&agent.command)).args(agent.args.iter().map(at_home));
    for (k, v) in &agent.env {
        command = command.env(k, v);
    }
    // An app opened from the Finder has only the system folders on its PATH; add the usual
    // places npx, node and agent CLIs live, unless the agent sets PATH itself.
    if !agent.env.contains_key("PATH") {
        let path = mm_settings::agent_path(std::env::var_os("PATH").as_deref(), home.as_deref());
        if !path.is_empty() {
            command = command.env("PATH", path.to_string_lossy());
        }
    }
    let hints = preset_of(agent);
    Ok(Launch {
        id: agent.id.clone(),
        name: shown_name(agent.display_name()),
        command,
        own_path: agent.env.contains_key("PATH"),
        folder: folder.to_owned(),
        install: hints.map(|p| words(p.install).into_owned()),
        sign_in: hints.map(|p| words(p.sign_in).into_owned()),
    })
}

/// Marks around the `PATH` a login shell prints, so its startup files' own output is ignored.
const PATH_MARK: &str = "__MINDMIRROR_PATH__";

/// The `PATH` the user's login shell sets up (Homebrew, nvm, asdf...), read once. An app opened
/// from the Finder doesn't get it, so agents installed with those tools wouldn't be found.
pub(super) fn login_shell_path() -> Option<OsString> {
    static PATH: OnceLock<Option<OsString>> = OnceLock::new();
    PATH.get_or_init(|| {
        let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty())?;
        read_login_shell_path(&shell, Duration::from_secs(5)).map(OsString::from)
    })
    .clone()
}

/// Runs `shell -ilc` to print its `PATH`, giving up after `timeout` (a startup file that waits
/// for input, say). Nothing is read from stdin, and nothing it prints except the marked `PATH`
/// is used. The answer is read as soon as the second mark arrives, and never waits for the pipe
/// to close: a background process a startup file leaves running (`some-daemon &`) can hold it
/// open forever. The shell itself is ended afterwards; what it started in the background is
/// left alone, as it would be in a terminal.
pub(super) fn read_login_shell_path(shell: &std::ffi::OsStr, timeout: Duration) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(shell);
    cmd.arg("-ilc")
        .arg(format!("printf '{PATH_MARK}%s{PATH_MARK}' \"$PATH\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    // Reads until both marks are in; the thread ends when the pipe closes, which may be never,
    // so nobody waits for it.
    std::thread::spawn(move || {
        let mut text = String::new();
        let mut buf = [0u8; 4096];
        loop {
            match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if text.matches(PATH_MARK).count() >= 2 {
                        break;
                    }
                }
            }
        }
        let _ = tx.send(text);
    });
    let text = rx.recv_timeout(timeout).ok();
    // Done with it either way.
    let _ = child.kill();
    let _ = child.wait();
    mm_settings::path_between_marks(&text?, PATH_MARK)
}

/// Finds the program `command` runs before starting it: on its `PATH` (mindmirror's own plus
/// the usual tool folders, see [`launch`]), then on the login shell's `PATH` from `login`. The
/// program found is used by its full path, with the `PATH` it was found on. An agent whose
/// settings set `PATH` is looked up on that alone. `Err` says what wasn't found, for the
/// answer block.
#[cfg(test)]
pub fn resolve(
    command: mm_acp::AgentCommand,
    login: impl FnOnce() -> Option<OsString>,
) -> Result<mm_acp::AgentCommand, String> {
    let own_path = command.env.contains_key("PATH");
    resolve_with(command, own_path, login, None)
}

/// Where a command's program is.
pub(super) enum Located {
    /// The command to run, with its program's full path.
    Found(mm_acp::AgentCommand),
    /// It's nowhere mindmirror looks.
    Missing { program: String },
}

/// Finds the program `command` runs on its `PATH`, then on the login shell's from `login`, unless
/// the agent's settings set `PATH` themselves (`own_path`): then only that is searched.
pub(super) fn locate(
    mut command: mm_acp::AgentCommand,
    own_path: bool,
    login: impl FnOnce() -> Option<OsString>,
) -> Located {
    let program = command.program.to_string_lossy().into_owned();
    let path = command
        .env
        .get("PATH")
        .map(OsString::from)
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    if let Some(found) = mm_settings::find_program(&program, &path) {
        command.program = found;
        return Located::Found(command);
    }
    if !own_path
        && !program.contains('/')
        && let Some(login) = login()
    {
        let merged = mm_settings::merge_paths(&[&login, &path]);
        if let Some(found) = mm_settings::find_program(&program, &merged) {
            command.program = found;
            command
                .env
                .insert("PATH".into(), merged.to_string_lossy().into_owned());
            return Located::Found(command);
        }
    }
    Located::Missing { program }
}

/// [`resolve`], saying `install` (a preset's words, such as where to get the program) when the
/// program isn't found.
pub fn resolve_with(
    command: mm_acp::AgentCommand,
    own_path: bool,
    login: impl FnOnce() -> Option<OsString>,
    install: Option<&str>,
) -> Result<mm_acp::AgentCommand, String> {
    let program = match locate(command, own_path, login) {
        Located::Found(command) => return Ok(command),
        Located::Missing { program } => program,
    };
    let node = if matches!(program.as_str(), "npx" | "node" | "npm") {
        words(" The agent needs Node.js: install it (nodejs.org or Homebrew), or")
    } else {
        " Install it, or".into()
    };
    let (node, install) = match install {
        // A preset says what to install; the general advice would say it twice.
        Some(i) if !program.contains('/') => (" Or".into(), format!(" {i}")),
        _ => (node, String::new()),
    };
    let settings = words("Settings (⌘,)");
    Err(if program.contains('/') {
        format!(
            "Couldn't find “{program}”, or it can't be run.{node} fix the command in {settings}."
        )
    } else {
        let looked =
            words("mindmirror looked on your shell's PATH and in Homebrew, nvm and ~/.local/bin.");
        format!(
            "Couldn't find “{program}”. {looked}{install}{node} put its full path in {settings}."
        )
    })
}

/// Connects to the chosen agent: finds its program first (see [`resolve`]), then starts it over
/// stdio in `folder`. Runs on the agent thread, so the login shell never holds up the window.
pub fn agent_connector(
    command: mm_acp::AgentCommand,
    own_path: bool,
    folder: PathBuf,
    install: Option<String>,
) -> Connector {
    Arc::new(move || {
        let (command, folder, install) = (command.clone(), folder.clone(), install.clone());
        Box::pin(async move {
            let command = resolve_with(command, own_path, login_shell_path, install.as_deref())
                .map_err(mm_acp::Error::Spawn)?;
            (crate::ask::link::stdio_connector(command, folder))().await
        })
    })
}
