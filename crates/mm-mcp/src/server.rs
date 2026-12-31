//! The MCP side: JSON-RPC 2.0 over stdio, one JSON message per line, as MCP's stdio transport
//! says. It answers `initialize`, `ping`, `tools/list` and `tools/call`, and forwards each tool
//! call to the app with an [`AppClient`].
//!
//! Nothing but JSON-RPC goes to the writer; problems are logged to stderr by the caller.
//! A tool that fails, for any reason, comes back as a tool result with `isError: true`, so the
//! agent reads why and can fix its call.

use std::io::{self, BufRead, Write};

use mm_ui::{Limits, parse_ui_remove, parse_ui_show};
use serde_json::{Map, Value, json};

use crate::client::AppClient;
use crate::tools::{self, ProposedEdit};
use crate::wire::{ErrorKind, LineError, WireReply, read_line, skip_line};

/// MCP versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Largest JSON-RPC line the server reads from the agent.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What agents read about the server as a whole: what the tools are for, then the guided-UI rule.
pub fn instructions() -> String {
    format!(
        "These tools act on the mindmirror note the user asked you from. \
Read the note with note_read. Propose text changes with note_propose_edit: the user sees a diff and \
decides. Show small native UI (checklists, pickers, forms, boards) with ui_show; its description lists \
the components you can use.\n\n{}",
        tools::UI_GUIDE
    )
}

/// The MCP server for one agent session.
#[derive(Debug)]
pub struct Server {
    /// `None` when the server was started outside mindmirror; every tool call then says so.
    client: Option<AppClient>,
    limits: Limits,
    /// The protocol version agreed in `initialize`.
    version: Option<String>,
}

impl Server {
    pub fn new(client: Option<AppClient>) -> Self {
        Server {
            client,
            limits: Limits::V1,
            version: None,
        }
    }

    /// Serves until the input ends. Returns an error only if writing fails.
    pub fn serve(&mut self, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        let mut input = input;
        loop {
            let line = match read_line(&mut input, MAX_MESSAGE_BYTES) {
                Ok(Some(line)) => line,
                Ok(None) => return Ok(()),
                Err(LineError::TooLong) => {
                    let more = skip_line(&mut input)?;
                    let msg = format!("The message is over {} KB.", MAX_MESSAGE_BYTES / 1024);
                    write_message(&mut output, &error_response(Value::Null, PARSE_ERROR, &msg))?;
                    if !more {
                        return Ok(());
                    }
                    continue;
                }
                Err(LineError::Io(e)) => return Err(e),
            };
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            if let Some(reply) = self.handle_line(&line) {
                write_message(&mut output, &reply)?;
            }
        }
    }

    /// Handles one line of input. Returns what to write back, if anything.
    pub fn handle_line(&mut self, line: &[u8]) -> Option<Value> {
        let msg: Value = match serde_json::from_slice(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(error_response(
                    Value::Null,
                    PARSE_ERROR,
                    &format!("Not valid JSON: {e}."),
                ));
            }
        };
        match msg {
            Value::Array(items) => {
                // JSON-RPC batches (MCP 2025-03-26). Later versions dropped them; answering
                // each is harmless.
                if items.is_empty() {
                    return Some(error_response(Value::Null, INVALID_REQUEST, "Empty batch."));
                }
                let replies: Vec<Value> =
                    items.into_iter().filter_map(|m| self.handle(m)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            other => self.handle(other),
        }
    }

    fn handle(&mut self, msg: Value) -> Option<Value> {
        let Value::Object(mut obj) = msg else {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "A JSON-RPC message must be an object.",
            ));
        };
        let id = obj.remove("id");
        let method = obj.remove("method");
        let params = obj.remove("params").unwrap_or(Value::Null);
        let Some(Value::String(method)) = method else {
            // A response (to nothing we sent) or garbage. Answer requests, ignore the rest.
            return match id {
                Some(_) if obj.contains_key("result") || obj.contains_key("error") => None,
                Some(id) => Some(error_response(
                    valid_id(id),
                    INVALID_REQUEST,
                    "The message has no \"method\".",
                )),
                None => None,
            };
        };
        // Notifications get no answer.
        let id = id?;
        if !matches!(id, Value::String(_) | Value::Number(_)) {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "\"id\" must be a string or a number.",
            ));
        }
        Some(match self.request(&method, &params) {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, msg)) => error_response(id, code, &msg),
        })
    }

    fn request(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => Ok(self.initialize(params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools::tool_list()})),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Err((INVALID_PARAMS, "tools/call needs a \"name\".".into()));
                };
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                if !tools::TOOL_NAMES.contains(&name) {
                    return Err((
                        INVALID_PARAMS,
                        format!(
                            "Unknown tool \"{}\". The tools are {}.",
                            name.chars().take(64).collect::<String>(),
                            tools::TOOL_NAMES.join(", ")
                        ),
                    ));
                }
                Ok(self.call(name, &args))
            }
            other => Err((
                METHOD_NOT_FOUND,
                format!(
                    "Method \"{}\" isn't supported.",
                    other.chars().take(64).collect::<String>()
                ),
            )),
        }
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let asked = params.get("protocolVersion").and_then(Value::as_str);
        let version = asked
            .filter(|v| PROTOCOL_VERSIONS.contains(v))
            .unwrap_or(PROTOCOL_VERSIONS[0])
            .to_string();
        self.version = Some(version.clone());
        json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "mindmirror", "version": env!("CARGO_PKG_VERSION")},
            "instructions": instructions(),
        })
    }

    /// Runs one tool. Always returns a tool result; failures set `isError`.
    pub fn call(&self, tool: &str, args: &Value) -> Value {
        // Check here first so the agent hears about a bad call even when the app is away.
        // The app checks again; it doesn't trust this process.
        let precheck = match tool {
            tools::UI_SHOW => parse_ui_show(args, &self.limits)
                .map(|_| ())
                .map_err(|e| e.to_tool_error()),
            tools::UI_REMOVE => parse_ui_remove(args)
                .map(|_| ())
                .map_err(|e| e.to_tool_error()),
            tools::NOTE_READ => tools::check_no_args(args),
            tools::NOTE_PROPOSE_EDIT => ProposedEdit::parse(args).map(|_| ()),
            _ => Err(format!("Unknown tool \"{tool}\".")),
        };
        if let Err(msg) = precheck {
            return self.tool_error(&msg);
        }
        let Some(client) = &self.client else {
            return self.tool_error(
                "This MCP server works only when mindmirror starts it for an agent session \
(MINDMIRROR_SOCKET and MINDMIRROR_TOKEN aren't set). Ask from a note in mindmirror.",
            );
        };
        match client.call(tool, args) {
            Ok(WireReply::Ok { text, data }) => self.tool_ok(text, data),
            Ok(WireReply::Error { kind, message }) => {
                let message = match kind {
                    ErrorKind::Ui | ErrorKind::Tool | ErrorKind::Session | ErrorKind::App => {
                        message
                    }
                    ErrorKind::Request => format!("mindmirror refused the call: {message}"),
                };
                self.tool_error(&message)
            }
            Err(e) => self.tool_error(&e.to_string()),
        }
    }

    fn structured(&self) -> bool {
        // structuredContent arrived in MCP 2025-06-18.
        self.version.as_deref().is_some_and(|v| v >= "2025-06-18")
    }

    fn tool_ok(&self, text: String, data: Value) -> Value {
        let mut r = Map::new();
        r.insert("content".into(), json!([{"type": "text", "text": text}]));
        if self.structured() && data.is_object() {
            r.insert("structuredContent".into(), data);
        }
        r.insert("isError".into(), Value::Bool(false));
        Value::Object(r)
    }

    fn tool_error(&self, message: &str) -> Value {
        json!({"content": [{"type": "text", "text": message}], "isError": true})
    }
}

