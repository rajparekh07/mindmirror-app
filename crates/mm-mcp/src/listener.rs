//! The app's side of the socket.
//!
//! mm-app binds one [`AppListener`] at start-up and, for each agent session it opens, asks it
//! for a [`SessionGrant`]: a secret token plus the command line to put in ACP `session/new`.
//! Tool calls then arrive on a channel as [`Incoming`] values, already checked and parsed, and
//! tagged with the [`Session`] the token belongs to. The app never learns who a caller claims to
//! be; it only sees the session its token was issued for, so one agent can't reach another
//! session's surfaces or note.
//!
//! The listener runs its own threads. The app reads [`Incoming`] on its UI thread (for example
//! with `try_recv` each frame) and answers with [`Incoming::reply`]. A call the app drops
//! without answering, or doesn't answer within [`REPLY_TIMEOUT`], goes back to the agent as an
//! error.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use mm_ui::{AgentId, Change, Limits, Payload, UiErrors, parse_ui_remove, parse_ui_show};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::socket::SocketError;
use crate::tools::{self, ProposedEdit};
use crate::wire::{ErrorKind, WIRE_VERSION, WireReply, WireRequest};

/// Environment variable carrying the session token to `mindmirror mcp`.
pub const TOKEN_ENV: &str = "MINDMIRROR_TOKEN";

/// How long the listener waits for the app to answer one call.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a connection may take to send its request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Connections served at once. More are closed straight away.
pub const MAX_CONNECTIONS: usize = 32;

/// How long the listener waits after a connection couldn't be accepted. While the app has too
/// many files open every try fails at once, and without a pause they'd use a whole core.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// The agent session a call belongs to.
///
/// Surfaces are owned by [`Session::agent`], as mm-ui's `NoteSurfaces` keys them. The app opens
/// one session per agent per note and sends follow-ups to it, so two asks answered by the same
/// agent share its surfaces on purpose. To keep two sessions of one agent apart, give them
/// distinct `AgentId`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Unique for the life of the listener.
    pub id: u64,
    /// Owner of the surfaces this session makes.
    pub agent: AgentId,
    /// The note the session was opened for.
    pub note_id: String,
}

/// A checked tool call.
#[derive(Debug, Clone, PartialEq)]
pub enum AppRequest {
    /// Apply with `NoteSurfaces::apply(&session.agent, &payload)`.
    UiShow(Payload),
    /// A `deleteSurface` payload; apply it the same way, so ownership is checked.
    UiRemove(Payload),
    NoteRead,
    /// Show as a diff. Check `version` and [`ProposedEdit::locate`] on the note as it is now;
    /// change nothing until the user keeps it.
    ProposeEdit(ProposedEdit),
}

/// The note as `note_read` returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteSnapshot {
    pub note_id: String,
    pub title: String,
    /// The text as the editor holds it now, saved or not.
    pub markdown: String,
    /// Changes whenever the text does; agents pass it back with `note_propose_edit`.
    pub version: String,
}

/// What the app did.
#[derive(Debug, Clone, PartialEq)]
pub enum AppReply {
    Ui(Vec<Change>),
    Note(NoteSnapshot),
    Proposed { proposal_id: String },
}

/// Why the app couldn't do it. Both go back to the agent as a tool error.
#[derive(Debug, Clone, PartialEq)]
pub enum AppError {
    Ui(UiErrors),
    Tool(String),
}

impl From<UiErrors> for AppError {
    fn from(e: UiErrors) -> Self {
        AppError::Ui(e)
    }
}

