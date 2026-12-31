//! mm-acp against real agent processes over stdio.
//!
//! This file is its own test runner (`harness = false`). Run with
//! `MM_ACP_FAKE_AGENT=<mode>`, the same binary is a tiny ACP agent that speaks
//! raw JSON-RPC lines, so the tests can make it crash, print junk, stay silent
//! or refuse to exit, and then check what the client reports and that no
//! process is left behind.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mm_acp::*;
use serde_json::{Value, json};

// ---------------------------------------------------------------- the agent

/// How many chunks the `die-after-text` agent streams before it dies.
const TAIL_CHUNKS: usize = 200;

fn send(out: &mut impl Write, msg: Value) {
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

fn run_agent(mode: &str) {
    if let Ok(file) = std::env::var("MM_ACP_PID_FILE") {
        let _ = std::fs::write(&file, std::process::id().to_string());
    }
    if mode == "quits-at-once" {
        eprintln!("no config file");
        std::process::exit(3);
    }
    // A grandchild in the agent's process group, like npx's node child.
    let _grandchild = if mode == "with-grandchild" {
        let child = std::process::Command::new("sleep").arg("300").spawn().ok();
        if let (Some(c), Ok(file)) = (&child, std::env::var("MM_ACP_PID_FILE")) {
            let _ = std::fs::write(format!("{file}.grandchild"), c.id().to_string());
        }
        child
    } else {
        None
    };

    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        match (mode, method) {
            ("silent", _) => {}
            ("garbage-exit", "initialize") => {
                let _ = writeln!(out, "Welcome! This is not JSON.");
                let _ = out.flush();
                std::process::exit(0);
            }
            ("garbage-then-valid", "initialize") => {
                let _ = writeln!(out, "Loading plugins... not JSON either");
                send(
                    &mut out,
                    json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": 1, "agentCapabilities": {}}}),
                );
            }
            ("bad-version", "initialize") => send(
                &mut out,
                json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": 99, "agentCapabilities": {}}}),
            ),
            (_, "initialize") => send(
                &mut out,
                json!({"jsonrpc": "2.0", "id": id, "result": {
                    "protocolVersion": 1, "agentCapabilities": {},
                    "agentInfo": {"name": "stdio-fake", "version": "1.0.0"}}}),
            ),
            ("die-when-idle", "session/new") => std::process::exit(9),
            // Closes its output but keeps running, so the connection sees the
            // hang-up well before the process exits.
            ("hang-up", "session/new") => {
                use std::os::unix::process::CommandExt;
                let _ = std::process::Command::new("sh")
                    .args(["-c", "exec 1>&-; exec sleep 300"])
                    .exec();
                std::process::exit(1);
            }
            (_, "session/new") => send(
                &mut out,
                json!({"jsonrpc": "2.0", "id": id, "result": {"sessionId": "s1"}}),
            ),
            ("die-mid-turn", "session/prompt") => {
                send(
                    &mut out,
                    json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
                        "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "starting"}}}}),
                );
                std::process::exit(7);
            }
            // Like die-after-text, but leaves a process behind that still
            // holds its output open.
            ("die-leave-child", "session/prompt") => {
                let child = std::process::Command::new("sleep").arg("300").spawn().ok();
                if let (Some(c), Ok(file)) = (&child, std::env::var("MM_ACP_PID_FILE")) {
                    let _ = std::fs::write(format!("{file}.grandchild"), c.id().to_string());
                }
                for i in 0..TAIL_CHUNKS {
                    send(
                        &mut out,
                        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
                            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("chunk {i}. ")}}}}),
                    );
                }
                std::process::exit(5);
            }
            // Like die-leave-child, but the process it leaves is in a group
            // of its own, out of reach of a kill of the agent's group.
            ("die-leave-detached", "session/prompt") => {
                use std::os::unix::process::CommandExt;
                let child = std::process::Command::new("sleep")
                    .arg("30")
                    .process_group(0)
                    .spawn()
                    .ok();
                if let (Some(c), Ok(file)) = (&child, std::env::var("MM_ACP_PID_FILE")) {
                    let _ = std::fs::write(format!("{file}.grandchild"), c.id().to_string());
                }
                for i in 0..TAIL_CHUNKS {
                    send(
                        &mut out,
                        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
                            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("chunk {i}. ")}}}}),
                    );
                }
                std::process::exit(5);
            }
            // Streams a whole answer as fast as it can, then dies before
            // ending the turn: every chunk must still reach the app.
            ("die-after-text", "session/prompt") => {
                for i in 0..TAIL_CHUNKS {
                    send(
                        &mut out,
                        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
                            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("chunk {i}. ")}}}}),
                    );
                }
                let _ = writeln!(std::io::stderr(), "fatal: out of memory");
                std::process::exit(3);
            }
            (_, "session/prompt") => {
                send(
                    &mut out,
                    json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
                        "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hi"}}}}),
                );
                send(
                    &mut out,
                    json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "end_turn"}}),
                );
            }
            _ => {
                if id.is_some() && msg.get("method").is_some() {
                    send(
                        &mut out,
                        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "not here"}}),
                    );
                }
            }
        }
    }
    // stdin closed: a well-behaved agent exits; a stubborn one keeps running.
    if mode == "stubborn" {
        std::thread::sleep(Duration::from_secs(300));
    }
}

