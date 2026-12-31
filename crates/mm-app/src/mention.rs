//! @mentions in a note: type `@` to pick an agent, another note or a file in the notes folder.
//!
//! A pick becomes an atomic pill in the line, labelled `@Name`:
//! - `at:agent:<agent id>`: ⌘Return on that line asks that agent instead of the default one.
//! - `at:note:<note id>`: the note's text goes with the ask as context. The id is mm-store's
//!   stable id, so the mention survives renames (scenes and tests without a notes folder use the
//!   window's own `note-<n>` key).
//! - `at:file:<target>`: the file goes with the ask as a link the agent can read. `<target>` is a
//!   link target relative to the notes folder, as attachments write them.
//!
//! In Markdown a mention is a link with a `mindmirror:` address, so it reads as `@Name` in any
//! other Markdown app and comes back as the same pill:
//! `[@Trip plan](mindmirror:note/3f2a…)`, `[@Gemini CLI](mindmirror:agent/gemini)`,
//! `[@map.pdf](mindmirror:file/Trip%20plan.assets/map.pdf)`.
//!
//! The picker is derived from the note: it shows while the caret sits right after `@query` that
//! starts a word, outside code. Up and Down move, Return or Tab picks the highlighted row (a bare
//! `@` included), Esc closes it for that `@`. Picking an agent leaves no pill: the `@query` goes and
//! the agent window opens at the caret, for that agent (see [`crate::agent_window`]). Agent pills
//! from Markdown still choose the agent for ⌘Return. Which agents it lists comes from a
//! [`Roster`], which the agents in settings fill in (see [`crate::settings`]).

use std::ops::Range;
use std::path::{Path, PathBuf};

use rune::{Block, Mark, TextEdit};

use crate::editor::Editor;
use crate::editor::media;
use crate::faces::Face;
use crate::logos;

/// Prefix of every mention pill's id.
pub const PREFIX: &str = "at:";
/// The scheme of a mention's Markdown link.
pub const SCHEME: &str = "mindmirror:";
/// Longest `@query` the picker follows; past it, `@` is just text.
const MAX_QUERY: usize = 40;
/// Rows the picker shows at most.
pub const MAX_ROWS: usize = 8;
/// The most bytes of a mentioned note sent with an ask.
pub const MAX_NOTE_BYTES: usize = 64 * 1024;
/// The most bytes of mentioned notes one ask sends; notes past it are left out and say so.
pub const MAX_NOTES_BYTES: usize = 256 * 1024;

/// What a mention points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Agent,
    Note,
    File,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Agent => "agent",
            Kind::Note => "note",
            Kind::File => "file",
        }
    }

    fn from_word(w: &str) -> Option<Kind> {
        match w {
            "agent" => Some(Kind::Agent),
            "note" => Some(Kind::Note),
            "file" => Some(Kind::File),
            _ => None,
        }
    }
}

/// A mention pill's id.
pub fn pill_id(kind: Kind, target: &str) -> String {
    format!("{PREFIX}{}:{target}", kind.word())
}

/// `Some((kind, target))` when `id` is a mention pill's id with a target that is safe to use.
pub fn parse_id(id: &str) -> Option<(Kind, &str)> {
    let rest = id.strip_prefix(PREFIX)?;
    let (word, target) = rest.split_once(':')?;
    let kind = Kind::from_word(word)?;
    valid_target(kind, target).then_some((kind, target))
}

/// Agent and note ids are short words of letters, digits, `-` and `_` (as mm-settings and
/// mm-store make them). A file target is a local link target with no `..` in it and no part
/// that starts with `.`: hidden files and folders (`.mindmirror` with its history and trash,
/// `.git`) are never offered and never sent, however a note's Markdown names them.
fn valid_target(kind: Kind, target: &str) -> bool {
    match kind {
        Kind::Agent | Kind::Note => {
            !target.is_empty()
                && target.len() <= 64
                && target
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }
        Kind::File => {
            media::is_local(target)
                && media::decode_target(target).is_some_and(|p| {
                    !p.is_empty()
                        && !p.contains('\0')
                        && !p.contains('\\')
                        && Path::new(&p).components().all(|c| match c {
                            std::path::Component::Normal(part) => {
                                !part.to_string_lossy().starts_with('.')
                            }
                            _ => false,
                        })
                })
        }
    }
}

/// The pill's label for `name`: `@name`, on one line.
pub fn label(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("@{}", name.trim())
}

