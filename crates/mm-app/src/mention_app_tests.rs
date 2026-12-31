//! @mentions in the window, headless: the picker under the caret and its keys, and what an ask
//! with mentions sends, to which agent.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mm_acp::PromptBlock;
use rune::{Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::ask::{Asks, FromAgent, ToAgent, link};
use crate::mention::{Roster, RosterAgent};
use crate::mention_app::picker_rows;
use crate::test_support::{self, RecFor, SentTo, app_window, in_tree, texts};

fn roster() -> Roster {
    Roster {
        agents: vec![
            RosterAgent::new("claude-code", "Claude Code"),
            RosterAgent::new("gemini", "Gemini CLI"),
        ],
        default: "claude-code".into(),
    }
}

/// Notes `mds`, the first open and focused, caret at its end; agents from [`roster`].
fn app(mds: &[&str]) -> (Runtime<State>, SentTo) {
    let sent: SentTo = Rc::default();
    let (a, b) = (sent.clone(), sent.clone());
    let mut notes = crate::notes::Notes::from_markdown(mds);
    let doc = &mut notes.open_mut().editor.doc;
    doc.focused = true;
    let end = doc.text.len();
    doc.set_caret(end);
    let mut asks = Asks::new(Box::new(move |_| {
        Box::new(RecFor(String::new(), a.clone()))
    }));
    asks.default_access = crate::ask::Access::Supervised;
    asks.named = Some(Box::new(move |id, _| {
        Box::new(RecFor(id.to_owned(), b.clone()))
    }));
    let r = roster();
    asks.set_roster(&r);
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        roster: r,
        ..State::default()
    };
    let mut rt = app_window(state, (900.0, 700.0), 1.0);
    settle(&mut rt);
    (rt, sent)
}

fn settle(rt: &mut Runtime<State>) {
    // The picker takes a few frames to leave the tree once it closes.
    test_support::settle(rt, 40);
}

fn key(rt: &mut Runtime<State>, k: Key, mods: Mods) {
    test_support::key(rt, k, mods, 40);
}

fn press(rt: &mut Runtime<State>, k: Key) {
    key(rt, k, Mods::default());
}

fn typ(rt: &mut Runtime<State>, s: &str) {
    test_support::typ(rt, s, 40);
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

fn text(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.doc.text.clone()
}

/// The picker's rows, as their names say.
fn rows(rt: &Runtime<State>) -> Vec<String> {
    picker_rows(&rt.state)
        .map(|(_, r)| r.into_iter().map(|c| c.name).collect())
        .unwrap_or_default()
}

/// The asks sent, by link: link name and prompt.
fn asks(sent: &SentTo) -> Vec<(String, Vec<PromptBlock>)> {
    sent.borrow()
        .iter()
        .filter_map(|(who, m)| match m {
            ToAgent::Ask { prompt, .. } => Some((who.clone(), prompt.clone())),
            _ => None,
        })
        .collect()
}

const OTHER: &str = "Groceries\n\n- [ ] oat milk\n- [x] lemons\n";
/// A line that names Gemini with a pill, as Markdown saves it.
const GEMINI_LINE: &str = "Ask [@Gemini CLI](mindmirror:agent/gemini) ";

#[test]
fn typing_at_opens_the_picker_under_the_caret() {
    let (mut rt, _) = app(&["Plans ", OTHER, "Trip plan\n\nFly on the 4th.\n"]);
    assert!(!in_tree(&rt, "mentions"));
    typ(&mut rt, "@");
    assert!(in_tree(&rt, "mentions"), "the picker shows");
    assert_eq!(
        rows(&rt),
        ["Claude Code", "Gemini CLI", "Groceries", "Trip plan"]
    );
    let picker = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("mentions"))
        .unwrap();
    let caret = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("note"))
        .and_then(|e| e.caret)
        .expect("caret");
    assert!(
        picker.rect[1] >= caret[1] + caret[3] - 0.5,
        "under the caret line: {:?} vs {caret:?}",
        picker.rect
    );
    assert!(
        (picker.rect[0] - caret[0]).abs() < 2.0,
        "starts at the caret"
    );
    typ(&mut rt, "tr");
    assert_eq!(rows(&rt), ["Trip plan"]);
    typ(&mut rt, "zz");
    assert!(!in_tree(&rt, "mentions"), "no rows, no picker");
}

#[test]
fn down_and_return_pick_a_row_as_a_pill() {
    let (mut rt, _) = app(&["Ask ", OTHER]);
    typ(&mut rt, "@");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    assert_eq!(
        rt.state.picker.selected, 2,
        "past the two agents, to the first note"
    );
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "Ask @Groceries ");
    assert!(!in_tree(&rt, "mentions"));
    let ids: Vec<String> = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .pills()
        .map(|(_, id)| id.to_owned())
        .collect();
    assert_eq!(ids.len(), 1);
    assert!(ids[0].starts_with("at:note:"), "{ids:?}");
    // It saves as a readable link.
    assert!(
        rt.state
            .notes
            .open()
            .editor
            .to_markdown()
            .starts_with("Ask [@Groceries](mindmirror:note/"),
        "{}",
        rt.state.notes.open().editor.to_markdown()
    );
}

#[test]
fn tab_picks_and_up_wraps_to_the_last_row() {
    let (mut rt, _) = app(&["", OTHER]);
    typ(&mut rt, "@");
    press(&mut rt, Key::Up);
    press(&mut rt, Key::Tab);
    assert_eq!(text(&rt), "@Groceries ");
}

#[test]
fn esc_closes_the_picker_and_return_after_it_is_a_new_line() {
    let (mut rt, _) = app(&["Mail me @", OTHER]);
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
    });
    settle(&mut rt);
    assert!(in_tree(&rt, "mentions"));
    press(&mut rt, Key::Escape);
    assert!(
        !in_tree(&rt, "mentions"),
        "Esc closes it after a bare @ too"
    );
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "Mail me @\n", "then Return is a new line");
    typ(&mut rt, "@gr");
    assert!(in_tree(&rt, "mentions"));
    press(&mut rt, Key::Escape);
    assert!(!in_tree(&rt, "mentions"), "Esc closes it");
    typ(&mut rt, "o");
    assert!(!in_tree(&rt, "mentions"), "and it stays closed for that @");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "Mail me @\n@gro\n");
}

