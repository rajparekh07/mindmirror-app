//! Where A2UI comes from: MCP tool calls (`ui_show`, `ui_remove`) and fenced ```` ```a2ui ````
//! blocks in an agent's text.

use std::ops::Range;

use serde_json::Value;

use crate::error::{Cx, ErrorCode, UiError, UiErrors, ptr, type_name};
use crate::limits::Limits;
use crate::message::{DeleteSurface, Message, Slot, message};
use crate::read::{Obj, list};

/// One or more messages that arrived together. They are applied all or nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Payload {
    pub messages: Vec<Message>,
    /// A slot given with the tool call, used for surfaces that name none themselves.
    pub slot: Option<Slot>,
    /// Where each message sits in what the agent sent, for error paths.
    pointers: Vec<String>,
}

impl Payload {
    /// A payload built in code. Error paths point at `/0`, `/1`, ... (or `""` for one message).
    pub fn new(messages: Vec<Message>, slot: Option<Slot>) -> Self {
        let pointers = if messages.len() == 1 {
            vec![String::new()]
        } else {
            (0..messages.len()).map(|i| format!("/{i}")).collect()
        };
        Payload {
            messages,
            slot,
            pointers,
        }
    }

    fn from_parts(parts: Vec<(String, Message)>, slot: Option<Slot>) -> Self {
        let (pointers, messages) = parts.into_iter().unzip();
        Payload {
            messages,
            slot,
            pointers,
        }
    }

    /// JSON Pointer of message `i` in the agent's payload.
    pub fn pointer(&self, i: usize) -> String {
        self.pointers
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("/{i}"))
    }
}

fn too_big(len: usize, limits: &Limits) -> UiErrors {
    UiErrors::one(UiError::new(
        ErrorCode::LimitExceeded,
        "",
        format!(
            "The payload is {} KB; the limit is {} KB. Send fewer components at a time, or put long lists in the data model and use a template.",
            len.div_ceil(1024),
            limits.max_payload_bytes / 1024
        ),
    ))
}

fn parse_json(text: &str) -> Result<Value, UiErrors> {
    serde_json::from_str(text).map_err(|e| {
        UiErrors::one(UiError::new(
            ErrorCode::Parse,
            "",
            format!(
                "This is not valid JSON (line {}, column {}: {}).",
                e.line(),
                e.column(),
                e
            ),
        ))
    })
}

/// Reads a lone message or an array of messages.
fn messages(cx: &mut Cx, base: &str, v: &Value) -> Vec<(String, Message)> {
    match v {
        Value::Array(items) => {
            if items.is_empty() {
                cx.push(ErrorCode::Parse, base, "The list of messages is empty.");
            }
            items
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let at = ptr(base, i);
                    message(cx, &at, m).map(|m| (at, m))
                })
                .collect()
        }
        other => message(cx, base, other)
            .map(|m| (base.to_string(), m))
            .into_iter()
            .collect(),
    }
}

/// Parses A2UI text: one message, an array of messages, or JSON Lines (one message per line).
pub fn parse_text(text: &str, limits: &Limits) -> Result<Payload, UiErrors> {
    if text.len() > limits.max_payload_bytes {
        return Err(too_big(text.len(), limits));
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(UiErrors::one(UiError::new(
            ErrorCode::Parse,
            "",
            "The A2UI block is empty.",
        )));
    }
    let value = match parse_json(trimmed) {
        Ok(v) => v,
        Err(single) => {
            // Try JSON Lines before giving up.
            let lines: Vec<&str> = trimmed.lines().filter(|l| !l.trim().is_empty()).collect();
            if lines.len() < 2 {
                return Err(single);
            }
            let mut items = Vec::with_capacity(lines.len());
            for (i, line) in lines.iter().enumerate() {
                match serde_json::from_str::<Value>(line) {
                    Ok(v) => items.push(v),
                    Err(_) => {
                        let Some(mut e) = single.first().cloned() else {
                            return Err(single);
                        };
                        if trimmed.starts_with('{') {
                            e.message = format!(
                                "{} It also isn't JSON Lines: message {} doesn't parse on its own line.",
                                e.message,
                                i + 1
                            );
                        }
                        return Err(UiErrors::one(e));
                    }
                }
            }
            Value::Array(items)
        }
    };
    let mut cx = Cx::new();
    let msgs = messages(&mut cx, "", &value);
    cx.finish(Payload::from_parts(msgs, None))
}

