//! mm-mcp: mindmirror's own stdio MCP server, handed to the agent in ACP `session/new`, and the
//! local socket that carries its tool calls to the running app.
//!
//! ```text
//! agent ──stdio, MCP──▶ mindmirror mcp ──Unix socket──▶ mm-app (AppListener)
//! ```
//!
//! - **Server** ([`Server`], [`run_stdio_from_env`]): what `mindmirror mcp` runs. It offers
//!   `ui_show`, `ui_remove`, `note_read` and `note_propose_edit`, with the v1 component catalog
//!   and its rules in the tool descriptions. Each call is checked (A2UI payloads with mm-ui's
//!   parser) and forwarded to the app; every failure comes back as an MCP tool error the agent
//!   can read and fix.
//! - **Listener** ([`AppListener`]): what the app runs. It binds a socket in a folder only the
//!   user can open, issues one secret token per agent session ([`SessionGrant`]), checks every
//!   call again, and hands the app [`Incoming`] calls tagged with the [`Session`] the token
//!   belongs to. The app applies them (`NoteSurfaces::apply` with the session's agent, so
//!   ownership holds) and answers.
//!
//! - **Skill** ([`skill`]): the same teaching as an Agent Skill (`SKILL.md`) the app installs in
//!   the notes folder, where each agent looks for workspace skills.
//!
//! `note_propose_edit` only proposes: the app shows a diff and changes the note only when the
//! user keeps it.
//!
//! Threat model: the socket keeps other users out (folder 0700, socket 0600, owner checked on
//! both ends) and the token keeps one session's calls apart from another's. Processes running
//! as the same user can read a child's environment, so they could borrow a token; that is no
//! more than they can already do to the user's files.

mod client;
mod listener;
mod server;
pub mod skill;
mod socket;
pub mod tools;
pub mod wire;

pub use client::{AppClient, ClientError, DEFAULT_TIMEOUT};
pub use listener::{
    AppError, AppListener, AppReply, AppRequest, Incoming, Launch, MAX_CONNECTIONS, NoteSnapshot,
    REPLY_TIMEOUT, REQUEST_TIMEOUT, Session, SessionGrant, TOKEN_ENV,
};
pub use server::{MAX_MESSAGE_BYTES, PROTOCOL_VERSIONS, Server, instructions};
pub use socket::{MAX_SOCKET_PATH, SOCKET_ENV, SOCKET_FILE, SocketError, default_socket_path};
pub use tools::ProposedEdit;

/// The client `mindmirror mcp` uses, from `MINDMIRROR_SOCKET` and `MINDMIRROR_TOKEN`.
/// `None` when either is missing or empty.
pub fn client_from_env() -> Option<AppClient> {
    let socket = std::env::var_os(SOCKET_ENV).filter(|s| !s.is_empty())?;
    let token = std::env::var(TOKEN_ENV).ok().filter(|t| !t.is_empty())?;
    Some(AppClient::new(socket, token))
}

/// Runs `mindmirror mcp`: an MCP server on stdin and stdout until stdin closes. Returns the
/// process exit code.
pub fn run_stdio_from_env() -> i32 {
    let client = client_from_env();
    if client.is_none() {
        eprintln!(
            "mindmirror mcp: {SOCKET_ENV} and {TOKEN_ENV} aren't set; tools will report that mindmirror didn't start this server."
        );
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match Server::new(client).serve(stdin.lock(), stdout.lock()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mindmirror mcp: {e}");
            1
        }
    }
}
