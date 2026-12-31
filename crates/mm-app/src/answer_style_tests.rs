//! How the agent answers, headless: when the icon shows, what the menu and the commands choose,
//! what an agent is told for it, and what a note remembers.

use std::rc::Rc;

use mm_acp::StopReason;
use mm_mcp::tools::UI_GUIDE;
use rune::{Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::ask::{FromAgent, LINE_LEAD, NullLink, ToAgent};
use crate::mention::{Roster, RosterAgent};
use crate::notes::Notes;
use crate::state::Disk;
use crate::test_support::{self, Rec, Sent, app_window, texts};

/// `md` open and focused, the caret at its end; Claude Code as the agent.
fn app(md: &str) -> (Runtime<State>, Sent) {
    let sent: Sent = Rc::default();
    let rec = sent.clone();
    let mut notes = Notes::from_markdown(&[md, "Another note?"]);
    let doc = &mut notes.open_mut().editor.doc;
    doc.focused = true;
    doc.set_caret(doc.text.len());
    let roster = Roster {
        agents: vec![RosterAgent::new("claude-code", "Claude Code")],
        default: "claude-code".into(),
    };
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
    test_support::settle(rt, 40);
}

fn cmd_return(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: test_support::cmd(),
    });
    settle(rt);
}

fn typ(rt: &mut Runtime<State>, s: &str) {
    test_support::typ(rt, s, 1);
    settle(rt);
}

fn text(rt: &Runtime<State>) -> String {
    let doc = &rt.state.notes.open().editor.doc;
    doc.text.replace(crate::ask::MARK, "")
}

/// Each ask's texts, as they went to the agent.
fn asks(sent: &Sent) -> Vec<Vec<String>> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Ask { prompt, .. } => Some(texts(prompt)),
            _ => None,
        })
        .collect()
}

fn answered(rt: &mut Runtime<State>, id: &str) {
    let id = id.to_owned();
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: id.clone(),
            chunk: "Here you go.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: id,
            stop: StopReason::EndTurn,
        });
    });
    settle(rt);
}

fn choose(rt: &mut Runtime<State>, style: &str) {
    rt.click(KEY);
    settle(rt);
    assert!(rt.find(KEY).is_some(), "the menu has its icon to hang from");
    rt.resolve_popup(Some(style)).expect("picked");
    settle(rt);
}

/// The icon's opacity at rest, or `None` when it isn't there.
fn shows(md: &str) -> Option<f32> {
    let (rt, _) = app(md);
    rest(&rt.state, rt.state.notes.open().editor.doc.focus)
}

fn says(prompt: &[String], style: AnswerStyle) -> bool {
    prompt.iter().any(|t| Some(t.as_str()) == style.prompt())
}

#[test]
fn the_icon_shows_on_an_ask_and_only_on_hover_elsewhere() {
    assert_eq!(shows("Trip\n\nWhat should I pack?"), Some(0.6));
    assert_eq!(shows("Trip\n\nFlights on the 4th."), Some(0.0));
    assert_eq!(shows(""), None);

    let (mut rt, _) = app("Plan it with ");
    let at = |s: &State| rest(s, s.notes.open().editor.doc.focus);
    assert_eq!(at(&rt.state), Some(0.0));
    rt.update(|s, _| {
        let id = crate::mention::pill_id(Kind::Agent, "claude-code");
        s.notes
            .open_mut()
            .editor
            .doc
            .insert_pill(id, "@Claude Code");
    });
    assert_eq!(at(&rt.state), Some(0.6), "it names an agent");

    // Asked: nothing while the answer comes in, then only for the pointer.
    cmd_return(&mut rt);
    assert_eq!(at(&rt.state), None);
    answered(&mut rt, "answer:1");
    assert_eq!(at(&rt.state), Some(0.0));
}