#[test]
fn clicking_a_row_picks_it() {
    let (mut rt, _) = app(&["", OTHER]);
    typ(&mut rt, "@gro");
    assert!(in_tree(&rt, "mention-0"));
    rt.click("mentions/mention-0");
    settle(&mut rt);
    assert_eq!(text(&rt), "@Groceries ");
}

#[test]
fn an_agent_mention_sends_the_ask_to_that_agent_and_its_follow_ups_too() {
    // An agent pill from Markdown chooses the agent for ⌘Return.
    let (mut rt, sent) = app(&[GEMINI_LINE, OTHER]);
    typ(&mut rt, "what's the weather");
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].0, "gemini", "went to Gemini, not the default");
    assert_eq!(texts(&a[0].1).last().unwrap(), "Ask what's the weather");
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Gemini CLI");
    // The answer block names it.
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Sunny.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    settle(&mut rt);
    // A follow-up under it, with no mention, stays with Gemini in the same thread.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\nand tomorrow?");
    });
    settle(&mut rt);
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(a.len(), 2);
    assert_eq!(a[1].0, "gemini");
    let threads: Vec<_> = sent
        .borrow()
        .iter()
        .filter_map(|(_, m)| match m {
            ToAgent::Ask { thread, .. } => Some(*thread),
            _ => None,
        })
        .collect();
    assert_eq!(threads[0], threads[1], "same session");
}

#[test]
fn a_line_without_a_mention_asks_the_default_agent() {
    let (mut rt, sent) = app(&["What is 2+2?", OTHER]);
    cmd_return(&mut rt);
    assert_eq!(asks(&sent)[0].0, "", "the default link");
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Claude Code");
}

#[test]
fn mentioning_the_default_agent_uses_the_default_link() {
    let (mut rt, sent) = app(&["", OTHER]);
    typ(&mut rt, "@cla");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "hi");
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(a[0].0, "");
    assert_eq!(texts(&a[0].1).last().unwrap(), "hi");
}

#[test]
fn a_follow_up_that_names_another_agent_starts_a_new_thread_with_it() {
    let (mut rt, sent) = app(&["First question", OTHER]);
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "An answer.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\n");
    });
    settle(&mut rt);
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Tab);
    typ(&mut rt, "second opinion?");
    cmd_return(&mut rt);
    let sent = sent.borrow();
    let mut threads = HashMap::new();
    for (who, m) in sent.iter() {
        if let ToAgent::Ask { thread, .. } = m {
            threads.insert(who.clone(), *thread);
        }
    }
    assert_ne!(threads[""], threads["gemini"]);
}

#[test]
fn a_note_mention_sends_that_notes_text_with_the_ask() {
    let (mut rt, sent) = app(&["", OTHER]);
    typ(&mut rt, "What's left on @gro");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "?");
    cmd_return(&mut rt);
    let a = asks(&sent);
    let t = texts(&a[0].1);
    assert_eq!(t.last().unwrap(), "What's left on @Groceries?");
    let ctx = t
        .iter()
        .find(|t| t.contains("I mentioned as @Groceries"))
        .expect("the note goes along");
    assert!(ctx.contains("- [ ] oat milk"), "{ctx}");
    assert!(ctx.contains("- [x] lemons"), "{ctx}");
}

#[test]
fn a_mention_of_a_missing_note_says_so_on_the_answer() {
    let (mut rt, sent) = app(&["Read [@Gone](mindmirror:note/note-99) please", OTHER]);
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(texts(&a[0].1).last().unwrap(), "Read @Gone please");
    assert!(!texts(&a[0].1).iter().any(|t| t.contains("I mentioned")));
    assert_eq!(
        rt.state.asks.answers["answer:1"].notes,
        ["@Gone wasn't found, so it wasn't sent."]
    );
}