/// The Markdown of a mention pill (`None` when `id` isn't one).
pub fn to_markdown(id: &str, label: &str) -> Option<String> {
    let (kind, target) = parse_id(id)?;
    let label = if label.starts_with('@') {
        label.to_owned()
    } else {
        format!("@{label}")
    };
    Some(format!(
        "[{}]({})",
        media::escape_label(&label),
        media::format_dest(&format!("{SCHEME}{}/{target}", kind.word()))
    ))
}

/// Whether a link destination would read back as a mention (so plain text that looks like one
/// gets escaped).
pub fn is_dest(dest: &str) -> bool {
    dest.strip_prefix(SCHEME)
        .and_then(|r| r.split_once('/'))
        .is_some_and(|(w, t)| Kind::from_word(w).is_some_and(|k| valid_target(k, t)))
}

/// The pill (id and label) for a link read from Markdown, when it is a mention.
pub fn from_link(link: &media::Link) -> Option<(String, String)> {
    if link.image {
        return None;
    }
    let (word, target) = link.dest.strip_prefix(SCHEME)?.split_once('/')?;
    let kind = Kind::from_word(word)?;
    if !valid_target(kind, target) {
        return None;
    }
    let text = link.label.trim();
    let name = text.strip_prefix('@').unwrap_or(text).trim();
    let name = if name.is_empty() {
        match kind {
            Kind::File => media::file_name(target),
            _ => target.to_owned(),
        }
    } else {
        name.to_owned()
    };
    Some((pill_id(kind, target), label(&name)))
}

// ---------------------------------------------------------------------------------------------
// What can be mentioned
// ---------------------------------------------------------------------------------------------

/// One agent the picker offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterAgent {
    /// The agent's id in settings (`claude-code`, `gemini`).
    pub id: String,
    pub name: String,
    /// Its logo and its emoji: see [`Face`].
    pub logo: Option<&'static str>,
    pub emoji: Option<String>,
}

impl RosterAgent {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> RosterAgent {
        let (id, name) = (id.into(), name.into());
        RosterAgent {
            logo: logos::ready_made(&id).or_else(|| logos::named(&name)),
            id,
            name,
            emoji: None,
        }
    }

    pub(crate) fn emoji(self, emoji: impl Into<String>) -> RosterAgent {
        RosterAgent {
            emoji: Some(emoji.into()),
            ..self
        }
    }

    pub(crate) fn face(&self) -> Face {
        Face {
            logo: self.logo,
            emoji: self.emoji.clone(),
            name: self.name.clone(),
        }
    }
}

/// The agents ⌘Return can ask and which one asks by default. Settings build it from the agents
/// in the settings file; the default one holds Claude Code alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roster {
    pub agents: Vec<RosterAgent>,
    /// The id of the agent an ask goes to when its line mentions none.
    pub default: String,
}

/// Claude Code's id, as mm-settings names it.
pub const CLAUDE_CODE_ID: &str = "claude-code";

impl Roster {
    /// How agent `id` shows: with no picture and no name when it isn't one of these.
    pub(crate) fn face(&self, id: &str) -> Face {
        let agent = self.agents.iter().find(|a| a.id == id);
        agent.map(RosterAgent::face).unwrap_or_default()
    }
}

impl Default for Roster {
    fn default() -> Self {
        Roster {
            agents: vec![RosterAgent::new(CLAUDE_CODE_ID, crate::ask::DEFAULT_AGENT)],
            default: CLAUDE_CODE_ID.into(),
        }
    }
}

/// A row the picker can offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub kind: Kind,
    pub target: String,
    /// What the pill says after `@`.
    pub name: String,
    /// A quiet second line: "Default agent", a note's preview, a file's folder.
    pub detail: String,
}

impl Choice {
    pub fn id(&self) -> String {
        pill_id(self.kind, &self.target)
    }
}

/// How well `name` matches `query` (lower is better), or `None` when it doesn't.
fn rank(name: &str, query: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(3);
    }
    let n = name.to_lowercase();
    let q = query.to_lowercase();
    if n.starts_with(&q) {
        Some(0)
    } else if n
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(&q))
    {
        Some(1)
    } else if n.contains(&q) {
        Some(2)
    } else {
        None
    }
}

