//! Starting a connection: the agent process, the handlers for what the agent
//! sends (session updates, file reads and writes, permission requests), the
//! task that keeps the connection alive, and `initialize`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema as acp;
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, ByteStreams, Client, ConnectTo};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::map::{agent_error, decide, fs_error, map_choice, map_patch, map_sign_in, map_update};
use super::options::{MAX_NAME, cut, keep_legacy_mode};
use super::{AcpConnection, Events, Options, Pending, gone};
use crate::fs::FsScope;
use crate::lock;
use crate::process::AgentProcess;
use crate::types::*;

/// How long a closed agent gets to report its exit status before the connection says it exited
/// without one.
const EXIT_STATUS_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// How long an agent whose connection broke gets to turn out to have exited.
const QUICK_EXIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Starts the agent process, runs `initialize`, and returns the connection and
/// its event stream. Must be called inside a Tokio runtime. Gives up after
/// [`ClientOptions::startup_timeout`].
pub async fn connect(
    command: &AgentCommand,
    options: ClientOptions,
) -> Result<(AcpConnection, Events)> {
    let (events_tx, events) = mpsc::unbounded_channel();
    let log_tx = events_tx.clone();
    let spawned = crate::process::spawn(command, move |line| {
        let _ = log_tx.send(Event::AgentLog(line));
    })?;
    let transport = ByteStreams::new(spawned.stdin, spawned.stdout);
    connect_with_transport(transport, Some(spawned.process), options, events_tx, events).await
}

/// Like [`connect`], over any ACP transport. Tests use it with an in-process agent.
pub async fn connect_to(
    transport: impl ConnectTo<Client> + 'static,
    options: ClientOptions,
) -> Result<(AcpConnection, Events)> {
    let (events_tx, events) = mpsc::unbounded_channel();
    connect_with_transport(transport, None, options, events_tx, events).await
}

/// Reads the error of a driver that ended during startup from its Closed event. The driver gets a
/// moment to say why the agent went before it's told to stop.
async fn startup_error(
    mut driver: JoinHandle<()>,
    stop_tx: oneshot::Sender<()>,
    events: &mut Events,
) -> Error {
    if tokio::time::timeout(QUICK_EXIT, &mut driver).await.is_err() {
        let _ = stop_tx.send(());
        let _ = driver.await;
    }
    while let Ok(ev) = events.try_recv() {
        if let Event::Closed { error: Some(e) } = ev {
            return Error::Spawn(e);
        }
    }
    Error::Spawn("the agent exited during startup".into())
}

