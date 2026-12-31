//! What the settings pages do with agents: adding, removing and testing them, signing in, and
//! knowing how each one is doing.
//!
//! How an agent is doing ([`Health`]) comes from its last [`Check`], or from the last ask it
//! answered or failed ([`crate::ask::Asks::take_seen`]), whichever is newer. It is this run's
//! news only: nothing about it is saved, except that an agent with models in settings has
//! opened a session before.

use std::collections::BTreeMap;
use std::path::Path;

use mm_settings::{Agent, CLAUDE_CODE_ID, words};
use rune::TextEdit;

use super::check::{Check, Found, SignIn, Step};
use super::fields::{Fields, face};
use super::known_start::{self, Completed, completed};
use super::launch::{launch_agent, preset, preset_of};
use super::wording::{one_line, shown_name};
use crate::State;
use crate::ask::{Grant, Seen};
use crate::desktop;
use crate::faces::{DEFAULT_EMOJI, EMOJI};
use crate::logos;

/// How an agent is doing, for its row and its page.
#[derive(Clone, Debug, PartialEq)]
pub enum Health {
    /// Its settings can't start it (no start command, say): why.
    Broken(String),
    /// Never started this run, and as it is it won't answer: the start command it needs.
    Incomplete(Completed),
    /// Never started this run. `before`: it opened a session on an earlier one.
    Unknown { before: bool },
    /// What its last check found, or is doing.
    Found(Found),
}

/// What starts an agent, to tell a result about it from one about an older start command.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

impl Start {
    pub fn of(a: &Agent) -> Start {
        Start {
            command: a.command.clone(),
            args: a.args.clone(),
            env: a.env.clone(),
        }
    }
}

/// An agent's last check, and what it checked.
pub struct Checked {
    pub start: Start,
    pub check: Check,
}

impl super::prefs::Prefs {
    /// How agent `a` is doing.
    pub fn health(&self, a: &Agent) -> Health {
        if let Some(why) = a.problem() {
            return Health::Broken(why);
        }
        match self.checks.get(&a.id) {
            Some(c) if c.start == Start::of(a) => Health::Found(c.check.found.clone()),
            _ if !a.offered.is_empty() => Health::Unknown { before: true },
            _ => match completed(a) {
                Some(needs) => Health::Incomplete(needs),
                None => Health::Unknown { before: false },
            },
        }
    }

    /// The custom agent being added, as its fields say. Its id is set when it's added.
    pub fn drafted(&mut self) -> Agent {
        let mut a = Agent::new("", "", "");
        self.draft.write(&mut a);
        a
    }

    /// Fills in the rest of the start command typed for a custom agent, when it's only the name
    /// or the program of one mindmirror knows how to start (see [`completed`]).
    pub(super) fn complete_draft(&mut self) {
        if let Some(needs) = completed(&self.drafted()) {
            let focused = self.draft.command.focused;
            self.draft.command = TextEdit::new(needs.line());
            self.draft.command.focused = focused;
        }
    }

    /// What the check of the custom agent being added found, unless its fields changed since.
    pub fn draft_found(&self) -> Option<&Found> {
        let c = self.draft_check.as_ref()?;
        let line = words::split_command(&self.draft.command.text).ok()?;
        let mut env: BTreeMap<String, String> = self
            .draft
            .env
            .iter()
            .filter(|(k, _)| !k.text.trim().is_empty())
            .map(|(k, v)| (k.text.trim().to_owned(), v.text.clone()))
            .collect();
        env.extend(line.env);
        let same =
            c.start.command == line.command && c.start.args == line.args && c.start.env == env;
        same.then_some(&c.check.found)
    }

    /// The emoji an agent being added starts with: the first one offered that no other has.
    pub(super) fn free_emoji(&self) -> &'static str {
        let agents = &self.settings().agents;
        let taken = |e: &str| agents.iter().any(|a| face(a).emoji.as_deref() == Some(e));
        EMOJI
            .into_iter()
            .find(|e| !taken(e))
            .unwrap_or(DEFAULT_EMOJI)
    }

    /// A name no other agent has, from `name`: `name` itself, else `name 2` and so on, so each
    /// agent can be told apart after @.
    fn free_name(&self, name: &str) -> String {
        let taken = |n: &str| {
            self.settings()
                .agents
                .iter()
                .any(|a| a.display_name().eq_ignore_ascii_case(n))
        };
        if !taken(name) {
            return name.to_owned();
        }
        (2..)
            .map(|n| format!("{name} {n}"))
            .find(|n| !taken(n))
            .unwrap_or_else(|| name.to_owned())
    }
}