/// The rows for `query`: agents, then notes, then files, each group best match first and
/// otherwise in the order given. At most [`MAX_ROWS`].
pub fn matches(query: &str, choices: &[Choice]) -> Vec<Choice> {
    let mut hits: Vec<(Kind, u8, usize, &Choice)> = choices
        .iter()
        .enumerate()
        .filter_map(|(i, c)| rank(&c.name, query).map(|r| (c.kind, r, i, c)))
        .collect();
    hits.sort_by_key(|&(k, r, i, _)| (k, r, i));
    // Keep each group to a fair share when the list is long, so a folder full of notes never
    // hides the agents or the files.
    // First a fair share of each group, then whatever room is left, still in group order.
    let share = MAX_ROWS / 3;
    let mut taken = vec![false; hits.len()];
    for kind in [Kind::Agent, Kind::Note, Kind::File] {
        for (i, _) in hits
            .iter()
            .enumerate()
            .filter(|(_, h)| h.0 == kind)
            .take(share)
        {
            taken[i] = true;
        }
    }
    let mut room = MAX_ROWS.saturating_sub(taken.iter().filter(|t| **t).count());
    for t in taken.iter_mut().filter(|t| !**t) {
        if room == 0 {
            break;
        }
        *t = true;
        room -= 1;
    }
    hits.iter()
        .zip(taken)
        .filter(|(_, t)| *t)
        .map(|(h, _)| h.3.clone())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The @query at the caret
// ---------------------------------------------------------------------------------------------

/// The `@query` the caret is at the end of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// The `@` and what follows it, up to the caret.
    pub range: Range<usize>,
    /// What follows the `@`.
    pub text: String,
}

/// The `@query` right before the caret, if the picker should follow one: a focused field, a
/// single caret, `@` at the start of a word, no space, `@` or pill after it, not in a code block
/// or inline code.
pub fn query_at(doc: &TextEdit) -> Option<Query> {
    if !doc.focused {
        return None;
    }
    query_before_caret(doc)
}

/// [`query_at`] whether or not the field has focus: a click on the picker takes focus from the
/// note before the click lands.
pub fn query_before_caret(doc: &TextEdit) -> Option<Query> {
    if doc.anchor != doc.focus {
        return None;
    }
    let text = &doc.text;
    let caret = doc.focus.min(text.len());
    if !text.is_char_boundary(caret) {
        return None;
    }
    let line_start = crate::editor::line_range(text, caret).start;
    let before = &text[line_start..caret];
    let at = line_start + before.rfind('@')?;
    let query = &text[at + 1..caret];
    if query.chars().count() > MAX_QUERY || query.chars().any(char::is_whitespace) {
        return None;
    }
    if let Some(prev) = text[..at].chars().next_back()
        && !(prev.is_whitespace() || matches!(prev, '(' | '[' | '"' | '“' | '\''))
    {
        return None; // an email address, a handle in a word
    }
    if in_code_or_pill(doc, at..caret) {
        return None;
    }
    Some(Query {
        range: at..caret,
        text: query.to_owned(),
    })
}

/// Whether typed text `r` starts in a code block, or touches inline code or a pill: what's typed
/// there is never a mention or a command.
pub fn in_code_or_pill(doc: &TextEdit, r: Range<usize>) -> bool {
    doc.paragraphs()
        .iter()
        .any(|p| p.block == Block::Code && p.range.start <= r.start && r.start <= p.range.end)
        || doc.marks().iter().any(|m| {
            (m.mark == Mark::Code || m.mark.pill_id().is_some())
                && m.start < r.end
                && r.start < m.end
        })
}

/// Takes the `@query` out again, as one undoable edit, the caret where the `@` was: picking an
/// agent opens the agent window instead of leaving a pill (see [`crate::agent_window`]).
pub fn remove_query(ed: &mut Editor, q: &Query) -> bool {
    let doc = &mut ed.doc;
    if q.range.end > doc.text.len() || doc.text.get(q.range.clone()).is_none() {
        return false;
    }
    doc.break_history_group();
    doc.undo_group(|d| {
        d.set_selection(q.range.start, q.range.end);
        d.insert("");
    });
    doc.break_history_group();
    doc.set_caret(q.range.start);
    true
}

/// Puts `choice` in place of the `@query`, as one undoable edit, with a space after it unless
/// one is there already. The caret ends after the space.
pub fn insert(ed: &mut Editor, q: &Query, choice: &Choice) -> bool {
    let doc = &mut ed.doc;
    if q.range.end > doc.text.len() || doc.text.get(q.range.clone()).is_none() {
        return false;
    }
    let label = label(&choice.name);
    let id = choice.id();
    let space = !doc.text[q.range.end..].starts_with([' ', '\u{a0}']);
    doc.break_history_group();
    doc.undo_group(|d| {
        d.replace_with_pill(q.range.clone(), id, &label);
        if space {
            d.insert(" ");
        }
    });
    doc.break_history_group();
    let end = q.range.start + label.len();
    doc.set_caret((end + 1).min(doc.text.len()));
    true
}

