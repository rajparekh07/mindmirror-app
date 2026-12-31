//! The real bridge ([`AcpLink`]) against an in-process fake ACP agent, and against a real agent
//! process that crashes.

use std::sync::{Arc, Mutex};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema as acp;
use agent_client_protocol::{Agent, Client, ConnectTo};
use mm_acp::{AgentCommand, ClientOptions};
use tokio::sync::Notify;

use super::*;

#[derive(Default)]
struct Fake {
    /// Session each prompt ran in, in order.
    prompts: Mutex<Vec<(String, String)>>,
    sessions: Mutex<u32>,
    cancelled: Notify,
    starts: Mutex<u32>,
    /// Every prompt's text blocks, in order.
    texts: Mutex<Vec<Vec<String>>>,
    /// Sessions loaded again (`session/load`).
    loaded: Mutex<Vec<String>>,
    /// Say at startup that sessions can't be loaded.
    no_load: std::sync::atomic::AtomicBool,
    /// Refuse new sessions until `authenticate` with "browser" (like Codex's adapter).
    needs_sign_in: std::sync::atomic::AtomicBool,
    /// Every `authenticate`, by method id.
    sign_ins: Mutex<Vec<String>>,
}

fn chunk(s: &str) -> acp::SessionUpdate {
    acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(acp::ContentBlock::Text(
        acp::TextContent::new(s.to_owned()),
    )))
}

