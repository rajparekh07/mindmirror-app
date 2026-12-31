//! mm-acp against an in-process fake ACP agent. The fake's behaviour is chosen
//! by the prompt text, so each test drives one scenario end to end.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema as acp;
use agent_client_protocol::{Agent, Client, ConnectTo};
use mm_acp::*;
use tokio::sync::Notify;

#[derive(Default)]
struct FakeState {
    sessions: Mutex<Vec<acp::NewSessionRequest>>,
    client_caps: Mutex<Option<acp::ClientCapabilities>>,
    cancelled: Notify,
    closed: Mutex<Vec<String>>,
}

fn text(s: impl Into<String>) -> acp::SessionUpdate {
    acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(acp::ContentBlock::Text(
        acp::TextContent::new(s.into()),
    )))
}

fn prompt_text(req: &acp::PromptRequest) -> String {
    req.prompt
        .iter()
        .filter_map(|b| match b {
            acp::ContentBlock::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect()
}

fn options(with_reject: bool) -> Vec<acp::PermissionOption> {
    let mut o = vec![
        acp::PermissionOption::new(
            "allow-once",
            "Allow once",
            acp::PermissionOptionKind::AllowOnce,
        ),
        acp::PermissionOption::new(
            "allow-always",
            "Always",
            acp::PermissionOptionKind::AllowAlways,
        ),
    ];
    if with_reject {
        o.push(acp::PermissionOption::new(
            "reject",
            "Deny",
            acp::PermissionOptionKind::RejectOnce,
        ));
    }
    o
}

fn outcome_name(o: &acp::RequestPermissionOutcome) -> String {
    match o {
        acp::RequestPermissionOutcome::Selected(s) => s.option_id.0.to_string(),
        _ => "cancelled".into(),
    }
}

fn fake_agent(state: Arc<FakeState>) -> impl ConnectTo<Client> + 'static {
    let init_state = state.clone();
    let session_state = state.clone();
    let cancel_state = state.clone();
    let close_state = state.clone();
    let prompt_state = state;
    Agent
        .v1()
        .name("fake-agent")
        .on_receive_request(
            async move |req: acp::InitializeRequest, responder, _cx| {
                *init_state.client_caps.lock().unwrap() = Some(req.client_capabilities.clone());
                responder.respond(
                    acp::InitializeResponse::new(ProtocolVersion::V1)
                        .agent_capabilities(
                            acp::AgentCapabilities::new()
                                .load_session(true)
                                .session_capabilities(
                                    acp::SessionCapabilities::new()
                                        .close(acp::SessionCloseCapabilities::new()),
                                ),
                        )
                        .agent_info(acp::Implementation::new("fake-agent", "9.9.9")),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::NewSessionRequest, responder, _cx| {
                let mut sessions = session_state.sessions.lock().unwrap();
                sessions.push(req);
                responder.respond(acp::NewSessionResponse::new(format!("s{}", sessions.len())))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::CloseSessionRequest, responder, _cx| {
                close_state
                    .closed
                    .lock()
                    .unwrap()
                    .push(req.session_id.0.to_string());
                responder.respond(acp::CloseSessionResponse::new())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::LoadSessionRequest, responder, cx| {
                if req.session_id.0.as_ref() == "gone" {
                    return responder
                        .respond_with_error(agent_client_protocol::Error::invalid_params());
                }
                // Replay the session's history before answering, as the protocol says.
                cx.send_notification(acp::SessionNotification::new(
                    req.session_id.clone(),
                    text("earlier answer"),
                ))?;
                responder.respond(acp::LoadSessionResponse::new())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            async move |_n: acp::CancelNotification, _cx| {
                cancel_state.cancelled.notify_one();
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |req: acp::PromptRequest, responder, cx| {
                let state = prompt_state.clone();
                cx.clone().spawn(async move {
                    let sid = req.session_id.clone();
                    let say = |u: acp::SessionUpdate| {
                        cx.send_notification(acp::SessionNotification::new(sid.clone(), u))
                    };
                    let ask = prompt_text(&req);
                    let mut stop = acp::StopReason::EndTurn;
                    if ask == "hello" {
                        for chunk in ["Hel", "lo ", "world"] {
                            say(text(chunk))?;
                        }
                        say(acp::SessionUpdate::ToolCall(
                            acp::ToolCall::new("t1", "Read notes.md")
                                .kind(acp::ToolKind::Read)
                                .status(acp::ToolCallStatus::InProgress)
                                .locations(vec![acp::ToolCallLocation::new("/notes/notes.md")]),
                        ))?;
                        say(acp::SessionUpdate::ToolCallUpdate(
                            acp::ToolCallUpdate::new(
                                "t1",
                                acp::ToolCallUpdateFields::new()
                                    .status(acp::ToolCallStatus::Completed),
                            ),
                        ))?;
                    } else if let Some(path) = ask.strip_prefix("read:") {
                        let mut r = acp::ReadTextFileRequest::new(sid.clone(), path);
                        if path.ends_with("#2") {
                            r = acp::ReadTextFileRequest::new(
                                sid.clone(),
                                path.trim_end_matches("#2"),
                            )
                            .line(2)
                            .limit(1);
                        }
                        match cx.send_request(r).block_task().await {
                            Ok(res) => say(text(format!("OK:{}", res.content)))?,
                            Err(e) => say(text(format!("ERR:{}", e.message)))?,
                        }
                    } else if let Some(rest) = ask.strip_prefix("write:") {
                        let (path, content) = rest.split_once('|').unwrap();
                        match cx
                            .send_request(acp::WriteTextFileRequest::new(
                                sid.clone(),
                                path,
                                content,
                            ))
                            .block_task()
                            .await
                        {
                            Ok(_) => say(text("OK"))?,
                            Err(e) => say(text(format!("ERR:{}", e.message)))?,
                        }
                    } else if ask == "perm" || ask == "perm-noreject" {
                        let r = acp::RequestPermissionRequest::new(
                            sid.clone(),
                            acp::ToolCallUpdate::new(
                                "t9",
                                acp::ToolCallUpdateFields::new().title("rm -rf notes"),
                            ),
                            options(ask == "perm"),
                        );
                        let res = cx.send_request(r).block_task().await?;
                        say(text(format!("PERM:{}", outcome_name(&res.outcome))))?;
                    } else if ask == "perm-then-cancel" {
                        let r = acp::RequestPermissionRequest::new(
                            sid.clone(),
                            acp::ToolCallUpdate::new("t9", acp::ToolCallUpdateFields::new()),
                            options(true),
                        );
                        let res = cx.send_request(r).block_task().await?;
                        say(text(format!("PERM:{}", outcome_name(&res.outcome))))?;
                        state.cancelled.notified().await;
                        stop = acp::StopReason::Cancelled;
                    } else if ask == "wait" {
                        say(text("working"))?;
                        state.cancelled.notified().await;
                        stop = acp::StopReason::Cancelled;
                    } else if ask == "fail" {
                        return responder
                            .respond_with_error(agent_client_protocol::Error::internal_error());
                    }
                    responder.respond(acp::PromptResponse::new(stop))
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
}

async fn start() -> (tempfile::TempDir, Arc<FakeState>, AcpConnection, Events) {
    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(FakeState::default());
    let (conn, events) = connect_to(fake_agent(state.clone()), ClientOptions::new(dir.path()))
        .await
        .expect("connect");
    (dir, state, conn, events)
}

/// Text the agent streamed so far, joined.
fn drain_text(events: &mut Events) -> String {
    let mut out = String::new();
    while let Ok(ev) = events.try_recv() {
        if let Event::Update {
            update: Update::AgentText(t),
            ..
        } = ev
        {
            out.push_str(&t);
        }
    }
    out
}

async fn ask(conn: &AcpConnection, session: &SessionId, text: &str) -> StopReason {
    tokio::time::timeout(
        Duration::from_secs(5),
        conn.prompt(session.clone(), vec![text.into()]),
    )
    .await
    .expect("prompt timed out")
    .expect("prompt failed")
}

fn writable(dir: &std::path::Path) -> ClientOptions {
    let mut o = ClientOptions::new(dir);
    o.allow_writes = true;
    o
}

/// Runs a prompt, answering write requests with `on_write`, and returns the
/// agent's text and the paths it asked to write.
async fn ask_with_writes(
    conn: &AcpConnection,
    events: &mut Events,
    session: &SessionId,
    text: &str,
    on_write: impl Fn(WriteRequest),
) -> (String, Vec<std::path::PathBuf>) {
    let turn = conn.prompt(session.clone(), vec![text.into()]);
    tokio::pin!(turn);
    let (mut said, mut paths) = (String::new(), Vec::new());
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            r = &mut turn => { r.expect("prompt failed"); break; }
            Some(ev) = events.recv() => match ev {
                Event::Write(w) => { paths.push(w.path.clone()); on_write(w); }
                Event::Update { update: Update::AgentText(t), .. } => said.push_str(&t),
                _ => {}
            },
            _ = &mut deadline => panic!("prompt timed out"),
        }
    }
    said.push_str(&drain_text(events));
    (said, paths)
}

#[tokio::test]
async fn initialize_reports_agent_and_offers_fs_only() {
    let (_d, state, conn, _events) = start().await;
    let info = conn.info();
    assert_eq!(info.name.as_deref(), Some("fake-agent"));
    assert_eq!(info.version.as_deref(), Some("9.9.9"));
    assert!(info.can_load_sessions);
    let caps = state.client_caps.lock().unwrap().clone().unwrap();
    assert!(caps.fs.read_text_file);
    // Writes are off unless the app turns them on.
    assert!(!caps.fs.write_text_file);
    assert!(!caps.terminal);
}

#[tokio::test]
async fn new_session_passes_mcp_servers_and_cwd() {
    let (dir, state, conn, _events) = start().await;
    let servers = vec![
        McpServerSpec::Stdio {
            name: "mindmirror".into(),
            command: "/usr/local/bin/mindmirror".into(),
            args: vec!["mcp".into()],
            env: [("MM_SOCKET".to_string(), "/tmp/mm.sock".to_string())].into(),
        },
        McpServerSpec::Http {
            name: "docs".into(),
            url: "https://example.com/mcp".into(),
            headers: [("Authorization".to_string(), "Bearer x".to_string())].into(),
        },
    ];
    let s1 = conn
        .new_session(NewSession {
            cwd: None,
            mcp_servers: servers,
            meta: serde_json::json!({"claudeCode": {"options": {"allowedTools": ["mcp__mindmirror__ui_show"]}}})
                .as_object()
                .cloned(),
        })
        .await
        .unwrap();
    let s2 = conn.new_session(NewSession::default()).await.unwrap();
    assert_eq!((s1.0.as_str(), s2.0.as_str()), ("s1", "s2"));

    let sessions = state.sessions.lock().unwrap();
    assert_eq!(sessions[0].cwd, dir.path().canonicalize().unwrap());
    let json = serde_json::to_value(&sessions[0].mcp_servers).unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            {"name": "mindmirror", "command": "/usr/local/bin/mindmirror", "args": ["mcp"],
             "env": [{"name": "MM_SOCKET", "value": "/tmp/mm.sock"}]},
            {"type": "http", "name": "docs", "url": "https://example.com/mcp",
             "headers": [{"name": "Authorization", "value": "Bearer x"}]}
        ])
    );
    assert_eq!(
        serde_json::to_value(&sessions[0].meta).unwrap(),
        serde_json::json!({"claudeCode": {"options": {"allowedTools": ["mcp__mindmirror__ui_show"]}}}),
        "the session's _meta goes out as given"
    );
    assert!(sessions[1].mcp_servers.is_empty());
    assert!(sessions[1].meta.is_none());
}

#[tokio::test]
async fn load_session_replays_before_it_resolves_and_reports_a_lost_session() {
    let (_dir, _state, conn, mut events) = start().await;
    assert!(conn.info().can_load_sessions);
    let s = SessionId("s7".into());
    conn.load_session(s.clone(), NewSession::default())
        .await
        .expect("loaded");
    // The replay is already on the stream when the load resolves.
    let mut replayed = None;
    while let Ok(ev) = events.try_recv() {
        if let Event::Update {
            session,
            update: Update::AgentText(t),
        } = ev
        {
            replayed = Some((session, t));
        }
    }
    assert_eq!(replayed, Some((s.clone(), "earlier answer".to_owned())));
    // The session takes prompts again.
    assert_eq!(ask(&conn, &s, "hello").await, StopReason::EndTurn);
    // A session the agent no longer has is an error, not a hang.
    let gone = conn
        .load_session(SessionId("gone".into()), NewSession::default())
        .await;
    assert!(gone.is_err(), "{gone:?}");
}

#[tokio::test]
async fn close_session_asks_the_agent_when_it_says_it_can() {
    let (_dir, state, conn, _events) = start().await;
    assert!(conn.info().can_close_sessions);
    let s = conn.new_session(NewSession::default()).await.unwrap();
    conn.close_session(s.clone()).await.expect("closed");
    assert_eq!(*state.closed.lock().unwrap(), vec![s.0]);
}

#[tokio::test]
async fn prompt_streams_updates_before_it_resolves() {
    let (_d, _s, conn, mut events) = start().await;
    let session = conn.new_session(NewSession::default()).await.unwrap();
    assert_eq!(ask(&conn, &session, "hello").await, StopReason::EndTurn);

    let mut got = Vec::new();
    while let Ok(ev) = events.try_recv() {
        if let Event::Update { session: s, update } = ev {
            assert_eq!(s, session);
            got.push(update);
        }
    }
    assert_eq!(got.len(), 5, "{got:#?}");
    assert_eq!(got[0], Update::AgentText("Hel".into()));
    assert_eq!(got[2], Update::AgentText("world".into()));
    match &got[3] {
        Update::ToolCall(c) => {
            assert_eq!(
                (c.id.as_str(), c.title.as_str(), c.kind.as_str()),
                ("t1", "Read notes.md", "read")
            );
            assert_eq!(c.status, ToolStatus::InProgress);
            assert_eq!(
                c.locations,
                vec![std::path::PathBuf::from("/notes/notes.md")]
            );
        }
        other => panic!("expected a tool call, got {other:?}"),
    }
    match &got[4] {
        Update::ToolCallUpdate(p) => {
            assert_eq!(p.id, "t1");
            assert_eq!(p.status, Some(ToolStatus::Completed));
            assert_eq!(p.title, None);
        }
        other => panic!("expected a tool call update, got {other:?}"),
    }
}

#[tokio::test]
async fn prompt_error_is_reported() {
    let (_d, _s, conn, _events) = start().await;
    let session = conn.new_session(NewSession::default()).await.unwrap();
    let err = conn.prompt(session, vec!["fail".into()]).await.unwrap_err();
    assert!(matches!(err, Error::Agent(_)), "{err:?}");
}

#[tokio::test]
async fn file_reads_stay_in_the_working_folder() {
    let (dir, _s, conn, mut events) = start().await;
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("note.md"), "one\ntwo\nthree\n").unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "nope").unwrap();
    let session = conn.new_session(NewSession::default()).await.unwrap();

    ask(
        &conn,
        &session,
        &format!("read:{}", root.join("note.md").display()),
    )
    .await;
    assert_eq!(drain_text(&mut events), "OK:one\ntwo\nthree\n");

    ask(
        &conn,
        &session,
        &format!("read:{}#2", root.join("note.md").display()),
    )
    .await;
    assert_eq!(drain_text(&mut events), "OK:two\n");

    ask(
        &conn,
        &session,
        &format!("read:{}", root.join("missing.md").display()),
    )
    .await;
    assert!(drain_text(&mut events).starts_with("ERR:"));

    ask(
        &conn,
        &session,
        &format!("read:{}", outside.path().join("secret.txt").display()),
    )
    .await;
    assert!(drain_text(&mut events).starts_with("ERR:"));

    ask(
        &conn,
        &session,
        &format!("read:{}/../{}", root.display(), "x"),
    )
    .await;
    assert!(drain_text(&mut events).starts_with("ERR:"));
}

#[tokio::test]
async fn writes_are_off_by_default() {
    let (dir, _s, conn, mut events) = start().await;
    let session = conn.new_session(NewSession::default()).await.unwrap();
    let target = dir.path().join("a.md");
    let (said, asked) = ask_with_writes(
        &conn,
        &mut events,
        &session,
        &format!("write:{}|x", target.display()),
        |_| panic!("no write should reach the app"),
    )
    .await;
    assert!(said.starts_with("ERR:"), "{said}");
    assert!(asked.is_empty());
    assert!(!target.exists());
}

#[tokio::test]
async fn writes_go_to_the_app_and_nothing_is_written_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (conn, mut events) = connect_to(fake_agent(Arc::default()), writable(&root))
        .await
        .unwrap();
    let session = conn.new_session(NewSession::default()).await.unwrap();
    std::fs::write(root.join("note.md"), "my words").unwrap();

    // The app refuses: the note is untouched and the agent hears it failed.
    let (said, asked) = ask_with_writes(
        &conn,
        &mut events,
        &session,
        &format!("write:{}|overwritten", root.join("note.md").display()),
        |w| w.refuse("you pressed Discard"),
    )
    .await;
    assert_eq!(asked, vec![root.join("note.md")]);
    assert!(said.contains("you pressed Discard"), "{said}");
    assert_eq!(
        std::fs::read_to_string(root.join("note.md")).unwrap(),
        "my words"
    );

    // The app ignores it (drops the request): also refused.
    let (said, _) = ask_with_writes(
        &conn,
        &mut events,
        &session,
        &format!("write:{}|x", root.join("note.md").display()),
        drop,
    )
    .await;
    assert!(said.starts_with("ERR:"), "{said}");
    assert_eq!(
        std::fs::read_to_string(root.join("note.md")).unwrap(),
        "my words"
    );

    // The app applies it itself (here, to a new file that is not a note).
    let (said, _) = ask_with_writes(
        &conn,
        &mut events,
        &session,
        &format!("write:{}|kept", root.join("new/answer.md").display()),
        |w| {
            assert_eq!(w.content, "kept");
            std::fs::create_dir_all(w.path.parent().unwrap()).unwrap();
            std::fs::write(&w.path, &w.content).unwrap();
            w.done()
        },
    )
    .await;
    assert_eq!(said, "OK");
    assert_eq!(
        std::fs::read_to_string(root.join("new/answer.md")).unwrap(),
        "kept"
    );
}

#[tokio::test]
async fn writes_outside_the_folder_never_reach_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, mut events) = connect_to(fake_agent(Arc::default()), writable(dir.path()))
        .await
        .unwrap();
    let session = conn.new_session(NewSession::default()).await.unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "nope").unwrap();
    for target in [
        outside.path().join("secret.txt").display().to_string(),
        format!(
            "{}/../{}/secret.txt",
            dir.path().display(),
            outside.path().file_name().unwrap().to_string_lossy()
        ),
    ] {
        let (said, asked) = ask_with_writes(
            &conn,
            &mut events,
            &session,
            &format!("write:{target}|pwned"),
            WriteRequest::done,
        )
        .await;
        assert!(said.starts_with("ERR:"), "{said}");
        assert!(asked.is_empty());
    }
    assert_eq!(
        std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
        "nope"
    );
}

