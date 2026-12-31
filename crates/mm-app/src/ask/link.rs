//! The bridge between the UI thread and the agent.
//!
//! The UI thread never waits on the agent. It sends [`ToAgent`] messages through an
//! [`AgentLink`] and gets [`FromAgent`] messages back on a channel; the app's `poll` drains that
//! channel each frame (the link wakes the event loop when a message arrives).
//!
//! [`AcpLink`] is the real link: one thread with a small Tokio runtime that owns the mm-acp
//! connection. It starts the agent on the first ask, opens one ACP session per answer thread (an
//! ask and its follow-ups), streams the answer text back, and restarts the agent on the next ask
//! after a crash. Tests swap in their own link.
//!
//! Reopening a conversation: [`ToAgent::Resume`] names an earlier session for a thread. When
//! the agent can load sessions, the thread's first turn goes to that session (`session/load`);
//! the history the agent replays while loading is dropped, since the note shows it already.
//! When it can't, or the session is gone, a new session starts and the turn carries the
//! fallback text (a summary of the earlier asks) instead. [`FromAgent::Session`] reports which
//! session each thread's first turn went to, for the note's history.
//!
//! Permission requests: the link holds each one the agent sends during an ask and passes the app
//! a [`PermissionAsk`] to show as a card. [`ToAgent::Permit`] answers it. A request nobody answers
//! within [`LinkOptions::permission_timeout`] is denied, and so is one still open when its turn
//! ends or is stopped, or one that arrives for a turn the user already stopped.
//!
//! Signing in: when the agent answers that it needs the user to sign in, the ask fails with
//! [`AskError::SignIn`], which lists the sign-in methods the agent can run itself (such as Codex's
//! "Log in with ChatGPT", which opens the browser). [`ToAgent::SignIn`] runs one through ACP's
//! `authenticate`; [`FromAgent::SignedIn`] says it worked, and the app asks again.
//!
//! Model and effort: [`ToAgent::Pick`] says which model and reasoning effort the user chose for
//! this agent. Before each turn the link sets them on the turn's session through ACP's session
//! settings (`session/set_config_option`), model first since a model has efforts of its own,
//! and only where the agent offers that value; a value it doesn't offer is left as the agent
//! has it. [`FromAgent::Options`] reports a session's settings when it opens, after the link
//! sets them, and when the agent changes them itself.
//!
//! Access: the [`Pick`] also says how much the agent may do without asking ([`Access`]); the app
//! answers the agent's requests by it. Before each turn the link moves an agent out of a mode
//! setting (ACP category `mode`) that doesn't ask, so every request reaches the app: see
//! [`mode_for`].

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use mm_acp::{
    AcpConnection, AgentCommand, AgentConnection, ClientOptions, Event, Events, NewSession,
    OptionKind, PermissionDecision, PermissionKind, PermissionRequest, PromptBlock, SessionId,
    SessionOption, StopReason, ToolCallPatch, Update,
};

use super::grants::{describe, merge_patch};

/// An answer's id. It is also the id of the answer's anchor pill in the note (`answer:<n>`).
pub type AskId = String;
/// An ask and its follow-ups share one thread, which is one agent session.
pub type ThreadId = u64;
/// An open permission request, unique for the link's lifetime.
pub type PermissionId = u64;

/// What the agent asks to do, as its card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionAsk {
    pub id: PermissionId,
    /// The tool call's title, such as “Write packing.md”.
    pub title: String,
    /// ACP's tool kind: read, edit, delete, move, search, execute, think, fetch, switch_mode or
    /// other. `None` when the agent didn't say.
    pub kind: Option<String>,
    /// The files it touches.
    pub paths: Vec<PathBuf>,
    /// The command it runs or the address it fetches, when it says.
    pub command: Option<String>,
    /// The agent offered a way to allow it (some requests can only be refused).
    pub can_allow: bool,
    /// The tool call's whole input as the agent sent it, as JSON with its keys in order: what
    /// tells two requests with the same title apart (an MCP tool's arguments, say). `None` when
    /// it sent none.
    pub input: Option<String>,
    /// The agent offered to allow it just this once. Without that, allowing it may grant the
    /// agent's own allow-always, so mindmirror never allows it again by itself.
    pub once: bool,
    /// The input asks for more access itself ([`super::grants::grant_summary`]): once granted, what the agent
    /// does inside it never asks, so it always gets a card. Worked out once, when described.
    pub grants: bool,
}

/// Why an open request closed without the user's answer. It was denied each time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionEnd {
    /// Nobody answered within [`LinkOptions::permission_timeout`].
    TimedOut,
    /// The turn ended (or the agent stopped) while the card was open.
    TurnEnded,
    /// The user stopped the answer.
    Stopped,
}

/// How long a permission card waits by default before it is denied.
pub const PERMISSION_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Settings for [`AcpLink`].
#[derive(Debug, Clone)]
pub struct LinkOptions {
    pub permission_timeout: Duration,
    /// What to tell the user when the agent says they need to sign in (from its preset), such
    /// as "Run claude in Terminal once, then try again." `None`: a general sentence.
    pub sign_in_hint: Option<String>,
    /// How long a sign-in may take (the user may be in the browser) before it fails.
    pub sign_in_timeout: Duration,
}

/// How long a sign-in may take by default.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

impl Default for LinkOptions {
    fn default() -> Self {
        LinkOptions {
            permission_timeout: PERMISSION_TIMEOUT,
            sign_in_hint: None,
            sign_in_timeout: SIGN_IN_TIMEOUT,
        }
    }
}

/// The most sign-in buttons an answer shows.
pub const MAX_SIGN_IN_METHODS: usize = 3;

/// Why the agent wants the user to sign in, and how they can.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignIn {
    /// The agent's own words.
    pub why: String,
    /// What to do, from the agent's preset ([`LinkOptions::sign_in_hint`]).
    pub hint: Option<String>,
    /// Sign-in methods the agent runs itself, at most [`MAX_SIGN_IN_METHODS`].
    pub methods: Vec<SignInOption>,
}

/// A way to sign in that the agent runs itself, shown as a button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInOption {
    /// The method's id, for [`ToAgent::SignIn`].
    pub id: String,
    /// The agent's name for it.
    pub name: String,
}

/// The model and effort the user chose for an agent, by the agent's own ids for them. `None`
/// leaves the agent's own choice. `access` says how much it may do without asking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
}

pub use mm_settings::Access;