#[test]
fn the_icon_takes_no_room_and_leaves_with_the_focus() {
    let (mut rt, _) = app("What should I pack?\nSocks");
    // The middle of the note's field, which moves when the field grows.
    let with = rt.find("note");
    assert!(rt.find(KEY).is_some());
    let e = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(KEY))
        .expect("the icon");
    assert_eq!(e.role, "button");
    assert_eq!(e.label.as_deref(), Some("Answers: Auto"));
    assert!(e.help.is_some_and(|h| h.contains("/text")), "a tooltip");

    rt.update(|s, _| s.notes.open_mut().editor.doc.focused = false);
    settle(&mut rt);
    assert!(rt.find(KEY).is_none());
    assert_eq!(rt.find("note"), with, "the text doesn't move");
}

#[test]
fn text_only_goes_with_the_ask_without_the_guide_until_an_ask_may_use_it() {
    let (mut rt, sent) = app("What should I pack?");
    choose(&mut rt, "text");
    assert!(rt.state.notes.open().editor.doc.focused, "back to writing");
    cmd_return(&mut rt);
    let first = asks(&sent).remove(0);
    assert!(says(&first, AnswerStyle::Text), "{first:?}");
    assert!(!first.iter().any(|t| t == UI_GUIDE), "{first:?}");
    assert_eq!(first.last().unwrap(), "What should I pack?");
    assert!(rt.state.asks.text_only("answer:1"));
    answered(&mut rt, "answer:1");
    assert!(!rt.state.asks.text_only("answer:1"), "only while it runs");

    // A follow-up in text again: still no guide.
    rt.update(|s, _| {
        assert!(s.follow_up_answer("answer:1", "And shoes?", s.answer_style()));
    });
    answered(&mut rt, "answer:1");
    // Then a rich one, in the same conversation: the guide comes along now, once.
    rt.update(|s, _| {
        s.set_answer_style(AnswerStyle::Rich);
        assert!(s.follow_up_answer("answer:1", "As a list", s.answer_style()));
    });
    answered(&mut rt, "answer:1");
    rt.update(|s, _| {
        s.set_answer_style(AnswerStyle::Auto);
        assert!(s.follow_up_answer("answer:1", "Thanks", s.answer_style()));
    });
    let all = asks(&sent);
    assert!(says(&all[1], AnswerStyle::Text) && !all[1].iter().any(|t| t == UI_GUIDE));
    assert!(says(&all[2], AnswerStyle::Rich) && all[2].iter().any(|t| t == UI_GUIDE));
    assert!(!rt.state.asks.text_only("answer:1"));
    assert_eq!(all[3], ["Thanks"], "Auto adds nothing");
}

#[test]
fn trying_again_keeps_the_answer_in_text() {
    let (mut rt, _) = app("What should I pack?");
    choose(&mut rt, "text");
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.stop("answer:1");
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::Cancelled,
        });
        s.set_answer_style(AnswerStyle::Auto);
        assert!(s.asks.retry("answer:1"));
    });
    assert!(rt.state.asks.text_only("answer:1"), "it asks the same");
}

#[test]
fn commands_choose_and_ask_what_is_on_their_line() {
    // Words after it are the question, and stay in the note.
    let (mut rt, sent) = app("Trip\n");
    typ(&mut rt, "\n/rich what should I pack");
    test_support::key(&mut rt, Key::Enter, Mods::default(), 40);
    assert_eq!(text(&rt), "Trip\nwhat should I pack");
    assert_eq!(rt.state.answer_style(), AnswerStyle::Rich);
    let first = asks(&sent).remove(0);
    assert!(says(&first, AnswerStyle::Rich));
    assert_eq!(first.last().unwrap(), "what should I pack");

    // After the question, Tab runs it on the line.
    let (mut rt, sent) = app("What should I pack");
    typ(&mut rt, " /text");
    test_support::key(&mut rt, Key::Tab, Mods::default(), 40);
    assert_eq!(text(&rt), "What should I pack");
    assert!(says(&asks(&sent)[0], AnswerStyle::Text));

    // Alone it only chooses, and the icon says so; /auto goes back.
    let (mut rt, sent) = app("Trip\n");
    typ(&mut rt, "\n/text");
    cmd_return(&mut rt);
    assert_eq!(text(&rt), "Trip\n");
    assert!(asks(&sent).is_empty());
    assert_eq!(rt.state.answer_style(), AnswerStyle::Text);
    assert!(rt.find(KEY).is_some(), "an empty line shows a choice made");
    typ(&mut rt, "/auto");
    cmd_return(&mut rt);
    assert_eq!(rt.state.answer_style(), AnswerStyle::Auto);
}