/// The name an agent gets when the user gave none and it gave none itself: its program's.
fn program_name(command: &str) -> String {
    let file = Path::new(command)
        .file_stem()
        .map(|f| one_line(&f.to_string_lossy()))
        .unwrap_or_default();
    if file.is_empty() {
        "Custom agent".into()
    } else {
        file
    }
}

impl State {
    /// Opens settings on the page of agent `id`, when there is one.
    pub(crate) fn open_agent_settings(&mut self, id: &str) {
        self.open_settings();
        if self.prefs.settings().agent(id).is_some() {
            self.show_agent(id);
        }
    }

    /// Shows agent `id`'s page. It starts nothing: only Test, Sign In and adding a ready-made
    /// agent do.
    pub(crate) fn show_agent(&mut self, id: &str) {
        self.prefs.select(Some(id.to_owned()));
    }

    /// Back to the list, keeping what was typed. A custom agent half typed in stays as it is for
    /// the next time its page opens. False when the list shows already.
    pub(crate) fn settings_back(&mut self) -> bool {
        if self.prefs.adding {
            self.prefs.adding = false;
            self.stop_unwatched_checks();
            return true;
        }
        if self.prefs.selected.is_some() {
            self.leave_agent();
            return true;
        }
        false
    }

    /// Leaves the open agent's page: what was typed is kept and used.
    fn leave_agent(&mut self) {
        self.prefs.select(None);
        self.stop_unwatched_checks();
        self.settings_changed();
    }

    /// Stops the agents that checks keep running for nobody. A check whose page isn't showing
    /// still finishes, for the list, but its agent doesn't stay to be signed in to
    /// ([`State::sign_in_agent`] starts it again). One of a start command that has changed since
    /// stops at once.
    pub(super) fn stop_unwatched_checks(&mut self) {
        let p = &mut self.prefs;
        let selected = p.selected.as_deref().filter(|_| p.open);
        let settings = &p.file.settings;
        p.checks.retain(|id, c| {
            let current = settings.agent(id).is_some_and(|a| Start::of(a) == c.start);
            if !current || selected != Some(id) {
                c.check.let_go();
            }
            current || !c.check.running()
        });
        let current = p.draft_found().is_some();
        let watched = p.open && p.adding;
        if let Some(c) = &mut p.draft_check {
            if !current || !watched {
                c.check.let_go();
            }
            if !current && c.check.running() {
                p.draft_check = None;
            }
        }
    }

    /// Settings are closing: checks under way stop, since nobody waits for what they find. A
    /// sign-in the user started goes on, as they may be in the browser for it.
    pub(super) fn stop_checks(&mut self) {
        let p = &mut self.prefs;
        p.checks.retain(|_, c| !c.check.found.under_way());
        p.draft_check.take_if(|c| c.check.found.under_way());
        self.stop_unwatched_checks();
    }

    pub(super) fn set_default_agent(&mut self, id: &str) {
        self.prefs.commit();
        if self.prefs.file.settings.set_default(id) {
            self.settings_changed();
        }
    }

    /// Adds the ready-made agent `id` (one of [`mm_settings::PRESETS`]) back, or for the first
    /// time, shows its page and checks that it starts, as the list says it will.
    pub(crate) fn add_ready_made(&mut self, id: &str) {
        let agent = if id == CLAUDE_CODE_ID {
            preset()
        } else {
            match mm_settings::preset(id) {
                Some(p) => p.agent(),
                None => return,
            }
        };
        self.prefs.commit();
        let id = self.prefs.file.settings.add_preset(agent);
        self.settings_changed();
        self.show_agent(&id);
        if self.prefs.check_added {
            self.check_starts(&id);
        }
    }

    pub(crate) fn remove_selected_agent(&mut self) {
        let Some(id) = self.prefs.selected.clone() else {
            return;
        };
        // What was typed into it goes with it, and so do its "always allow" rules, so a later
        // agent given the same id doesn't inherit them.
        self.prefs.selected = None;
        self.prefs.removing = false;
        self.prefs.checks.remove(&id);
        for grant in self.asks.rules.always_for(&id) {
            if let Err(e) = self.asks.rules.forget(&id, &grant) {
                self.prefs.problem = Some(format!("Couldn't save the permissions: {e}."));
            }
        }
        self.record_supervised(&id, false);
        if self.prefs.file.settings.remove_agent(&id) {
            self.settings_changed();
        }
    }

    /// Takes back one "always allow" rule of the selected agent, in the permission cards' own
    /// store (`ask::permissions`), which saves it.
    pub(super) fn forget_permission(&mut self, grant: &Grant) {
        let Some(id) = self.prefs.selected.clone() else {
            return;
        };
        if let Err(e) = self.asks.rules.forget(&id, grant) {
            self.prefs.problem = Some(format!("Couldn't save the permissions: {e}."));
        }
    }

