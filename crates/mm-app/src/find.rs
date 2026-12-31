//! Find in Note (⌘F), as in Notes: a small bar over the page's top right corner, every match in
//! the open note marked, the current one stronger and scrolled into view. Return or ⌘G goes to
//! the next match, Shift+Return or ⇧⌘G to the one before, Esc closes the bar and selects the
//! match in the note.
//!
//! Finding never changes the note: the marks are paint-only highlights over its text.

use std::cell::RefCell;
use std::ops::Range;

use rune::color::oklch;
use rune::{
    Color, El, Icon, Key, KeyEvent, TextEdit, TextHighlight, TextStyle, Tx, el, icon, row, text,
    text_input,
};

use crate::notes::NoteId;

/// The key of the current match's highlight, for scrolling to it.
pub const CURRENT: &str = "find-current";
/// The bar's width.
pub const BAR_W: f32 = 320.0;

const FIELD: TextStyle = TextStyle::new(13.0, 400.0).lh(17.0);
const COUNT: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

static UP_ICON: Icon = Icon {
    name: "mm-find-up",
    view: 16.0,
    body: r#"<path d="M4 10L8 6L12 10" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
static DOWN_ICON: Icon = Icon {
    name: "mm-find-down",
    view: 16.0,
    body: r#"<path d="M4 6L8 10L12 6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// The find bar's state.
pub struct Find {
    /// The bar is showing.
    pub open: bool,
    /// What's typed in it.
    pub query: TextEdit,
    /// Which match is current, counted from 0.
    pub current: usize,
    /// The query the current match was picked for: when it changes, finding starts over at the
    /// first match.
    seen: String,
    /// The current match moved: scroll to it on the next frame.
    pub scroll: bool,
    /// The note the current match is in: another note starts over at its first match.
    note: Option<NoteId>,
    /// The last search, so each frame doesn't scan the note again.
    cache: RefCell<Option<Cached>>,
}

/// One search and what it found.
struct Cached {
    text: String,
    query: String,
    skip: Vec<Range<usize>>,
    found: Vec<Range<usize>>,
}

impl Default for Find {
    fn default() -> Self {
        Find {
            open: false,
            query: TextEdit::new(""),
            current: 0,
            seen: String::new(),
            scroll: false,
            note: None,
            cache: RefCell::new(None),
        }
    }
}

impl Find {
    /// Shows the bar with what was last looked for (selected, so typing replaces it).
    pub fn show(&mut self) {
        self.open = true;
        let len = self.query.text.len();
        self.query.set_selection(0, len);
        self.scroll = true;
    }

    /// Hides the bar. The query stays for next time.
    pub fn hide(&mut self) {
        self.open = false;
    }

    /// The matches in `doc` for what's typed, as [`matches_outside`] finds them, skipping
    /// pills (images, attachments, answers, tasks, mentions), whose text is a label and not the
    /// note's. Kept from the last call while the text, the query and the pills are the same.
    pub fn found(&self, doc: &TextEdit) -> Vec<Range<usize>> {
        let skip: Vec<Range<usize>> = doc.pills().map(|(r, _)| r).collect();
        let mut cache = self.cache.borrow_mut();
        if let Some(c) = cache.as_ref()
            && c.query == self.query.text
            && c.skip == skip
            && c.text == doc.text
        {
            return c.found.clone();
        }
        let found = matches_outside(&doc.text, &self.query.text, &skip);
        *cache = Some(Cached {
            text: doc.text.clone(),
            query: self.query.text.clone(),
            skip,
            found: found.clone(),
        });
        found
    }

    /// Catches up with note `note`'s `doc` and what's typed: starts over at the first match when
    /// the query or the note changed, and keeps the current match among the ones there are.
    /// Returns the matches.
    pub fn sync(&mut self, note: NoteId, doc: &TextEdit) -> Vec<Range<usize>> {
        if self.query.text != self.seen || self.note != Some(note) {
            self.seen = self.query.text.clone();
            self.note = Some(note);
            self.current = 0;
            self.scroll = true;
        }
        let found = self.found(doc);
        if self.current >= found.len() {
            self.current = 0;
        }
        found
    }

    /// Goes to the next match (`forward`) or the one before, wrapping round at either end.
    pub fn step(&mut self, forward: bool, count: usize) {
        if count == 0 {
            return;
        }
        let i = self.current.min(count - 1);
        self.current = if forward {
            (i + 1) % count
        } else {
            (i + count - 1) % count
        };
        self.scroll = true;
    }

    /// The current match among `found`.
    pub fn current_of(&self, found: &[Range<usize>]) -> Option<Range<usize>> {
        found.get(self.current).cloned()
    }

    /// "2 of 5", or "No matches" once something is typed.
    pub fn count_label(&self, count: usize) -> String {
        if self.query.text.is_empty() {
            String::new()
        } else if count == 0 {
            "No matches".into()
        } else {
            format!("{} of {count}", self.current.min(count - 1) + 1)
        }
    }
}

/// Every place `query` appears in `text`, ignoring case, as byte ranges of `text`. Matches don't
/// overlap. An empty query finds nothing.
#[cfg(test)]
pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    matches_outside(text, query, &[])
}

/// [`matches`], leaving out any match that overlaps one of the `skip` ranges.
pub fn matches_outside(text: &str, query: &str, skip: &[Range<usize>]) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let Some(&first) = needle.first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut from = 0;
    for (start, c) in text.char_indices() {
        // A cheap look at the first character before trying a match from here.
        if start < from || c.to_lowercase().next() != Some(first) {
            continue;
        }
        if let Some(end) = match_at(text, start, &needle)
            && !skip.iter().any(|r| r.start < end && start < r.end)
        {
            out.push(start..end);
            from = end;
        }
    }
    out
}

