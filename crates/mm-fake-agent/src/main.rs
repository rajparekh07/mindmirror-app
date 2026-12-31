//! A scriptable ACP agent for mindmirror's end-to-end tests.
//!
//! Real agents (Claude Code, Codex and the rest) need a signed-in account, so the cloud checks
//! can't run them. This one speaks ACP v1 as JSON-RPC lines over stdio, like they do, and does
//! what a script tells it. The app starts it like any agent in settings, so a test drives the
//! whole app: the agent process, the ACP link, mindmirror's own MCP server and the notes folder.
//!
//! Two environment variables, both optional:
//!
//! - `MM_FAKE_AGENT_SCRIPT`: a JSON file saying what to do. Without one, every prompt is
//!   answered with "You asked: <the prompt's last text>".
//! - `MM_FAKE_AGENT_LOG`: a file the agent appends JSON lines to: every message it receives
//!   (`{"in": ...}`), every MCP call and its result (`{"mcp": ..., "result"|"error": ...}`) and
//!   every permission answer (`{"permission": ..., "outcome": ...}`), and for each new session the
//!   skill files in its folder (`{"session": ..., "skills": [...]}`): agents list skills only
//!   then. Tests read it to check what the app sent.
//!
//! The script:
//!
//! ```json
//! {
//!   "name": "Fake agent",
//!   "load_session": true,
//!   "lost_sessions": ["fake-9"],
//!   "scenarios": [
//!     {"when": "pack", "steps": [{"say": "Socks, "}, {"say": "a hat."}]}
//!   ],
//!   "default": [{"echo": true}]
//! }
//! ```
//!
//! A prompt runs the steps of the first scenario whose `when` appears in the prompt's last text
//! block (the ask itself, after any notes the app sends first), else `default`. Steps, one key each:
//!
//! - `{"say": "text"}`: an answer chunk. `{"thought": "text"}`: a thought chunk.
//! - `{"echo": true}`: says "You asked: <the prompt's last text>".
//! - `{"sleep_ms": 200}`: waits, ending the turn as cancelled if the app cancels meanwhile.
//! - `{"wait_for_cancel": 5000}`: waits up to that long for the app to cancel.
//! - `{"wait_for_file": "go"}`: waits until a file of that name is in the script's folder, so a
//!   test decides when the turn goes on (a minute at most; a cancel ends the turn as cancelled).
//! - `{"permission": {"title": "...", "kind": "edit", "paths": ["/x"], "command": "ls"}}`: asks
//!   the app for permission and says `[permission <title>: <option id or cancelled>]`.
//! - `{"mcp": {"tool": "ui_show", "arguments": {...}}}`: reports a `tool_call` (and its
//!   `tool_call_update`) as real agents do, calls the tool on the MCP server the app gave the
//!   session, and says `[<tool> failed: <why>]` when the call fails.
//! - `{"edit": {"old_text": "a", "new_text": "b"}}`: `note_read`, then `note_propose_edit` with
//!   the version it read.
//! - `{"stop": "max_tokens"}`: ends the turn with that stop reason.
//! - `{"fail": "message"}`: answers the prompt with a JSON-RPC error.
//! - `{"fail_sign_in": "message"}`: answers the prompt with "sign in first" and that message, as an
//!   agent that only finds out when it's asked does.
//! - `{"exit": 3}`: the process exits mid-turn, as a crash would.
//! - `{"config": true}`: says `[model <id>, effort <id>]`, the session's settings as they are.
//! - `{"switch_model": "id"}`: the agent changes its own model and says so with a
//!   `config_option_update`, as an agent falling back to another model would.
//!
//! With `modes` in the script (`["default", "bypassPermissions"]`), sessions also offer a mode
//! setting (category `mode`, id `mode`), starting at the first; `{"config": true}` then adds
//! `, mode <id>`. With `"legacy_modes": true` too, the modes come the older way instead: as
//! `modes` in `session/new`'s and `session/load`'s answers, changed with `session/set_mode`.
//!
//! With `models` in the script, sessions offer a model and a reasoning effort as ACP session
//! settings (`configOptions`), shaped like Claude Code's and Codex's: the model's category is
//! `model`, the effort's `thought_level`, and each model has efforts of its own (one with none
//! offers no effort setting). `session/set_config_option` changes them; a model without the
//! session's effort moves to its last one. With `"config_refuse": true` it answers every change
//! with an error, and with `"config_exit": 3` it exits instead of answering.
//!
//! ```json
//! {"models": [{"id": "quick", "name": "Quick", "efforts": ["low", "high"]},
//!             {"id": "deep", "name": "Deep", "efforts": ["low", "high", "max"]}]}
//! ```
//!
//! `"first_session": 10` numbers new sessions from `fake-10` (default `fake-1`).
//!
//! `"exit_once_after_session": "/path/marker"` makes the agent exit while idle, once, a moment
//! after it opens a session (the marker file says it did).
//!
//! `"start_ms"` and `"session_ms"` make `initialize`, and `session/new` and `session/load`, take
//! that long, as a real
//! agent's start and its new sessions do (Claude Code's adapter starts a Claude Code process
//! for each session).
//!
//! `"sign_in": [{"id": "browser", "name": "Log in"}]` offers those ways to sign in, and answers
//! `session/new` with "sign in first" until the app calls `authenticate` with one of them. With
//! `"sign_in_late": true` sessions open without it, for `fail_sign_in` to ask for it later. With
//! `"sign_in_fails": "message"` that call fails with the message instead.
//!
//! `"refuse_session": "message"` answers every `session/new` with that error.
//!
//! `session/close` forgets the session.
//!
//! `session/load` works when `load_session` is true, except for ids in `lost_sessions`; it
//! replays one chunk ("replayed history") before answering, as the protocol says, and the app is
//! expected to drop it.

