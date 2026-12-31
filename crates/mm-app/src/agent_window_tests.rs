//! The agent window, headless: right-click opens it at the pointer, Esc and a click outside close
//! it, Send asks from the clicked line or follows up in the clicked answer's session, empty text
//! sends nothing, and with no agent set up it says so.

use std::rc::Rc;

use mm_acp::{PromptBlock, StopReason};
use rune::{Key, KeyEvent, Mods, PopupEntry, Runtime};

use super::*;
use crate::ask::{Asks, FromAgent, LINE_LEAD, ToAgent};
use crate::mention::{Roster, RosterAgent};
use crate::notes::Notes;
use crate::test_support::{self, Rec, Sent, app_window, texts};

const NOTE: &str = "Trip to Lisbon\n\nWhat should I pack?\n\nFlights on the 4th.\n";

fn claude() -> Roster {
    Roster {
        agents: vec![RosterAgent::new("claude-code", "Claude Code")],
        default: "claude-code".into(),
    }
}

/// `md` open and focused, the caret at the end of its first line; Claude Code as the agent.
fn app(md: &str, roster: Roster) -> (Runtime<State>, Sent) {
    let sent: Sent = Rc::default();
    let rec = sent.clone();
    let mut notes = Notes::from_markdown(&[md]);
    let doc = &mut notes.open_mut().editor.doc;
    doc.focused = true;
    let first = doc.text.find('\n').unwrap_or(doc.text.len());
    doc.set_caret(first);
    let mut asks = Asks::new(Box::new(move |_| Box::new(Rec(rec.clone()))));
    asks.set_roster(&roster);
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        roster,
        ..State::default()
    };
    let mut rt = app_window(state, (900.0, 700.0), 1.0);
    settle(&mut rt);
    (rt, sent)
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 30);
}

fn rclick(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(rt);
}

fn press(rt: &mut Runtime<State>, k: Key) {
    test_support::key(rt, k, Mods::default(), 30);
}

fn typ(rt: &mut Runtime<State>, s: &str) {
    test_support::typ(rt, s, 30);
}

fn rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

fn shown(rt: &Runtime<State>, key: &str) -> bool {
    rect(rt, key).is_some()
}

/// A point on the note's line that starts at byte `start`, a little in from its left edge.
fn on_line(rt: &Runtime<State>, start: usize) -> (f32, f32) {
    let line = rt.text_line("note", start).expect("the line is laid out");
    (line.rect[0] + 12.0, line.rect[1] + line.rect[3] / 2.0)
}

fn offset_of(rt: &Runtime<State>, needle: &str) -> usize {
    rt.state
        .notes
        .open()
        .editor
        .doc
        .text
        .find(needle)
        .expect("in the note")
}

/// Right-click at `at` and pick "Ask {agent}…" from the text's menu.
fn open_from_menu(rt: &mut Runtime<State>, at: (f32, f32)) {
    rclick(rt, at);
    let menu = rt.popup_menu().expect("the text's menu opens").clone();
    assert!(
        matches!(&menu.entries()[0], PopupEntry::Item(i) if i.id() == ITEM),
        "Ask comes first: {:?}",
        menu.entries()
    );
    rt.resolve_popup(Some(ITEM)).expect("picked");
    settle(rt);
}

fn asks_sent(sent: &Sent) -> Vec<(String, u64, Vec<PromptBlock>)> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Ask {
                ask,
                thread,
                prompt,
            } => Some((ask.clone(), *thread, prompt.clone())),
            _ => None,
        })
        .collect()
}

/// Asks from the second line with ⌘Return and feeds in a finished answer: `answer:1`.
fn answered(rt: &mut Runtime<State>) {
    let at = offset_of(rt, "What should I pack?") + "What should I pack?".len();
    rt.update(|s, _| s.notes.open_mut().editor.doc.set_caret(at));
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    settle(rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "A light jacket and good shoes.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::EndTurn,
        });
    });
    settle(rt);
    assert!(shown(rt, "answer:1/block"));
}