/// Wires up a connection over `transport`: registers the handlers for what the agent sends,
/// starts the task that keeps the connection alive, and runs `initialize`.
async fn connect_with_transport(
    transport: impl ConnectTo<Client> + 'static,
    process: Option<AgentProcess>,
    options: ClientOptions,
    events_tx: mpsc::UnboundedSender<Event>,
    mut events: Events,
) -> Result<(AcpConnection, Events)> {
    let scope = FsScope::new(&options.working_folder).map_err(|e| {
        Error::Spawn(format!(
            "working folder {}: {e}",
            options.working_folder.display()
        ))
    })?;
    let pending: Pending = Arc::default();
    let session_options: Options = Arc::default();
    let update_options = session_options.clone();
    let next_id = Arc::new(AtomicU64::new(0));

    let (cx_tx, cx_rx) = oneshot::channel::<ConnectionTo<Agent>>();
    let (stop_tx, stop_rx) = oneshot::channel::<()>();

    let updates_tx = events_tx.clone();
    let perm_tx = events_tx.clone();
    let write_tx = events_tx.clone();
    let closed_tx = events_tx;
    let read_scope = scope.clone();
    let write_scope = scope.clone();
    let allow_writes = options.allow_writes;
    let perm_pending = pending.clone();

    let builder = Client
        .v1()
        .name(options.client_name.clone())
        .on_receive_notification(
            async move |n: acp::SessionNotification, _cx| {
                session_update(&update_options, &updates_tx, n);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |req: acp::ReadTextFileRequest, responder, cx| {
                read_file(&read_scope, req, responder, cx)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::WriteTextFileRequest, responder, cx| {
                write_file(allow_writes, &write_scope, &write_tx, req, responder, cx)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::RequestPermissionRequest, responder, cx| {
                permission(&next_id, &perm_pending, &perm_tx, req, responder, cx)
            },
            agent_client_protocol::on_receive_request!(),
        );

    let process = process.map(Arc::new);
    let watched = process.clone();
    let driver = tokio::spawn(async move {
        let result = builder
            .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
                drive(cx, cx_tx, stop_rx, watched).await
            })
            .await;
        // An agent that exits before it reads anything ends the connection with a broken pipe.
        // What it said as it exited is the reason worth showing.
        let result = match (result, &process) {
            (Err(e), Some(p)) if p.exits_within(QUICK_EXIT).await => {
                match p.crash_report(EXIT_STATUS_GRACE).await {
                    why if e.message == why => Err(e),
                    why => Err(agent_client_protocol::Error::new(
                        agent_client_protocol::ErrorCode::INTERNAL_ERROR,
                        why,
                    )),
                }
            }
            (result, _) => result,
        };
        // The connection, and with it the agent's stdin, is closed: end the process.
        if let Some(p) = process {
            p.finish().await;
            // The last handle goes with this task, killing what is left of the group.
        }
        let _ = closed_tx.send(Event::Closed {
            error: result.err().map(|e| match e.data {
                Some(data) => format!("{}: {data}", e.message),
                None => e.message,
            }),
        });
    });

    let startup = initialize(cx_rx, &options);
    let (cx, response) = match tokio::time::timeout(options.startup_timeout, startup).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(Some(Error::Spawn(_)))) | Ok(Err(None)) => {
            return Err(startup_error(driver, stop_tx, &mut events).await);
        }
        Ok(Err(Some(e))) => {
            let _ = stop_tx.send(());
            let _ = driver.await;
            return Err(e);
        }
        Err(_) => {
            let _ = stop_tx.send(());
            let _ = driver.await;
            return Err(Error::Timeout(options.startup_timeout));
        }
    };
    if response.protocol_version != ProtocolVersion::V1 {
        let _ = stop_tx.send(());
        let _ = driver.await;
        return Err(Error::Version(format!("{:?}", response.protocol_version)));
    }

    Ok((
        AcpConnection {
            cx,
            info: agent_info(&response),
            scope,
            pending,
            options: session_options,
            stop: Some(stop_tx),
            driver: Some(driver),
        },
        events,
    ))
}

/// Passes one session update to the app. A change to a session's settings is first applied to
/// what `kept_options` holds for that session, so the app gets every setting as it now stands.
fn session_update(
    kept_options: &Options,
    events_tx: &mpsc::UnboundedSender<Event>,
    n: acp::SessionNotification,
) {
    let session = n.session_id.0.to_string();
    let update = match n.update {
        // The older modes' own update: the mode setting made from them changes.
        acp::SessionUpdate::CurrentModeUpdate(m) => {
            let mut kept = lock(kept_options);
            match kept.get_mut(&session) {
                Some(options) => {
                    // Cut, never dropped: a long id matches no mode that asks.
                    let mode = cut(m.current_mode_id.0.to_string(), MAX_NAME + 1);
                    if let Some(o) = options.iter_mut().find(|o| o.id == LEGACY_MODE) {
                        o.current = mode;
                    }
                    Update::Options(options.clone())
                }
                None => map_update(acp::SessionUpdate::CurrentModeUpdate(m)),
            }
        }
        other => map_update(other),
    };
    // Only sessions this connection opened: a subagent's sessions aren't kept.
    let update = match update {
        Update::Options(options) => match lock(kept_options).get_mut(&session) {
            Some(kept) => {
                // A config update that lists no mode keeps the older modes' one.
                let options = keep_legacy_mode(options, kept);
                kept.clone_from(&options);
                Update::Options(options)
            }
            None => Update::Options(options),
        },
        other => other,
    };
    let _ = events_tx.send(Event::Update {
        session: SessionId(session),
        update,
    });
}

