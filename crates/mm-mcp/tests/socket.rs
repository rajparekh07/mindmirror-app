//! The whole path: a fake MCP client talks to the real server, which forwards over the real
//! socket to a fake app built on the real listener and mm-ui's `NoteSurfaces`.

#![cfg(unix)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::Duration;

use mm_mcp::{
    AppClient, AppError, AppListener, AppReply, AppRequest, Incoming, NoteSnapshot, Server,
    SocketError,
};
use mm_ui::{AgentId, Limits, NoteSurfaces};
use serde_json::{Value, json};

const NOTE: &str = "Weekend in Lisbon\n\n- pack socks\n- book the tram\n";

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("mm")
        .tempdir_in("/tmp")
        .unwrap()
}

fn sock_in(t: &tempfile::TempDir) -> PathBuf {
    t.path().join("run").join("app.sock")
}

/// A stand-in for mm-app: one note, its surfaces, and the edits proposed to it.
#[derive(Default)]
struct FakeApp {
    surfaces: HashMap<String, NoteSurfaces>,
    proposals: Vec<String>,
}

/// What the fake app saw, for asserting after it stops.
struct Seen {
    calls: Arc<AtomicUsize>,
    thread: JoinHandle<FakeApp>,
}

/// Answers calls until the listener is gone. With `drop_calls`, it drops every call unanswered.
fn run_app(rx: Receiver<Incoming>, drop_calls: bool) -> Seen {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let thread = std::thread::spawn(move || {
        let mut app = FakeApp::default();
        while let Ok(incoming) = rx.recv() {
            counter.fetch_add(1, Ordering::SeqCst);
            if drop_calls {
                drop(incoming);
                continue;
            }
            let session = incoming.session.clone();
            let note = app
                .surfaces
                .entry(session.note_id.clone())
                .or_insert_with(|| NoteSurfaces::new(Limits::V1));
            let result = match &incoming.request {
                AppRequest::UiShow(p) | AppRequest::UiRemove(p) => note
                    .apply(&session.agent, p)
                    .map(AppReply::Ui)
                    .map_err(AppError::from),
                AppRequest::NoteRead => Ok(AppReply::Note(NoteSnapshot {
                    note_id: session.note_id.clone(),
                    title: "Weekend in Lisbon".into(),
                    markdown: NOTE.into(),
                    version: "7".into(),
                })),
                AppRequest::ProposeEdit(edit) => {
                    if edit.version.as_deref().is_some_and(|v| v != "7") {
                        Err(AppError::Tool(
                            "The note changed since you read it. Read it again.".into(),
                        ))
                    } else {
                        match edit.locate(NOTE) {
                            Ok(_) => {
                                app.proposals.push(edit.new_text.clone());
                                Ok(AppReply::Proposed {
                                    proposal_id: format!("p{}", app.proposals.len()),
                                })
                            }
                            Err(why) => Err(AppError::Tool(why)),
                        }
                    }
                }
            };
            incoming.reply(result);
        }
        app
    });
    Seen { calls, thread }
}

/// A fake MCP client: the real server on one end of a socket pair, JSON-RPC on the other.
struct Agent {
    to_server: UnixStream,
    from_server: BufReader<UnixStream>,
    next_id: u64,
    thread: Option<JoinHandle<()>>,
}

impl Agent {
    fn start(client: Option<AppClient>) -> Agent {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let input = BufReader::new(theirs.try_clone().unwrap());
        let thread = std::thread::spawn(move || {
            Server::new(client).serve(input, theirs).unwrap();
        });
        let mut agent = Agent {
            from_server: BufReader::new(ours.try_clone().unwrap()),
            to_server: ours,
            next_id: 1,
            thread: Some(thread),
        };
        let init = agent.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        agent.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        agent
    }

    fn for_session(socket: &std::path::Path, token: &str) -> Agent {
        Agent::start(Some(AppClient::new(socket, token)))
    }

    fn send(&mut self, v: Value) {
        let mut line = v.to_string().into_bytes();
        line.push(b'\n');
        self.to_server.write_all(&line).unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.from_server.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        reply
    }

    /// Calls a tool and returns (isError, text, structuredContent).
    fn call(&mut self, tool: &str, args: Value) -> (bool, String, Value) {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args}));
        let result = &r["result"];
        (
            result["isError"].as_bool().unwrap(),
            result["content"][0]["text"].as_str().unwrap().to_string(),
            result["structuredContent"].clone(),
        )
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.to_server.shutdown(std::net::Shutdown::Both);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn checklist(surface: &str) -> Value {
    json!({"messages": [{"version": "1.0", "createSurface": {"surfaceId": surface, "components": [
        {"id": "root", "component": "CheckBox", "label": "Socks", "value": false}
    ]}}]})
}