/// Where a match of `needle` (lowercased) starting at byte `start` of `text` ends, if there is
/// one.
fn match_at(text: &str, start: usize, needle: &[char]) -> Option<usize> {
    let mut want = needle.iter();
    for (i, c) in text[start..].char_indices() {
        for got in c.to_lowercase() {
            match want.next() {
                Some(&w) if w == got => {}
                _ => return None,
            }
        }
        if want.len() == 0 {
            return Some(start + i + c.len_utf8());
        }
    }
    None
}

/// The marks over the note's text: every match, and the current one stronger and keyed
/// [`CURRENT`].
pub fn highlights(
    found: &[Range<usize>],
    current: Option<&Range<usize>>,
    dark: bool,
) -> Vec<TextHighlight> {
    let (all, strong) = colours(dark);
    found
        .iter()
        .map(|r| {
            if Some(r) == current {
                TextHighlight::new(r.clone(), strong).key(CURRENT)
            } else {
                TextHighlight::new(r.clone(), all)
            }
        })
        .collect()
}

/// Notes' yellow find marks: a pale one for every match, a strong one for the current.
fn colours(dark: bool) -> (Color, Color) {
    if dark {
        (
            oklch(0.85, 0.16, 95.0).alpha(0.3),
            oklch(0.85, 0.17, 95.0).alpha(0.75),
        )
    } else {
        (oklch(0.9, 0.16, 95.0).alpha(0.45), oklch(0.88, 0.18, 95.0))
    }
}

/// What the bar's controls do, on the app's state.
pub struct Acts<S> {
    pub query: fn(&mut S) -> &mut TextEdit,
    /// Next (`true`) or previous match.
    pub step: fn(&mut S, bool, &mut Tx),
    pub close: fn(&mut S, &mut Tx),
}

/// The colours the bar is drawn in.
pub struct BarLook {
    pub fill: Color,
    pub border: Color,
    pub field: Color,
    pub text: Color,
    pub secondary: Color,
    pub hover: Color,
    pub press: Color,
}

