//! The history: what the ask flow records, how it folds back into asks, the summary for a new
//! session, writing to a real notes folder (and never to the note), and the History view
//! headless through `rune::Runtime`.

use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mm_acp::{PromptBlock, StopReason};
use mm_store::HistoryEvent;
use rune::{Key, KeyPlatform, Mods, Runtime};
use serde_json::{Value, json};

use super::view::{HistoryView, when};
use super::*;
use crate::ask::{AskError, Asks, FromAgent, ToAgent};
use crate::notes::Notes;
use crate::state::HISTORY_RETRY;
use crate::test_support::{self, Rec, Sent, app_window, cmd, texts};
use crate::{Disk, State};

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn recording_asks() -> (Asks, Sent) {
    let sent: Sent = Rc::default();
    let s2 = sent.clone();
    (
        Asks::new(Box::new(move |_| Box::new(Rec(s2.clone())))),
        sent,
    )
}

fn prompts(sent: &Sent) -> Vec<Vec<PromptBlock>> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Ask { prompt, .. } => Some(prompt.clone()),
            _ => None,
        })
        .collect()
}

const NOTE: &str = "Trip\nWhat should I pack?\nAfter";

/// A window on `md`, kept in memory, with a recording link.
fn state(md: &str) -> (State, Sent) {
    let (asks, sent) = recording_asks();
    let mut notes = Notes::from_markdown(&[md]);
    notes.open_mut().editor.doc.focused = true;
    let s = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    (s, sent)
}

fn caret_after(s: &mut State, needle: &str) {
    let ed = &mut s.notes.open_mut().editor;
    let at = ed.doc.text.find(needle).expect("needle") + needle.len();
    ed.doc.set_caret(at);
}

fn newest(s: &State) -> String {
    s.asks
        .answers
        .keys()
        .max_by_key(|k| k[ask::PREFIX.len()..].parse::<u64>().unwrap_or(0))
        .cloned()
        .expect("an answer")
}

/// Asks from the line holding `needle` and returns the answer's id.
fn ask_from(s: &mut State, needle: &str) -> String {
    caret_after(s, needle);
    assert!(s.ask(), "asked");
    newest(s)
}

fn answer(s: &mut State, id: &str, chunks: &[&str]) {
    for c in chunks {
        s.asks.receive(FromAgent::Text {
            ask: id.into(),
            chunk: (*c).into(),
        });
    }
    s.asks.receive(FromAgent::Done {
        ask: id.into(),
        stop: StopReason::EndTurn,
    });
}

/// What's recorded for the open note so far.
fn recorded(s: &mut State) -> Vec<HistoryEvent> {
    let open = s.notes.open_id();
    s.history.take(open, &s.asks.agent);
    s.history.pending(open).to_vec()
}

fn kinds(events: &[HistoryEvent]) -> Vec<&str> {
    events.iter().map(|e| e.kind.as_str()).collect()
}

fn ev(at_ms: u64, k: &str, data: Value) -> HistoryEvent {
    HistoryEvent {
        at_ms,
        kind: k.into(),
        data,
    }
}

// ---------------------------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------------------------

#[test]
fn an_ask_its_answer_tools_and_end_are_recorded_for_its_note() {
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    s.asks.receive(FromAgent::Agent {
        name: "Claude Code".into(),
    });
    s.asks.receive(FromAgent::Activity {
        ask: id.clone(),
        title: "Read Trip.md".into(),
    });
    s.asks.receive(FromAgent::Denied {
        ask: id.clone(),
        tool: "Run ls".into(),
        stopped: false,
    });
    answer(&mut s, &id, &["Pack ", "layers."]);
    let events = recorded(&mut s);
    assert_eq!(
        kinds(&events),
        ["ask", "tool", "permission", "text", "end"],
        "{events:#?}"
    );
    let key = events[0].data["ask"].as_str().unwrap().to_owned();
    assert!(events.iter().all(|e| e.data["ask"] == key.as_str()));
    assert_eq!(events[0].data["question"], "What should I pack?");
    assert!(events[0].data.get("context").is_none());
    assert!(events[0].data.get("retry").is_none());
    assert_eq!(events[1].data["title"], "Read Trip.md");
    assert_eq!(events[2].data["tool"], "Run ls");
    assert_eq!(events[2].data["answer"], "closed");
    // Chunks that arrive together are one line.
    assert_eq!(events[3].data["text"], "Pack layers.");
    assert_eq!(events[4].data["status"], "done");
    assert_eq!(events[4].data["agent"], "Claude Code");
}

#[test]
fn keep_and_discard_are_recorded_and_the_note_keeps_only_what_was_kept() {
    let (mut s, _) = state(NOTE);
    let a = ask_from(&mut s, "pack?");
    answer(&mut s, &a, &["- layers"]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.keep(&a, ed));
    let b = ask_from(&mut s, "After");
    answer(&mut s, &b, &["Nothing after."]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&b, ed));
    let events = recorded(&mut s);
    assert_eq!(
        kinds(&events),
        [
            "ask", "text", "end", "keep", "ask", "text", "end", "discard"
        ]
    );
    let md = s.notes.open().editor.to_markdown();
    assert!(md.contains("layers"));
    assert!(
        !md.contains("Nothing after"),
        "a discarded answer stays out: {md}"
    );
}

