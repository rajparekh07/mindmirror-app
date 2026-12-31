//! Slash commands: type `/` in a note, pick one, and the default agent gets a ready-made prompt.
//!
//! - `/` opens the menu at the start of a word, as `@` opens the mention picker: at the start of
//!   a line or after a space or an opening bracket, never in code, and never inside a word, so
//!   `and/or`, `25/12`, `~/notes` and `https://…` stay text. Letters narrow the list, by a
//!   command's name, its other names and its description; when nothing matches (`/usr/bin`) the
//!   menu goes. Up and Down move, Esc closes the menu for that `/`.
//! - Return never runs a command the user didn't pick: it runs the highlighted one, and a row is
//!   highlighted once two letters of its own name are typed or the arrow keys are on it. Inside a
//!   sentence, where `/plan` may be a word or a path, it takes the arrow keys, or Tab.
//! - Words go after the name at the start of a line: `/canvas a bar chart of sales`. Tab
//!   completes the name for that. While a line starts with a command's whole name, the menu
//!   shows that command, and Return (or ⌘Return, anywhere on the line) runs it with the words. A
//!   mention among them goes along: `/summary @Trip plan`. Elsewhere in a line a space ends it.
//! - Running a command takes what was typed out of the note, as one undoable edit, and the
//!   answer lands under that line. It asks the default agent, unless the words or the line name
//!   another with an `@agent` pill. A line that already has an answer from that agent gets the
//!   command as a follow-up in it.
//! - What a command is about ([`About`]): the words after it, else the rest of its line, else the
//!   whole note, which the agent reads with `note_read`. For text you select, the commands are
//!   in the text's own menu (right-click), since typing `/` over a selection replaces it.
//! - A command that needs something to go on ([`Takes`]) and finds nothing on its line opens the
//!   agent window ([`crate::agent_window`]) to ask for it; sending that empty uses the note.
//! - A command that isn't about a line or a selection can rewrite the whole note, so its edits
//!   wait for the user on one card, also with full access ([`shows_change_first`]).
//! - In the agent window, a request that starts with a command's name (`/shorten`) runs it on
//!   what the window is about. Any other `/word` goes to the agent as typed: agents have
//!   commands of their own.
//! - `/text`, `/rich` and `/auto` choose how the agent answers ([`crate::answer_style`]).
//! - `/custom` makes a command of the user's own, and changes or deletes one ([`custom`]). They
//!   are kept in the settings file.
//!
//! The prompt starts with a line that names the command and its words ([`shown`]), which is what
//! the note's history keeps in place of the whole prompt. It never starts with `/`: agents read
//! that as a command of theirs.

pub mod builtin;
pub mod custom;

use std::ops::Range;

use rune::{
    Align, El, PopupItem, PopupMenu, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, row, text,
};

use crate::State;
use crate::agent_window::Target;
use crate::answer_style::{self, AnswerStyle};
use crate::ask::{self, Asks, Mention, block};
use crate::asking::AskAt;
use crate::editor::{self, Editor, Look};
use crate::mention::{self, Kind, Query};

/// The command that opens the window for making one's own.
pub const CUSTOM: &str = "custom";
/// Longest line the menu follows a command's words on.
const MAX_WORDS: usize = 2000;
/// Where the words typed after a command go in a prompt of the user's own.
pub const INPUT: &str = "{input}";

/// Where a command is listed in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// The user's own.
    Yours,
    /// Things the agent builds in the note.
    Make,
    Plan,
    Write,
    Think,
    /// How the agent answers ([`crate::answer_style`]).
    Answer,
    /// `/custom`.
    More,
}

impl Group {
    pub const ALL: [Group; 7] = [
        Group::Yours,
        Group::Make,
        Group::Plan,
        Group::Write,
        Group::Think,
        Group::Answer,
        Group::More,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Yours => "Yours",
            Group::Make => "Make",
            Group::Plan => "Plan",
            Group::Write => "Write",
            Group::Think => "Think",
            Group::Answer => "How it answers",
            Group::More => "Your own",
        }
    }
}

/// What a command needs before it can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Nothing: with no words and nothing on its line, it works on the note.
    Note,
    /// Something to be about. With nothing on its line, the user is asked, and may answer with
    /// the note.
    Subject,
    /// Words that say how (`/translate Hindi`), whatever it works on.
    Words,
}

/// What comes back, which decides the rule that ends the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// UI in the note, with `ui_show`.
    Card,
    /// A change to the note's own text, with `note_propose_edit`.
    Edit,
    /// Text under the line.
    Text,
    /// A command of the user's own: their prompt says it all.
    Own,
}

/// A command as the menu lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    /// What it does, beside its name.
    pub title: String,
    /// What the agent window asks for when it needs words.
    pub hint: String,
    pub aliases: &'static [&'static str],
    pub group: Group,
    pub takes: Takes,
    pub shape: Shape,
    pub prompt: String,
}