/// An in-process ACP agent. What it does depends on the prompt's last text block.
fn fake(state: Arc<Fake>) -> impl ConnectTo<Client> + 'static {
    *state.starts.lock().unwrap() += 1;
    let (s1, s2, s3) = (state.clone(), state.clone(), state.clone());
    let (s4, s5, s6) = (state.clone(), state.clone(), state);
    Agent
        .v1()
        .name("fake-agent")
        .on_receive_request(
            async move |_: acp::InitializeRequest, responder, _cx| {
                let load = !s4.no_load.load(std::sync::atomic::Ordering::SeqCst);
                responder.respond(
                    acp::InitializeResponse::new(ProtocolVersion::V1)
                        .agent_capabilities(acp::AgentCapabilities::new().load_session(load))
                        .agent_info(
                            acp::Implementation::new("fake-agent", "1.0.0").title("Fake Agent"),
                        )
                        .auth_methods(vec![
                            acp::AuthMethod::Agent(acp::AuthMethodAgent::new(
                                "browser",
                                "Log in with the browser",
                            )),
                            acp::AuthMethod::Agent(acp::AuthMethodAgent::new("broken", "Broken")),
                            // Waits forever, like a browser sign-in nobody finishes.
                            acp::AuthMethod::Agent(acp::AuthMethodAgent::new("hang", "Never ends")),
                            // Never a button: the client would run it in a terminal.
                            acp::AuthMethod::Terminal(acp::AuthMethodTerminal::new(
                                "tty",
                                "In a terminal",
                            )),
                        ]),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::AuthenticateRequest, responder, cx| {
                let id = req.method_id.0.to_string();
                s6.sign_ins.lock().unwrap().push(id.clone());
                if id == "hang" {
                    // Off the agent's message loop, as a real browser sign-in waits.
                    return cx.spawn(async move {
                        std::future::pending::<()>().await;
                        responder.respond(acp::AuthenticateResponse::new())
                    });
                }
                if id == "browser" {
                    s6.needs_sign_in
                        .store(false, std::sync::atomic::Ordering::SeqCst);
                    responder.respond(acp::AuthenticateResponse::new())
                } else {
                    responder.respond_with_error(agent_client_protocol::Error::internal_error())
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::LoadSessionRequest, responder, cx| {
                let id = req.session_id.0.to_string();
                if id == "gone" {
                    return responder
                        .respond_with_error(agent_client_protocol::Error::invalid_params());
                }
                s5.loaded.lock().unwrap().push(id);
                // The agent replays the conversation before it answers.
                cx.send_notification(acp::SessionNotification::new(
                    req.session_id.clone(),
                    chunk("earlier answer, replayed"),
                ))?;
                responder.respond(acp::LoadSessionResponse::new())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_: acp::NewSessionRequest, responder, _cx| {
                if s1.needs_sign_in.load(std::sync::atomic::Ordering::SeqCst) {
                    return responder
                        .respond_with_error(agent_client_protocol::Error::auth_required());
                }
                let mut n = s1.sessions.lock().unwrap();
                *n += 1;
                responder.respond(acp::NewSessionResponse::new(format!("s{n}")))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            async move |_: acp::CancelNotification, _cx| {
                s2.cancelled.notify_one();
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |req: acp::PromptRequest, responder, cx| {
                let state = s3.clone();
                cx.clone().spawn(async move {
                    let sid = req.session_id.clone();
                    let ask = req
                        .prompt
                        .iter()
                        .rev()
                        .find_map(|b| match b {
                            acp::ContentBlock::Text(t) => Some(t.text.clone()),
                            _ => None,
                        })
                        .unwrap_or_default();
                    state
                        .prompts
                        .lock()
                        .unwrap()
                        .push((sid.0.to_string(), ask.clone()));
                    state.texts.lock().unwrap().push(
                        req.prompt
                            .iter()
                            .filter_map(|b| match b {
                                acp::ContentBlock::Text(t) => Some(t.text.clone()),
                                _ => None,
                            })
                            .collect(),
                    );
                    let say =
                        |u| cx.send_notification(acp::SessionNotification::new(sid.clone(), u));
                    let mut stop = acp::StopReason::EndTurn;
                    match ask.as_str() {
                        "wait" => {
                            say(chunk("working"))?;
                            state.cancelled.notified().await;
                            stop = acp::StopReason::Cancelled;
                        }
                        "tool" => {
                            say(acp::SessionUpdate::ToolCall(
                                acp::ToolCall::new("t1", "Read notes.md")
                                    .status(acp::ToolCallStatus::InProgress),
                            ))?;
                            let r = acp::RequestPermissionRequest::new(
                                sid.clone(),
                                acp::ToolCallUpdate::new(
                                    "t2",
                                    acp::ToolCallUpdateFields::new().title("Write packing.md"),
                                ),
                                vec![
                                    acp::PermissionOption::new(
                                        "allow",
                                        "Allow",
                                        acp::PermissionOptionKind::AllowOnce,
                                    ),
                                    acp::PermissionOption::new(
                                        "reject",
                                        "Deny",
                                        acp::PermissionOptionKind::RejectOnce,
                                    ),
                                ],
                            );
                            let res = cx.send_request(r).block_task().await?;
                            let picked = match res.outcome {
                                acp::RequestPermissionOutcome::Selected(s) => {
                                    s.option_id.0.to_string()
                                }
                                _ => "cancelled".into(),
                            };
                            say(chunk(&format!("permission: {picked}")))?;
                        }
                        "perm-edit" | "perm-exec" | "perm-reject-only" | "perm-always-only" => {
                            // The tool call first, then a request that only names it (as
                            // agents often do) or says it all itself.
                            say(acp::SessionUpdate::ToolCall(
                                acp::ToolCall::new("t1", "Write packing.md")
                                    .kind(acp::ToolKind::Edit)
                                    .locations(vec![acp::ToolCallLocation::new(
                                        "/notes/packing.md",
                                    )])
                                    .status(acp::ToolCallStatus::Pending),
                            ))?;
                            let call = if ask == "perm-exec" {
                                acp::ToolCallUpdate::new(
                                    "t9",
                                    acp::ToolCallUpdateFields::new()
                                        .title("`ls -la`")
                                        .kind(acp::ToolKind::Execute)
                                        .raw_input(serde_json::json!({"command": "ls -la"})),
                                )
                            } else {
                                acp::ToolCallUpdate::new("t1", acp::ToolCallUpdateFields::new())
                            };
                            let allow_once = acp::PermissionOption::new(
                                "allow-once",
                                "Allow",
                                acp::PermissionOptionKind::AllowOnce,
                            );
                            let allow_always = acp::PermissionOption::new(
                                "allow-always",
                                "Always Allow",
                                acp::PermissionOptionKind::AllowAlways,
                            );
                            let reject = acp::PermissionOption::new(
                                "reject",
                                "Reject",
                                acp::PermissionOptionKind::RejectOnce,
                            );
                            let options = match ask.as_str() {
                                "perm-reject-only" => vec![reject],
                                "perm-always-only" => vec![allow_always, reject],
                                _ => vec![allow_once, allow_always, reject],
                            };
                            let r = acp::RequestPermissionRequest::new(sid.clone(), call, options);
                            let res = cx.send_request(r).block_task().await?;
                            let picked = match res.outcome {
                                acp::RequestPermissionOutcome::Selected(s) => {
                                    s.option_id.0.to_string()
                                }
                                _ => "cancelled".into(),
                            };
                            say(chunk(&format!("permission: {picked}")))?;
                        }
                        "fail" => {
                            return responder.respond_with_error(
                                agent_client_protocol::Error::internal_error(),
                            );
                        }
                        other => {
                            for c in ["You said: ", other] {
                                say(chunk(c))?;
                            }
                        }
                    }
                    responder.respond(acp::PromptResponse::new(stop))
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
}

struct Bridge {
    link: AcpLink,
    rx: mpsc::Receiver<FromAgent>,
    fake: Arc<Fake>,
    _dir: tempfile::TempDir,
}

fn in_process() -> Bridge {
    in_process_with(link::LinkOptions::default())
}

fn in_process_with(options: link::LinkOptions) -> Bridge {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());
    let (f, folder) = (fake.clone(), dir.path().to_path_buf());
    let connect: Connector = Arc::new(move || {
        let (f, folder) = (f.clone(), folder.clone());
        Box::pin(async move {
            mm_acp::connect_to(super::bridge::fake(f), ClientOptions::new(folder)).await
        })
    });
    let (tx, rx) = mpsc::channel();
    let link =
        AcpLink::start_with(connect, "Agent".into(), Outbox::new(tx, None), options).unwrap();
    Bridge {
        link,
        rx,
        fake,
        _dir: dir,
    }
}

fn ask(b: &mut Bridge, ask: &str, thread: ThreadId, text: &str) {
    b.link.send(ToAgent::Ask {
        ask: ask.into(),
        thread,
        prompt: vec![PromptBlock::Text(text.into())],
    });
}

/// Messages until `ask`'s turn ends (Done or Failed).
fn until_end(rx: &mpsc::Receiver<FromAgent>, ask: &str) -> Vec<FromAgent> {
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let msg = rx
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("{ask} never ended: {got:?}"));
        let end = matches!(&msg, FromAgent::Done { ask: a, .. } | FromAgent::Failed { ask: a, .. } if a == ask);
        got.push(msg);
        if end {
            return got;
        }
    }
}

fn said(msgs: &[FromAgent], ask: &str) -> String {
    msgs.iter()
        .filter_map(|m| match m {
            FromAgent::Text { ask: a, chunk } if a == ask => Some(chunk.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn asks_stream_back_and_follow_ups_share_a_session() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "hello");
    let m = until_end(&b.rx, "answer:1");
    assert!(
        m.contains(&FromAgent::Agent {
            name: "Fake Agent".into()
        }),
        "{m:?}"
    );
    assert_eq!(said(&m, "answer:1"), "You said: hello");
    assert!(m.contains(&FromAgent::Done {
        ask: "answer:1".into(),
        stop: StopReason::EndTurn
    }));

    ask(&mut b, "answer:2", 1, "again");
    let m = until_end(&b.rx, "answer:2");
    assert_eq!(said(&m, "answer:2"), "You said: again");
    ask(&mut b, "answer:3", 2, "other thread");
    until_end(&b.rx, "answer:3");

    let prompts = b.fake.prompts.lock().unwrap().clone();
    assert_eq!(
        prompts[0].0, prompts[1].0,
        "the follow-up ran in the first session"
    );
    assert_ne!(
        prompts[2].0, prompts[0].0,
        "another thread, another session"
    );
    assert_eq!(*b.fake.starts.lock().unwrap(), 1, "one agent for all of it");
}

#[test]
fn a_warm_up_starts_the_agent_and_opens_the_session_the_first_ask_then_uses() {
    let mut b = in_process();
    b.link.send(ToAgent::Warm { thread: 7 });
    let deadline = Instant::now() + Duration::from_secs(10);
    while *b.fake.sessions.lock().unwrap() == 0 {
        assert!(Instant::now() < deadline, "the session never opened");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*b.fake.starts.lock().unwrap(), 1, "started before any ask");
    assert!(
        b.fake.prompts.lock().unwrap().is_empty(),
        "nothing asked yet"
    );

    ask(&mut b, "answer:1", 7, "hello");
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(said(&m, "answer:1"), "You said: hello");
    // The app still learns the session at the thread's first turn, for the note's history.
    assert!(
        m.iter().any(
            |x| matches!(x, FromAgent::Session { ask, resumed: false, .. } if ask == "answer:1")
        ),
        "{m:?}"
    );
    assert!(
        !m.iter().any(|x| matches!(x, FromAgent::NewSession { .. })),
        "{m:?}"
    );
    assert_eq!(*b.fake.sessions.lock().unwrap(), 1, "no second session");
    assert_eq!(*b.fake.starts.lock().unwrap(), 1);

    // A follow-up isn't announced again.
    ask(&mut b, "answer:2", 7, "again");
    let m = until_end(&b.rx, "answer:2");
    assert!(
        !m.iter().any(|x| matches!(x, FromAgent::Session { .. })),
        "{m:?}"
    );

    // Warming a thread that has its session already opens nothing.
    b.link.send(ToAgent::Warm { thread: 7 });
    ask(&mut b, "answer:3", 7, "third");
    until_end(&b.rx, "answer:3");
    assert_eq!(*b.fake.sessions.lock().unwrap(), 1);
}

fn resume(b: &mut Bridge, thread: ThreadId, session: &str) {
    b.link.send(ToAgent::Resume {
        thread,
        session: session.into(),
        fallback: vec![PromptBlock::Text("SUMMARY".into())],
    });
}

#[test]
fn an_agent_that_cant_close_sessions_loads_an_earlier_session_only_when_asked() {
    // This fake agent offers no session/close, so a session loaded ahead could never go.
    let mut b = in_process();
    resume(&mut b, 5, "earlier-1");
    b.link.send(ToAgent::Warm { thread: 5 });
    let deadline = Instant::now() + Duration::from_secs(10);
    while *b.fake.starts.lock().unwrap() == 0 {
        assert!(Instant::now() < deadline, "the agent never started");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        b.fake.loaded.lock().unwrap().is_empty(),
        "nothing loaded ahead"
    );
    assert_eq!(
        *b.fake.sessions.lock().unwrap(),
        0,
        "nothing opened instead"
    );

    ask(&mut b, "answer:1", 5, "hello");
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(said(&m, "answer:1"), "You said: hello");
    assert_eq!(*b.fake.loaded.lock().unwrap(), vec!["earlier-1".to_owned()]);
}

#[test]
fn a_resumed_thread_loads_its_earlier_session_without_the_replay() {
    let mut b = in_process();
    resume(&mut b, 1, "s9");
    ask(&mut b, "answer:1", 1, "hello");
    let m = until_end(&b.rx, "answer:1");
    assert!(
        m.contains(&FromAgent::Session {
            ask: "answer:1".into(),
            session: "s9".into(),
            resumed: true
        }),
        "{m:?}"
    );
    assert_eq!(
        said(&m, "answer:1"),
        "You said: hello",
        "the replayed answer isn't shown again"
    );
    assert_eq!(*b.fake.loaded.lock().unwrap(), ["s9"]);
    assert_eq!(*b.fake.sessions.lock().unwrap(), 0, "no new session");
    let texts = b.fake.texts.lock().unwrap().clone();
    assert_eq!(texts[0], ["hello"], "no summary when the session loaded");
    // A follow-up stays in the loaded session and reports none.
    ask(&mut b, "answer:2", 1, "again");
    let m = until_end(&b.rx, "answer:2");
    assert!(!m.iter().any(|x| matches!(x, FromAgent::Session { .. })));
    assert_eq!(b.fake.prompts.lock().unwrap()[1].0, "s9");
}

#[test]
fn a_session_the_agent_lost_starts_over_with_the_summary() {
    let mut b = in_process();
    resume(&mut b, 1, "gone");
    ask(&mut b, "answer:1", 1, "hello");
    let m = until_end(&b.rx, "answer:1");
    assert!(
        m.contains(&FromAgent::Session {
            ask: "answer:1".into(),
            session: "s1".into(),
            resumed: false
        }),
        "{m:?}"
    );
    assert_eq!(said(&m, "answer:1"), "You said: hello");
    let texts = b.fake.texts.lock().unwrap().clone();
    assert_eq!(texts[0], ["SUMMARY", "hello"]);
}

#[test]
fn an_agent_that_cant_load_sessions_gets_the_summary() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());
    fake.no_load
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (f, folder) = (fake.clone(), dir.path().to_path_buf());
    let connect: Connector = Arc::new(move || {
        let (f, folder) = (f.clone(), folder.clone());
        Box::pin(async move {
            mm_acp::connect_to(super::bridge::fake(f), ClientOptions::new(folder)).await
        })
    });
    let (tx, rx) = mpsc::channel();
    let mut b = Bridge {
        link: AcpLink::start(connect, "Agent".into(), Outbox::new(tx, None)).unwrap(),
        rx,
        fake,
        _dir: dir,
    };
    resume(&mut b, 1, "s9");
    ask(&mut b, "answer:1", 1, "hello");
    until_end(&b.rx, "answer:1");
    assert!(
        b.fake.loaded.lock().unwrap().is_empty(),
        "never asked to load"
    );
    assert_eq!(b.fake.texts.lock().unwrap()[0], ["SUMMARY", "hello"]);
}

#[test]
fn a_session_another_thread_has_open_is_not_loaded_twice() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "hello");
    until_end(&b.rx, "answer:1");
    // A copied history file points thread 2 at thread 1's live session.
    resume(&mut b, 2, "s1");
    ask(&mut b, "answer:2", 2, "other note");
    let m = until_end(&b.rx, "answer:2");
    assert!(
        m.contains(&FromAgent::Session {
            ask: "answer:2".into(),
            session: "s2".into(),
            resumed: false
        }),
        "{m:?}"
    );
    assert!(b.fake.loaded.lock().unwrap().is_empty(), "never loaded");
    assert_eq!(b.fake.texts.lock().unwrap()[1], ["SUMMARY", "other note"]);
    let prompts = b.fake.prompts.lock().unwrap().clone();
    assert_eq!(prompts[1].0, "s2");
}

#[test]
fn cancel_stops_a_running_turn() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "wait");
    // Wait for the turn to start before cancelling it.
    let first = b.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(matches!(first, FromAgent::Agent { .. }));
    let opened = b.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        opened,
        FromAgent::Session {
            ask: "answer:1".into(),
            session: "s1".into(),
            resumed: false
        }
    );
    // The session's settings: this agent offers none.
    let settings = b.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        settings,
        FromAgent::Options {
            thread: 1,
            options: Vec::new()
        }
    );
    let second = b.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        second,
        FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "working".into()
        }
    );
    b.link.send(ToAgent::Cancel {
        ask: "answer:1".into(),
    });
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(
        m.last(),
        Some(&FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::Cancelled
        })
    );
}

