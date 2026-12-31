//! The model and effort picker: which model an agent answers with, and how hard it thinks (its
//! reasoning effort).
//!
//! Nothing here is hard-coded per agent. Each agent says over ACP which models and efforts it
//! offers (its session settings, `configOptions`, with the categories `model` and
//! `thought_level`); Claude Code, Codex and Grok Build all do. The picker lists what the agent
//! offered for its newest session this run, or, before it has run, what it offered last time
//! (kept in settings as `offered`). An agent that offers neither gets no picker.
//!
//! The choice is the agent's, remembered in settings (`model` and `effort`): the Settings page
//! (⌘,) and the agent window show the same choice, and changing it in either changes it for the
//! agent's next turn, a follow-up in an open answer included (see [`crate::ask::link`]).
//! "Default" leaves the agent's own choice; a session that already switched keeps what it has.
//!
//! The picker is a self-contained component: [`view`] draws it for an agent id, and
//! [`window_row`] draws it in the agent window for the window's target.
//!
//! Beside them, [`access_button`] chooses how much the agent may do without asking: Full access
//! (the default) or Supervised, as in T3 Code. It is the agent's too (`access` in settings), and
//! every agent has it, whether or not it offers models.

use mm_acp::{OptionKind, SessionOption};
use mm_settings::{Access, Offer, Offered};
use rune::{El, PopupMenu, TextStyle, Tx, col, row, text};

use crate::State;
use crate::agent_window::{CardPlace, Target};
use crate::ask::Pick;
use crate::shell::Chrome;

/// The menu item that goes back to the agent's own choice.
pub const DEFAULT: &str = "mm-agent-default";

const LABEL: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const VALUE: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0);

/// One of the two settings, as the picker shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub kind: OptionKind,
    /// What the agent offers, in its order.
    pub values: Vec<Offer>,
    /// What the user chose; `None` for the agent's own default.
    pub picked: Option<String>,
    /// What the session has now, when one is open.
    pub now: Option<String>,
}

impl Choice {
    /// "Model" or "Effort".
    pub fn title(&self) -> &'static str {
        title(self.kind)
    }

    /// What the button says: the chosen value's name, else "Default" (with the session's own
    /// value when it says), and a chosen value the agent no longer offers by its id.
    pub fn label(&self) -> String {
        let name = |id: &str| self.values.iter().find(|v| v.id == id).map(shown);
        match &self.picked {
            Some(id) => name(id).unwrap_or_else(|| plain(id)),
            None => match self.now.as_deref().and_then(name) {
                Some(n) => format!("Default ({n})"),
                None => "Default".into(),
            },
        }
    }

    /// The chosen value isn't one the agent offers (now): it is left as the agent has it.
    pub fn unavailable(&self) -> bool {
        self.picked
            .as_ref()
            .is_some_and(|p| !self.values.iter().any(|v| &v.id == p))
    }

    /// The pop-up menu: Default, then every value, the chosen one checked.
    pub fn menu(&self) -> PopupMenu {
        let selected = self.picked.clone().unwrap_or_else(|| DEFAULT.into());
        let mut items = vec![(DEFAULT.to_owned(), "Default".to_owned())];
        items.extend(self.values.iter().map(|v| (v.id.clone(), shown(v))));
        PopupMenu::picker(items, &selected)
    }
}

/// A value's name as the picker shows it: the agent sends it, so it is made one line of plain
/// text ([`crate::settings::one_line`]) and can't reverse or hide the text around it. Its id when
/// nothing visible is left.
fn shown(v: &Offer) -> String {
    match crate::settings::one_line(&v.name) {
        n if n.is_empty() => plain(&v.id),
        n => n,
    }
}

/// An id shown in place of a name, cleaned the same way; "Unnamed" when nothing is left.
fn plain(id: &str) -> String {
    match crate::settings::one_line(id) {
        n if n.is_empty() => "Unnamed".into(),
        n => n,
    }
}

/// `word` with a capital first letter.
pub fn capitalized(word: &str) -> String {
    let mut c = word.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn title(kind: OptionKind) -> &'static str {
    match kind {
        OptionKind::Model => "Model",
        OptionKind::Effort => "Effort",
        OptionKind::Mode => "Mode",
        OptionKind::Other => "Setting",
    }
}