use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const SCRIPT_ENV: &str = "MM_FAKE_AGENT_SCRIPT";
const LOG_ENV: &str = "MM_FAKE_AGENT_LOG";

/// How long the agent waits for the app to answer a permission request or a tool call.
const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// The skills an agent would find in a new session's folder, where agents look for them.
fn skills_in(params: &Value) -> Vec<String> {
    let cwd = std::path::Path::new(params["cwd"].as_str().unwrap_or_default());
    let mut found = Vec::new();
    for place in [".agents/skills", ".claude/skills"] {
        for skill in std::fs::read_dir(cwd.join(place))
            .into_iter()
            .flatten()
            .flatten()
        {
            if skill.path().join("SKILL.md").is_file() {
                found.push(format!("{place}/{}", skill.file_name().to_string_lossy()));
            }
        }
    }
    found.sort();
    found
}

fn main() {
    let script = match std::env::var_os(SCRIPT_ENV) {
        Some(path) => match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                eprintln!("mm-fake-agent: can't read the script: {e}");
                std::process::exit(2);
            }
        },
        None => json!({}),
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<Value>(&line) {
                Ok(v) => {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
                Err(_) => eprintln!("mm-fake-agent: not JSON: {line}"),
            }
        }
    });
    // Real agents name sessions uniquely across runs; `first_session` lets a test's later run
    // number them on from an earlier one.
    let next_session = script
        .get("first_session")
        .and_then(Value::as_u64)
        .map_or(0, |n| n.saturating_sub(1));
    let folder = std::env::var_os(SCRIPT_ENV)
        .and_then(|p| std::path::PathBuf::from(p).parent().map(Into::into));
    let mut agent = Fake {
        script,
        folder,
        log: std::env::var_os(LOG_ENV).map(Into::into),
        rx,
        queued: VecDeque::new(),
        sessions: HashMap::new(),
        next_session,
        next_request: 1,
        signed_in: false,
    };
    while let Some(msg) = agent.next() {
        agent.handle(msg);
    }
}