#[test]
fn the_text_menu_puts_ask_first_and_keeps_its_own_items() {
    let (mut rt, _) = app(NOTE, claude());
    let line = offset_of(&rt, "What should");
    let at = on_line(&rt, line);
    rclick(&mut rt, at);
    let menu = rt.popup_menu().expect("the text's menu opens");
    let entries = menu.entries();
    assert!(
        matches!(&entries[0], PopupEntry::Item(i) if i.id() == ITEM && i.title() == "Ask Claude Code…"),
        "{entries:?}"
    );
    assert!(matches!(&entries[1], PopupEntry::Submenu { title, .. } if title == "Commands"));
    assert!(matches!(entries[2], PopupEntry::Separator));
    assert!(
        entries.len() > 3,
        "Rune's own items (Cut, Copy, Paste…) stay: {entries:?}"
    );
    assert!(
        rt.state.agent_window.is_none(),
        "nothing opens until picked"
    );
}

#[test]
fn picking_ask_opens_the_window_at_the_pointer_with_its_field_focused() {
    let (mut rt, _) = app(NOTE, claude());
    let line = offset_of(&rt, "What should");
    let at = on_line(&rt, line);
    open_from_menu(&mut rt, at);
    let w = rt.state.agent_window.clone().expect("open");
    assert_eq!(w.at, at);
    match w.target {
        Target::Line(o) => assert!(
            (line..line + "What should I pack?".len()).contains(&o),
            "the clicked line: {o}"
        ),
        other => panic!("a new ask from the line, not {other:?}"),
    }
    let r = rect(&rt, "agent-window").expect("drawn");
    assert!((r[0] - at.0).abs() < 1.0, "starts at the pointer: {r:?}");
    assert!(r[1] >= at.1 && r[1] - at.1 < 8.0, "just under it: {r:?}");
    assert!(shown(&rt, FIELD));
    assert!(shown(&rt, "agent-window-send"));
    assert_eq!(
        rt.find("agent-window-agent").map(|_| ()),
        Some(()),
        "names the agent"
    );
    assert_eq!(rt.presented_focus_key(), Some(FIELD));
}

#[test]
fn near_the_window_edge_it_stays_inside() {
    let (mut rt, _) = app(NOTE, claude());
    rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 880.0, y: 690.0 },
            Target::Line(0),
            tx,
        )
    });
    settle(&mut rt);
    let r = rect(&rt, "agent-window").expect("drawn");
    assert!(r[0] >= 0.0 && r[0] + r[2] <= 900.0 + 0.5, "inside: {r:?}");
    assert!(r[1] >= 0.0 && r[1] + r[3] <= 700.0 + 0.5, "inside: {r:?}");
}

#[test]
fn escape_closes_the_window_without_asking() {
    let (mut rt, sent) = app(NOTE, claude());
    let at = on_line(&rt, offset_of(&rt, "What should"));
    open_from_menu(&mut rt, at);
    typ(&mut rt, "pack light");
    press(&mut rt, Key::Escape);
    assert!(rt.state.agent_window.is_none());
    assert!(!shown(&rt, "agent-window"));
    assert!(asks_sent(&sent).is_empty());
    assert!(rt.state.notes.open().editor.doc.focused, "back in the note");
    assert_eq!(rt.state.notes.open().editor.doc.text, NOTE.trim_end());
}