/// One call waiting for the app.
pub struct Incoming {
    pub session: Session,
    pub request: AppRequest,
    reply: SyncSender<WireReply>,
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Incoming")
            .field("session", &self.session)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

impl Incoming {
    /// Answers the call. Dropping an `Incoming` unanswered sends the agent an error.
    pub fn reply(self, result: Result<AppReply, AppError>) {
        // The connection may have timed out already; then nobody is waiting.
        let _ = self.reply.send(to_wire(result));
    }
}

fn change_line(c: &Change) -> String {
    match c {
        Change::Created { surface_id } => format!("Created surface \"{surface_id}\"."),
        Change::ComponentsUpdated { surface_id, ids } => {
            format!("Updated {} component(s) on \"{surface_id}\".", ids.len())
        }
        Change::DataModelUpdated { surface_id, path } => {
            format!("Updated the data at \"{path}\" on \"{surface_id}\".")
        }
        Change::Deleted { surface_id } => format!("Removed surface \"{surface_id}\"."),
        Change::Ignored { surface_id } => {
            format!("Surface \"{surface_id}\" wasn't open, so there was nothing to remove.")
        }
    }
}

fn change_data(c: &Change) -> Value {
    match c {
        Change::Created { surface_id } => json!({"kind": "created", "surfaceId": surface_id}),
        Change::ComponentsUpdated { surface_id, ids } => {
            json!({"kind": "componentsUpdated", "surfaceId": surface_id, "ids": ids})
        }
        Change::DataModelUpdated { surface_id, path } => {
            json!({"kind": "dataModelUpdated", "surfaceId": surface_id, "path": path})
        }
        Change::Deleted { surface_id } => json!({"kind": "deleted", "surfaceId": surface_id}),
        Change::Ignored { surface_id } => json!({"kind": "ignored", "surfaceId": surface_id}),
    }
}

fn to_wire(result: Result<AppReply, AppError>) -> WireReply {
    match result {
        Ok(AppReply::Ui(changes)) => WireReply::Ok {
            text: if changes.is_empty() {
                "Nothing changed.".into()
            } else {
                changes.iter().map(change_line).collect::<Vec<_>>().join("\n")
            },
            data: json!({"changes": changes.iter().map(change_data).collect::<Vec<_>>()}),
        },
        Ok(AppReply::Note(note)) => WireReply::Ok {
            text: format!(
                "Note \"{}\" (id {}, version {}):\n\n{}",
                note.title, note.note_id, note.version, note.markdown
            ),
            data: serde_json::to_value(&note).unwrap_or(Value::Null),
        },
        Ok(AppReply::Proposed { proposal_id }) => WireReply::Ok {
            text: "Proposed. The user sees your edit as a diff over their text and decides whether to keep it; \
the note hasn't changed."
                .into(),
            data: json!({"proposalId": proposal_id, "status": "proposed"}),
        },
        Err(AppError::Ui(e)) => WireReply::error(ErrorKind::Ui, e.to_tool_error()),
        Err(AppError::Tool(msg)) => WireReply::error(ErrorKind::Tool, msg),
    }
}

/// How the app starts `mindmirror mcp` for one session. mm-app turns it into an ACP
/// `McpServer::Stdio` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Default)]
struct Registry {
    by_token: HashMap<String, Session>,
}

type Shared = Arc<Mutex<Registry>>;

fn lock(r: &Shared) -> MutexGuard<'_, Registry> {
    r.lock().unwrap_or_else(|e| e.into_inner())
}

/// Compares in time that doesn't depend on where the strings differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn find(r: &Shared, token: &str) -> Option<Session> {
    let reg = lock(r);
    let mut found = None;
    for (t, s) in &reg.by_token {
        if same(t.as_bytes(), token.as_bytes()) {
            found = Some(s.clone());
        }
    }
    found
}

/// A session's right to call the app. Dropping it ends the session: its token stops working.
pub struct SessionGrant {
    session: Session,
    token: String,
    socket: PathBuf,
    registry: Shared,
}

impl fmt::Debug for SessionGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionGrant")
            .field("session", &self.session)
            .field("socket", &self.socket)
            .finish_non_exhaustive()
    }
}

impl SessionGrant {
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Points the session at `note_id` from now on: tool calls read and change that note. For a
    /// session opened ahead of its first ask, before the app knows which note will ask.
    pub fn set_note(&mut self, note_id: impl Into<String>) {
        self.session.note_id = note_id.into();
        if let Some(s) = lock(&self.registry).by_token.get_mut(&self.token) {
            s.note_id = self.session.note_id.clone();
        }
    }

    /// The token, for tests and for building a client in-process.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The environment `mindmirror mcp` needs: the socket path and this session's token.
    pub fn env(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                crate::socket::SOCKET_ENV.to_string(),
                self.socket.to_string_lossy().into_owned(),
            ),
            (TOKEN_ENV.to_string(), self.token.clone()),
        ])
    }

    /// The MCP server entry for ACP `session/new`, starting `command mcp`. `command` is the
    /// mindmirror binary (`std::env::current_exe()` in the app).
    pub fn launch(&self, command: impl Into<PathBuf>) -> Launch {
        Launch {
            name: "mindmirror".into(),
            command: command.into(),
            args: vec!["mcp".into()],
            env: self.env(),
        }
    }
}

impl Drop for SessionGrant {
    fn drop(&mut self) {
        lock(&self.registry).by_token.remove(&self.token);
    }
}

/// 32 random bytes as hex, from the system's random source.
fn new_token() -> std::io::Result<String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The app's end of the socket. Dropping it stops listening and removes the socket file.
pub struct AppListener {
    path: PathBuf,
    registry: Shared,
    next_id: AtomicU64,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for AppListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppListener")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl AppListener {
    /// Listens at `path` (see [`crate::default_socket_path`]) with the v1 limits.
    pub fn bind(
        path: impl Into<PathBuf>,
    ) -> Result<(AppListener, Receiver<Incoming>), SocketError> {
        AppListener::bind_with_limits(path, Limits::V1)
    }