// ---------------------------------------------------------------- helpers

struct Agent {
    _dir: tempfile::TempDir,
    folder: PathBuf,
    pid_file: PathBuf,
}

impl Agent {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("notes");
        std::fs::create_dir(&folder).expect("notes folder");
        let pid_file = dir.path().join("agent.pid");
        Self {
            _dir: dir,
            folder,
            pid_file,
        }
    }

    fn command(&self, mode: &str) -> AgentCommand {
        let exe = std::env::current_exe().expect("current exe");
        let cmd = if mode == "stubborn" {
            // Ignore SIGTERM too (inherited across exec), so only SIGKILL works.
            AgentCommand::new("sh").args([
                "-c",
                "trap '' TERM; exec \"$0\"",
                &exe.display().to_string(),
            ])
        } else {
            AgentCommand::new(exe)
        };
        cmd.env("MM_ACP_FAKE_AGENT", mode)
            .env("MM_ACP_PID_FILE", self.pid_file.display().to_string())
    }

    fn options(&self) -> ClientOptions {
        ClientOptions::new(&self.folder)
    }

    fn pid(&self, suffix: &str) -> u32 {
        let path = PathBuf::from(format!("{}{suffix}", self.pid_file.display()));
        for _ in 0..100 {
            if let Some(pid) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| s.trim().parse().ok())
            {
                return pid;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no pid written at {}", path.display());
    }
}

/// True while the process exists and is not a zombie.
fn alive(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat
            .rsplit(')')
            .next()
            .unwrap_or("")
            .trim_start()
            .starts_with('Z'),
        Err(_) => false,
    }
}

async fn wait_gone(pid: u32, within: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < within {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    !alive(pid)
}

async fn closed_event(events: &mut Events, within: Duration) -> Option<Option<String>> {
    let deadline = tokio::time::sleep(within);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            ev = events.recv() => match ev {
                Some(Event::Closed { error }) => return Some(error),
                Some(_) => {}
                None => return None,
            },
            _ = &mut deadline => return None,
        }
    }
}

async fn start(agent: &Agent, mode: &str) -> (AcpConnection, Events) {
    tokio::time::timeout(
        Duration::from_secs(20),
        connect(&agent.command(mode), agent.options()),
    )
    .await
    .expect("connect hung")
    .expect("connect failed")
}

// ---------------------------------------------------------------- the tests

async fn prompt_over_stdio_works_and_shutdown_ends_the_process() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "ok").await;
    let pid = a.pid("");
    assert_eq!(conn.info().name.as_deref(), Some("stdio-fake"));
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session");
    let stop = conn
        .prompt(session, vec!["hello".into()])
        .await
        .expect("prompt");
    assert_eq!(stop, StopReason::EndTurn);
    let mut text = String::new();
    while let Ok(ev) = events.try_recv() {
        if let Event::Update {
            update: Update::AgentText(t),
            ..
        } = ev
        {
            text.push_str(&t);
        }
    }
    assert_eq!(text, "hi");
    assert!(alive(pid));
    conn.shutdown().await;
    assert!(
        wait_gone(pid, Duration::from_secs(5)).await,
        "agent still running after shutdown"
    );
    assert_eq!(
        closed_event(&mut events, Duration::from_secs(5)).await,
        Some(None)
    );
}

async fn dropping_the_connection_ends_the_process() {
    let a = Agent::new();
    let (conn, _events) = start(&a, "ok").await;
    let pid = a.pid("");
    drop(conn);
    assert!(
        wait_gone(pid, Duration::from_secs(5)).await,
        "agent still running after drop"
    );
}

async fn a_stubborn_agent_is_killed() {
    let a = Agent::new();
    let (conn, _events) = start(&a, "stubborn").await;
    let pid = a.pid("");
    conn.shutdown().await;
    assert!(
        wait_gone(pid, Duration::from_secs(10)).await,
        "stubborn agent survived"
    );
}