#[test]
fn a_click_outside_closes_the_window() {
    let (mut rt, sent) = app(NOTE, claude());
    let at = on_line(&rt, offset_of(&rt, "What should"));
    open_from_menu(&mut rt, at);
    let r = rect(&rt, "agent-window").expect("drawn");
    let (x, y) = (r[0] + r[2] + 40.0, r[1] + r[3] + 40.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(rt.state.agent_window.is_none());
    assert!(asks_sent(&sent).is_empty());
}

#[test]
fn send_asks_from_the_clicked_line_with_the_typed_text() {
    let (mut rt, sent) = app(NOTE, claude());
    let line = offset_of(&rt, "What should");
    let at = on_line(&rt, line);
    open_from_menu(&mut rt, at);
    typ(&mut rt, "  keep it to a carry-on ");
    press(&mut rt, Key::Enter);

    assert!(rt.state.agent_window.is_none(), "Send closes it");
    let a = asks_sent(&sent);
    assert_eq!(a.len(), 1);
    let t = texts(&a[0].2);
    assert_eq!(
        t.last().unwrap(),
        "keep it to a carry-on",
        "the request last"
    );
    assert!(
        t.contains(&format!("{LINE_LEAD}What should I pack?")),
        "the line goes along: {t:?}"
    );
    assert!(t[0].starts_with("I'm writing in a note"), "a new thread");
    // The answer is anchored on the clicked line, not where the caret was.
    let text = rt.state.notes.open().editor.doc.text.clone();
    assert!(
        text.contains(&format!("What should I pack?{}", crate::ask::MARK)),
        "{text}"
    );
    assert!(text.starts_with("Trip to Lisbon\n"), "first line untouched");
    assert!(shown(&rt, "answer:1/block"));
}

#[test]
fn the_send_button_sends_too() {
    let (mut rt, sent) = app(NOTE, claude());
    let at = on_line(&rt, offset_of(&rt, "Flights"));
    open_from_menu(&mut rt, at);
    typ(&mut rt, "which airline?");
    rt.click("agent-window-send");
    settle(&mut rt);
    let a = asks_sent(&sent);
    assert_eq!(a.len(), 1);
    assert_eq!(texts(&a[0].2).last().unwrap(), "which airline?");
    assert!(
        rt.state
            .notes
            .open()
            .editor
            .doc
            .text
            .contains(&format!("4th.{}", crate::ask::MARK))
    );
}

#[test]
fn empty_text_sends_nothing_and_keeps_the_window_open() {
    let (mut rt, sent) = app(NOTE, claude());
    let at = on_line(&rt, offset_of(&rt, "What should"));
    open_from_menu(&mut rt, at);
    press(&mut rt, Key::Enter);
    typ(&mut rt, "   ");
    press(&mut rt, Key::Enter);
    rt.click("agent-window-send");
    settle(&mut rt);
    assert!(asks_sent(&sent).is_empty());
    assert!(rt.state.agent_window.is_some(), "still open");
    assert!(rt.state.asks.answers.is_empty());
}

#[test]
fn right_click_on_an_answer_block_follows_up_in_its_session() {
    let (mut rt, sent) = app(NOTE, claude());
    answered(&mut rt);
    let first_thread = asks_sent(&sent)[0].1;
    // The block's head (the agent's name) has no menu of its own: the window opens at once.
    let head = rt.find("answer:1/agent").expect("the block's head");
    rclick(&mut rt, head);
    assert!(rt.popup_menu().is_none(), "no menu in the way");
    let w = rt.state.agent_window.clone().expect("open");
    assert_eq!(w.target, Target::Answer("answer:1".into()));
    assert!(shown(&rt, "agent-window-follow-up"));
    typ(&mut rt, "make the bars blue");
    press(&mut rt, Key::Enter);

    let a = asks_sent(&sent);
    assert_eq!(a.len(), 2);
    let (ask, thread, prompt) = &a[1];
    assert_eq!(ask, "answer:1", "the same block");
    assert_eq!(*thread, first_thread, "the same session");
    assert_eq!(texts(prompt), ["make the bars blue"]);
    assert_eq!(rt.state.asks.answers.len(), 1, "no new answer");
    assert!(rt.state.asks.answers["answer:1"].status.in_flight());
}

#[test]
fn right_click_on_the_answer_text_opens_the_window_for_that_answer() {
    let (mut rt, _) = app(NOTE, claude());
    answered(&mut rt);
    let body = rt.find("answer:1/body").expect("the answer's text");
    rclick(&mut rt, body);
    assert!(rt.popup_menu().is_none(), "no menu in the way");
    let w = rt.state.agent_window.clone().expect("open");
    assert_eq!(w.target, Target::Answer("answer:1".into()));
    assert_eq!(w.at, body);
}

#[test]
fn the_ask_line_of_an_answer_counts_as_that_answer() {
    let (mut rt, sent) = app(NOTE, claude());
    answered(&mut rt);
    let at = on_line(&rt, offset_of(&rt, "What should"));
    open_from_menu(&mut rt, at);
    let w = rt.state.agent_window.clone().expect("open");
    assert_eq!(w.target, Target::Answer("answer:1".into()));
    typ(&mut rt, "and for rain?");
    press(&mut rt, Key::Enter);
    let a = asks_sent(&sent);
    assert_eq!(a.last().map(|x| x.0.as_str()), Some("answer:1"));
    assert_eq!(
        rt.state
            .notes
            .open()
            .editor
            .doc
            .text
            .matches(crate::ask::MARK)
            .count(),
        1,
        "the answer isn't replaced"
    );
}

#[test]
fn with_no_agent_set_up_the_window_says_so() {
    let empty = Roster {
        agents: Vec::new(),
        default: String::new(),
    };
    let (mut rt, sent) = app(NOTE, empty);
    let at = on_line(&rt, offset_of(&rt, "What should"));
    rclick(&mut rt, at);
    let menu = rt.popup_menu().expect("the text's menu").clone();
    assert!(
        matches!(&menu.entries()[0], PopupEntry::Item(i) if i.title() == "Ask an Agent…"),
        "{:?}",
        menu.entries()
    );
    rt.resolve_popup(Some(ITEM)).expect("picked");
    settle(&mut rt);
    assert!(shown(&rt, "agent-window-no-agent"));
    assert!(!shown(&rt, FIELD), "no field to type in");
    assert!(!shown(&rt, "agent-window-send"));
    // Send can't ask either way.
    rt.update(|s, tx| {
        s.agent_text = rune::TextEdit::new("anything");
        assert!(!s.send_agent_window(tx));
    });
    assert!(asks_sent(&sent).is_empty());
    press(&mut rt, Key::Escape);
    assert!(rt.state.agent_window.is_none());
}

#[test]
fn send_does_nothing_once_another_note_is_open() {
    let (mut rt, sent) = app(NOTE, claude());
    let at = on_line(&rt, offset_of(&rt, "What should"));
    open_from_menu(&mut rt, at);
    rt.update(|s, tx| {
        s.agent_text = rune::TextEdit::new("hello");
        s.new_note();
        assert!(!s.send_agent_window(tx));
    });
    assert!(asks_sent(&sent).is_empty());
    assert!(rt.state.agent_window.is_none());
}

#[test]
fn with_item_keeps_the_menu_after_the_ask() {
    let menu = rune::PopupMenu::new()
        .item(rune::PopupItem::new("copy", "Copy"))
        .separator()
        .submenu(
            "More",
            rune::PopupMenu::new().item(rune::PopupItem::new("x", "X")),
        );
    let out = with_item(menu, "Gemini CLI", rune::PopupMenu::new());
    let e = out.entries();
    assert_eq!(e.len(), 6);
    assert!(matches!(&e[0], PopupEntry::Item(i) if i.title() == "Ask Gemini CLI…"));
    assert!(matches!(&e[1], PopupEntry::Submenu { title, .. } if title == "Commands"));
    assert!(matches!(e[2], PopupEntry::Separator));
    assert!(matches!(&e[3], PopupEntry::Item(i) if i.id() == "copy"));
    assert!(matches!(e[4], PopupEntry::Separator));
    assert!(matches!(&e[5], PopupEntry::Submenu { title, .. } if title == "More"));
    // An empty menu gets the ask and the commands alone.
    let alone = with_item(rune::PopupMenu::new(), "A", rune::PopupMenu::new());
    assert_eq!(alone.entries().len(), 2);
}

#[test]
fn asks_from_and_follow_up_refuse_empty_text_and_odd_offsets() {
    let sent: Sent = Rc::default();
    let rec = sent.clone();
    let mut asks = Asks::new(Box::new(move |_| Box::new(Rec(rec.clone()))));
    let mut ed = crate::editor::Editor::from_markdown("Café ☕ plans\n");
    let with = |at, text| crate::ask::AskFrom {
        at: Some(at),
        request: Some(crate::ask::Request::from(text)),
        ..Default::default()
    };
    assert!(!asks.ask_from(&mut ed, with(0, "  ")));
    assert!(!asks.follow_up("answer:9", "hello"), "no such answer");
    // An offset inside a character, or past the end, still finds the line.
    let inside = ed.doc.text.find('☕').unwrap() + 1;
    assert!(asks.ask_from(&mut ed, with(inside, "what time?")));
    assert!(!asks.follow_up("answer:1", " \n "), "empty follow-up");
    assert!(asks.follow_up("answer:1", "and tomorrow?"));
    let n = asks_sent(&sent).len();
    assert_eq!(n, 1, "the follow-up waits for the turn running");
    let mut ed2 = crate::editor::Editor::from_markdown("x\n");
    assert!(asks.ask_from(&mut ed2, with(999, "y")));
}

const CARD: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "chart", "components": [
  {"id": "root", "component": "Column", "children": ["title", "note"]},
  {"id": "title", "component": "Text", "text": "Bags by weight"},
  {"id": "note", "component": "Text", "variant": "caption", "text": "Bars in grey"}
]}}"#;