    /// Listens at `path`, checking payloads against `limits`.
    #[cfg(unix)]
    pub fn bind_with_limits(
        path: impl Into<PathBuf>,
        limits: Limits,
    ) -> Result<(AppListener, Receiver<Incoming>), SocketError> {
        use std::os::unix::net::{UnixListener, UnixStream};

        use crate::socket::{check_socket, exists, is_socket, lock_down, prepare_folder};

        let path = path.into();
        prepare_folder(&path)?;
        if is_socket(&path)? {
            // A socket left by a copy of the app that is gone can be replaced; a live one can't.
            if UnixStream::connect(&path).is_ok() {
                return Err(SocketError::AlreadyRunning(path));
            }
            std::fs::remove_file(&path).map_err(|e| SocketError::Io(path.clone(), e))?;
        } else if exists(&path) {
            return Err(SocketError::NotASocket(path));
        }
        let listener = UnixListener::bind(&path).map_err(|e| SocketError::Io(path.clone(), e))?;
        lock_down(&path)?;
        check_socket(&path)?;

        let (tx, rx) = mpsc::channel();
        let registry: Shared = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let registry = registry.clone();
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("mm-mcp-listener".into())
                .spawn(move || accept_loop(listener.incoming(), registry, tx, stop, limits))
                .map_err(|e| SocketError::Io(path.clone(), e))?
        };
        Ok((
            AppListener {
                path,
                registry,
                next_id: AtomicU64::new(1),
                stop,
                thread: Some(thread),
            },
            rx,
        ))
    }

    #[cfg(not(unix))]
    pub fn bind_with_limits(
        _path: impl Into<PathBuf>,
        _limits: Limits,
    ) -> Result<(AppListener, Receiver<Incoming>), SocketError> {
        Err(SocketError::Unsupported)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens a session for `agent` working on `note_id`, and returns its grant. Keep the grant
    /// for as long as the agent session lives.
    pub fn open_session(
        &self,
        agent: AgentId,
        note_id: impl Into<String>,
    ) -> std::io::Result<SessionGrant> {
        let token = new_token()?;
        let session = Session {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            agent,
            note_id: note_id.into(),
        };
        lock(&self.registry)
            .by_token
            .insert(token.clone(), session.clone());
        Ok(SessionGrant {
            session,
            token,
            socket: self.path.clone(),
            registry: self.registry.clone(),
        })
    }

    /// Sessions open now.
    pub fn open_sessions(&self) -> usize {
        lock(&self.registry).by_token.len()
    }
}

impl Drop for AppListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        {
            // Wake the accept loop so it sees the flag.
            let _ = std::os::unix::net::UnixStream::connect(&self.path);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        #[cfg(unix)]
        if crate::socket::is_socket(&self.path).unwrap_or(false) {
            let _ = std::fs::remove_file(&self.path);
        }
        lock(&self.registry).by_token.clear();
    }
}

/// Counts a connection while it is served.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(unix)]
fn accept_loop(
    conns: impl Iterator<Item = std::io::Result<std::os::unix::net::UnixStream>>,
    registry: Shared,
    tx: mpsc::Sender<Incoming>,
    stop: Arc<AtomicBool>,
    limits: Limits,
) {
    let active = Arc::new(AtomicUsize::new(0));
    for conn in conns {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = conn else {
            std::thread::sleep(ACCEPT_RETRY);
            continue;
        };
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = Slot(active.clone());
        let registry = registry.clone();
        let tx = tx.clone();
        let spawned = std::thread::Builder::new()
            .name("mm-mcp-conn".into())
            .spawn(move || {
                let _slot = slot;
                serve(stream, &registry, &tx, &limits);
            });
        // If the thread couldn't start, its closure (and the slot) is dropped with the error.
        drop(spawned);
    }
}