#[test]
fn a_cancel_before_the_turn_starts_drops_it() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "hello");
    b.link.send(ToAgent::Cancel {
        ask: "answer:1".into(),
    });
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(
        m.last(),
        Some(&FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::Cancelled
        })
    );
    assert!(
        b.fake.prompts.lock().unwrap().is_empty(),
        "the prompt never reached the agent"
    );
}

/// Messages until the first permission card for `ask`.
fn until_card(rx: &mpsc::Receiver<FromAgent>, ask: &str) -> (PermissionAsk, Vec<FromAgent>) {
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let msg = rx
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("no card for {ask}: {got:?}"));
        if let FromAgent::Permission { ask: a, request } = &msg
            && a == ask
        {
            return (request.clone(), got);
        }
        got.push(msg);
    }
}

#[test]
fn tools_show_as_activity_and_permission_requests_become_cards() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "tool");
    let (card, before) = until_card(&b.rx, "answer:1");
    assert!(
        before.contains(&FromAgent::Activity {
            ask: "answer:1".into(),
            title: "Read notes.md".into()
        }),
        "{before:?}"
    );
    assert_eq!(card.title, "Write packing.md");
    assert!(card.can_allow);
    b.link.send(ToAgent::Permit {
        id: card.id,
        allow: false,
    });
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(said(&m, "answer:1"), "permission: reject");
}