/// Agent modes in which the agent decides for itself, without asking mindmirror first, as the
/// adapters name them: Claude Code's `bypassPermissions`, `acceptEdits` (edits without asking)
/// and `auto` ("Claude handles permission decisions", its built-in default); Codex's
/// `agent-full-access`, `agent` ("Auto review", its default) and `workspace-write` (edits the
/// workspace without asking); older Codex adapters' `full-access`; Gemini CLI's `yolo` and
/// `autoEdit`. A turn never runs in one of these.
pub const NO_ASKING_MODES: [&str; 11] = [
    "bypassPermissions",
    "acceptEdits",
    "auto",
    "agent-full-access",
    "agent",
    "workspace-write",
    "full-access",
    "full_access",
    "yolo",
    "autoEdit",
    "auto_edit",
];

/// The modes that ask before every change, best first: Claude Code's and Gemini CLI's
/// `default` ("Always ask before making changes"), Codex's `read-only` ("Requires approval to
/// edit files and access the internet"). Known by id only: what an agent calls a mode doesn't
/// count.
const ASKING_MODES: [&str; 2] = ["default", "read-only"];

/// Modes that do no more than look, left as the user put them: `plan`.
const LOOKING_MODES: [&str; 1] = ["plan"];

/// `mode` asks first, or only looks.
fn mode_asks(mode: &str) -> bool {
    ASKING_MODES.contains(&mode) || LOOKING_MODES.contains(&mode)
}

/// The agent mode (one of `option`'s values) to switch to, or `None` to leave it as it is.
///
/// mindmirror keeps the agent in a mode that asks, whatever the access: the agent's requests
/// then reach mindmirror, which answers them itself under Full access and still sees each one,
/// so it can keep asking the user about its own settings, rules and folders. An agent in a mode
/// that doesn't ask never sends those requests. Any mode that isn't one that asks
/// ([`ASKING_MODES`]) or only looks (`plan`) is switched, when the agent offers one that asks:
/// an unknown mode counts as one that doesn't ask. Since the mode is the same for both
/// accesses, switching access takes effect at once, in mindmirror, even in the middle of a turn.
pub fn mode_for(option: &SessionOption) -> Option<&str> {
    if mode_asks(&option.current) {
        return None;
    }
    ASKING_MODES.into_iter().find(|w| option.offers(w))
}

/// The agent offers a mode setting but none that mindmirror knows asks first
/// ([`ASKING_MODES`]): mindmirror can't move it to one, so it can't tell whether the agent's
/// requests reach it.
pub fn cannot_guard(options: &[SessionOption]) -> bool {
    mm_acp::option_of(options, OptionKind::Mode)
        .is_some_and(|o| !ASKING_MODES.iter().any(|m| o.offers(m)))
}

/// The agent's mode, when the turn doesn't run in it: one known not to ask
/// ([`NO_ASKING_MODES`]), or any other that doesn't ask while the agent offers one that does
/// (the switch was refused).
pub(crate) fn unasking_mode(options: &[SessionOption]) -> Option<String> {
    mm_acp::option_of(options, OptionKind::Mode)
        .filter(|o| {
            NO_ASKING_MODES.contains(&o.current.as_str())
                || (!mode_asks(&o.current) && ASKING_MODES.iter().any(|m| o.offers(m)))
        })
        .map(|o| {
            o.values
                .iter()
                .find(|v| v.id == o.current)
                .map_or_else(|| o.current.clone(), |v| v.name.clone())
        })
}

impl Pick {
    /// The chosen value for settings of `kind`, if any.
    pub fn of(&self, kind: OptionKind) -> Option<&str> {
        match kind {
            OptionKind::Model => self.model.as_deref(),
            OptionKind::Effort => self.effort.as_deref(),
            // mindmirror keeps the agent in a mode that asks (see [`mode_for`]).
            OptionKind::Mode | OptionKind::Other => None,
        }
    }
}

/// From the app to the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum ToAgent {
    /// Send `prompt` as one turn in `thread`'s session (opened on first use).
    Ask {
        ask: AskId,
        thread: ThreadId,
        prompt: Vec<PromptBlock>,
    },
    /// Stop `ask`'s turn. An ask that hasn't reached the agent yet is dropped. Its open
    /// permission requests are denied.
    Cancel { ask: AskId },
    /// Sign in with the agent's method `method` (one of [`SignIn::methods`] from `ask`'s
    /// failure). [`FromAgent::SignedIn`] or [`FromAgent::Failed`] answers it, for `ask`. A sign-in
    /// nobody finishes within [`LinkOptions::sign_in_timeout`] fails.
    SignIn { ask: AskId, method: String },
    /// Stop `ask`'s running sign-in (the user gave up on the browser). Nothing answers it.
    CancelSignIn { ask: AskId },
    /// The user's answer to a permission card. Allowing picks the agent's allow-once option
    /// (allow-always only when that is all it offers): mindmirror keeps "always" itself.
    Permit { id: PermissionId, allow: bool },
    /// How to open `thread`'s session: the MCP servers (mindmirror's own, for agent UI) and the
    /// `_meta` to send in `session/new`. Sent before the thread's first ask; used again if the
    /// agent restarts and the thread needs a new session.
    Setup {
        thread: ThreadId,
        session: NewSession,
    },
    /// Open `thread`'s session by loading the earlier `session` where the agent can. Where it
    /// can't, the thread's first turn starts with `fallback`. Sent before the thread's first ask.
    Resume {
        thread: ThreadId,
        session: String,
        fallback: Vec<PromptBlock>,
    },
    /// The model and effort every turn from now on runs with, new sessions and follow-ups
    /// alike. Turns already running keep theirs.
    Pick(Pick),
    /// Start the agent if it isn't running and open `thread`'s session now, ahead of its first
    /// ask, with the [`Pick`] set on it, so that ask doesn't wait for either. Nothing answers it:
    /// a warm-up that fails is logged, and the thread's first ask starts over as if there had
    /// been none.
    Warm { thread: ThreadId },
    /// `thread`'s session was opened ahead and nobody will ask in it: close it (`session/close`,
    /// where the agent can), so the agent frees what it holds for it. A thread that has had a
    /// turn is left alone.
    Release { thread: ThreadId },
}

/// Why an ask failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskError {
    /// The agent didn't start (not installed, no network for `npx`, too slow).
    Start(String),
    /// The agent wants the user to sign in first.
    SignIn(SignIn),
    /// The agent process ended during the turn.
    Crashed(Option<String>),
    /// The agent answered the turn with an error.
    Agent(String),
}

