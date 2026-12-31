//! Version-neutral types that the rest of mindmirror uses.
//!
//! Nothing in this module names an ACP schema type, so a move to ACP v2 only
//! changes the mapping code in [`crate::v1`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

/// How to start an agent process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCommand {
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl AgentCommand {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: BTreeMap::new(),
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(name.into(), value.into());
        self
    }

    /// Claude Code through the `claude-agent-acp` adapter, run with `npx`.
    pub fn claude_code() -> Self {
        Self::new("npx").args(["-y", CLAUDE_AGENT_ACP_PACKAGE])
    }
}

/// The npm package mindmirror uses to run Claude Code over ACP.
pub const CLAUDE_AGENT_ACP_PACKAGE: &str = "@agentclientprotocol/claude-agent-acp@0.119.2";

/// Settings for one connection to one agent.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// The folder the agent may read, and ask to write, through the client.
    /// File requests outside it are refused. It is also the default session cwd.
    ///
    /// The scope covers only what the agent asks *this client* to read or
    /// write. A coding agent's own tools (shell, its own file writes) are not
    /// limited by it; those go through permission requests instead. The check
    /// runs when the request arrives, so a file swapped for a symlink between
    /// the check and the read is not caught.
    pub working_folder: PathBuf,
    /// Shown to the agent in `initialize`.
    pub client_name: String,
    pub client_version: String,
    /// Offer `fs/write_text_file` to the agent. Off by default. When on, every
    /// write arrives as [`Event::Write`] and nothing is written until the app
    /// accepts it, so mm-app can apply it as an undoable edit.
    pub allow_writes: bool,
    /// How long [`crate::connect`] waits for the agent to start and answer
    /// `initialize`. `npx` may download the adapter the first time.
    pub startup_timeout: Duration,
}

impl ClientOptions {
    pub fn new(working_folder: impl Into<PathBuf>) -> Self {
        Self {
            working_folder: working_folder.into(),
            client_name: "mindmirror".into(),
            client_version: env!("CARGO_PKG_VERSION").into(),
            allow_writes: false,
            startup_timeout: Duration::from_secs(120),
        }
    }
}

/// What the agent said about itself in `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentInfo {
    pub name: Option<String>,
    pub title: Option<String>,
    pub version: Option<String>,
    /// The agent supports `session/load`.
    pub can_load_sessions: bool,
    /// The agent supports `session/close` (`sessionCapabilities.close`).
    pub can_close_sessions: bool,
    /// The agent accepts image blocks in prompts.
    pub accepts_images: bool,
    /// Ids of the sign-in methods the agent offers, if any.
    pub auth_methods: Vec<String>,
    /// The same sign-in methods, with what the app needs to offer them.
    pub sign_in: Vec<SignInMethod>,
}

/// A way to sign in that the agent offered in `initialize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInMethod {
    /// What to pass to [`crate::AgentConnection::authenticate`].
    pub id: String,
    /// The agent's name for it, such as "Log in with ChatGPT".
    pub name: String,
    pub description: Option<String>,
    /// How the method runs.
    pub kind: SignInKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInKind {
    /// The agent signs in itself when the client calls `authenticate` (it may open a browser).
    Agent,
    /// The client runs the agent's own program again, interactively, with these arguments and
    /// variables. It is never passed to `authenticate`.
    Terminal {
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
}

/// An MCP server handed to the agent in `session/new`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpServerSpec {
    Stdio {
        name: String,
        command: PathBuf,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        name: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

/// Options for a new session.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewSession {
    /// Defaults to the connection's working folder.
    pub cwd: Option<PathBuf>,
    pub mcp_servers: Vec<McpServerSpec>,
    /// Sent as the request's `_meta`, for agent-specific options (for example
    /// `claudeCode.options` for the Claude Code adapter). `None` sends none.
    pub meta: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(pub String);

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for SessionId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// One part of a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptBlock {
    Text(String),
    /// A file or note the agent can read itself.
    Link {
        uri: String,
        name: String,
    },
    /// Base64 image data, only when [`AgentInfo::accepts_images`] is true.
    Image {
        data: String,
        mime_type: String,
    },
}

impl From<&str> for PromptBlock {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for PromptBlock {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// What a session setting chooses, from the agent's own category for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    /// Which model answers (ACP category `model`).
    Model,
    /// How hard the model thinks: reasoning effort (ACP category `thought_level`).
    Effort,
    /// The agent's mode, such as how much it asks first (ACP category `mode`): Claude Code's
    /// `default` and `bypassPermissions`, Codex's `read-only` and `agent-full-access`. An agent
    /// that offers its modes only the older way (`modes` and `session/set_mode`) has one too,
    /// with the id [`LEGACY_MODE`].
    Mode,
    /// Anything else the agent offers (fast mode).
    Other,
}

/// The id of the mode setting made from an agent's older session modes (`modes` in
/// `session/new`'s answer, changed with `session/set_mode`), for an agent that offers no mode
/// among its config options. [`AcpConnection::set_option`](crate::AcpConnection) with this id
/// sends `session/set_mode` (a config option with this very id, which no agent is known to
/// have, would be set that way too).
pub const LEGACY_MODE: &str = "session/set_mode";

/// One value a session setting can take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionValue {
    /// What to pass to [`crate::AgentConnection::set_option`].
    pub id: String,
    /// The agent's name for it, such as "Opus" or "High".
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A setting the agent offers for a session (an ACP session config option of type `select`),
/// such as its model or its reasoning effort, with the value it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOption {
    /// The agent's id for the setting, such as `model` or `reasoning_effort`.
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub kind: OptionKind,
    /// The value it has now.
    pub current: String,
    /// Every value it can take, in the agent's order (groups flattened).
    pub values: Vec<OptionValue>,
}

impl SessionOption {
    /// Whether `value` is one of the values the agent offers.
    pub fn offers(&self, value: &str) -> bool {
        self.values.iter().any(|v| v.id == value)
    }
}

/// The first setting in `options` that chooses `kind`.
pub fn option_of(options: &[SessionOption], kind: OptionKind) -> Option<&SessionOption> {
    options.iter().find(|o| o.kind == kind)
}

/// Why a prompt turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

/// A tool call the agent started.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub title: String,
    /// read, edit, delete, move, search, execute, think, fetch, switch_mode or other.
    pub kind: String,
    pub status: ToolStatus,
    pub locations: Vec<PathBuf>,
    pub raw_input: Option<serde_json::Value>,
    /// The tool call's content blocks as JSON (diffs, text, terminals).
    pub content: serde_json::Value,
}

