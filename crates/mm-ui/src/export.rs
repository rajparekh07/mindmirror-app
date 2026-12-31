//! A kept card as readable Markdown, for sharing and exporting a note.
//!
//! A note keeps an agent's card as its A2UI JSON in a fenced ```` ```a2ui ```` block. Shared as
//! is, that's a wall of JSON, so an export swaps each block for what the card shows: its text,
//! its checkboxes as tasks, its tables as Markdown tables, its images as image links, and the
//! values typed or picked in its inputs. Buttons, icons and spinners are left out: they do
//! nothing outside the app. A drawing (a `Canvas`) becomes a line naming it.
//!
//! The core catalog's components are read by type. Kit components (MUI and shadcn-style, see
//! [`crate::kit`]) are read by their text properties (`title`, `label`, `text`, ...), so a new
//! kit component exports something sensible without changes here.

use serde_json::Value;

use crate::component::{Component, Kind};
use crate::eval::{Scope, as_text, lookup, plain_number};
use crate::{
    AgentId, BoardColumns, ChildList, DataPath, ImageSource, Limits, NoteSurfaces, Surface,
    TableRows, parse_text,
};

/// How deep the export follows a card's tree (the same as the drawing limit).
const MAX_DEPTH: usize = 12;
/// Most items read from one list template.
const MAX_ITEMS: usize = 200;
/// Most lines one card exports.
const MAX_LINES: usize = 2000;

/// Properties of a kit component that hold text a reader would want, in the order exported.
const TEXT_KEYS: [&str; 9] = [
    "title",
    "label",
    "text",
    "heading",
    "message",
    "description",
    "content",
    "caption",
    "value",
];

/// The Markdown lines for a kept card whose fenced block holds `body`, one line per thing the
/// card shows. `None` when the block isn't a card mindmirror can read (the app shows those as
/// an error, and an export says so in their place).
pub fn card_markdown(body: &str) -> Option<String> {
    markdown(body, false)
}

/// [`card_markdown`] for printing: a table whose columns were given widths has a line of them
/// above it ([`table_widths`]), which Markdown has no place for.
pub fn card_markdown_with_widths(body: &str) -> Option<String> {
    markdown(body, true)
}

/// Starts the line that carries a table's column widths: a private character no one types.
const WIDTHS: &str = "\u{f1a7e}widths ";

/// The column widths `line` carries for the table under it, in percent, `None` for a column
/// without one; or `None` when it isn't such a line ([`card_markdown_with_widths`]).
pub fn table_widths(line: &str) -> Option<Vec<Option<f64>>> {
    let widths = line.strip_prefix(WIDTHS)?.split(' ');
    Some(widths.map(|w| w.parse().ok()).collect())
}

fn markdown(body: &str, widths: bool) -> Option<String> {
    let payload = parse_text(body, &Limits::V1).ok()?;
    let mut surfaces = NoteSurfaces::new(Limits::V1);
    surfaces.apply(&AgentId::new("export"), &payload).ok()?;
    let mut out = Vec::new();
    for s in surfaces.surfaces() {
        let w = Walk { surface: s, widths };
        let scope = Scope::root(&s.data_model);
        w.node("root", &scope, 0, &mut out);
    }
    out.truncate(MAX_LINES);
    // Trim blank lines at the ends and runs of them inside.
    let mut lines: Vec<String> = Vec::new();
    for l in out {
        if l.trim().is_empty() && lines.last().is_none_or(|p| p.trim().is_empty()) {
            continue;
        }
        lines.push(l);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    Some(lines.join("\n"))
}

struct Walk<'a> {
    surface: &'a Surface,
    /// Put a table's column widths above it.
    widths: bool,
}