/// Every command, in the menu's order: the user's own, the built-in ones (without any that one of
/// the user's own has the name of), the ones for how the agent answers, then `/custom`.
pub fn all(own: &[mm_settings::Command]) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::new();
    for c in own {
        // One written by hand with a name that can't be typed, or with nothing to say, waits in
        // `/custom`'s list.
        let usable = mm_settings::command_name(&c.name).as_deref() == Some(&c.name)
            && c.name != CUSTOM
            && !c.prompt.trim().is_empty()
            && !out.iter().any(|o| o.name == c.name);
        if !usable {
            continue;
        }
        let line = c.prompt.lines().map(str::trim).find(|l| !l.is_empty());
        out.push(Command {
            name: c.name.clone(),
            title: crate::settings::one_line(&line.unwrap_or_default().replace(INPUT, "…")),
            hint: "What should it be about?".into(),
            aliases: &[],
            group: Group::Yours,
            takes: if c.prompt.contains(INPUT) {
                Takes::Subject
            } else {
                Takes::Note
            },
            shape: Shape::Own,
            prompt: c.prompt.clone(),
        });
    }
    for b in builtin::BUILTINS {
        if out.iter().any(|o| o.name == b.name) {
            continue;
        }
        out.push(Command {
            name: b.name.into(),
            title: b.title.into(),
            hint: b.hint.into(),
            aliases: b.aliases,
            group: b.group,
            takes: b.takes,
            shape: b.shape,
            prompt: b.prompt.into(),
        });
    }
    for c in answer_style::commands() {
        if !out.iter().any(|o| o.name == c.name) {
            out.push(c);
        }
    }
    out.push(Command {
        name: CUSTOM.into(),
        title: "Make a command, or change one of yours".into(),
        hint: String::new(),
        aliases: &["new", "add", "command", "commands"],
        group: Group::More,
        takes: Takes::Note,
        shape: Shape::Own,
        prompt: String::new(),
    });
    out
}

/// How well `c` matches what was typed after `/` (lower is better), or `None`.
fn rank(c: &Command, typed: &str) -> Option<u8> {
    if typed.is_empty() {
        return Some(0);
    }
    let q = typed.to_lowercase();
    if c.name == q {
        Some(0)
    } else if c.name.starts_with(&q) {
        Some(1)
    } else if c.aliases.iter().any(|a| a.starts_with(&q)) {
        Some(2)
    } else if q.chars().count() >= 3
        && c.title
            .to_lowercase()
            .split(|ch: char| !ch.is_alphanumeric())
            .any(|w| w.starts_with(&q))
    {
        Some(3)
    } else {
        None
    }
}

/// The commands for `typed`, best match first.
pub fn matches(typed: &str, all: &[Command]) -> Vec<Command> {
    let mut hits: Vec<(u8, &Command)> = all
        .iter()
        .filter_map(|c| rank(c, typed).map(|r| (r, c)))
        .collect();
    hits.sort_by_key(|(r, _)| *r);
    hits.into_iter().map(|(_, c)| c.clone()).collect()
}

// ---------------------------------------------------------------------------------------------
// What's typed
// ---------------------------------------------------------------------------------------------

/// A command being typed in the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// The `/` and what belongs to it: up to the caret for a name being typed, up to the line's
    /// end once words follow it.
    pub range: Range<usize>,
    pub name: String,
    /// The words after the name, once there is a space after it.
    pub words: Option<Range<usize>>,
}

impl Typed {
    /// For [`mention::Picker`], which keeps the menu's place.
    fn query(&self, doc: &TextEdit) -> Query {
        Query {
            range: self.range.clone(),
            text: doc.text[self.range.clone()].to_owned(),
        }
    }
}

fn is_name(s: &str) -> bool {
    s.chars().count() <= mm_settings::MAX_COMMAND_NAME
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
}

/// The line holding byte `at`, up to the first answer on it, and where its text starts: after
/// blanks, a task's box and earlier answers' marks.
fn line_of(doc: &TextEdit, at: usize) -> (usize, usize) {
    let line = editor::line_range(&doc.text, at);
    let (mut start, mut end) = (line.start, line.end);
    let blank = |r: Range<usize>| doc.text.get(r).is_none_or(|t| t.trim().is_empty());
    for (r, id) in doc.pills() {
        if r.start < line.start || r.end > line.end {
            continue;
        }
        let answer = ask::is_answer(id);
        if blank(start..r.start) && (answer || crate::editor::markdown::task_state(id).is_some()) {
            start = r.end;
        } else if answer {
            end = end.min(r.start);
        }
    }
    let text = &doc.text[start..end];
    (start + (text.len() - text.trim_start().len()), end)
}

/// The command the line holding byte `at` starts with, words and all, when `known` says there is
/// one of that name.
pub fn on_line(doc: &TextEdit, at: usize, known: impl Fn(&str) -> bool) -> Option<Typed> {
    let (start, end) = line_of(doc, at.min(doc.text.len()));
    let line = &doc.text[start..end];
    let rest = line.strip_prefix('/')?;
    let name = rest.split(char::is_whitespace).next()?;
    if !is_name(name) || !known(&name.to_lowercase()) {
        return None;
    }
    let name_end = start + 1 + name.len();
    if mention::in_code_or_pill(doc, start..name_end) || end - start > MAX_WORDS {
        return None;
    }
    Some(Typed {
        range: start..end,
        name: name.to_lowercase(),
        words: (name_end < end).then_some(name_end..end),
    })
}

