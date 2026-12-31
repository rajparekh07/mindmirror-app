//! mm-acp: mindmirror's client for the Agent Client Protocol (ACP).
//!
//! It starts an agent (Claude Code through `claude-agent-acp`, or any ACP
//! agent) as a child process, talks to it over stdio, and gives the app:
//!
//! - [`AgentConnection`]: open sessions, send prompts, cancel turns.
//! - an [`Events`] stream: streamed session updates, permission requests the
//!   app must answer (dropping one denies it), file writes the agent asks for
//!   (only when [`ClientOptions::allow_writes`] is on; the app applies them, so
//!   a note only changes through an undoable edit), the agent's stderr, and the
//!   end of the connection (with an error when the agent crashed).
//!
//! File reads from the agent are answered here, limited to the connection's
//! working folder and to 10 MB. That limit covers only what the agent asks
//! this client for, not what a coding agent does with its own tools. The
//! terminal capability is not offered.
//!
//! [`connect`] gives up after [`ClientOptions::startup_timeout`]. Closing or
//! dropping a connection ends the agent's whole process group (on Unix), so
//! `npx` and the node process it starts both exit.
//!
//! Everything ACP-specific lives in [`v1`]; the rest of the app only sees the
//! types in this crate's root, so moving to ACP v2 is a contained change.
//!
//! ```no_run
//! # async fn demo() -> mm_acp::Result<()> {
//! use mm_acp::{AgentCommand, AgentConnection, ClientOptions, Event, NewSession, Update};
//!
//! let (agent, mut events) =
//!     mm_acp::connect(&AgentCommand::claude_code(), ClientOptions::new("/Users/me/mindmirror")).await?;
//! let session = agent.new_session(NewSession::default()).await?;
//!
//! tokio::spawn(async move {
//!     while let Some(event) = events.recv().await {
//!         match event {
//!             Event::Update { update: Update::AgentText(t), .. } => print!("{t}"),
//!             Event::Permission(request) => request.deny(),
//!             _ => {}
//!         }
//!     }
//! });
//! let stop = agent.prompt(session, vec!["Turn this into a packing list".into()]).await?;
//! # let _ = stop; Ok(()) }
//! ```

mod fs;
mod process;
mod types;
pub mod v1;

pub use fs::FsScope;
pub use types::*;
pub use v1::{AcpConnection, Events, connect, connect_to};

use std::sync::{Mutex, MutexGuard, PoisonError};

use futures::future::BoxFuture;

/// Locks `m`, also after a thread panicked while holding it: what these mutexes guard stays
/// usable, and the connection has to keep answering the agent.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app's view of an agent connection. [`v1::AcpConnection`] implements it
/// for ACP v1; an ACP v2 implementation would sit beside it.
pub trait AgentConnection: Send + Sync {
    /// What the agent said about itself when it started.
    fn info(&self) -> &AgentInfo;

    /// Opens a session (`session/new`). MCP servers are passed through as given.
    fn new_session(&self, options: NewSession) -> BoxFuture<'_, Result<SessionId>>;

    /// Reopens an earlier session (`session/load`), only when [`AgentInfo::can_load_sessions`]
    /// says the agent can. The agent replays the session's history as updates before this
    /// resolves; they arrive on the event stream like any other. Fails with the agent's error
    /// when it no longer has the session.
    fn load_session(&self, session: SessionId, options: NewSession) -> BoxFuture<'_, Result<()>>;

    /// Sends one prompt turn (`session/prompt`) and resolves when the turn ends.
    /// The turn's updates arrive on the event stream before this resolves.
    fn prompt(
        &self,
        session: SessionId,
        blocks: Vec<PromptBlock>,
    ) -> BoxFuture<'_, Result<StopReason>>;

    /// Signs in with one of the agent's [`SignInKind::Agent`] methods (`authenticate`). The agent
    /// may open a browser and only answer once the user is done. Fails, without asking the
    /// agent, for a method it didn't offer or one that runs in a terminal.
    fn authenticate(&self, method: &str) -> BoxFuture<'_, Result<()>>;

    /// The settings the agent offers for `session` (its model, its reasoning effort, …), as they
    /// stand: what `session/new` or `session/load` answered, changed by [`Self::set_option`] and
    /// by the agent's `config_option_update`s. Empty for an agent that offers none, or a session
    /// this connection doesn't know.
    fn options(&self, session: &SessionId) -> Vec<SessionOption>;

    /// Sets `session`'s setting `option` to `value` (`session/set_config_option`) and resolves
    /// with every setting as it now stands: changing the model can change which efforts exist.
    /// Fails, without asking the agent, for a setting or value it didn't offer.
    fn set_option(
        &self,
        session: SessionId,
        option: &str,
        value: &str,
    ) -> BoxFuture<'_, Result<Vec<SessionOption>>>;

    /// Ends a session the app no longer needs (`session/close`), so the agent can free what it
    /// holds for it (Claude Code's adapter ends that session's Claude Code process). Fails,
    /// without asking the agent, when [`AgentInfo::can_close_sessions`] says it can't.
    fn close_session(&self, session: SessionId) -> BoxFuture<'_, Result<()>>;

    /// Asks the agent to stop the session's current turn (`session/cancel`).
    /// Open permission requests for the session are answered as cancelled.
    fn cancel(&self, session: SessionId) -> BoxFuture<'_, Result<()>>;
}