impl Walk<'_> {
    fn node(&self, id: &str, scope: &Scope, depth: usize, out: &mut Vec<String>) {
        if depth > MAX_DEPTH || out.len() >= MAX_LINES {
            return;
        }
        let Some(c) = self.surface.component(id) else {
            return;
        };
        if hidden(c, scope) {
            return;
        }
        match &c.kind {
            Kind::Text(t) => push_text(out, scope.string(&t.text)),
            Kind::Row(f) => {
                // A row of short things reads best on one line.
                let mut parts = Vec::new();
                self.children(&f.children, scope, depth, &mut parts);
                if !parts.is_empty() && parts.len() <= 8 && parts.iter().all(|p| is_inline(p)) {
                    out.push(parts.join(" · "));
                } else {
                    out.extend(parts);
                }
            }
            Kind::Column(f) => self.children(&f.children, scope, depth, out),
            Kind::List(l) => {
                let mut items = Vec::new();
                self.children(&l.children, scope, depth, &mut items);
                for i in items {
                    if i.trim().is_empty() {
                        continue;
                    }
                    if starts_list(&i)
                        || i.starts_with('|')
                        || i.starts_with(WIDTHS)
                        || i.starts_with('!')
                    {
                        out.push(i);
                    } else {
                        out.push(format!("- {i}"));
                    }
                }
            }
            Kind::Card { child } => {
                out.push(String::new());
                self.node(child, scope, depth + 1, out);
                out.push(String::new());
            }
            Kind::Divider { .. } => {
                out.push(String::new());
                out.push("* * *".into());
                out.push(String::new());
            }
            // Buttons and icons do nothing outside the app.
            Kind::Button(_) | Kind::Icon(_) => {}
            Kind::CheckBox(b) => {
                let done = scope.boolean(&b.value).unwrap_or(false);
                let label = scope.string(&b.label).unwrap_or_default();
                out.push(format!(
                    "- [{}] {}",
                    if done { "x" } else { " " },
                    escape_inline(&one_line(&label))
                ));
            }
            Kind::ChoicePicker(p) => {
                if let Some(l) = p.label.as_ref().and_then(|l| scope.string(l)) {
                    push_text(out, Some(l));
                }
                let picked = scope.strings(&p.value).unwrap_or_default();
                for o in &p.options {
                    let label = scope.string(&o.label).unwrap_or_else(|| o.value.clone());
                    let on = picked.contains(&o.value);
                    out.push(format!(
                        "- [{}] {}",
                        if on { "x" } else { " " },
                        escape_inline(&one_line(&label))
                    ));
                }
            }
            Kind::TextField(f) => {
                let label = scope.string(&f.label).unwrap_or_default();
                // Cards can't hold masked fields (the catalog refuses "obscured"), so a field's
                // value is what the user typed in the open.
                let value = scope.string(&f.value).unwrap_or_default();
                push_field(out, &label, &value);
            }
            Kind::Slider(s) => {
                let label = s.label.as_ref().and_then(|l| scope.string(l));
                let value = scope.number(&s.value).map(plain_number).unwrap_or_default();
                push_field(out, label.as_deref().unwrap_or(""), &value);
            }
            Kind::DateTimeInput(d) => {
                let label = d.label.as_ref().and_then(|l| scope.string(l));
                let value = scope.string(&d.value).unwrap_or_default();
                push_field(out, label.as_deref().unwrap_or(""), &value);
            }
            Kind::Image(i) => {
                let path = match &i.source {
                    ImageSource::Local(p) => Some(p.clone()),
                    ImageSource::Path(p) => scope.get(p).and_then(as_text),
                    ImageSource::Call(f) => scope.call(f).as_ref().and_then(as_text),
                };
                let alt = c
                    .accessibility
                    .as_ref()
                    .and_then(|a| a.label.as_ref())
                    .and_then(|l| scope.string(l))
                    .unwrap_or_else(|| "Image".into());
                if let Some(p) = path.filter(|p| crate::check_local_image_path(p).is_ok()) {
                    out.push(format!(
                        "![{}]({})",
                        escape_inline(&one_line(&alt)),
                        link_target(&p)
                    ));
                }
            }
            Kind::Table(t) => {
                let rows: Vec<Value> = match &t.rows {
                    TableRows::Literal(r) => r.clone(),
                    TableRows::Path(p) => match scope.get(p) {
                        Some(Value::Array(a)) => a.clone(),
                        _ => Vec::new(),
                    },
                };
                let titles: Vec<String> = t
                    .columns
                    .iter()
                    .map(|c| scope.string(&c.title).unwrap_or_else(|| c.key.clone()))
                    .collect();
                if titles.is_empty() {
                    return;
                }
                out.push(String::new());
                if self.widths && t.columns.iter().any(|c| c.width.is_some()) {
                    let width = |w: Option<f64>| w.map_or("-".to_owned(), |w| w.to_string());
                    let all: Vec<String> = t.columns.iter().map(|c| width(c.width)).collect();
                    out.push(format!("{WIDTHS}{}", all.join(" ")));
                }
                out.push(table_row(&titles));
                out.push(table_row(&vec!["---".to_owned(); titles.len()]));
                for r in rows.iter().take(MAX_ITEMS) {
                    if let Some(cells) = t.cells(r) {
                        let cells: Vec<String> = cells.into_iter().map(|c| c.text).collect();
                        out.push(table_row(&cells));
                    }
                }
                out.push(String::new());
                if let Some(cap) = t.caption.as_ref().and_then(|c| scope.string(c)) {
                    push_text(out, Some(cap));
                }
            }
            Kind::Canvas(cv) => {
                let label = cv.label.as_ref().and_then(|l| scope.string(l));
                out.push(match label {
                    Some(l) if !l.trim().is_empty() => {
                        format!("\\[Drawing: {}\\]", escape_inline(&one_line(&l)))
                    }
                    _ => "\\[Drawing\\]".into(),
                });
            }
            Kind::Board(b) => self.board(b, scope, out),
            Kind::Kit(_) => {
                // Spinners, skeletons and the like show no text; everything else exports the
                // text it carries, then its children.
                for t in kit_text(&c.raw, scope) {
                    push_text(out, Some(t));
                }
                for child in c.child_ids() {
                    self.node(child, scope, depth + 1, out);
                }
            }
        }
    }

    fn children(&self, list: &ChildList, scope: &Scope, depth: usize, out: &mut Vec<String>) {
        match list {
            ChildList::Static(ids) => {
                for id in ids {
                    self.node(id, scope, depth + 1, out);
                }
            }
            ChildList::Template { component_id, path } => {
                let Some(tokens) = scope.tokens(path) else {
                    return;
                };
                let keys: Vec<String> = match lookup(scope.model, &tokens) {
                    Some(Value::Array(a)) => (0..a.len()).map(|i| i.to_string()).collect(),
                    Some(Value::Object(o)) => o.keys().cloned().collect(),
                    _ => return,
                };
                for (i, k) in keys.into_iter().take(MAX_ITEMS).enumerate() {
                    let mut item = tokens.clone();
                    item.push(k);
                    // Each item's lines stay together as one entry, so a list can bullet it.
                    let mut lines = Vec::new();
                    self.node(component_id, &scope.item(item, i), depth + 1, &mut lines);
                    let lines: Vec<String> =
                        lines.into_iter().filter(|l| !l.trim().is_empty()).collect();
                    if lines.len() > 1 && lines.iter().all(|l| is_inline(l)) {
                        out.push(lines.join(" · "));
                    } else {
                        out.extend(lines);
                    }
                }
            }
        }
    }

    fn board(&self, b: &crate::Board, scope: &Scope, out: &mut Vec<String>) {
        let columns: Vec<(String, Vec<String>)> = match &b.columns {
            Some(BoardColumns::Literal(cols)) => cols
                .iter()
                .map(|c| {
                    let title = scope.string(&c.title).unwrap_or_else(|| c.key.clone());
                    let cards = c
                        .cards
                        .iter()
                        .filter_map(|k| scope.string(&k.text))
                        .collect();
                    (title, cards)
                })
                .collect(),
            Some(BoardColumns::Path(p)) => match scope.get(p) {
                Some(Value::Array(cols)) => cols
                    .iter()
                    .map(|c| {
                        let title = c.get("title").and_then(as_text).unwrap_or_default();
                        let cards = match c.get("cards") {
                            Some(Value::Array(cs)) => cs
                                .iter()
                                .filter_map(|k| k.get("text").and_then(as_text))
                                .collect(),
                            _ => Vec::new(),
                        };
                        (title, cards)
                    })
                    .collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        for (title, cards) in columns {
            out.push(String::new());
            out.push(format!("**{}**", escape_inline(&one_line(&title))));
            for c in cards.into_iter().take(MAX_ITEMS) {
                out.push(format!("- {}", escape_inline(&one_line(&c))));
            }
        }
        out.push(String::new());
    }
}

/// The component is hidden from readers (its accessibility says so).
fn hidden(c: &Component, scope: &Scope) -> bool {
    c.accessibility
        .as_ref()
        .and_then(|a| a.hidden.as_ref())
        .and_then(|h| scope.boolean(h))
        == Some(true)
}

/// The text a kit component shows: its text properties, in [`TEXT_KEYS`] order, and the labels
/// of any items it lists (tabs, steps, menu entries).
fn kit_text(raw: &Value, scope: &Scope) -> Vec<String> {
    let Value::Object(o) = raw else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for k in TEXT_KEYS {
        if let Some(v) = o.get(k).and_then(|v| text_of(v, scope)) {
            out.push(v);
        }
    }
    for (k, v) in o {
        if TEXT_KEYS.contains(&k.as_str()) || k.starts_with('@') {
            continue;
        }
        if let Value::Array(items) = v {
            for item in items.iter().take(MAX_ITEMS) {
                let Value::Object(item) = item else { continue };
                let parts: Vec<String> = TEXT_KEYS
                    .iter()
                    .filter_map(|k| item.get(*k).and_then(|v| text_of(v, scope)))
                    .collect();
                if !parts.is_empty() {
                    out.push(format!("- {}", parts.join(": ")));
                }
            }
        }
    }
    out
}

/// A property's text: a string, a number, or a binding (`{"@path": ...}`) to one.
fn text_of(v: &Value, scope: &Scope) -> Option<String> {
    let s = match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(_) => as_text(v),
        Value::Object(o) => match o.get("@path") {
            Some(Value::String(p)) => scope
                .get(&DataPath(p.clone()))
                .filter(|v| matches!(v, Value::String(_) | Value::Number(_)))
                .and_then(as_text),
            _ => None,
        },
        _ => None,
    }?;
    (!s.trim().is_empty()).then_some(s)
}