#[test]
fn a_built_in_command_makes_what_it_makes_whatever_the_choice() {
    let (mut rt, sent) = app("Sales were 3, 5 and 8");
    rt.update(|s, _| s.set_answer_style(AnswerStyle::Text));
    typ(&mut rt, " /chart");
    test_support::key(&mut rt, Key::Tab, Mods::default(), 40);
    let first = asks(&sent).remove(0);
    assert!(!says(&first, AnswerStyle::Text), "{first:?}");
    assert!(first.iter().any(|t| t == UI_GUIDE));
    assert!(!rt.state.asks.text_only("answer:1"));
    assert_eq!(rt.state.answer_style(), AnswerStyle::Text, "still chosen");
}

#[test]
fn the_agent_window_follows_and_shows_the_choice() {
    let (mut rt, sent) = app("What should I pack?");
    rt.update(|s, tx| s.open_hung_window(Target::Line(0), tx));
    settle(&mut rt);
    assert!(rt.find("agent-window-style").is_none(), "nothing for Auto");
    typ(&mut rt, "/text for the hills");
    test_support::key(&mut rt, Key::Enter, Mods::default(), 40);
    let first = asks(&sent).remove(0);
    assert!(says(&first, AnswerStyle::Text));
    assert!(first.iter().any(|t| t.starts_with(LINE_LEAD)));
    assert_eq!(first.last().unwrap(), "for the hills");

    rt.update(|s, tx| s.open_hung_window(Target::Answer("answer:1".into()), tx));
    settle(&mut rt);
    rt.click("agent-window-style");
    settle(&mut rt);
    rt.resolve_popup(Some("auto")).expect("picked");
    settle(&mut rt);
    assert!(rt.state.agent_window.is_some(), "the window stays");
    assert_eq!(rt.state.answer_style(), AnswerStyle::Auto);
}

#[test]
fn a_choice_is_the_notes_and_its_history_keeps_it() {
    let (mut rt, _) = app("What should I pack?");
    let open = rt.state.notes.open_id();
    let other = rt
        .state
        .notes
        .iter()
        .map(|n| n.id)
        .find(|id| *id != open)
        .unwrap();
    rt.update(|s, _| {
        s.set_answer_style(AnswerStyle::Rich);
        s.set_answer_style(AnswerStyle::Text);
        s.set_answer_style(AnswerStyle::Text);
    });
    let events = rt.state.history.pending(open).to_vec();
    assert_eq!(events.len(), 2, "one for each change");
    assert_eq!(kept(&events), AnswerStyle::Text);
    assert!(crate::history::entries(&events).is_empty(), "not an ask");
    assert!(!rt.state.answer_styles.contains_key(&other));

    // The next run reads it back, and a choice made since wins.
    rt.update(|s, _| {
        s.answer_styles.clear();
        s.recall_answer_style(&events);
        assert_eq!(s.answer_style(), AnswerStyle::Text);
        s.set_answer_style(AnswerStyle::Auto);
        s.recall_answer_style(&events);
        assert_eq!(s.answer_style(), AnswerStyle::Auto);
    });

    // A history changed by hand, or by a newer version, chooses nothing it can't.
    let odd = |v: serde_json::Value| HistoryEvent::new(KIND, v);
    assert_eq!(
        kept(&[odd(json!({"answers": "opera"})), odd(json!(3))]),
        AnswerStyle::Auto
    );
}