/// Runs a prompt while answering permission requests with `answer`, and
/// returns what the fake agent saw.
async fn permission_round(
    text: &str,
    answer: impl Fn(PermissionRequest) + Send + 'static,
) -> (String, Vec<PermissionChoice>) {
    let (_d, _s, conn, mut events) = start().await;
    let session = conn.new_session(NewSession::default()).await.unwrap();
    let mut seen = Vec::new();
    let mut said = String::new();
    let turn = ask(&conn, &session, text);
    tokio::pin!(turn);
    loop {
        tokio::select! {
            _ = &mut turn => break,
            Some(ev) = events.recv() => match ev {
                Event::Permission(req) => {
                    assert_eq!(req.session, session);
                    assert_eq!(req.tool_call.id, "t9");
                    seen = req.options.clone();
                    answer(req);
                }
                Event::Update { update: Update::AgentText(t), .. } => said.push_str(&t),
                _ => {}
            }
        }
    }
    said.push_str(&drain_text(&mut events));
    (said, seen)
}

#[tokio::test]
async fn permission_allow_once_reaches_the_agent() {
    let (said, seen) =
        permission_round("perm", |r| r.respond_with_kind(PermissionKind::AllowOnce)).await;
    assert_eq!(said, "PERM:allow-once");
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[2].kind, PermissionKind::RejectOnce);
}