async fn the_agents_child_processes_end_too() {
    let a = Agent::new();
    let (conn, _events) = start(&a, "with-grandchild").await;
    let pid = a.pid("");
    let grandchild = a.pid(".grandchild");
    assert!(alive(grandchild));
    conn.shutdown().await;
    assert!(wait_gone(pid, Duration::from_secs(5)).await);
    assert!(
        wait_gone(grandchild, Duration::from_secs(10)).await,
        "the agent's child survived"
    );
}

async fn an_agent_that_dies_mid_turn_is_reported() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "die-mid-turn").await;
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session");
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        conn.prompt(session, vec!["go".into()]),
    )
    .await
    .expect("prompt hung after the agent died");
    assert!(matches!(result, Err(Error::Closed)), "{result:?}");
    let closed = closed_event(&mut events, Duration::from_secs(10))
        .await
        .expect("no Closed event");
    let error = closed.expect("a crash must carry an error");
    assert!(error.contains("exit status: 7"), "{error}");
    // Later calls fail cleanly too.
    let later = conn.new_session(NewSession::default()).await;
    assert!(matches!(later, Err(Error::Closed)), "{later:?}");
}

/// The agent text that arrives before the connection's end, and the end's error.
async fn text_until_closed(events: &mut Events, session: &SessionId) -> (String, Option<String>) {
    let mut text = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, events.recv()).await {
            Ok(Some(Event::Update {
                session: s,
                update: Update::AgentText(t),
            })) => {
                assert_eq!(&s, session);
                text.push_str(&t);
            }
            Ok(Some(Event::Closed { error })) => return (text, error),
            Ok(Some(_)) => {}
            Ok(None) => panic!("events ended without a Closed event"),
            Err(_) => panic!("no Closed event; got {} bytes of text", text.len()),
        }
    }
}

fn whole_answer() -> String {
    (0..TAIL_CHUNKS).map(|i| format!("chunk {i}. ")).collect()
}

async fn an_agent_that_dies_keeps_everything_it_said() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "die-after-text").await;
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session");
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        conn.prompt(session.clone(), vec!["go".into()]),
    )
    .await
    .expect("prompt hung after the agent died");
    assert!(matches!(result, Err(Error::Closed)), "{result:?}");

    // Everything the agent streamed arrives, in order, before the end of the
    // connection, and the end says why.
    let (text, error) = text_until_closed(&mut events, &session).await;
    assert_eq!(text, whole_answer(), "text was lost when the agent died");
    let error = error.expect("a crash must carry an error");
    assert!(error.contains("exit status: 3"), "{error}");
    assert!(error.contains("fatal: out of memory"), "{error}");
    // Nothing arrives after the end.
    assert!(events.try_recv().is_err(), "an event came after Closed");
}

async fn an_agent_that_dies_leaving_a_child_ends_the_turn() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "die-leave-child").await;
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session");
    // The child keeps the agent's output open, so only the agent's exit can end the turn.
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        conn.prompt(session.clone(), vec!["go".into()]),
    )
    .await
    .expect("prompt hung while the agent's child held its output open");
    assert!(matches!(result, Err(Error::Closed)), "{result:?}");
    let (text, error) = text_until_closed(&mut events, &session).await;
    assert_eq!(text, whole_answer(), "text was lost when the agent died");
    let error = error.expect("a crash must carry an error");
    assert!(error.contains("exit status: 5"), "{error}");
    let grandchild = a.pid(".grandchild");
    assert!(
        wait_gone(grandchild, Duration::from_secs(10)).await,
        "the agent's child survived"
    );
}

async fn an_agent_that_dies_leaving_a_detached_child_ends_the_turn() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "die-leave-detached").await;
    let session = conn
        .new_session(NewSession::default())
        .await
        .expect("session");
    // The child is in a group of its own, so killing the agent's group can't close the
    // output: only the agent's exit can end the turn.
    let started = Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        conn.prompt(session.clone(), vec!["go".into()]),
    )
    .await
    .expect("prompt hung while a detached child held the agent's output open");
    assert!(matches!(result, Err(Error::Closed)), "{result:?}");
    let (text, error) = text_until_closed(&mut events, &session).await;
    let took = started.elapsed();
    let grandchild = a.pid(".grandchild");
    // Out of mm-acp's reach by design; clean it up here.
    let _ = std::process::Command::new("kill")
        .arg(grandchild.to_string())
        .status();
    assert_eq!(text, whole_answer(), "text was lost when the agent died");
    let error = error.expect("a crash must carry an error");
    assert!(error.contains("exit status: 5"), "{error}");
    assert!(
        took < Duration::from_secs(8),
        "the turn took {took:?} to end"
    );
}

async fn an_agent_that_dies_while_idle_is_reported() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "die-when-idle").await;
    let _ = conn.new_session(NewSession::default()).await;
    let closed = closed_event(&mut events, Duration::from_secs(10))
        .await
        .expect("no Closed event");
    assert!(closed.is_some(), "a crash must not look like a clean stop");
}