/// The caret's line has a `/` before the caret, so the commands are worth listing: this is asked
/// on every key and every frame.
fn has_slash(doc: &TextEdit) -> bool {
    let caret = doc.focus.min(doc.text.len());
    let line = editor::line_range(&doc.text, caret);
    doc.text
        .get(line.start..caret)
        .is_some_and(|t| t.contains('/'))
}

/// The command being typed at the caret, focus or not: a click on the menu takes the focus from
/// the note before it lands. `known` says whether there's a command of a name.
pub fn at_caret(doc: &TextEdit, known: impl Fn(&str) -> bool) -> Option<Typed> {
    if doc.anchor != doc.focus {
        return None;
    }
    let caret = doc.focus.min(doc.text.len());
    let line = editor::line_range(&doc.text, caret);
    let before = doc.text.get(line.start..caret)?;
    // A command's whole name at the line's start, with words after it or the caret still in it.
    // With the caret at the end of a name alone, a longer one may be on its way.
    if let Some(t) = on_line(doc, caret, known)
        && t.range.start < caret
        && caret <= t.range.end
        && (t.words.is_some() || caret < t.range.end)
    {
        return Some(t);
    }
    // In the middle of a word that was already there (`/pr|oc/cpuinfo`), nothing is being typed.
    let next = doc.text[caret..].chars().next();
    if next.is_some_and(|c| c == '/' || is_name(c.encode_utf8(&mut [0; 4]))) {
        return None;
    }
    let at = line.start + before.rfind('/')?;
    let name = &doc.text[at + 1..caret];
    let starts_a_word = doc.text[line.start..at]
        .chars()
        .next_back()
        .is_none_or(|p| p.is_whitespace() || matches!(p, '(' | '[' | '"' | '“' | '\''))
        // Right after a task's box or an answer's mark.
        || line_of(doc, caret).0 == at;
    // Inline code still being typed: its closing backtick makes it code.
    let in_open_code = doc.text[line.start..at].matches('`').count() % 2 == 1;
    if in_open_code || !starts_a_word || !is_name(name) || mention::in_code_or_pill(doc, at..caret)
    {
        return None;
    }
    Some(Typed {
        range: at..caret,
        name: name.to_lowercase(),
        words: None,
    })
}

/// Takes what was typed for a command out of the note, as one undoable edit, with the space it
/// would leave behind. The caret ends where the `/` was, which is returned.
pub(crate) fn take_out(ed: &mut Editor, t: &Typed) -> usize {
    let doc = &mut ed.doc;
    let mut r = t.range.clone();
    let spaced = doc.text[..r.start].ends_with(' ');
    let then = doc.text[r.end..].chars().next();
    if spaced && then.is_none_or(char::is_whitespace) {
        r.start -= 1;
    }
    doc.break_history_group();
    doc.undo_group(|d| {
        d.set_selection(r.start, r.end);
        d.insert("");
    });
    doc.break_history_group();
    doc.set_caret(r.start);
    r.start
}

// ---------------------------------------------------------------------------------------------
// The prompt
// ---------------------------------------------------------------------------------------------

/// What a command works on, besides the words typed after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// Nothing but the words: `note` when there is a note around them worth reading.
    Words { note: bool },
    /// The whole note.
    Note,
    /// Notes or files mentioned in the words, which go along with the ask.
    Mentions,
    /// The line it was asked from, which goes along with the ask.
    Line,
    /// That line, in a follow-up: only the prompt goes.
    LineText(String),
    /// Selected lines, which go along with the ask.
    Selection,
    /// Selected words within the line, or a selection in a follow-up.
    Selected(String),
    /// The answer it follows up on.
    Answer,
    /// The card the agent window was opened on, which goes along with the ask.
    Card,
}

/// Whether a command about `about` that rewrites what's in the note shows the change for the user
/// to accept first, also with full access: when it isn't about a line or a selection, it can
/// change text all over the note. To have those edits go ahead like any other, return false.
fn shows_change_first(about: &About) -> bool {
    match about {
        About::Note | About::Words { .. } | About::Mentions | About::Answer => true,
        About::Line | About::LineText(_) | About::Selection | About::Selected(_) | About::Card => {
            false
        }
    }
}

/// The first words of every command's prompt.
pub const LEAD: &str = "I picked mindmirror's /";
const LEAD_END: &str = " command";

/// How a prompt sent by a command reads in the history: `/canvas a bar chart`. `None` for any
/// other prompt.
pub fn shown(prompt: &str) -> Option<String> {
    let line = prompt.strip_prefix(LEAD)?.lines().next()?;
    let (name, rest) = line.split_once(LEAD_END)?;
    if !is_name(name) {
        return None;
    }
    let words = rest.strip_prefix(": ").unwrap_or_default().trim();
    Some(format!("/{name} {words}").trim_end().to_owned())
}

