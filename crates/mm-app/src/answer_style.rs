//! How the agent answers: [`AnswerStyle::Auto`] (it decides, as always), Text only, or Rich (with
//! mindmirror's components).
//!
//! - A small icon in the page's margin, beside the caret's line, opens a menu with the three. It
//!   shows, faint, while that line is an ask (it names an agent or ends in a question mark) and
//!   whenever the note's choice isn't Auto; on any other line only the pointer over it shows it.
//! - `/text`, `/rich` and `/auto` do the same from the keyboard. At the start of a line with
//!   words after it, or on a line that says something, they also ask, as ⌘Return does. On an
//!   empty line they only choose.
//! - The choice is the note's: it stays until changed, and is kept in the note's history
//!   ([`KIND`]), never in the note.
//! - Any agent follows it, since it goes with each ask as a sentence of the prompt
//!   ([`AnswerStyle::prompt`]). Text only leaves the guide to mindmirror's components out of a
//!   new conversation (it goes along with the first ask there that may use them), and a card an
//!   agent sends all the same is refused ([`REFUSED`]). The card tools themselves stay in the
//!   agent's session: it is opened ahead of the ask, and one without them would make the ask
//!   wait for a new session.
//! - The built-in slash commands say what they make, so the choice doesn't touch them, and
//!   neither a press on a card nor an ask to change one card does.

use mm_store::HistoryEvent;
use rune::{El, Icon, PopupItem, PopupMenu, Tx, el, row};
use serde_json::json;

use crate::agent_window::Target;
use crate::ask::{Asks, block};
use crate::asking::AskAt;
use crate::commands::{Command, Group, Shape, Takes, Typed};
use crate::editor::{self, BODY, Look};
use crate::mention::Kind;
use crate::state::State;

/// The kind of history event that keeps a note's choice: `{"answers": "text"}`.
pub const KIND: &str = "answer_style";
/// The icon beside the caret's line, which its menu hangs from.
pub const KEY: &str = "answer-style";

/// What an agent is told when it sends a card for an ask that wants text.
pub const REFUSED: &str = "The user asked for a text answer this time, so mindmirror shows no \
cards for it. Answer in Markdown instead.";

/// How the agent answers an ask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AnswerStyle {
    /// The agent decides.
    #[default]
    Auto,
    /// Markdown, with no components.
    Text,
    /// mindmirror's components where they help.
    Rich,
}

impl AnswerStyle {
    pub const ALL: [AnswerStyle; 3] = [AnswerStyle::Auto, AnswerStyle::Text, AnswerStyle::Rich];

    /// Its id in the menu and the history, and its slash command.
    pub fn id(self) -> &'static str {
        match self {
            AnswerStyle::Auto => "auto",
            AnswerStyle::Text => "text",
            AnswerStyle::Rich => "rich",
        }
    }

    fn from_id(id: &str) -> Option<AnswerStyle> {
        AnswerStyle::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Its name in the menu.
    pub fn title(self) -> &'static str {
        match self {
            AnswerStyle::Auto => "Auto",
            AnswerStyle::Text => "Text only",
            AnswerStyle::Rich => "Rich, with cards",
        }
    }

    /// What its slash command says it does.
    fn does(self) -> &'static str {
        match self {
            AnswerStyle::Auto => "Let the agent choose how to answer",
            AnswerStyle::Text => "Answer in text only",
            AnswerStyle::Rich => "Answer with cards, tables and charts",
        }
    }

    /// What an ask tells the agent about it; nothing for Auto.
    pub fn prompt(self) -> Option<&'static str> {
        match self {
            AnswerStyle::Auto => None,
            AnswerStyle::Text => Some(
                "For this answer I want text only: write it in plain Markdown, and don't make \
                 cards, boards or other components with `ui_show`.",
            ),
            AnswerStyle::Rich => Some(
                "For this answer I want a rich one, even when I'm only asking a question: build \
                 it with mindmirror's components (tables, charts, checklists, cards) through \
                 `ui_show`, with everything I need to know on them, since text around them is \
                 hidden. Answer in text only if no component would make it clearer.",
            ),
        }
    }

    fn icon(self) -> &'static Icon {
        match self {
            AnswerStyle::Auto => &AUTO_ICON,
            AnswerStyle::Text => &TEXT_ICON,
            AnswerStyle::Rich => &RICH_ICON,
        }
    }
}