#[test]
fn tools_list_shows_the_four_tools_and_the_catalog() {
    let mut agent = Agent::start(None);
    let r = agent.request("tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["ui_show", "ui_remove", "note_read", "note_propose_edit"]
    );
    let show = tools[0]["description"].as_str().unwrap();
    for c in ["ChoicePicker", "Board", "Table", "DateTimeInput", "Image"] {
        assert!(show.contains(c), "{c} is described");
    }
}

#[test]
fn ui_show_reaches_the_app_and_draws_a_surface() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let app = run_app(rx, false);
    let grant = listener
        .open_session(AgentId::new("claude"), "note-1")
        .unwrap();
    let mut agent = Agent::for_session(listener.path(), grant.token());

    let (err, text, data) = agent.call("ui_show", checklist("packing"));
    assert!(!err, "{text}");
    assert_eq!(text, "Created surface \"packing\".");
    assert_eq!(data["changes"][0]["kind"], "created");

    // A data update, then removal.
    let (err, text, _) = agent.call(
        "ui_show",
        json!({"messages": [{"version": "1.0", "updateDataModel": {"surfaceId": "packing", "path": "/socks", "value": true}}]}),
    );
    assert!(!err, "{text}");
    let (err, text, _) = agent.call("ui_remove", json!({"surfaceId": "packing"}));
    assert!(!err, "{text}");
    assert_eq!(text, "Removed surface \"packing\".");

    drop(agent);
    drop(grant);
    drop(listener);
    let app_state = app.thread.join().unwrap();
    assert!(app_state.surfaces["note-1"].get("packing").is_none());
}

#[test]
fn schema_errors_come_back_as_tool_errors_and_never_reach_the_app() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let app = run_app(rx, false);
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let mut agent = Agent::for_session(listener.path(), grant.token());

    let (err, text, _) = agent.call(
        "ui_show",
        json!({"messages": [{"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
            {"id": "root", "component": "Text"}
        ]}}]}),
    );
    assert!(err);
    assert!(text.contains("VALIDATION_FAILED"), "{text}");
    assert!(
        text.contains("/messages/0/createSurface/components/0"),
        "{text}"
    );
    let (err, text, _) = agent.call("ui_show", json!({"messages": "nope"}));
    assert!(err, "{text}");
    let (err, _, _) = agent.call("ui_remove", json!({}));
    assert!(err);
    let (err, text, _) = agent.call("note_read", json!({"note": "someone else's"}));
    assert!(err, "{text}");
    assert_eq!(app.calls.load(Ordering::SeqCst), 0, "nothing was forwarded");
}

#[test]
fn one_session_cant_touch_another_sessions_surfaces() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let _app = run_app(rx, false);
    let claude = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let gemini = listener.open_session(AgentId::new("gemini"), "n").unwrap();
    assert_ne!(claude.token(), gemini.token());
    let mut a = Agent::for_session(listener.path(), claude.token());
    let mut b = Agent::for_session(listener.path(), gemini.token());

    let (err, text, _) = a.call("ui_show", checklist("mine"));
    assert!(!err, "{text}");

    let (err, text, _) = b.call("ui_remove", json!({"surfaceId": "mine"}));
    assert!(err);
    assert!(text.contains("PERMISSION_DENIED"), "{text}");
    let (err, text, _) = b.call(
        "ui_show",
        json!({"messages": [{"version": "1.0", "updateDataModel": {"surfaceId": "mine", "path": "/x", "value": 1}}]}),
    );
    assert!(err);
    assert!(text.contains("PERMISSION_DENIED"), "{text}");

    // The owner still can.
    let (err, text, _) = a.call("ui_remove", json!({"surfaceId": "mine"}));
    assert!(!err, "{text}");
}

#[test]
fn note_read_and_proposed_edits_leave_the_note_alone() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let app = run_app(rx, false);
    let grant = listener
        .open_session(AgentId::new("claude"), "lisbon")
        .unwrap();
    let mut agent = Agent::for_session(listener.path(), grant.token());

    let (err, text, data) = agent.call("note_read", json!({}));
    assert!(!err, "{text}");
    assert!(text.contains("- pack socks"), "{text}");
    assert_eq!(data["noteId"], "lisbon");
    assert_eq!(data["version"], "7");

    let (err, text, data) = agent.call(
        "note_propose_edit",
        json!({"old_text": "- pack socks", "new_text": "- pack socks and a jumper", "version": "7", "summary": "Add a jumper"}),
    );
    assert!(!err, "{text}");
    assert!(text.contains("the note hasn't changed"), "{text}");
    assert_eq!(data["status"], "proposed");

    let (err, text, _) = agent.call(
        "note_propose_edit",
        json!({"old_text": "- pack socks", "new_text": "x", "version": "6"}),
    );
    assert!(err);
    assert!(text.contains("changed since you read it"), "{text}");
    let (err, text, _) = agent.call(
        "note_propose_edit",
        json!({"old_text": "- pack a kayak", "new_text": "x"}),
    );
    assert!(err);
    assert!(text.contains("isn't in the note"), "{text}");
    let (err, text, _) = agent.call(
        "note_propose_edit",
        json!({"old_text": "- ", "new_text": "* "}),
    );
    assert!(err);
    assert!(text.contains("2 times"), "{text}");

    drop(agent);
    drop(grant);
    drop(listener);
    let state = app.thread.join().unwrap();
    assert_eq!(state.proposals, ["- pack socks and a jumper"]);
}