const CARD_RULE: &str = "Show it with `ui_show` and write no text around it, unless I asked for \
a sentence instead. Everything on it is real and about this: no sample data, no filler, no \
instructions on how to use it. Leave out what you don't know. Write its words in the language I \
write in.";

const EDIT_RULE: &str = "Make the change with `note_propose_edit`. Call `note_read` first, find \
the text there, copy `old_text` from it exactly and pass its version. What I sent you may lack \
the note's Markdown, which has to stay. Change only what this is about. When most lines change, \
propose them as one edit; when a few do, one edit for each place. After that write nothing: I \
see the change myself.";

const EDIT_ANSWER_RULE: &str = "Your answer isn't part of my note yet, so don't use \
`note_propose_edit`: write the whole new version as your answer, with nothing around it.";

const CHANGE_CARD_RULE: &str = "Change that card itself, with `ui_show` and its own surfaceId, \
and write no text around it.";

const TEXT_RULE: &str = "Answer in Markdown, in the language I write in unless I asked for \
another. It goes into my note as it is, so start with the content itself: no introduction, no \
heading over it, no closing offer.";

/// The prompt `cmd` sends, with `words` typed after it, about `about`.
pub fn message(cmd: &Command, words: &str, about: &About) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lead = format!("{LEAD}{}{LEAD_END}", cmd.name);
    if !words.is_empty() {
        lead.push_str(": ");
        lead.push_str(&words);
    }
    let mut parts = vec![lead];
    // How a prompt of the user's own names it, and the sentence that says it otherwise.
    let how = if words.is_empty() {
        ""
    } else {
        " What I typed after the command says how, or which part."
    };
    let (input, says) = match about {
        About::Words { note } => (
            words.clone(),
            if *note {
                "What I typed after the command says what it's about. My note may hold facts for \
                 it: read it with `note_read` if they'd help."
                    .to_owned()
            } else {
                "What I typed after the command says what it's about.".to_owned()
            },
        ),
        About::Note => (
            "this note (read it with `note_read`)".to_owned(),
            format!("It's about this note: read it with `note_read` first.{how}"),
        ),
        About::Mentions => (
            words.clone(),
            "It's about what I mentioned after the command.".to_owned(),
        ),
        About::Line => (
            "the line in my note I'm asking about".to_owned(),
            format!(
                "It's about the line in my note I'm asking from. `note_read` has the rest if you \
                 need it.{how}"
            ),
        ),
        About::LineText(l) => (
            format!("this line in my note: “{l}”"),
            format!("It's about this line in my note: “{l}”.{how}"),
        ),
        About::Selection => (
            "the text I selected".to_owned(),
            format!("It's about the text I selected in my note.{how}"),
        ),
        About::Selected(t) => (
            format!("the words I selected: “{t}”"),
            format!("It's about these words I selected in my note: “{t}”.{how}"),
        ),
        About::Answer => (
            "your answer above".to_owned(),
            format!("It's about your answer above.{how}"),
        ),
        About::Card => (
            "that card".to_owned(),
            format!("It's about the card I'm asking you to change.{how}"),
        ),
    };
    if cmd.prompt.contains(INPUT) && cmd.shape == Shape::Own {
        let input = if words.is_empty() { &input } else { &words };
        // With words of its own in place, what's around them still counts when there is any.
        if !words.is_empty() && !matches!(about, About::Words { .. } | About::Mentions) {
            parts.push(says);
        }
        parts.push(cmd.prompt.replace(INPUT, input));
    } else {
        parts.push(says);
        parts.push(cmd.prompt.clone());
    }
    match (cmd.shape, about) {
        (Shape::Own, _) => {}
        (_, About::Card) => parts.push(CHANGE_CARD_RULE.into()),
        (Shape::Card, _) => parts.push(CARD_RULE.into()),
        (Shape::Edit, About::Answer) => parts.push(EDIT_ANSWER_RULE.into()),
        (Shape::Edit, _) => parts.push(EDIT_RULE.into()),
        (Shape::Text, _) => parts.push(TEXT_RULE.into()),
    }
    parts.join("\n\n")
}

// ---------------------------------------------------------------------------------------------
// Running one
// ---------------------------------------------------------------------------------------------

impl State {
    /// Every command there is now.
    pub(crate) fn commands(&self) -> Vec<Command> {
        all(&self.prefs.settings().commands)
    }

    /// The command being typed in the open note, unless the user closed the menu on it.
    pub(crate) fn typed_command(&self) -> Option<(Typed, Vec<Command>)> {
        let doc = &self.notes.open().editor.doc;
        if !has_slash(doc) {
            return None;
        }
        let all = self.commands();
        let t = at_caret(doc, |n| all.iter().any(|c| c.name == n))?;
        self.command_menu.unless_closed(Some(t.query(doc)))?;
        let rows = rows(&t, &all);
        (!rows.is_empty()).then_some((t, rows))
    }

    /// The note has text of its own, so a command has a note to work on.
    fn note_has_text(&self) -> bool {
        let ed = &self.notes.open().editor;
        !Asks::question(ed, &(0..ed.doc.text.len())).is_empty()
    }

