//! The ask flow headless through `rune::Runtime` with a link that records what it was sent. The
//! helpers here are shared by the test files beside this one: the real bridge (`bridge_tests.rs`),
//! permission cards (`permission_tests.rs`) and the ✓ menu (`keep_menu_tests.rs`).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mm_acp::{PromptBlock, StopReason};
use rune::{Key, Mods, Runtime};

use super::asking::install_skill;
use super::link::{self, AcpLink, Connector, Outbox};
use super::permit::{DETAIL_MAX, card_text, is_long, repeat_key};
use super::*;
use crate::State;
use crate::editor::Editor;
use crate::test_support::{self, Rec, Sent, app_window};

// ---------------------------------------------------------------------------------------------
// The app, headless, with a recording link
// ---------------------------------------------------------------------------------------------

fn app(md: &str) -> (Runtime<State>, Sent) {
    let sent: Sent = Rc::default();
    let s2 = sent.clone();
    let mut notes = crate::notes::Notes::from_markdown(&[md]);
    notes.open_mut().editor.doc.focused = true;
    let mut asks = Asks::new(Box::new(move |_| Box::new(Rec(s2.clone()))));
    // Permission cards: Full access would allow them without one.
    asks.default_access = Access::Supervised;
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    let mut rt = app_window(state, (900.0, 900.0), 2.0);
    settle(&mut rt);
    (rt, sent)
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 10);
}

fn key(rt: &mut Runtime<State>, k: Key, mods: Mods) {
    test_support::key(rt, k, mods, 10);
}

fn cmd_return(rt: &mut Runtime<State>) {
    key(
        rt,
        Key::Enter,
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
}

fn undo(rt: &mut Runtime<State>) {
    key(
        rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
}

fn typ(rt: &mut Runtime<State>, s: &str) {
    test_support::typ(rt, s, 10);
}

fn caret_to(rt: &mut Runtime<State>, at: usize) {
    rt.update(|s, _| s.notes.open_mut().editor.doc.set_caret(at));
    settle(rt);
}

fn caret_after(rt: &mut Runtime<State>, needle: &str) {
    let at = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .text
        .find(needle)
        .expect("needle")
        + needle.len();
    caret_to(rt, at);
}

fn agent_says(rt: &mut Runtime<State>, msg: FromAgent) {
    rt.update(move |s, _| s.asks.receive(msg));
    settle(rt);
}

fn text(rt: &mut Runtime<State>, ask: &str, chunk: &str) {
    agent_says(
        rt,
        FromAgent::Text {
            ask: ask.into(),
            chunk: chunk.into(),
        },
    );
}

fn done(rt: &mut Runtime<State>, ask: &str) {
    agent_says(
        rt,
        FromAgent::Done {
            ask: ask.into(),
            stop: StopReason::EndTurn,
        },
    );
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

fn asks_sent(sent: &Sent) -> Vec<(AskId, ThreadId, Vec<PromptBlock>)> {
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

fn cancels(sent: &Sent) -> Vec<AskId> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Cancel { ask } => Some(ask.clone()),
            _ => None,
        })
        .collect()
}

fn last_text(p: &[PromptBlock]) -> String {
    match p.last() {
        Some(PromptBlock::Text(t)) => t.clone(),
        other => panic!("prompt ends with {other:?}"),
    }
}

fn status(rt: &Runtime<State>, id: &str) -> Status {
    rt.state.asks.answers[id].status.clone()
}

fn height(rt: &Runtime<State>, key: &str) -> f32 {
    rt.presented(key)
        .unwrap_or_else(|| panic!("{key} is not on screen"))
        .0[3]
}

const NOTE: &str = "Trip\nWhat should I pack?\nAfter";

#[test]
fn cmd_return_asks_with_the_line_and_marks_it() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);

    let asks = asks_sent(&sent);
    assert_eq!(asks.len(), 1, "one ask went to the agent");
    let (id, _, prompt) = &asks[0];
    assert_eq!(id, "answer:1");
    assert_eq!(last_text(prompt), "What should I pack?");
    assert!(
        matches!(&prompt[0], PromptBlock::Text(t) if t.contains("mindmirror")),
        "the first turn says where the answer goes: {prompt:?}"
    );

    // The anchor sits at the end of the line, the line dims, the block is under it.
    let line_end = rt.state.notes.open().editor.doc.text.find("?").unwrap() + 1;
    let pills: Vec<_> = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .pills()
        .map(|(r, id)| (r, id.to_owned()))
        .collect();
    assert_eq!(
        pills,
        vec![(line_end..line_end + MARK.len(), "answer:1".to_owned())]
    );
    let start = rt.state.notes.open().editor.doc.text.find("What").unwrap();
    assert_eq!(
        rt.state.asks.dimmed(&rt.state.notes.open().editor),
        vec![start..line_end]
    );
    assert!(rt.find("answer:1/block").is_some(), "the block is drawn");
    assert_eq!(status(&rt, "answer:1"), Status::Waiting);
    // ⌘Return added no line, and the file never sees the anchor.
    assert_eq!(md(&rt), "Trip\nWhat should I pack?\nAfter\n");
}