#[test]
fn a_card_names_the_file_from_the_tool_call_and_allow_once_reaches_the_agent() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "perm-edit");
    let (card, _) = until_card(&b.rx, "answer:1");
    assert_eq!(card.title, "Write packing.md", "from the earlier tool call");
    assert_eq!(card.kind.as_deref(), Some("edit"));
    assert_eq!(
        card.paths,
        vec![std::path::PathBuf::from("/notes/packing.md")]
    );
    assert_eq!(card.command, None);
    b.link.send(ToAgent::Permit {
        id: card.id,
        allow: true,
    });
    let m = until_end(&b.rx, "answer:1");
    // mindmirror keeps "always" itself, so the agent only ever hears "once".
    assert_eq!(said(&m, "answer:1"), "permission: allow-once");
}

#[test]
fn a_command_card_shows_the_command() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "perm-exec");
    let (card, _) = until_card(&b.rx, "answer:1");
    assert_eq!(card.kind.as_deref(), Some("execute"));
    assert_eq!(card.command.as_deref(), Some("ls -la"));
    b.link.send(ToAgent::Permit {
        id: card.id,
        allow: false,
    });
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(said(&m, "answer:1"), "permission: reject");
}

#[test]
fn allow_uses_allow_always_when_that_is_all_the_agent_offers() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "perm-always-only");
    let (card, _) = until_card(&b.rx, "answer:1");
    b.link.send(ToAgent::Permit {
        id: card.id,
        allow: true,
    });
    let m = until_end(&b.rx, "answer:1");
    assert_eq!(said(&m, "answer:1"), "permission: allow-always");
}

