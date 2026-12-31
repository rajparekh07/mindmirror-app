//! Permission cards: what a card says, answering a request by the agent's access and the
//! Always rules before a card shows, the user's choice on a card, edits to the note an agent
//! proposes, and the ✓ menu's standing rules.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{
    Access, Allowed, AskEvent, AskId, Asks, Choice, Decided, Grant, Held, KeepMenu, PermissionAsk,
    PermissionId, Permitted, Proposal, grants,
};

/// What [`Allowed::what`] says: the title, then what the card showed under it, shortened.
fn repeat_what(p: &PermissionAsk) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match card_text(p, home.as_deref()) {
        Some(detail) => {
            let one_line = detail.replace('\n', ", ");
            let short: String = one_line.chars().take(80).collect();
            let more = if short.len() < one_line.len() {
                "…"
            } else {
                ""
            };
            format!("{} ({short}{more})", p.title)
        }
        None => p.title.clone(),
    }
}

/// The most of a command or path list a card shows before Show all.
pub const DETAIL_MAX: usize = 400;
/// The most lines of a card's text shown before Show all.
pub const DETAIL_LINES: usize = 12;

/// More text than a card shows before Show all.
pub(crate) fn too_long(text: &str) -> bool {
    text.chars().count() > DETAIL_MAX || text.lines().count() > DETAIL_LINES
}

/// What a card shows of a request in its mono box: the command, or every path one to a line,
/// with the home folder as `~`. Characters that draw nothing or reorder text (control and
/// bidirectional marks) are written out as `\u{…}`, so what the card shows is what runs.
pub fn card_text(p: &PermissionAsk, home: Option<&Path>) -> Option<String> {
    // The command or address, then every file: a card never hides which files a request
    // touches behind what it runs.
    let lines: Vec<String> = p
        .command
        .iter()
        .cloned()
        .chain(p.paths.iter().map(|x| show_path(x, home)))
        .collect();
    (!lines.is_empty()).then(|| visible(&lines.join("\n")))
}

/// `p` as the user knows it: `~/…` inside the home folder.
pub(crate) fn show_path(p: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}