// ---------------------------------------------------------------------------------------------
// Picker state
// ---------------------------------------------------------------------------------------------

/// The picker's own state: which row is selected, and an `@` the user closed it on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picker {
    pub selected: usize,
    /// Where the `@` was when Esc closed the picker. It stays closed until the caret leaves it.
    pub closed_at: Option<usize>,
    /// The query the selection was made for, so a new query starts at the top again.
    pub for_query: Option<Query>,
    /// The user moved the selection with the arrow keys, for that query.
    pub moved: bool,
}

impl Picker {
    /// The query to show the picker for, unless the user closed it there.
    pub fn open_query(&mut self, doc: &TextEdit) -> Option<Query> {
        self.follow(query_at(doc))
    }

    /// Follows `q`, the query at the caret now: a new one starts at the top row, and one the
    /// user closed stays closed. The query to show the picker for. The slash commands' menu
    /// ([`crate::commands`]) keeps its place with this too.
    pub fn follow(&mut self, q: Option<Query>) -> Option<Query> {
        match &q {
            None => {
                self.closed_at = None;
                self.for_query = None;
                self.selected = 0;
                self.moved = false;
            }
            Some(q) => {
                if self.closed_at.is_some_and(|at| at != q.range.start) {
                    self.closed_at = None;
                }
                if self.for_query.as_ref() != Some(q) {
                    self.for_query = Some(q.clone());
                    self.selected = 0;
                    self.moved = false;
                }
            }
        }
        q.filter(|q| self.closed_at != Some(q.range.start))
    }

    /// The query the picker shows for, without changing anything (for the view).
    pub fn shown_query(&self, doc: &TextEdit) -> Option<Query> {
        self.unless_closed(query_at(doc))
    }

    /// The query a click on a row picks for: as [`Picker::shown_query`], focus or not.
    pub fn clicked_query(&self, doc: &TextEdit) -> Option<Query> {
        self.unless_closed(query_before_caret(doc))
    }

    /// `q`, unless the user closed the picker on it.
    pub fn unless_closed(&self, q: Option<Query>) -> Option<Query> {
        q.filter(|q| self.closed_at != Some(q.range.start))
    }

    /// Up or Down by `by`, wrapping, over `rows` rows.
    pub fn step(&mut self, by: isize, rows: usize) {
        if rows == 0 {
            self.selected = 0;
            return;
        }
        let n = rows as isize;
        self.selected = ((self.selected as isize + by).rem_euclid(n)) as usize;
        self.moved = true;
    }

    pub fn close(&mut self, q: &Query) {
        self.closed_at = Some(q.range.start);
    }
}

// ---------------------------------------------------------------------------------------------
// Files in the notes folder
// ---------------------------------------------------------------------------------------------

/// How deep [`folder_files`] looks, and how many files it lists at most.
const FILE_DEPTH: usize = 3;
const MAX_FILES: usize = 500;

/// Files in the notes folder the picker can offer: everything but notes (`.md`), hidden files
/// and folders (`.mindmirror`, `.git`), and symlinks, a few folders deep. Targets are link
/// targets relative to `root`, as attachments write them.
pub fn folder_files(root: &Path) -> Vec<Choice> {
    let mut out = Vec::new();
    walk(root, root, 0, &mut out);
    out.sort_by_key(|c| c.name.to_lowercase());
    out
}

fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Choice>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= MAX_FILES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        // Symlinks could lead out of the folder; they aren't offered.
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        if ft.is_dir() {
            if depth + 1 < FILE_DEPTH {
                walk(root, &path, depth + 1, out);
            }
        } else if ft.is_file() && !name.to_lowercase().ends_with(".md") {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let target = encode_target(rel);
            let folder = rel
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push(Choice {
                kind: Kind::File,
                target,
                name,
                detail: if folder.is_empty() {
                    "File".into()
                } else {
                    format!("File in {folder}")
                },
            });
        }
    }
}