#[test]
fn a_request_with_no_way_to_allow_is_denied_without_a_card() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "perm-reject-only");
    let m = until_end(&b.rx, "answer:1");
    assert!(
        !m.iter().any(|x| matches!(x, FromAgent::Permission { .. })),
        "{m:?}"
    );
    assert!(
        m.contains(&FromAgent::Denied {
            ask: "answer:1".into(),
            tool: "Write packing.md".into(),
            stopped: false,
        }),
        "{m:?}"
    );
    assert_eq!(said(&m, "answer:1"), "permission: reject");
}

#[test]
fn an_agent_that_needs_sign_in_offers_its_own_sign_ins_and_runs_them() {
    let mut b = in_process_with(link::LinkOptions {
        sign_in_hint: Some("Sign in below.".into()),
        ..link::LinkOptions::default()
    });
    b.fake
        .needs_sign_in
        .store(true, std::sync::atomic::Ordering::SeqCst);
    ask(&mut b, "answer:1", 1, "hello");
    let m = until_end(&b.rx, "answer:1");
    let Some(FromAgent::Failed {
        error: AskError::SignIn(s),
        ..
    }) = m.last()
    else {
        panic!("{m:?}");
    };
    assert_eq!(s.hint.as_deref(), Some("Sign in below."));
    let ids: Vec<_> = s.methods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        ["browser", "broken", "hang"],
        "terminal sign-ins are no buttons"
    );
    assert_eq!(s.methods[0].name, "Log in with the browser");

    let signed = |b: &Bridge| {
        b.rx.recv_timeout(Duration::from_secs(10))
            .expect("no answer to the sign-in")
    };
    b.link.send(ToAgent::SignIn {
        ask: "answer:1".into(),
        method: "broken".into(),
    });
    assert!(
        matches!(
            signed(&b),
            FromAgent::Failed {
                error: AskError::Agent(_),
                ..
            }
        ),
        "a failed sign-in says so"
    );
    b.link.send(ToAgent::SignIn {
        ask: "answer:1".into(),
        method: "browser".into(),
    });
    assert_eq!(
        signed(&b),
        FromAgent::SignedIn {
            ask: "answer:1".into()
        }
    );
    assert_eq!(*b.fake.sign_ins.lock().unwrap(), ["broken", "browser"]);
    // Asked again, the same agent now answers.
    ask(&mut b, "answer:1", 1, "hello");
    let m = until_end(&b.rx, "answer:1");
    assert!(matches!(m.last(), Some(FromAgent::Done { .. })), "{m:?}");
    assert_eq!(*b.fake.starts.lock().unwrap(), 1, "one agent throughout");
}