#[test]
fn a_dead_socket_is_a_tool_error_not_a_hang() {
    let t = tmp();
    let path = sock_in(&t);
    let (listener, rx) = AppListener::bind(&path).unwrap();
    let _app = run_app(rx, false);
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let token = grant.token().to_string();
    drop(grant);
    drop(listener);
    assert!(!path.exists(), "the socket file went with the listener");

    let mut agent = Agent::for_session(&path, &token);
    let (err, text, _) = agent.call("note_read", json!({}));
    assert!(err);
    assert!(text.contains("isn't running"), "{text}");
    // The server keeps going after a failed call.
    let r = agent.request("ping", json!({}));
    assert_eq!(r["result"], json!({}));
}

#[test]
fn an_ended_session_is_refused() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let app = run_app(rx, false);
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let token = grant.token().to_string();
    assert_eq!(listener.open_sessions(), 1);
    drop(grant);
    assert_eq!(listener.open_sessions(), 0);
    let mut agent = Agent::for_session(listener.path(), &token);
    let (err, text, _) = agent.call("note_read", json!({}));
    assert!(err);
    assert!(text.contains("session has ended"), "{text}");
    let mut stranger = Agent::for_session(listener.path(), "not-a-token");
    let (err, _, _) = stranger.call("ui_show", checklist("s"));
    assert!(err);
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_call_the_app_drops_comes_back_as_an_error() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let _app = run_app(rx, true);
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let mut agent = Agent::for_session(listener.path(), grant.token());
    let (err, text, _) = agent.call("note_read", json!({}));
    assert!(err);
    assert!(text.contains("dropped the call"), "{text}");
}

#[test]
fn an_app_that_never_answers_times_out() {
    let t = tmp();
    let path = sock_in(&t);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::set_permissions(
        path.parent().unwrap(),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    let silent = UnixListener::bind(&path).unwrap();
    let hold = std::thread::spawn(move || {
        let (conn, _) = silent.accept().unwrap();
        std::thread::sleep(Duration::from_millis(800));
        drop(conn);
    });
    let mut client = AppClient::new(&path, "t");
    client.timeout = Duration::from_millis(200);
    let mut agent = Agent::start(Some(client));
    let (err, text, _) = agent.call("note_read", json!({}));
    assert!(err);
    assert!(text.contains("connection to mindmirror failed"), "{text}");
    hold.join().unwrap();
}

/// Sends raw bytes to the listener and returns its one-line answer, if any.
fn raw(path: &std::path::Path, bytes: &[u8]) -> Option<Value> {
    let mut s = UnixStream::connect(path).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    // A write may fail if the listener already gave up on an oversized request.
    let _ = s.write_all(bytes);
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    let line = out.lines().next()?;
    Some(serde_json::from_str(line).unwrap())
}

fn kind(v: &Value) -> &str {
    v["error"]["kind"].as_str().unwrap_or("")
}

#[test]
fn malformed_requests_are_refused_and_the_listener_keeps_serving() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let app = run_app(rx, false);
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let path = listener.path().to_path_buf();
    let token = grant.token();

    assert_eq!(kind(&raw(&path, b"garbage\n").unwrap()), "request");
    assert_eq!(kind(&raw(&path, b"[1,2,3]\n").unwrap()), "request");
    let wrong_v = json!({"v": 99, "token": token, "tool": "note_read", "args": {}});
    let r = raw(&path, format!("{wrong_v}\n").as_bytes()).unwrap();
    assert_eq!(kind(&r), "request");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("protocol 1")
    );
    let claims =
        json!({"v": 1, "token": token, "tool": "note_read", "args": {}, "agent": "gemini"});
    assert_eq!(
        kind(&raw(&path, format!("{claims}\n").as_bytes()).unwrap()),
        "request"
    );
    let bad_token = json!({"v": 1, "token": "x", "tool": "note_read", "args": {}});
    assert_eq!(
        kind(&raw(&path, format!("{bad_token}\n").as_bytes()).unwrap()),
        "session"
    );
    let no_tool = json!({"v": 1, "token": token, "tool": "shell", "args": {}});
    assert_eq!(
        kind(&raw(&path, format!("{no_tool}\n").as_bytes()).unwrap()),
        "request"
    );
    let bad_ui = json!({"v": 1, "token": token, "tool": "ui_show", "args": {"messages": [{"version": "1.0"}]}});
    assert_eq!(
        kind(&raw(&path, format!("{bad_ui}\n").as_bytes()).unwrap()),
        "ui"
    );
    let huge = vec![b'x'; mm_mcp::wire::MAX_REQUEST_BYTES + 1];
    assert_eq!(kind(&raw(&path, &huge).unwrap()), "request");
    // A client that hangs up without a newline gets its request read to the end.
    let unterminated = json!({"v": 1, "token": token, "tool": "note_read"});
    let r = raw(&path, unterminated.to_string().as_bytes()).unwrap();
    assert!(r["ok"].is_object(), "{r}");
    // One that connects and sends nothing is just closed.
    assert!(raw(&path, b"").is_none());
    assert_eq!(
        app.calls.load(Ordering::SeqCst),
        1,
        "only the good call reached the app"
    );

    // Still serving.
    let mut agent = Agent::for_session(&path, token);
    let (err, text, _) = agent.call("note_read", json!({}));
    assert!(!err, "{text}");
}

