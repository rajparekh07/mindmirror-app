//! The History view (⌘Y): the open note's asks as a quiet timeline in place of the page, newest
//! first. Each ask shows its question, who answered and when, what became of the answer, the
//! start of the answer, and the tools the agent used. Show answer reads the whole answer in the
//! note's own formats; Reopen puts a discarded answer back in the note. Esc, ⌘Y or Done goes
//! back to the note.

use std::collections::HashMap;

use rune::color::oklch;
use rune::{Color, El, Icon, RichStyle, TextEdit, TextStyle, col, el, row, text, text_input};

use super::{Ended, Entry, Outcome};
use crate::ask::block::{FACE, button};
use crate::editor::markdown;
use crate::editor::{BODY, Look, checkbox, heading_spans, task_state};
use crate::faces::Face;
use crate::notes::NoteId;

/// The view's title, as a note's title in the page.
const TITLE: TextStyle = TextStyle::new(26.0, 700.0).lh(32.0);
const SUBTITLE: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
/// An ask's question: the note's body text, a little bold.
const QUESTION: TextStyle = TextStyle::new(15.0, 600.0).lh(21.0);
/// Who answered, when, and what became of it; the tools line.
const META: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const PREVIEW: TextStyle = TextStyle::new(13.0, 400.0).lh(19.0);

/// How much of an answer shows before Show answer.
const PREVIEW_CHARS: usize = 220;

/// A clock: the History button in the page's bar.
pub static HISTORY_ICON: Icon = Icon {
    name: "mm-history",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.75" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 4.75V8L10.25 9.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// The open History view.
pub struct HistoryView {
    /// The note whose history this is; the view follows the open note.
    pub note: NoteId,
    pub entries: Vec<Entry>,
    /// Lines of the file that couldn't be read (a crash mid-write).
    pub skipped: usize,
    /// The history couldn't be read at all.
    pub problem: Option<String>,
    /// Answers shown whole, read into the editor's model once.
    pub expanded: HashMap<String, TextEdit>,
}

impl HistoryView {
    pub fn new(note: NoteId) -> HistoryView {
        HistoryView {
            note,
            entries: Vec::new(),
            skipped: 0,
            problem: None,
            expanded: HashMap::new(),
        }
    }

    /// Show answer / Hide answer.
    pub fn toggle(&mut self, key: &str) {
        if self.expanded.remove(key).is_some() {
            return;
        }
        if let Some(e) = self.entries.iter().find(|e| e.key == key) {
            self.expanded
                .insert(key.to_owned(), markdown::from_markdown(e.answer.trim_end()));
        }
    }
}

/// What the view's buttons do, on the app's state.
pub struct Acts<S> {
    pub close: fn(&mut S),
    pub reopen: fn(&mut S, &str),
    pub toggle: fn(&mut S, &str),
}

/// What the view shows besides the history itself.
pub struct Shown<'a> {
    pub title: &'a str,
    /// Keys of answers that are in the note right now (no Reopen for those).
    pub live: &'a [String],
    pub now_ms: u64,
    /// How the agent that answered an ask shows.
    pub face: &'a dyn Fn(&Entry) -> Face,
}

fn hairline(look: &Look) -> Color {
    if look.dark {
        oklch(1.0, 0.0, 0.0).alpha(0.1)
    } else {
        oklch(0.0, 0.0, 0.0).alpha(0.08)
    }
}