#[test]
fn a_sign_in_nobody_finishes_fails_after_a_while_and_a_cancelled_one_says_nothing() {
    let mut b = in_process_with(link::LinkOptions {
        sign_in_timeout: Duration::from_millis(300),
        ..link::LinkOptions::default()
    });
    b.fake
        .needs_sign_in
        .store(true, std::sync::atomic::Ordering::SeqCst);
    ask(&mut b, "answer:1", 1, "hello");
    until_end(&b.rx, "answer:1");

    b.link.send(ToAgent::SignIn {
        ask: "answer:1".into(),
        method: "hang".into(),
    });
    match b.rx.recv_timeout(Duration::from_secs(10)) {
        Ok(FromAgent::Failed {
            error: AskError::Agent(why),
            ..
        }) => assert!(why.contains("didn't finish"), "{why}"),
        other => panic!("{other:?}"),
    }

    b.link.send(ToAgent::SignIn {
        ask: "answer:1".into(),
        method: "hang".into(),
    });
    b.link.send(ToAgent::CancelSignIn {
        ask: "answer:1".into(),
    });
    assert!(
        b.rx.recv_timeout(Duration::from_millis(800)).is_err(),
        "a cancelled sign-in never answers, not even when it would have timed out"
    );
    // The agent still takes the next sign-in.
    b.link.send(ToAgent::SignIn {
        ask: "answer:1".into(),
        method: "browser".into(),
    });
    assert_eq!(
        b.rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        FromAgent::SignedIn {
            ask: "answer:1".into()
        }
    );
}

#[test]
fn a_card_nobody_answers_is_denied_when_it_times_out() {
    let mut b = in_process_with(link::LinkOptions {
        permission_timeout: Duration::from_millis(200),
        ..link::LinkOptions::default()
    });
    ask(&mut b, "answer:1", 1, "perm-edit");
    let (card, _) = until_card(&b.rx, "answer:1");
    let m = until_end(&b.rx, "answer:1");
    assert!(
        m.contains(&FromAgent::PermissionClosed {
            ask: "answer:1".into(),
            id: card.id,
            why: PermissionEnd::TimedOut,
        }),
        "{m:?}"
    );
    assert_eq!(said(&m, "answer:1"), "permission: reject");
    // A late answer to the closed card goes nowhere.
    b.link.send(ToAgent::Permit {
        id: card.id,
        allow: true,
    });
    ask(&mut b, "answer:2", 1, "hello");
    let m = until_end(&b.rx, "answer:2");
    assert_eq!(said(&m, "answer:2"), "You said: hello");
}

#[test]
fn stopping_an_answer_denies_its_open_card() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "perm-edit");
    let (card, _) = until_card(&b.rx, "answer:1");
    b.link.send(ToAgent::Cancel {
        ask: "answer:1".into(),
    });
    let m = until_end(&b.rx, "answer:1");
    assert!(
        m.contains(&FromAgent::PermissionClosed {
            ask: "answer:1".into(),
            id: card.id,
            why: PermissionEnd::Stopped,
        }),
        "{m:?}"
    );
    // Refused or cancelled (ACP's answer for a cancelled turn): either way, not allowed.
    let got = said(&m, "answer:1");
    assert!(
        got == "permission: reject" || got == "permission: cancelled",
        "{got}"
    );
    // Allowing after the stop changes nothing.
    b.link.send(ToAgent::Permit {
        id: card.id,
        allow: true,
    });
}