/// Lines of text over two small cards: either.
static AUTO_ICON: Icon = Icon {
    name: "mm-answer-auto",
    view: 16.0,
    body: r#"<path d="M2.75 4H13.25M2.75 7H9.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" fill="none"/><path d="M3.75 9.75H6.25A1 1 0 0 1 7.25 10.75V12A1 1 0 0 1 6.25 13H3.75A1 1 0 0 1 2.75 12V10.75A1 1 0 0 1 3.75 9.75ZM9.75 9.75H12.25A1 1 0 0 1 13.25 10.75V12A1 1 0 0 1 12.25 13H9.75A1 1 0 0 1 8.75 12V10.75A1 1 0 0 1 9.75 9.75Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/>"#,
};
/// Lines of text.
static TEXT_ICON: Icon = Icon {
    name: "mm-answer-text",
    view: 16.0,
    body: r#"<path d="M2.75 3.5H13.25M2.75 6.5H13.25M2.75 9.5H13.25M2.75 12.5H8.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" fill="none"/>"#,
};
/// A card with a heading and a small chart.
static RICH_ICON: Icon = Icon {
    name: "mm-answer-rich",
    view: 16.0,
    body: r#"<path d="M4.25 2.75H11.75A1.5 1.5 0 0 1 13.25 4.25V11.75A1.5 1.5 0 0 1 11.75 13.25H4.25A1.5 1.5 0 0 1 2.75 11.75V4.25A1.5 1.5 0 0 1 4.25 2.75Z" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" fill="none"/><path d="M5.5 10.5V8.5M8 10.5V5.5M10.5 10.5V7.25" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" fill="none"/>"#,
};

/// The slash commands for it, for [`crate::commands::all`].
pub fn commands() -> impl Iterator<Item = Command> {
    [AnswerStyle::Text, AnswerStyle::Rich, AnswerStyle::Auto]
        .into_iter()
        .map(|s| Command {
            name: s.id().into(),
            title: s.does().into(),
            hint: String::new(),
            aliases: &[],
            group: Group::Answer,
            takes: Takes::Note,
            shape: Shape::Own,
            prompt: String::new(),
        })
}

/// What `cmd` chooses, when it is one of [`commands`].
pub fn of_command(cmd: &Command) -> Option<AnswerStyle> {
    (cmd.group == Group::Answer)
        .then(|| AnswerStyle::from_id(&cmd.name))
        .flatten()
}

/// The choice a note's history keeps: the last one made.
pub fn kept(events: &[HistoryEvent]) -> AnswerStyle {
    events
        .iter()
        .rev()
        .filter(|ev| ev.kind == KIND)
        .find_map(|ev| AnswerStyle::from_id(ev.data.get("answers")?.as_str()?))
        .unwrap_or_default()
}

impl State {
    /// How asks in the open note are answered.
    pub(crate) fn answer_style(&self) -> AnswerStyle {
        self.answer_styles
            .get(&self.notes.open_id())
            .copied()
            .unwrap_or_default()
    }

    /// The open note's history was read: takes up the choice it keeps, unless one was made since.
    pub(crate) fn recall_answer_style(&mut self, events: &[HistoryEvent]) {
        self.answer_styles
            .entry(self.notes.open_id())
            .or_insert_with(|| kept(events));
    }

    /// Asks in the open note are answered in `style` from now on.
    pub(crate) fn set_answer_style(&mut self, style: AnswerStyle) {
        let open = self.notes.open_id();
        if self.answer_styles.insert(open, style) != Some(style) {
            let ev = HistoryEvent::new(KIND, json!({"answers": style.id()}));
            self.history.unwritten.entry(open).or_default().push(ev);
        }
    }

    /// `/text`, `/rich` or `/auto` typed as `t`: chooses `style`, takes the command out of the
    /// note and asks what's left on its line, as ⌘Return does. With nothing there, it only
    /// chooses.
    pub(crate) fn answer_in(&mut self, style: AnswerStyle, t: &Typed, tx: &mut Tx) {
        self.set_answer_style(style);
        let ed = &mut self.notes.open_mut().editor;
        let at = match &t.words {
            // The words are the question, so they stay in the note.
            Some(w) => {
                let words = &ed.doc.text[w.clone()];
                let skip = words.len() - words.trim_start().len();
                let (from, to) = (t.range.start, w.start + skip);
                let end = ed.doc.focus.max(to) - (to - from);
                ed.doc.break_history_group();
                ed.doc.undo_group(|d| {
                    d.set_selection(from, to);
                    d.insert("");
                });
                ed.doc.break_history_group();
                ed.doc.set_caret(end);
                from
            }
            None => crate::commands::take_out(ed, t),
        };
        self.ask_line(at, tx);
    }