#[test]
fn an_agent_that_isnt_set_up_fails_with_a_reason() {
    let (mut rt, _) = app(&["Ask [@Codex](mindmirror:agent/codex) hi", OTHER]);
    rt.update(|s, _| s.asks.named = None);
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.poll();
    });
    settle(&mut rt);
    match &rt.state.asks.answers["answer:1"].status {
        crate::ask::Status::Failed { message, detail } => {
            assert_eq!(message, "Codex didn't start.");
            assert_eq!(
                detail.as_deref(),
                Some("there is no agent “codex” in settings")
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_named_agent_removed_from_settings_while_busy_keeps_its_settings_name() {
    let (mut rt, _) = app(&["", OTHER]);
    let out: Rc<RefCell<Option<link::Outbox>>> = Rc::default();
    let o2 = out.clone();
    rt.update(move |s, _| {
        s.asks.named = Some(Box::new(move |_, outbox| {
            *o2.borrow_mut() = Some(outbox);
            Box::new(crate::ask::NullLink)
        }))
    });
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "hi");
    cmd_return(&mut rt);
    let outbox = out.borrow_mut().take().expect("the named link started");
    // Gemini leaves settings while it answers, then calls itself mindmirror.
    rt.update(|s, _| {
        s.asks.set_roster(&crate::mention::Roster {
            agents: vec![crate::mention::RosterAgent::new(
                "claude-code",
                "Claude Code",
            )],
            default: "claude-code".into(),
        })
    });
    outbox.send(FromAgent::Agent {
        name: "mindmirror".into(),
    });
    outbox.send(FromAgent::Failed {
        ask: "answer:1".into(),
        error: crate::ask::AskError::Agent("quota".into()),
    });
    rt.update(|s, _| {
        s.asks.poll();
    });
    settle(&mut rt);
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Gemini CLI");
    match &rt.state.asks.answers["answer:1"].status {
        crate::ask::Status::Failed { message, .. } => {
            assert_eq!(message, "Gemini CLI couldn't answer.")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_named_agents_own_messages_come_back_under_its_settings_name() {
    // A real channel, as the link's thread would use.
    let (mut rt, _) = app(&["", OTHER]);
    let out: Rc<RefCell<Option<link::Outbox>>> = Rc::default();
    let o2 = out.clone();
    rt.update(move |s, _| {
        s.asks.named = Some(Box::new(move |_, outbox| {
            *o2.borrow_mut() = Some(outbox);
            Box::new(crate::ask::NullLink)
        }))
    });
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "hi");
    cmd_return(&mut rt);
    let outbox = out.borrow_mut().take().expect("the named link started");
    outbox.send(FromAgent::Agent {
        name: "Gemini 3".into(),
    });
    outbox.send(FromAgent::Failed {
        ask: "answer:1".into(),
        error: crate::ask::AskError::Agent("quota".into()),
    });
    rt.update(|s, _| {
        s.asks.poll();
    });
    settle(&mut rt);
    // Settings call it "Gemini CLI"; the name it gives itself ("Gemini 3") never shows.
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Gemini CLI");
    assert_eq!(
        rt.state.asks.agent, "Claude Code",
        "the default keeps its name"
    );
    match &rt.state.asks.answers["answer:1"].status {
        crate::ask::Status::Failed { message, .. } => {
            assert_eq!(message, "Gemini CLI couldn't answer.")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn on_disk_notes_are_mentioned_by_their_file_id_and_files_go_as_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    std::fs::write(root.join("Trip plan.md"), "Trip plan\n\nFly on the 4th.\n").unwrap();
    std::fs::write(root.join("Ask.md"), "Ask\n").unwrap();
    std::fs::write(root.join("budget.csv"), "a,b\n").unwrap();
    let sent: SentTo = Rc::default();
    let a = sent.clone();
    let mut s = State {
        disk: Disk::Closed {
            root: root.clone(),
            named: true,
        },
        dark: Some(false),
        sidebar: false,
        asks: Asks::new(Box::new(move |_| {
            Box::new(RecFor(String::new(), a.clone()))
        })),
        ..State::default()
    };
    assert!(s.open_disk());
    let ask = s.notes.iter().find(|n| n.title() == "Ask").unwrap().id;
    s.select(ask);
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.focused = true;
    let end = doc.text.len();
    doc.set_caret(end);
    let mut rt = app_window(s, (900.0, 700.0), 1.0);
    settle(&mut rt);
    typ(&mut rt, " @tri");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "and @bud");
    rt.update(|s, _| refresh_files(s, std::time::Instant::now()));
    settle(&mut rt);
    assert_eq!(rows(&rt), ["budget.csv"]);
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "Ask @Trip plan and @budget.csv ");
    let md = rt.state.notes.open().editor.to_markdown();
    let trip = rt
        .state
        .notes
        .iter()
        .find(|n| n.title() == "Trip plan")
        .and_then(|n| n.file.clone())
        .unwrap();
    assert_eq!(
        md,
        format!(
            "Ask [@Trip plan](mindmirror:note/{trip}) and [@budget.csv](mindmirror:file/budget.csv) \n"
        )
    );
    cmd_return(&mut rt);
    let a = asks(&sent);
    let prompt = &a[0].1;
    assert!(
        texts(prompt)
            .iter()
            .any(|t| t.contains("Fly on the 4th.") && t.contains("“Trip plan”")),
        "{prompt:?}"
    );
    let links: Vec<(String, String)> = prompt
        .iter()
        .filter_map(|b| match b {
            PromptBlock::Link { uri, name } => Some((uri.clone(), name.clone())),
            _ => None,
        })
        .collect();
    let canon = root.canonicalize().unwrap();
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links[0].1, "Trip plan");
    assert!(links[0].0.ends_with("/Trip%20plan.md"), "{links:?}");
    assert_eq!(
        links[1],
        (
            crate::mention::file_uri(&canon.join("budget.csv")),
            "budget.csv".into()
        )
    );
}

#[test]
fn new_settings_restart_idle_agents_and_keep_threads_with_their_agent() {
    let (mut rt, sent) = app(&["", OTHER]);
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "one");
    cmd_return(&mut rt);
    assert!(rt.state.asks.has_named_link("gemini"));
    // Still answering: the link stays.
    rt.update(|s, _| {
        let r = roster();
        s.asks.set_roster(&r);
    });
    assert!(rt.state.asks.has_named_link("gemini"));
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Done.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
        let r = roster();
        s.asks.set_roster(&r);
    });
    assert!(!rt.state.asks.has_named_link("gemini"), "idle: it restarts");
    // A follow-up still goes to Gemini, which starts again.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\ntwo");
    });
    settle(&mut rt);
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(a.len(), 2);
    assert_eq!(a[1].0, "gemini");
}

#[test]
fn a_named_agents_permission_cards_answer_that_agent_and_keep_its_own_rules() {
    use crate::ask::{Choice, Grant, PermissionAsk};
    let (mut rt, sent) = app(&["", OTHER]);
    let out: Rc<RefCell<Option<link::Outbox>>> = Rc::default();
    let (o2, s2) = (out.clone(), sent.clone());
    rt.update(move |s, _| {
        s.asks.named = Some(Box::new(move |id, outbox| {
            *o2.borrow_mut() = Some(outbox);
            Box::new(RecFor(id.to_owned(), s2.clone()))
        }))
    });
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "find my trip notes");
    cmd_return(&mut rt);
    let outbox = out.borrow_mut().take().expect("the named link started");
    let card = |id| PermissionAsk {
        id,
        title: "Find last year's trip notes".into(),
        kind: Some("search".into()),
        paths: vec![],
        command: None,
        can_allow: true,
        input: None,
        once: true,
        grants: false,
    };
    outbox.send(FromAgent::Permission {
        ask: "answer:1".into(),
        request: card(1),
    });
    rt.update(|s, _| {
        s.asks.poll();
    });
    let mine = rt.state.asks.answers["answer:1"].permissions[0].id;
    assert_ne!(mine, 1, "the app's own id, apart from the default agent's");
    rt.update(move |s, _| {
        assert!(s.asks.permit("answer:1", mine, Choice::Always));
    });
    let permits: Vec<(String, ToAgent)> = sent
        .borrow()
        .iter()
        .filter(|(_, m)| matches!(m, ToAgent::Permit { .. }))
        .cloned()
        .collect();
    assert_eq!(
        permits,
        [("gemini".to_owned(), ToAgent::Permit { id: 1, allow: true })]
    );
    let rules = &rt.state.asks.rules;
    assert_eq!(rules.always_for("gemini"), [Grant::Kind("search".into())]);
    assert!(
        rules
            .always_for(crate::ask::permissions::CLAUDE_CODE)
            .is_empty(),
        "Claude Code wasn't given Gemini's yes"
    );
    // Gemini's next request like it is allowed by its rule; it closes nothing else.
    outbox.send(FromAgent::Permission {
        ask: "answer:1".into(),
        request: card(2),
    });
    rt.update(|s, _| {
        s.asks.poll();
    });
    assert!(rt.state.asks.answers["answer:1"].permissions.is_empty());
    assert!(
        sent.borrow()
            .iter()
            .any(|(who, m)| who == "gemini" && *m == ToAgent::Permit { id: 2, allow: true })
    );
}