fn push_text(out: &mut Vec<String>, t: Option<String>) {
    let Some(t) = t else { return };
    for line in t.lines() {
        out.push(escape_line(line));
    }
}

fn push_field(out: &mut Vec<String>, label: &str, value: &str) {
    let (label, value) = (one_line(label), one_line(value));
    match (label.trim().is_empty(), value.trim().is_empty()) {
        (true, true) => {}
        (true, false) => out.push(escape_line(&value)),
        (false, true) => out.push(format!("{}:", escape_line(&label))),
        (false, false) => out.push(format!(
            "{}: {}",
            escape_line(&label),
            escape_inline(&value)
        )),
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn table_row(cells: &[String]) -> String {
    let cells: Vec<String> = cells
        .iter()
        .map(|c| one_line(c).replace('|', "\\|"))
        .collect();
    format!("| {} |", cells.join(" | "))
}

/// A line that is short and plain enough to share a line with others in a row.
fn is_inline(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= 60
        && !starts_list(s)
        && !s.starts_with('|')
        && !s.starts_with('#')
        && !s.starts_with("* * *")
}

fn starts_list(s: &str) -> bool {
    s.starts_with("- ")
}

/// Text the card shows, written so Markdown reads it back as the same text: a leading `#`,
/// `-`, `>`, `|` or `1.` is escaped, and so is inline markup.
fn escape_line(s: &str) -> String {
    let s = escape_inline(s);
    let t = s.trim_start();
    let lead = s.len() - t.len();
    let needs = t.starts_with('#')
        || t.starts_with('>')
        || t.starts_with("- ")
        || t.starts_with("+ ")
        || t.starts_with('|')
        || t.starts_with("```")
        || {
            let digits = t.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && t[digits..].starts_with(". ")
        };
    if needs {
        format!("{}\\{}", &s[..lead], t)
    } else {
        s
    }
}

/// A local path as a Markdown link target, the way mindmirror writes its own links (mm-app's
/// `media::encode_target`): spaces and the characters that would end or confuse a link are
/// percent-encoded.
fn link_target(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            '\\' => out.push_str("%5C"),
            '\n' | '\r' => out.push_str("%0A"),
            c => out.push(c),
        }
    }
    out
}

/// `*`, `_`, `` ` ``, `[` and `\` escaped, so a card's text never turns into formatting.
fn escape_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