    /// Tests the agent whose page is open: it's started and asked a short question, which uses
    /// a little of the user's plan. Only ever from a press.
    pub(super) fn test_selected(&mut self) {
        if let Some(id) = self.prefs.selected.clone() {
            self.look_at(&id, true);
        }
    }

    /// Starts agent `id` to see that it does, and asks it nothing.
    fn check_starts(&mut self, id: &str) {
        self.look_at(id, false);
    }

    /// Checks agent `id` (see [`super::check`]). An older check of it stops.
    fn look_at(&mut self, id: &str, test: bool) {
        self.prefs.commit();
        let Some(a) = self.prefs.settings().agent(id).cloned() else {
            return;
        };
        if a.problem().is_none() {
            let checked = self.start_check(&a, test, None);
            self.prefs.checks.insert(id.to_owned(), checked);
            self.prefs.said = false;
        }
    }

    fn start_check(&self, a: &Agent, test: bool, sign_in: Option<String>) -> Checked {
        let wake = self.prefs.wake.clone();
        let check = match launch_agent(a, self.prefs.root.as_deref()) {
            Ok(launch) if test => Check::test(launch, self.asks.pick(&a.id), sign_in, wake),
            Ok(launch) => Check::start(launch, sign_in, wake),
            Err(why) => Check::done(Found::Failed {
                step: Step::Start,
                what: why,
                log: None,
            }),
        };
        Checked {
            start: Start::of(a),
            check,
        }
    }

    /// Stops the running check of agent `id`.
    pub(super) fn stop_check(&mut self, id: &str) {
        self.prefs.checks.remove(id);
    }

    /// Signs in to agent `id` with its method `method`.
    pub(super) fn sign_in_agent(&mut self, id: &str, method: &str) {
        self.prefs.commit();
        let Some(a) = self.prefs.settings().agent(id).cloned() else {
            return;
        };
        let live = self
            .prefs
            .checks
            .get_mut(id)
            .filter(|c| c.start == Start::of(&a))
            .is_some_and(|c| c.check.sign_in(method));
        // The agent that offered it has stopped (an ask found out, or the page was closed since):
        // start it again and sign in there.
        if !live {
            // A test goes on as one.
            let test = self.prefs.checks.get(id).is_some_and(|c| c.check.test);
            let checked = self.start_check(&a, test, Some(method.to_owned()));
            self.prefs.checks.insert(id.to_owned(), checked);
        }
    }

    /// Opens the page for adding an agent of the user's own.
    pub(super) fn start_custom_agent(&mut self) {
        self.prefs.commit();
        self.prefs.adding = true;
        self.prefs.said = false;
    }

    /// Tests the custom agent being added, before it is.
    pub(super) fn test_draft(&mut self) {
        self.prefs.complete_draft();
        let a = self.prefs.drafted();
        if self.prefs.draft.problem() || a.problem().is_some() {
            return;
        }
        self.prefs.draft_check = Some(self.start_check(&a, true, None));
        self.prefs.said = false;
    }

    /// Gives the agent whose page is open the start command it needs.
    pub(super) fn complete_selected(&mut self) {
        self.prefs.commit();
        let Some(id) = self.prefs.selected.clone() else {
            return;
        };
        let agents = &mut self.prefs.file.settings.agents;
        let Some(a) = agents.iter_mut().find(|a| a.id == id) else {
            return;
        };
        if let Some(needs) = completed(a) {
            a.command = needs.command;
            a.args = needs.args;
            self.prefs.fields = Fields::of(a);
            self.settings_changed();
        }
    }

    pub(super) fn stop_draft_check(&mut self) {
        self.prefs.draft_check = None;
    }

    pub(super) fn sign_in_draft(&mut self, method: &str) {
        let live = self
            .prefs
            .draft_check
            .as_mut()
            .is_some_and(|c| c.check.sign_in(method));
        if !live {
            let a = self.prefs.drafted();
            self.prefs.draft_check = Some(self.start_check(&a, true, Some(method.to_owned())));
        }
    }