/// `s` with every invisible or reordering character written out.
fn visible(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let hidden = c != '\n' && c != '\t' && grants::hidden_char(c);
        if hidden {
            out.push_str(&format!("\\u{{{:X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// The card's text is longer than the card shows at first.
pub fn is_long(p: &PermissionAsk) -> bool {
    // Without the `~` shortening, so the check never depends on where home is.
    card_text(p, None).is_some_and(|t| too_long(&t))
}

impl Asks {
    /// A permission request from the agent: allowed at once when an Always covers it, refused
    /// when its answer isn't running, otherwise shown as a card.
    pub(super) fn permission(&mut self, ask: &str, request: PermissionAsk) {
        let running = self
            .answers
            .get(ask)
            .is_some_and(|a| a.status.in_flight() && !a.queued);
        if !running {
            self.send_permit(ask, request.id, false);
            if let Some(a) = self.answers.get_mut(ask) {
                a.notes.push(format!(
                    "Denied: {}, because you stopped the answer.",
                    request.title
                ));
            }
            return self.log.record(&AskEvent::Permission {
                ask: ask.to_owned(),
                title: request.title,
                kind: request.kind,
                answer: Permitted::Closed,
            });
        }
        if self.user_decides(request.id) {
            if let Some(a) = self.answers.get_mut(ask) {
                a.permissions.push(request);
            }
            return;
        }
        if request.can_allow
            && self.pick(&self.rule_agent(ask)).access == Access::Full
            && !self.guarded_from_full(&request)
        {
            return self.allow_full(ask, request);
        }
        // A request for more access always gets a card: once granted, what the agent does
        // inside it never asks, so no rule or earlier answer for its kind can stand in for one.
        let grants = request.grants;
        if request.can_allow
            && !grants
            && self.rules.allows(
                &self.rule_agent(ask),
                request.kind.as_deref(),
                &request.paths,
            )
        {
            return self.allow_by_rule(ask, request);
        }
        if request.can_allow
            && !grants
            && !self.guarded(&request)
            && let Some(key) = self.repeat_key(ask, &request)
            && self
                .answers
                .get(ask)
                .is_some_and(|a| a.allowed.contains_key(&key))
        {
            return self.allow_repeat(ask, request, &key);
        }
        let grant = (!grants)
            .then(|| {
                self.rules.offer(
                    request.kind.as_deref(),
                    &request.paths,
                    self.notes_folder.as_deref(),
                )
            })
            .flatten();
        if let Some(a) = self.answers.get_mut(ask) {
            if let Some(g) = grant {
                a.always.insert(request.id, g);
            }
            a.permissions.push(request);
        }
    }

    /// With full access: allowed with no card. One note under the answer counts them, and the
    /// history keeps each one.
    fn allow_full(&mut self, ask: &str, request: PermissionAsk) {
        self.send_permit(ask, request.id, true);
        let agent = self.settings_name_of(ask);
        if let Some(a) = self.answers.get_mut(ask) {
            let (note, n) = match a.full_access {
                Some((note, n)) => (note, n + 1),
                None => {
                    a.notes.push(String::new());
                    (a.notes.len() - 1, 1)
                }
            };
            a.full_access = Some((note, n));
            let line = if n == 1 {
                format!(
                    "Full access: {agent} went ahead with {} without asking.",
                    request.title
                )
            } else {
                format!("Full access: {agent} went ahead with {n} requests without asking.")
            };
            if let Some(l) = a.notes.get_mut(note) {
                *l = line;
            }
        }
        self.log.record(&AskEvent::Permission {
            ask: ask.to_owned(),
            title: request.title,
            kind: request.kind,
            answer: Permitted::FullAccess,
        });
    }

    /// Agent `agent` got full access: its open cards that full access covers go ahead.
    pub(super) fn allow_open_with_full_access(&mut self, agent: &str) {
        let open: Vec<(AskId, PermissionAsk)> = self
            .answers
            .iter()
            .filter(|(id, _)| self.rule_agent(id) == agent)
            .flat_map(|(id, a)| a.permissions.iter().map(move |p| (id.clone(), p.clone())))
            .filter(|(_, p)| {
                p.can_allow && !self.user_decides(p.id) && !self.guarded_from_full(p) && !is_long(p)
            })
            .collect();
        for (ask, p) in open {
            if let Some(a) = self.answers.get_mut(&ask) {
                a.permissions.retain(|q| q.id != p.id);
                a.always.remove(&p.id);
            }
            self.allow_full(&ask, p);
        }
    }

    /// A request the user allowed once earlier in this answer: allowed again, with no card.
    /// Its note counts the repeats instead of adding a line for each.
    fn allow_repeat(&mut self, ask: &str, request: PermissionAsk, key: &str) {
        self.send_permit(ask, request.id, true);
        if let Some(a) = self.answers.get_mut(ask)
            && let Some(r) = a.allowed.get_mut(key)
        {
            r.repeats += 1;
            let times = if r.repeats == 1 {
                "once more".to_owned()
            } else {
                format!("{} more times", r.repeats)
            };
            // What the user allowed, as they saw it: a repeat's own title could say anything.
            if let Some(line) = a.notes.get_mut(r.note) {
                *line = format!(
                    "You allowed: {}. It asked {times} in this answer, and went ahead without \
                     asking.",
                    r.what
                );
            }
        }
        self.log.record(&AskEvent::Permission {
            ask: ask.to_owned(),
            title: request.title,
            kind: request.kind,
            answer: Permitted::Repeat,
        });
    }

    /// [`repeat_key`] for the agent that answers `ask`: an allow never carries to another agent
    /// a follow-up switched to.
    fn repeat_key(&self, ask: &str, p: &PermissionAsk) -> Option<String> {
        repeat_key(p).map(|k| format!("{}\n{k}", self.rule_agent(ask)))
    }

    /// What Full access still asks about:
    /// - [`Self::guarded`] files, and, for a request that may write, folders that hold one of
    ///   those places (the notes folder or the home folder as a whole, say);
    /// - a command or input that names one of mindmirror's own places
    ///   ([`permissions::Guard::mentioned`]);
    /// - a request for more access itself (Codex's "Additional sandbox permissions", whose input
    ///   holds `permissions`): once granted, what the agent does inside it never asks, so the
    ///   grant can't be judged by its paths;
    /// - a request the agent offers no allow-once for, since allowing it would grant the
    ///   agent's own allow-always, for later sessions too.
    fn guarded_from_full(&self, request: &PermissionAsk) -> bool {
        let base = self
            .notes_folder
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        !request.once
            || self.guarded(request)
            || (!reads_only(request.kind.as_deref())
                && request
                    .paths
                    .iter()
                    .any(|p| self.rules.guard.holds_private(p, &base)))
            || [&request.command, &request.input]
                .into_iter()
                .flatten()
                .any(|t| self.rules.guard.mentioned(t))
            || request.grants
    }

    /// The request touches something mindmirror keeps for itself (its settings and rules, the
    /// `.mindmirror` folder, version control, an agent's own configuration): it always gets a
    /// card, whatever was allowed before.
    fn guarded(&self, request: &PermissionAsk) -> bool {
        let base = self
            .notes_folder
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        request
            .paths
            .iter()
            .any(|p| self.rules.guard.private(p, &base))
    }

    fn allow_by_rule(&mut self, ask: &str, request: PermissionAsk) {
        self.send_permit(ask, request.id, true);
        let agent = self.settings_name_of(ask);
        let what = match request.kind.as_deref() {
            Some("edit") => "edit files in the notes folder",
            k => kind_plural(k),
        };
        if let Some(a) = self.answers.get_mut(ask) {
            a.notes.push(format!(
                "Allowed without asking: {}. You let {agent} {what} at any time.",
                request.title
            ));
        }
        self.log.record(&AskEvent::Permission {
            ask: ask.to_owned(),
            title: request.title,
            kind: request.kind,
            answer: Permitted::ByRule,
        });
    }

    /// Card `id` is for edits only the user's own answer lets into the note.
    fn user_decides(&self, id: PermissionId) -> bool {
        self.proposals.get(&id).is_some_and(|p| p.user_decides)
    }

    /// The edits answer `ask` held until its turn's end, as the request for their one card.
    pub(super) fn held_card(&mut self, ask: &str) -> Option<PermissionAsk> {
        let h = self.answers.get_mut(ask)?.held.take()?;
        let title = match &h.edits[..] {
            [one] => edit_title(&h.title, one),
            many => format!("Edit “{}” in {} places", h.title, many.len()),
        };
        let request = edit_request(h.id, title, h.path, crate::proposal::changes_text(&h.edits));
        self.proposals.insert(
            h.id,
            Proposal {
                note: h.note,
                user_decides: h.rewrites,
                edits: h.edits,
            },
        );
        Some(request)
    }

    /// An edit an agent proposed with `note_propose_edit` from answer `ask`, in note `note`
    /// (titled `title`, its file at `path`): kept for the turn's end when the answer says so
    /// ([`Answer::edits_first`]; `rewrites` is what [`crate::proposal::check`] said), else shown as a permission card under the answer, or
    /// allowed at once when an Always for edits covers the note's file. Edits to mindmirror's
    /// own files are never allowed always (see [`permissions::Guard`]). The card's id.
    pub fn propose(
        &mut self,
        ask: &str,
        note: String,
        title: &str,
        path: Option<PathBuf>,
        edit: mm_mcp::ProposedEdit,
        rewrites: bool,
    ) -> PermissionId {
        let id = self.next_permit;
        if let Some(a) = self.answers.get_mut(ask) {
            a.proposed = true;
            if a.edits_first && a.status.in_flight() {
                if let Some(h) = &mut a.held {
                    h.edits.push(edit);
                    h.rewrites |= rewrites;
                    return h.id;
                }
                self.next_permit += 1;
                a.held = Some(Held {
                    id,
                    note,
                    title: title.to_owned(),
                    path,
                    edits: vec![edit],
                    rewrites,
                });
                return id;
            }
        }
        self.next_permit += 1;
        let request = edit_request(
            id,
            edit_title(title, &edit),
            path,
            crate::proposal::diff_text(&edit),
        );
        self.proposals.insert(
            id,
            Proposal {
                note,
                edits: vec![edit],
                user_decides: false,
            },
        );
        self.permission(ask, request);
        id
    }

    /// Proposed edits the user answered, or whose cards closed, since the last call. The window
    /// applies the allowed ones to their notes.
    pub fn take_decided(&mut self) -> Vec<Decided> {
        std::mem::take(&mut self.decided)
    }

    /// Says under answer `ask` what became of an allowed edit that couldn't be applied.
    pub fn edit_failed(&mut self, ask: &str, why: &str) {
        if let Some(a) = self.answers.get_mut(ask) {
            a.notes.push(format!("The edit couldn't be made: {why}"));
        }
    }

    /// Show all: the card's long command or path list in full. Allowing needs this first.
    pub fn show_in_full(&mut self, ask: &str, id: PermissionId) {
        if let Some(a) = self.answers.get_mut(ask)
            && a.permissions.iter().any(|p| p.id == id)
        {
            a.shown_in_full.insert(id);
        }
    }

    /// A card's button. False when nothing was answered: the card is gone (it timed out, or
    /// its answer ended), or it asks to allow what the card hasn't shown in full yet.
    pub fn permit(&mut self, ask: &str, id: PermissionId, choice: Choice) -> bool {
        let Some(a) = self.answers.get_mut(ask) else {
            return false;
        };
        let Some(i) = a.permissions.iter().position(|p| p.id == id) else {
            return false;
        };
        if choice != Choice::Deny && is_long(&a.permissions[i]) && !a.shown_in_full.contains(&id) {
            // Nothing is allowed unseen; the card has no Allow until Show all.
            return false;
        }
        let p = a.permissions.remove(i);
        let grant = a.always.remove(&id);
        a.shown_in_full.remove(&id);
        let agent = self.settings_name_of(ask);
        let rule_agent = self.rule_agent(ask);
        let mut choice = choice;
        if choice == Choice::Always && grant.is_none() {
            // No Always button is shown for these; treat a stray press as once.
            choice = Choice::Once;
        }
        let allow = choice != Choice::Deny && p.can_allow;
        self.send_permit(ask, id, allow);
        let note = match (choice, grant) {
            (Choice::Deny, _) => format!("You denied: {}.", p.title),
            (Choice::Once, _) | (Choice::Always, None) => format!("You allowed: {}.", p.title),
            (Choice::Always, Some(grant)) => {
                let what = match &grant {
                    Grant::Kind(k) => kind_plural(Some(k)).to_owned(),
                    Grant::EditIn(f) => {
                        let home = std::env::var_os("HOME").map(PathBuf::from);
                        format!("edit files in {}", show_path(f, home.as_deref()))
                    }
                    Grant::KeepAnswers => "keep answers".to_owned(),
                };
                let saved = self.rules.allow_always(&rule_agent, &grant);
                match saved {
                    Ok(()) => format!(
                        "You allowed: {}. {agent} may {what} from now on without asking.",
                        p.title
                    ),
                    Err(e) => format!(
                        "You allowed: {}. {agent} may {what} without asking until mindmirror \
                         quits; the setting couldn't be saved ({e}).",
                        p.title
                    ),
                }
            }
        };
        let repeat = (allow && !self.guarded(&p))
            .then(|| self.repeat_key(ask, &p))
            .flatten();
        let what = repeat_what(&p);
        if let Some(a) = self.answers.get_mut(ask) {
            a.notes.push(note);
            // The same request again in this answer goes ahead without another card.
            if let Some(key) = repeat {
                let note = a.notes.len() - 1;
                a.allowed.insert(
                    key,
                    Allowed {
                        note,
                        repeats: 0,
                        what,
                    },
                );
            }
        }
        self.log.record(&AskEvent::Permission {
            ask: ask.to_owned(),
            title: p.title.clone(),
            kind: p.kind.clone(),
            answer: match choice {
                Choice::Once => Permitted::Once,
                Choice::Always => Permitted::Always,
                Choice::Deny => Permitted::Denied,
            },
        });
        if choice == Choice::Always {
            self.apply_rules();
        }
        true
    }

    /// Answers to keep without a press, oldest first: each ended well, from an agent whose
    /// answers are always kept. The caller keeps the ones still in the note.
    pub fn take_auto_keep(&mut self) -> Vec<AskId> {
        std::mem::take(&mut self.auto_keep)
    }

    /// What the ✓ menu on answer `ask` shows, for that answer's agent.
    pub fn keep_menu(&self, ask: &str) -> KeepMenu {
        let agent = self.rule_agent(ask);
        let edit_notes = self
            .notes_folder
            .as_deref()
            .filter(|f| self.rules.guard.edit_folder_ok(f))
            .map(|f| self.rules.edits_folder(&agent, f));
        KeepMenu {
            keep_answers: self.rules.keeps_answers(&agent),
            edit_notes,
        }
    }

    /// The ✓ menu's Always Keep Answers, for answer `ask`'s agent: on or off, saved. The note
    /// under the answer says what changed, and why it won't last when the save failed.
    pub fn set_keep_answers(&mut self, ask: &str, on: bool) -> bool {
        let agent = self.rule_agent(ask);
        if self.rules.keeps_answers(&agent) == on {
            return false;
        }
        let name = self.settings_name_of(ask);
        let saved = if on {
            self.rules.allow_always(&agent, &Grant::KeepAnswers)
        } else {
            self.rules.forget(&agent, &Grant::KeepAnswers)
        };
        let note = match (on, saved) {
            (true, Ok(())) => format!("{name}'s answers now go into the note when they finish."),
            (false, Ok(())) => format!("{name}'s answers wait for Keep again."),
            (true, Err(e)) => format!(
                "{name}'s answers go into the note until mindmirror quits; the setting couldn't \
                 be saved ({e})."
            ),
            (false, Err(e)) => format!(
                "{name}'s answers wait for Keep until mindmirror quits; the setting couldn't be \
                 saved ({e})."
            ),
        };
        if let Some(a) = self.answers.get_mut(ask) {
            a.notes.push(note);
        }
        true
    }

    /// The ✓ menu's Edit Notes Without Asking, for answer `ask`'s agent: the same rule a card's
    /// Always allow records for an edit in the notes folder, under the same guard. Open cards it
    /// covers are allowed at once. False when it can't be offered or nothing changed.
    pub fn set_edit_notes(&mut self, ask: &str, on: bool) -> bool {
        let Some(folder) = self
            .notes_folder
            .clone()
            .filter(|f| self.rules.guard.edit_folder_ok(f))
        else {
            return false;
        };
        let agent = self.rule_agent(ask);
        if self.rules.edits_folder(&agent, &folder) == on {
            return false;
        }
        let name = self.settings_name_of(ask);
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let shown = show_path(&folder, home.as_deref());
        let saved = if on {
            self.rules
                .allow_always(&agent, &Grant::EditIn(folder.clone()))
        } else {
            // Every rule that covers the folder goes, so the item reads as off afterwards.
            self.rules.forget_edits_covering(&agent, &folder)
        };
        let note = match (on, saved) {
            (true, Ok(())) => format!(
                "{name} may edit files in {shown} from now on without asking. Edits to \
                 mindmirror's own files still ask."
            ),
            (false, Ok(())) => format!("{name} asks again before editing files in {shown}."),
            (true, Err(e)) => format!(
                "{name} may edit files in {shown} without asking until mindmirror quits; the \
                 setting couldn't be saved ({e})."
            ),
            (false, Err(e)) => format!(
                "{name} asks again before editing files in {shown}, but the setting couldn't be \
                 saved ({e})."
            ),
        };
        if let Some(a) = self.answers.get_mut(ask) {
            a.notes.push(note);
        }
        if on {
            self.apply_rules();
        }
        true
    }

    /// After a new Always: other open cards it covers are allowed too.
    fn apply_rules(&mut self) {
        // Each answer's cards go by its own agent's rules.
        let agents: HashMap<AskId, String> = self
            .answers
            .keys()
            .map(|id| (id.clone(), self.rule_agent(id)))
            .collect();
        let proposals = &self.proposals;
        let covered: Vec<(AskId, PermissionAsk)> = self
            .answers
            .iter_mut()
            .flat_map(|(id, a)| {
                let agent = agents.get(id).cloned().unwrap_or_default();
                let (take, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut a.permissions)
                    .into_iter()
                    .partition(|p| {
                        // A request for more access waits for its own answer.
                        p.can_allow
                            && !p.grants
                            && !proposals.get(&p.id).is_some_and(|q| q.user_decides)
                            && self.rules.allows(&agent, p.kind.as_deref(), &p.paths)
                    });
                for p in &take {
                    a.always.remove(&p.id);
                    a.shown_in_full.remove(&p.id);
                }
                a.permissions = keep;
                take.into_iter()
                    .map(|p| (id.clone(), p))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (ask, p) in covered {
            self.allow_by_rule(&ask, p);
        }
    }

    /// Denies `p` without the user's answer: says why under the answer, and tells the agent.
    pub(super) fn close_card(&mut self, ask: &str, p: PermissionAsk, why: &str) {
        self.send_permit(ask, p.id, false);
        if let Some(a) = self.answers.get_mut(ask) {
            a.notes.push(format!("Denied: {}, {why}.", p.title));
            a.always.remove(&p.id);
            a.shown_in_full.remove(&p.id);
        }
        self.log.record(&AskEvent::Permission {
            ask: ask.to_owned(),
            title: p.title,
            kind: p.kind,
            answer: Permitted::Closed,
        });
    }

    /// The turn ended: any card still open is denied. A proposed edit's card stays: the agent
    /// was told the user decides, and nothing waits on the answer.
    pub(super) fn close_all(&mut self, ask: &str) {
        let proposals = &self.proposals;
        let open = self
            .answers
            .get_mut(ask)
            .map(|a| {
                let (keep, close) = std::mem::take(&mut a.permissions)
                    .into_iter()
                    .partition(|p| proposals.contains_key(&p.id));
                a.permissions = keep;
                close
            })
            .unwrap_or_default();
        for p in open {
            self.close_card(ask, p, "because the answer ended before you chose");
        }
    }
}

/// The card's title for `edit` to the note titled `note`.
fn edit_title(note: &str, edit: &mm_mcp::ProposedEdit) -> String {
    match edit.summary.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => format!("Edit “{note}”: {s}"),
        _ => format!("Edit “{note}”"),
    }
}

/// The request behind a proposed edit's card, which shows `diff`.
fn edit_request(
    id: PermissionId,
    title: String,
    path: Option<PathBuf>,
    diff: String,
) -> PermissionAsk {
    PermissionAsk {
        id,
        title,
        kind: Some("edit".into()),
        paths: path.into_iter().collect(),
        command: Some(diff),
        can_allow: true,
        input: None,
        once: true,
        grants: false,
    }
}

/// What a kind of request does, for “{agent} wants to …” on its card.
pub fn kind_action(kind: Option<&str>) -> &'static str {
    match kind {
        Some("read") => "read a file",
        Some("edit") => "edit a file",
        Some("delete") => "delete a file",
        Some("move") => "move a file",
        Some("search") => "search your files",
        Some("execute") => "run a command",
        Some("fetch") => "fetch a web page",
        Some("think") => "think it through",
        Some("switch_mode") => "switch modes",
        _ => "use a tool",
    }
}

/// ACP tool kinds that only look: a search of the notes folder as a whole needs no card.
fn reads_only(kind: Option<&str>) -> bool {
    matches!(kind, Some("read" | "search" | "think" | "fetch"))
}

/// The most of a request's input that [`repeat_key`] keeps; a bigger one always asks again.
const REPEAT_INPUT_MAX: usize = 16 * 1024;

/// What makes two permission requests "the same" for [`Answer::allowed`], or `None` when a
/// request is never allowed again without a card.
///
/// The key holds the tool kind, the title (the tool's identity, such as an MCP tool's name), the
/// files in the order given (a move keeps its direction) and what the tool is given:
/// - an address alone (an MCP server opening a page, a plain fetch) by its site, the origin a
///   browser would open (scheme, host and port, read with the `url` crate), since an agent asks
///   for the same site with a new query each time; an address that doesn't parse, whole;
/// - anything else by the whole input, so the same tool with other arguments asks again.
///
/// A request with no input is matched by what its card showed instead (an edit's diff).
///
/// Never repeated: commands (`execute`), since a shell keeps its folder and environment between
/// calls and a command can reach any file; a request with neither input nor anything shown
/// under its title (files alone, or a bare title), which says nothing of what it does; one whose input is over
/// [`REPEAT_INPUT_MAX`]; and one the agent offers no allow-once for, since allowing it would
/// grant the agent's own allow-always.
pub fn repeat_key(p: &PermissionAsk) -> Option<String> {
    let kind = p.kind.as_deref().unwrap_or("");
    if !p.once || kind == "execute" {
        return None;
    }
    let input = p.input.as_deref();
    if input.is_some_and(|i| i.len() > REPEAT_INPUT_MAX) {
        return None;
    }
    let paths: Vec<String> = p.paths.iter().map(|x| x.display().to_string()).collect();
    let target = match (address_only(kind, input), input) {
        (Some(address), _) => site(&address),
        (None, Some(i)) => format!("input:{i}"),
        // No input (mindmirror's own note edits, Codex's file changes): what the card showed
        // (the edit's diff) is the content, and without one the request never repeats, since
        // the same files could get anything.
        (None, None) => match p.command.as_deref() {
            Some(c) if c.len() <= REPEAT_INPUT_MAX => format!("command:{c}"),
            _ => return None,
        },
    };
    Some(format!(
        "{kind}\n{}\n{target}\npaths:{}",
        p.title,
        paths.join("\n")
    ))
}

/// The address a request's input names when that is all it gives: `url` or `uri`, and for a
/// fetch also the `prompt` it reads the page with.
fn address_only(kind: &str, input: Option<&str>) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(input?).ok()?;
    let o = v.as_object()?;
    let extra: &[&str] = if kind == "fetch" { &["prompt"] } else { &[] };
    let mut address = None;
    for (k, v) in o {
        match k.as_str() {
            "url" | "uri" if address.is_none() => address = Some(v.as_str()?.trim().to_owned()),
            k if extra.contains(&k) => {}
            _ => return None,
        }
    }
    address.filter(|a| !a.is_empty())
}

/// The origin a browser opens for `address` (`https://host:port`, the port only when it isn't
/// the scheme's own), or the whole address when it has none.
fn site(address: &str) -> String {
    match url::Url::parse(address) {
        Ok(u) if u.origin().is_tuple() => format!("site:{}", u.origin().ascii_serialization()),
        _ => format!("address:{address}"),
    }
}

/// The same in general, for “{agent} may … from now on”.
pub fn kind_plural(kind: Option<&str>) -> &'static str {
    match kind {
        Some("read") => "read files",
        Some("edit") => "edit files",
        Some("delete") => "delete files",
        Some("move") => "move files",
        Some("search") => "search your files",
        Some("execute") => "run commands",
        Some("fetch") => "fetch web pages",
        Some("think") => "think things through",
        Some("switch_mode") => "switch modes",
        _ => "use this tool",
    }
}