/// The values a session setting of `kind` offers. An agent's own `default` value is left out:
/// the picker's Default is the same thing, and Claude Code offers one.
fn values_of(options: &[SessionOption], kind: OptionKind) -> Option<Vec<Offer>> {
    mm_acp::option_of(options, kind).map(|o| {
        o.values
            .iter()
            .filter(|v| v.id != "default")
            .map(|v| Offer::new(v.id.clone(), v.name.clone()))
            .collect()
    })
}

/// What an agent's session offers, as settings keep it.
pub fn offered(options: &[SessionOption]) -> Offered {
    Offered {
        models: values_of(options, OptionKind::Model).unwrap_or_default(),
        efforts: values_of(options, OptionKind::Effort).unwrap_or_default(),
    }
}

/// The picker's settings for agent `agent`: what `live` (an open session's settings) offers,
/// else what the agent offered for its newest session this run, else what settings remember.
/// Only the settings the agent offers.
pub fn choices(s: &State, agent: &str, live: Option<&[SessionOption]>) -> Vec<Choice> {
    let pick = s.asks.pick(agent);
    let live = live.or_else(|| s.asks.offered.get(agent).map(Vec::as_slice));
    let kept = s
        .prefs
        .settings()
        .agent(agent)
        .map(|a| a.offered.clone())
        .unwrap_or_default();
    [OptionKind::Model, OptionKind::Effort]
        .into_iter()
        .filter_map(|kind| {
            let values = match live {
                Some(options) => values_of(options, kind)?,
                None => match kind {
                    OptionKind::Model => kept.models.clone(),
                    _ => kept.efforts.clone(),
                },
            };
            if values.is_empty() {
                return None;
            }
            let now = live
                .and_then(|o| mm_acp::option_of(o, kind))
                .map(|o| o.current.clone());
            Some(Choice {
                kind,
                values,
                picked: pick.of(kind).map(str::to_owned),
                now,
            })
        })
        .collect()
}

/// How a pop-up button looks: a filled pill with its value alone (Settings, where the row says
/// what it is), or a small line of text with no fill (under the agent window's text box).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Value,
    Line,
}

const LINE_LABEL: TextStyle = TextStyle::new(11.0, 400.0).lh(14.0);
const LINE_VALUE: TextStyle = TextStyle::new(11.0, 500.0).lh(14.0);

/// A pop-up button's frame and text, keyed `key`: `title` (if any) in the secondary color, then
/// `value`, cut short when the row is too narrow for it, then ▾. Never wider than its row.
fn frame(c: &Chrome, key: String, title: Option<&str>, value: String, style: Style) -> El {
    let (label_font, value_font, value_color) = match style {
        Style::Value => (LABEL, VALUE, c.text),
        Style::Line => (LINE_LABEL, LINE_VALUE, c.secondary),
    };
    let mut out = row()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .min_w(0.0)
        .max_w_full()
        .shrink()
        .center_y()
        .hover(c.hover)
        .press(c.press);
    out = match style {
        Style::Value => out.gap(4.0).h(24.0).px(8.0).radius(6.0).fill(c.field),
        Style::Line => out.gap(3.0).h(20.0).px(4.0).radius(4.0),
    };
    if let Some(title) = title {
        out = out.child(
            text(format!("{title}:"))
                .font(label_font)
                .color(c.secondary)
                .a11y_hidden(),
        );
    }
    out.child(
        text(value)
            .font(value_font)
            .color(value_color)
            .truncate()
            .min_w(0.0)
            .a11y_hidden(),
    )
    .child(text("▾").font(label_font).color(c.secondary).a11y_hidden())
}

/// The pop-up button for `choice`, keyed `{prefix}-model` or `{prefix}-effort`.
pub fn button(c: &Chrome, prefix: &str, agent: &str, choice: &Choice, style: Style) -> El {
    let key = format!(
        "{prefix}-{}",
        match choice.kind {
            OptionKind::Model => "model",
            OptionKind::Effort => "effort",
            OptionKind::Mode => "mode",
            OptionKind::Other => "other",
        }
    );
    let (agent, kind, menu) = (agent.to_owned(), choice.kind, choice.menu());
    let anchor = key.clone();
    let value = choice.label();
    let title = (style == Style::Line).then(|| choice.title());
    frame(c, key, title, value.clone(), style)
        .label(format!("{}: {value}", choice.title()))
        .on_press(move |_: &mut State, tx: &mut Tx| {
            let agent = agent.clone();
            tx.popup_menu(
                menu.clone(),
                anchor.clone(),
                move |s: &mut State, picked, _tx| {
                    if let Some(value) = picked {
                        s.pick_option(&agent, kind, value);
                    }
                },
            );
        })
}