#[test]
fn mentions_in_an_answer_stay_plain_text_when_kept_and_asked_from() {
    let (mut rt, sent) = app(&["Plan the shop", OTHER]);
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Ask [@Codex](mindmirror:agent/codex) about \
                    [@Groceries](mindmirror:note/note-1) and [@x](mindmirror:file/x.txt)"
                .into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    settle(&mut rt);
    let view = &rt.state.asks.answers["answer:1"].view;
    assert_eq!(view.text, "Ask @Codex about @Groceries and @x");
    assert_eq!(view.pills().count(), 0, "no live mentions in the answer");
    rt.update(|s, _| {
        let note = s.notes.open_mut();
        assert!(s.asks.keep("answer:1", &mut note.editor));
    });
    settle(&mut rt);
    let ed = &rt.state.notes.open().editor;
    assert!(
        ed.doc
            .pills()
            .all(|(_, id)| crate::mention::parse_id(id).is_none()),
        "Keep wrote no mention pills"
    );
    assert!(
        ed.to_markdown()
            .contains("Ask @Codex about @Groceries and @x")
    );
    // Asking from the kept line: the default agent, no note text, no file.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let at = doc.text.find("Ask @Codex").unwrap() + 3;
        doc.set_caret(at);
    });
    settle(&mut rt);
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(a.len(), 2);
    assert_eq!(a[1].0, "", "the same, default agent");
    assert!(!texts(&a[1].1).iter().any(|t| t.contains("I mentioned")));
    assert!(
        !a[1].1.iter().any(|b| matches!(b, PromptBlock::Link { .. })),
        "{:?}",
        a[1].1
    );
    assert!(!rt.state.asks.has_named_link("codex"));
}

#[test]
fn mentioned_notes_have_a_total_cap_per_ask() {
    let big = format!("Big\n\n{}\n", "x".repeat(60 * 1024));
    let line: String = (1..=5)
        .map(|i| format!("[@Big {i}](mindmirror:note/note-{i}) "))
        .collect();
    let mut mds = vec![line.as_str()];
    mds.extend(std::iter::repeat_n(big.as_str(), 5));
    let (mut rt, sent) = app(&mds);
    cmd_return(&mut rt);
    let a = asks(&sent);
    let notes = texts(&a[0].1)
        .iter()
        .filter(|t| t.contains("I mentioned"))
        .count();
    assert_eq!(notes, 4, "the fifth would go past the cap");
    assert_eq!(
        rt.state.asks.answers["answer:1"].notes,
        ["@Big 5 wasn't sent: the notes this ask mentions are too long together."]
    );
}

#[test]
fn a_new_default_agent_takes_its_name_rules_and_link() {
    let (mut rt, sent) = app(&["hello", OTHER]);
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::Cancelled,
        });
        let mut r = roster();
        r.default = "gemini".into();
        s.asks.set_roster(&r);
    });
    assert_eq!(rt.state.asks.agent, "Gemini CLI");
    assert_eq!(rt.state.asks.agent_id, "gemini");
    // Gemini is the default now: its mention uses the default link.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\n");
    });
    settle(&mut rt);
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Tab);
    typ(&mut rt, "hi");
    cmd_return(&mut rt);
    let a = asks(&sent);
    assert_eq!(a.last().unwrap().0, "");
    assert!(!rt.state.asks.has_named_link("gemini"));
}

#[test]
fn a_named_agents_thread_never_loads_the_default_agents_session() {
    use crate::ask::{AskEvent, AskLog, Earlier};
    struct Log(Rc<RefCell<Vec<AskEvent>>>);
    impl AskLog for Log {
        fn record(&mut self, e: &AskEvent) {
            self.0.borrow_mut().push(e.clone());
        }
    }
    let (mut rt, sent) = app(&["[@Gemini CLI](mindmirror:agent/gemini) hi", OTHER]);
    let out: Rc<RefCell<Option<link::Outbox>>> = Rc::default();
    let log: Rc<RefCell<Vec<AskEvent>>> = Rc::default();
    let (o2, s2, l2) = (out.clone(), sent.clone(), log.clone());
    rt.update(move |s, _| {
        s.asks.set_log(Box::new(Log(l2)));
        s.asks.named = Some(Box::new(move |id, outbox| {
            *o2.borrow_mut() = Some(outbox);
            Box::new(RecFor(id.to_owned(), s2.clone()))
        }));
        let earlier = Earlier {
            summary: Some("Earlier you asked about flights.".into()),
            session: Some("claude-session-1".into()),
        };
        let ed = &mut s.notes.open_mut().editor;
        let from = crate::ask::AskFrom {
            earlier: Some(earlier),
            ..Default::default()
        };
        assert!(s.asks.ask_from(ed, from));
    });
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|(_, m)| matches!(m, ToAgent::Resume { .. })),
        "Claude Code's session isn't loaded into Gemini"
    );
    let a = asks(&sent);
    assert_eq!(a[0].0, "gemini");
    assert!(
        texts(&a[0].1)
            .iter()
            .any(|t| t == "Earlier you asked about flights.")
    );
    // The session Gemini opens is logged as Gemini's.
    let outbox = out.borrow_mut().take().expect("the named link started");
    outbox.send(FromAgent::Session {
        ask: "answer:1".into(),
        session: "gemini-session-9".into(),
        resumed: false,
    });
    rt.update(|s, _| {
        s.asks.poll();
    });
    let agents: Vec<String> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            AskEvent::Session { agent, .. } => Some(agent.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(agents, ["gemini"]);
}

#[test]
fn an_implausible_session_id_in_a_history_is_never_loaded_and_the_summary_goes_instead() {
    use crate::ask::Earlier;
    let (mut rt, sent) = app(&["Where next?", OTHER]);
    rt.update(move |s, _| {
        let earlier = Earlier {
            summary: Some("Earlier you asked about flights.".into()),
            session: Some("../other/session".into()),
        };
        let ed = &mut s.notes.open_mut().editor;
        let from = crate::ask::AskFrom {
            earlier: Some(earlier),
            ..Default::default()
        };
        assert!(s.asks.ask_from(ed, from));
    });
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|(_, m)| matches!(m, ToAgent::Resume { .. })),
        "the id isn't sent to the agent"
    );
    let a = asks(&sent);
    assert!(
        texts(&a[0].1)
            .iter()
            .any(|t| t == "Earlier you asked about flights.")
    );
}

// ---------------------------------------------------------------------------------------------
// Picking an agent opens the agent window at the caret
// ---------------------------------------------------------------------------------------------

