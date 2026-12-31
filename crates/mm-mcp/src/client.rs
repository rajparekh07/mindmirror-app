//! The server's side of the socket: send one tool call to the app and wait for its answer.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::socket::SocketError;
use crate::wire::{WIRE_VERSION, WireReply, WireRequest};

/// How long the server waits for the app to answer one call.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(35);

/// Where the app is and which session this server speaks for.
#[derive(Clone)]
pub struct AppClient {
    pub socket: PathBuf,
    token: String,
    pub timeout: Duration,
}

impl fmt::Debug for AppClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The token stays out of logs.
        f.debug_struct("AppClient")
            .field("socket", &self.socket)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

/// Why a call didn't reach the app or got no usable answer.
#[derive(Debug)]
pub enum ClientError {
    /// The socket isn't safe to use.
    Socket(SocketError),
    /// Nothing is listening: the app isn't running.
    NotRunning,
    /// The connection failed or timed out partway.
    Io(std::io::Error),
    /// The app answered with something that isn't a reply.
    BadReply(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Socket(e) => write!(f, "mindmirror's socket can't be trusted: {e}."),
            ClientError::NotRunning => write!(
                f,
                "mindmirror isn't running or has closed this note, so the call went nowhere."
            ),
            ClientError::Io(e) => write!(f, "The connection to mindmirror failed: {e}."),
            ClientError::BadReply(why) => write!(
                f,
                "mindmirror sent an answer this server can't read: {why}."
            ),
        }
    }
}

impl std::error::Error for ClientError {}

impl AppClient {
    pub fn new(socket: impl Into<PathBuf>, token: impl Into<String>) -> Self {
        AppClient {
            socket: socket.into(),
            token: token.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Sends one tool call and returns the app's reply.
    #[cfg(unix)]
    pub fn call(&self, tool: &str, args: &Value) -> Result<WireReply, ClientError> {
        use std::io::{BufReader, ErrorKind, Write};
        use std::os::unix::net::UnixStream;

        use crate::wire::{LineError, MAX_REPLY_BYTES, read_line};

        match crate::socket::check_socket(&self.socket) {
            Ok(()) => {}
            Err(SocketError::Io(_, e)) if e.kind() == ErrorKind::NotFound => {
                return Err(ClientError::NotRunning);
            }
            Err(e) => return Err(ClientError::Socket(e)),
        }
        let mut stream = match UnixStream::connect(&self.socket) {
            Ok(s) => s,
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
                return Err(ClientError::NotRunning);
            }
            Err(e) => return Err(ClientError::Io(e)),
        };
        stream
            .set_read_timeout(Some(self.timeout))
            .and_then(|()| stream.set_write_timeout(Some(self.timeout)))
            .map_err(ClientError::Io)?;
        let req = WireRequest {
            v: WIRE_VERSION,
            token: self.token.clone(),
            tool: tool.to_string(),
            args: args.clone(),
        };
        let mut line =
            serde_json::to_vec(&req).map_err(|e| ClientError::BadReply(e.to_string()))?;
        line.push(b'\n');
        stream.write_all(&line).map_err(ClientError::Io)?;
        stream.flush().map_err(ClientError::Io)?;
        let mut reader = BufReader::new(stream);
        let reply = match read_line(&mut reader, MAX_REPLY_BYTES) {
            Ok(Some(l)) => l,
            Ok(None) => return Err(ClientError::BadReply("it closed without answering".into())),
            Err(LineError::TooLong) => {
                return Err(ClientError::BadReply("the answer is too long".into()));
            }
            Err(LineError::Io(e)) => return Err(ClientError::Io(e)),
        };
        serde_json::from_slice(&reply).map_err(|e| ClientError::BadReply(e.to_string()))
    }

    #[cfg(not(unix))]
    pub fn call(&self, _tool: &str, _args: &Value) -> Result<WireReply, ClientError> {
        Err(ClientError::Socket(SocketError::Unsupported))
    }
}