#[test]
fn the_selection_goes_in_as_context_and_a_retry_is_a_new_ask() {
    let (mut s, _) = state(NOTE);
    {
        let ed = &mut s.notes.open_mut().editor;
        let start = ed.doc.text.find("Trip").unwrap();
        let end = ed.doc.text.find("pack?").unwrap() + 5;
        ed.doc.set_selection(start, end);
    }
    assert!(s.ask());
    let id = newest(&s);
    s.asks.receive(FromAgent::Failed {
        ask: id.clone(),
        error: AskError::Agent("overloaded".into()),
    });
    assert!(s.asks.retry(&id));
    let events = recorded(&mut s);
    assert_eq!(kinds(&events), ["ask", "end", "ask"]);
    assert_eq!(events[0].data["context"], "Trip\nWhat should I pack?");
    assert_eq!(events[1].data["status"], "failed");
    assert_eq!(events[1].data["detail"], "overloaded");
    assert_ne!(
        events[0].data["ask"], events[2].data["ask"],
        "a retry gets its own key"
    );
    assert_eq!(events[2].data["retry"], true);
}

#[test]
fn asks_from_two_notes_go_to_their_own_notes() {
    let (asks, _) = recording_asks();
    let mut s = State {
        notes: Notes::from_markdown(&["One\nFirst question", "Two\nSecond question"]),
        asks,
        ..State::default()
    };
    let first = s.notes.open_id();
    let a = ask_from(&mut s, "First question");
    let second = s.notes.iter().map(|n| n.id).find(|&n| n != first).unwrap();
    s.notes.select(second);
    let b = ask_from(&mut s, "Second question");
    // The first answer streams in while the second note is open.
    answer(&mut s, &a, &["one"]);
    answer(&mut s, &b, &["two"]);
    s.history.take(second, "Claude Code");
    let one = entries(s.history.pending(first));
    let two = entries(s.history.pending(second));
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].question, "First question");
    assert_eq!(one[0].answer, "one");
    assert_eq!(two.len(), 1);
    assert_eq!(two[0].answer, "two");
}

#[test]
fn keys_name_the_run_so_a_restart_never_reuses_them() {
    let mut r = Recorder::new(1_700_000_000_000);
    r.record(&AskEvent::Asked {
        ask: "answer:1".into(),
        thread: 1,
        prompt: vec![PromptBlock::Text("hi".into())],
    });
    let mut later = Recorder::new(1_700_000_999_000);
    later.record(&AskEvent::Asked {
        ask: "answer:1".into(),
        thread: 1,
        prompt: vec![PromptBlock::Text("hi".into())],
    });
    assert_ne!(r.out[0].1.data["ask"], later.out[0].1.data["ask"]);
    assert_eq!(r.out[0].1.data["thread"], "1700000000000-t1");
}

#[test]
fn events_about_unknown_answers_are_dropped() {
    let mut r = Recorder::new(1);
    r.record(&AskEvent::Text {
        ask: "answer:9".into(),
        chunk: "stray".into(),
    });
    r.record(&AskEvent::Kept {
        ask: "answer:9".into(),
    });
    assert!(r.out.is_empty());
}

#[test]
fn a_prompt_is_split_back_into_its_question_and_selection() {
    let p = ask::prompt_with("Tighten this", Some("Some text"), true, Some("earlier"));
    assert_eq!(
        split_prompt(&p),
        ("Tighten this".to_owned(), Some("Some text".to_owned()))
    );
    let p = ask::prompt("", Some("Only a selection"), false);
    assert_eq!(
        split_prompt(&p),
        (String::new(), Some("Only a selection".to_owned()))
    );
    assert_eq!(split_prompt(&[]), (String::new(), None));
}

// ---------------------------------------------------------------------------------------------
// Folding events into asks
// ---------------------------------------------------------------------------------------------

#[test]
fn entries_fold_each_ask_with_its_answer_tools_and_fate() {
    let events = vec![
        ev(1, kind::ASK, json!({"ask": "r-1", "question": "Q1"})),
        ev(2, kind::TEXT, json!({"ask": "r-1", "text": "A"})),
        ev(
            3,
            kind::ASK,
            json!({"ask": "r-2", "question": "Q2", "context": "sel"}),
        ),
        ev(4, kind::TEXT, json!({"ask": "r-1", "text": "nswer"})),
        ev(5, kind::TOOL, json!({"ask": "r-1", "title": "Read"})),
        ev(
            6,
            kind::PERMISSION,
            json!({"ask": "r-2", "tool": "Run", "answer": "denied"}),
        ),
        ev(
            6,
            kind::PERMISSION,
            json!({"ask": "r-2", "tool": "Edit a.md", "answer": "once"}),
        ),
        ev(
            6,
            kind::PERMISSION,
            json!({"ask": "r-2", "tool": "Read b.md", "answer": "by_rule"}),
        ),
        ev(
            7,
            kind::END,
            json!({"ask": "r-1", "status": "done", "agent": "Gemini"}),
        ),
        ev(
            8,
            kind::END,
            json!({"ask": "r-2", "status": "failed", "message": "It broke."}),
        ),
        ev(9, kind::KEEP, json!({"ask": "r-1"})),
        ev(10, kind::NEW_SESSION, json!({"ask": "r-2"})),
        ev(11, "from_a_later_version", json!({"ask": "r-1"})),
        ev(12, kind::TEXT, json!({"ask": "lost", "text": "x"})),
        ev(13, kind::TEXT, json!({"no": "ask"})),
    ];
    let e = entries(&events);
    assert_eq!(e.len(), 2);
    assert_eq!(e[0].question, "Q1");
    assert_eq!(e[0].answer, "Answer");
    assert_eq!(e[0].tools, ["Read"]);
    assert_eq!(e[0].agent.as_deref(), Some("Gemini"));
    assert_eq!(e[0].ended, Some(Ended::Done));
    assert_eq!(e[0].outcome, Outcome::Kept);
    assert!(!e[0].can_reopen(), "a kept answer is in the note already");
    assert_eq!(e[1].context.as_deref(), Some("sel"));
    assert_eq!(e[1].denied, ["Run"]);
    assert_eq!(e[1].allowed, ["Edit a.md", "Read b.md"]);
    assert_eq!(e[1].ended, Some(Ended::Failed("It broke.".into())));
    assert!(e[1].new_session);
    assert!(!e[1].can_reopen(), "nothing to reopen without an answer");
}