/// The open note's caret line, as drawn.
fn caret(rt: &Runtime<State>) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("note"))
        .and_then(|e| e.caret)
        .expect("caret")
}

fn window_rect(rt: &Runtime<State>) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("agent-window"))
        .map(|e| e.rect)
}

fn window_agent(rt: &Runtime<State>) -> Option<String> {
    let w = rt.state.agent_window.clone()?;
    rt.state.window_agent(&w.target)
}

#[test]
fn picking_an_agent_opens_the_agent_window_under_the_caret() {
    use crate::agent_window::{FIELD, Target};
    let (mut rt, sent) = app(&["Trip to Lisbon ", OTHER]);
    typ(&mut rt, "@gem");
    let at = caret(&rt);
    press(&mut rt, Key::Enter);
    assert_eq!(
        text(&rt),
        "Trip to Lisbon ",
        "the typed @gem is gone, no pill"
    );
    assert_eq!(rt.state.notes.open().editor.doc.pills().count(), 0);
    assert!(!in_tree(&rt, "mentions"), "the picker is gone");
    let w = rt.state.agent_window.clone().expect("the window opened");
    assert!(
        matches!(&w.target, Target::Mention(_, id) if id == "gemini"),
        "{:?}",
        w.target
    );
    assert_eq!(window_agent(&rt).as_deref(), Some("Gemini CLI"));
    let r = window_rect(&rt).expect("drawn");
    assert!(
        r[1] >= at[1] + at[3] - 0.5 && r[1] - (at[1] + at[3]) < 12.0,
        "just under the caret line: {r:?} vs {at:?}"
    );
    assert!(r[0] <= at[0] + 2.0, "from the caret: {r:?} vs {at:?}");
    assert_eq!(rt.presented_focus_key(), Some(FIELD), "typing goes to it");
    assert!(!rt.state.notes.open().editor.doc.focused);

    // Return sends to Gemini from that line; the answer lands under it.
    typ(&mut rt, "will it rain on Sunday?");
    assert_eq!(text(&rt), "Trip to Lisbon ", "nothing typed in the note");
    press(&mut rt, Key::Enter);
    assert!(rt.state.agent_window.is_none(), "Send closes it");
    assert!(rt.state.notes.open().editor.doc.focused, "back in the note");
    let a = asks(&sent);
    assert_eq!(a.len(), 1);
    assert_eq!(
        a[0].0, "gemini",
        "the picked agent, though the line names none"
    );
    let t = texts(&a[0].1);
    assert_eq!(t.last().unwrap(), "will it rain on Sunday?");
    assert!(
        t.iter()
            .any(|b| b.starts_with(crate::ask::LINE_LEAD) && b.ends_with("Trip to Lisbon")),
        "the line goes along: {t:?}"
    );
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Gemini CLI");
    let anchors: Vec<String> = rt
        .state
        .asks
        .anchors(&rt.state.notes.open().editor)
        .map(|(_, id)| id.to_owned())
        .collect();
    assert_eq!(anchors, ["answer:1"]);
    // A follow-up on that line, with ⌘Return, stays in Gemini's thread.
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    settle(&mut rt);
    assert_eq!(
        rt.state.asks.agent_id_of("answer:1"),
        "gemini",
        "the answer's thread is Gemini's"
    );
}

#[test]
fn return_after_a_bare_at_picks_the_highlighted_agent() {
    let (mut rt, _) = app(&["", OTHER]);
    typ(&mut rt, "@");
    assert_eq!(
        rt.state.picker.selected, 0,
        "the first agent is highlighted"
    );
    press(&mut rt, Key::Enter);
    assert_eq!(
        text(&rt),
        "",
        "Return picked it: no new line, and the @ is gone"
    );
    assert_eq!(window_agent(&rt).as_deref(), Some("Claude Code"));

    // Down moves the highlight; Return and Tab pick what's highlighted, bare @ or not.
    press(&mut rt, Key::Escape);
    assert!(rt.state.agent_window.is_none());
    typ(&mut rt, "@");
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.picker.selected, 1);
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "");
    assert_eq!(window_agent(&rt).as_deref(), Some("Gemini CLI"));
    press(&mut rt, Key::Escape);
    typ(&mut rt, "@");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Tab);
    assert_eq!(text(&rt), "");
    assert_eq!(window_agent(&rt).as_deref(), Some("Gemini CLI"));
}

#[test]
fn the_picked_agent_asks_even_when_the_line_names_another_agent() {
    let (mut rt, sent) = app(&["[@Claude Code](mindmirror:agent/claude-code) and ", OTHER]);
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "@Claude Code and ", "the line's own pill stays");
    assert_eq!(
        window_agent(&rt).as_deref(),
        Some("Gemini CLI"),
        "the picked agent, though the line names Claude Code"
    );
    let target = rt.state.agent_window.clone().unwrap().target;
    assert_eq!(
        crate::agent_picker::window_agent_id(&rt.state, &target).as_deref(),
        Some("gemini"),
        "its model and effort picker is Gemini's too"
    );
    typ(&mut rt, "second opinion?");
    press(&mut rt, Key::Enter);
    assert_eq!(asks(&sent)[0].0, "gemini");
}

#[test]
fn clicking_an_agent_row_opens_the_window_too() {
    let (mut rt, _) = app(&["", OTHER]);
    typ(&mut rt, "@");
    rt.click("mentions/mention-1");
    settle(&mut rt);
    assert_eq!(text(&rt), "", "the @ is gone");
    assert_eq!(window_agent(&rt).as_deref(), Some("Gemini CLI"));
    assert!(window_rect(&rt).is_some());
}

#[test]
fn notes_and_files_still_only_add_a_pill() {
    let (mut rt, _) = app(&["", OTHER]);
    typ(&mut rt, "@gro");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "@Groceries ");
    assert!(rt.state.agent_window.is_none(), "no window for a note");
    assert!(
        rt.state.notes.open().editor.doc.focused,
        "still typing in the note"
    );
}

#[test]
fn esc_in_the_window_leaves_the_note_as_before_the_at_and_asks_nothing() {
    let (mut rt, sent) = app(&["Trip to Lisbon ", OTHER]);
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "Trip to Lisbon ", "the typed @gem is gone");
    assert_eq!(
        rt.state.notes.open().editor.doc.pills().count(),
        0,
        "no pill"
    );
    typ(&mut rt, "never mind");
    press(&mut rt, Key::Escape);
    assert!(rt.state.agent_window.is_none());
    assert!(asks(&sent).is_empty());
    assert_eq!(
        text(&rt),
        "Trip to Lisbon ",
        "the note is as it was before the @"
    );
    assert!(rt.state.notes.open().editor.doc.focused, "back in the note");
    // The caret is where the @ was: typing goes on from there.
    typ(&mut rt, "hi");
    assert_eq!(text(&rt), "Trip to Lisbon hi");
}