#[test]
fn a_card_to_change_ignores_text_only() {
    let mut asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    let mut ed = crate::editor::Editor::from_markdown("The budget");
    let card = |only| crate::ask::CardAsk {
        surface: "budget".into(),
        pill: None,
        json: "{}".into(),
        made_by: None,
        only,
    };
    asks.style = AnswerStyle::Text;
    let mut text_only = |only: bool| {
        let cards = [card(only)];
        assert!(asks.ask_from(
            &mut ed,
            crate::ask::AskFrom {
                cards: &cards,
                ..Default::default()
            }
        ));
        let id = asks.answer_on_line(&ed, 0).expect("asked");
        let text_only = asks.text_only(&id);
        asks.stop(&id);
        asks.receive(FromAgent::Done {
            ask: id,
            stop: StopReason::Cancelled,
        });
        text_only
    };
    assert!(!text_only(true));
    assert!(text_only(false));
}

/// A window on the notes folder `dir`, which has one note, with a new empty one open and a
/// choice made in it.
fn chosen_in_an_empty_note(dir: &std::path::Path) -> State {
    std::fs::write(dir.join("Groceries.md"), "Groceries\n").unwrap();
    let mut s = State {
        disk: Disk::Closed {
            root: dir.to_owned(),
            named: true,
        },
        ..State::default()
    };
    s.prefs.root = Some(dir.to_owned());
    s.prefs.manages_folder = true;
    assert!(s.open_disk());
    s.new_note();
    s.set_answer_style(AnswerStyle::Text);
    s
}

fn titles(s: &State) -> Vec<String> {
    s.notes.iter().map(|n| n.title()).collect()
}

#[test]
fn an_empty_note_with_a_choice_is_deleted_like_any_other() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = chosen_in_an_empty_note(dir.path());
    let id = s.notes.open_id();
    assert!(!s.history_waits(id));
    assert!(s.delete_note(id), "{:?}", s.status.map(|st| st.text));
    assert_eq!(titles(&s), ["Groceries"]);
}

#[test]
fn a_choice_in_an_empty_note_holds_up_no_other_folder_and_stays_behind() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(b.path().join("Work.md"), "Work\n").unwrap();
    let mut s = chosen_in_an_empty_note(a.path());
    s.set_notes_folder(Some(b.path().to_owned()));
    assert!(s.open_disk(), "the folder changed");
    assert_eq!(titles(&s), ["Work"]);
    // The new folder's notes start with ids the old ones had.
    assert!(s.answer_styles.is_empty());
    assert!(s.history.unwritten.values().all(Vec::is_empty));
}

#[test]
fn a_choice_in_an_empty_note_holds_up_no_sync_with_icloud() {
    let (home, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let drive = mm_icloud::drive_folder(home.path());
    std::fs::create_dir_all(&drive).unwrap();
    let mut s = chosen_in_an_empty_note(local.path());
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.icloud = mm_icloud::Status::Ready(drive.clone());
    s.sync_with_icloud();
    let target = mm_icloud::notes_folder(&drive);
    assert_eq!(
        s.prefs.root.as_deref(),
        Some(target.as_path()),
        "{:?}",
        s.prefs.icloud_note
    );
    assert!(target.join("Groceries.md").is_file());
    assert!(s.answer_styles.is_empty());
}

#[test]
fn a_choice_is_written_once_the_note_has_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = chosen_in_an_empty_note(dir.path());
    let id = s.notes.open_id();
    s.notes.open_mut().editor.doc.insert("What should I pack?");
    assert!(s.history_waits(id), "it has something to be kept beside");
    let now = std::time::Instant::now();
    s.sync(now);
    s.save(now, true);
    s.record_history(now);
    assert!(s.history.pending(id).is_empty(), "written");

    let mut again = State {
        asks: Asks::new(Box::new(|_| Box::new(NullLink))),
        disk: Disk::Closed {
            root: dir.path().to_owned(),
            named: true,
        },
        ..State::default()
    };
    assert!(again.open_disk());
    let note = again
        .notes
        .iter()
        .find(|n| n.title().starts_with("What"))
        .map(|n| n.id)
        .expect("saved");
    again.notes.select(note);
    assert!(again.asks.answers.is_empty() && again.ask());
    assert_eq!(again.answer_style(), AnswerStyle::Text, "read back to ask");
}