#[test]
fn a_reopened_answer_is_an_entry_of_its_own() {
    let events = vec![
        ev(1, kind::ASK, json!({"ask": "r-1", "question": "Q"})),
        ev(
            1,
            kind::SESSION,
            json!({"ask": "r-1", "session": "s", "agent": "codex"}),
        ),
        ev(2, kind::TEXT, json!({"ask": "r-1", "text": "A"})),
        ev(
            2,
            kind::END,
            json!({"ask": "r-1", "status": "done", "agent": "Codex"}),
        ),
        ev(3, kind::DISCARD, json!({"ask": "r-1"})),
        ev(
            4,
            kind::REOPEN,
            json!({"ask": "s-1", "from": "r-1", "question": "Q", "text": "A"}),
        ),
    ];
    let e = entries(&events);
    assert_eq!(e.len(), 2);
    assert_eq!(e[0].outcome, Outcome::Discarded);
    assert!(e[0].can_reopen());
    assert_eq!(e[1].reopened_from.as_deref(), Some("r-1"));
    assert_eq!(e[1].answer, "A");
    assert_eq!(e[1].ended, Some(Ended::Done));
    // By the agent that wrote it.
    assert_eq!(e[1].agent.as_deref(), Some("Codex"));
    assert_eq!(e[1].agent_id.as_deref(), Some("codex"));
}

#[test]
fn the_summary_tells_a_new_session_the_last_few_asks() {
    assert_eq!(summary(&[]), None);
    let mut events = Vec::new();
    for i in 1..=7 {
        let k = format!("r-{i}");
        events.push(ev(
            i,
            kind::ASK,
            json!({"ask": k, "question": format!("Question {i}")}),
        ));
        events.push(ev(
            i,
            kind::TEXT,
            json!({"ask": k, "text": format!("Answer {i}")}),
        ));
    }
    events.push(ev(9, kind::KEEP, json!({"ask": "r-7"})));
    events.push(ev(9, kind::DISCARD, json!({"ask": "r-6"})));
    // Asked, but no answer: nothing for the agent to go on.
    events.push(ev(
        10,
        kind::ASK,
        json!({"ask": "r-8", "question": "Unanswered"}),
    ));
    let s = summary(&entries(&events)).expect("a summary");
    assert!(!s.contains("Question 2\n"), "only the last five: {s}");
    for i in 3..=7 {
        assert!(s.contains(&format!("I asked: Question {i}\n")), "{s}");
        assert!(s.contains(&format!("Answer {i}")));
    }
    assert!(s.contains("You answered: I kept it in the note.\nAnswer 7"));
    assert!(s.contains("You answered: I discarded it.\nAnswer 6"));
    assert!(!s.contains("Unanswered"));
    // A long answer is cut.
    let long = "x".repeat(2000);
    let s = summary(&entries(&[
        ev(1, kind::ASK, json!({"ask": "r-1", "question": "Q"})),
        ev(2, kind::TEXT, json!({"ask": "r-1", "text": long})),
    ]))
    .unwrap();
    assert!(s.ends_with('…'));
    assert!(s.len() < 1000);
}

#[test]
fn times_read_as_notes_says_them() {
    let now = 1_766_400_000_000; // Dec 22, 2025, 10:40 UTC
    assert_eq!(when(now - 10_000, now), "Just now");
    assert_eq!(when(now - 12 * 60_000, now), "12 min ago");
    assert_eq!(when(now - 3 * 3_600_000, now), "3 hr ago");
    assert_eq!(when(now - 30 * 3_600_000, now), "Yesterday");
    assert_eq!(when(now - 4 * 86_400_000, now), "4 days ago");
    assert_eq!(when(now - 30 * 86_400_000, now), "Nov 22, 2025");
    assert_eq!(when(951_782_400_000, now), "Feb 29, 2000");
    // A clock that went backwards isn't the future.
    assert_eq!(when(now + 60_000, now), "Just now");
}

// ---------------------------------------------------------------------------------------------
// A real notes folder
// ---------------------------------------------------------------------------------------------

/// A window on a temporary notes folder holding `Trip.md`, opened, with a recording link.
fn on_disk(md: &str) -> (tempfile::TempDir, State, Sent) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Trip.md"), md).unwrap();
    let (asks, sent) = recording_asks();
    let mut s = State {
        disk: Disk::Closed {
            root: dir.path().to_owned(),
            named: true,
        },
        asks,
        ..State::default()
    };
    assert!(s.open_disk());
    assert!(matches!(s.disk, Disk::Open(_)));
    s.notes.open_mut().editor.doc.focused = true;
    (dir, s, sent)
}