#[test]
fn a_selection_goes_along_as_context() {
    let (mut rt, sent) = app("- [ ] milk\n- [x] eggs\nTurn this into a shopping list");
    let end = rt.state.notes.open().editor.doc.text.len();
    rt.update(move |s, _| s.notes.open_mut().editor.doc.set_selection(0, end));
    settle(&mut rt);
    cmd_return(&mut rt);
    let (_, _, prompt) = &asks_sent(&sent)[0];
    assert_eq!(last_text(prompt), "Turn this into a shopping list");
    let context = prompt
        .iter()
        .find_map(|b| match b {
            PromptBlock::Text(t) if t.starts_with("The text I selected") => Some(t.clone()),
            _ => None,
        })
        .expect("the selection is in the prompt");
    assert!(
        context.contains("[ ] milk") && context.contains("[x] eggs"),
        "{context}"
    );
}

#[test]
fn an_empty_line_asks_nothing_and_adds_no_line() {
    let (mut rt, sent) = app("Trip\n\nAfter");
    caret_to(&mut rt, 5);
    cmd_return(&mut rt);
    assert!(sent.borrow().is_empty());
    assert_eq!(md(&rt), "Trip\n\nAfter\n");
}

#[test]
fn the_answer_streams_into_the_block_and_pushes_the_note_down() {
    let (mut rt, _) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    let waiting = height(&rt, "answer:1/block");
    assert!(
        rt.find("answer:1/activity").is_some(),
        "Thinking… shows first"
    );
    agent_says(
        &mut rt,
        FromAgent::Activity {
            ask: "answer:1".into(),
            title: "Read notes.md".into(),
        },
    );
    assert_eq!(
        rt.state.asks.answers["answer:1"].activity.as_deref(),
        Some("Read notes.md")
    );

    text(&mut rt, "answer:1", "Layers and ");
    assert_eq!(status(&rt, "answer:1"), Status::Streaming);
    assert!(rt.find("answer:1/stop").is_some(), "Stop while it streams");
    assert!(rt.find("answer:1/keep").is_none(), "no Keep until it ends");
    let one = height(&rt, "answer:1/block");
    text(
        &mut rt,
        "answer:1",
        "a rain jacket.\n\n- Shoes\n- Umbrella\n- Sweater",
    );
    let more = height(&rt, "answer:1/block");
    assert!(more > one && one >= waiting - 1.0, "{waiting} {one} {more}");
    assert_eq!(
        rt.state.asks.answers["answer:1"].body,
        "Layers and a rain jacket.\n\n- Shoes\n- Umbrella\n- Sweater"
    );
    // The line after the ask sits below the block.
    let block = rt.presented("answer:1/block").unwrap().0;
    assert!(block[1] > 0.0);

    done(&mut rt, "answer:1");
    assert_eq!(status(&rt, "answer:1"), Status::Done);
    assert!(rt.find("answer:1/keep").is_some());
}