/// The access pop-up for agent `agent`, keyed `{prefix}-access`: Full access (the agent runs
/// without permission cards) or Supervised (every request waits on a card), as in T3 Code. It
/// shows only the value, which names itself.
pub fn access_button(c: &Chrome, prefix: &str, agent: &str, access: Access, style: Style) -> El {
    let key = format!("{prefix}-access");
    let menu = PopupMenu::picker(
        [Access::Full, Access::Supervised]
            .iter()
            .map(|a| (a.id().to_owned(), a.name().to_owned()))
            .collect::<Vec<_>>(),
        access.id(),
    );
    let (agent, anchor) = (agent.to_owned(), key.clone());
    frame(c, key, None, access.name().to_owned(), style)
        .label(format!("Access: {}", access.name()))
        .help(match access {
            Access::Full => "Full access: the agent goes ahead without asking, except for mindmirror's own settings, version control and the agents' own settings",
            Access::Supervised => "Supervised: every request the agent makes waits for your answer",
        })
        .on_press(move |_: &mut State, tx: &mut Tx| {
            let agent = agent.clone();
            tx.popup_menu(
                menu.clone(),
                anchor.clone(),
                move |s: &mut State, picked, _tx| {
                    if let Some(a) = picked.and_then(Access::from_id) {
                        s.set_access(&agent, a);
                    }
                },
            );
        })
}

/// The row that holds the pop-up buttons, keyed `prefix`. It never runs past its parent: buttons
/// that don't fit beside each other go on to the next line, and a button wider than the whole
/// row cuts its value short with an ellipsis (its label still names all of it).
fn pills(prefix: &str, style: Style) -> El {
    let out = row()
        .key(prefix.to_owned())
        .flex_wrap()
        .items_center()
        .min_w(0.0);
    match style {
        Style::Value => out.gap(6.0),
        // Lines of small text: close together when they wrap, a little apart side by side.
        Style::Line => out.gaps(2.0, 10.0),
    }
}

/// The picker for agent `agent`: a pop-up button per setting the agent offers, keyed under
/// `prefix`, drawn as `style`. `None` when it offers neither.
pub fn view(
    s: &State,
    c: &Chrome,
    prefix: &str,
    agent: &str,
    live: Option<&[SessionOption]>,
    style: Style,
) -> Option<El> {
    let choices = choices(s, agent, live);
    if choices.is_empty() {
        return None;
    }
    let mut out = pills(prefix, style);
    for choice in &choices {
        out = out.child(button(c, prefix, agent, choice, style));
    }
    Some(out)
}

/// The agent id the window's `target` goes to: the answer's agent, the agent picked with @, an
/// @mentioned agent on the line, else the default one (the old default while it finishes its
/// turns after a switch). `None` with no agent set up.
pub fn window_agent_id(s: &State, target: &Target) -> Option<String> {
    let open = s.notes.open();
    // The line a new ask comes from, and the thread that made the card it is about.
    let (at, made_by) = match target {
        Target::Answer(id) => return s.asks.link_agent_of(id),
        Target::Mention(_, agent) => return Some(agent.clone()),
        Target::Line(at) => (*at, None),
        Target::Card(surface) => match s.card_place(surface)? {
            CardPlace::Answer(id) => return s.asks.link_agent_of(&id),
            CardPlace::Line(at) => (at, open.ui.made_by(surface)),
        },
    };
    if let Some((id, _)) = s.asks.agent_for_card(&open.editor, at, made_by) {
        return Some(id);
    }
    // As the window names it: the agent the ask goes to now.
    let r = &s.roster;
    let live = s.asks.running_default();
    r.agents
        .iter()
        .find(|a| a.id == live)
        .or_else(|| r.agents.iter().find(|a| a.id == r.default))
        .map(|a| a.id.clone())
}