#[test]
fn undo_after_picking_an_agent_gives_back_the_typed_at_and_never_a_pill() {
    let (mut rt, _) = app(&["Trip to Lisbon ", OTHER]);
    typ(&mut rt, "@gem");
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Escape);
    assert_eq!(text(&rt), "Trip to Lisbon ");
    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    settle(&mut rt);
    assert_eq!(
        text(&rt),
        "Trip to Lisbon @gem",
        "one step back: what was typed"
    );
    assert_eq!(
        rt.state.notes.open().editor.doc.pills().count(),
        0,
        "no pill, whole or half"
    );
    rt.update(|s, _| s.notes.open_mut().editor.doc.redo());
    settle(&mut rt);
    assert_eq!(text(&rt), "Trip to Lisbon ");
}

#[test]
fn on_a_line_with_that_agents_answer_the_window_follows_up_in_it() {
    use crate::agent_window::Target;
    let (mut rt, sent) = app(&["First question", OTHER]);
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "An answer.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    settle(&mut rt);
    // Back on the question's line, after the answer's mark.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find('\n').unwrap_or(doc.text.len());
        doc.focused = true;
        doc.set_caret(end);
    });
    settle(&mut rt);
    typ(&mut rt, " @cla");
    press(&mut rt, Key::Enter);
    let w = rt.state.agent_window.clone().expect("open");
    assert_eq!(
        w.target,
        Target::Answer("answer:1".into()),
        "same agent: a follow-up"
    );
    typ(&mut rt, "say more");
    press(&mut rt, Key::Enter);
    let a = asks(&sent);
    assert_eq!(a.len(), 2);
    assert_eq!(a[1].0, "", "Claude Code's own link");
    assert_eq!(
        texts(&a[1].1),
        ["say more"],
        "a follow-up turn in that session"
    );

    // Another agent on the same line asks that agent from the line instead.
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find('\n').unwrap_or(doc.text.len());
        doc.set_caret(end);
    });
    settle(&mut rt);
    typ(&mut rt, " @gem");
    press(&mut rt, Key::Enter);
    let w = rt.state.agent_window.clone().expect("open");
    assert!(
        matches!(&w.target, Target::Mention(_, id) if id == "gemini"),
        "{:?}",
        w.target
    );
    assert_eq!(window_agent(&rt).as_deref(), Some("Gemini CLI"));
    typ(&mut rt, "second opinion?");
    press(&mut rt, Key::Enter);
    let a = asks(&sent);
    assert_eq!(a.len(), 3);
    assert_eq!(
        a[2].0, "gemini",
        "Gemini asks, though the line names Claude Code first"
    );
    assert_eq!(texts(&a[2].1).last().unwrap(), "second opinion?");
}

/// Whether `r` covers any of the caret line `line` (top to bottom).
fn covers(r: [f32; 4], line: [f32; 4]) -> bool {
    r[1] < line[1] + line[3] - 0.5 && r[1] + r[3] > line[1] + 0.5
}

#[test]
fn near_the_bottom_the_window_flips_above_the_caret_line_without_covering_it() {
    let long: String = (1..=60).map(|i| format!("Line {i}\n")).collect();
    let note = format!("Long note\n{long}Ask ");
    let (mut rt, _) = app(&[note.as_str(), OTHER]);
    typ(&mut rt, "@gem");
    let line = caret(&rt);
    assert!(
        line[1] > 600.0,
        "the caret is near the window's bottom: {line:?}"
    );
    press(&mut rt, Key::Enter);
    let r = window_rect(&rt).expect("drawn");
    assert!(r[1] + r[3] <= 700.0 + 0.5, "inside the window: {r:?}");
    assert!(
        !covers(r, line),
        "the line stays in view: {r:?} vs {line:?}"
    );
    assert!(
        r[1] + r[3] <= line[1] + 0.5,
        "flipped above it: {r:?} vs {line:?}"
    );
}

#[test]
fn near_the_right_edge_the_window_shifts_left_under_the_caret_line() {
    let (mut rt, _) = app(&[
        "Flights to Lisbon on Friday evening, then on to Porto by train for the weekend ",
        OTHER,
    ]);
    typ(&mut rt, "@gem");
    let line = caret(&rt);
    assert!(
        line[0] + crate::agent_window::WIDTH > 900.0,
        "the window wouldn't fit at the caret: {line:?}"
    );
    press(&mut rt, Key::Enter);
    let r = window_rect(&rt).expect("drawn");
    assert!(r[0] + r[2] <= 900.0 + 0.5, "inside the window: {r:?}");
    assert!(
        !covers(r, line),
        "the line stays in view: {r:?} vs {line:?}"
    );
    assert!(
        r[1] >= line[1] + line[3] - 0.5,
        "still under it: {r:?} vs {line:?}"
    );
}

