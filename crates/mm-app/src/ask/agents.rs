//! Which agent an answer comes from: the default agent and the ones named with `@agent`, the
//! model, effort and access each runs with, the settings they offer, and the names shown for
//! them.

use std::sync::mpsc;

use super::launch::DeadLink;
use super::{Access, AgentLink, Asks, Pick, SignInOption, ThreadId, ToAgent, UNKNOWN_AGENT, link};
use crate::faces::Face;

/// An agent's name on one clean, short line ([`crate::settings::shown_name`]).
pub(super) fn short_name(name: &str) -> String {
    crate::settings::shown_name(name)
}

/// What an ask found out about an agent, for the settings page.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    /// It opened a session or finished an answer.
    Worked,
    /// It asked the user to sign in, in one of these ways.
    SignIn(Vec<SignInOption>),
    /// It didn't start: why.
    NotStarted(String),
}

impl Asks {
    /// The model and effort agent `agent` runs with from its next turn on, new sessions and
    /// follow-ups alike. A running link gets it now; one started later gets it first. Cards
    /// already waiting go on waiting: only the user's own choice answers them (see
    /// [`Asks::choose_pick`]).
    pub fn set_pick(&mut self, agent: &str, pick: Pick) {
        let before = self.pick(agent);
        if before == pick {
            return;
        }
        self.picks.insert(agent.to_owned(), pick.clone());
        if self.link_agent == agent
            && let Some(link) = &mut self.link
        {
            link.send(ToAgent::Pick(pick.clone()));
        }
        if let Some((link, _)) = self.named_links.get_mut(agent) {
            link.send(ToAgent::Pick(pick));
        }
    }

    /// [`Asks::set_pick`] for a choice the user just made: going from Supervised to Full access
    /// lets the agent's waiting cards go ahead.
    pub fn choose_pick(&mut self, agent: &str, pick: Pick) {
        let to_full = self.pick(agent).access != Access::Full && pick.access == Access::Full;
        self.set_pick(agent, pick);
        if to_full {
            self.allow_open_with_full_access(agent);
        }
    }

    /// The id of the agent an ask that names no other agent goes to now: the running link's
    /// agent while it runs (after a switch in settings it keeps going until its turns end),
    /// else the default agent, which the next turn starts.
    pub fn running_default(&self) -> &str {
        if self.link.is_some() {
            &self.link_agent
        } else {
            &self.default_agent
        }
    }

    /// The model and effort chosen for agent `agent`.
    pub fn pick(&self, agent: &str) -> Pick {
        self.picks.get(agent).cloned().unwrap_or(Pick {
            access: self.default_access,
            ..Pick::default()
        })
    }

    /// The id of the agent whose link answer `id` runs on, for its model and effort. With the
    /// default agent's link stopped (after a switch in settings), the next turn starts the
    /// default agent, so that's the one.
    pub fn link_agent_of(&self, id: &str) -> Option<String> {
        let a = self.answers.get(id)?;
        Some(match self.thread_agent.get(&a.thread) {
            Some(agent) => agent.clone(),
            None if self.link.is_some() => self.link_agent.clone(),
            None => self.default_agent.clone(),
        })
    }

    /// Answer `id`'s session settings as they stand, once its session has opened.
    pub fn options_of(&self, id: &str) -> Option<&[mm_acp::SessionOption]> {
        let a = self.answers.get(id)?;
        self.thread_options.get(&a.thread).map(Vec::as_slice)
    }

    /// Agent `agent`'s session `thread` reported its settings.
    pub(super) fn took_options(
        &mut self,
        agent: String,
        thread: ThreadId,
        options: Vec<mm_acp::SessionOption>,
    ) {
        self.thread_options.insert(thread, options.clone());
        self.learn(&agent, options);
    }

    /// What agent `agent` offers in a session, from a check of it in settings.
    pub fn learn(&mut self, agent: &str, options: Vec<mm_acp::SessionOption>) {
        if self.offered.get(agent) != Some(&options) {
            self.offered.insert(agent.to_owned(), options);
            if !self.learned.iter().any(|a| a == agent) {
                self.learned.push(agent.to_owned());
            }
        }
    }