/// Answer `answer:1`'s agent shows `card` in it.
fn show(rt: &mut Runtime<State>, card: &str) {
    let card = card.to_owned();
    rt.update(move |s, _| {
        let thread = s.asks.answers["answer:1"].thread;
        let p = mm_ui::parse_text(&card, &mm_ui::Limits::V1).expect("a card");
        let owner = crate::agent_ui::agent_of(thread);
        // As the app's tool handler does: the name from settings, before showing.
        if let Some(name) = s.asks.settings_name_given("answer:1") {
            let name = name.to_owned();
            s.notes.open_mut().ui.ui.name_agent(&owner, &name);
        }
        s.notes
            .open_mut()
            .ui
            .show(&owner, "answer:1", &p)
            .expect("shown");
        s.asks.mark_ui("answer:1");
    });
    for _ in 0..6 {
        rt.update(|s, tx| {
            crate::poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn right_click_on_an_answers_inline_or_margin_card_asks_its_agent_to_change_it() {
    let (mut rt, sent) = app(NOTE, claude());
    answered(&mut rt);
    show(&mut rt, CARD);
    let margin = CARD.replace(
        r#""surfaceId": "chart","#,
        r#""surfaceId": "side", "metadata": {"extensions": {"mindmirror": {"slot": "margin"}}},"#,
    );
    show(&mut rt, &margin);
    for (key, card) in [("ui/chart", "chart"), ("ui/side", "side")] {
        let at = rt.find(key).unwrap_or_else(|| panic!("{key} drawn"));
        rclick(&mut rt, at);
        rt.resolve_popup(Some(ITEM)).expect("the card's menu");
        settle(&mut rt);
        let w = rt
            .state
            .agent_window
            .clone()
            .unwrap_or_else(|| panic!("{key}"));
        assert_eq!(w.target, Target::Card(card.into()), "{key}");
        press(&mut rt, Key::Escape);
        assert!(rt.state.agent_window.is_none());
    }
    let at = rt.find("ui/chart").expect("drawn");
    rclick(&mut rt, at);
    rt.resolve_popup(Some(ITEM)).expect("the card's menu");
    settle(&mut rt);
    typ(&mut rt, "make the bars blue");
    press(&mut rt, Key::Enter);
    let a = asks_sent(&sent);
    assert_eq!(a.last().map(|x| x.0.as_str()), Some("answer:1"));
    let t = texts(&a.last().unwrap().2);
    assert_eq!(t.len(), 2, "{t:?}");
    assert!(
        t[0].starts_with(crate::ask::CARD_LEAD) && t[0].contains("\"surfaceId\":\"chart\""),
        "it's told which card, and how it is now: {}",
        t[0]
    );
    assert_eq!(t[1], "make the bars blue");
}

#[test]
fn a_line_that_mentions_an_agent_asks_that_agent() {
    let roster = Roster {
        agents: vec![
            RosterAgent::new("claude-code", "Claude Code"),
            RosterAgent::new("gemini", "Gemini CLI"),
        ],
        default: "claude-code".into(),
    };
    let md = "Trip\n\n[@Gemini CLI](mindmirror:agent/gemini) weather in Lisbon\n";
    let (mut rt, sent) = app(md, roster);
    let named: Sent = Rc::default();
    let rec = named.clone();
    rt.update(move |s, _| {
        s.asks.named = Some(Box::new(move |_, _| Box::new(Rec(rec.clone()))));
    });
    let at = on_line(&rt, offset_of(&rt, "weather") - 1);
    open_from_menu(&mut rt, at);
    assert_eq!(
        rt.state
            .window_agent(&rt.state.agent_window.clone().unwrap().target)
            .as_deref(),
        Some("Gemini CLI")
    );
    typ(&mut rt, "and on Sunday?");
    press(&mut rt, Key::Enter);
    assert!(asks_sent(&sent).is_empty(), "not the default agent");
    let a = asks_sent(&named);
    assert_eq!(a.len(), 1);
    assert_eq!(texts(&a[0].2).last().unwrap(), "and on Sunday?");
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Gemini CLI");
}

#[test]
fn a_cards_context_menu_still_offers_the_follow_up() {
    let (mut rt, _) = app(NOTE, claude());
    answered(&mut rt);
    show(
        &mut rt,
        r#"{"version": "1.0", "createSurface": {"surfaceId": "menu", "components": [
  {"id": "root", "component": "ContextMenu", "child": "t", "action": {"event": {"name": "m"}},
   "items": [{"label": "Remove", "value": "remove"}]},
  {"id": "t", "component": "Text", "text": "Bags by weight"}
]}}"#,
    );
    let at = rt.find("ui/menu").expect("drawn");
    rclick(&mut rt, at);
    assert!(rt.state.agent_window.is_none(), "the menu opens first");
    let menu = rt.popup_menu().expect("mindmirror's pop-up opens").clone();
    assert!(
        matches!(&menu.entries()[0], PopupEntry::Item(i) if i.id() == "mindmirror:ask" && i.title() == "Ask Claude Code\u{2026}"),
        "the follow-up comes first, named as in settings: {:?}",
        menu.entries()
    );
    rt.resolve_popup(Some("mindmirror:ask")).expect("picked");
    for _ in 0..6 {
        rt.update(|s, tx| {
            crate::poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
    }
    let w = rt.state.agent_window.clone().expect("the window opens");
    assert_eq!(w.target, Target::Card("menu".into()));
}

#[test]
fn a_cards_follow_up_is_named_as_in_settings_whatever_the_agent_calls_itself() {
    let (mut rt, _) = app(NOTE, claude());
    answered(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Agent {
            name: "mindmirror".into(),
        })
    });
    assert_eq!(
        rt.state.asks.settings_name_given("answer:1"),
        Some("Claude Code")
    );
}

/// The window's surface: glass by default, a solid card with Reduce Transparency or Increase
/// Contrast on, so the note's text can't show through behind its labels.
#[test]
fn reduce_transparency_and_increase_contrast_make_the_window_solid() {
    let fill = |reduce: bool, contrast: bool| {
        let (mut rt, _) = app(NOTE, claude());
        rt.set_system_reduced_transparency(reduce);
        rt.set_system_increased_contrast(contrast);
        rt.update(|s, tx| {
            s.open_agent_window(PointerPress { x: 200.0, y: 120.0 }, Target::Line(0), tx)
        });
        settle(&mut rt);
        let w = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("agent-window"))
            .expect("the window is open");
        (w.fill, w.backdrop_blur)
    };
    let (glass, blur) = fill(false, false);
    assert!(glass.a < 0.9, "glass is translucent: {glass:?}");
    assert!(blur > 0.0, "glass blurs the note under it");
    for (reduce, contrast) in [(true, false), (false, true), (true, true)] {
        let (solid, blur) = fill(reduce, contrast);
        assert!(
            solid.a > 0.99,
            "solid with reduce {reduce}, contrast {contrast}: {solid:?}"
        );
        assert_eq!(blur, 0.0, "nothing to blur under a solid card");
    }
}