/// The History view for the page column.
pub fn page<S: 'static>(v: &HistoryView, shown: &Shown, look: &Look, acts: &Acts<S>) -> El {
    let close = acts.close;
    let n = v.entries.len();
    let count = match n {
        0 => "No asks yet".to_owned(),
        1 => "1 ask".to_owned(),
        n => format!("{n} asks"),
    };
    let head = row()
        .key("head")
        .w_full()
        .items_center()
        .justify_between()
        .child(
            col()
                .key("label")
                .gap(2.0)
                .min_w(0.0)
                .child(
                    text("History")
                        .key("title")
                        .role("heading")
                        .font(TITLE)
                        .color(look.text),
                )
                .child(
                    text(format!("{} · {count}", shown.title))
                        .key("subtitle")
                        .font(SUBTITLE)
                        .color(look.secondary)
                        .truncate(),
                ),
        )
        .child(button("close".into(), "Done", look, move |s: &mut S| {
            close(s)
        }));

    let mut list = col().key("list").role("list").label("Asks").w_full();
    if let Some(p) = &v.problem {
        list = list.child(
            text(p.clone())
                .key("problem")
                .role("status")
                .font(PREVIEW)
                .color(look.secondary)
                .wrap()
                .pt(16.0),
        );
    } else if n == 0 {
        list = list.child(
            text(crate::desktop::words("Nothing asked in this note yet. Press ⌘Return on a line to ask, and each ask and its answer is kept here."))
                .key("empty")
                .font(PREVIEW)
                .color(look.secondary)
                .wrap()
                .pt(16.0),
        );
    }
    for (i, e) in v.entries.iter().rev().enumerate() {
        list = list.child(el().h(1.0).w_full().fill(hairline(look)).a11y_hidden());
        let live = shown.live.contains(&e.key);
        list = list.child(item(
            i,
            e,
            v.expanded.get(&e.key),
            &(shown.face)(e),
            live,
            shown.now_ms,
            look,
            acts,
        ));
    }
    if v.skipped > 0 {
        let lines = if v.skipped == 1 { "line" } else { "lines" };
        list = list.child(
            text(format!(
                "{} {lines} of this note's history couldn't be read, so {} left out.",
                v.skipped,
                if v.skipped == 1 { "it's" } else { "they're" }
            ))
            .key("skipped")
            .font(META)
            .color(look.secondary)
            .wrap()
            .pt(12.0),
        );
    }

    col()
        .key("history")
        .role("region")
        .label("History")
        .w_full()
        .gap(18.0)
        .child(head)
        .child(list)
}

fn item<S: 'static>(
    i: usize,
    e: &Entry,
    whole: Option<&TextEdit>,
    face: &Face,
    live: bool,
    now: u64,
    look: &Look,
    acts: &Acts<S>,
) -> El {
    let key = format!("entry-{i}");
    let question = if e.question.trim().is_empty() {
        "About the selected text".to_owned()
    } else {
        e.question.trim().to_owned()
    };
    let mut meta = vec![when(e.at_ms, now)];
    if let Some(f) = fate(e, live) {
        meta.push(f);
    }
    let mut it = col()
        .key(key.clone())
        .role("listitem")
        .label(question.clone())
        .w_full()
        .py(14.0)
        .gap(6.0)
        .child(
            text(question)
                .key("question")
                .font(QUESTION)
                .color(look.text)
                .wrap(),
        )
        .child(
            row()
                .key("who")
                .gap(6.0)
                .items_center()
                .child(face.badge(FACE, look).key("agent"))
                .child(
                    text(meta.join(" · "))
                        .key("meta")
                        .font(META)
                        .color(look.secondary),
                ),
        );
    if let Some(c) = e.context.as_ref().filter(|c| !c.trim().is_empty()) {
        it = it.child(
            text(format!("With the selection: {}", preview(c, 90)))
                .key("context")
                .font(META)
                .color(look.secondary)
                .truncate(),
        );
    }
    match whole {
        Some(view) => it = it.child(answer(view, look).key("answer")),
        None if !e.answer.trim().is_empty() => {
            it = it.child(
                text(preview(&e.answer, PREVIEW_CHARS))
                    .key("preview")
                    .font(PREVIEW)
                    .color(look.secondary)
                    .wrap(),
            )
        }
        None => {}
    }
    if let Some(Ended::Failed(m)) = &e.ended
        && !m.trim().is_empty()
    {
        it = it.child(
            text(m.trim().to_owned())
                .key("error")
                .font(META)
                .color(look.secondary)
                .wrap(),
        );
    }
    if !e.tools.is_empty() {
        it = it.child(
            text(format!("Used {}", list_of(&e.tools)))
                .key("tools")
                .font(META)
                .color(look.secondary)
                .wrap(),
        );
    }
    if !e.cards.is_empty() {
        let n = e.cards.len();
        let mut line = if n == 1 {
            "Showed a card".to_owned()
        } else {
            format!("Showed {n} cards")
        };
        if !e.presses.is_empty() {
            line.push_str(&format!(", and you pressed {}", list_of(&e.presses)));
        }
        it = it.child(
            text(line)
                .key("cards")
                .font(META)
                .color(look.secondary)
                .wrap(),
        );
    }
    if !e.allowed.is_empty() {
        it = it.child(
            text(format!("Allowed: {}", list_of(&e.allowed)))
                .key("allowed")
                .font(META)
                .color(look.secondary)
                .wrap(),
        );
    }
    if !e.denied.is_empty() {
        it = it.child(
            text(format!("Not allowed: {}", list_of(&e.denied)))
                .key("denied")
                .font(META)
                .color(look.secondary)
                .wrap(),
        );
    }

    let mut actions = row().key("actions").gap(8.0).pt(2.0);
    let mut any = false;
    if !e.answer.trim().is_empty() {
        let (k, toggle) = (e.key.clone(), acts.toggle);
        let label = if whole.is_some() {
            "Hide answer"
        } else {
            "Show answer"
        };
        actions = actions.child(button("toggle".into(), label, look, move |s: &mut S| {
            toggle(s, &k)
        }));
        any = true;
    }
    if e.can_reopen() && !live {
        let (k, reopen) = (e.key.clone(), acts.reopen);
        actions = actions.child(button("reopen".into(), "Reopen", look, move |s: &mut S| {
            reopen(s, &k)
        }));
        any = true;
    }
    if any {
        it = it.child(actions);
    }
    it
}

