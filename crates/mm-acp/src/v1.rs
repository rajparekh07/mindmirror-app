//! The ACP v1 implementation of [`AgentConnection`], on the
//! `agent-client-protocol` Rust SDK. This is the only module that names ACP
//! schema types.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_client_protocol::Agent;
use agent_client_protocol::v1::ConnectionTo;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::fs::FsScope;
use crate::types::*;

mod connect;
mod map;
mod options;
mod session;

pub use connect::{connect, connect_to};
pub use options::{MAX_DESCRIPTION, MAX_NAME, MAX_OPTIONS, MAX_VALUES};

/// Receives everything the agent streams: session updates, permission
/// requests, its stderr lines, and the end of the connection.
pub type Events = mpsc::UnboundedReceiver<Event>;

/// A live connection to one agent process over ACP v1.
pub struct AcpConnection {
    cx: ConnectionTo<Agent>,
    info: AgentInfo,
    scope: FsScope,
    pending: Pending,
    options: Options,
    stop: Option<oneshot::Sender<()>>,
    driver: Option<JoinHandle<()>>,
}

/// Permission requests still waiting for the app, by session, so a cancel can
/// answer them as cancelled. Each entry is removed once answered.
type Pending = Arc<Mutex<HashMap<String, Vec<(u64, oneshot::Sender<()>)>>>>;

/// Each session's settings as they stand, by session id: from `session/new`, `session/load`,
/// `session/set_config_option` and the agent's `config_option_update`s.
type Options = Arc<Mutex<HashMap<String, Vec<SessionOption>>>>;

/// The agent is gone: the connection ended, or its output closed while a call was waiting. The
/// SDK marks both on errors it makes itself, which `is_incoming_closed` can lag behind.
fn gone(e: &agent_client_protocol::Error) -> bool {
    agent_client_protocol::is_connection_terminated(e)
        || agent_client_protocol::is_incoming_transport_closed(e)
}

impl AcpConnection {
    /// Closes the connection and waits for the agent process to exit.
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(driver) = self.driver.take() {
            let _ = driver.await;
        }
    }

    pub fn working_folder(&self) -> &std::path::Path {
        self.scope.root()
    }
}

impl Drop for AcpConnection {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}