    /// `cmd` can't run without words here: it needs them to know how, or there's nothing else.
    pub(crate) fn needs_words(&self, cmd: &Command) -> bool {
        cmd.takes == Takes::Words || !self.note_has_text()
    }

    /// Where a command asked from the line holding byte `at` goes, `named` being the mentions
    /// among its words: a follow-up in that line's answer when it's from the agent that's asked,
    /// else a new ask of that agent. The default agent, unless the words or the line name one.
    fn command_target(&self, at: usize, named: &[Mention]) -> Target {
        let ed = &self.notes.open().editor;
        let on_line = Asks::mentions_on(ed, at);
        let agent = named
            .iter()
            .chain(&on_line)
            .find(|(k, _, _)| *k == Kind::Agent)
            .map_or_else(
                || self.asks.running_default().to_owned(),
                |(_, id, _)| id.clone(),
            );
        match self.asks.answer_on_line(ed, at) {
            Some(id)
                if self.asks.link_agent_of(&id).as_ref() == Some(&agent)
                    && self
                        .asks
                        .answers
                        .get(&id)
                        .is_some_and(|a| a.can_keep() || a.status.in_flight()) =>
            {
                Target::Answer(id)
            }
            _ => Target::Mention(at, agent),
        }
    }

    /// What there is for a command to work on at byte `at`, besides words and the whole note.
    /// `follow_up`: it goes to an answer's session, which gets the prompt alone.
    fn about_here(&self, at: usize, follow_up: bool) -> Option<About> {
        let ed = &self.notes.open().editor;
        if let Some(sel) = Asks::selected(ed) {
            let line = editor::line_range(&ed.doc.text, at);
            return Some(if !follow_up && Asks::context(ed, &line).is_some() {
                About::Selection
            } else {
                About::Selected(sel)
            });
        }
        let line = Asks::question(ed, &editor::line_range(&ed.doc.text, at));
        if line.is_empty() {
            return None;
        }
        Some(if follow_up {
            About::LineText(line)
        } else {
            About::Line
        })
    }

    /// Runs `cmd` with `words` on `target`: sends its prompt. `at` is the byte of the note it was
    /// asked from (`None` in a window about an answer or a card), `named` the mentions among its
    /// words. True when something was asked.
    pub(crate) fn run_command(
        &mut self,
        cmd: &Command,
        words: &str,
        named: &[Mention],
        target: &Target,
        at: Option<usize>,
    ) -> bool {
        let follow_up = matches!(target, Target::Answer(_));
        let mentions = named.iter().any(|(k, _, _)| *k != Kind::Agent);
        let about = match at.and_then(|at| self.about_here(at, follow_up)) {
            Some(a) => a,
            None if matches!(target, Target::Card(_)) => About::Card,
            None if mentions => About::Mentions,
            None if cmd.takes == Takes::Subject && !words.trim().is_empty() => About::Words {
                note: self.note_has_text(),
            },
            None if follow_up => About::Answer,
            None => About::Note,
        };
        let prompt = message(cmd, words, &about);
        // The built-in ones say what they make. The user's own follow the note's choice.
        let style = match cmd.shape {
            Shape::Own => self.answer_style(),
            _ => AnswerStyle::Auto,
        };
        let request = ask::Request {
            text: &prompt,
            mentions: named,
        };
        let asked = match target {
            Target::Answer(id) if mentions => {
                let found = crate::look_up(self, named);
                self.asks.style = style;
                self.asks.follow_up_mentioning(id, &prompt, named, &found)
            }
            Target::Answer(id) => self.follow_up_answer(id, &prompt, style),
            Target::Card(surface) => self.ask_card(surface, &prompt),
            Target::Line(at) => self.ask_at(*at, AskAt::request(request, None).styled(style)),
            Target::Mention(at, agent) => {
                self.ask_at(*at, AskAt::request(request, Some(agent)).styled(style))
            }
        };
        if asked && shows_change_first(&about) {
            let ed = &self.notes.open().editor;
            let id = match target {
                Target::Answer(id) => Some(id.clone()),
                Target::Line(at) | Target::Mention(at, _) => self.asks.answer_on_line(ed, *at),
                Target::Card(_) => None,
            };
            if let Some(id) = id {
                self.asks.show_edits_first(&id);
            }
        }
        asked
    }