/// From the agent to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum FromAgent {
    /// The agent started and named itself.
    Agent {
        name: String,
    },
    /// A chunk of `ask`'s answer.
    Text {
        ask: AskId,
        chunk: String,
    },
    /// What the agent is doing right now (a tool call's title), shown until text arrives.
    Activity {
        ask: AskId,
        title: String,
    },
    /// The agent asks to do something that needs the user's answer: show a card.
    Permission {
        ask: AskId,
        request: PermissionAsk,
    },
    /// A card closed without the user's answer, and the request was denied.
    PermissionClosed {
        ask: AskId,
        id: PermissionId,
        why: PermissionEnd,
    },
    /// A permission request was refused without a card: the user had stopped this answer
    /// (`stopped`), or the agent offered no way to allow it.
    Denied {
        ask: AskId,
        tool: String,
        stopped: bool,
    },
    /// The thread's earlier session was lost (the agent restarted), so this ask starts a new one.
    NewSession {
        ask: AskId,
    },
    /// `ask` opened its thread's session: `session` is its id, and `resumed` says it was an
    /// earlier session loaded again ([`ToAgent::Resume`]).
    Session {
        ask: AskId,
        session: String,
        resumed: bool,
    },
    /// The turn ended.
    Done {
        ask: AskId,
        stop: StopReason,
    },
    Failed {
        ask: AskId,
        error: AskError,
    },
    /// The sign-in that [`ToAgent::SignIn`] asked for worked; `ask` can be asked again.
    SignedIn {
        ask: AskId,
    },
    /// `thread`'s session settings (its model, its effort, …) as they now stand: when the
    /// session opens, after the link sets the [`Pick`], and when the agent changes them.
    Options {
        thread: ThreadId,
        options: Vec<SessionOption>,
    },
}

impl FromAgent {
    /// The answer this message is about, if it is about one.
    pub fn ask(&self) -> Option<&AskId> {
        match self {
            FromAgent::Text { ask, .. }
            | FromAgent::Activity { ask, .. }
            | FromAgent::Permission { ask, .. }
            | FromAgent::PermissionClosed { ask, .. }
            | FromAgent::Denied { ask, .. }
            | FromAgent::NewSession { ask }
            | FromAgent::Session { ask, .. }
            | FromAgent::Done { ask, .. }
            | FromAgent::Failed { ask, .. }
            | FromAgent::SignedIn { ask } => Some(ask),
            _ => None,
        }
    }
}

/// The app's end of the bridge.
pub trait AgentLink {
    fn send(&mut self, msg: ToAgent);
}

/// Where the bridge puts [`FromAgent`] messages: a channel, plus a wake for the event loop.
#[derive(Clone)]
pub struct Outbox {
    tx: mpsc::Sender<FromAgent>,
    wake: Option<rune::Waker>,
}

impl Outbox {
    pub fn new(tx: mpsc::Sender<FromAgent>, wake: Option<rune::Waker>) -> Outbox {
        Outbox { tx, wake }
    }

    pub(crate) fn send(&self, msg: FromAgent) {
        // The app is gone when the receiver is; nothing left to tell.
        if self.tx.send(msg).is_ok()
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }
}

type Connected = mm_acp::Result<(AcpConnection, Events)>;
/// Starts the agent and connects to it. Called again after the agent ends.
pub type Connector = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Connected> + Send>> + Send + Sync>;

/// Connects to `command` over stdio, with `folder` as the agent's working folder.
pub fn stdio_connector(command: AgentCommand, folder: std::path::PathBuf) -> Connector {
    Arc::new(move || {
        let (command, options) = (command.clone(), ClientOptions::new(folder.clone()));
        Box::pin(async move { mm_acp::connect(&command, options).await })
    })
}

/// The real link: a thread running the agent connection.
pub struct AcpLink {
    tx: tokio::sync::mpsc::UnboundedSender<ToAgent>,
}

impl AcpLink {
    /// Starts the bridge thread. The agent itself starts on the first ask.
    #[cfg(test)]
    pub fn start(
        connect: Connector,
        fallback_name: String,
        out: Outbox,
    ) -> std::io::Result<AcpLink> {
        AcpLink::start_with(connect, fallback_name, out, LinkOptions::default())
    }

    /// [`AcpLink::start`] with settings of its own.
    pub fn start_with(
        connect: Connector,
        fallback_name: String,
        out: Outbox,
        options: LinkOptions,
    ) -> std::io::Result<AcpLink> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("mindmirror agent".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => return fail_all(rx, &out, e.to_string()),
                };
                rt.block_on(run(connect, fallback_name, options, rx, out));
            })?;
        Ok(AcpLink { tx })
    }
}

impl AgentLink for AcpLink {
    fn send(&mut self, msg: ToAgent) {
        // The bridge thread only ends when this sender is dropped.
        let _ = self.tx.send(msg);
    }
}