    /// Notes how the agent answering `ask` did.
    pub(super) fn saw(&mut self, ask: &str, seen: Seen) {
        let agent = self.rule_agent(ask);
        self.seen.retain(|(a, _)| *a != agent);
        self.seen.push((agent, seen));
    }

    /// How agents did since the last call: the newest thing asks found out about each.
    pub fn take_seen(&mut self) -> Vec<(String, Seen)> {
        std::mem::take(&mut self.seen)
    }

    /// The agents whose offered models or efforts changed since the last call, with what they
    /// offer now, so the app can keep it in settings.
    pub fn take_offered(&mut self) -> Vec<(String, Vec<mm_acp::SessionOption>)> {
        std::mem::take(&mut self.learned)
            .into_iter()
            .filter_map(|a| self.offered.get(&a).map(|o| (a, o.clone())))
            .collect()
    }

    /// Sends `msg` to the agent `agent` (not the default), starting its link first.
    pub(super) fn send_named(&mut self, agent: &str, msg: ToAgent) {
        if !self.named_links.contains_key(agent) {
            let (tx, rx) = mpsc::channel();
            let out = link::Outbox::new(tx, self.wake.clone());
            let link: Box<dyn AgentLink> = match &mut self.named {
                Some(make) => make(agent, out),
                None => Box::new(DeadLink {
                    out,
                    why: format!("there is no agent “{agent}” in settings"),
                }),
            };
            let mut link = link;
            let pick = self.pick(agent);
            if pick != Pick::default() {
                link.send(ToAgent::Pick(pick));
            }
            self.named_links.insert(agent.to_owned(), (link, rx));
        }
        if let Some((link, _)) = self.named_links.get_mut(agent) {
            link.send(msg);
        }
    }

    /// The name to show on answer `id`: the agent that answered it ([`Asks::answered_by`]),
    /// always a name settings gave (or the last one they gave, or "the agent"), never the one an
    /// agent gives itself. A switch in settings doesn't move a finished answer to the new
    /// default; [`Asks::follow_up_agent_of`] names where its next turn goes.
    pub fn agent_of(&self, id: &str) -> &str {
        self.answered_by(id)
    }

    /// How the agent that answered `id` shows, by the name [`Asks::agent_of`] gives.
    pub(crate) fn face_of(&self, id: &str) -> Face {
        Face {
            name: self.agent_of(id).to_owned(),
            ..self.face(&self.rule_agent(id))
        }
    }

    /// How agent `agent` shows, as settings last had it.
    pub(crate) fn face(&self, agent: &str) -> Face {
        let known = self.faces.get(agent).cloned();
        Face {
            name: self.name_for(agent),
            ..known.unwrap_or_else(|| Face {
                logo: crate::logos::ready_made(agent),
                ..Face::default()
            })
        }
    }

    /// The Settings name of the agent a follow-up on answer `id` goes to: an @-agent's answer
    /// stays with that agent; one running now, with the agent running it (a follow-up waits for
    /// its turn on the same link); otherwise the agent the next turn starts
    /// ([`Asks::running_default`]).
    pub fn follow_up_agent_of(&self, id: &str) -> &str {
        let answer = self.answers.get(id);
        let named = answer.is_some_and(|a| self.thread_agent.contains_key(&a.thread));
        let running = answer.is_some_and(|a| a.status.in_flight() || a.ending);
        if named || running {
            return self.answered_by(id);
        }
        self.running_default_name()
    }

    /// The Settings name of [`Asks::running_default`] (or the last one settings gave it, if it
    /// was removed while busy), else the default's name.
    pub fn running_default_name(&self) -> &str {
        self.settings_name(self.running_default())
            .unwrap_or(self.agent.as_str())
    }

    /// The name settings give the agent that got answer `id`'s last turn (or the last name
    /// they gave it, or "the agent"): the one its cards and its ✓ menu grant rules to.
    pub fn answered_by(&self, id: &str) -> &str {
        let agent = self.rule_agent(id);
        self.settings_name(&agent)
            .unwrap_or(if agent == self.default_agent {
                self.agent.as_str()
            } else {
                UNKNOWN_AGENT
            })
    }