    /// Runs `cmd`, typed in the note as `t`: takes it out of the note and asks, or opens a window
    /// first when it needs one.
    fn run_typed(&mut self, cmd: &Command, t: &Typed, tx: &mut Tx) {
        let ed = &self.notes.open().editor;
        let words = t
            .words
            .as_ref()
            .map(|r| Asks::question(ed, r))
            .unwrap_or_default();
        let named = t
            .words
            .as_ref()
            .map(|r| Asks::mentions(ed, r))
            .unwrap_or_default();
        self.command_menu = mention::Picker::default();
        // Where a window would hang from: the caret line, whether or not the menu was showing.
        if let Some(line) = crate::caret_at(self, self.notes.open().editor.doc.focus) {
            self.picker_caret.set(Some(line));
        }
        crate::hang_from(self, t.range.start);
        if cmd.name == CUSTOM {
            take_out(&mut self.notes.open_mut().editor, t);
            custom::open(self, &words, tx);
            return;
        }
        if let Some(style) = answer_style::of_command(cmd) {
            self.answer_in(style, t, tx);
            return;
        }
        if self.roster.agents.is_empty() {
            // Nobody to ask: the window says so, and what was typed stays.
            self.open_hung_window(Target::Line(t.range.start), tx);
            return;
        }
        let at = take_out(&mut self.notes.open_mut().editor, t);
        self.start_command(cmd, &words, &named, at, true, tx);
    }

    /// Asks with `cmd` from byte `at`, or opens the agent window for words when it can't run
    /// without. `typed`: it was just taken out of the note, and goes back if nothing is asked.
    fn start_command(
        &mut self,
        cmd: &Command,
        words: &str,
        named: &[Mention],
        at: usize,
        typed: bool,
        tx: &mut Tx,
    ) {
        let target = self.command_target(at, named);
        let answer = matches!(target, Target::Answer(_));
        let nothing = words.is_empty() && named.iter().all(|(k, _, _)| *k == Kind::Agent);
        let bare = nothing && !answer && self.about_here(at, false).is_none();
        let ask_first = match cmd.takes {
            Takes::Words => nothing,
            Takes::Subject => bare,
            Takes::Note => bare && !self.note_has_text(),
        };
        if ask_first {
            self.open_hung_window(target, tx);
            if let Some(w) = &mut self.agent_window {
                w.command = Some((cmd.clone(), at));
            }
            return;
        }
        if self.run_command(cmd, words, named, &target, Some(at)) {
            tx.focus("note", false);
        } else if typed {
            // That line's answer is still coming in, from another agent: nothing was asked, so
            // nothing typed is lost.
            self.notes.open_mut().editor.doc.undo();
        }
    }
}

/// The rows for what's typed: the one command once words follow it, else every match.
fn rows(t: &Typed, all: &[Command]) -> Vec<Command> {
    match t.words {
        Some(_) => all.iter().filter(|c| c.name == t.name).cloned().collect(),
        None => matches(&t.name, all),
    }
}

/// The fewest letters of a name that pick its command.
const PICKS: usize = 2;

/// The arrow keys are on a row of the menu for what's typed now.
fn moved(menu: &mention::Picker, q: &Query) -> bool {
    menu.moved && menu.for_query.as_ref() == Some(q)
}

/// `t` is what its line starts with (after a bullet, a task's box or an answer).
fn at_line_start(doc: &TextEdit, t: &Typed) -> bool {
    line_of(doc, t.range.start).0 == t.range.start
}

/// The highlighted row, which Tab picks, and Return too where [`return_runs`]: the one the arrow keys are on, else
/// the first when its own name is what's being typed. Nothing is highlighted for a lone `/`, one
/// letter, or a word that only finds commands by what they do, so Return after "under /opt" is a
/// new line.
fn highlighted(menu: &mention::Picker, q: &Query, t: &Typed, rows: &[Command]) -> Option<usize> {
    let first = rows.first()?;
    if moved(menu, q) {
        return Some(menu.selected.min(rows.len() - 1));
    }
    let named = t.words.is_some()
        || first.name == t.name
        || (t.name.chars().count() >= PICKS && first.name.starts_with(&t.name));
    named.then_some(0)
}

/// Return runs the highlighted command: at a line's start, or once the arrow keys picked it.
/// Inside a sentence `/plan` may be just what the user is writing, so there Return is a new line
/// and Tab runs the command.
fn return_runs(menu: &mention::Picker, q: &Query, t: &Typed, doc: &TextEdit) -> bool {
    at_line_start(doc, t) || moved(menu, q)
}

/// Keys for the open menu: Up and Down move, Return runs the [`highlighted`] command (see
/// [`return_runs`]), Tab completes its name, Esc closes the menu. With none highlighted, Return
/// and Tab are the note's.
pub fn keys(s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    use rune::Key;
    let doc = &s.notes.open().editor.doc;
    if !doc.focused {
        return false;
    }
    let all = if has_slash(doc) {
        s.commands()
    } else {
        Vec::new()
    };
    let typed = at_caret(doc, |n| all.iter().any(|c| c.name == n)).filter(|_| !all.is_empty());
    let query = typed.as_ref().map(|t| t.query(doc));
    let Some(q) = s.command_menu.follow(query) else {
        return false;
    };
    let Some(t) = typed else { return false };
    let rows = rows(&t, &all);
    if rows.is_empty() || ev.mods != rune::Mods::default() {
        return false;
    }
    let on = highlighted(&s.command_menu, &q, &t, &rows);
    let runs = return_runs(&s.command_menu, &q, &t, &s.notes.open().editor.doc);
    match (ev.key.clone(), on) {
        // Down from nothing highlighted is the first row; Up wraps to the last either way.
        (Key::Down, on) => step(s, on.map_or(0, |_| 1), rows.len(), tx),
        (Key::Up, _) => step(s, -1, rows.len(), tx),
        (Key::Enter, Some(i)) if runs => s.run_typed(&rows[i], &t, tx),
        (Key::Tab, Some(i)) => complete(s, &rows[i], &t, tx),
        (Key::Escape, _) => s.command_menu.close(&q),
        _ => return false,
    }
    true
}