/// Without a runtime nothing can run: every ask fails at once.
fn fail_all(mut rx: tokio::sync::mpsc::UnboundedReceiver<ToAgent>, out: &Outbox, why: String) {
    while let Some(msg) = rx.blocking_recv() {
        if let ToAgent::Ask { ask, .. } = msg {
            out.send(FromAgent::Failed {
                ask,
                error: AskError::Start(why.clone()),
            });
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One running agent process.
struct Live {
    conn: Arc<AcpConnection>,
    /// Turns report their end to this agent's pump, behind the text they streamed.
    ends: Ends,
    /// Bumped on every (re)start, so a stale crash report can't reset a newer agent.
    generation: u64,
}

type Ends = tokio::sync::mpsc::UnboundedSender<Pumped>;

/// What turns hand the pump, in order behind the events the agent sent before them.
enum Pumped {
    End(End),
    /// A session finished loading: everything the agent replayed is queued by now. The pump
    /// drops it (no ask owns the session yet) and then answers.
    Loaded(tokio::sync::oneshot::Sender<()>),
}

/// A turn's end, routed through the pump so it lands after every chunk of the turn.
struct End {
    ask: AskId,
    generation: u64,
    session: SessionId,
    result: mm_acp::Result<StopReason>,
}

#[derive(Default)]
struct Shared {
    live: Option<Live>,
    generation: u64,
    /// Thread to session, for the running agent.
    sessions: HashMap<ThreadId, SessionId>,
    /// Threads whose session died with an earlier agent.
    lost: HashSet<ThreadId>,
    /// Threads whose session was opened ahead ([`ToAgent::Warm`]) and has had no turn yet: their
    /// first turn reports the session as new, and losing it is no news to the user.
    ahead: HashMap<ThreadId, Ahead>,
    /// Threads released ([`ToAgent::Release`]) before their warm-up ran: it opens nothing.
    /// Oldest first, at most [`MAX_RELEASED`]: most never warm (their agent died first).
    released: std::collections::VecDeque<ThreadId>,
    /// The session each asked turn runs in, while it runs.
    running: HashMap<AskId, SessionId>,
    /// Which ask a session's updates belong to, by agent generation (a restarted agent may
    /// reuse session ids).
    by_session: HashMap<(u64, SessionId), AskId>,
    /// Asks cancelled before their turn reached the agent.
    cancelled: HashSet<AskId>,
    /// Asks the user stopped whose turn hasn't ended yet: new permission requests are refused.
    stopping: HashSet<AskId>,
    /// Open permission requests, waiting for the user.
    pending: HashMap<PermissionId, Open>,
    next_permission: PermissionId,
    /// What each running ask's tool calls said about themselves, by tool call id, so a request
    /// that only names the call can still say what it does.
    calls: HashMap<AskId, HashMap<String, ToolCallPatch>>,
    /// How each thread's session is opened ([`ToAgent::Setup`]); default when absent.
    setups: HashMap<ThreadId, NewSession>,
    /// Earlier sessions to load for threads, with the text to send instead when that fails.
    resumes: HashMap<ThreadId, (SessionId, Vec<PromptBlock>)>,
    /// The model and effort turns run with ([`ToAgent::Pick`]).
    pick: Pick,
    /// Why the last agent ended, and the last lines it wrote to stderr.
    closed: Option<String>,
    log_tail: Vec<String>,
}

/// A session opened ahead of its thread's first turn: what that turn reports and sends.
#[derive(Default)]
struct Ahead {
    /// An earlier session, loaded again.
    resumed: bool,
    /// The resume's fallback, when the earlier session couldn't be loaded: the first turn
    /// starts with it.
    fallback: Vec<PromptBlock>,
    /// The resume the session was opened for, put back if the agent ends before the first turn.
    resume: Option<(SessionId, Vec<PromptBlock>)>,
}

impl Ahead {
    /// What the first turn gets.
    fn opened(self, id: SessionId) -> Opened {
        Opened {
            id,
            fresh: true,
            restarted: false,
            resumed: self.resumed,
            fallback: self.fallback,
        }
    }
}

/// A permission request the app is showing as a card.
struct Open {
    ask: AskId,
    request: PermissionRequest,
}

struct Ctx {
    connect: Connector,
    fallback_name: String,
    options: LinkOptions,
    out: Outbox,
    shared: Mutex<Shared>,
    /// Held while starting the agent or opening a session, so two asks don't start two agents.
    starting: tokio::sync::Mutex<()>,
}

async fn run(
    connect: Connector,
    fallback_name: String,
    options: LinkOptions,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<ToAgent>,
    out: Outbox,
) {
    let ctx = Arc::new(Ctx {
        connect,
        fallback_name,
        options,
        out,
        shared: Mutex::default(),
        starting: tokio::sync::Mutex::new(()),
    });
    let mut tasks = tokio::task::JoinSet::new();
    // Running sign-ins, by ask, so a cancel or a second press stops the first.
    let mut sign_ins: HashMap<AskId, tokio::task::AbortHandle> = HashMap::new();
    while let Some(msg) = rx.recv().await {
        match msg {
            ToAgent::Ask {
                ask,
                thread,
                prompt,
            } => {
                lock(&ctx.shared).cancelled.remove(&ask);
                tasks.spawn(turn(ctx.clone(), ask, thread, prompt));
            }
            ToAgent::Setup { thread, session } => {
                lock(&ctx.shared).setups.insert(thread, session);
            }
            ToAgent::Pick(pick) => lock(&ctx.shared).pick = pick,
            ToAgent::Warm { thread } => {
                tasks.spawn(warm(ctx.clone(), thread));
            }
            ToAgent::Release { thread } => {
                tasks.spawn(release(ctx.clone(), thread));
            }
            ToAgent::Resume {
                thread,
                session,
                fallback,
            } => {
                lock(&ctx.shared)
                    .resumes
                    .insert(thread, (SessionId(session), fallback));
            }
            ToAgent::Cancel { ask } => {
                close_open(&ctx, &ask, PermissionEnd::Stopped);
                let (conn, session) = {
                    let mut sh = lock(&ctx.shared);
                    match (
                        sh.running.get(&ask).cloned(),
                        sh.live.as_ref().map(|l| l.conn.clone()),
                    ) {
                        (Some(session), Some(conn)) => {
                            sh.stopping.insert(ask);
                            (Some(conn), Some(session))
                        }
                        _ => {
                            sh.cancelled.insert(ask);
                            (None, None)
                        }
                    }
                };
                if let (Some(conn), Some(session)) = (conn, session) {
                    tasks.spawn(async move {
                        let _ = conn.cancel(session).await;
                    });
                }
            }
            ToAgent::SignIn { ask, method } => {
                if let Some(old) = sign_ins.remove(&ask) {
                    old.abort();
                }
                let handle = tasks.spawn(sign_in(ctx.clone(), ask.clone(), method));
                sign_ins.insert(ask, handle);
            }
            ToAgent::CancelSignIn { ask } => {
                // Dropping the call tells the agent the request is cancelled.
                if let Some(old) = sign_ins.remove(&ask) {
                    old.abort();
                }
            }
            ToAgent::Permit { id, allow } => {
                // Gone already: it timed out, or its turn ended.
                let open = lock(&ctx.shared).pending.remove(&id);
                if let Some(open) = open {
                    if allow {
                        allow_once(open.request);
                    } else {
                        open.request.deny();
                    }
                }
            }
        }
        // Reap finished turns so the set doesn't grow.
        while tasks.try_join_next().is_some() {}
        sign_ins.retain(|_, h| !h.is_finished());
    }
    // The app dropped its link: stop every turn; dropping the connection ends the agent.
    tasks.shutdown().await;
}

fn start_error(e: mm_acp::Error) -> AskError {
    match e {
        mm_acp::Error::AuthRequired(why) => AskError::SignIn(SignIn {
            why,
            ..SignIn::default()
        }),
        mm_acp::Error::Agent(m) => AskError::Agent(m),
        mm_acp::Error::Closed => AskError::Crashed(None),
        other => AskError::Start(other.to_string()),
    }
}

/// [`start_error`], with how to sign in filled in from the link's options and, when the agent is
/// running, the methods it offered.
fn ask_error(ctx: &Ctx, e: mm_acp::Error) -> AskError {
    match start_error(e) {
        AskError::SignIn(mut s) => {
            s.hint = ctx.options.sign_in_hint.clone();
            if let Some(live) = &lock(&ctx.shared).live {
                s.methods = sign_in_options(live.conn.info());
            }
            AskError::SignIn(s)
        }
        other => other,
    }
}

/// The sign-in methods worth a button: the ones the agent runs itself, with a name.
pub(crate) fn sign_in_options(info: &mm_acp::AgentInfo) -> Vec<SignInOption> {
    info.sign_in
        .iter()
        .filter(|m| m.kind == mm_acp::SignInKind::Agent && !m.id.trim().is_empty())
        .map(|m| SignInOption {
            id: m.id.clone(),
            name: if m.name.trim().is_empty() {
                m.id.clone()
            } else {
                m.name.trim().to_owned()
            },
        })
        .take(MAX_SIGN_IN_METHODS)
        .collect()
}

/// Runs the agent's sign-in method `method` for `ask` (starting the agent first if it ended).
async fn sign_in(ctx: Arc<Ctx>, ask: AskId, method: String) {
    let started = {
        let _starting = ctx.starting.lock().await;
        agent(&ctx).await
    };
    let conn = match started {
        Ok((conn, _, _)) => conn,
        Err(error) => return ctx.out.send(FromAgent::Failed { ask, error }),
    };
    let limit = ctx.options.sign_in_timeout;
    let result = match tokio::time::timeout(limit, conn.authenticate(&method)).await {
        Ok(r) => r,
        Err(_) => Err(mm_acp::Error::Agent(match limit.as_secs() / 60 {
            0 => "the sign-in didn't finish in time".to_owned(),
            1 => "the sign-in didn't finish within a minute".to_owned(),
            m => format!("the sign-in didn't finish within {m} minutes"),
        })),
    };
    match result {
        Ok(()) => ctx.out.send(FromAgent::SignedIn { ask }),
        Err(e) => {
            let error = if matches!(e, mm_acp::Error::Closed) {
                forget(&ctx, &conn);
                AskError::Crashed(None)
            } else {
                ask_error(&ctx, e)
            };
            ctx.out.send(FromAgent::Failed { ask, error });
        }
    }
}

/// The running agent, started if needed.
async fn agent(ctx: &Arc<Ctx>) -> Result<(Arc<AcpConnection>, Ends, u64), AskError> {
    if let Some(live) = &lock(&ctx.shared).live {
        return Ok((live.conn.clone(), live.ends.clone(), live.generation));
    }
    let (conn, events) = (ctx.connect)().await.map_err(start_error)?;
    let conn = Arc::new(conn);
    let info = conn.info();
    let name = info
        .title
        .clone()
        .or_else(|| info.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| ctx.fallback_name.clone());
    let (ends, ends_rx) = tokio::sync::mpsc::unbounded_channel();
    let generation = {
        let mut sh = lock(&ctx.shared);
        sh.generation += 1;
        // Sessions belonged to the agent that ended; their threads start over.
        lose_sessions(&mut sh);
        sh.closed = None;
        sh.log_tail.clear();
        sh.live = Some(Live {
            conn: conn.clone(),
            ends: ends.clone(),
            generation: sh.generation,
        });
        sh.generation
    };
    ctx.out.send(FromAgent::Agent { name });
    tokio::spawn(pump(ctx.clone(), events, ends_rx, generation));
    Ok((conn, ends, generation))
}

/// `conn` is gone (a call on it came back closed): forget it now, so the next ask starts a new
/// agent even if the connection's own close report hasn't arrived yet.
fn forget(ctx: &Ctx, conn: &Arc<AcpConnection>) {
    let mut sh = lock(&ctx.shared);
    if sh.live.as_ref().is_some_and(|l| Arc::ptr_eq(&l.conn, conn)) {
        sh.live = None;
        lose_sessions(&mut sh);
    }
}

/// The running agent's sessions are gone. Threads that had turns start over and say so; threads
/// whose session was only opened ahead just open a new one.
fn lose_sessions(sh: &mut Shared) {
    let old: Vec<ThreadId> = sh.sessions.drain().map(|(t, _)| t).collect();
    let ahead = std::mem::take(&mut sh.ahead);
    sh.lost
        .extend(old.into_iter().filter(|t| !ahead.contains_key(t)));
    // An earlier session loaded ahead is loaded again by the next agent.
    for (thread, a) in ahead {
        if let Some(resume) = a.resume {
            sh.resumes.entry(thread).or_insert(resume);
        }
    }
}

/// How a turn got its thread's session.
struct Opened {
    id: SessionId,
    /// Opened just now, not one the thread already had.
    fresh: bool,
    /// New for a thread that had a session with an agent that has since ended.
    restarted: bool,
    /// An earlier session, loaded again.
    resumed: bool,
    /// Text to put before the turn's prompt: the fallback of a resume that didn't load.
    fallback: Vec<PromptBlock>,
}

/// `thread`'s session on the running agent, opened if needed: loaded again when the app asked
/// to resume an earlier one and the agent can, otherwise new.
async fn session(
    ctx: &Arc<Ctx>,
    conn: &Arc<AcpConnection>,
    ends: &Ends,
    thread: ThreadId,
    ahead: bool,
) -> Result<Opened, AskError> {
    let (setup, resume) = {
        let mut sh = lock(&ctx.shared);
        if let Some(s) = sh.sessions.get(&thread).cloned() {
            // A session opened ahead is new to the app at its first turn.
            return Ok(match sh.ahead.remove(&thread) {
                Some(a) => a.opened(s),
                None => Opened {
                    id: s,
                    fresh: false,
                    restarted: false,
                    resumed: false,
                    fallback: Vec::new(),
                },
            });
        }
        let setup = sh.setups.get(&thread).cloned().unwrap_or_default();
        (setup, sh.resumes.remove(&thread))
    };
    let asked = if ahead { resume.clone() } else { None };
    let mut fallback = Vec::new();
    let mut loaded = None;
    if let Some((earlier, text)) = resume {
        // A copied or edited history file can name a session another thread already has open;
        // loading it would route both notes' answers through one session.
        let taken = lock(&ctx.shared).sessions.values().any(|s| *s == earlier);
        if conn.info().can_load_sessions && !taken {
            match conn.load_session(earlier.clone(), setup.clone()).await {
                Ok(()) => {
                    // Let the pump drop the replay before the session gets an ask.
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    if ends.send(Pumped::Loaded(tx)).is_ok() {
                        let _ = rx.await;
                    }
                    loaded = Some(earlier);
                }
                Err(mm_acp::Error::Closed) => {
                    forget(ctx, conn);
                    // Keep the resume, so the turn after the agent restarts still gets the
                    // earlier session or the summary.
                    lock(&ctx.shared).resumes.insert(thread, (earlier, text));
                    return Err(start_error(mm_acp::Error::Closed));
                }
                // Gone, or refused: start over with the summary.
                Err(_) => fallback = text,
            }
        } else {
            fallback = text;
        }
    }
    let (id, resumed) = match loaded {
        Some(id) => (id, true),
        None => match conn.new_session(setup).await {
            Ok(id) => (id, false),
            Err(e) => {
                if matches!(e, mm_acp::Error::Closed) {
                    forget(ctx, conn);
                }
                return Err(ask_error(ctx, e));
            }
        },
    };
    let mut sh = lock(&ctx.shared);
    sh.sessions.insert(thread, id.clone());
    if ahead {
        let a = Ahead {
            resumed,
            fallback: std::mem::take(&mut fallback),
            resume: asked,
        };
        sh.ahead.insert(thread, a);
    }
    let restarted = sh.lost.remove(&thread);
    Ok(Opened {
        id,
        fresh: true,
        restarted,
        resumed,
        fallback,
    })
}

/// Starts the agent and opens `thread`'s session ahead of its first ask ([`ToAgent::Warm`]).
async fn warm(ctx: Arc<Ctx>, thread: ThreadId) {
    let opened = {
        let _starting = ctx.starting.lock().await;
        {
            let mut sh = lock(&ctx.shared);
            if let Some(i) = sh.released.iter().position(|t| *t == thread) {
                sh.released.remove(i);
                return;
            }
        }
        let (conn, ends, _) = match agent(&ctx).await {
            Ok(a) => a,
            Err(e) => {
                return eprintln!("mindmirror: couldn't start the agent ahead of time: {e:?}");
            }
        };
        let resume = {
            let sh = lock(&ctx.shared);
            if sh.sessions.contains_key(&thread) {
                return;
            }
            sh.resumes.get(&thread).cloned()
        };
        // An earlier session loaded ahead may never be asked in; an agent that can't close it
        // would keep one more for every note visited. It loads at the ask instead.
        if resume.is_some() && !conn.info().can_close_sessions {
            return;
        }
        match session(&ctx, &conn, &ends, thread, true).await {
            Ok(opened) => (conn, opened.id),
            Err(e) => {
                // The thread's first ask tries the earlier session again.
                if let Some(resume) = resume {
                    lock(&ctx.shared).resumes.entry(thread).or_insert(resume);
                }
                return eprintln!("mindmirror: couldn't open a session ahead of time: {e:?}");
            }
        }
    };
    let (conn, session) = opened;
    // The first turn then only sets what changed since.
    let _ = apply_pick(&ctx, &conn, &session).await;
}

/// The most released threads remembered for a warm-up that hasn't run ([`Shared::released`]).
const MAX_RELEASED: usize = 64;

/// Closes `thread`'s session opened ahead, which nobody will ask in ([`ToAgent::Release`]).
async fn release(ctx: Arc<Ctx>, thread: ThreadId) {
    // After a warm-up that is opening it: the two take turns.
    let _starting = ctx.starting.lock().await;
    let (conn, session) = {
        let mut sh = lock(&ctx.shared);
        sh.resumes.remove(&thread);
        sh.setups.remove(&thread);
        if sh.ahead.remove(&thread).is_none() {
            // Asked in already (it stays), or its warm-up hasn't run (it now opens nothing).
            if !sh.sessions.contains_key(&thread) {
                sh.released.push_back(thread);
                if sh.released.len() > MAX_RELEASED {
                    sh.released.pop_front();
                }
            }
            return;
        }
        let Some(session) = sh.sessions.remove(&thread) else {
            return;
        };
        let Some(live) = &sh.live else { return };
        (live.conn.clone(), session)
    };
    if conn.info().can_close_sessions
        && let Err(e) = conn.close_session(session).await
    {
        eprintln!("mindmirror: couldn't close a session opened ahead: {e}");
    }
}

/// How long the agent gets to answer one setting of a [`Pick`] before the turn goes on without it.
pub const PICK_TIMEOUT: Duration = Duration::from_secs(10);

/// [`set_pick`] for a turn, with the pick as it is now.
async fn apply_pick(
    ctx: &Arc<Ctx>,
    conn: &Arc<AcpConnection>,
    session: &SessionId,
) -> Result<bool, AskError> {
    let pick = lock(&ctx.shared).pick.clone();
    set_pick(conn, session, &pick).await.map_err(|e| {
        forget(ctx, conn);
        start_error(e)
    })
}

/// Sets the user's [`Pick`] on `session` where it differs from what the session has and the
/// agent offers it: the model first, then the effort among the efforts of that model. True when
/// anything changed. A setting the agent refuses is left as it is; the turn still runs. Fails
/// only when the agent is gone.
pub(crate) async fn set_pick(
    conn: &AcpConnection,
    session: &SessionId,
    pick: &Pick,
) -> mm_acp::Result<bool> {
    let mut options = conn.options(session);
    let mut changed = false;
    for kind in [OptionKind::Model, OptionKind::Effort, OptionKind::Mode] {
        let Some(option) = mm_acp::option_of(&options, kind) else {
            continue;
        };
        let want = match kind {
            OptionKind::Mode => mode_for(option),
            _ => pick.of(kind),
        };
        let Some(want) = want.map(str::to_owned) else {
            continue;
        };
        if option.current == want || !option.offers(&want) {
            continue;
        }

        let id = option.id.clone();
        let set = tokio::time::timeout(PICK_TIMEOUT, conn.set_option(session.clone(), &id, &want));
        // An agent that doesn't answer in time counts as refusing.
        let Ok(set) = set.await else { continue };
        match set {
            Ok(now) => {
                options = now;
                changed = true;
            }
            Err(mm_acp::Error::Closed) => return Err(mm_acp::Error::Closed),
            // Refused: the turn runs with what the agent has.
            Err(_) => {}
        }
    }
    Ok(changed)
}

/// What to tell the user about an agent that stays in `mode` (see [`unasking_mode`]). `again` is
/// how they try once more: "Ask" or "Test".
pub(crate) fn unasking_words(mode: &str, again: &str) -> String {
    format!(
        "The agent stayed in its “{mode}” mode, where it doesn't ask before it acts, so \
         mindmirror can't keep it away from its own settings and rules. {again} again; if it \
         keeps happening, start the agent in a mode that asks first: for Claude Code, \
         `permissions.defaultMode` in ~/.claude/settings.json; for Codex, \
         `approval_policy` in ~/.codex/config.toml; for another agent, its own setting \
         for the mode it starts in."
    )
}

/// One asked turn, from starting the agent to the end of the turn.
async fn turn(ctx: Arc<Ctx>, ask: AskId, thread: ThreadId, prompt: Vec<PromptBlock>) {
    let fail = |error| {
        ctx.out.send(FromAgent::Failed {
            ask: ask.clone(),
            error,
        })
    };
    crate::timing::mark(&ask, "reached the agent link");
    // A thread whose session is open doesn't queue behind another thread's start (a warm-up
    // opening the next session, say).
    let open = {
        let mut sh = lock(&ctx.shared);
        let live = sh
            .live
            .as_ref()
            .map(|l| (l.conn.clone(), l.ends.clone(), l.generation));
        match (live, sh.sessions.get(&thread).cloned()) {
            (Some(live), Some(id)) => {
                let opened = match sh.ahead.remove(&thread) {
                    Some(a) => a.opened(id),
                    None => Opened {
                        id,
                        fresh: false,
                        restarted: false,
                        resumed: false,
                        fallback: Vec::new(),
                    },
                };
                Some((live, opened))
            }
            _ => None,
        }
    };
    let ready = if let Some(((conn, ends, generation), opened)) = open {
        Ok((conn, ends, generation, opened))
    } else {
        let _starting = ctx.starting.lock().await;
        let started = lock(&ctx.shared).live.is_none();
        match agent(&ctx).await {
            Ok((conn, ends, generation)) => {
                if started {
                    crate::timing::mark(&ask, "agent started");
                }
                session(&ctx, &conn, &ends, thread, false)
                    .await
                    .map(|opened| (conn, ends, generation, opened))
            }
            Err(e) => Err(e),
        }
    };
    let (conn, ends, generation, opened) = match ready {
        Ok(r) => r,
        Err(e) => return fail(e),
    };
    crate::timing::mark(
        &ask,
        if opened.fresh {
            "session opened"
        } else {
            "session reused"
        },
    );
    let Opened {
        id: session,
        fresh,
        restarted,
        resumed,
        fallback,
    } = opened;
    // A turn stopped before it started doesn't wait on the agent's settings.
    let stopped = lock(&ctx.shared).cancelled.contains(&ask);
    let set = if stopped {
        false
    } else {
        match apply_pick(&ctx, &conn, &session).await {
            Ok(changed) => changed,
            Err(e) => return fail(e),
        }
    };
    // An agent left in a mode that doesn't ask (it refused the switch, or offers no mode that
    // asks) would go past mindmirror's guard: the turn doesn't run.
    if !stopped && let Some(mode) = unasking_mode(&conn.options(&session)) {
        // The app still learns what the agent offers, so its window can say why.
        ctx.out.send(FromAgent::Options {
            thread,
            options: conn.options(&session),
        });
        return fail(AskError::Agent(unasking_words(&mode, "Ask")));
    }
    let prompt = if fallback.is_empty() {
        prompt
    } else {
        fallback.into_iter().chain(prompt).collect()
    };
    {
        let mut sh = lock(&ctx.shared);
        if sh.cancelled.remove(&ask) {
            drop(sh);
            return ctx.out.send(FromAgent::Done {
                ask,
                stop: StopReason::Cancelled,
            });
        }
        sh.running.insert(ask.clone(), session.clone());
        sh.by_session
            .insert((generation, session.clone()), ask.clone());
    }
    if restarted {
        ctx.out.send(FromAgent::NewSession { ask: ask.clone() });
    }
    if fresh {
        ctx.out.send(FromAgent::Session {
            ask: ask.clone(),
            session: session.0.clone(),
            resumed,
        });
    }
    if fresh || set {
        ctx.out.send(FromAgent::Options {
            thread,
            options: conn.options(&session),
        });
    }
    crate::timing::mark(&ask, "prompt sent");
    let result = conn.prompt(session.clone(), prompt).await;
    crate::timing::mark(&ask, "turn ended");
    if matches!(result, Err(mm_acp::Error::Closed)) {
        forget(&ctx, &conn);
    }
    lock(&ctx.shared).running.remove(&ask);
    // The pump reports the end once it has passed on the text that came before it.
    let _ = ends.send(Pumped::End(End {
        ask,
        generation,
        session,
        result,
    }));
}

/// Routes the agent's events to the asks they belong to, until the agent ends.
async fn pump(
    ctx: Arc<Ctx>,
    mut events: Events,
    mut ends: tokio::sync::mpsc::UnboundedReceiver<Pumped>,
    generation: u64,
) {
    loop {
        tokio::select! {
            // Events first: a turn's chunks are queued before its end is.
            biased;
            ev = events.recv() => match ev {
                Some(ev) => if !route(&ctx, ev, generation) { break },
                None => break,
            },
            Some(msg) = ends.recv() => {
                // Everything the agent sent before the turn ended (or the load answered) is
                // queued by now.
                while let Ok(ev) = events.try_recv() {
                    if !route(&ctx, ev, generation) {
                        break;
                    }
                }
                match msg {
                    Pumped::End(end) => finish(&ctx, end),
                    Pumped::Loaded(done) => {
                        let _ = done.send(());
                    }
                }
            }
        }
    }
    // The agent is gone; drop our handle on it and report the turns still running.
    {
        let mut sh = lock(&ctx.shared);
        if sh.live.as_ref().is_some_and(|l| l.generation == generation) {
            sh.live = None;
        }
    }
    while let Some(msg) = ends.recv().await {
        match msg {
            Pumped::End(end) => finish(&ctx, end),
            Pumped::Loaded(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// Reports a turn's end and forgets which session it ran in.
fn finish(ctx: &Ctx, end: End) {
    let End {
        ask,
        generation,
        session,
        result,
    } = end;
    close_open(ctx, &ask, PermissionEnd::TurnEnded);
    let why = {
        let mut sh = lock(&ctx.shared);
        let key = (generation, session);
        if sh.by_session.get(&key) == Some(&ask) {
            sh.by_session.remove(&key);
        }
        sh.stopping.remove(&ask);
        sh.calls.remove(&ask);
        sh.closed.clone().or_else(|| sh.log_tail.last().cloned())
    };
    ctx.out.send(match result {
        Ok(stop) => FromAgent::Done { ask, stop },
        Err(mm_acp::Error::Closed) => FromAgent::Failed {
            ask,
            error: AskError::Crashed(why),
        },
        Err(e) => FromAgent::Failed {
            ask,
            error: ask_error(ctx, e),
        },
    });
}

/// Denies `ask`'s open permission requests and tells the app their cards closed.
fn close_open(ctx: &Ctx, ask: &str, why: PermissionEnd) {
    let closed: Vec<(PermissionId, Open)> = {
        let mut sh = lock(&ctx.shared);
        let ids: Vec<PermissionId> = sh
            .pending
            .iter()
            .filter(|(_, o)| o.ask == ask)
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|id| sh.pending.remove(&id).map(|o| (id, o)))
            .collect()
    };
    for (id, open) in closed {
        open.request.deny();
        ctx.out.send(FromAgent::PermissionClosed {
            ask: open.ask,
            id,
            why,
        });
    }
}

/// Allows with the agent's allow-once option, or allow-always when that is all it offers.
fn allow_once(request: PermissionRequest) {
    let pick = [PermissionKind::AllowOnce, PermissionKind::AllowAlways]
        .iter()
        .find_map(|k| request.options.iter().find(|o| o.kind == *k))
        .map(|o| o.id.clone());
    match pick {
        Some(id) => request.respond(PermissionDecision::Select(id)),
        None => request.deny(),
    }
}

/// Keeps what a tool call says about itself, for a permission request that names it later.
fn remember_call(ctx: &Ctx, ask: &str, patch: &ToolCallPatch) {
    let mut sh = lock(&ctx.shared);
    let calls = sh.calls.entry(ask.to_owned()).or_default();
    // A turn with endless tool calls shouldn't grow this without bound.
    if calls.len() >= 500 && !calls.contains_key(&patch.id) {
        calls.clear();
    }
    let entry = calls
        .entry(patch.id.clone())
        .or_insert_with(|| ToolCallPatch {
            id: patch.id.clone(),
            ..ToolCallPatch::default()
        });
    merge_patch(entry, patch);
}

/// A permission request: held for the user's answer, or refused when there's no one to ask.
fn permission(ctx: &Arc<Ctx>, request: PermissionRequest, ask: Option<AskId>) {
    // Not part of a running ask (a stale session, a request between turns): refuse it.
    let Some(ask) = ask else {
        return request.deny();
    };
    let can_allow = request.options.iter().any(|o| {
        matches!(
            o.kind,
            PermissionKind::AllowOnce | PermissionKind::AllowAlways
        )
    });
    let (card, stopping) = {
        let mut sh = lock(&ctx.shared);
        sh.next_permission += 1;
        let id = sh.next_permission;
        let seen = sh
            .calls
            .get(&ask)
            .and_then(|c| c.get(&request.tool_call.id));
        let mut card = describe(id, &request.tool_call, seen, can_allow);
        card.once = request
            .options
            .iter()
            .any(|o| o.kind == PermissionKind::AllowOnce);
        (card, sh.stopping.contains(&ask))
    };
    if stopping || !can_allow {
        request.deny();
        return ctx.out.send(FromAgent::Denied {
            ask,
            tool: card.title,
            stopped: stopping,
        });
    }
    let id = card.id;
    lock(&ctx.shared).pending.insert(
        id,
        Open {
            ask: ask.clone(),
            request,
        },
    );
    ctx.out.send(FromAgent::Permission { ask, request: card });
    let (ctx2, wait) = (ctx.clone(), ctx.options.permission_timeout);
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        let open = lock(&ctx2.shared).pending.remove(&id);
        if let Some(open) = open {
            open.request.deny();
            ctx2.out.send(FromAgent::PermissionClosed {
                ask: open.ask,
                id,
                why: PermissionEnd::TimedOut,
            });
        }
    });
}

/// Passes one agent event on. False once the agent has ended.
fn route(ctx: &Arc<Ctx>, ev: Event, generation: u64) -> bool {
    let ask_of = |session: &SessionId| {
        lock(&ctx.shared)
            .by_session
            .get(&(generation, session.clone()))
            .cloned()
    };
    {
        match ev {
            Event::Update {
                session,
                update: Update::Options(options),
            } => {
                let thread = {
                    let sh = lock(&ctx.shared);
                    sh.live
                        .as_ref()
                        .filter(|l| l.generation == generation)
                        .and_then(|_| {
                            sh.sessions
                                .iter()
                                .find(|(_, s)| **s == session)
                                .map(|(t, _)| *t)
                        })
                };
                // Another session's (a subagent's, say): not one of the app's threads.
                if let Some(thread) = thread {
                    ctx.out.send(FromAgent::Options { thread, options });
                }
            }
            Event::Update { session, update } => {
                let Some(ask) = ask_of(&session) else {
                    return true;
                };
                match update {
                    Update::AgentText(chunk) => ctx.out.send(FromAgent::Text { ask, chunk }),
                    Update::ToolCall(call) => {
                        let patch = ToolCallPatch {
                            id: call.id.clone(),
                            title: Some(call.title.clone()),
                            kind: Some(call.kind.clone()),
                            locations: Some(call.locations.clone()),
                            raw_input: call.raw_input.clone(),
                            ..ToolCallPatch::default()
                        };
                        remember_call(ctx, &ask, &patch);
                        // Sent even without a title: text after a tool call starts a new
                        // paragraph ([`super::Answer::after_tool`]).
                        ctx.out.send(FromAgent::Activity {
                            ask,
                            title: call.title,
                        })
                    }
                    Update::ToolCallUpdate(patch) => remember_call(ctx, &ask, &patch),
                    _ => {}
                }
            }
            Event::Permission(request) => {
                let ask = ask_of(&request.session);
                permission(ctx, request, ask);
            }
            // Writes are off (ClientOptions::allow_writes); dropping refuses any that arrive.
            Event::Write(w) => drop(w),
            Event::AgentLog(line) => {
                let mut sh = lock(&ctx.shared);
                if !line.trim().is_empty() {
                    sh.log_tail.push(line);
                    let n = sh.log_tail.len();
                    if n > 5 {
                        sh.log_tail.drain(..n - 5);
                    }
                }
            }
            Event::Closed { error } => {
                let mut sh = lock(&ctx.shared);
                if sh.live.as_ref().is_some_and(|l| l.generation == generation) {
                    sh.closed = error;
                    sh.live = None;
                    lose_sessions(&mut sh);
                } else if sh.live.is_none() && sh.closed.is_none() {
                    // Forgotten already by the turn that saw it close; keep the reason.
                    sh.closed = error;
                }
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod lose_tests {
    use super::*;

    #[test]
    fn only_threads_that_had_turns_are_told_their_session_was_lost() {
        let mut sh = Shared::default();
        sh.sessions.insert(1, SessionId("a".into()));
        sh.sessions.insert(2, SessionId("b".into()));
        sh.sessions.insert(3, SessionId("c".into()));
        sh.ahead.insert(2, Ahead::default());
        let earlier = (
            SessionId("old".into()),
            vec![PromptBlock::Text("SUMMARY".into())],
        );
        let a = Ahead {
            resumed: true,
            resume: Some(earlier.clone()),
            ..Ahead::default()
        };
        sh.ahead.insert(3, a);
        lose_sessions(&mut sh);
        assert!(sh.sessions.is_empty());
        assert!(sh.ahead.is_empty());
        assert_eq!(sh.lost, HashSet::from([1]));
        // The earlier session loaded ahead is asked for again from the next agent.
        assert_eq!(sh.resumes.get(&3), Some(&earlier));
        assert!(!sh.resumes.contains_key(&2));
    }
}