/// Reads one request, checks it, hands it to the app, and writes the answer.
#[cfg(unix)]
fn serve(
    stream: std::os::unix::net::UnixStream,
    registry: &Shared,
    tx: &mpsc::Sender<Incoming>,
    limits: &Limits,
) {
    use std::io::{BufReader, Write};

    use crate::wire::{LineError, MAX_REQUEST_BYTES, read_line};

    if stream.set_read_timeout(Some(REQUEST_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(REQUEST_TIMEOUT)).is_err()
    {
        return;
    }
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let reply = match read_line(&mut reader, MAX_REQUEST_BYTES) {
        Ok(Some(line)) => handle(&line, registry, tx, limits),
        Ok(None) => return,
        Err(LineError::TooLong) => WireReply::error(
            ErrorKind::Request,
            format!(
                "The request is over {} KB; mindmirror doesn't read it.",
                MAX_REQUEST_BYTES / 1024
            ),
        ),
        Err(LineError::Io(_)) => return,
    };
    if let Ok(mut out) = serde_json::to_vec(&reply) {
        out.push(b'\n');
        let _ = writer.write_all(&out).and_then(|()| writer.flush());
    }
}

/// Turns one request line into the app's answer. Everything here treats the line as untrusted.
fn handle(
    line: &[u8],
    registry: &Shared,
    tx: &mpsc::Sender<Incoming>,
    limits: &Limits,
) -> WireReply {
    let req: WireRequest = match serde_json::from_slice(line) {
        Ok(r) => r,
        Err(e) => {
            return WireReply::error(
                ErrorKind::Request,
                format!("mindmirror couldn't read the request: {e}."),
            );
        }
    };
    if req.v != WIRE_VERSION {
        return WireReply::error(
            ErrorKind::Request,
            format!(
                "This mindmirror speaks socket protocol {WIRE_VERSION}, not {}. Restart the agent from mindmirror.",
                req.v
            ),
        );
    }
    let Some(session) = find(registry, &req.token) else {
        return WireReply::error(
            ErrorKind::Session,
            "This agent session has ended in mindmirror. Ask again from the note to start a new one.",
        );
    };
    let request = match check(&req.tool, &req.args, limits) {
        Ok(r) => r,
        Err(reply) => return reply,
    };
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    let incoming = Incoming {
        session,
        request,
        reply: reply_tx,
    };
    if tx.send(incoming).is_err() {
        return WireReply::error(
            ErrorKind::App,
            "mindmirror isn't taking tool calls right now.",
        );
    }
    match reply_rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(reply) => reply,
        Err(mpsc::RecvTimeoutError::Timeout) => WireReply::error(
            ErrorKind::App,
            "mindmirror didn't answer in time. The call may not have been applied; check with note_read before trying again.",
        ),
        Err(mpsc::RecvTimeoutError::Disconnected) => WireReply::error(
            ErrorKind::App,
            "mindmirror dropped the call without answering.",
        ),
    }
}

/// Checks a tool's arguments, as the app must not trust the server to have done it.
fn check(tool: &str, args: &Value, limits: &Limits) -> Result<AppRequest, WireReply> {
    let tool_err = |msg: String| WireReply::error(ErrorKind::Tool, msg);
    match tool {
        tools::UI_SHOW => parse_ui_show(args, limits)
            .map(AppRequest::UiShow)
            .map_err(|e| WireReply::error(ErrorKind::Ui, e.to_tool_error())),
        tools::UI_REMOVE => parse_ui_remove(args)
            .map(AppRequest::UiRemove)
            .map_err(|e| WireReply::error(ErrorKind::Ui, e.to_tool_error())),
        tools::NOTE_READ => tools::check_no_args(args)
            .map(|()| AppRequest::NoteRead)
            .map_err(tool_err),
        tools::NOTE_PROPOSE_EDIT => ProposedEdit::parse(args)
            .map(AppRequest::ProposeEdit)
            .map_err(tool_err),
        other => Err(WireReply::error(
            ErrorKind::Request,
            format!(
                "mindmirror has no tool \"{}\". Its tools are {}.",
                other.chars().take(64).collect::<String>(),
                tools::TOOL_NAMES.join(", ")
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_random_hex() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn same_compares_whole_strings() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
    }

    #[test]
    fn unknown_tools_are_refused_by_name() {
        let Err(WireReply::Error { kind, message }) = check("rm_rf", &json!({}), &Limits::V1)
        else {
            panic!("expected an error");
        };
        assert_eq!(kind, ErrorKind::Request);
        assert!(message.contains("ui_show"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn a_connection_that_cant_be_accepted_is_tried_again_after_a_pause() {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        use std::time::Instant;

        // Too many open files for a while: every accept fails at once. Then one connection.
        let (mut client, server) = UnixStream::pair().unwrap();
        let start = Instant::now();
        let failing = Duration::from_millis(500);
        let mut server = Some(server);
        let mut failed = 0;
        let conns = std::iter::from_fn(|| {
            if start.elapsed() < failing {
                failed += 1;
                return Some(Err(std::io::Error::from_raw_os_error(24)));
            }
            server.take().map(Ok)
        });
        let (tx, _rx) = mpsc::channel();
        accept_loop(conns, Shared::default(), tx, Arc::default(), Limits::V1);
        assert!((2..=20).contains(&failed), "{failed} tries in {failing:?}");

        client.write_all(b"{}\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert!(!reply.is_empty(), "the connection after them is served");
    }
}