/// The find bar, keyed `find-bar`: the field (`find-query`), "2 of 5", previous, next and Done.
pub fn bar<S: 'static>(f: &Find, count: usize, look: &BarLook, act: &Acts<S>) -> El {
    let (step, close) = (act.step, act.close);
    let query = act.query;
    let field = text_input(&f.query, FIELD)
        .key("find-query")
        .role("searchbox")
        .label("Find in note")
        .grow(1.0)
        .min_w(0.0)
        .color(look.text)
        .placeholder("Find in note", look.secondary)
        .single_line()
        .on_edit(move |s: &mut S| query(s));
    let button = |key: &'static str, label: &'static str, glyph: &'static Icon, forward: bool| {
        el().key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .size(24.0, 22.0)
            .center()
            .radius(5.0)
            .hover(look.hover)
            .press(look.press)
            .on_press(move |s: &mut S, tx: &mut Tx| step(s, forward, tx))
            .child(icon(glyph, 15.0).color(look.secondary).a11y_hidden())
    };
    row()
        .key("find-bar")
        .role("search")
        .label("Find in note")
        // Before the field: Return and Shift+Return move through the matches, Esc closes.
        .on_key_preview(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
            let m = ev.mods;
            match ev.key {
                Key::Enter if !m.primary() && !m.alt => {
                    step(s, !m.shift, tx);
                    true
                }
                Key::Escape if m == rune::Mods::default() => {
                    close(s, tx);
                    true
                }
                _ => false,
            }
        })
        .w(BAR_W)
        .px(8.0)
        .py(6.0)
        .gap(6.0)
        .center_y()
        .radius(10.0)
        .fill(look.fill)
        .border(1.0, look.border)
        .child(
            row()
                .key("find-field")
                .grow(1.0)
                .min_w(0.0)
                .h(24.0)
                .px(6.0)
                .center_y()
                .radius(6.0)
                .fill(look.field)
                .child(field),
        )
        .child(
            text(f.count_label(count))
                .key("find-count")
                .role("status")
                .font(COUNT)
                .color(look.secondary),
        )
        .child(button("find-previous", "Previous match", &UP_ICON, false))
        .child(button("find-next", "Next match", &DOWN_ICON, true))
        .child(
            el().key("find-done")
                .role("button")
                .label("Done")
                .focusable(true)
                .press_on_return()
                .px(8.0)
                .h(22.0)
                .center()
                .radius(5.0)
                .hover(look.hover)
                .press(look.press)
                .on_press(move |s: &mut S, tx: &mut Tx| close(s, tx))
                .child(text("Done").font(COUNT).color(look.text).a11y_hidden()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`Find::sync`] on plain `text` in one note.
    fn sync_on(f: &mut Find, text: &str) -> Vec<Range<usize>> {
        let note = crate::notes::Notes::from_markdown(&["x"]).open_id();
        f.sync(note, &TextEdit::new(text))
    }

    fn found<'a>(text: &'a str, q: &str) -> Vec<&'a str> {
        matches(text, q).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn matches_ignore_case_and_dont_overlap() {
        assert_eq!(
            found("Tram 28, the tram, TRAM", "tram"),
            ["Tram", "tram", "TRAM"]
        );
        assert_eq!(found("aaaa", "aa"), ["aa", "aa"]);
        assert!(matches("anything", "").is_empty());
        assert!(matches("short", "much longer").is_empty());
    }

    #[test]
    fn matches_are_byte_ranges_of_the_text_even_past_accents() {
        let t = "Belém, pastéis de Belém";
        let r = matches(t, "BELÉM");
        assert_eq!(r.len(), 2);
        assert_eq!(&t[r[1].clone()], "Belém");
        // A letter whose lowercase is longer (İ) still gives ranges of the original text.
        let t = "İstanbul and istanbul";
        for range in matches(t, "i̇stanbul") {
            assert!(t.is_char_boundary(range.start) && t.is_char_boundary(range.end));
        }
    }

    #[test]
    fn stepping_wraps_round_and_a_new_query_starts_at_the_first_match() {
        let mut f = Find {
            query: TextEdit::new("a"),
            ..Find::default()
        };
        let n = sync_on(&mut f, "a a a").len();
        assert_eq!(n, 3);
        assert_eq!(f.count_label(n), "1 of 3");
        f.step(false, n);
        assert_eq!(f.current, 2, "back from the first is the last");
        f.step(true, n);
        assert_eq!(f.current, 0);
        f.step(true, n);
        assert_eq!(f.count_label(n), "2 of 3");
        f.scroll = false;
        f.query = TextEdit::new("a a");
        let n = sync_on(&mut f, "a a a").len();
        assert_eq!(f.current, 0);
        assert!(f.scroll, "a new query scrolls to its first match");
        assert_eq!(f.count_label(n), "1 of 1");
    }

    #[test]
    fn the_count_says_when_nothing_is_found() {
        let mut f = Find::default();
        assert_eq!(f.count_label(0), "", "nothing typed yet");
        f.query = TextEdit::new("zebra");
        let n = sync_on(&mut f, "no stripes here").len();
        assert_eq!(f.count_label(n), "No matches");
        f.step(true, n);
        assert_eq!(f.current, 0);
    }

    #[test]
    fn a_match_that_went_away_falls_back_to_the_first() {
        let mut f = Find {
            query: TextEdit::new("x"),
            ..Find::default()
        };
        sync_on(&mut f, "x x x");
        f.current = 2;
        let n = sync_on(&mut f, "x").len();
        assert_eq!(n, 1);
        assert_eq!(f.current, 0);
    }

    #[test]
    fn the_current_match_is_marked_stronger_and_keyed() {
        let found = matches("one two one", "one");
        let current = found.get(1).cloned();
        let marks = highlights(&found, current.as_ref(), false);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[1].range(), 8..11);
        assert_ne!(marks[0].bg, marks[1].bg);
    }
}