#[tokio::test]
async fn permission_select_by_id() {
    let (said, _) = permission_round("perm", |r| {
        r.respond(PermissionDecision::Select("allow-always".into()))
    })
    .await;
    assert_eq!(said, "PERM:allow-always");
}

#[tokio::test]
async fn permission_dropped_is_denied() {
    let (said, _) = permission_round("perm", drop).await;
    assert_eq!(said, "PERM:reject");
}

#[tokio::test]
async fn permission_unknown_option_is_denied() {
    let (said, _) = permission_round("perm", |r| {
        r.respond(PermissionDecision::Select("nope".into()))
    })
    .await;
    assert_eq!(said, "PERM:reject");
}

#[tokio::test]
async fn permission_deny_without_reject_option_cancels() {
    let (said, _) = permission_round("perm-noreject", |r| r.deny()).await;
    assert_eq!(said, "PERM:cancelled");
}

#[tokio::test]
async fn permission_with_no_listener_is_denied() {
    let (_d, _s, conn, events) = start().await;
    drop(events);
    let session = conn.new_session(NewSession::default()).await.unwrap();
    // Nobody reads events: the request is dropped at once and denied, and the
    // turn still finishes.
    assert_eq!(ask(&conn, &session, "perm").await, StopReason::EndTurn);
}