#[test]
fn keep_writes_the_answer_as_note_text_and_undo_brings_the_block_back() {
    let (mut rt, _) = app("# Trip\n- [ ] book flights\nWhat should I pack?\nAfter");
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    text(
        &mut rt,
        "answer:1",
        "Pack **layers**.\n\n- Shoes\n- Umbrella\n- [ ] Charger\n",
    );
    done(&mut rt, "answer:1");
    let before = md(&rt);

    rt.click("answer:1/keep");
    settle(&mut rt);
    assert_eq!(
        md(&rt),
        "# Trip\n- [ ] book flights\nPack **layers**.\n\n- Shoes\n- Umbrella\n- [ ] Charger\nAfter\n"
    );
    assert!(rt.find("answer:1/block").is_none(), "the block is gone");
    assert!(
        rt.state
            .asks
            .dimmed(&rt.state.notes.open().editor)
            .is_empty(),
        "the ask line isn't dim any more"
    );
    // The kept task got a number of its own.
    let tasks: Vec<String> = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .pills()
        .map(|(_, id)| id.to_owned())
        .collect();
    assert_eq!(
        tasks,
        vec!["task:1:open".to_owned(), "task:2:open".to_owned()]
    );

    undo(&mut rt);
    assert_eq!(md(&rt), before, "one undo takes the whole Keep back");
    assert!(rt.find("answer:1/block").is_some(), "and the block with it");
}

#[test]
fn keep_under_a_heading_or_list_line_starts_a_plain_paragraph() {
    let (mut rt, _) = app("## Ideas for the weekend");
    caret_after(&mut rt, "weekend");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Go to Porto.");
    done(&mut rt, "answer:1");
    rt.click("answer:1/keep");
    settle(&mut rt);
    assert_eq!(md(&rt), "## Ideas for the weekend\nGo to Porto.\n");
}

#[test]
fn discard_removes_the_block_and_undo_restores_it() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    let note = md(&rt);

    rt.click("answer:1/discard");
    settle(&mut rt);
    assert!(rt.find("answer:1/block").is_none());
    assert_eq!(rt.state.notes.open().editor.doc.pills().count(), 0);
    assert_eq!(md(&rt), note, "the note's text is as it was");
    assert!(cancels(&sent).is_empty(), "nothing to stop");

    undo(&mut rt);
    assert!(rt.find("answer:1/block").is_some());
    assert_eq!(rt.state.asks.answers["answer:1"].body, "Layers.");
}

#[test]
fn discard_while_streaming_stops_the_turn() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Lay");
    rt.click("answer:1/discard");
    settle(&mut rt);
    assert_eq!(cancels(&sent), vec!["answer:1".to_owned()]);
    assert_eq!(status(&rt, "answer:1"), Status::Stopped);
}

#[test]
fn fold_shrinks_the_block_to_one_line() {
    let (mut rt, _) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(
        &mut rt,
        "answer:1",
        "## Pack light\n\nOne bag.\n\n- Shoes\n- Umbrella\n- Sweater",
    );
    done(&mut rt, "answer:1");
    // The gap under the line eases open; give it time.
    for _ in 0..5 {
        settle(&mut rt);
    }
    let open = height(&rt, "answer:1/block");
    rt.click("answer:1/fold");
    settle(&mut rt);
    let folded = height(&rt, "answer:1/block");
    assert!(folded < open / 2.0, "{folded} vs {open}");
    assert!(rt.find("answer:1/body").is_none());
    assert_eq!(rt.state.asks.answers["answer:1"].summary(), "Pack light");
    rt.click("answer:1/fold");
    settle(&mut rt);
    // The gap under the line eases open; give it time.
    for _ in 0..5 {
        settle(&mut rt);
    }
    let again = height(&rt, "answer:1/block");
    assert!((again - open).abs() < 1.0, "{again} vs {open}");
}

