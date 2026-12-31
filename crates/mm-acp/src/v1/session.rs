//! [`AgentConnection`] for [`AcpConnection`]: opening, loading and closing
//! sessions, prompts, sign-in, session settings and cancelling.

use std::path::PathBuf;

use agent_client_protocol::JsonRpcRequest;
use agent_client_protocol::v1::schema as acp;
use futures::future::BoxFuture;

use super::map::{agent_error, map_block, map_mcp, map_stop};
use super::options::{keep_legacy_mode, map_options, with_modes};
use super::{AcpConnection, gone};
use crate::types::*;
use crate::{AgentConnection, lock};

impl AgentConnection for AcpConnection {
    fn info(&self) -> &AgentInfo {
        &self.info
    }

    fn new_session(&self, options: NewSession) -> BoxFuture<'_, Result<SessionId>> {
        Box::pin(async move {
            let (cwd, mcp_servers, meta) = self.session_setup(options);
            let mut request = acp::NewSessionRequest::new(cwd).mcp_servers(mcp_servers);
            request.meta = meta;
            let response = self.call(request).await?;
            let id = response.session_id.0.to_string();
            self.keep_options(id.clone(), response.config_options, response.modes);
            Ok(SessionId(id))
        })
    }

    fn load_session(&self, session: SessionId, options: NewSession) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            if !self.info.can_load_sessions {
                return Err(Error::Agent(
                    "the agent can't reopen earlier sessions".into(),
                ));
            }
            let (cwd, mcp_servers, meta) = self.session_setup(options);
            let mut request =
                acp::LoadSessionRequest::new(acp::SessionId::new(session.0.clone()), cwd)
                    .mcp_servers(mcp_servers);
            request.meta = meta;
            let response = self.call(request).await?;
            self.keep_options(session.0, response.config_options, response.modes);
            Ok(())
        })
    }

    fn prompt(
        &self,
        session: SessionId,
        blocks: Vec<PromptBlock>,
    ) -> BoxFuture<'_, Result<StopReason>> {
        Box::pin(async move {
            let request = acp::PromptRequest::new(
                acp::SessionId::new(session.0),
                blocks.into_iter().map(map_block).collect(),
            );
            // Detach-free: dropping this future sends $/cancel_request for the
            // JSON-RPC call; `cancel` is the polite way to stop a turn.
            let response = self.call(request).await?;
            Ok(map_stop(response.stop_reason))
        })
    }

    fn authenticate(&self, method: &str) -> BoxFuture<'_, Result<()>> {
        let method = method.to_owned();
        Box::pin(async move {
            match self.info.sign_in.iter().find(|m| m.id == method) {
                Some(m) if m.kind == SignInKind::Agent => {}
                Some(_) => {
                    return Err(Error::Agent(format!(
                        "“{method}” is a sign-in the agent's own program runs in a terminal"
                    )));
                }
                None => {
                    return Err(Error::Agent(format!(
                        "the agent didn't offer a sign-in called “{method}”"
                    )));
                }
            }
            self.call(acp::AuthenticateRequest::new(method)).await?;
            Ok(())
        })
    }

    fn options(&self, session: &SessionId) -> Vec<SessionOption> {
        lock(&self.options)
            .get(&session.0)
            .cloned()
            .unwrap_or_default()
    }

    fn set_option(
        &self,
        session: SessionId,
        option: &str,
        value: &str,
    ) -> BoxFuture<'_, Result<Vec<SessionOption>>> {
        let (option, value) = (option.to_owned(), value.to_owned());
        Box::pin(async move {
            let offered = self.options(&session);
            match offered.iter().find(|o| o.id == option) {
                Some(o) if o.offers(&value) => {}
                Some(o) => {
                    return Err(Error::Agent(format!("{} has no value “{value}”", o.name)));
                }
                None => {
                    return Err(Error::Agent(format!(
                        "the agent offers no setting called “{option}”"
                    )));
                }
            }
            if option == LEGACY_MODE {
                self.call(acp::SetSessionModeRequest::new(
                    acp::SessionId::new(session.0.clone()),
                    value.clone(),
                ))
                .await?;
                let mut kept = lock(&self.options);
                let options = kept.entry(session.0).or_insert(offered);
                if let Some(o) = options.iter_mut().find(|o| o.id == LEGACY_MODE) {
                    o.current = value;
                }
                return Ok(options.clone());
            }
            let (option_id, value_id) = (option.clone(), value.clone());
            let request = acp::SetSessionConfigOptionRequest::new(
                acp::SessionId::new(session.0.clone()),
                option,
                acp::SessionConfigOptionValue::value_id(value),
            );
            let response = self.call(request).await?;
            let mut options = map_options(response.config_options);
            let mut kept = lock(&self.options);
            if options.is_empty() {
                // An answer that lists nothing (or one that didn't read) isn't the agent dropping
                // every setting: keep what was known, with the new value.
                options = kept.get(&session.0).cloned().unwrap_or(offered);
                if let Some(o) = options.iter_mut().find(|o| o.id == option_id) {
                    o.current = value_id;
                }
            }
            // After the fallback: a list without a mode keeps the older modes' one.
            if let Some(before) = kept.get(&session.0) {
                options = keep_legacy_mode(options, before);
            }
            kept.insert(session.0, options.clone());
            Ok(options)
        })
    }

    fn close_session(&self, session: SessionId) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            if !self.info.can_close_sessions {
                return Err(Error::Agent("the agent can't close sessions".into()));
            }
            let request = acp::CloseSessionRequest::new(acp::SessionId::new(session.0.clone()));
            self.call(request).await?;
            lock(&self.options).remove(&session.0);
            Ok(())
        })
    }

    fn cancel(&self, session: SessionId) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            // The protocol asks the client to answer open permission requests
            // for the session as cancelled.
            if let Some(list) = lock(&self.pending).remove(&session.0) {
                for (_, signal) in list {
                    let _ = signal.send(());
                }
            }
            self.cx
                .send_notification(acp::CancelNotification::new(acp::SessionId::new(session.0)))
                .map_err(|e| self.fail(e))
        })
    }
}