#[test]
fn after_a_default_switch_the_window_on_an_old_answer_picks_for_the_new_default() {
    use crate::agent_window::Target;
    use mm_acp::{OptionKind, OptionValue, SessionOption};
    let (mut rt, _) = app(&["First question", OTHER]);
    cmd_return(&mut rt);
    let model = SessionOption {
        id: "model".into(),
        name: "Model".into(),
        description: None,
        kind: OptionKind::Model,
        current: "opus".into(),
        values: vec![OptionValue {
            id: "opus".into(),
            name: "Opus".into(),
            description: None,
        }],
    };
    rt.update(move |s, _| {
        let thread = s.asks.answers["answer:1"].thread;
        s.asks.receive(FromAgent::Options {
            thread,
            options: vec![model],
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    settle(&mut rt);
    assert_eq!(
        crate::agent_picker::window_agent_id(&rt.state, &Target::Answer("answer:1".into()))
            .as_deref(),
        Some("claude-code")
    );
    assert!(rt.state.asks.options_of("answer:1").is_some());
    // Gemini becomes the default while nothing runs: Claude Code's link stops.
    rt.update(|s, _| {
        let mut r = roster();
        r.default = "gemini".into();
        s.roster = r.clone();
        s.asks.set_roster(&r);
    });
    settle(&mut rt);
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find('\n').unwrap_or(doc.text.len());
        doc.focused = true;
        doc.set_caret(end);
    });
    settle(&mut rt);
    typ(&mut rt, " @gem");
    press(&mut rt, Key::Enter);
    let w = rt.state.agent_window.clone().expect("open");
    assert_eq!(
        w.target,
        Target::Answer("answer:1".into()),
        "the new default follows up"
    );
    assert_eq!(
        crate::agent_picker::window_agent_id(&rt.state, &w.target).as_deref(),
        Some("gemini"),
        "the picker is Gemini's, not the stopped Claude Code's"
    );
    assert!(
        rt.state.asks.options_of("answer:1").is_none(),
        "Claude Code's old session settings are gone"
    );
    assert!(
        !in_tree(&rt, "agent-window-pick-model"),
        "no stale Claude Code model"
    );
}

#[test]
fn switching_the_default_while_an_answer_runs_the_window_names_where_the_turn_goes() {
    use crate::agent_picker::window_agent_id;
    use crate::agent_window::Target;
    let (mut rt, sent) = app(&["First question\nStill running", OTHER]);
    // answer:1 on the first line, finished; answer:2 on the second, still coming in.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find('\n').unwrap();
        doc.set_caret(end);
    });
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find("running").unwrap() + "running".len();
        doc.set_caret(end);
    });
    settle(&mut rt);
    cmd_return(&mut rt);
    assert!(rt.state.asks.answers["answer:2"].status.in_flight());
    // Gemini becomes the default; Claude Code keeps running until answer:2 ends.
    rt.update(|s, _| {
        let mut r = roster();
        r.default = "gemini".into();
        s.roster = r.clone();
        s.asks.set_roster(&r);
    });
    settle(&mut rt);
    assert!(rt.state.asks.has_link(), "the old default still runs");
    assert_eq!(rt.state.asks.running_default(), "claude-code");
    let to_line_one = |rt: &mut Runtime<State>| {
        rt.update(|s, _| {
            let doc = &mut s.notes.open_mut().editor.doc;
            let end = doc.text.find('\n').unwrap();
            doc.focused = true;
            doc.set_caret(end);
        });
        settle(rt);
    };
    let label = |rt: &Runtime<State>| window_agent(rt).unwrap_or_default();
    let picker = |rt: &Runtime<State>| {
        let t = rt.state.agent_window.clone().unwrap().target;
        window_agent_id(&rt.state, &t).unwrap_or_default()
    };

    // Right-click on answer:1: a follow-up, which goes to the running Claude Code link.
    rt.update(|s, tx| {
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Answer("answer:1".into()),
            tx,
        )
    });
    settle(&mut rt);
    assert_eq!(
        label(&rt),
        "Claude Code",
        "named for the agent that answers"
    );
    assert_eq!(picker(&rt), "claude-code");
    typ(&mut rt, "more");
    press(&mut rt, Key::Enter);

    // @Gemini on that line: Gemini answers, on its own link.
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    to_line_one(&mut rt);
    typ(&mut rt, " @gem");
    press(&mut rt, Key::Enter);
    let w = rt.state.agent_window.clone().expect("open");
    assert!(
        matches!(&w.target, Target::Mention(_, id) if id == "gemini"),
        "{:?}",
        w.target
    );
    assert_eq!(label(&rt), "Gemini CLI");
    assert_eq!(picker(&rt), "gemini");
    typ(&mut rt, "second opinion");
    press(&mut rt, Key::Enter);
    let a = asks(&sent);
    assert_eq!(
        a.last().unwrap().0,
        "gemini",
        "Gemini, not the old Claude Code link"
    );
    assert_eq!(
        texts(&a.last().unwrap().1).last().unwrap(),
        "second opinion"
    );

    // A line that names no agent goes to the running Claude Code link, and the window says so.
    rt.update(|s, tx| {
        let at = s.notes.open().editor.doc.text.find("Still").unwrap();
        s.open_agent_window(
            rune::PointerPress { x: 200.0, y: 200.0 },
            Target::Line(at),
            tx,
        )
    });
    settle(&mut rt);
    assert_eq!(label(&rt), "Claude Code");
    assert_eq!(picker(&rt), "claude-code");
    press(&mut rt, Key::Escape);

    // Once answer:2 and the follow-up queued behind it end, Claude Code stops and the window
    // names Gemini again.
    for _ in 0..2 {
        rt.update(|s, _| {
            let ids: Vec<String> = s.asks.answers.keys().cloned().collect();
            for id in ids {
                s.asks.receive(FromAgent::Done {
                    ask: id,
                    stop: mm_acp::StopReason::EndTurn,
                });
            }
            s.asks.poll();
        });
        settle(&mut rt);
    }
    let more: Vec<String> = sent
        .borrow()
        .iter()
        .filter_map(|(who, m)| match m {
            ToAgent::Ask { prompt, .. }
                if texts(prompt).last().map(String::as_str) == Some("more") =>
            {
                Some(who.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        more,
        [""],
        "the follow-up went to the running Claude Code link"
    );
    assert!(
        !rt.state.asks.has_link(),
        "Claude Code stopped once idle: {:?}",
        rt.state
            .asks
            .answers
            .iter()
            .map(|(k, a)| (k.clone(), a.status.clone(), a.ending, a.queued, a.thread))
            .collect::<Vec<_>>()
    );
    {
        rt.update(|s, tx| {
            let at = s.notes.open().editor.doc.text.find("Still").unwrap();
            s.open_agent_window(
                rune::PointerPress { x: 200.0, y: 200.0 },
                Target::Line(at),
                tx,
            )
        });
        settle(&mut rt);
        assert_eq!(label(&rt), "Gemini CLI");
        assert_eq!(picker(&rt), "gemini");
    }
}

/// The `end` events recorded for the open note so far, as their `agent`s.
fn ends_signed(rt: &mut Runtime<State>) -> Vec<String> {
    let mut out = Vec::new();
    rt.update(|s, _| {
        let open = s.notes.open_id();
        s.history.take(open, &s.asks.agent);
        out = s
            .history
            .pending(open)
            .iter()
            .filter(|e| e.kind == "end")
            .map(|e| e.data["agent"].as_str().unwrap_or_default().to_owned())
            .collect();
    });
    out
}

#[test]
fn history_signs_an_at_agents_answer_with_that_agents_settings_name() {
    let (mut rt, sent) = app(&[GEMINI_LINE, OTHER]);
    typ(&mut rt, "what's the weather");
    cmd_return(&mut rt);
    assert_eq!(asks(&sent)[0].0, "gemini");
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Sunny.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
    });
    settle(&mut rt);
    assert_eq!(ends_signed(&mut rt), ["Gemini CLI"]);
}