/// What became of the answer, as the meta line says it.
fn fate(e: &Entry, live: bool) -> Option<String> {
    let s = match (&e.outcome, &e.ended) {
        (Outcome::Kept, _) => "Kept",
        (Outcome::Discarded, _) => "Discarded",
        (Outcome::Open, _) if live => "In the note",
        (Outcome::Open, Some(Ended::Stopped)) => "Stopped",
        (Outcome::Open, Some(Ended::Failed(_))) => "Didn't finish",
        (Outcome::Open, Some(Ended::Done)) => "Not kept",
        (Outcome::Open, None) => "Didn't finish",
    };
    let mut s = s.to_owned();
    if e.reopened_from.is_some() {
        s.push_str(", reopened");
    }
    Some(s)
}

/// "Read file, Search and 2 more".
fn list_of(items: &[String]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for i in items {
        let t = i.trim();
        if !t.is_empty() && !seen.contains(&t) {
            seen.push(t);
        }
    }
    match seen.len() {
        0 => String::new(),
        1..=3 => seen.join(", "),
        n => format!("{} and {} more", seen[..3].join(", "), n - 3),
    }
}

/// The first `max` characters of Markdown on one line, without heading and list marks. List
/// items are set apart with " · ".
fn preview(md: &str, max: usize) -> String {
    let mut flat = String::new();
    let mut fence = false;
    for line in md.lines().map(str::trim) {
        if line.starts_with("```") {
            fence = !fence;
            continue;
        }
        let item = !fence
            && (line.starts_with("- ")
                || line.starts_with("* ")
                || line
                    .split_once(". ")
                    .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
        let mut l = line.trim_start_matches(['#', '>', ' ']);
        if item {
            l = l.split_once(' ').map_or(l, |(_, rest)| rest);
            l = l
                .strip_prefix("[ ] ")
                .or_else(|| l.strip_prefix("[x] "))
                .unwrap_or(l);
        }
        let l = l.trim();
        if l.is_empty() {
            continue;
        }
        if !flat.is_empty() {
            flat.push_str(if item { " · " } else { " " });
        }
        flat.push_str(l);
    }
    let mut out: String = flat.chars().take(max).collect();
    if flat.chars().count() > max {
        out = out.trim_end().to_owned();
        out.push('…');
    }
    out
}

/// The whole answer, read-only, in the note's own formats.
fn answer(view: &TextEdit, look: &Look) -> El {
    let dark = look.dark;
    text_input(view, BODY)
        .label("Answer")
        .w_full()
        .color(look.text)
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: look.code_bg,
            code_block_bg: look.code_block_bg,
            link: look.text,
            quote_bar: look.secondary,
            marker: Some(look.secondary),
        })
        .code_padding(10.0, 6.0)
        .code_spacing(4.0)
        .spans(heading_spans(view, 1.0))
        .pill_inline_image(move |id| task_state(id).map(|done| checkbox(dark, done, 1.0)))
        .selectable(true)
}

/// When, said the way Notes says it in a list: "Just now", "12 min ago", "3 hr ago",
/// "Yesterday", "4 days ago", then the date.
pub fn when(at_ms: u64, now_ms: u64) -> String {
    let secs = now_ms.saturating_sub(at_ms) / 1000;
    let (min, hr, day) = (secs / 60, secs / 3600, secs / 86_400);
    match () {
        _ if min < 1 => "Just now".into(),
        _ if hr < 1 => format!("{min} min ago"),
        _ if day < 1 => format!("{hr} hr ago"),
        _ if day < 2 => "Yesterday".into(),
        _ if day < 7 => format!("{day} days ago"),
        _ => date(at_ms),
    }
}

/// "Dec 22, 2026", from a Unix time in milliseconds (UTC).
fn date(at_ms: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = (at_ms / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{} {d}, {y}", MONTHS[(m - 1) as usize])
}