impl AcpConnection {
    /// Sends `request` and waits for the agent's answer. A failure is mapped by [`Self::fail`].
    async fn call<R: JsonRpcRequest>(&self, request: R) -> Result<R::Response> {
        self.cx
            .send_request(request)
            .block_task()
            .await
            .map_err(|e| self.fail(e))
    }

    /// What `session/new` and `session/load` both send: the folder the session works in (the
    /// connection's working folder unless `options` names one), its MCP servers and its `_meta`.
    fn session_setup(
        &self,
        options: NewSession,
    ) -> (PathBuf, Vec<acp::McpServer>, Option<acp::Meta>) {
        let cwd = options
            .cwd
            .unwrap_or_else(|| self.scope.root().to_path_buf());
        let mcp_servers = options.mcp_servers.into_iter().map(map_mcp).collect();
        (cwd, mcp_servers, options.meta)
    }

    /// Keeps `session`'s settings as `session/new` or `session/load` answered them, with a mode
    /// setting made from the agent's older session modes when it offers those.
    fn keep_options(
        &self,
        session: String,
        config_options: Option<Vec<acp::SessionConfigOption>>,
        modes: Option<acp::SessionModeState>,
    ) {
        let options = with_modes(map_options(config_options.unwrap_or_default()), modes);
        lock(&self.options).insert(session, options);
    }

    /// Maps a failed call, reporting [`Error::Closed`] once the agent is gone.
    fn fail(&self, e: agent_client_protocol::Error) -> Error {
        if gone(&e) || self.cx.is_incoming_closed() {
            Error::Closed
        } else {
            agent_error(e)
        }
    }
}
