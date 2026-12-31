//! mm-acp against the real Claude Code, through the `claude-agent-acp` adapter.
//!
//! These tests talk to a live model, so they only run when asked:
//!
//! ```sh
//! MM_ACP_CLAUDE_TEST=1 cargo test -p mm-acp --test claude_code -- --nocapture
//! ```
//!
//! Claude Code needs to be signed in (or `ANTHROPIC_API_KEY` set) in the
//! environment that runs the tests. `MM_ACP_CLAUDE_CMD` overrides how the
//! adapter is started, for example with a local install:
//! `MM_ACP_CLAUDE_CMD="node_modules/.bin/claude-agent-acp"`.

use std::time::Duration;

use mm_acp::*;

fn command() -> Option<AgentCommand> {
    if std::env::var("MM_ACP_CLAUDE_TEST").ok().as_deref() != Some("1") {
        eprintln!("skipped: set MM_ACP_CLAUDE_TEST=1 to run against Claude Code");
        return None;
    }
    Some(match std::env::var("MM_ACP_CLAUDE_CMD") {
        Ok(cmd) => {
            let mut parts = cmd.split_whitespace();
            AgentCommand::new(parts.next().expect("MM_ACP_CLAUDE_CMD is empty")).args(parts)
        }
        Err(_) => AgentCommand::claude_code(),
    })
}

/// Sends a tiny prompt. Returns false, and says why, when Claude Code is not
/// signed in, so the test can skip instead of failing.
async fn signed_in(conn: &AcpConnection, session: &SessionId) -> bool {
    match conn
        .prompt(session.clone(), vec!["Reply with OK.".into()])
        .await
    {
        Err(Error::AuthRequired(e)) => {
            eprintln!(
                "skipped: Claude Code is not signed in here ({e}). Sign in or set ANTHROPIC_API_KEY."
            );
            false
        }
        Err(e) => panic!("probe prompt failed: {e}"),
        Ok(_) => true,
    }
}

struct Turn {
    stop: StopReason,
    text: String,
    tool_calls: Vec<ToolCall>,
    permissions: Vec<String>,
    log: Vec<String>,
}

/// Runs one prompt, allowing every permission request once, and collects what
/// streamed back.
async fn run(conn: &AcpConnection, events: &mut Events, session: &SessionId, prompt: &str) -> Turn {
    let mut turn = Turn {
        stop: StopReason::Other,
        text: String::new(),
        tool_calls: vec![],
        permissions: vec![],
        log: vec![],
    };
    let fut = conn.prompt(session.clone(), vec![prompt.into()]);
    tokio::pin!(fut);
    let handle = |ev: Event, turn: &mut Turn| match ev {
        Event::Update {
            update: Update::AgentText(t),
            ..
        } => turn.text.push_str(&t),
        Event::Update {
            update: Update::ToolCall(c),
            ..
        } => turn.tool_calls.push(c),
        Event::Permission(req) => {
            turn.permissions
                .push(req.tool_call.title.clone().unwrap_or_default());
            req.respond_with_kind(PermissionKind::AllowOnce);
        }
        Event::AgentLog(line) => turn.log.push(line),
        Event::Closed { error } => panic!("agent closed: {error:?}\n{}", turn.log.join("\n")),
        _ => {}
    };
    let deadline = tokio::time::sleep(Duration::from_secs(240));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            stop = &mut fut => {
                turn.stop = stop.unwrap_or_else(|e| panic!("prompt failed: {e}\n{}", turn.log.join("\n")));
                break;
            }
            Some(ev) = events.recv() => handle(ev, &mut turn),
            _ = &mut deadline => panic!("prompt timed out\n{}", turn.log.join("\n")),
        }
    }
    while let Ok(ev) = events.try_recv() {
        handle(ev, &mut turn);
    }
    turn
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_answers_reads_and_writes_in_the_notes_folder() {
    let Some(cmd) = command() else { return };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(
        root.join("note.md"),
        "# Groceries\n\nThe secret word is marmalade.\n",
    )
    .unwrap();

    let (conn, mut events) = tokio::time::timeout(
        Duration::from_secs(180),
        connect(&cmd, ClientOptions::new(&root)),
    )
    .await
    .expect("startup timed out")
    .expect("connect");
    eprintln!("agent: {:?}", conn.info());
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session/new");
    if !signed_in(&conn, &session).await {
        return conn.shutdown().await;
    }

    let t = run(
        &conn,
        &mut events,
        &session,
        "Reply with exactly the word PONG and nothing else.",
    )
    .await;
    eprintln!("turn 1: {:?} {:?}", t.stop, t.text);
    assert_eq!(t.stop, StopReason::EndTurn);
    assert!(t.text.contains("PONG"), "answer was {:?}", t.text);

    let t = run(
        &conn,
        &mut events,
        &session,
        "Read note.md in the current folder and reply with only the secret word in it.",
    )
    .await;
    eprintln!(
        "turn 2: {:?} {:?} tools={:?}",
        t.stop,
        t.text,
        t.tool_calls.iter().map(|c| &c.title).collect::<Vec<_>>()
    );
    assert!(
        t.text.to_lowercase().contains("marmalade"),
        "answer was {:?}",
        t.text
    );

    let t = run(
        &conn,
        &mut events,
        &session,
        "Create a file named answer.md in the current folder containing exactly the text: kept. Then reply DONE.",
    )
    .await;
    eprintln!(
        "turn 3: {:?} {:?} permissions={:?}",
        t.stop, t.text, t.permissions
    );
    let written =
        std::fs::read_to_string(root.join("answer.md")).expect("answer.md was not written");
    assert_eq!(written.trim(), "kept");

    // Same session remembers the earlier turns.
    let t = run(
        &conn,
        &mut events,
        &session,
        "What was the secret word? Reply with only the word.",
    )
    .await;
    assert!(
        t.text.to_lowercase().contains("marmalade"),
        "answer was {:?}",
        t.text
    );

    conn.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_turn_can_be_cancelled() {
    let Some(cmd) = command() else { return };
    let dir = tempfile::tempdir().unwrap();
    let (conn, mut events) = tokio::time::timeout(
        Duration::from_secs(180),
        connect(&cmd, ClientOptions::new(dir.path())),
    )
    .await
    .expect("startup timed out")
    .expect("connect");
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session/new");
    if !signed_in(&conn, &session).await {
        return conn.shutdown().await;
    }
    while events.try_recv().is_ok() {}

    {
        let fut = conn.prompt(
            session.clone(),
            vec!["Count slowly from 1 to 500, one number per line.".into()],
        );
        tokio::pin!(fut);
        // Cancel as soon as the answer starts streaming.
        let deadline = tokio::time::sleep(Duration::from_secs(120));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                r = &mut fut => panic!("turn ended before any text: {r:?}"),
                Some(ev) = events.recv() => {
                    if let Event::Update { update: Update::AgentText(_), .. } = ev { break; }
                }
                _ = &mut deadline => panic!("no text arrived"),
            }
        }
        conn.cancel(session).await.expect("cancel");
        let stop = tokio::time::timeout(Duration::from_secs(60), &mut fut)
            .await
            .expect("cancel did not end the turn");
        assert_eq!(stop.expect("prompt"), StopReason::Cancelled);
    }
    conn.shutdown().await;
}
