//! Taking in what the agents send: each frame's messages, the answer text, the end of a turn
//! and failures, and dropping or restarting an agent's link.

use mm_acp::StopReason;

use super::{AskError, AskEvent, Asks, FromAgent, PermissionEnd, Permitted, Seen, Status, link};

impl Asks {
    /// Takes in everything the agents sent since the last frame. True when anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            self.receive(msg);
            changed = true;
        }
        if self.restart.is_some() && self.idle() {
            self.drop_link();
        }
        // Not while an answer streams: starting an agent's session takes a moment of the
        // machine, and the answer shouldn't share it.
        if self.rewarm && self.idle() {
            self.warm_up();
        }
        let mut named = Vec::new();
        for (agent, (_, rx)) in &self.named_links {
            while let Ok(msg) = rx.try_recv() {
                named.push((agent.clone(), msg));
            }
        }
        for (agent, mut msg) in named {
            changed = true;
            match &mut msg {
                FromAgent::Options { thread, options } => {
                    let (thread, options) = (*thread, std::mem::take(options));
                    self.took_options(agent, thread, options);
                    continue;
                }
                // The name an agent gives itself is never shown: it could pass for another
                // agent's, or for mindmirror's own. It keeps the name settings gave it.
                FromAgent::Agent { .. } => continue,
                // Request ids are the app's own, so cards from two agents never mix.
                FromAgent::Permission { request, .. } => {
                    let id = self.next_permit;
                    self.next_permit += 1;
                    self.named_permits.insert(id, (agent.clone(), request.id));
                    request.id = id;
                }
                FromAgent::PermissionClosed { id, .. } => {
                    let mine = self
                        .named_permits
                        .iter()
                        .find(|(_, (a, own))| *a == agent && own == id)
                        .map(|(mine, _)| *mine);
                    match mine {
                        Some(m) => {
                            self.named_permits.remove(&m);
                            *id = m;
                        }
                        None => continue,
                    }
                }
                _ => {}
            }
            // Messages from another agent speak with its name.
            let name = self.name_for(&agent);
            let default = std::mem::replace(&mut self.agent, name);
            self.receive(msg);
            self.agent = default;
        }
        changed
    }

    /// No turn of the default agent is running or waiting to run, so it can stop without
    /// cutting one off. Answers from agents named with @ have links of their own.
    pub fn idle(&self) -> bool {
        self.answers
            .values()
            .filter(|a| !self.thread_agent.contains_key(&a.thread))
            .all(|a| !a.status.in_flight() && !a.ending && !a.queued && !a.signing_in)
    }

    /// Settings chose another agent (or another folder): the next ask starts it. The running
    /// agent stops now when nothing is in flight, else once the running turns end; until then
    /// its permission requests are still checked against its own rules (`id` takes over after).
    /// Follow-ups after the switch start new sessions with the new agent.
    pub fn restart_agent(&mut self, id: &str, name: &str) {
        self.agent = name.to_owned();
        self.default_agent = id.to_owned();
        self.restart = Some(id.to_owned());
        if self.link.is_none() || self.idle() {
            self.drop_link();
        }
    }

    /// Stops the agent. Sessions were the old agent's, so each thread's setup (its MCP server)
    /// goes to the next link again, and the next agent's rules apply.
    fn drop_link(&mut self) {
        self.link = None;
        self.set_up.clear();
        // The sessions opened ahead were the old agent's; the new one gets its own.
        self.spare = None;
        self.resumed_ahead = None;
        self.rewarm = true;
        // The default agent's sessions are gone, and with them their settings; threads of
        // agents named with @ keep theirs.
        let named = &self.thread_agent;
        self.thread_options.retain(|t, _| named.contains_key(t));
        if let Some(id) = self.restart.take() {
            self.agent_id = id;
        }
    }

    /// Whether an agent link is running (for tests).
    #[cfg(test)]
    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }

    /// Applies one message from the agent.
    pub fn receive(&mut self, msg: FromAgent) {
        // A message about an answer speaks with the name of the agent that answers it, so a
        // failure from an old default after a switch still names that agent.
        let agent = match link::FromAgent::ask(&msg) {
            Some(ask) if self.answers.contains_key(ask) => self.answered_by(ask).to_owned(),
            _ => self.agent.clone(),
        };
        match msg {
            // As for agents named with @, the name it gives itself is never shown. The running
            // default keeps its settings name, or the last one settings gave it if it was removed
            // while busy; a link that is no longer the default (a switch waiting on a turn) never
            // renames the new one.
            FromAgent::Agent { .. } => {
                if self.link_agent == self.default_agent
                    && self.restart.is_none()
                    && let Some(name) = self.known_name(&self.link_agent)
                {
                    self.agent = name;
                }
            }
            FromAgent::Options { thread, options } => {
                let agent = self.link_agent.clone();
                self.took_options(agent, thread, options);
            }
            FromAgent::Text { ask, chunk } => {
                // Text after a stop is the agent finishing its sentence; the user said stop.
                if let Some(a) = self.answers.get_mut(&ask)
                    && a.status.in_flight()
                {
                    if a.body.is_empty() {
                        crate::timing::mark(&ask, "first text in the answer");
                    }
                    a.push_text(&chunk);
                    self.log.record(&AskEvent::Text { ask, chunk });
                }
            }
            FromAgent::Activity { ask, title } => {
                if let Some(a) = self.answers.get_mut(&ask) {
                    // Text after a tool call is the agent's next message.
                    a.after_tool = true;
                    if title.trim().is_empty() {
                        return;
                    }
                    if a.status.in_flight() {
                        self.log.record(&AskEvent::Tool {
                            ask: ask.clone(),
                            title: title.clone(),
                        });
                    }
                    if a.status == Status::Waiting {
                        a.activity = Some(title);
                    }
                }
            }
            FromAgent::Permission { ask, request } => self.permission(&ask, request),
            FromAgent::PermissionClosed { ask, id, why } => {
                let Some(a) = self.answers.get_mut(&ask) else {
                    return;
                };
                // Already answered or cleared on this side.
                let Some(i) = a.permissions.iter().position(|p| p.id == id) else {
                    return;
                };
                let p = a.permissions.remove(i);
                let reason = match why {
                    PermissionEnd::TimedOut => "because nobody answered in time",
                    PermissionEnd::TurnEnded => "because the answer ended before you chose",
                    PermissionEnd::Stopped => "because you stopped the answer",
                };
                self.close_card(&ask, p, reason);
            }
            FromAgent::Denied { ask, tool, stopped } => {
                let note = if stopped {
                    format!("Denied: {tool}, because you stopped the answer.")
                } else {
                    format!(
                        "{agent} asked for {tool} but offered no way to allow it, so mindmirror said no."
                    )
                };
                if let Some(a) = self.answers.get_mut(&ask) {
                    a.notes.push(note);
                }
                self.log.record(&AskEvent::Permission {
                    ask,
                    title: tool,
                    kind: None,
                    answer: Permitted::Closed,
                });
            }
            FromAgent::NewSession { ask } => {
                if let Some(a) = self.answers.get_mut(&ask) {
                    a.notes.push(format!(
                        "{agent} restarted, so this follow-up starts a new conversation."
                    ));
                    self.log.record(&AskEvent::NewSession { ask });
                }
            }
            FromAgent::Session {
                ask,
                session,
                resumed,
            } => {
                if self.answers.contains_key(&ask) {
                    self.saw(&ask, Seen::Worked);
                    // The agent whose session it is: an @mentioned agent's sessions are its own.
                    let agent = self.rule_agent(&ask);
                    self.log.record(&AskEvent::Session {
                        ask,
                        session,
                        resumed,
                        agent,
                    });
                }
            }
            FromAgent::Done { ask, stop } => {
                crate::timing::end(&ask, "answer done");
                self.saw(&ask, Seen::Worked);
                self.close_all(&ask);
                if let Some(p) = self.held_card(&ask) {
                    if matches!(stop, StopReason::Cancelled | StopReason::Refusal) {
                        self.close_card(&ask, p, "because the answer didn't finish");
                    } else {
                        self.permission(&ask, p);
                    }
                }
                let Some(a) = self.answers.get_mut(&ask) else {
                    return;
                };
                if !a.status.in_flight() {
                    // Already stopped by the user; the agent confirms.
                    return self.ended(&ask);
                }
                a.activity = None;
                a.status = match stop {
                    StopReason::Cancelled => Status::Stopped,
                    StopReason::Refusal => Status::Failed {
                        message: format!("{agent} declined to answer this."),
                        detail: None,
                    },
                    _ if a.body.trim().is_empty() && !a.has_ui && !a.proposed => Status::Failed {
                        message: format!("{agent} finished without an answer."),
                        detail: None,
                    },
                    StopReason::MaxTokens | StopReason::MaxTurnRequests => {
                        a.notes.push("The answer was cut short.".into());
                        Status::Done
                    }
                    StopReason::EndTurn | StopReason::Other => Status::Done,
                };
                a.answered |= a.status == Status::Done && (a.can_keep() || a.edited);
                let (status, thread) = (a.status.clone(), a.thread);
                // Only an answer the agent says it finished goes in by itself. One cut short (out
                // of tokens or turns), or ended for a reason this version doesn't know (a newer
                // ACP's, which could be another kind of cut-short), waits for Keep. An answer
                // with cards waits in the preview for the user's own Insert, even from an agent
                // whose answers are always kept; one that only changed a card already in the note
                // has nothing to insert.
                let finished = matches!(stop, StopReason::EndTurn);
                let kept = status == Status::Done
                    && finished
                    && a.can_keep()
                    && (!a.has_ui || (!a.new_cards && a.changed_card()))
                    && self.rules.keeps_answers(&self.rule_agent(&ask));
                if kept && !self.auto_keep.contains(&ask) {
                    self.auto_keep.push(ask.clone());
                }
                let agent = self.answered_by(&ask).to_owned();
                self.log.record(&AskEvent::Ended { ask, status, agent });
                self.flush(thread);
            }
            FromAgent::SignedIn { ask } => {
                let Some(a) = self.answers.get_mut(&ask) else {
                    return;
                };
                if a.signing_in {
                    a.signing_in = false;
                    a.sign_in.clear();
                    self.retry(&ask);
                }
            }
            FromAgent::Failed { ask, error } => {
                match &error {
                    AskError::Start(why) => self.saw(&ask, Seen::NotStarted(why.clone())),
                    AskError::SignIn(s) => self.saw(&ask, Seen::SignIn(s.methods.clone())),
                    AskError::Crashed(_) | AskError::Agent(_) => {}
                }
                self.close_all(&ask);
                if let Some(p) = self.held_card(&ask) {
                    self.close_card(&ask, p, "because the answer didn't finish");
                }
                let Some(a) = self.answers.get_mut(&ask) else {
                    return;
                };
                a.setup = matches!(error, AskError::Start(_) | AskError::SignIn(_));
                if a.signing_in {
                    // The sign-in itself failed: the answer stays failed, saying so.
                    a.signing_in = false;
                    let (message, detail) = match error {
                        AskError::SignIn(s) => {
                            a.sign_in = s.methods;
                            (format!("{agent} still needs you to sign in."), None)
                        }
                        AskError::Agent(e) => {
                            (format!("Signing in to {agent} didn't work."), Some(e))
                        }
                        AskError::Start(e) => (format!("{agent} didn't start."), Some(e)),
                        AskError::Crashed(why) => {
                            a.sign_in.clear();
                            (format!("{agent} stopped while signing in."), why)
                        }
                    };
                    a.status = Status::Failed { message, detail };
                    return;
                }
                if !a.status.in_flight() {
                    return self.ended(&ask);
                }
                a.activity = None;
                let (message, detail) = match error {
                    AskError::Start(e) => (format!("{agent} didn't start."), Some(e)),
                    AskError::SignIn(s) => {
                        let what = match (&s.hint, s.methods.is_empty()) {
                            (Some(h), _) => h.clone(),
                            (None, false) => "Sign in below, then try again.".into(),
                            (None, true) => "Sign in to it, then try again.".into(),
                        };
                        a.sign_in = s.methods;
                        (format!("{agent} needs you to sign in first. {what}"), None)
                    }
                    AskError::Crashed(why) => (format!("{agent} stopped unexpectedly."), why),
                    AskError::Agent(e) => (format!("{agent} couldn't answer."), Some(e)),
                };
                a.status = Status::Failed { message, detail };
                let (status, thread) = (a.status.clone(), a.thread);
                let agent = self.answered_by(&ask).to_owned();
                self.log.record(&AskEvent::Ended { ask, status, agent });
                self.flush(thread);
            }
        }
    }
}