#[test]
fn a_line_under_the_block_follows_up_in_the_same_session() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    // The caret sits after the mark; Return makes the line under the block.
    typ(&mut rt, "\nAnd shoes?");
    cmd_return(&mut rt);
    // A line further down, after a blank line, is a follow-up too.
    text(&mut rt, "answer:2", "Ones with grip.");
    done(&mut rt, "answer:2");
    caret_after(&mut rt, "After");
    cmd_return(&mut rt);

    let asks = asks_sent(&sent);
    assert_eq!(asks.len(), 3);
    assert_eq!(asks[1].1, asks[0].1, "same thread as the first ask");
    assert_eq!(last_text(&asks[1].2), "And shoes?");
    assert_eq!(asks[1].2.len(), 1, "no intro on a follow-up");
    assert_eq!(asks[2].1, asks[0].1);

    // A line with plain text between it and the block starts a new thread.
    let (mut rt, sent) = app("Trip\nWhat should I pack?\nnotes in between\nNew question");
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    done(&mut rt, "answer:1");
    caret_after(&mut rt, "New question");
    cmd_return(&mut rt);
    let asks = asks_sent(&sent);
    assert_ne!(asks[1].1, asks[0].1);
}

#[test]
fn a_follow_up_waits_for_the_turn_before_it() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Lay");
    typ(&mut rt, "\nAnd shoes?");
    cmd_return(&mut rt);
    assert_eq!(asks_sent(&sent).len(), 1, "one turn at a time in a session");
    assert!(rt.state.asks.answers["answer:2"].queued);
    assert_eq!(status(&rt, "answer:2"), Status::Waiting);
    assert!(
        rt.find("answer:2/activity").is_some(),
        "the block says it waits"
    );

    done(&mut rt, "answer:1");
    let asks = asks_sent(&sent);
    assert_eq!(asks.len(), 2, "sent once the first turn ended");
    assert_eq!(asks[1].0, "answer:2");
    assert!(!rt.state.asks.answers["answer:2"].queued);
}

#[test]
fn after_a_stop_the_session_takes_no_turn_until_the_agent_closes_it() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Lay");
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.asks.answers["answer:1"].ending);
    assert!(
        rt.find("answer:1/retry").is_none(),
        "no Try again while it closes"
    );
    typ(&mut rt, "\nAnd shoes?");
    cmd_return(&mut rt);
    assert_eq!(asks_sent(&sent).len(), 1, "the follow-up waits");

    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::Cancelled,
        },
    );
    assert_eq!(
        asks_sent(&sent).len(),
        2,
        "and goes once the agent closed the turn"
    );
    assert_eq!(status(&rt, "answer:1"), Status::Stopped);

    // Stopping a follow-up that never reached the agent sends no cancel.
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    typ(&mut rt, "\nAnd shoes?");
    cmd_return(&mut rt);
    rt.click("answer:2/discard");
    settle(&mut rt);
    assert!(cancels(&sent).is_empty());
    done(&mut rt, "answer:1");
    assert_eq!(
        asks_sent(&sent).len(),
        1,
        "a discarded follow-up is never sent"
    );
}

#[test]
fn esc_stops_the_newest_answer_and_late_text_is_ignored() {
    let (mut rt, sent) = app("First?\nnotes\nSecond?");
    caret_after(&mut rt, "First?");
    cmd_return(&mut rt);
    caret_after(&mut rt, "Second?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "One");
    text(&mut rt, "answer:2", "Two");

    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(cancels(&sent), vec!["answer:2".to_owned()]);
    assert_eq!(status(&rt, "answer:2"), Status::Stopped);
    assert_eq!(status(&rt, "answer:1"), Status::Streaming);
    assert!(
        rt.find("answer:2/keep").is_some(),
        "what came in can be kept"
    );

    // The agent finishes its sentence and then reports the cancel: neither changes the block.
    text(&mut rt, "answer:2", " more");
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:2".into(),
            stop: StopReason::Cancelled,
        },
    );
    assert_eq!(rt.state.asks.answers["answer:2"].body, "Two");
    assert_eq!(status(&rt, "answer:2"), Status::Stopped);

    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(
        cancels(&sent),
        vec!["answer:2".to_owned(), "answer:1".to_owned()]
    );
    // With nothing running, Esc is the editor's again.
    rt.update(|s, _| s.notes.open_mut().editor.doc.focused = true);
    assert!(!rt.state.asks.stop_newest());
}

