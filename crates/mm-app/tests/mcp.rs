//! `mm-app mcp` is mindmirror's MCP server: started with a session's environment it forwards
//! tool calls to the app's socket, and without one it still answers and says why tools fail.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use mm_mcp::{AppListener, AppReply, AppRequest, NoteSnapshot};
use mm_ui::AgentId;
use serde_json::{Value, json};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Mcp {
    fn start(env: &[(String, String)]) -> Mcp {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mm-app"));
        cmd.arg("mcp")
            .env_remove(mm_mcp::SOCKET_ENV)
            .env_remove(mm_mcp::TOKEN_ENV)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("mm-app starts");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Mcp {
            child,
            stdin,
            stdout,
        }
    }

    fn ask(&mut self, id: u64, method: &str, params: Value) -> Value {
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{msg}").expect("write");
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read");
        serde_json::from_str(&line).expect("a JSON-RPC line")
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("exits");
        assert!(status.success(), "exits cleanly when stdin closes");
    }
}

#[test]
fn mcp_without_a_session_lists_tools_and_explains_calls() {
    let mut mcp = Mcp::start(&[]);
    let init = mcp.ask(1, "initialize", json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(init["result"]["serverInfo"]["name"], "mindmirror");
    let list = mcp.ask(2, "tools/list", json!({}));
    assert_eq!(list["result"]["tools"].as_array().map(Vec::len), Some(4));
    let call = mcp.ask(
        3,
        "tools/call",
        json!({"name": "note_read", "arguments": {}}),
    );
    assert_eq!(call["result"]["isError"], true);
    mcp.finish();
}

#[test]
fn mcp_forwards_calls_to_the_app() {
    let dir = tempfile_dir();
    let (listener, rx) = AppListener::bind(dir.join("run/app.sock")).expect("listening");
    let app = std::thread::spawn(move || {
        while let Ok(call) = rx.recv() {
            let reply = match call.request {
                AppRequest::NoteRead => Ok(AppReply::Note(NoteSnapshot {
                    note_id: call.session.note_id.clone(),
                    title: "Hello".into(),
                    markdown: "Hello\n".into(),
                    version: "1".into(),
                })),
                _ => Err(mm_mcp::AppError::Tool("not in this test".into())),
            };
            call.reply(reply);
        }
    });
    let grant = listener
        .open_session(AgentId::new("claude"), "note-1")
        .expect("session");
    let env: Vec<(String, String)> = grant.env().into_iter().collect();
    let mut mcp = Mcp::start(&env);
    mcp.ask(1, "initialize", json!({"protocolVersion": "2025-06-18"}));
    let read = mcp.ask(
        2,
        "tools/call",
        json!({"name": "note_read", "arguments": {}}),
    );
    assert_eq!(read["result"]["isError"], false, "{read}");
    assert_eq!(read["result"]["structuredContent"]["noteId"], "note-1");
    mcp.finish();
    drop(grant);
    drop(listener);
    app.join().expect("fake app stops");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_token_without_mcp_opens_no_window() {
    let out = Command::new(env!("CARGO_BIN_EXE_mm-app"))
        .env(mm_mcp::TOKEN_ENV, "t")
        .stdin(Stdio::null())
        .output()
        .expect("mm-app runs");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "nothing on stdout");
}

/// A short private folder under /tmp (socket paths are capped near 104 bytes on macOS).
fn tempfile_dir() -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(format!("/tmp/mm-app-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("temp folder");
    dir
}