/// Parses the arguments of the `ui_show` tool. Accepts:
///
/// - `{"messages": [...], "slot": "margin"}` (`slot` optional),
/// - one message object, or
/// - an array of messages.
pub fn parse_ui_show(args: &Value, limits: &Limits) -> Result<Payload, UiErrors> {
    let len = serde_json::to_string(args).map(|s| s.len()).unwrap_or(0);
    if len > limits.max_payload_bytes {
        return Err(too_big(len, limits));
    }
    let mut cx = Cx::new();
    if let Value::Object(map) = args
        && map.contains_key("messages")
    {
        let mut o = match Obj::new(&mut cx, "", args, "The ui_show arguments") {
            Some(o) => o,
            None => return cx.finish(empty()),
        };
        let msgs_v = o.get("messages");
        let slot_v = o.get("slot");
        o.finish(&mut cx);
        let slot = match slot_v {
            None => None,
            Some(Value::String(s)) => match Slot::parse(s) {
                Some(slot) => Some(slot),
                None => {
                    cx.push(
                        ErrorCode::PermissionDenied,
                        "/slot",
                        format!(
                            "Surfaces can go only in the {} slot; \"{s}\" isn't one.",
                            list(Slot::NAMES)
                        ),
                    );
                    None
                }
            },
            Some(other) => {
                cx.invalid(
                    "/slot",
                    format!("\"slot\" must be a string, not {}.", type_name(other)),
                );
                None
            }
        };
        let msgs = match msgs_v {
            Some(v @ Value::Array(_)) => messages(&mut cx, "/messages", v),
            Some(other) => {
                cx.push(
                    ErrorCode::Parse,
                    "/messages",
                    format!(
                        "\"messages\" must be an array of A2UI messages, not {}.",
                        type_name(other)
                    ),
                );
                Vec::new()
            }
            None => Vec::new(),
        };
        return cx.finish(Payload::from_parts(msgs, slot));
    }
    let msgs = messages(&mut cx, "", args);
    cx.finish(Payload::from_parts(msgs, None))
}

/// Parses the arguments of the `ui_remove` tool: `{"surfaceId": "..."}`.
pub fn parse_ui_remove(args: &Value) -> Result<Payload, UiErrors> {
    let mut cx = Cx::new();
    let Some(mut o) = Obj::new(&mut cx, "", args, "The ui_remove arguments") else {
        return cx.finish(empty());
    };
    let id = o.require(&mut cx, "surfaceId");
    o.finish(&mut cx);
    let surface_id = match id {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => {
            cx.invalid("/surfaceId", "\"surfaceId\" must be a non-empty string.");
            None
        }
        None => None,
    };
    let payload = Payload::new(
        surface_id
            .map(|surface_id| Message::DeleteSurface(DeleteSurface { surface_id }))
            .into_iter()
            .collect(),
        None,
    );
    cx.finish(payload)
}

fn empty() -> Payload {
    Payload::new(Vec::new(), None)
}

/// A fenced block marked `a2ui` in an agent's Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FencedBlock<'a> {
    /// Byte range of the whole block in the text, fences included.
    pub range: Range<usize>,
    /// The text between the fences.
    pub body: &'a str,
    /// False while the closing fence hasn't arrived yet (the answer is still streaming).
    pub closed: bool,
}

/// Finds ```` ```a2ui ```` (or `~~~a2ui`) blocks, following CommonMark's fence rules: up to three
/// spaces of indent, three or more backticks or tildes, closed by a fence of the same character
/// that is at least as long.
pub fn find_a2ui_blocks(text: &str) -> Vec<FencedBlock<'_>> {
    let mut blocks = Vec::new();
    let mut open: Option<(char, usize, bool, usize, usize)> = None; // (char, len, is_a2ui, block start, body start)
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        let indent = content.len() - content.trim_start_matches(' ').len();
        if indent > 3 {
            continue;
        }
        let rest = &content[indent..];
        let Some(fc) = rest.chars().next().filter(|c| *c == '`' || *c == '~') else {
            continue;
        };
        let run = rest.chars().take_while(|c| *c == fc).count();
        if run < 3 {
            continue;
        }
        let info = rest[run..].trim();
        match open {
            None => {
                if fc == '`' && info.contains('`') {
                    continue;
                }
                let lang = info.split_whitespace().next().unwrap_or("");
                open = Some((fc, run, lang.eq_ignore_ascii_case("a2ui"), start, pos));
            }
            Some((c, len, is_a2ui, bstart, body_start)) => {
                if fc == c && run >= len && info.is_empty() {
                    if is_a2ui {
                        blocks.push(FencedBlock {
                            range: bstart..pos,
                            body: &text[body_start..start],
                            closed: true,
                        });
                    }
                    open = None;
                }
            }
        }
    }
    if let Some((_, _, true, bstart, body_start)) = open {
        blocks.push(FencedBlock {
            range: bstart..text.len(),
            body: &text[body_start.min(text.len())..],
            closed: false,
        });
    }
    blocks
}