fn valid_id(id: Value) -> Value {
    match id {
        Value::String(_) | Value::Number(_) => id,
        _ => Value::Null,
    }
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn write_message(out: &mut impl Write, v: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(v).map_err(io::Error::other)?;
    line.push(b'\n');
    out.write_all(&line)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Server {
        Server::new(None)
    }

    fn ask(s: &mut Server, v: Value) -> Value {
        s.handle_line(v.to_string().as_bytes()).expect("an answer")
    }

    #[test]
    fn initialize_agrees_a_version() {
        let mut s = server();
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "mindmirror");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let said = r["result"]["instructions"].as_str().unwrap_or_default();
        assert!(
            said.contains(crate::tools::UI_GUIDE),
            "agents that read the server's instructions get the guided-UI rule: {said}"
        );
        // An unknown version gets the newest we speak.
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
        );
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    }

    #[test]
    fn notifications_and_responses_get_no_answer() {
        let mut s = server();
        assert!(
            s.handle_line(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .is_none()
        );
        assert!(
            s.handle_line(br#"{"jsonrpc":"2.0","id":5,"result":{}}"#)
                .is_none()
        );
    }

    #[test]
    fn bad_messages_get_json_rpc_errors() {
        let mut s = server();
        let r = s.handle_line(b"{not json").unwrap();
        assert_eq!(r["error"]["code"], PARSE_ERROR);
        assert_eq!(r["id"], Value::Null);
        let r = s.handle_line(b"42").unwrap();
        assert_eq!(r["error"]["code"], INVALID_REQUEST);
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}),
        );
        assert_eq!(r["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(r["id"], 3);
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": {"x": 1}, "method": "ping"}),
        );
        assert_eq!(r["error"]["code"], INVALID_REQUEST);
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {}}),
        );
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "shell"}}),
        );
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
        let r = s.handle_line(b"[]").unwrap();
        assert_eq!(r["error"]["code"], INVALID_REQUEST);
    }

    #[test]
    fn batches_are_answered_in_order() {
        let mut s = server();
        let r = s
            .handle_line(
                br#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"x"},{"jsonrpc":"2.0","id":2,"method":"ping"}]"#,
            )
            .unwrap();
        let ids: Vec<&Value> = r.as_array().unwrap().iter().map(|m| &m["id"]).collect();
        assert_eq!(ids, [&json!(1), &json!(2)]);
    }

    #[test]
    fn without_the_app_tools_explain_how_to_start_them() {
        let mut s = server();
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "note_read", "arguments": {}}}),
        );
        assert_eq!(r["result"]["isError"], true);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("MINDMIRROR_SOCKET"), "{text}");
    }

    #[test]
    fn a_bad_payload_is_a_tool_error_even_without_the_app() {
        let mut s = server();
        let r = ask(
            &mut s,
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "ui_show", "arguments": {"messages": [{"version": "1.0", "createSurface": {"surfaceId": "s", "components": [{"id": "root", "component": "Video"}]}}]}}}),
        );
        assert_eq!(r["result"]["isError"], true);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Nothing in it was applied"), "{text}");
    }

    #[test]
    fn serve_reads_lines_skips_long_ones_and_stops_at_the_end() {
        let mut s = server();
        let mut input = Vec::new();
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\n");
        input.extend(std::iter::repeat_n(b'x', MAX_MESSAGE_BYTES + 10));
        input.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
        let mut out = Vec::new();
        s.serve(io::Cursor::new(input), &mut out).unwrap();
        let lines: Vec<Value> = out
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .map(|l| serde_json::from_slice(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1]["error"]["code"], PARSE_ERROR);
        assert_eq!(lines[2]["id"], 2);
    }
}