/// A relative path as a link target: `/` between parts, everything outside letters, digits and
/// `-._~` percent-encoded.
pub fn encode_target(rel: &Path) -> String {
    let mut out = String::new();
    for (i, part) in rel.components().enumerate() {
        if i > 0 {
            out.push('/');
        }
        for b in part.as_os_str().to_string_lossy().bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// The file a file mention points at, if it is still a file inside `root` (symlinks followed and
/// checked, every time).
pub fn resolve_file(root: &Path, target: &str) -> Option<PathBuf> {
    if !valid_target(Kind::File, target) {
        return None;
    }
    let rel = media::decode_target(target)?;
    let root = root.canonicalize().ok()?;
    let path = root.join(rel).canonicalize().ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// A `file://` address for an absolute path, percent-encoded.
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The picker
// ---------------------------------------------------------------------------------------------

/// The picker's width.
pub const PICKER_W: f32 = 280.0;
const ROW_NAME: rune::TextStyle = rune::TextStyle::new(13.0, 500.0).lh(17.0);
const ROW_DETAIL: rune::TextStyle = rune::TextStyle::new(11.0, 400.0).lh(14.0);
const GROUP: rune::TextStyle = rune::TextStyle::new(11.0, 600.0).lh(14.0);

fn group_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Agent => "Agents",
        Kind::Note => "Notes",
        Kind::File => "Files",
    }
}

/// The picker: a small list under the caret, a heading per kind, the selected row tinted.
/// Pressing a row calls `pick` with its index. Place it with [`rune::El::anchored_rect_fit`].
pub fn picker<S: 'static>(
    rows: &[Choice],
    roster: &Roster,
    selected: usize,
    look: &crate::editor::Look,
    pick: fn(&mut S, usize, &mut rune::Tx),
) -> rune::El {
    use rune::{col, text};
    let dark = look.dark;
    let theme = rune::tok::theme(dark);
    let tint = crate::ask::block::accent(dark);
    let mut list = col()
        .key("mentions")
        .role("listbox")
        .label("Mention")
        .w(PICKER_W)
        .padding(4.0)
        .gap(1.0)
        .radius(10.0)
        .fill(theme.card)
        .border(1.0, look.secondary.alpha(if dark { 0.35 } else { 0.22 }));
    let mut last = None;
    for (i, c) in rows.iter().enumerate() {
        if last != Some(c.kind) {
            last = Some(c.kind);
            list = list.child(
                text(group_name(c.kind))
                    .key(format!("group-{}", c.kind.word()))
                    .font(GROUP)
                    .color(look.secondary)
                    .px(8.0)
                    .pt(if i == 0 { 4.0 } else { 8.0 })
                    .pb(2.0)
                    .a11y_hidden(),
            );
        }
        let on = i == selected;
        let mut words = col().grow(1.0).min_w(0.0).gap(1.0).child(
            text(label(&c.name))
                .key("name")
                .font(ROW_NAME)
                .color(look.text)
                .truncate()
                .a11y_hidden(),
        );
        if !c.detail.is_empty() {
            words = words.child(
                text(c.detail.as_str())
                    .key("detail")
                    .font(ROW_DETAIL)
                    .color(look.secondary)
                    .truncate()
                    .a11y_hidden(),
            );
        }
        let mut row = rune::row()
            .key(format!("mention-{i}"))
            .role("option")
            .label(format!("{} {}", label(&c.name), c.detail))
            .a11y_selected(on)
            .w_full()
            .px(8.0)
            .py(5.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .on_press(move |s: &mut S, tx: &mut rune::Tx| pick(s, i, tx));
        if c.kind == Kind::Agent {
            row = row.child(roster.face(&c.target).picture(18.0, dark));
        }
        row = row.child(words);
        if on {
            row = row.fill(tint.alpha(if dark { 0.22 } else { 0.12 }));
        }
        list = list.child(row);
    }
    list
}

/// How a mention pill looks in the note: the agent accent for agents, the text colour on a faint
/// tint for notes and files.
pub fn pill_style(id: &str, look_dark: bool) -> Option<rune::PillStyle> {
    let (kind, _) = parse_id(id)?;
    let accent = crate::ask::block::accent(look_dark);
    Some(match kind {
        Kind::Agent => rune::PillStyle::new()
            .fg(accent)
            .bg(accent.alpha(if look_dark { 0.18 } else { 0.10 })),
        Kind::Note | Kind::File => rune::PillStyle::new()
            .fg(accent)
            .bg(rune::Color::TRANSPARENT)
            .ring(accent.alpha(0.35), 1.0),
    })
}

#[cfg(test)]
#[path = "mention_tests.rs"]
mod tests;