#[test]
fn history_signs_an_answer_that_ends_after_a_switch_with_the_agent_that_wrote_it() {
    let (mut rt, _) = app(&["What should I pack?", OTHER]);
    cmd_return(&mut rt);
    assert!(rt.state.asks.answers["answer:1"].status.in_flight());
    // Gemini becomes the default while Claude Code still answers.
    rt.update(|s, _| {
        let mut r = roster();
        r.default = "gemini".into();
        s.roster = r.clone();
        s.asks.set_roster(&r);
    });
    settle(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: mm_acp::StopReason::EndTurn,
        });
        // The old link stops before the history is written.
        s.asks.poll();
    });
    settle(&mut rt);
    assert!(!rt.state.asks.has_link(), "Claude Code's link stopped");
    assert_eq!(ends_signed(&mut rt), ["Claude Code"]);
    // The answer still reads as Claude Code's, though a follow-up would go to Gemini.
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Claude Code");
    assert_eq!(rt.state.asks.follow_up_agent_of("answer:1"), "Gemini CLI");
}

#[test]
fn the_line_window_names_a_running_default_removed_from_settings_by_its_last_name() {
    use crate::agent_window::Target;
    let (mut rt, _) = app(&["What should I pack?\nAnd shoes?", OTHER]);
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find('\n').unwrap();
        doc.set_caret(end);
    });
    cmd_return(&mut rt);
    assert!(rt.state.asks.answers["answer:1"].status.in_flight());
    // Claude Code is removed from settings mid-turn; Gemini is the default now.
    rt.update(|s, _| {
        let r = Roster {
            agents: vec![RosterAgent::new("gemini", "Gemini CLI")],
            default: "gemini".into(),
        };
        s.roster = r.clone();
        s.asks.set_roster(&r);
    });
    settle(&mut rt);
    assert_eq!(rt.state.asks.running_default(), "claude-code");
    let at = rt.state.notes.open().editor.doc.text.find("shoes").unwrap();
    assert_eq!(
        rt.state.window_agent(&Target::Line(at)).as_deref(),
        Some("Claude Code"),
        "where the ask goes: the old link, by its last Settings name"
    );
}

#[test]
fn the_window_opens_where_the_at_was_not_where_the_typed_query_ended() {
    let (mut rt, _) = app(&["Trip to Lisbon ", OTHER]);
    let at = caret(&rt);
    typ(&mut rt, "@gemini");
    let end = caret(&rt);
    assert!(end[0] - at[0] > 30.0, "the query is wide: {at:?} {end:?}");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "Trip to Lisbon ");
    let r = window_rect(&rt).expect("drawn");
    assert!(
        (r[0] - at[0]).abs() < 2.0,
        "starts where the @ was ({}), not where @gemini ended ({}): {r:?}",
        at[0],
        end[0]
    );
    assert!(r[1] >= at[1] + at[3] - 0.5, "under the line: {r:?}");
    assert_eq!(
        rt.presented_focus_key(),
        Some(crate::agent_window::FIELD),
        "typing goes to the window"
    );
}

#[test]
fn keys_typed_right_after_picking_an_agent_go_to_its_window() {
    let key = |rt: &mut Runtime<State>, k: Key, cmd: bool| {
        rt.key(KeyEvent {
            key: k,
            mods: Mods {
                cmd,
                ..Mods::default()
            },
        })
    };
    let (mut rt, sent) = app(&["Trip to Lisbon ", OTHER]);
    typ(&mut rt, "@gem");
    // Return, then keys a frame apart, as a fast typist sends them: no
    // poll runs and nothing settles in between.
    key(&mut rt, Key::Enter, false);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.agent_window.is_some(), "open on the same frame");
    for c in ["h", "i"] {
        key(&mut rt, Key::Text(c.into()), false);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.agent_text.text, "hi", "typed into the window");
    assert_eq!(text(&rt), "Trip to Lisbon ", "nothing typed in the note");
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    let a = asks(&sent);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].0, "gemini");
    assert_eq!(texts(&a[0].1).last().unwrap(), "hi");
    assert!(rt.state.agent_window.is_none(), "Send closed it");

    // ⌘Return or Esc right after a pick never asks from the note.
    let (mut rt, sent) = app(&["Trip to Lisbon ", OTHER]);
    typ(&mut rt, "@gem");
    key(&mut rt, Key::Enter, false);
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Enter, true);
    settle(&mut rt);
    assert!(asks(&sent).is_empty(), "the default agent wasn't asked");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.agent_window.is_none(), "Esc closed the window");
    assert_eq!(text(&rt), "Trip to Lisbon ");
}

#[test]
fn an_agent_in_the_text_shows_as_itself_and_the_note_keeps_its_words() {
    let md = "[@Gemini CLI](mindmirror:agent/gemini) and [@Gone](mindmirror:agent/gone), look.";
    let (mut rt, _) = app(&[md]);
    let width = |rt: &Runtime<State>, id: &str| {
        let doc = &rt.state.notes.open().editor.doc;
        let (r, _) = doc.pills().find(|(_, p)| *p == id).expect("a mention");
        doc.text[r].to_owned()
    };
    rt.update(|s, _| {
        s.roster.agents[1].emoji = Some("🔮".into());
        s.asks.set_roster(&s.roster);
    });
    settle(&mut rt);
    // Its words are still there to copy, read out and save.
    assert_eq!(width(&rt, "at:agent:gemini"), "@Gemini CLI");
    assert_eq!(rt.state.notes.open().editor.to_markdown().trim(), md);

    // An answer of its carries the emoji, with the name for a screen reader; one from an agent
    // removed from settings meanwhile keeps both.
    rt.update(|s, _| {
        let end = s.notes.open().editor.doc.text.len();
        s.notes.open_mut().editor.doc.set_caret(end);
    });
    cmd_return(&mut rt);
    rt.update(|s, _| {
        s.roster.agents.truncate(1);
        s.asks.set_roster(&s.roster);
    });
    settle(&mut rt);
    let face = rt.state.asks.face_of("answer:1");
    assert_eq!(face.name, "Gemini CLI");
    assert_eq!(face.emoji.as_deref(), Some("🔮"));
    assert!(rt.find("answer:1/agent").is_some());
}