#[test]
fn failures_show_calmly_and_try_again_resends() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::SignIn(crate::ask::SignIn {
                why: "auth".into(),
                hint: Some("Run claude in Terminal once, then try again.".into()),
                methods: Vec::new(),
            }),
        },
    );
    match status(&rt, "answer:1") {
        Status::Failed { message, detail } => {
            assert!(message.contains("sign in"), "{message}");
            assert_eq!(detail, None);
        }
        other => panic!("{other:?}"),
    }
    assert!(rt.find("answer:1/error").is_some());
    assert!(rt.find("answer:1/keep").is_none(), "nothing to keep");

    rt.click("answer:1/retry");
    settle(&mut rt);
    let asks = asks_sent(&sent);
    assert_eq!(asks.len(), 2);
    assert_eq!(asks[1], asks[0], "the same prompt, in the same thread");
    assert_eq!(status(&rt, "answer:1"), Status::Waiting);

    text(&mut rt, "answer:1", "Half an ans");
    agent_says(
        &mut rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::Crashed(Some("exit code 3".into())),
        },
    );
    match status(&rt, "answer:1") {
        Status::Failed { message, detail } => {
            assert!(message.contains("stopped unexpectedly"), "{message}");
            assert_eq!(detail.as_deref(), Some("exit code 3"));
        }
        other => panic!("{other:?}"),
    }
    assert!(rt.find("answer:1/detail").is_some());
    assert!(
        rt.find("answer:1/agent-settings").is_none(),
        "it did start, so there's nothing to set up"
    );
    assert!(
        rt.find("answer:1/keep").is_some(),
        "what came in can still be kept"
    );
}

#[test]
fn odd_endings_and_notes_from_the_agent() {
    let (mut rt, _) = app("A?\nx\nB?\nx\nC?");
    for (line, id) in [("A?", "answer:1"), ("B?", "answer:2"), ("C?", "answer:3")] {
        caret_after(&mut rt, line);
        cmd_return(&mut rt);
        let _ = id;
    }
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::EndTurn,
        },
    );
    assert!(
        matches!(status(&rt, "answer:1"), Status::Failed { message, .. } if message.contains("without an answer"))
    );
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:2".into(),
            stop: StopReason::Refusal,
        },
    );
    assert!(
        matches!(status(&rt, "answer:2"), Status::Failed { message, .. } if message.contains("declined"))
    );
    text(&mut rt, "answer:3", "Long");
    agent_says(
        &mut rt,
        FromAgent::Denied {
            ask: "answer:3".into(),
            tool: "Write packing.md".into(),
            stopped: false,
        },
    );
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:3".into(),
            stop: StopReason::MaxTokens,
        },
    );
    let notes = &rt.state.asks.answers["answer:3"].notes;
    assert!(notes[0].contains("Write packing.md"), "{notes:?}");
    assert_eq!(notes[1], "The answer was cut short.");
    assert!(rt.find("answer:3/note0").is_some());
    // Messages for answers that don't exist are dropped.
    agent_says(
        &mut rt,
        FromAgent::Text {
            ask: "answer:99".into(),
            chunk: "?".into(),
        },
    );
    assert_eq!(rt.state.asks.answers.len(), 3);
}