    /// The name settings give agent `id` now, else the last one they gave it, else the one its
    /// mention carried.
    pub(super) fn settings_name(&self, id: &str) -> Option<&str> {
        self.settings_names
            .get(id)
            .or_else(|| self.known_names.get(id))
            .or_else(|| self.agent_names.get(id))
            .map(String::as_str)
    }

    /// The name settings give agent `id` now, else the last one they gave it (it was removed
    /// while busy). `None` when settings never named it.
    pub(super) fn known_name(&self, id: &str) -> Option<String> {
        self.settings_names
            .get(id)
            .or_else(|| self.known_names.get(id))
            .cloned()
    }

    /// [`Asks::known_name`], else the name its mention carried, else a fixed "the agent": never
    /// the name it gives itself.
    pub(super) fn name_for(&self, id: &str) -> String {
        self.known_name(id)
            .or_else(|| self.agent_names.get(id).cloned())
            .unwrap_or_else(|| UNKNOWN_AGENT.to_owned())
    }

    /// The name the user gave answer `id`'s agent in settings, if it's a set-up agent. Unlike
    /// [`Asks::agent_of`], the agent's own report of its name never changes it.
    pub fn settings_name_given(&self, id: &str) -> Option<&str> {
        self.settings_names
            .get(&self.rule_agent(id))
            .map(String::as_str)
    }

    /// Answer `id`'s agent's id in [`Asks::rules`]: its thread's agent, else [`Asks::agent_id`].
    /// The id of the agent answer `id` came from: the one its rules are kept under.
    pub fn agent_id_of(&self, id: &str) -> String {
        self.rule_agent(id)
    }

    /// The name settings give answer `id`'s agent, for anything that grants it a rule: never
    /// the name the agent reports about itself, which could pass for another agent's. Falls back
    /// to [`Asks::agent_of`] only when settings name none. Cut to one short line.
    pub fn settings_name_of(&self, id: &str) -> String {
        short_name(self.answered_by(id))
    }

    /// Answer `id`'s agent's id in [`Asks::rules`]: its thread's agent, else the agent its
    /// last turn went to (a follow-up after a switch in settings goes to the new default), else
    /// [`Asks::agent_id`] for one not sent yet.
    pub(super) fn rule_agent(&self, id: &str) -> String {
        self.answers
            .get(id)
            .and_then(|a| self.thread_agent.get(&a.thread))
            .or_else(|| self.answer_agent.get(id))
            .cloned()
            .unwrap_or_else(|| self.agent_id.clone())
    }

    /// The agents changed in settings: `roster.default` takes asks that mention no agent, and
    /// links to other agents start again on their next ask. Threads keep their agent.
    pub fn set_roster(&mut self, roster: &crate::mention::Roster) {
        if roster.default != self.default_agent {
            // Another default: its name now, its own link and its permission rules once the
            // running default agent has nothing in flight (see `restart_agent`).
            let name = roster
                .agents
                .iter()
                .find(|a| a.id == roster.default)
                .map_or_else(|| roster.default.clone(), |a| a.name.clone());
            self.restart_agent(&roster.default, &name);
        }
        // Opened with the old settings.
        self.release_named_spare();
        let busy: std::collections::HashSet<String> = self
            .answers
            .values()
            .filter(|a| a.status.in_flight() || a.ending)
            .filter_map(|a| self.thread_agent.get(&a.thread).cloned())
            .collect();
        self.named_links.retain(|agent, _| busy.contains(agent));
        for a in &roster.agents {
            if a.id != roster.default {
                self.agent_names.insert(a.id.clone(), a.name.clone());
            }
        }
        self.settings_names = roster
            .agents
            .iter()
            .map(|a| (a.id.clone(), a.name.clone()))
            .collect();
        self.known_names.extend(self.settings_names.clone());
        let faces = roster.agents.iter().map(|a| (a.id.clone(), a.face()));
        self.faces.extend(faces);
        // The running default agent shows by its settings name, whatever it called itself; a
        // switch still waiting on a running turn already set the new one's.
        if self.restart.is_none()
            && let Some(name) = self.settings_names.get(&self.default_agent)
        {
            self.agent = name.clone();
        }
    }

    /// Whether a link to agent `id` (not the default) is running (for tests).
    #[cfg(test)]
    pub fn has_named_link(&self, id: &str) -> bool {
        self.named_links.contains_key(id)
    }
}