#[tokio::test]
async fn cancel_stops_the_turn() {
    let (_d, _s, conn, mut events) = start().await;
    let session = conn.new_session(NewSession::default()).await.unwrap();
    let turn = conn.prompt(session.clone(), vec!["wait".into()]);
    tokio::pin!(turn);
    // Wait until the agent is working, then cancel.
    tokio::select! {
        _ = &mut turn => panic!("turn ended before cancel"),
        Some(Event::Update { update: Update::AgentText(t), .. }) = events.recv() => {
            assert_eq!(t, "working");
        }
    }
    conn.cancel(session).await.unwrap();
    let stop = tokio::time::timeout(Duration::from_secs(5), turn)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stop, StopReason::Cancelled);
}

#[tokio::test]
async fn cancel_answers_open_permission_requests_as_cancelled() {
    let (_d, _s, conn, mut events) = start().await;
    let session = conn.new_session(NewSession::default()).await.unwrap();
    let turn = conn.prompt(session.clone(), vec!["perm-then-cancel".into()]);
    tokio::pin!(turn);
    let mut held = None;
    let mut said = String::new();
    loop {
        tokio::select! {
            stop = &mut turn => {
                assert_eq!(stop.unwrap(), StopReason::Cancelled);
                break;
            }
            Some(ev) = events.recv() => match ev {
                // The app is still deciding when the user presses cancel.
                Event::Permission(req) => {
                    held = Some(req);
                    conn.cancel(session.clone()).await.unwrap();
                }
                Event::Update { update: Update::AgentText(t), .. } => said.push_str(&t),
                _ => {}
            }
        }
    }
    said.push_str(&drain_text(&mut events));
    assert_eq!(said, "PERM:cancelled");
    drop(held); // a late answer changes nothing
}