/// Answers the agent's request to read a text file inside the working folder.
fn read_file(
    scope: &FsScope,
    req: acp::ReadTextFileRequest,
    responder: Responder<acp::ReadTextFileResponse>,
    cx: ConnectionTo<Agent>,
) -> agent_client_protocol::Result<()> {
    let scope = scope.clone();
    // Disk reads (maybe a slow or synced folder) run off the
    // dispatch loop so updates keep flowing.
    cx.spawn(async move {
        let read =
            tokio::task::spawn_blocking(move || scope.read_text(&req.path, req.line, req.limit))
                .await;
        match read {
            Ok(Ok(content)) => responder.respond(acp::ReadTextFileResponse::new(content)),
            Ok(Err(e)) => responder.respond_with_error(fs_error(e)),
            Err(e) => {
                responder.respond_with_error(agent_client_protocol::Error::into_internal_error(e))
            }
        }
    })
}

/// Passes the agent's request to write a text file on to the app as an [`Event::Write`], and
/// answers the agent with what the app did. Refused here when writes are off or the path is
/// outside the working folder.
fn write_file(
    allow_writes: bool,
    scope: &FsScope,
    events_tx: &mpsc::UnboundedSender<Event>,
    req: acp::WriteTextFileRequest,
    responder: Responder<acp::WriteTextFileResponse>,
    cx: ConnectionTo<Agent>,
) -> agent_client_protocol::Result<()> {
    if !allow_writes {
        return responder.respond_with_error(agent_client_protocol::Error::method_not_found());
    }
    let path = match scope.resolve_write(&req.path) {
        Ok(path) => path,
        Err(e) => return responder.respond_with_error(fs_error(e)),
    };
    let (reply_tx, reply_rx) = oneshot::channel();
    let request = WriteRequest {
        session: SessionId(req.session_id.0.to_string()),
        path,
        content: req.content,
        reply: Some(reply_tx),
    };
    // If the app is gone, the request is dropped here and so refused.
    let _ = events_tx.send(Event::Write(request));
    cx.spawn(async move {
        match reply_rx.await {
            Ok(Ok(())) => responder.respond(acp::WriteTextFileResponse::new()),
            Ok(Err(reason)) => responder.respond_with_error(agent_client_protocol::Error::new(
                agent_client_protocol::ErrorCode::INTERNAL_ERROR,
                reason,
            )),
            Err(_) => responder.respond_with_error(agent_client_protocol::Error::internal_error()),
        }
    })
}

/// Passes the agent's permission request on to the app as an [`Event::Permission`] and answers
/// the agent with the app's decision, or as cancelled when the session's turn is cancelled first.
fn permission(
    next_id: &AtomicU64,
    pending: &Pending,
    events_tx: &mpsc::UnboundedSender<Event>,
    req: acp::RequestPermissionRequest,
    responder: Responder<acp::RequestPermissionResponse>,
    cx: ConnectionTo<Agent>,
) -> agent_client_protocol::Result<()> {
    let session = req.session_id.0.to_string();
    let options = req.options.clone();
    let id = next_id.fetch_add(1, Ordering::Relaxed);
    let (reply_tx, reply_rx) = oneshot::channel();
    let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
    lock(pending)
        .entry(session.clone())
        .or_default()
        .push((id, cancel_tx));
    let request = PermissionRequest {
        session: SessionId(session.clone()),
        tool_call: map_patch(req.tool_call),
        options: req.options.iter().map(map_choice).collect(),
        reply: Some(reply_tx),
    };
    // If the app is gone, the request is dropped here and so denied.
    let _ = events_tx.send(Event::Permission(request));
    let pending = pending.clone();
    // Wait off the dispatch loop, so updates keep flowing meanwhile.
    cx.spawn(async move {
        let outcome = tokio::select! {
            decision = reply_rx => decide(&options, decision.unwrap_or(PermissionDecision::Deny)),
            _ = cancel_rx => acp::RequestPermissionOutcome::Cancelled,
        };
        {
            let mut map = lock(&pending);
            if let Some(list) = map.get_mut(&session) {
                list.retain(|(i, _)| *i != id);
                if list.is_empty() {
                    map.remove(&session);
                }
            }
        }
        responder.respond(acp::RequestPermissionResponse::new(outcome))
    })
}