#[test]
fn asking_again_on_an_answered_line_replaces_its_answer() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    done(&mut rt, "answer:1");
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    let ids: Vec<String> = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .pills()
        .map(|(_, id)| id.to_owned())
        .collect();
    assert_eq!(ids, vec!["answer:2".to_owned()]);
    let asks = asks_sent(&sent);
    assert_eq!(asks[1].1, asks[0].1, "same session");
    undo(&mut rt);
    let ids: Vec<String> = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .pills()
        .map(|(_, id)| id.to_owned())
        .collect();
    assert_eq!(
        ids,
        vec!["answer:1".to_owned()],
        "undo brings the first answer back"
    );
}

#[test]
fn the_block_is_named_for_assistive_tech_and_its_buttons_are_reachable() {
    let (mut rt, _) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    for k in [
        "answer:1/keep",
        "answer:1/discard",
        "answer:1/fold",
        "answer:1/agent",
        "answer:1/body",
    ] {
        assert!(rt.find(k).is_some(), "{k}");
    }
}

#[test]
fn messages_from_another_thread_arrive_through_poll() {
    let mut asks = Asks::new(Box::new(|out: Outbox| {
        // A link that answers from its own thread, as the real one does.
        struct Echo(Outbox);
        impl AgentLink for Echo {
            fn send(&mut self, msg: ToAgent) {
                if let ToAgent::Ask { ask, .. } = msg {
                    let out = self.0.clone();
                    std::thread::spawn(move || {
                        out.send(FromAgent::Text {
                            ask: ask.clone(),
                            chunk: "hi".into(),
                        });
                        out.send(FromAgent::Done {
                            ask,
                            stop: StopReason::EndTurn,
                        });
                    });
                }
            }
        }
        Box::new(Echo(out))
    }));
    let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let w = woke.clone();
    asks.set_waker(std::sync::Arc::new(move || {
        w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    let mut ed = Editor::from_markdown("Hi?");
    ed.doc.set_caret(3);
    assert!(asks.ask(&mut ed));
    let deadline = Instant::now() + Duration::from_secs(5);
    while asks.answers["answer:1"].status != Status::Done {
        assert!(Instant::now() < deadline, "no answer");
        asks.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(asks.answers["answer:1"].body, "hi");
    assert!(
        woke.load(std::sync::atomic::Ordering::SeqCst) >= 2,
        "each message woke the loop"
    );
}

#[test]
fn every_step_of_an_ask_reaches_the_log() {
    struct Log(Rc<RefCell<Vec<AskEvent>>>);
    impl AskLog for Log {
        fn record(&mut self, e: &AskEvent) {
            self.0.borrow_mut().push(e.clone());
        }
    }
    let seen: Rc<RefCell<Vec<AskEvent>>> = Rc::default();
    let (mut rt, _) = app(NOTE);
    let l = seen.clone();
    rt.update(move |s, _| s.asks.set_log(Box::new(Log(l))));
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    rt.click("answer:1/keep");
    settle(&mut rt);
    let kinds: Vec<&str> = seen
        .borrow()
        .iter()
        .map(|e| match e {
            AskEvent::Asked { .. } => "asked",
            AskEvent::Text { .. } => "text",
            AskEvent::Ended { .. } => "ended",
            AskEvent::Kept { .. } => "kept",
            AskEvent::Discarded { .. } => "discarded",
            AskEvent::Tool { .. } => "tool",
            AskEvent::NewSession { .. } => "new session",
            AskEvent::Reopened { .. } => "reopened",
            AskEvent::Permission { .. } => "permission",
            AskEvent::Session { .. } => "session",
            AskEvent::Ui { .. } => "ui",
            AskEvent::CardAction { .. } => "card action",
            AskEvent::Continued { .. } => "continued",
        })
        .collect();
    assert_eq!(kinds, vec!["asked", "text", "ended", "kept"]);
}

#[test]
fn without_a_notes_folder_the_agent_gets_no_folder_at_all() {
    assert!(super::launch::notes_folder_from(None, None).is_err());
    assert!(super::launch::notes_folder_from(Some("".into()), Some("".into())).is_err());
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().as_os_str().to_owned();
    assert_eq!(
        super::launch::notes_folder_from(None, Some(home)).unwrap(),
        dir.path().join("mindmirror")
    );
    assert!(dir.path().join("mindmirror").is_dir(), "made on first use");
    let notes = dir.path().join("elsewhere");
    assert_eq!(
        super::launch::notes_folder_from(Some(notes.clone().into()), None).unwrap(),
        notes
    );
}

#[test]
fn the_saved_note_never_holds_an_answer_anchor() {
    let (mut rt, _) = app(NOTE);
    let before = md(&rt);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    assert_eq!(md(&rt), before);
}

#[path = "bridge_tests.rs"]
mod bridge;
#[path = "prompt_tests.rs"]
mod prompt;

#[path = "mark_tests.rs"]
mod mark;
#[path = "permission_tests.rs"]
mod permission;

#[path = "keep_menu_tests.rs"]
mod keep_menu;

#[test]
fn a_sign_in_button_runs_the_agents_sign_in_and_then_asks_again() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::SignIn(crate::ask::SignIn {
                why: "Authentication required".into(),
                hint: None,
                methods: vec![crate::ask::SignInOption {
                    id: "chatgpt".into(),
                    name: "Login with ChatGPT".into(),
                }],
            }),
        },
    );
    match status(&rt, "answer:1") {
        Status::Failed { message, .. } => {
            assert!(message.contains("Sign in below"), "{message}")
        }
        other => panic!("{other:?}"),
    }
    assert!(rt.find("answer:1/sign-in-0").is_some());
    assert!(rt.find("answer:1/agent-settings").is_some());
    assert!(!rt.state.asks.sign_in("answer:1", "not-offered"));

    rt.click("answer:1/sign-in-0");
    settle(&mut rt);
    let sign_ins: Vec<_> = sent
        .borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::SignIn { ask, method } => Some((ask.clone(), method.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(sign_ins, [("answer:1".to_owned(), "chatgpt".to_owned())]);
    // While it runs: no second sign-in, no Try again, and a line saying what's going on.
    assert!(rt.find("answer:1/signing-in").is_some());
    assert!(rt.find("answer:1/sign-in-0").is_none());
    assert!(rt.find("answer:1/retry").is_none());
    assert!(!rt.state.asks.sign_in("answer:1", "chatgpt"));

    // The sign-in fails: the answer says so and offers the button again.
    agent_says(
        &mut rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::Agent("the browser was closed".into()),
        },
    );
    match status(&rt, "answer:1") {
        Status::Failed { message, detail } => {
            assert!(message.contains("didn't work"), "{message}");
            assert_eq!(detail.as_deref(), Some("the browser was closed"));
        }
        other => panic!("{other:?}"),
    }
    assert!(rt.find("answer:1/sign-in-0").is_some());

    // Signed in: the same ask goes out again by itself.
    rt.click("answer:1/sign-in-0");
    settle(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::SignedIn {
            ask: "answer:1".into(),
        },
    );
    let asks = asks_sent(&sent);
    assert_eq!(asks.len(), 2);
    assert_eq!(asks[1], asks[0]);
    assert_eq!(status(&rt, "answer:1"), Status::Waiting);
    assert!(rt.find("answer:1/sign-in-0").is_none());
}

#[test]
fn sign_in_labels_stay_on_one_short_line() {
    use crate::ask::block::sign_in_label;
    assert_eq!(sign_in_label("Login with\nChatGPT"), "Login with ChatGPT");
    let long = sign_in_label(&"x".repeat(80));
    assert_eq!(long.chars().count(), 32);
    assert!(long.ends_with('…'));
}

#[test]
fn a_sign_in_can_be_cancelled_and_its_late_answer_is_ignored() {
    let (mut rt, sent) = app(NOTE);
    caret_after(&mut rt, "pack");
    cmd_return(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::SignIn(crate::ask::SignIn {
                why: "Authentication required".into(),
                hint: None,
                methods: vec![crate::ask::SignInOption {
                    id: "chatgpt".into(),
                    name: "Login with ChatGPT".into(),
                }],
            }),
        },
    );
    rt.click("answer:1/sign-in-0");
    settle(&mut rt);
    assert!(rt.find("answer:1/cancel-sign-in").is_some());
    rt.click("answer:1/cancel-sign-in");
    settle(&mut rt);
    let cancels = sent
        .borrow()
        .iter()
        .filter(|m| matches!(m, ToAgent::CancelSignIn { ask } if ask == "answer:1"))
        .count();
    assert_eq!(cancels, 1);
    assert!(rt.find("answer:1/cancel-sign-in").is_none());
    assert!(rt.find("answer:1/signing-in").is_none());
    assert!(
        rt.find("answer:1/sign-in-0").is_some(),
        "the button is back"
    );
    assert!(rt.find("answer:1/retry").is_some());
    assert!(
        !rt.state.asks.cancel_sign_in("answer:1"),
        "nothing left to cancel"
    );

    // The agent finishes anyway: nothing is asked behind the user's back.
    agent_says(
        &mut rt,
        FromAgent::SignedIn {
            ask: "answer:1".into(),
        },
    );
    assert_eq!(asks_sent(&sent).len(), 1);
    assert!(matches!(status(&rt, "answer:1"), Status::Failed { .. }));
}

#[test]
fn the_skill_goes_only_into_a_notes_folder_never_home_or_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let notes = home.join("mindmirror");
    std::fs::create_dir_all(&notes).unwrap();
    let guard = permissions::Guard {
        home: Some(home.clone()),
        protected: Vec::new(),
    };
    // The home folder: `.claude` there is Claude Code's global settings.
    assert!(!install_skill(&guard, &home));
    assert!(!home.join(".claude").exists() && !home.join(".agents").exists());
    // Its parents, and `/`, are refused too.
    assert!(!install_skill(&guard, dir.path()));
    assert!(!install_skill(&guard, Path::new("/")));
    assert!(!dir.path().join(".claude").exists());
    // A folder holding the settings.
    let settings = permissions::Guard {
        home: None,
        protected: vec![notes.join("config")],
    };
    assert!(!install_skill(&settings, &notes));
    assert!(!notes.join(".claude").exists());
    // The notes folder itself.
    assert!(install_skill(&guard, &notes));
    for place in mm_mcp::skill::PLACES {
        assert!(mm_mcp::skill::file_in(&notes, place).exists(), "{place}");
    }
}