#[tokio::test]
async fn shutdown_ends_with_a_clean_closed_event() {
    let (_d, _s, conn, mut events) = start().await;
    conn.shutdown().await;
    let mut closed = false;
    while let Ok(ev) = events.try_recv() {
        if let Event::Closed { error } = ev {
            assert_eq!(error, None);
            closed = true;
        }
    }
    assert!(closed);
}

#[tokio::test]
async fn missing_program_fails_to_connect() {
    let dir = tempfile::tempdir().unwrap();
    let err = connect(
        &AgentCommand::new("/nonexistent/agent"),
        ClientOptions::new(dir.path()),
    )
    .await
    .err()
    .expect("should fail");
    assert!(
        matches!(err, Error::Spawn(_) | Error::Agent(_) | Error::Closed),
        "{err:?}"
    );
}

#[tokio::test]
async fn agent_that_exits_at_once_fails_to_connect() {
    let dir = tempfile::tempdir().unwrap();
    let cmd = AgentCommand::new("sh").args(["-c", "echo boom >&2; exit 3"]);
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        connect(&cmd, ClientOptions::new(dir.path())),
    )
    .await
    .expect("connect hung");
    assert!(result.is_err());
}

#[tokio::test]
async fn missing_working_folder_fails_to_connect() {
    let state = Arc::new(FakeState::default());
    let err = connect_to(fake_agent(state), ClientOptions::new("/nonexistent/notes"))
        .await
        .err()
        .expect("should fail");
    assert!(matches!(err, Error::Spawn(_)));
}