/// Keeps the connection open until the app asks it to stop (`Ok`), or the agent goes away by
/// itself (`Err`, with the reason). Hands `cx` to [`connect_with_transport`] first.
async fn drive(
    cx: ConnectionTo<Agent>,
    cx_tx: oneshot::Sender<ConnectionTo<Agent>>,
    stop_rx: oneshot::Receiver<()>,
    watched: Option<Arc<AgentProcess>>,
) -> agent_client_protocol::Result<()> {
    let _ = cx_tx.send(cx.clone());
    let mut stop_rx = stop_rx;
    // The agent exited, but something outside its process group still holds its
    // output open, so the end never comes: treat it as the crash it is.
    let abandoned = async {
        match &watched {
            Some(p) => p.abandoned().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = &mut stop_rx => Ok(()),
        _ = abandoned => Err(agent_client_protocol::Error::new(
            agent_client_protocol::ErrorCode::INTERNAL_ERROR,
            match &watched {
                Some(p) => p.crash_report(EXIT_STATUS_GRACE).await,
                None => "the agent exited unexpectedly".to_owned(),
            },
        )),
        // The agent closed its side without being asked to: it
        // crashed or quit. Everything it wrote before that has
        // been read by now.
        _ = cx.incoming_closed() => {
            // Its output closing comes before the process is reaped. Give it a
            // moment to report its exit status (and stderr tail); only if it
            // doesn't, report a bare exit. A shutdown in the meantime ends the
            // wait at once.
            let why = async {
                match &watched {
                    Some(p) => p.crash_report(EXIT_STATUS_GRACE).await,
                    None => {
                        tokio::time::sleep(EXIT_STATUS_GRACE).await;
                        "the agent exited unexpectedly".to_owned()
                    }
                }
            };
            tokio::select! {
                _ = &mut stop_rx => Ok(()),
                why = why => Err(agent_client_protocol::Error::new(
                    agent_client_protocol::ErrorCode::INTERNAL_ERROR,
                    why,
                )),
            }
        }
    }
}

/// Waits for the connection and sends `initialize`. `Err(None)` means the connection ended
/// before it could be used; the caller reads why from the event stream.
async fn initialize(
    cx_rx: oneshot::Receiver<ConnectionTo<Agent>>,
    options: &ClientOptions,
) -> std::result::Result<(ConnectionTo<Agent>, acp::InitializeResponse), Option<Error>> {
    let cx = match cx_rx.await {
        Ok(cx) => cx,
        Err(_) => return Err(None),
    };
    let fs = acp::FileSystemCapabilities::new()
        .read_text_file(true)
        .write_text_file(options.allow_writes);
    let init = acp::InitializeRequest::new(ProtocolVersion::V1)
        .client_capabilities(acp::ClientCapabilities::new().fs(fs).terminal(false))
        .client_info(acp::Implementation::new(
            options.client_name.clone(),
            options.client_version.clone(),
        ));
    match cx.send_request(init).block_task().await {
        Ok(response) => Ok((cx, response)),
        Err(e) if gone(&e) || cx.is_incoming_closed() => Err(Some(Error::Spawn(e.message))),
        Err(e) => Err(Some(version_error(e).unwrap_or_else(agent_error))),
    }
}

/// What the agent said about itself in its `initialize` answer.
fn agent_info(response: &acp::InitializeResponse) -> AgentInfo {
    let caps = &response.agent_capabilities;
    AgentInfo {
        name: response.agent_info.as_ref().map(|i| i.name.clone()),
        title: response.agent_info.as_ref().and_then(|i| i.title.clone()),
        version: response.agent_info.as_ref().map(|i| i.version.clone()),
        can_load_sessions: caps.load_session,
        can_close_sessions: caps.session_capabilities.close.is_some(),
        accepts_images: caps.prompt_capabilities.image,
        auth_methods: response
            .auth_methods
            .iter()
            .map(|m| m.id().0.to_string())
            .collect(),
        sign_in: response.auth_methods.iter().map(map_sign_in).collect(),
    }
}

/// The SDK refuses an `initialize` answer with another protocol version
/// before we see it; report that as [`Error::Version`].
fn version_error(
    e: agent_client_protocol::Error,
) -> std::result::Result<Error, agent_client_protocol::Error> {
    let text = format!("{} {:?}", e.message, e.data).to_lowercase();
    if text.contains("protocol version") || text.contains("protocolversion") {
        Ok(Error::Version(e.message))
    } else {
        Err(e)
    }
}