fn step(s: &mut State, by: isize, rows: usize, tx: &mut Tx) {
    s.command_menu.step(by, rows);
    match s.command_menu.selected {
        // With its heading.
        0 => tx.scroll_to_instant(LIST, 0.0, 0.0),
        i => tx.scroll_into_view_in(LIST, format!("command-{i}")),
    }
}

/// Tab: the command's name and a space, ready for words, at a line's start. Elsewhere words
/// can't follow, so Tab runs it; `/custom` takes a name, not words.
fn complete(s: &mut State, cmd: &Command, t: &Typed, tx: &mut Tx) {
    let doc = &mut s.notes.open_mut().editor.doc;
    if t.words.is_some() {
        return;
    }
    if !at_line_start(doc, t) || cmd.name == CUSTOM {
        s.run_typed(cmd, t, tx);
        return;
    }
    let spaced = doc.text[t.range.end..].starts_with(' ');
    doc.break_history_group();
    doc.undo_group(|d| {
        d.set_selection(t.range.start, t.range.end);
        d.insert(&format!("/{}{}", cmd.name, if spaced { "" } else { " " }));
    });
    doc.break_history_group();
    doc.set_caret(t.range.start + cmd.name.len() + 2);
}

/// A click on row `i`.
fn pick(s: &mut State, i: usize, tx: &mut Tx) {
    if let Some((t, rows)) = s.typed_command()
        && let Some(cmd) = rows.get(i)
    {
        s.run_typed(cmd, &t, tx);
    }
}

/// ⌘Return on a line that starts with a command runs it. True when there was one.
pub fn run_line(s: &mut State, tx: &mut Tx) -> bool {
    let all = s.commands();
    let doc = &s.notes.open().editor.doc;
    if doc.anchor != doc.focus {
        return false;
    }
    let Some(t) = on_line(doc, doc.focus, |n| all.iter().any(|c| c.name == n)) else {
        return false;
    };
    let Some(cmd) = all.iter().find(|c| c.name == t.name) else {
        return false;
    };
    s.run_typed(cmd, &t, tx);
    true
}

/// The command a request typed in the agent window starts with, and its words.
pub fn in_request(s: &State, request: &str) -> Option<(Command, String)> {
    let rest = request.trim().strip_prefix('/')?;
    let (name, words) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let name = name.to_lowercase();
    let cmd = s.commands().into_iter().find(|c| c.name == name)?;
    (cmd.name != CUSTOM).then(|| (cmd, words.trim().to_owned()))
}

// ---------------------------------------------------------------------------------------------
// The text's own menu
// ---------------------------------------------------------------------------------------------

/// Before a command's name in the ids of the text menu's items.
const ITEM: &str = "mm-command:";

/// The Commands submenu of the text's own menu, a submenu for each group.
pub fn submenu(s: &State) -> PopupMenu {
    let all = s.commands();
    let mut out = PopupMenu::new();
    for g in Group::ALL {
        let of: Vec<&Command> = all.iter().filter(|c| c.group == g).collect();
        if of.is_empty() {
            continue;
        }
        if g == Group::More {
            out = out
                .separator()
                .item(PopupItem::new(format!("{ITEM}{CUSTOM}"), "New Command…"));
            continue;
        }
        let mut m = PopupMenu::new();
        for c in of {
            // A menu row is one short line.
            let mut title: String = c.title.chars().take(48).collect();
            if title.len() < c.title.len() {
                title.push('…');
            }
            m = m.item(PopupItem::new(
                format!("{ITEM}{}", c.name),
                format!("/{}   {title}", c.name),
            ));
        }
        out = out.submenu(g.title(), m);
    }
    out
}

/// A pick in the text's own menu, for the line right-clicked and the selection there. False when
/// it isn't one of the commands.
pub fn pick_menu(
    s: &mut State,
    id: &str,
    at: usize,
    point: rune::PointerPress,
    tx: &mut Tx,
) -> bool {
    let Some(name) = id.strip_prefix(ITEM) else {
        return false;
    };
    if name == CUSTOM {
        custom::open(s, "", tx);
        return true;
    }
    let Some(cmd) = s.commands().into_iter().find(|c| c.name == name) else {
        return true;
    };
    let doc = &s.notes.open().editor.doc;
    let (a, b) = (doc.anchor.min(doc.focus), doc.anchor.max(doc.focus));
    // The answer goes under the selection's last line.
    let at = if a == b {
        at
    } else {
        a + doc.text[a..b].trim_end().len()
    };
    s.picker_caret.set(Some([point.x, point.y, 0.0, 0.0]));
    if let Some(style) = answer_style::of_command(&cmd) {
        s.set_answer_style(style);
        s.ask_line(at, tx);
    } else if s.roster.agents.is_empty() {
        s.open_hung_window(Target::Line(at), tx);
    } else {
        s.start_command(&cmd, "", &[], at, false, tx);
    }
    true
}