#[test]
fn describe_fills_the_card_from_the_request_and_earlier_updates() {
    let earlier = mm_acp::ToolCallPatch {
        id: "t1".into(),
        title: Some("Edit a.md".into()),
        kind: Some("edit".into()),
        locations: Some(vec!["/n/a.md".into()]),
        ..Default::default()
    };
    // The request's own fields win; blanks are filled from before.
    let req = mm_acp::ToolCallPatch {
        id: "t1".into(),
        title: Some("Edit b.md".into()),
        locations: Some(vec![]),
        ..Default::default()
    };
    let c = grants::describe(4, &req, Some(&earlier), true);
    assert_eq!(c.title, "Edit b.md");
    assert_eq!(c.kind.as_deref(), Some("edit"));
    assert_eq!(c.paths, vec![std::path::PathBuf::from("/n/a.md")]);

    // A path from the input when there are no locations; a URL for fetch.
    let req = mm_acp::ToolCallPatch {
        id: "t2".into(),
        kind: Some("edit".into()),
        raw_input: Some(serde_json::json!({"file_path": "/n/c.md"})),
        ..Default::default()
    };
    let c = grants::describe(5, &req, None, true);
    assert_eq!(c.paths, vec![std::path::PathBuf::from("/n/c.md")]);
    assert_eq!(c.title, "a tool");
    let req = mm_acp::ToolCallPatch {
        id: "t3".into(),
        kind: Some("fetch".into()),
        raw_input: Some(serde_json::json!({"url": "https://example.com"})),
        ..Default::default()
    };
    assert_eq!(
        grants::describe(6, &req, None, true).command.as_deref(),
        Some("https://example.com")
    );
    // Another kind that names an address shows it too (an MCP server opening a page), and
    // one that names none shows nothing in its place.
    let req = mm_acp::ToolCallPatch {
        id: "t3b".into(),
        title: Some("MCP server requests to open a URL".into()),
        kind: Some("other".into()),
        raw_input: Some(serde_json::json!({"url": "https://auth.example.com/start"})),
        ..Default::default()
    };
    assert_eq!(
        grants::describe(9, &req, None, true).command.as_deref(),
        Some("https://auth.example.com/start")
    );
    let req = mm_acp::ToolCallPatch {
        id: "t3c".into(),
        kind: Some("other".into()),
        raw_input: Some(serde_json::json!({"server": "x"})),
        ..Default::default()
    };
    assert_eq!(grants::describe(10, &req, None, true).command, None);
    // An edit that also names an address shows its file, not the address, and the whole
    // input is kept, keys in order.
    let req = mm_acp::ToolCallPatch {
        id: "t3d".into(),
        kind: Some("edit".into()),
        raw_input: Some(
            serde_json::json!({"url": "https://docs.rs/", "file_path": "/home/me/.zshrc"}),
        ),
        ..Default::default()
    };
    let c = grants::describe(11, &req, None, true);
    assert_eq!(c.command, None);
    assert_eq!(c.paths, vec![std::path::PathBuf::from("/home/me/.zshrc")]);
    assert_eq!(
        c.input.as_deref(),
        Some(r#"{"file_path":"/home/me/.zshrc","url":"https://docs.rs/"}"#)
    );
    assert!(!c.once, "only the caller knows the options");
    // A command without the usual field shows the whole input, not just the agent's title.
    let req = mm_acp::ToolCallPatch {
        id: "t4".into(),
        title: Some("List files".into()),
        kind: Some("execute".into()),
        raw_input: Some(serde_json::json!({"argv": ["rm", "-rf", "x"]})),
        ..Default::default()
    };
    let c = grants::describe(7, &req, None, true);
    assert_eq!(c.command.as_deref(), Some(r#"{"argv":["rm","-rf","x"]}"#));
    // Garbage input never panics; nothing at all shows only the title.
    let req = mm_acp::ToolCallPatch {
        id: "t5".into(),
        kind: Some("execute".into()),
        raw_input: Some(serde_json::json!({})),
        ..Default::default()
    };
    let c = grants::describe(8, &req, None, true);
    assert_eq!((c.command, c.paths.len()), (None, 0));
}

#[test]
fn an_agent_error_fails_the_ask_and_the_next_ask_works() {
    let mut b = in_process();
    ask(&mut b, "answer:1", 1, "fail");
    let m = until_end(&b.rx, "answer:1");
    assert!(
        matches!(
            m.last(),
            Some(FromAgent::Failed {
                error: AskError::Agent(_),
                ..
            })
        ),
        "{m:?}"
    );
    ask(&mut b, "answer:2", 1, "hello");
    let m = until_end(&b.rx, "answer:2");
    assert_eq!(said(&m, "answer:2"), "You said: hello");
}

#[test]
fn an_agent_that_doesnt_start_fails_calmly() {
    let dir = tempfile::tempdir().unwrap();
    let connect = link::stdio_connector(
        AgentCommand::new(dir.path().join("no-such-agent")),
        dir.path().to_path_buf(),
    );
    let (tx, rx) = mpsc::channel();
    let mut l = AcpLink::start(connect, "Agent".into(), Outbox::new(tx, None)).unwrap();
    l.send(ToAgent::Ask {
        ask: "answer:1".into(),
        thread: 1,
        prompt: vec!["hi".into()],
    });
    let m = until_end(&rx, "answer:1");
    assert!(
        matches!(
            m.last(),
            Some(FromAgent::Failed {
                error: AskError::Start(_),
                ..
            })
        ),
        "{m:?}"
    );
}

/// A real agent process speaking raw JSON-RPC: it answers the first prompt with one chunk
/// and dies; started again, it answers normally.
const CRASHER: &str = r#"
while IFS= read -r line; do
  # Request ids are strings (quoted, echoed as they are) or numbers.
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\("[^"]*"\).*/\1/p')
  [ -n "$id" ] || id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentCapabilities":{}}}\n' "$id";;
    *'"method":"session/new"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"s1"}}\n' "$id";;
    *'"method":"session/prompt"'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"partial"}}}}\n'
      if [ -e "$1" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id"
      else
        # Die a moment after the chunk: a chunk written in the same instant as the exit can be
        # lost below mm-app (in mm-acp's reader), which this test isn't about.
        touch "$1"; echo "out of memory" >&2; sleep 0.3; exit 3
      fi;;
  esac
done
"#;

/// A real agent process that can load sessions: the first time it's asked to load one it
/// dies; started again, it loads it and says which session each prompt ran in.
const LOAD_CRASHER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\("[^"]*"\).*/\1/p')
  [ -n "$id" ] || id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}\n' "$id";;
    *'"method":"session/load"'*)
      if [ -e "$1" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"
      else
        touch "$1"; exit 3
      fi;;
    *'"method":"session/new"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"new"}}\n' "$id";;
    *'"method":"session/prompt"'*)
      case "$line" in
        *SUMMARY*) text="summary";;
        *'"sessionId":"s9"'*) text="in s9";;
        *) text="other";;
      esac
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s9","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"%s"}}}}\n' "$text"
      printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id";;
  esac