fn history_files(dir: &tempfile::TempDir) -> Vec<std::path::PathBuf> {
    let h = dir.path().join(".mindmirror/history");
    let mut out: Vec<_> = fs::read_dir(h)
        .map(|r| r.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn lines(p: &std::path::Path) -> Vec<Value> {
    fs::read_to_string(p)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn history_goes_to_the_notes_jsonl_and_never_into_the_note() {
    let (dir, mut s, _) = on_disk(NOTE);
    let before = fs::read(dir.path().join("Trip.md")).unwrap();
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Layers ", "and a jacket."]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&id, ed));
    let now = Instant::now();
    s.record_history(now);
    s.save(now, true);

    let files = history_files(&dir);
    assert_eq!(files.len(), 1, "one history file: {files:?}");
    let file_id = s.notes.open().file.clone().expect("the note has a file");
    assert_eq!(
        files[0].file_name().unwrap().to_string_lossy(),
        format!("{file_id}.jsonl")
    );
    let l = lines(&files[0]);
    let k: Vec<&str> = l.iter().map(|v| v["kind"].as_str().unwrap()).collect();
    assert_eq!(k, ["ask", "text", "end", "discard"]);
    assert_eq!(l[1]["data"]["text"], "Layers and a jacket.");
    assert!(l[0]["at_ms"].as_u64().unwrap() > 0);
    assert_eq!(
        fs::read(dir.path().join("Trip.md")).unwrap(),
        before,
        "asking and discarding never touch the note's file"
    );
    assert!(
        s.history.pending(s.notes.open_id()).is_empty(),
        "nothing left waiting"
    );
}

#[test]
fn a_new_notes_history_waits_for_its_file() {
    let (dir, mut s, _) = on_disk(NOTE);
    s.new_note();
    {
        let ed = &mut s.notes.open_mut().editor;
        ed.doc.insert("Plans\nWhere to eat?");
    }
    // Asked before any frame gave the note a file.
    let id = ask_from(&mut s, "eat?");
    answer(&mut s, &id, &["Somewhere quiet."]);
    let open = s.notes.open_id();
    s.history.take(open, "Claude Code");
    s.write_history(Instant::now());
    assert!(s.notes.open().file.is_none());
    assert_eq!(
        s.history.pending(open).len(),
        3,
        "kept until there's a file"
    );

    // The next frame makes the file, then writes the history.
    let now = Instant::now();
    s.sync(now);
    s.record_history(now);
    let file = s.notes.open().file.clone().expect("a file now");
    assert!(s.history.pending(open).is_empty());
    let path = dir.path().join(format!(".mindmirror/history/{file}.jsonl"));
    assert_eq!(lines(&path).len(), 3);
}

#[test]
fn a_streaming_answer_is_synced_about_once_a_second_not_every_frame() {
    let (_dir, mut s, _) = on_disk(NOTE);
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    // One frame at `ms`, once the worker has finished what it had.
    let frame = |s: &mut State, ms: u64| {
        s.record_history(at(ms));
        s.history_syncs.idle();
        s.history_syncs.poll(at(ms))
    };
    let id = ask_from(&mut s, "pack?");
    frame(&mut s, 0);
    assert_eq!(s.history_syncs.rounds, 1, "the ask, at once");
    // Three seconds of text, a chunk every frame.
    for ms in (16..3016).step_by(16) {
        s.asks.receive(FromAgent::Text {
            ask: id.clone(),
            chunk: "word ".into(),
        });
        frame(&mut s, ms);
    }
    let streamed = s.history_syncs.rounds - 1;
    assert!((2..=3).contains(&streamed), "{streamed} syncs");
    // The last words don't wait for more to come: the window is woken for them.
    let due = s.history_syncs.poll(at(3016)).expect("some text waits");
    assert!(due <= at(3016) + sync::EVERY);
    // The end is synced at once, and then there's nothing left to do.
    let before = s.history_syncs.rounds;
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
    assert_eq!(frame(&mut s, 3016), None);
    assert_eq!(s.history_syncs.rounds, before + 1);
    assert_eq!(frame(&mut s, 9000), None);
    assert_eq!(s.history_syncs.rounds, before + 1);
}

#[test]
fn quitting_syncs_what_streamed_in_last() {
    let (_dir, mut s, _) = on_disk(NOTE);
    let id = ask_from(&mut s, "pack?");
    let now = Instant::now();
    s.record_history(now);
    s.history_syncs.poll(now);
    s.asks.receive(FromAgent::Text {
        ask: id,
        chunk: "Layers".into(),
    });
    s.record_history(now);
    let before = s.history_syncs.rounds;
    s.quit();
    assert_eq!(s.history_syncs.rounds, before + 1);
    assert_eq!(s.history_syncs.poll(now + sync::EVERY * 9), None);
}

#[test]
fn a_failed_write_keeps_the_events_says_so_and_tries_again_later() {
    let (dir, mut s, _) = on_disk(NOTE);
    let file = s.notes.open().file.clone().unwrap();
    let path = dir.path().join(format!(".mindmirror/history/{file}.jsonl"));
    // A folder where the file should be: every append fails.
    fs::create_dir_all(&path).unwrap();
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Layers."]);
    let now = Instant::now();
    s.record_history(now);
    let open = s.notes.open_id();
    assert_eq!(s.history.pending(open).len(), 3);
    let said = s
        .status
        .as_ref()
        .map(|st| st.text.clone())
        .unwrap_or_default();
    assert!(said.contains("history of “Trip”"), "{said}");
    assert!(s.history_retry.is_some());

    // Fixed, but too soon to try again.
    fs::remove_dir(&path).unwrap();
    s.record_history(now + Duration::from_secs(1));
    assert_eq!(s.history.pending(open).len(), 3);
    s.record_history(now + HISTORY_RETRY + Duration::from_secs(1));
    assert!(s.history.pending(open).is_empty());
    assert_eq!(lines(&path).len(), 3);
}

#[test]
fn a_torn_history_line_is_skipped_and_counted_in_the_view() {
    let (dir, mut s, _) = on_disk(NOTE);
    let file = s.notes.open().file.clone().unwrap();
    let path = dir.path().join(format!(".mindmirror/history/{file}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "{\"at_ms\":1,\"kind\":\"ask\",\"data\":{\"ask\":\"r-1\",\"question\":\"Q\"}}\n{\"at_ms\":2,\"ki",
    )
    .unwrap();
    s.toggle_history();
    let v = s.history_view.as_ref().unwrap();
    assert_eq!(v.entries.len(), 1);
    assert_eq!(v.skipped, 1);
    assert!(v.problem.is_none());
}

#[test]
fn the_first_new_thread_after_reopening_a_note_gets_a_summary_of_earlier_asks() {
    let (dir, mut s, sent) = on_disk(NOTE);
    let file = s.notes.open().file.clone().unwrap();
    let path = dir.path().join(format!(".mindmirror/history/{file}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // An earlier run of the app asked once and kept the answer.
    let earlier = [
        ev(
            1,
            kind::ASK,
            json!({"ask": "old-1", "question": "Where to stay?"}),
        ),
        ev(2, kind::TEXT, json!({"ask": "old-1", "text": "Alfama."})),
        ev(3, kind::KEEP, json!({"ask": "old-1"})),
    ];
    let text: String = earlier
        .iter()
        .map(|e| serde_json::to_string(e).unwrap() + "\n")
        .collect();
    fs::write(&path, text).unwrap();

    let a = ask_from(&mut s, "pack?");
    answer(&mut s, &a, &["Layers."]);
    ask_from(&mut s, "After");
    let p = prompts(&sent);
    assert_eq!(p.len(), 2);
    let first = texts(&p[0]);
    assert!(first[0].contains("mindmirror"), "{first:?}");
    assert_eq!(first[1], mm_mcp::tools::UI_GUIDE);
    assert!(
        first[2].starts_with(SUMMARY_LEAD) && first[2].contains("Where to stay?"),
        "{first:?}"
    );
    assert_eq!(first.last().unwrap(), "What should I pack?");
    // `After` is a follow-up in the same thread; a later new thread in this run gets no summary.
    let second = texts(&p[1]);
    assert!(
        !second.iter().any(|t| t.starts_with(SUMMARY_LEAD)),
        "{second:?}"
    );
}

#[test]
fn an_ask_that_sent_nothing_leaves_the_summary_for_the_next_one() {
    let (mut s, sent) = state("Trip\n\nWhat should I pack?");
    let open = s.notes.open_id();
    s.history.unwritten.insert(
        open,
        vec![
            ev(
                1,
                kind::ASK,
                json!({"ask": "old-1", "question": "Where to stay?"}),
            ),
            ev(2, kind::TEXT, json!({"ask": "old-1", "text": "Alfama."})),
        ],
    );
    // The empty line: nothing to ask.
    let ed = &mut s.notes.open_mut().editor;
    let at = ed.doc.text.find("\n\n").unwrap() + 1;
    ed.doc.set_caret(at);
    assert!(!s.ask());
    ask_from(&mut s, "pack?");
    let p = prompts(&sent);
    assert!(texts(&p[0]).iter().any(|t| t.contains("Where to stay?")));
}

// ---------------------------------------------------------------------------------------------
// Reopen
// ---------------------------------------------------------------------------------------------

#[test]
fn reopen_puts_a_discarded_answer_back_under_its_ask() {
    let (mut s, sent) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["- layers"]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&id, ed));
    let md_before = s.notes.open().editor.to_markdown();

    s.toggle_history();
    let key = s.history_view.as_ref().unwrap().entries[0].key.clone();
    s.reopen(&key);
    assert!(s.history_view.is_none(), "back to the note");
    let back = newest(&s);
    assert_ne!(back, id);
    let a = &s.asks.answers[&back];
    assert_eq!(a.status, ask::Status::Done);
    assert_eq!(a.body, "- layers");
    assert!(a.can_keep());
    // The anchor is on the ask line, and the note's Markdown didn't change.
    let ed = &s.notes.open().editor;
    let (r, _) = s.asks.anchors(ed).next().expect("an anchor");
    let line_end = ed.doc.text.find("pack?").unwrap() + 5;
    assert_eq!(r.start, line_end);
    assert_eq!(ed.to_markdown(), md_before);

    // A follow-up under it starts a new session that's told the earlier answer.
    let ed = &mut s.notes.open_mut().editor;
    let at = ed.doc.text.find("After").unwrap() + 5;
    ed.doc.set_caret(at);
    assert!(s.ask());
    let p = prompts(&sent);
    let follow = texts(p.last().unwrap());
    assert!(follow[0].contains("mindmirror"), "{follow:?}");
    assert!(
        follow[2].contains("What should I pack?") && follow[2].contains("- layers"),
        "{follow:?}"
    );

    let events = recorded(&mut s);
    let reopen = events
        .iter()
        .find(|e| e.kind == kind::REOPEN)
        .expect("recorded");
    assert_eq!(reopen.data["from"], key.as_str());
    assert_eq!(reopen.data["text"], "- layers");
}

#[test]
fn a_reopened_answer_shows_the_agent_that_wrote_it() {
    use crate::mention::RosterAgent;
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Layers."]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&id, ed));
    // Another agent is the default by the time it's reopened.
    s.roster
        .agents
        .push(RosterAgent::new("scout", "Scout").emoji("🧭"));
    s.roster.default = "scout".into();
    s.asks.set_roster(&s.roster);
    s.toggle_history();
    let e = s.history_view.as_mut().unwrap();
    e.entries[0].agent_id = Some("claude-code".into());
    let key = e.entries[0].key.clone();
    s.reopen(&key);
    let back = newest(&s);
    assert_eq!(s.asks.face_of(&back).logo, Some("claude-code"));
    assert_eq!(s.asks.face_of(&back).name, "Claude Code");
}

#[test]
fn the_history_shows_each_agent_as_settings_have_it() {
    use crate::mention::RosterAgent;
    let (mut s, _) = state(NOTE);
    s.roster
        .agents
        .push(RosterAgent::new("scout", "Trip Scout").emoji("🧭"));
    let events = |agent: serde_json::Value, name: &str| {
        let mut session = json!({"ask": "r-1", "session": "s"});
        session["agent"] = agent;
        entries(&[
            ev(1, kind::ASK, json!({"ask": "r-1", "question": "Q"})),
            ev(2, kind::SESSION, session),
            ev(
                3,
                kind::END,
                json!({"ask": "r-1", "status": "done", "agent": name}),
            ),
        ])
        .remove(0)
    };
    // By its id, with the name it has now.
    let scout = crate::page::face_in_history(&s, &events(json!("scout"), "Scout"));
    assert_eq!(scout.emoji.as_deref(), Some("🧭"));
    assert_eq!(scout.name, "Trip Scout");
    // By its name, in a history from before the id was kept.
    let named = crate::page::face_in_history(&s, &events(json!(null), "Trip Scout"));
    assert_eq!(named, scout);
    // One that's gone from settings: the name the history has, and a logo if it had one.
    let gone = crate::page::face_in_history(&s, &events(json!("old"), "Old One"));
    assert_eq!(gone.name, "Old One");
    assert!(!gone.known());
    let codex = crate::page::face_in_history(&s, &events(json!("codex"), "Codex"));
    assert_eq!(codex.logo, Some("codex"));
    let gemini = crate::page::face_in_history(&s, &events(json!("g"), "Gemini CLI"));
    assert_eq!(gemini.logo, Some("gemini"));
}

#[test]
fn reopen_adds_the_question_back_when_its_line_is_gone() {
    let (mut s, _) = state("Trip\nWhat should I pack?");
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Layers."]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&id, ed));
    // The ask line is deleted.
    let ed = &mut s.notes.open_mut().editor;
    let start = ed.doc.text.find("\nWhat").unwrap();
    let end = ed.doc.text.len();
    ed.doc.set_selection(start, end);
    ed.doc.insert("");
    assert_eq!(ed.to_markdown().trim(), "Trip");

    s.toggle_history();
    let key = s.history_view.as_ref().unwrap().entries[0].key.clone();
    s.reopen(&key);
    let md = s.notes.open().editor.to_markdown();
    assert_eq!(
        md.trim(),
        "Trip\nWhat should I pack?",
        "the question is back"
    );
    assert_eq!(s.asks.anchors(&s.notes.open().editor).count(), 1);
    // One undo takes it out again.
    s.notes.open_mut().editor.doc.undo();
    assert_eq!(s.notes.open().editor.to_markdown().trim(), "Trip");
}

#[test]
fn a_kept_answer_or_one_in_the_note_offers_no_reopen() {
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Layers."]);
    s.toggle_history();
    let v = s.history_view.as_ref().unwrap();
    let key = v.entries[0].key.clone();
    assert!(v.entries[0].can_reopen(), "not kept or discarded yet");
    // It's still in the note, so Reopen does nothing.
    let live: Vec<String> = s
        .asks
        .anchors(&s.notes.open().editor)
        .filter_map(|(_, id)| s.history.key_of(id))
        .collect();
    assert_eq!(live, [key]);
}

// ---------------------------------------------------------------------------------------------
// The History view, headless
// ---------------------------------------------------------------------------------------------

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (900.0, 900.0), 2.0);
    rt.on_key = Some(crate::on_key);
    rt.poll = Some(crate::poll);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 10);
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    test_support::key(rt, key, mods, 10);
}

#[test]
fn cmd_y_shows_the_notes_history_and_esc_goes_back() {
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Layers."]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&id, ed));
    let mut rt = rt(s);
    assert!(rt.find("note").is_some());
    assert!(rt.find("history/head").is_none());

    // From the note, ⌘Y is History, not Redo.
    press(&mut rt, Key::Command('y'), cmd());
    assert!(rt.state.history_view.is_some());
    assert!(rt.find("note").is_none(), "the view takes the page's place");
    for key in [
        "history/head/label/title",
        "history/head/close",
        "history/list/entry-0/question",
        "history/list/entry-0/who/agent",
        "history/list/entry-0/who/meta",
        "history/list/entry-0/preview",
        "history/list/entry-0/actions/reopen",
    ] {
        assert!(rt.find(key).is_some(), "{key} on screen");
    }

    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.history_view.is_none());
    assert!(rt.find("note").is_some());

    // The bar's button opens it too, and Done closes it.
    rt.click("history");
    settle(&mut rt);
    assert!(rt.state.history_view.is_some());
    rt.click("history/head/close");
    settle(&mut rt);
    assert!(rt.state.history_view.is_none());
}

#[test]
fn show_answer_and_reopen_from_the_view() {
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["- layers\n- umbrella"]);
    let ed = &mut s.notes.open_mut().editor;
    assert!(s.asks.discard(&id, ed));
    let mut rt = rt(s);
    press(&mut rt, Key::Command('y'), cmd());
    assert!(rt.find("history/list/entry-0/answer").is_none());
    rt.click("history/list/entry-0/actions/toggle");
    settle(&mut rt);
    assert!(rt.find("history/list/entry-0/answer").is_some());
    assert!(rt.find("history/list/entry-0/preview").is_none());

    rt.click("history/list/entry-0/actions/reopen");
    settle(&mut rt);
    assert!(rt.state.history_view.is_none());
    let back = newest(&rt.state);
    assert_eq!(
        rt.state.asks.anchors(&rt.state.notes.open().editor).count(),
        1
    );
    assert!(
        rt.find(&format!("{back}/keep")).is_some(),
        "the answer block is back in the note, ready to keep"
    );
}