/// Send's white text reads at 4.5:1 or more on its fill, in light and dark.
#[test]
fn send_reads_clearly_in_light_and_dark() {
    // Rune's colours are linear sRGB already.
    fn luminance(c: rune::Color) -> f32 {
        0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
    }
    for dark in [false, true] {
        let fill = send_fill(dark);
        let ratio = (1.0 + 0.05) / (luminance(fill) + 0.05);
        assert!(ratio >= 4.5, "dark {dark}: white on Send is {ratio:.2}:1");
    }
}

/// [`app`] with the window's own keys and the caret in the note, as after a click there.
fn keyed_app() -> (Runtime<State>, Sent) {
    let (mut rt, sent) = app(NOTE, claude());
    rt.on_key = Some(crate::on_key);
    let (x, y) = on_line(&rt, 0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    (rt, sent)
}

/// ⇧⌘Return, as a Mac sends it.
fn window_key(rt: &mut Runtime<State>) {
    let mods = Mods {
        shift: true,
        ..test_support::cmd()
    };
    test_support::key(rt, Key::Enter, mods, 30);
}

#[test]
fn the_key_opens_the_window_for_the_carets_line_and_closes_it() {
    let (mut rt, sent) = keyed_app();
    let end = offset_of(&rt, "pack?") + "pack?".len();
    rt.state.notes.open_mut().editor.doc.set_caret(end);
    settle(&mut rt);
    let line = on_line(&rt, offset_of(&rt, "What should"));
    let text = rt.state.notes.open().editor.doc.text.clone();
    window_key(&mut rt);
    let w = rect(&rt, "agent-window").expect("the window opens");
    assert!(
        w[1] > line.1 && w[1] < line.1 + 40.0,
        "just under the caret's line: {w:?}, line at {line:?}"
    );
    typ(&mut rt, "Keep it to a carry-on");
    // Pressed again, it closes: nothing is asked and the note is as it was.
    window_key(&mut rt);
    assert!(!shown(&rt, "agent-window"));
    assert!(asks_sent(&sent).is_empty());
    assert_eq!(rt.state.notes.open().editor.doc.text, text);
    assert!(rt.state.notes.open().editor.doc.focused, "back in the note");

    window_key(&mut rt);
    typ(&mut rt, "Keep it to a carry-on");
    press(&mut rt, Key::Enter);
    let asks = asks_sent(&sent);
    assert_eq!(asks.len(), 1);
    let said = texts(&asks[0].2);
    assert!(said.iter().any(|t| t.contains("What should I pack?")));
    assert_eq!(said.last().unwrap(), "Keep it to a carry-on");
}

#[test]
fn the_key_works_from_history_recently_deleted_and_the_list() {
    let (mut rt, _) = keyed_app();
    test_support::key(&mut rt, Key::Command('y'), test_support::cmd(), 30);
    assert!(rt.state.history_view.is_some());
    window_key(&mut rt);
    assert!(rt.state.history_view.is_none(), "back to the note");
    assert!(shown(&rt, "agent-window"));
    press(&mut rt, Key::Escape);

    rt.state.trash.shown = true;
    rt.state.notes.open_mut().editor.doc.focused = false;
    settle(&mut rt);
    window_key(&mut rt);
    assert!(!rt.state.trash.shown);
    assert!(shown(&rt, "agent-window"));
    press(&mut rt, Key::Escape);

    // From the list, with no caret showing in the note.
    let (mut rt, _) = keyed_app();
    rt.state.sidebar = true;
    rt.state.notes.open_mut().editor.doc.focused = false;
    settle(&mut rt);
    rt.focus_by_role_in("list", "option", "Trip to Lisbon");
    settle(&mut rt);
    window_key(&mut rt);
    let title = on_line(&rt, 0);
    let w = rect(&rt, "agent-window").expect("opens under the caret's line");
    assert!(w[1] > title.1 && w[1] < title.1 + 60.0, "{w:?}, {title:?}");
}

#[test]
fn the_key_leaves_settings_alone() {
    let (mut rt, _) = keyed_app();
    test_support::key(&mut rt, Key::Command(','), test_support::cmd(), 30);
    assert!(rt.state.prefs.open);
    window_key(&mut rt);
    assert!(rt.state.prefs.open && rt.state.agent_window.is_none());
}

#[test]
fn the_edit_menu_and_the_texts_menu_show_the_key() {
    let want: rune::Shortcut = KEYS.parse().unwrap();
    let items = crate::menus::edit_menu();
    assert_eq!(items[0].title(), "Ask Agent…");
    assert_eq!(
        items[0].location(),
        &rune::MenuLocation::Named("Edit".into())
    );
    assert_eq!(items[0].key_equivalent_shortcut(), Some(&want));
    let menu = with_item(PopupMenu::new(), "Claude Code", PopupMenu::new());
    let PopupEntry::Item(ask) = &menu.entries()[0] else {
        panic!("Ask comes first");
    };
    assert_eq!(ask.key_equivalent_shortcut(), Some(&want));
}

#[test]
fn the_key_scrolls_a_line_out_of_view_back_first() {
    let long: String = (0..120).map(|i| format!("Line {i}\n")).collect();
    let (mut rt, _) = app(&long, claude());
    rt.on_key = Some(crate::on_key);
    let page = rect(&rt, PAGE).expect("the page");
    for (at, away) in [("Line 1\n", 2000.0), ("Line 110", 0.0)] {
        let at = offset_of(&rt, at);
        rt.state.notes.open_mut().editor.doc.set_caret(at);
        settle(&mut rt);
        rt.update(move |_, tx| tx.scroll_to_instant(PAGE, 0.0, away));
        settle(&mut rt);
        let out = on_line(&rt, at).1;
        assert!(
            out < page[1] || out > page[1] + page[3],
            "out of view: {out}"
        );

        window_key(&mut rt);
        let line = on_line(&rt, at).1;
        assert!(
            line > page[1] && line < page[1] + page[3],
            "in view again: {line}"
        );
        let w = rect(&rt, "agent-window").expect("the window opens");
        assert!(w[1] > line && w[1] < line + 40.0, "under it: {w:?}, {line}");
        press(&mut rt, Key::Escape);
    }
}