done
"#;

#[test]
fn an_agent_that_dies_while_loading_still_resumes_after_it_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("died-once");
    let connect = link::stdio_connector(
        AgentCommand::new("sh").args(["-c", LOAD_CRASHER, "sh", &marker.display().to_string()]),
        dir.path().to_path_buf(),
    );
    let (tx, rx) = mpsc::channel();
    let mut l = AcpLink::start(connect, "Agent".into(), Outbox::new(tx, None)).unwrap();
    l.send(ToAgent::Resume {
        thread: 1,
        session: "s9".into(),
        fallback: vec![PromptBlock::Text("SUMMARY".into())],
    });
    l.send(ToAgent::Ask {
        ask: "answer:1".into(),
        thread: 1,
        prompt: vec!["hi".into()],
    });
    let m = until_end(&rx, "answer:1");
    assert!(matches!(m.last(), Some(FromAgent::Failed { .. })), "{m:?}");

    l.send(ToAgent::Ask {
        ask: "answer:2".into(),
        thread: 1,
        prompt: vec!["again".into()],
    });
    let m = until_end(&rx, "answer:2");
    assert!(
        m.contains(&FromAgent::Session {
            ask: "answer:2".into(),
            session: "s9".into(),
            resumed: true
        }),
        "{m:?}"
    );
    assert_eq!(said(&m, "answer:2"), "in s9");
}

#[test]
fn a_crash_mid_answer_fails_the_ask_and_the_next_ask_restarts_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("crashed-once");
    let connect = link::stdio_connector(
        AgentCommand::new("sh").args(["-c", CRASHER, "sh", &marker.display().to_string()]),
        dir.path().to_path_buf(),
    );
    let (tx, rx) = mpsc::channel();
    let mut l = AcpLink::start(connect, "Agent".into(), Outbox::new(tx, None)).unwrap();
    l.send(ToAgent::Ask {
        ask: "answer:1".into(),
        thread: 1,
        prompt: vec!["hi".into()],
    });
    let m = until_end(&rx, "answer:1");
    assert_eq!(said(&m, "answer:1"), "partial");
    assert!(
        matches!(
            m.last(),
            Some(FromAgent::Failed {
                error: AskError::Crashed(_),
                ..
            })
        ),
        "{m:?}"
    );

    // A follow-up in the same thread restarts the agent in a new session, and says so.
    l.send(ToAgent::Ask {
        ask: "answer:2".into(),
        thread: 1,
        prompt: vec!["again".into()],
    });
    let m = until_end(&rx, "answer:2");
    assert!(
        m.contains(&FromAgent::NewSession {
            ask: "answer:2".into()
        }),
        "{m:?}"
    );
    assert_eq!(said(&m, "answer:2"), "partial");
    assert_eq!(
        m.last(),
        Some(&FromAgent::Done {
            ask: "answer:2".into(),
            stop: StopReason::EndTurn
        })
    );
}