    /// Asks the line holding byte `at` as ⌘Return does, when it says something. With no agent
    /// set up, the agent window says so.
    pub(crate) fn ask_line(&mut self, at: usize, tx: &mut Tx) {
        let ed = &self.notes.open().editor;
        let line = editor::line_range(&ed.doc.text, at);
        if Asks::question(ed, &line).is_empty() {
            crate::back_to_note(self, tx);
        } else if self.roster.agents.is_empty() {
            self.open_hung_window(Target::Line(at), tx);
        } else {
            self.ask_at(at, AskAt::default());
            tx.focus("note", false);
        }
    }
}

/// How the icon shows at rest: not at all, or faintly.
fn rest(s: &State, at: usize) -> Option<f32> {
    let ed = &s.notes.open().editor;
    let line = editor::line_range(&ed.doc.text, at);
    let question = Asks::question(ed, &line);
    let style = s.answer_style();
    if question.is_empty() && style == AnswerStyle::Auto {
        return None;
    }
    if let Some(id) = s.asks.answer_on_line(ed, at) {
        // Asked already: asking again from here replaces its answer, once that has ended.
        let running = s
            .asks
            .answers
            .get(&id)
            .is_some_and(|a| a.status.in_flight());
        return (!running).then_some(0.0);
    }
    let ask = question.trim_end().ends_with('?')
        || Asks::mentions_on(ed, at)
            .iter()
            .any(|(k, _, _)| *k == Kind::Agent);
    Some(if ask || style != AnswerStyle::Auto {
        0.6
    } else {
        0.0
    })
}

/// The icon beside the caret's line and the byte it hangs from, for the note's field to lay out.
/// It takes no room in the text: it sits in the page's margin, level with the line.
pub fn beside_line(s: &State, look: &Look) -> Option<(usize, El)> {
    let doc = &s.notes.open().editor.doc;
    if !(doc.focused || s.answer_menu) || s.roster.agents.is_empty() {
        return None;
    }
    let at = editor::line_range(&doc.text, doc.focus).end;
    let rest = rest(s, at)?;
    let up = (look.font(BODY).line_height + BUTTON_H) / 2.0;
    let icon = row()
        .key("answer-style-line")
        .w_full()
        .h(0.0)
        .hover_group()
        .child(el().grow(1.0))
        .child(
            el().w(0.0).h(0.0).child(
                button(s, KEY, look)
                    .absolute(2.0, -up)
                    .group_opacity(if s.answer_menu { 1.0 } else { rest }, 1.0),
            ),
        );
    Some((at, icon))
}

/// The height of [`block::icon_button`].
const BUTTON_H: f32 = 24.0;

/// The button, keyed `key`: its icon says the choice, and a press opens the menu.
pub fn button(s: &State, key: &'static str, look: &Look) -> El {
    let now = s.answer_style();
    // Picked, it shows in the agent's colour.
    let color = match now {
        AnswerStyle::Auto => look.secondary,
        _ => block::accent(look.dark),
    };
    block::icon_button_in(
        color,
        key.to_owned(),
        format!("Answers: {}", now.title()),
        format!(
            "Answers: {}. Click to change (or type /text, /rich)",
            now.title()
        ),
        now.icon(),
        look,
        move |s: &mut State, tx: &mut Tx| open(s, key, tx),
    )
}

/// The menu of the three, the note's choice checked. It hangs under the icon, which says the
/// choice too, so the menu isn't told what is selected: it would open over the icon.
pub fn menu(now: AnswerStyle) -> PopupMenu {
    PopupMenu::new()
        .items(AnswerStyle::ALL.map(|s| PopupItem::new(s.id(), s.title()).checked(s == now)))
}

fn open(s: &mut State, key: &'static str, tx: &mut Tx) {
    let in_note = key == KEY;
    s.answer_menu = in_note;
    tx.popup_menu(
        menu(s.answer_style()),
        key,
        move |s: &mut State, picked, tx| {
            s.answer_menu = false;
            if let Some(style) = picked.and_then(AnswerStyle::from_id) {
                s.set_answer_style(style);
            }
            if in_note {
                crate::back_to_note(s, tx);
            }
        },
    );
}

#[cfg(test)]
#[path = "answer_style_tests.rs"]
mod tests;