#[test]
fn the_socket_is_private_to_the_user() {
    let t = tmp();
    let path = sock_in(&t);
    let (listener, _rx) = AppListener::bind(&path).unwrap();
    let dir_mode = std::fs::metadata(path.parent().unwrap())
        .unwrap()
        .permissions()
        .mode();
    let sock_mode = std::fs::symlink_metadata(&path)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(dir_mode & 0o777, 0o700);
    assert_eq!(sock_mode & 0o777, 0o600);

    // The client refuses a socket whose folder others can open.
    std::fs::set_permissions(
        path.parent().unwrap(),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let mut agent = Agent::for_session(&path, grant.token());
    let (err, text, _) = agent.call("note_read", json!({}));
    assert!(err);
    assert!(text.contains("can't be trusted"), "{text}");
}

#[test]
fn a_stale_socket_is_replaced_but_a_live_one_is_not() {
    let t = tmp();
    let path = sock_in(&t);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::set_permissions(
        path.parent().unwrap(),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    // A socket file left behind by an app that crashed.
    drop(UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    let (live, _rx) = AppListener::bind(&path).unwrap();

    let second = AppListener::bind(&path).unwrap_err();
    assert!(matches!(second, SocketError::AlreadyRunning(_)), "{second}");
    drop(live);

    // A plain file in its place is left alone.
    std::fs::write(&path, "mine").unwrap();
    let err = AppListener::bind(&path).unwrap_err();
    assert!(matches!(err, SocketError::NotASocket(_)), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
}

#[test]
fn the_launch_entry_starts_mindmirror_mcp_with_the_session() {
    let t = tmp();
    let (listener, _rx) = AppListener::bind(sock_in(&t)).unwrap();
    let grant = listener.open_session(AgentId::new("claude"), "n").unwrap();
    let launch = grant.launch("/Applications/mindmirror.app/Contents/MacOS/mindmirror");
    assert_eq!(launch.name, "mindmirror");
    assert_eq!(launch.args, ["mcp"]);
    assert_eq!(
        launch.env.get(mm_mcp::SOCKET_ENV).map(String::as_str),
        listener.path().to_str()
    );
    assert_eq!(
        launch.env.get(mm_mcp::TOKEN_ENV).map(String::as_str),
        Some(grant.token())
    );
    assert!(
        !format!("{grant:?}").contains(grant.token()),
        "debug output hides the token"
    );
}

#[test]
fn a_session_opened_ahead_acts_on_the_note_it_is_pointed_at_later() {
    let t = tmp();
    let (listener, rx) = AppListener::bind(sock_in(&t)).unwrap();
    let app = run_app(rx, false);
    let mut grant = listener.open_session(AgentId::new("claude"), "").unwrap();
    grant.set_note("trip");
    assert_eq!(grant.session().note_id, "trip");
    let mut agent = Agent::for_session(listener.path(), grant.token());
    let (err, text, _) = agent.call("ui_show", checklist("packing"));
    assert!(!err, "{text}");
    drop(agent);
    drop(grant);
    drop(listener);
    let app_state = app.thread.join().unwrap();
    assert!(app_state.surfaces["trip"].get("packing").is_some());
    assert!(!app_state.surfaces.contains_key(""));
}