/// A change to a tool call. Fields left `None` did not change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolCallPatch {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<ToolStatus>,
    pub locations: Option<Vec<PathBuf>>,
    pub raw_input: Option<serde_json::Value>,
    pub content: Option<serde_json::Value>,
}

/// One streamed `session/update`.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// A chunk of the agent's answer.
    AgentText(String),
    /// A chunk of the agent's reasoning.
    AgentThought(String),
    /// A chunk of a user message, sent when a session is replayed.
    UserText(String),
    /// A non-text content block from the agent (image, resource), as JSON.
    AgentContent(serde_json::Value),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallPatch),
    /// The agent's plan, as JSON.
    Plan(serde_json::Value),
    /// The session's settings changed (`config_option_update`): every option, as it now stands.
    Options(Vec<SessionOption>),
    /// Any other update, with its `sessionUpdate` name and the whole update as JSON.
    Other {
        kind: String,
        raw: serde_json::Value,
    },
}

/// What the client streams to the app.
#[derive(Debug)]
pub enum Event {
    Update {
        session: SessionId,
        update: Update,
    },
    Permission(PermissionRequest),
    /// The agent asks to write a file. Only sent when
    /// [`ClientOptions::allow_writes`] is on.
    Write(WriteRequest),
    /// A line the agent wrote to stderr.
    AgentLog(String),
    /// The agent process ended or the connection closed. `error` is set when it
    /// ended badly.
    Closed {
        error: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionChoice {
    pub id: String,
    pub name: String,
    pub kind: PermissionKind,
}

/// How the app answered a permission request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionDecision {
    /// Pick one of the offered options by id.
    Select(String),
    /// Refuse. The client picks the agent's reject-once option, or cancels if
    /// there is none.
    Deny,
}

/// The agent asks to write a text file inside the working folder. Nothing is
/// written by the client: the app applies the change itself (for a note, as an
/// undoable edit) and then calls [`WriteRequest::done`]. Dropping the request,
/// or [`WriteRequest::refuse`], tells the agent the write failed.
#[derive(Debug)]
pub struct WriteRequest {
    pub session: SessionId,
    /// The resolved path, already checked to be inside the working folder.
    pub path: PathBuf,
    pub content: String,
    pub(crate) reply: Option<oneshot::Sender<std::result::Result<(), String>>>,
}

impl WriteRequest {
    /// Tell the agent the write was applied.
    pub fn done(mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(Ok(()));
        }
    }

    /// Tell the agent the write was not applied, and why.
    pub fn refuse(mut self, reason: impl Into<String>) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(Err(reason.into()));
        }
    }
}

impl Drop for WriteRequest {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(Err("the app did not apply the write".into()));
        }
    }
}

/// The agent asks to run a tool. Answer with [`PermissionRequest::respond`].
/// Dropping the request without answering denies it.
#[derive(Debug)]
pub struct PermissionRequest {
    pub session: SessionId,
    pub tool_call: ToolCallPatch,
    pub options: Vec<PermissionChoice>,
    pub(crate) reply: Option<oneshot::Sender<PermissionDecision>>,
}

impl PermissionRequest {
    pub fn respond(mut self, decision: PermissionDecision) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(decision);
        }
    }

    /// Pick the first option of this kind. Denies if the agent offered none.
    pub fn respond_with_kind(self, kind: PermissionKind) {
        let decision = self
            .options
            .iter()
            .find(|o| o.kind == kind)
            .map(|o| PermissionDecision::Select(o.id.clone()))
            .unwrap_or(PermissionDecision::Deny);
        self.respond(decision);
    }

    pub fn deny(self) {
        self.respond(PermissionDecision::Deny);
    }
}

impl Drop for PermissionRequest {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(PermissionDecision::Deny);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not start the agent: {0}")]
    Spawn(String),
    #[error("the agent speaks an unsupported protocol version: {0}")]
    Version(String),
    #[error("the agent returned an error: {0}")]
    Agent(String),
    #[error("the agent did not start within {0:?}")]
    Timeout(Duration),
    #[error("the agent needs you to sign in: {0}")]
    AuthRequired(String),
    #[error("the connection to the agent is closed")]
    Closed,
}

pub type Result<T> = std::result::Result<T, Error>;