struct Session {
    /// The MCP servers the app gave the session.
    mcp_servers: Value,
    mcp: Option<Mcp>,
    cancelled: bool,
    /// Its model and effort, with `models` in the script.
    model: String,
    effort: String,
    mode: String,
}

struct Fake {
    script: Value,
    /// The script's folder, where `wait_for_file` looks.
    folder: Option<std::path::PathBuf>,
    log: Option<std::path::PathBuf>,
    rx: mpsc::Receiver<Value>,
    /// Prompts that arrived while another one ran.
    queued: VecDeque<Value>,
    sessions: HashMap<String, Session>,
    next_session: u64,
    next_request: u64,
    /// The app called `authenticate`, with `sign_in` in the script.
    signed_in: bool,
}

impl Fake {
    fn next(&mut self) -> Option<Value> {
        match self.queued.pop_front() {
            Some(m) => Some(m),
            None => self.rx.recv().ok(),
        }
    }

    fn log(&self, entry: Value) {
        let Some(path) = &self.log else { return };
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{entry}");
        }
    }

    fn send(&self, msg: Value) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{msg}");
        let _ = out.flush();
    }

    fn respond(&self, id: &Value, result: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn error(&self, id: &Value, code: i64, message: &str) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
    }

    fn update(&self, session: &str, update: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": session, "update": update}}));
    }

    fn say(&self, session: &str, text: &str) {
        self.update(
            session,
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
        );
    }

    /// Handles one message from the app. Prompts run to their end here.
    fn handle(&mut self, msg: Value) {
        self.log(json!({"in": msg}));
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        match (method, id) {
            // A response nobody waits for (a permission answered after its turn ended).
            ("", _) => {}
            ("session/cancel", None) => {
                if let Some(s) = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .and_then(|sid| self.sessions.get_mut(sid))
                {
                    s.cancelled = true;
                }
            }
            (_, None) => {}
            ("session/prompt", Some(id)) => self.prompt(&id, &params),
            (method, Some(id)) => self.quick(method, &id, &params),
        }
    }

    /// Waits the script's `key` milliseconds, if it gives any: how long a real agent takes to
    /// start or to open a session.
    fn pause(&self, key: &str) {
        if let Some(ms) = self.script.get(key).and_then(Value::as_u64) {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    /// With `exit_once_after_session` naming a file that doesn't exist yet: makes it, then exits
    /// a moment after answering this `session/new`, with no turn running, as an agent that dies
    /// while idle does. Only once, so the agent the app starts next stays up.
    fn exit_once_idle(&self) {
        let Some(path) = self
            .script
            .get("exit_once_after_session")
            .and_then(Value::as_str)
        else {
            return;
        };
        if std::path::Path::new(path).exists() || std::fs::write(path, "").is_err() {
            return;
        }
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            std::process::exit(3);
        });
    }

    /// Every request but a prompt: answered at once, even while a prompt runs.
    fn quick(&mut self, method: &str, id: &Value, params: &Value) {
        match method {
            "initialize" => {
                self.pause("start_ms");
                let name = self
                    .script
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Fake agent");
                let load = self
                    .script
                    .get("load_session")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let ways = self.script.get("sign_in").cloned().unwrap_or(json!([]));
                self.respond(
                    id,
                    json!({"protocolVersion": 1,
                        "agentCapabilities": {"loadSession": load,
                            "sessionCapabilities": {"close": {}}},
                        "authMethods": ways,
                        "agentInfo": {"name": name, "version": "0.0.1"}}),
                );
            }
            "session/new" => {
                self.pause("session_ms");
                let late = self.script.get("sign_in_late").is_some();
                if self.script.get("sign_in").is_some() && !late && !self.signed_in {
                    return self.error(id, -32000, "sign in first");
                }
                if let Some(why) = self.script.get("refuse_session").and_then(Value::as_str) {
                    return self.error(id, -32603, why);
                }
                self.next_session += 1;
                let sid = format!("fake-{}", self.next_session);
                self.log(json!({"session": sid, "skills": skills_in(params)}));
                let (model, effort) = self.first_model();
                self.sessions.insert(
                    sid.clone(),
                    Session {
                        mcp_servers: params.get("mcpServers").cloned().unwrap_or(json!([])),
                        mcp: None,
                        cancelled: false,
                        model,
                        effort,
                        mode: self.first_mode(),
                    },
                );
                let mut result = json!({"sessionId": sid});
                if let Some(options) = self.config(&sid) {
                    result["configOptions"] = options;
                }
                if let Some(modes) = self.mode_state(&sid) {
                    result["modes"] = modes;
                }
                self.respond(id, result);
                self.exit_once_idle();
            }
            "session/close" => {
                if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                    self.sessions.remove(sid);
                }
                self.respond(id, json!({}));
            }
            "session/load" => {
                self.pause("session_ms");
                let sid = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let can = self
                    .script
                    .get("load_session")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let lost = self
                    .script
                    .get("lost_sessions")
                    .and_then(Value::as_array)
                    .is_some_and(|l| l.iter().any(|s| s.as_str() == Some(&sid)));
                if !can || lost || sid.is_empty() {
                    return self.error(id, -32602, "no such session");
                }
                let (model, effort) = self.first_model();
                self.sessions.insert(
                    sid.clone(),
                    Session {
                        mcp_servers: params.get("mcpServers").cloned().unwrap_or(json!([])),
                        mcp: None,
                        cancelled: false,
                        model,
                        effort,
                        mode: self.first_mode(),
                    },
                );
                self.say(&sid, "replayed history");
                let mut result = json!({});
                if let Some(options) = self.config(&sid) {
                    result["configOptions"] = options;
                }
                if let Some(modes) = self.mode_state(&sid) {
                    result["modes"] = modes;
                }
                self.respond(id, result);
            }
            "authenticate" => match self.script.get("sign_in_fails").and_then(Value::as_str) {
                Some(why) => {
                    let why = why.to_owned();
                    self.error(id, -32603, &why)
                }
                None => {
                    self.signed_in = true;
                    self.respond(id, json!({}))
                }
            },
            "session/set_config_option" => self.set_config(id, params),
            "session/set_mode" if self.legacy_modes() => {
                let sid = params["sessionId"].as_str().unwrap_or("").to_owned();
                let mode = params["modeId"].as_str().unwrap_or("").to_owned();
                if !self.modes().contains(&mode) {
                    return self.error(id, -32602, "no such mode");
                }
                match self.sessions.get_mut(&sid) {
                    Some(s) => s.mode = mode,
                    None => return self.error(id, -32602, "no such session"),
                }
                self.respond(id, json!({}));
            }
            _ => self.error(id, -32601, "the fake agent doesn't do that"),
        }
    }

    /// Takes what has arrived without waiting: cancels and quick requests are handled, prompts
    /// wait their turn, and a response to `want` is returned.
    fn drain(&mut self, want: Option<u64>, wait: Duration) -> Option<Value> {
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let msg = match self.rx.recv_timeout(left) {
                Ok(m) => m,
                Err(mpsc::RecvTimeoutError::Timeout) => return None,
                // The app is gone.
                Err(mpsc::RecvTimeoutError::Disconnected) => std::process::exit(0),
            };
            let is_response = msg.get("method").is_none();
            if is_response {
                let id = msg.get("id").and_then(Value::as_u64);
                self.log(json!({"in": msg}));
                if want.is_some() && id == want {
                    return Some(msg);
                }
                continue;
            }
            if msg.get("method").and_then(Value::as_str) == Some("session/prompt") {
                self.queued.push_back(msg);
            } else {
                self.handle(msg);
            }
        }
    }

    fn cancelled(&self, sid: &str) -> bool {
        self.sessions.get(sid).is_some_and(|s| s.cancelled)
    }

    fn prompt(&mut self, id: &Value, params: &Value) {
        let sid = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let Some(session) = self.sessions.get_mut(&sid) else {
            return self.error(id, -32602, "no such session");
        };
        session.cancelled = false;
        let texts: Vec<&str> = params
            .get("prompt")
            .and_then(Value::as_array)
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let last = texts.last().copied().unwrap_or("").trim().to_owned();
        let steps = self.steps_for(&last);
        let mut stop = "end_turn".to_owned();
        for step in steps {
            self.drain(None, Duration::ZERO);
            if self.cancelled(&sid) {
                stop = "cancelled".into();
                break;
            }
            match self.step(&sid, &step, &last) {
                Step::Go => {}
                Step::Stop(reason) => {
                    stop = reason;
                    break;
                }
                Step::Fail(message) => return self.error(id, -32603, &message),
                Step::SignIn(message) => return self.error(id, -32000, &message),
            }
        }
        if self.cancelled(&sid) {
            stop = "cancelled".into();
        }
        self.respond(id, json!({"stopReason": stop}));
    }

    fn steps_for(&self, text: &str) -> Vec<Value> {
        let picked = self
            .script
            .get("scenarios")
            .and_then(Value::as_array)
            .and_then(|all| {
                all.iter().find(|s| {
                    s.get("when")
                        .and_then(Value::as_str)
                        .is_some_and(|w| text.contains(w))
                })
            })
            .and_then(|s| s.get("steps"))
            .or_else(|| self.script.get("default"));
        match picked.and_then(Value::as_array) {
            Some(steps) => steps.clone(),
            None => vec![json!({"echo": true})],
        }
    }

    fn step(&mut self, sid: &str, step: &Value, last: &str) -> Step {
        let str_of = |k: &str| step.get(k).and_then(Value::as_str);
        if let Some(t) = str_of("say") {
            self.say(sid, t);
        } else if let Some(t) = str_of("thought") {
            self.update(
                sid,
                json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": t}}),
            );
        } else if step.get("echo").is_some() {
            self.say(sid, &format!("You asked: {last}"));
        } else if let Some(ms) = step.get("sleep_ms").and_then(Value::as_u64) {
            self.wait(sid, Duration::from_millis(ms));
        } else if let Some(ms) = step.get("wait_for_cancel").and_then(Value::as_u64) {
            self.wait(sid, Duration::from_millis(ms));
        } else if let Some(name) = str_of("wait_for_file") {
            let path = self.folder.as_ref().map(|f| f.join(name));
            let deadline = Instant::now() + ANSWER_WAIT;
            while Instant::now() < deadline
                && !self.cancelled(sid)
                && !path.as_ref().is_some_and(|p| p.exists())
            {
                self.drain(None, Duration::from_millis(10));
            }
        } else if let Some(p) = step.get("permission") {
            self.permission(sid, p);
        } else if let Some(call) = step.get("mcp") {
            let tool = call.get("tool").and_then(Value::as_str).unwrap_or("");
            let args = call.get("arguments").cloned().unwrap_or(json!({}));
            // Real agents report their tool calls, so the app sees a tool call between two
            // messages as they do.
            let req = self.next_request;
            self.next_request += 1;
            let call_id = format!("call-{req}");
            self.update(
                sid,
                json!({"sessionUpdate": "tool_call", "toolCallId": call_id,
                    "title": format!("mindmirror: {tool}"), "kind": "other", "status": "in_progress"}),
            );
            let result = self.call(sid, tool, args);
            let status = if result.is_ok() {
                "completed"
            } else {
                "failed"
            };
            self.update(
                sid,
                json!({"sessionUpdate": "tool_call_update", "toolCallId": call_id, "status": status}),
            );
            if let Err(e) = result {
                self.say(sid, &format!("[{tool} failed: {e}]"));
            }
        } else if let Some(edit) = step.get("edit") {
            if let Err(e) = self.edit(sid, edit) {
                self.say(sid, &format!("[edit failed: {e}]"));
            }
        } else if let Some(reason) = str_of("stop") {
            return Step::Stop(reason.into());
        } else if let Some(message) = str_of("fail") {
            return Step::Fail(message.into());
        } else if let Some(message) = str_of("fail_sign_in") {
            if !self.signed_in {
                return Step::SignIn(message.into());
            }
        } else if step.get("config").is_some() {
            let (model, effort, mode) = self
                .sessions
                .get(sid)
                .map(|s| (s.model.clone(), s.effort.clone(), s.mode.clone()))
                .unwrap_or_default();
            let mode = if self.modes().is_empty() {
                String::new()
            } else {
                format!(", mode {mode}")
            };
            self.say(sid, &format!("[model {model}, effort {effort}{mode}]"));
        } else if let Some(model) = str_of("switch_model") {
            if let Some(s) = self.sessions.get_mut(sid) {
                s.model = model.to_owned();
            }
            self.fit_effort(sid);
            if let Some(options) = self.config(sid) {
                self.update(
                    sid,
                    json!({"sessionUpdate": "config_option_update", "configOptions": options}),
                );
            }
        } else if let Some(code) = step.get("exit").and_then(Value::as_i64) {
            let _ = std::io::stdout().flush();
            std::process::exit(i32::try_from(code).unwrap_or(1));
        } else {
            eprintln!("mm-fake-agent: unknown step {step}");
        }
        Step::Go
    }

    /// The script's modes, if it has any.
    fn modes(&self) -> Vec<String> {
        self.script
            .get("modes")
            .and_then(Value::as_array)
            .map(|m| {
                m.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A new session's mode: the script's first.
    /// The script offers its modes the older way (`modes`, `session/set_mode`).
    fn legacy_modes(&self) -> bool {
        self.script.get("legacy_modes").and_then(Value::as_bool) == Some(true)
    }

    /// Session `sid`'s modes as the older `modes` field: `None` without `legacy_modes`.
    fn mode_state(&self, sid: &str) -> Option<Value> {
        let s = self.sessions.get(sid)?;
        (self.legacy_modes() && !self.modes().is_empty()).then(|| {
            json!({
                "currentModeId": s.mode,
                "availableModes": self.modes().iter().map(|m| json!({"id": m, "name": m}))
                    .collect::<Vec<_>>(),
            })
        })
    }

    fn first_mode(&self) -> String {
        self.modes().first().cloned().unwrap_or_default()
    }

    /// The script's models, if it has any.
    fn models(&self) -> Option<&Vec<Value>> {
        self.script
            .get("models")
            .and_then(Value::as_array)
            .filter(|m| !m.is_empty())
    }

    /// The efforts model `id` offers.
    fn efforts(&self, id: &str) -> Vec<String> {
        self.models()
            .and_then(|all| all.iter().find(|m| m["id"].as_str() == Some(id)))
            .and_then(|m| m.get("efforts").and_then(Value::as_array))
            .map(|e| {
                e.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A new session's model and effort: the first model and its first effort.
    fn first_model(&self) -> (String, String) {
        let model = self
            .models()
            .and_then(|m| m[0]["id"].as_str())
            .unwrap_or("")
            .to_owned();
        let effort = self.efforts(&model).first().cloned().unwrap_or_default();
        (model, effort)
    }

    /// A session whose model doesn't have its effort moves to the model's last one.
    fn fit_effort(&mut self, sid: &str) {
        let Some(model) = self.sessions.get(sid).map(|s| s.model.clone()) else {
            return;
        };
        let efforts = self.efforts(&model);
        if let Some(s) = self.sessions.get_mut(sid)
            && !efforts.contains(&s.effort)
        {
            s.effort = efforts.last().cloned().unwrap_or_default();
        }
    }

    /// Session `sid`'s settings as ACP `configOptions`, with `models` or `modes` in the script.
    fn config(&self, sid: &str) -> Option<Value> {
        let s = self.sessions.get(sid)?;
        let mut out = Vec::new();
        if let Some(models) = self.models() {
            out.push(json!({
                "id": "model", "name": "Model", "category": "model", "type": "select",
                "currentValue": s.model,
                "options": models.iter().map(|m| json!({"value": m["id"], "name": m["name"]}))
                    .collect::<Vec<_>>(),
            }));
            let efforts = self.efforts(&s.model);
            if !efforts.is_empty() {
                out.push(json!({
                    "id": "reasoning_effort", "name": "Reasoning effort",
                    "category": "thought_level", "type": "select", "currentValue": s.effort,
                    "options": efforts.iter().map(|e| json!({"value": e, "name": capitalized(e)}))
                        .collect::<Vec<_>>(),
                }));
            }
        }
        let modes = self.modes();
        if !modes.is_empty() && !self.legacy_modes() {
            out.push(json!({
                "id": "mode", "name": "Mode", "category": "mode", "type": "select",
                "currentValue": s.mode,
                "options": modes.iter().map(|m| json!({"value": m, "name": m}))
                    .collect::<Vec<_>>(),
            }));
        }
        (!out.is_empty()).then_some(Value::Array(out))
    }

    /// `session/set_config_option`: a model or effort the session offers, else an error.
    /// `config_refuse` in the script answers every one with an error, and `config_exit` exits
    /// with that code instead of answering.
    fn set_config(&mut self, id: &Value, params: &Value) {
        if let Some(code) = self.script.get("config_exit").and_then(Value::as_i64) {
            let _ = std::io::stdout().flush();
            std::process::exit(i32::try_from(code).unwrap_or(1));
        }
        if self.script.get("config_refuse").and_then(Value::as_bool) == Some(true) {
            return self.error(id, -32603, "settings can't be changed right now");
        }
        let sid = params["sessionId"].as_str().unwrap_or("").to_owned();
        let option = params["configId"].as_str().unwrap_or("");
        let value = params["value"].as_str().unwrap_or("").to_owned();
        let Some(model) = self.sessions.get(&sid).map(|s| s.model.clone()) else {
            return self.error(id, -32602, "no such session");
        };
        let known = self
            .models()
            .is_some_and(|m| m.iter().any(|m| m["id"].as_str() == Some(&value)));
        match option {
            "model" if known => {
                if let Some(s) = self.sessions.get_mut(&sid) {
                    s.model = value;
                }
                self.fit_effort(&sid);
            }
            "reasoning_effort" if self.efforts(&model).contains(&value) => {
                if let Some(s) = self.sessions.get_mut(&sid) {
                    s.effort = value;
                }
            }
            "mode" if self.modes().contains(&value) => {
                if let Some(s) = self.sessions.get_mut(&sid) {
                    s.mode = value;
                }
            }
            _ => return self.error(id, -32602, "no such setting or value"),
        }
        let options = self.config(&sid).unwrap_or(json!([]));
        self.respond(id, json!({"configOptions": options}));
    }

    /// Waits up to `d`, ending early when the turn is cancelled.
    fn wait(&mut self, sid: &str, d: Duration) {
        let deadline = Instant::now() + d;
        while Instant::now() < deadline && !self.cancelled(sid) {
            self.drain(None, Duration::from_millis(10));
        }
    }

    fn permission(&mut self, sid: &str, p: &Value) {
        let title = p
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Do a thing");
        let req = self.next_request;
        self.next_request += 1;
        let mut call = json!({
            "toolCallId": format!("call-{req}"),
            "title": title,
            "status": "pending",
        });
        if let Some(kind) = p.get("kind") {
            call["kind"] = kind.clone();
        }
        if let Some(paths) = p.get("paths").and_then(Value::as_array) {
            call["locations"] = paths.iter().map(|path| json!({"path": path})).collect();
        }
        if let Some(cmd) = p.get("command") {
            call["rawInput"] = json!({"command": cmd});
        }
        self.send(
            json!({"jsonrpc": "2.0", "id": req, "method": "session/request_permission",
            "params": {"sessionId": sid, "toolCall": call, "options": [
                {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "allow-always", "name": "Always allow", "kind": "allow_always"},
                {"optionId": "reject", "name": "Deny", "kind": "reject_once"}
            ]}}),
        );
        let outcome = match self.drain(Some(req), ANSWER_WAIT) {
            Some(r) => {
                let o = &r["result"]["outcome"];
                match o.get("outcome").and_then(Value::as_str) {
                    Some("selected") => o
                        .get("optionId")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned(),
                    Some(other) => other.to_owned(),
                    None => "error".into(),
                }
            }
            None => "no answer".into(),
        };
        self.log(json!({"permission": title, "outcome": outcome}));
        self.say(sid, &format!("[permission {title}: {outcome}]"));
    }

    /// Calls `tool` on the session's MCP server, starting it on first use.
    fn call(&mut self, sid: &str, tool: &str, args: Value) -> Result<Value, String> {
        let session = self.sessions.get_mut(sid).ok_or("no session")?;
        if session.mcp.is_none() {
            session.mcp = Some(Mcp::start(&session.mcp_servers)?);
        }
        let mcp = session.mcp.as_mut().ok_or("no MCP server")?;
        let result = mcp.call(tool, args);
        match &result {
            Ok(r) => self.log(json!({"mcp": tool, "result": r})),
            Err(e) => self.log(json!({"mcp": tool, "error": e})),
        }
        let r = result?;
        if r.get("isError").and_then(Value::as_bool) == Some(true) {
            let why = r["content"][0]["text"].as_str().unwrap_or("refused");
            return Err(why.to_owned());
        }
        Ok(r)
    }

    fn edit(&mut self, sid: &str, edit: &Value) -> Result<(), String> {
        let read = self.call(sid, "note_read", json!({}))?;
        let version = read["structuredContent"]["version"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                read["content"][0]["text"]
                    .as_str()
                    .and_then(|t| serde_json::from_str::<Value>(t).ok())
                    .and_then(|v| v["version"].as_str().map(str::to_owned))
            });
        let mut args = edit.clone();
        if let (Some(v), Some(obj)) = (version, args.as_object_mut()) {
            obj.insert("version".into(), json!(v));
        }
        self.call(sid, "note_propose_edit", args).map(|_| ())
    }
}

enum Step {
    Go,
    Stop(String),
    Fail(String),
    SignIn(String),
}

/// An MCP client over stdio, one call at a time.
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(servers: &Value) -> Result<Mcp, String> {
        let spec = servers
            .as_array()
            .and_then(|all| all.iter().find(|s| s.get("command").is_some()))
            .ok_or("the session has no stdio MCP server")?;
        let command = spec["command"].as_str().ok_or("no command")?;
        let mut cmd = Command::new(command);
        if let Some(args) = spec.get("args").and_then(Value::as_array) {
            cmd.args(args.iter().filter_map(Value::as_str));
        }
        if let Some(env) = spec.get("env").and_then(Value::as_array) {
            for e in env {
                if let (Some(k), Some(v)) = (e["name"].as_str(), e["value"].as_str()) {
                    cmd.env(k, v);
                }
            }
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("can't start {command}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut mcp = Mcp {
            child,
            stdin,
            stdout,
            next: 1,
        };
        mcp.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "mm-fake-agent", "version": "0.0.1"}}),
        )?;
        mcp.write(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(mcp)
    }

    fn write(&mut self, msg: Value) -> Result<(), String> {
        writeln!(self.stdin, "{msg}").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        self.write(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("the MCP server closed".into());
            }
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = msg.get("error") {
                return Err(e["message"].as_str().unwrap_or("error").to_owned());
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        self.request("tools/call", json!({"name": tool, "arguments": args}))
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `word` with its first letter in capitals.
fn capitalized(word: &str) -> String {
    let mut c = word.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