#[test]
fn only_plausible_session_ids_from_a_history_are_loaded_ahead() {
    assert!(super::asking::session_id_ok(
        "8f0c2a1e-5b7d-4c1a-9e3f-2d6b8a4c0e17"
    ));
    assert!(super::asking::session_id_ok("fake-1"));
    assert!(!super::asking::session_id_ok(""));
    assert!(!super::asking::session_id_ok("  "));
    assert!(!super::asking::session_id_ok("../other-note/session"));
    assert!(!super::asking::session_id_ok("a\\b"));
    assert!(!super::asking::session_id_ok("a\nb"));
    assert!(!super::asking::session_id_ok(&"x".repeat(257)));
    assert!(!super::asking::session_id_ok(".."));
    assert!(!super::asking::session_id_ok("."));
    assert!(!super::asking::session_id_ok(".hidden"));
    assert!(!super::asking::session_id_ok("-rf"));
    assert!(!super::asking::session_id_ok("--resume"));
    assert!(!super::asking::session_id_ok(":x"));
    assert!(!super::asking::session_id_ok("é1"));
    assert!(!super::asking::session_id_ok("fake\u{202e}1"));
    assert!(!super::asking::session_id_ok("a b"));
    assert!(super::asking::session_id_ok("thread_01:a.b-c"));
}