#[test]
fn the_view_follows_the_open_note_and_new_asks() {
    let (asks, _) = recording_asks();
    let s = State {
        dark: Some(false),
        notes: Notes::from_markdown(&["One\nFirst question", "Two\nSecond"]),
        asks,
        ..State::default()
    };
    let mut rt = rt(s);
    rt.update(|s, _| {
        caret_after(s, "First question");
        s.notes.open_mut().editor.doc.focused = true;
        assert!(s.ask());
    });
    settle(&mut rt);
    press(&mut rt, Key::Command('y'), cmd());
    assert_eq!(rt.state.history_view.as_ref().unwrap().entries.len(), 1);
    // The answer arrives while the view is open.
    let id = newest(&rt.state);
    rt.update(move |s, _| answer(s, &id, &["Yes."]));
    settle(&mut rt);
    assert_eq!(
        rt.state.history_view.as_ref().unwrap().entries[0].answer,
        "Yes."
    );
    // Another note: its own (empty) history.
    let other = rt
        .state
        .notes
        .iter()
        .map(|n| n.id)
        .find(|&n| n != rt.state.notes.open_id())
        .unwrap();
    rt.update(move |s, _| s.select(other));
    settle(&mut rt);
    let v = rt.state.history_view.as_ref().unwrap();
    assert_eq!(v.note, other);
    assert!(v.entries.is_empty());
    assert!(rt.find("history/list/empty").is_some());
}

