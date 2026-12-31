//! Turning ACP schema values into this crate's types and back: sign-in
//! methods, errors, permission choices and answers, MCP servers, prompt
//! blocks, stop reasons, tool calls and session updates.

use std::path::PathBuf;

use agent_client_protocol::v1::schema as acp;
use serde::Serialize;

use super::options::map_options;
use crate::types::*;

pub(super) fn map_sign_in(m: &acp::AuthMethod) -> SignInMethod {
    let kind = match m {
        acp::AuthMethod::Terminal(t) => SignInKind::Terminal {
            args: t.args.clone(),
            env: t.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        },
        // `Agent`, and any kind a later schema adds: the agent handles it through
        // `authenticate`. mindmirror only ever calls that when the user presses the method's
        // button, so an unknown kind can't sign in on its own.
        _ => SignInKind::Agent,
    };
    SignInMethod {
        id: m.id().0.to_string(),
        name: m.name().to_owned(),
        description: m.description().map(str::to_owned),
        kind,
    }
}

pub(super) fn agent_error(e: agent_client_protocol::Error) -> Error {
    if e.code == agent_client_protocol::ErrorCode::AUTH_REQUIRED {
        Error::AuthRequired(e.to_string())
    } else {
        Error::Agent(e.to_string())
    }
}

pub(super) fn fs_error(e: std::io::Error) -> agent_client_protocol::Error {
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => agent_client_protocol::ErrorCode::RESOURCE_NOT_FOUND,
        std::io::ErrorKind::PermissionDenied => agent_client_protocol::ErrorCode::INVALID_PARAMS,
        _ => agent_client_protocol::ErrorCode::INTERNAL_ERROR,
    };
    agent_client_protocol::Error::new(code, e.to_string())
}

pub(super) fn decide(
    options: &[acp::PermissionOption],
    decision: PermissionDecision,
) -> acp::RequestPermissionOutcome {
    let picked = match decision {
        PermissionDecision::Select(id) => options.iter().find(|o| o.option_id.0.as_ref() == id),
        PermissionDecision::Deny => None,
    }
    .or_else(|| {
        options
            .iter()
            .find(|o| o.kind == acp::PermissionOptionKind::RejectOnce)
            .or_else(|| {
                options
                    .iter()
                    .find(|o| o.kind == acp::PermissionOptionKind::RejectAlways)
            })
    });
    match picked {
        Some(o) => acp::RequestPermissionOutcome::Selected(acp::SelectedPermissionOutcome::new(
            o.option_id.clone(),
        )),
        None => acp::RequestPermissionOutcome::Cancelled,
    }
}

pub(super) fn map_choice(o: &acp::PermissionOption) -> PermissionChoice {
    PermissionChoice {
        id: o.option_id.0.to_string(),
        name: o.name.clone(),
        kind: match o.kind {
            acp::PermissionOptionKind::AllowOnce => PermissionKind::AllowOnce,
            acp::PermissionOptionKind::AllowAlways => PermissionKind::AllowAlways,
            acp::PermissionOptionKind::RejectOnce => PermissionKind::RejectOnce,
            _ => PermissionKind::RejectAlways,
        },
    }
}

pub(super) fn map_mcp(spec: McpServerSpec) -> acp::McpServer {
    match spec {
        McpServerSpec::Stdio {
            name,
            command,
            args,
            env,
        } => acp::McpServer::Stdio(
            acp::McpServerStdio::new(name, command).args(args).env(
                env.into_iter()
                    .map(|(k, v)| acp::EnvVariable::new(k, v))
                    .collect(),
            ),
        ),
        McpServerSpec::Http { name, url, headers } => acp::McpServer::Http(
            acp::McpServerHttp::new(name, url).headers(
                headers
                    .into_iter()
                    .map(|(k, v)| acp::HttpHeader::new(k, v))
                    .collect(),
            ),
        ),
    }
}

pub(super) fn map_block(block: PromptBlock) -> acp::ContentBlock {
    match block {
        PromptBlock::Text(text) => acp::ContentBlock::Text(acp::TextContent::new(text)),
        PromptBlock::Link { uri, name } => {
            acp::ContentBlock::ResourceLink(acp::ResourceLink::new(name, uri))
        }
        PromptBlock::Image { data, mime_type } => {
            acp::ContentBlock::Image(acp::ImageContent::new(data, mime_type))
        }
    }
}

pub(super) fn map_stop(reason: acp::StopReason) -> StopReason {
    match reason {
        acp::StopReason::EndTurn => StopReason::EndTurn,
        acp::StopReason::MaxTokens => StopReason::MaxTokens,
        acp::StopReason::MaxTurnRequests => StopReason::MaxTurnRequests,
        acp::StopReason::Refusal => StopReason::Refusal,
        acp::StopReason::Cancelled => StopReason::Cancelled,
        #[allow(unreachable_patterns)]
        _ => StopReason::Other,
    }
}

fn json<T: Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

fn tag<T: Serialize>(value: &T) -> String {
    match json(value) {
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    }
}

fn map_status(status: acp::ToolCallStatus) -> ToolStatus {
    match status {
        acp::ToolCallStatus::Pending => ToolStatus::Pending,
        acp::ToolCallStatus::InProgress => ToolStatus::InProgress,
        acp::ToolCallStatus::Completed => ToolStatus::Completed,
        _ => ToolStatus::Failed,
    }
}

pub(super) fn map_patch(update: acp::ToolCallUpdate) -> ToolCallPatch {
    let f = update.fields;
    ToolCallPatch {
        id: update.tool_call_id.0.to_string(),
        title: f.title,
        kind: f.kind.as_ref().map(tag),
        status: f.status.map(map_status),
        locations: f
            .locations
            .map(|l| l.into_iter().map(|l| l.path).collect::<Vec<PathBuf>>()),
        raw_input: f.raw_input,
        content: f.content.as_ref().map(json),
    }
}

pub(super) fn map_update(update: acp::SessionUpdate) -> Update {
    match update {
        acp::SessionUpdate::AgentMessageChunk(chunk) => match chunk.content {
            acp::ContentBlock::Text(t) => Update::AgentText(t.text),
            other => Update::AgentContent(json(&other)),
        },
        acp::SessionUpdate::AgentThoughtChunk(chunk) => match chunk.content {
            acp::ContentBlock::Text(t) => Update::AgentThought(t.text),
            other => Update::AgentContent(json(&other)),
        },
        acp::SessionUpdate::UserMessageChunk(chunk) => match chunk.content {
            acp::ContentBlock::Text(t) => Update::UserText(t.text),
            other => Update::Other {
                kind: "user_message_chunk".into(),
                raw: json(&other),
            },
        },
        acp::SessionUpdate::ToolCall(call) => Update::ToolCall(ToolCall {
            id: call.tool_call_id.0.to_string(),
            title: call.title.clone(),
            kind: tag(&call.kind),
            status: map_status(call.status),
            locations: call.locations.iter().map(|l| l.path.clone()).collect(),
            raw_input: call.raw_input.clone(),
            content: json(&call.content),
        }),
        acp::SessionUpdate::ToolCallUpdate(update) => Update::ToolCallUpdate(map_patch(update)),
        acp::SessionUpdate::Plan(plan) => Update::Plan(json(&plan)),
        acp::SessionUpdate::ConfigOptionUpdate(update) => {
            Update::Options(map_options(update.config_options))
        }
        other => {
            let raw = json(&other);
            let kind = raw
                .get("sessionUpdate")
                .and_then(|k| k.as_str())
                .unwrap_or("unknown")
                .to_owned();
            Update::Other { kind, raw }
        }
    }
}