    /// Adds the custom agent typed in, tested or not, and shows its page. Adding it never
    /// starts it.
    pub(super) fn add_draft(&mut self) {
        self.prefs.complete_draft();
        let mut a = self.prefs.drafted();
        if self.prefs.draft.problem() || a.problem().is_some() {
            return;
        }
        // Read before the fields go: whether the check was of this start command.
        let current = self.prefs.draft_found().is_some();
        if a.name.is_empty() {
            let name = known_start::name(&a).unwrap_or_else(|| program_name(&a.command));
            a.name = self.prefs.free_name(&name);
        }
        if a.emoji.is_none() && logos::of(&a).is_none() {
            a.emoji = Some(self.prefs.free_emoji().to_owned());
        }
        let settings = &mut self.prefs.file.settings;
        a.id = settings.fresh_id(&mm_settings::slug(&a.name));
        let id = a.id.clone();
        settings.agents.push(a);
        settings.tidy();
        self.prefs.draft = Fields::default();
        self.prefs.adding = false;
        if let Some(checked) = self.prefs.draft_check.take().filter(|_| current) {
            if let Found::Ready { options, .. } = &checked.check.found {
                self.asks.learn(&id, options.clone());
            }
            self.prefs.checks.insert(id.clone(), checked);
        }
        self.settings_changed();
        self.show_agent(&id);
    }

    /// Every frame: what checks and asks found out about the agents. True when anything changed.
    pub(super) fn poll_health(&mut self) -> bool {
        let mut changed = false;
        for (id, seen) in self.asks.take_seen() {
            let Some(a) = self.prefs.settings().agent(&id) else {
                continue;
            };
            let start = Start::of(a);
            // A check under way knows better in a moment.
            if self
                .prefs
                .checks
                .get(&id)
                .is_some_and(|c| c.start == start && c.check.running())
            {
                continue;
            }
            let check = Check::done(match seen {
                Seen::Worked => Found::Ready {
                    name: None,
                    options: Vec::new(),
                    answered: None,
                },
                Seen::SignIn(methods) => Found::SignIn(SignIn {
                    methods,
                    ..SignIn::default()
                }),
                Seen::NotStarted(why) => Found::Failed {
                    step: Step::Start,
                    what: "It didn't start the last time you asked it.".into(),
                    log: Some(why),
                },
            });
            self.prefs.checks.insert(id, Checked { start, check });
            changed = true;
        }
        let mut ready = Vec::new();
        for (id, c) in &mut self.prefs.checks {
            if !c.check.poll() {
                continue;
            }
            changed = true;
            if let Found::Ready { options, .. } = &c.check.found {
                ready.push((id.clone(), options.clone(), c.check.signed_in));
            }
        }
        for (id, options, signed_in) in ready {
            self.asks.learn(&id, options);
            if signed_in {
                self.use_new_sign_in(&id);
            }
        }
        if let Some(c) = &mut self.prefs.draft_check
            && c.check.poll()
        {
            changed = true;
            let given = match &c.check.found {
                Found::Ready { name, .. } => name.as_deref().map(shown_name),
                _ => None,
            };
            if let Some(name) = given
                && self.prefs.draft.name.text.trim().is_empty()
            {
                // Offered in the field, where the user can change it before adding the agent.
                self.prefs.draft.name = TextEdit::new(self.prefs.free_name(&name));
            }
        }
        self.stop_unwatched_checks();
        changed
    }

    /// The user just signed in to agent `id`: one already running may still be signed out, so it
    /// starts again on its next ask (once its answers end).
    fn use_new_sign_in(&mut self, id: &str) {
        let roster = self.prefs.roster();
        if id == roster.default {
            if let Some(a) = roster.agents.iter().find(|a| a.id == id) {
                self.asks.restart_agent(id, &a.name);
            }
        } else {
            self.asks.set_roster(&roster);
        }
    }
}

/// What to do when `a`'s program isn't found, beside where mindmirror looked.
pub fn install_hint(a: &Agent, program: &str) -> String {
    match preset_of(a) {
        Some(p) => desktop::words(p.install).into_owned(),
        None if matches!(program, "npx" | "node" | "npm") => desktop::words(
            "It comes with Node.js: install that from nodejs.org or with Homebrew, then test \
             again.",
        )
        .into_owned(),
        None if program.contains('/') => {
            "Look for a mistake in the start command, then test again.".into()
        }
        None => "Install it, or put its full path in the start command, then test again.".into(),
    }
}

/// Agent `id`'s last check found `found`: for scenes and tests, which start nothing.
pub(crate) fn checked(s: &mut State, id: &str, found: Found) {
    if let Some(a) = s.prefs.settings().agent(id) {
        let start = Start::of(a);
        let check = Check::done(found);
        s.prefs
            .checks
            .insert(id.to_owned(), Checked { start, check });
    }
}

/// The check of the custom agent being added found `found`, as [`checked`].
pub(crate) fn draft_checked(s: &mut State, found: Found) {
    let start = Start::of(&s.prefs.drafted());
    let check = Check::done(found);
    s.prefs.draft_check = Some(Checked { start, check });
}
