//! Starting the agent's link: the agent the settings chose and the notes folder it works in,
//! and the links that stand in when there is no agent to start.

use std::path::{Path, PathBuf};

use super::{AgentLink, AskError, DEFAULT_AGENT, FromAgent, MakeLink, ToAgent, link, permissions};

/// The agent chosen in the agent settings, and the folder it works in.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// The agent's id in settings: what its "always allow" rules are kept under.
    pub id: String,
    /// The agent's name in settings, shown until the agent gives its own.
    pub name: String,
    pub command: mm_acp::AgentCommand,
    /// The agent's settings set `PATH` themselves, so its program is looked up on that alone.
    pub own_path: bool,
    pub folder: std::path::PathBuf,
    /// A ready-made agent's words for when its program isn't found.
    pub install: Option<String>,
    /// A ready-made agent's words for when it needs the user to sign in.
    pub sign_in: Option<String>,
}

/// The agent to start next: a [`Launch`], or why none can start (shown on the answer). The app
/// updates it when settings change and calls [`Asks::restart_agent`].
pub type Chosen = std::sync::Arc<std::sync::Mutex<Result<Launch, String>>>;

/// A [`MakeLink`] that starts whatever `chosen` holds when the link is made.
pub fn chosen_link(chosen: Chosen) -> MakeLink {
    Box::new(move |out| {
        let launch = chosen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        launch_link(launch, out)
    })
}

/// Makes the folder an agent works in, if it isn't there. A notes folder in iCloud Drive that
/// isn't on this Mac (signed out) is never made empty in its place.
pub(crate) fn ready_folder(folder: &Path) -> Result<(), String> {
    if mm_icloud::looks_in_drive(folder) && !folder.is_dir() {
        return Err(format!(
            "The notes folder {} is in iCloud Drive, which isn't on this Mac right now.",
            folder.display()
        ));
    }
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("couldn't make the notes folder {}: {e}", folder.display()))
}

/// Whether this run may start an agent. A headless render (a scene, a snapshot) may not: the
/// agents on a new install are the user's own, signed in, and a picture needs none of them. One
/// given a settings file of its own (`$MINDMIRROR_SETTINGS`) starts the agents in it, but a scene
/// doesn't: that file is the user's own when their shell always names it.
pub fn agents_may_start() -> bool {
    !rune::is_headless() || crate::state::settings_named()
}

/// Starts `launch`, or stands in for it with a link that says why it can't.
pub fn launch_link(launch: Result<Launch, String>, out: link::Outbox) -> Box<dyn AgentLink> {
    let started = launch.and_then(|l| {
        if !agents_may_start() {
            return Err("A headless render starts no agent.".into());
        }
        // Tests talk to stand-ins. One that gets here with a ready-made agent would start the
        // real one of whoever runs the tests.
        #[cfg(test)]
        assert!(
            !mm_settings::PRESETS
                .iter()
                .any(|p| std::path::Path::new(p.command) == l.command.program),
            "a test is starting a real agent: {:?} {:?}",
            l.command.program,
            l.command.args,
        );
        ready_folder(&l.folder)?;
        let connect = crate::settings::agent_connector(l.command, l.own_path, l.folder, l.install);
        let options = link::LinkOptions {
            sign_in_hint: l.sign_in,
            ..link::LinkOptions::default()
        };
        link::AcpLink::start_with(connect, l.name, out.clone(), options).map_err(|e| e.to_string())
    });
    match started {
        Ok(l) => Box::new(l),
        Err(why) => Box::new(DeadLink { out, why }),
    }
}

/// Claude Code over ACP, in the notes folder.
/// The app itself uses [`chosen_link`] with the agent from settings.
pub(super) fn real_link(out: link::Outbox) -> Box<dyn AgentLink> {
    let launch = notes_folder().map(|folder| Launch {
        id: permissions::CLAUDE_CODE.into(),
        name: DEFAULT_AGENT.into(),
        command: mm_acp::AgentCommand::claude_code(),
        own_path: false,
        folder,
        install: None,
        sign_in: mm_settings::preset(mm_settings::CLAUDE_CODE_ID)
            .map(|p| crate::desktop::words(p.sign_in).into_owned()),
    });
    launch_link(launch, out)
}

/// The agent's working folder: the notes folder. mm-store's folder picker replaces this; until
/// then it is `$MINDMIRROR_NOTES`, or `~/mindmirror` as the design says. With neither, asks fail
/// and say why, rather than handing the agent a shared folder such as `/tmp`.
fn notes_folder() -> Result<std::path::PathBuf, String> {
    notes_folder_from(
        std::env::var_os("MINDMIRROR_NOTES"),
        std::env::var_os("HOME"),
    )
}

pub(super) fn notes_folder_from(
    notes: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Result<std::path::PathBuf, String> {
    let dir = notes_folder_path(notes, home).ok_or_else(|| {
        "no notes folder: set MINDMIRROR_NOTES, or HOME for ~/mindmirror".to_owned()
    })?;
    // mm-acp needs the folder to exist.
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("couldn't make the notes folder {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Where the notes folder is, without making it.
pub(super) fn notes_folder_path(
    notes: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    notes
        .filter(|n| !n.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|h| !h.is_empty())
                .map(|h| Path::new(&h).join("mindmirror"))
        })
}

/// A link that goes nowhere: for headless scenes, which show answers without an agent.
pub struct NullLink;

impl AgentLink for NullLink {
    fn send(&mut self, _: ToAgent) {}
}

/// A link that couldn't start its thread: every ask fails with the reason.
pub(super) struct DeadLink {
    pub(super) out: link::Outbox,
    pub(super) why: String,
}

impl AgentLink for DeadLink {
    fn send(&mut self, msg: ToAgent) {
        if let ToAgent::Ask { ask, .. } | ToAgent::SignIn { ask, .. } = msg {
            self.out.send(FromAgent::Failed {
                ask,
                error: AskError::Start(self.why.clone()),
            });
        }
    }
}