#[test]
fn history_view_new_is_empty() {
    let (s, _) = state(NOTE);
    let v = HistoryView::new(s.notes.open_id());
    assert!(v.entries.is_empty() && v.expanded.is_empty() && v.problem.is_none());
}

// ---------------------------------------------------------------------------------------------
// Sessions, cards and presses
// ---------------------------------------------------------------------------------------------

fn resumes(sent: &Sent) -> Vec<(u64, String, Vec<PromptBlock>)> {
    sent.borrow()
        .iter()
        .filter_map(|m| match m {
            ToAgent::Resume {
                thread,
                session,
                fallback,
            } => Some((*thread, session.clone(), fallback.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn the_session_each_thread_opened_is_recorded_with_the_agent() {
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    s.asks.receive(FromAgent::Session {
        ask: id.clone(),
        session: "sess-1".into(),
        resumed: false,
    });
    answer(&mut s, &id, &["Layers."]);
    let events = recorded(&mut s);
    let session = events.iter().find(|e| e.kind == kind::SESSION).unwrap();
    assert_eq!(session.data["session"], "sess-1");
    assert_eq!(session.data["resumed"], false);
    assert_eq!(session.data["agent"], s.asks.agent_id.as_str());
    assert_eq!(
        last_session(&events, &s.asks.agent_id).as_deref(),
        Some("sess-1")
    );
    assert_eq!(last_session(&events, "another-agent"), None);
}

#[test]
fn last_session_is_the_newest_for_that_agent() {
    let events = vec![
        ev(
            1,
            kind::SESSION,
            json!({"ask": "r-1", "session": "a1", "agent": "claude-code"}),
        ),
        ev(
            2,
            kind::SESSION,
            json!({"ask": "r-2", "session": "g1", "agent": "gemini"}),
        ),
        ev(
            3,
            kind::SESSION,
            json!({"ask": "r-3", "session": "a2", "agent": "claude-code"}),
        ),
        ev(
            4,
            kind::SESSION,
            json!({"ask": "r-4", "session": "", "agent": "claude-code"}),
        ),
    ];
    assert_eq!(last_session(&events, "claude-code").as_deref(), Some("a2"));
    assert_eq!(last_session(&events, "gemini").as_deref(), Some("g1"));
    assert_eq!(last_session(&[], "claude-code"), None);
}

#[test]
fn reopening_a_note_resumes_its_last_session_with_the_summary_as_fallback() {
    let (mut s, sent) = state(NOTE);
    let open = s.notes.open_id();
    let agent = s.asks.agent_id.clone();
    s.history.unwritten.insert(
        open,
        vec![
            ev(
                1,
                kind::ASK,
                json!({"ask": "old-1", "question": "Where to stay?"}),
            ),
            ev(
                1,
                kind::SESSION,
                json!({"ask": "old-1", "session": "sess-7", "agent": agent}),
            ),
            ev(2, kind::TEXT, json!({"ask": "old-1", "text": "Alfama."})),
        ],
    );
    ask_from(&mut s, "pack?");
    let r = resumes(&sent);
    assert_eq!(r.len(), 1, "{r:?}");
    assert_eq!(r[0].1, "sess-7");
    assert!(
        texts(&r[0].2)[0].starts_with(SUMMARY_LEAD) && texts(&r[0].2)[0].contains("Where to stay?"),
        "the summary waits as the fallback: {r:?}"
    );
    // The prompt itself carries no summary: the loaded session remembers.
    let p = prompts(&sent);
    assert!(
        !texts(&p[0]).iter().any(|t| t.starts_with(SUMMARY_LEAD)),
        "{p:?}"
    );
    // Only the first new thread in the run resumes.
    ask_from(&mut s, "After");
    assert_eq!(resumes(&sent).len(), 1);
}

#[test]
fn a_resumed_answer_says_so_in_the_view() {
    let events = vec![
        ev(1, kind::ASK, json!({"ask": "r-1", "question": "Q"})),
        ev(
            1,
            kind::SESSION,
            json!({"ask": "r-1", "session": "s", "resumed": true, "agent": "a"}),
        ),
    ];
    assert!(entries(&events)[0].resumed);
}

#[test]
fn an_answer_is_idle_only_with_nothing_running_or_queued() {
    // A drawing's sends go only to an idle answer (asking.rs), so a held key can't queue turns.
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    assert!(!s.asks.answer_idle(&id), "still answering");
    answer(&mut s, &id, &["Here's a chart."]);
    assert!(s.asks.answer_idle(&id));
    assert!(s.asks.act(&id, vec![PromptBlock::Text("a click".into())]));
    assert!(!s.asks.answer_idle(&id), "the click's turn is running");
    assert!(s.asks.act(&id, vec![PromptBlock::Text("another".into())]));
    assert!(!s.asks.answer_idle(&id), "and one is queued");
    assert!(!s.asks.answer_idle("no-such-answer"));
}

#[test]
fn cards_and_presses_are_recorded_without_what_was_typed() {
    let (mut s, _) = state(NOTE);
    let id = ask_from(&mut s, "pack?");
    answer(&mut s, &id, &["Here's a form."]);
    s.asks.log_ui(
        &id,
        false,
        crate::agent_ui::changes_json(&[
            mm_ui::Change::Created {
                surface_id: "login".into(),
            },
            mm_ui::Change::DataModelUpdated {
                surface_id: "login".into(),
                path: "/user".into(),
            },
        ]),
    );
    s.asks.log_card_action(&id, "login", "sign_in");
    // The press's turn carries what the user typed; it goes to the agent, not the history.
    assert!(s.asks.act(
        &id,
        vec![PromptBlock::Text(
            "I pressed a button. {\"password\": \"hunter2\"}".into()
        )]
    ));
    answer(&mut s, &id, &["Signed in."]);
    let events = recorded(&mut s);
    assert_eq!(
        kinds(&events),
        [
            "ask",
            "text",
            "end",
            "ui",
            "card_action",
            "continue",
            "text",
            "end"
        ]
    );
    let raw = serde_json::to_string(&events).unwrap();
    assert!(!raw.contains("hunter2"), "{raw}");
    assert_eq!(
        events[3].data["changes"][1],
        json!({"data": "login", "path": "/user"})
    );
    let e = entries(&events);
    assert_eq!(e.len(), 1, "a press continues the same ask");
    assert_eq!(e[0].cards, ["login"]);
    assert_eq!(e[0].presses, ["sign_in"]);
    assert_eq!(e[0].answer, "Here's a form.\n\nSigned in.");
}

#[test]
fn the_view_says_which_cards_were_shown_and_pressed() {
    let (mut s, _) = state(NOTE);
    let open = s.notes.open_id();
    s.history.unwritten.insert(
        open,
        vec![
            ev(1, kind::ASK, json!({"ask": "r-1", "question": "Q"})),
            ev(1, kind::UI, json!({"ask": "r-1", "removed": false, "changes": [{"created": "a"}, {"created": "b"}]})),
            ev(2, kind::CARD_ACTION, json!({"ask": "r-1", "surface": "a", "action": "add"})),
            ev(3, kind::SESSION, json!({"ask": "r-1", "session": "s", "resumed": true, "agent": "x"})),
        ],
    );
    let mut rt = rt(s);
    press(&mut rt, Key::Command('y'), cmd());
    assert!(rt.find("history/list/entry-0/cards").is_some());
    let e = &rt.state.history_view.as_ref().unwrap().entries[0];
    assert_eq!(e.cards, ["a", "b"]);
    assert_eq!(e.presses, ["add"]);
    assert!(e.resumed);
}
