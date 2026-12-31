//! Find in Note in the window: ⌘F opens the bar over the page, the matches are marked and
//! counted, Return, Shift+Return and ⌘G move through them, and Esc goes back to the note with
//! the match selected. Finding never changes the note.

use rune::{Key, KeyPlatform, Mods, Runtime, TextEdit};

use super::*;
use crate::notes::Notes;
use crate::test_support::{self, app_window};

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 30);
}

fn cmd(shift: bool) -> Mods {
    Mods {
        shift,
        ..test_support::cmd()
    }
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    test_support::key(rt, key, mods, 30);
}

/// The sample note open, the find bar showing and `query` typed in it.
fn finding(query: &str) -> Runtime<State> {
    let mut s = State::default();
    with_notes(&mut s);
    let mut rt = rt(s);
    press(&mut rt, Key::Command('f'), cmd(false));
    for c in query.chars() {
        press(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(rt.state.find.query.text, query, "typed in the find field");
    rt
}

fn count(rt: &Runtime<State>) -> String {
    let n = rt.state.find.found(&rt.state.notes.open().editor.doc).len();
    rt.state.find.count_label(n)
}

/// Notes `mds`, the first open, the find bar showing and `query` typed in it.
fn finding_in(mds: &[&str], query: &str) -> Runtime<State> {
    let s = State {
        notes: notes::Notes::from_markdown(mds),
        ..State::default()
    };
    let mut rt = rt(s);
    press(&mut rt, Key::Command('f'), cmd(false));
    for c in query.chars() {
        press(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    rt
}

#[test]
fn cmd_f_opens_the_bar_with_its_field_focused() {
    let mut s = State::default();
    with_notes(&mut s);
    let mut rt = rt(s);
    assert!(rt.find("find-bar").is_none());
    press(&mut rt, Key::Command('f'), cmd(false));
    assert!(rt.state.find.open);
    assert!(rt.find("find-bar").is_some(), "the bar is drawn");
    assert!(rt.find("find-bar/find-count").is_some());
    assert_eq!(rt.presented_focus_key(), Some("find-query"));
    // It sits over the page, right of the sidebar and under the bar.
    let (x, y) = rt.find("find-bar").unwrap();
    assert!(x > shell::SIDEBAR_W, "over the page, at x {x}");
    assert!(y >= shell::BAR_H, "under the bar, at y {y}");
}

#[test]
fn matches_are_counted_and_return_moves_through_them() {
    // The sample note says "tram" twice ("tram 28", "15E tram").
    let mut rt = finding("TRAM");
    assert_eq!(count(&rt), "1 of 2");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(count(&rt), "2 of 2");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(count(&rt), "1 of 2", "round to the first again");
    press(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(count(&rt), "2 of 2", "Shift+Return goes back");
}

#[test]
fn cmd_g_and_shift_cmd_g_step_while_the_bar_is_open() {
    let mut rt = finding("tram");
    press(&mut rt, Key::Command('g'), cmd(false));
    assert_eq!(count(&rt), "2 of 2");
    press(&mut rt, Key::Command('g'), cmd(true));
    assert_eq!(count(&rt), "1 of 2");
}

#[test]
fn the_buttons_step_too() {
    let mut rt = finding("tram");
    rt.click("find-bar/find-next");
    settle(&mut rt);
    assert_eq!(count(&rt), "2 of 2");
    rt.click("find-bar/find-previous");
    settle(&mut rt);
    assert_eq!(count(&rt), "1 of 2");
}

#[test]
fn nothing_found_says_so() {
    let rt = finding("zebra crossing");
    assert_eq!(count(&rt), "No matches");
}

#[test]
fn esc_closes_the_bar_and_selects_the_match_without_changing_the_note() {
    let mut rt = finding("tram");
    let before = rt.state.notes.open().editor.to_markdown();
    press(&mut rt, Key::Command('g'), cmd(false));
    press(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.find.open);
    assert!(rt.find("find-bar").is_none());
    let doc = &rt.state.notes.open().editor.doc;
    assert_eq!(doc.selected().to_lowercase(), "tram");
    let second = find::matches(&doc.text, "tram")[1].clone();
    assert_eq!(doc.anchor.min(doc.focus), second.start);
    assert_eq!(rt.presented_focus_key(), Some("note"));
    assert_eq!(rt.state.notes.open().editor.to_markdown(), before);
    // The query is kept for next time.
    press(&mut rt, Key::Command('f'), cmd(false));
    assert_eq!(rt.state.find.query.text, "tram");
}

#[test]
fn done_closes_the_bar() {
    let mut rt = finding("tram");
    rt.click("find-bar/find-done");
    settle(&mut rt);
    assert!(!rt.state.find.open);
}

#[test]
fn a_new_query_starts_at_its_first_match() {
    let mut rt = finding("tram");
    press(&mut rt, Key::Command('g'), cmd(false));
    assert_eq!(count(&rt), "2 of 2");
    rt.update(|s, _| s.find.query = TextEdit::new("tram 28"));
    settle(&mut rt);
    assert_eq!(count(&rt), "1 of 1");
}

#[test]
fn cmd_f_does_nothing_in_settings() {
    let mut s = State::default();
    with_notes(&mut s);
    s.prefs.open = true;
    let mut rt = rt(s);
    press(&mut rt, Key::Command('f'), cmd(false));
    assert!(!rt.state.find.open);
}

#[test]
fn the_current_match_is_drawn_and_scrolled_into_view() {
    // A note long enough to scroll, with the only match at its end.
    let mut s = State::default();
    let long = format!("Top\n\n{}needle at the end\n", "filler line\n\n".repeat(80));
    s.notes = Notes::from_markdown(&[&long]);
    let mut rt = rt(s);
    press(&mut rt, Key::Command('f'), cmd(false));
    for c in "needle".chars() {
        press(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(count(&rt), "1 of 1");
    let (_, y) = rt
        .find("note/find-current")
        .expect("the current match is marked");
    assert!(y > 0.0 && y < 680.0, "scrolled into the window, at y {y}");
}

#[test]
fn text_in_pills_isnt_found_so_esc_never_selects_an_image() {
    let mut rt = finding_in(
        &["Trip\n\nThe sea is calm.\n\n![sea photo](Trip.assets/sea.png)\n\n- [ ] sea salt\n"],
        "sea",
    );
    let doc = &rt.state.notes.open().editor.doc;
    let pills: Vec<_> = doc.pills().map(|(r, _)| r).collect();
    assert!(!pills.is_empty(), "the image is a pill");
    let found = rt.state.find.found(doc);
    assert_eq!(
        found.len(),
        2,
        "the sentence and the task, not the image's label: {found:?}"
    );
    for r in &found {
        assert!(pills.iter().all(|p| p.end <= r.start || r.end <= p.start));
    }
    // Esc selects a match in the text; typing then replaces only that word.
    press(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, Key::Text("X".into()), Mods::default());
    let md = rt.state.notes.open().editor.to_markdown();
    assert!(md.contains("![sea photo](Trip.assets/sea.png)"), "{md}");
    assert!(md.contains("The X is calm."), "{md}");
}

#[test]
fn another_note_starts_at_its_first_match() {
    let mut rt = finding_in(&["a a a a", "b a a"], "a");
    press(&mut rt, Key::Enter, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.find.current, 3);
    let other = rt.state.notes.iter().nth(1).unwrap().id;
    rt.update(|s, _| s.select(other));
    settle(&mut rt);
    assert_eq!(rt.state.find.current, 0);
    assert_eq!(count(&rt), "1 of 2");
}

#[test]
fn cmd_g_does_nothing_while_settings_show() {
    let mut rt = finding_in(&["a a a"], "a");
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    press(&mut rt, Key::Command('g'), cmd(false));
    assert_eq!(rt.state.find.current, 0);
}

#[test]
fn a_search_is_kept_until_the_text_or_query_changes() {
    let mut f = find::Find::default();
    let mut doc = TextEdit::new("alpha beta alpha");
    f.query = TextEdit::new("alpha");
    assert_eq!(f.found(&doc), [0..5, 11..16]);
    assert_eq!(
        f.found(&doc),
        [0..5, 11..16],
        "the same, from the last search"
    );
    doc.set_caret(0);
    doc.insert("alpha ");
    assert_eq!(f.found(&doc).len(), 3, "a new search for new text");
    f.query = TextEdit::new("beta");
    let beta = 12..16;
    assert_eq!(f.found(&doc), [beta]);
}