async fn shutdown_right_after_a_hang_up_is_quick() {
    let a = Agent::new();
    let (conn, mut events) = start(&a, "hang-up").await;
    let pid = a.pid("");
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        conn.new_session(NewSession::default()),
    )
    .await;
    // Give the client a moment to notice the closed output; it now waits a
    // little for the exit status before reporting the crash.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let started = Instant::now();
    conn.shutdown().await;
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(2),
        "shutdown waited out the crash grace period: {took:?}"
    );
    assert!(
        wait_gone(pid, Duration::from_secs(10)).await,
        "agent left running"
    );
    let _ = closed_event(&mut events, Duration::from_secs(1)).await;
}

async fn an_agent_that_quits_at_once_says_why() {
    let a = Agent::new();
    for _ in 0..10 {
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            connect(&a.command("quits-at-once"), a.options()),
        )
        .await
        .expect("connect hung");
        let why = result.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(why.contains("no config file"), "{why}");
    }
}

async fn junk_then_exit_fails_to_connect() {
    let a = Agent::new();
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        connect(&a.command("garbage-exit"), a.options()),
    )
    .await
    .expect("connect hung");
    assert!(matches!(result, Err(Error::Spawn(_))), "{:?}", result.err());
}

async fn junk_lines_before_valid_output() {
    let a = Agent::new();
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        connect(&a.command("garbage-then-valid"), a.options()),
    )
    .await
    .expect("connect hung");
    // The SDK skips a stdout line that isn't JSON (some agents print banners)
    // and carries on with the valid messages after it.
    let (conn, _) = result.expect("a junk line should not break the connection");
    conn.new_session(NewSession::default())
        .await
        .expect("session after junk");
    conn.shutdown().await;
}

async fn an_agent_that_never_answers_times_out() {
    let a = Agent::new();
    let mut options = a.options();
    options.startup_timeout = Duration::from_millis(500);
    let start = Instant::now();
    let result = connect(&a.command("silent"), options).await;
    assert!(
        matches!(result, Err(Error::Timeout(_))),
        "{:?}",
        result.err()
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    let pid = a.pid("");
    assert!(
        wait_gone(pid, Duration::from_secs(5)).await,
        "silent agent left running"
    );
}

async fn an_unsupported_protocol_version_is_refused() {
    let a = Agent::new();
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        connect(&a.command("bad-version"), a.options()),
    )
    .await
    .expect("connect hung");
    assert!(
        matches!(result, Err(Error::Version(_))),
        "{:?}",
        result.err()
    );
    let pid = a.pid("");
    assert!(
        wait_gone(pid, Duration::from_secs(5)).await,
        "agent left running"
    );
}

// ---------------------------------------------------------------- runner

macro_rules! tests {
    ($($name:ident),* $(,)?) => {
        &[$((stringify!($name), || Box::pin($name()) as std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>)),*]
    };
}

type TestFn = fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>;

fn main() {
    if let Ok(mode) = std::env::var("MM_ACP_FAKE_AGENT") {
        run_agent(&mode);
        return;
    }
    if !cfg!(target_os = "linux") {
        println!("stdio tests: skipped (they read /proc, so they run on Linux only)");
        return;
    }
    let all: &[(&str, TestFn)] = tests![
        prompt_over_stdio_works_and_shutdown_ends_the_process,
        dropping_the_connection_ends_the_process,
        a_stubborn_agent_is_killed,
        the_agents_child_processes_end_too,
        an_agent_that_dies_mid_turn_is_reported,
        an_agent_that_dies_keeps_everything_it_said,
        an_agent_that_dies_leaving_a_child_ends_the_turn,
        an_agent_that_dies_leaving_a_detached_child_ends_the_turn,
        an_agent_that_dies_while_idle_is_reported,
        shutdown_right_after_a_hang_up_is_quick,
        an_agent_that_quits_at_once_says_why,
        junk_then_exit_fails_to_connect,
        junk_lines_before_valid_output,
        an_agent_that_never_answers_times_out,
        an_unsupported_protocol_version_is_refused,
    ];
    let filter: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .collect();
    let mut failed = Vec::new();
    let mut ran = 0;
    for (name, test) in all {
        if !filter.is_empty() && !filter.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        ran += 1;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let ok =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(test()))).is_ok();
        drop(rt);
        println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
        if !ok {
            failed.push(*name);
        }
    }
    println!(
        "\ntest result: {}. {} passed; {} failed",
        if failed.is_empty() { "ok" } else { "FAILED" },
        ran - failed.len(),
        failed.len()
    );
    if !failed.is_empty() {
        std::process::exit(1);
    }
}