// ---------------------------------------------------------------------------------------------
// The menu
// ---------------------------------------------------------------------------------------------

/// The menu's width.
const MENU_W: f32 = 360.0;
/// The most of the list shown at once; the rest scrolls.
const LIST_H: f32 = 296.0;
/// The menu's list, for scrolling the highlighted row into view.
const LIST: &str = "command-list";
/// The names' column, so the descriptions line up.
const NAME_W: f32 = 98.0;
const NAME: TextStyle = TextStyle::new(13.0, 500.0).lh(17.0);
const DETAIL: TextStyle = TextStyle::new(12.0, 400.0).lh(17.0);
const SMALL: TextStyle = TextStyle::new(11.0, 400.0).lh(14.0);
const GROUP: TextStyle = TextStyle::new(11.0, 600.0).lh(14.0);

/// The menu for what's typed at the caret, hanging from it, or `None` when nothing is.
pub fn view(s: &State, caret: [f32; 4], look: &Look) -> Option<El> {
    if !s.notes.open().editor.doc.focused {
        return None;
    }
    let (t, rows) = s.typed_command()?;
    let query = t.query(&s.notes.open().editor.doc);
    let selected = highlighted(&s.command_menu, &query, &t, &rows);
    let dark = look.dark;
    let theme = rune::tok::theme(dark);
    let tint = block::accent(dark);
    let mut list = col()
        .key(LIST)
        .role("listbox")
        .label("Commands")
        .w_full()
        .gap(1.0);
    // Headings while browsing; a search goes by how well each one matches.
    let mut last = (!t.name.is_empty()).then_some(rows[0].group);
    for (i, c) in rows.iter().enumerate() {
        if t.name.is_empty() && last != Some(c.group) {
            last = Some(c.group);
            list = list.child(
                text(c.group.title())
                    .key(format!("group-{}", c.group.title().to_lowercase()))
                    .font(GROUP)
                    .color(look.secondary)
                    .px(8.0)
                    .pt(if i == 0 { 4.0 } else { 8.0 })
                    .pb(2.0)
                    .a11y_hidden(),
            );
        }
        let on = Some(i) == selected;
        let name = format!("/{}", c.name);
        let mut line = row()
            .key(format!("command-{i}"))
            .role("option")
            .label(format!("{name}, {}", c.title))
            .a11y_selected(on)
            .w_full()
            .px(8.0)
            .py(4.0)
            .gap(8.0)
            .items_center()
            .radius(6.0)
            .on_press(move |s: &mut State, tx: &mut Tx| pick(s, i, tx))
            .child(
                text(name)
                    .key("name")
                    .font(NAME)
                    .color(look.text)
                    .min_w(NAME_W)
                    .a11y_hidden(),
            )
            .child(
                text(c.title.as_str())
                    .key("title")
                    .font(DETAIL)
                    .color(look.secondary)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate()
                    .a11y_hidden(),
            );
        line = if on {
            line.fill(tint.alpha(if dark { 0.22 } else { 0.12 }))
        } else {
            line.hover(look.secondary.alpha(0.08))
        };
        list = list.child(line);
    }
    let doc = &s.notes.open().editor.doc;
    let at_start = at_line_start(doc, &t);
    let runs = return_runs(&s.command_menu, &query, &t, doc);
    let foot = match (selected.map(|i| &rows[i]), &t.words) {
        (None, _) if t.name.is_empty() => "Type a command's name, or press ↓ to pick".to_owned(),
        (None, _) => "Press ↓ to pick one".to_owned(),
        (Some(cmd), _) if cmd.name == CUSTOM && runs => "Return opens it".to_owned(),
        (Some(cmd), Some(w)) if doc.text[w.clone()].trim().is_empty() => {
            format!("{} Return runs it as it is", cmd.hint)
        }
        (_, Some(_)) => "Return sends the line as a command, Esc keeps it as text".to_owned(),
        (_, None) if at_start => "Return runs it, Tab adds your own words".to_owned(),
        (_, None) if runs => "Return runs it on this line".to_owned(),
        (_, None) => "Tab runs it on this line".to_owned(),
    };
    Some(
        col()
            .key("commands")
            .w(MENU_W)
            .padding(4.0)
            .radius(10.0)
            .fill(theme.card)
            .border(1.0, look.secondary.alpha(if dark { 0.35 } else { 0.22 }))
            .child(list.scroll(ScrollSpec::default()).max_h(LIST_H).min_h(0.0))
            .child(
                text(foot)
                    .key("commands-foot")
                    .font(SMALL)
                    .color(look.secondary)
                    .px(8.0)
                    .pt(6.0)
                    .pb(4.0)
                    .truncate(),
            )
            .anchored_rect_fit(caret, Side::Bottom, Align::Start, 4.0),
    )
}

#[cfg(test)]
mod tests;