/// The picker in the agent window, for the agent its target goes to: a small line of text
/// under the text box with its model and effort where it offers them, then its access; each
/// opens its own choices. A follow-up shows its answer's session as it stands.
pub fn window_row(s: &State, target: &Target, dark: bool) -> Option<El> {
    let agent = window_agent_id(s, target)?;
    let card_answer = match target {
        Target::Card(surface) => match s.card_place(surface) {
            Some(CardPlace::Answer(id)) => Some(id),
            _ => None,
        },
        _ => None,
    };
    let live = match target {
        Target::Card(_) => card_answer.as_deref().and_then(|id| s.asks.options_of(id)),
        Target::Answer(id) => s.asks.options_of(id),
        Target::Line(_) | Target::Mention(..) => None,
    };
    let c = Chrome::new(dark);
    let prefix = "agent-window-pick";
    let access = access_button(&c, prefix, &agent, s.asks.pick(&agent).access, Style::Line);
    // What the agent offers: the answer's session, else its newest session this run.
    let modes = live.or_else(|| s.asks.offered.get(&agent).map(Vec::as_slice));
    let unguarded = modes.is_some_and(crate::ask::link::cannot_guard);
    let row = match view(s, &c, prefix, &agent, live, Style::Line) {
        Some(picker) => picker.child(access),
        None => pills(prefix, Style::Line).child(access),
    };
    if !unguarded {
        return Some(row);
    }
    let name = s
        .roster
        .agents
        .iter()
        .find(|a| a.id == agent)
        .map_or("This agent", |a| a.name.as_str());
    Some(
        col().gap(4.0).min_w(0.0).child(row).child(
            text(format!(
                "mindmirror doesn't know which of {name}'s modes asks first, so it can't keep \
                 it away from its own settings, and can't promise Supervised."
            ))
            .key(format!("{prefix}-unguarded"))
            .font(LINE_LABEL)
            .color(c.secondary)
            .px(4.0)
            .wrap(),
        ),
    )
}

impl State {
    /// The user picked `value` (an id the agent offered, or [`DEFAULT`]) for agent `agent`'s
    /// setting `kind`: kept in settings and used from the agent's next turn.
    pub(crate) fn pick_option(&mut self, agent: &str, kind: OptionKind, value: &str) {
        let value = (value != DEFAULT).then(|| value.to_owned());
        self.prefs.commit();
        let Some(a) = self.prefs.file.settings.agent_mut(agent) else {
            return;
        };
        let slot = match kind {
            OptionKind::Model => &mut a.model,
            OptionKind::Effort => &mut a.effort,
            OptionKind::Mode | OptionKind::Other => return,
        };
        if *slot == value {
            return;
        }
        *slot = value;
        let pick = Pick {
            model: a.model.clone(),
            effort: a.effort.clone(),
            access: a.access,
        };
        self.save_settings();
        self.asks.set_pick(agent, pick);
    }

    /// The user chose `access` for agent `agent`: kept in settings, and used from its next
    /// request on. Switching to Full access lets its waiting cards go ahead (all but those for
    /// mindmirror's own files).
    pub(crate) fn set_access(&mut self, agent: &str, access: Access) {
        self.prefs.commit();
        let Some(a) = self.prefs.file.settings.agent_mut(agent) else {
            return;
        };
        if a.access == access {
            return;
        }
        a.access = access;
        let pick = Pick {
            model: a.model.clone(),
            effort: a.effort.clone(),
            access,
        };
        self.save_settings();
        self.record_supervised(agent, access == Access::Supervised);
        self.asks.choose_pick(agent, pick);
    }

    /// Hands every agent's chosen model and effort to the ask flow.
    pub(crate) fn apply_picks(&mut self) {
        let picks: Vec<(String, Pick)> = self
            .prefs
            .settings()
            .agents
            .iter()
            .map(|a| {
                (
                    a.id.clone(),
                    Pick {
                        model: a.model.clone(),
                        effort: a.effort.clone(),
                        access: a.access,
                    },
                )
            })
            .collect();
        for (id, pick) in picks {
            self.asks.set_pick(&id, pick);
        }
    }

    /// Keeps in settings what agents said they offer, so Settings lists it before they run
    /// again. True when anything changed.
    pub(crate) fn keep_offered(&mut self) -> bool {
        let mut changed = false;
        let offers = self.asks.take_offered();
        if !offers.is_empty() {
            // First what an agent may have just written to the file, so this goes on top of it.
            changed = self.pick_up_settings(std::time::Instant::now(), true);
        }
        for (agent, options) in offers {
            let now = offered(&options);
            if let Some(a) = self.prefs.file.settings.agent_mut(&agent)
                && a.offered != now
            {
                a.offered = now;
                changed = true;
            }
        }
        if changed {
            self.save_settings();
        }
        changed
    }
}

#[cfg(test)]
#[path = "agent_picker_tests.rs"]
mod tests;
