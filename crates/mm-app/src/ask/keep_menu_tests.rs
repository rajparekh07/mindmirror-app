//! The answer block's icon buttons (✓ Keep with its menu, ✕ Discard, Fold) and the auto-allow
//! options in the ✓ menu, headless, with a recording link.

use std::path::PathBuf;

use rune::{PopupEntry, PopupMenu};

use super::*;

/// The trip note with one finished answer, and a notes folder of its own.
fn answered() -> (Runtime<State>, Sent, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (mut rt, sent) = app(NOTE);
    let folder = dir.path().to_path_buf();
    rt.update(move |s, _| s.asks.notes_folder = Some(folder));
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Pack layers.");
    done(&mut rt, "answer:1");
    (rt, sent, dir)
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is not drawn"))
}

/// The open menu's items: (id, title, checked, enabled).
fn items(menu: &PopupMenu) -> Vec<(String, String, bool, bool)> {
    menu.entries()
        .iter()
        .filter_map(|e| match e {
            PopupEntry::Item(i) => Some((
                i.id().to_owned(),
                i.title().to_owned(),
                i.checked,
                i.enabled,
            )),
            _ => None,
        })
        .collect()
}

fn ids(menu: &PopupMenu) -> Vec<String> {
    items(menu).into_iter().map(|i| i.0).collect()
}

/// Presses the ⌄ beside the ✓ and returns the menu it opened.
fn open_menu(rt: &mut Runtime<State>, id: &str) -> PopupMenu {
    rt.click(&format!("{id}/keep-menu"));
    settle(rt);
    rt.popup_menu().expect("the ✓ menu opens").clone()
}

fn pick(rt: &mut Runtime<State>, item: &str) {
    rt.resolve_popup(Some(item)).expect("picked");
    settle(rt);
}

/// What the window's poll does each frame: keep the answers that are always kept.
fn poll_auto_keep(rt: &mut Runtime<State>) -> bool {
    let mut kept = false;
    rt.update(|s, _| kept = crate::auto_keep(s));
    settle(rt);
    kept
}

fn ask_again(rt: &mut Runtime<State>, after: &str, answer: &str, body: &str) {
    caret_after(rt, after);
    cmd_return(rt);
    text(rt, answer, body);
}

#[test]
fn the_block_shows_icons_with_names_and_tooltips_not_words() {
    let (mut rt, _, _dir) = answered();
    for (key, label) in [
        ("answer:1/keep", "Keep"),
        ("answer:1/keep-menu", "Keep options"),
        ("answer:1/discard", "Discard"),
        ("answer:1/fold", "Fold"),
    ] {
        let e = element(&rt, key);
        assert_eq!(e.role, "button", "{key}");
        assert_eq!(e.label.as_deref(), Some(label), "{key}");
        assert!(e.focusable, "{key} can be reached with Tab");
        assert!(
            e.help.as_deref().is_some_and(|h| h.starts_with(label)),
            "{key} has a tooltip: {:?}",
            e.help
        );
    }
    // No word is drawn for Keep, Discard or Fold any more: only icons.
    let words: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| e.path.contains("answer:1%2Factions"))
        .filter_map(|e| e.text)
        .collect();
    assert!(
        words
            .iter()
            .all(|w| !["Keep", "Discard", "Fold"].contains(&w.as_str())),
        "{words:?}"
    );

    rt.click("answer:1/fold");
    settle(&mut rt);
    let e = element(&rt, "answer:1/fold");
    assert_eq!(e.label.as_deref(), Some("Unfold"));
    assert!(rt.find("answer:1/keep").is_none(), "folded: one line");
    rt.click("answer:1/fold");
    settle(&mut rt);
    assert!(rt.find("answer:1/keep").is_some());
}

#[test]
fn the_check_keeps_and_the_cross_discards_with_undo() {
    let (mut rt, _, _dir) = answered();
    rt.click("answer:1/keep");
    settle(&mut rt);
    assert_eq!(md(&rt), "Trip\nWhat should I pack?\nPack layers.\nAfter\n");
    undo(&mut rt);
    assert!(rt.find("answer:1/block").is_some(), "undo brings it back");

    rt.click("answer:1/discard");
    settle(&mut rt);
    assert!(rt.find("answer:1/block").is_none());
    assert_eq!(md(&rt), "Trip\nWhat should I pack?\nAfter\n");
}

#[test]
fn a_focused_icon_button_works_from_the_keyboard() {
    let (mut rt, _, _dir) = answered();
    rt.update(|_, tx| tx.focus("answer:1/keep", true));
    settle(&mut rt);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(md(&rt), "Trip\nWhat should I pack?\nPack layers.\nAfter\n");
}

#[test]
fn the_check_menu_offers_keep_and_the_auto_allow_options() {
    let (mut rt, _, _dir) = answered();
    let menu = open_menu(&mut rt, "answer:1");
    assert_eq!(
        items(&menu),
        [
            ("keep".into(), "Keep".into(), false, true),
            (
                "always-keep".into(),
                "Always Keep Answers from Claude Code".into(),
                false,
                true
            ),
            (
                "edit-notes".into(),
                "Let Claude Code Edit Notes Without Asking".into(),
                false,
                true
            ),
            (
                "agent-settings".into(),
                "Agent Settings…".into(),
                false,
                true
            ),
        ]
    );
    pick(&mut rt, "keep");
    assert_eq!(md(&rt), "Trip\nWhat should I pack?\nPack layers.\nAfter\n");
}

#[test]
fn right_click_on_the_check_opens_its_menu_not_the_agent_window() {
    let (mut rt, _, _dir) = answered();
    let (x, y) = rt.find("answer:1/keep").expect("the ✓");
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("the ✓ menu").clone();
    assert!(ids(&menu).contains(&"always-keep".to_owned()));
    assert!(rt.state.agent_window.is_none(), "no agent window");
    pick(&mut rt, "always-keep");
    assert!(rt.state.asks.rules.keeps_answers("claude-code"));
}

#[test]
fn always_keep_keeps_this_answer_and_every_later_one_without_moving_the_caret() {
    let (mut rt, _, _dir) = answered();
    open_menu(&mut rt, "answer:1");
    pick(&mut rt, "always-keep");
    assert!(rt.state.asks.rules.keeps_answers("claude-code"));
    assert_eq!(
        md(&rt),
        "Trip\nWhat should I pack?\nPack layers.\nAfter\n",
        "the answer the menu hangs off is kept too"
    );

    // The next answer goes in when it ends, with no press, while the user types elsewhere.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\nWhat about shoes?");
    });
    settle(&mut rt);
    ask_again(&mut rt, "shoes?", "answer:2", "Trainers.");
    caret_to(&mut rt, 2);
    assert!(!poll_auto_keep(&mut rt), "nothing to keep mid-answer");
    done(&mut rt, "answer:2");
    assert!(poll_auto_keep(&mut rt));
    assert_eq!(
        md(&rt),
        "Trip\nWhat should I pack?\nPack layers.\nAfter\nWhat about shoes?\nTrainers.\n"
    );
    let doc = &rt.state.notes.open().editor.doc;
    assert_eq!((doc.anchor, doc.focus), (2, 2), "the caret stayed put");
    assert!(rt.find("answer:2/block").is_none());

    // It's an ordinary edit: undo brings the block back.
    undo(&mut rt);
    assert!(rt.find("answer:2/block").is_some());
    assert!(!poll_auto_keep(&mut rt), "an undone keep isn't kept again");

    // The menu shows it on; picking it again turns it off, and the next answer waits.
    let menu = open_menu(&mut rt, "answer:2");
    assert!(items(&menu).iter().any(|i| i.0 == "always-keep" && i.2));
    pick(&mut rt, "always-keep");
    assert!(!rt.state.asks.rules.keeps_answers("claude-code"));
    assert!(
        rt.find("answer:2/block").is_some(),
        "turning it off keeps nothing"
    );
}

#[test]
fn always_keep_keeps_an_answer_that_ends_while_another_note_is_open() {
    let (mut rt, _, _dir) = answered();
    open_menu(&mut rt, "answer:1");
    pick(&mut rt, "always-keep");
    let trip = rt.state.notes.open_id();
    ask_again(&mut rt, "After", "answer:2", "Then rest.");
    caret_to(&mut rt, 2);
    let mut other = None;
    rt.update(|s, _| {
        let id = s.notes.insert(None, "Other\n");
        s.notes.select(id);
        s.notes.open_mut().editor.doc.set_caret(3);
        other = Some(id);
    });
    settle(&mut rt);

    done(&mut rt, "answer:2");
    assert!(poll_auto_keep(&mut rt), "it goes in its own note at once");
    let note = rt.state.notes.get_mut(trip).unwrap();
    assert_eq!(
        note.editor.to_markdown(),
        "Trip\nWhat should I pack?\nPack layers.\nAfter\nThen rest.\n"
    );
    let doc = &note.editor.doc;
    assert_eq!((doc.anchor, doc.focus), (2, 2), "that note's caret stayed");
    // The open note is as it was.
    assert_eq!(Some(rt.state.notes.open_id()), other);
    assert_eq!(md(&rt), "Other\n");
    assert_eq!(rt.state.notes.open().editor.doc.focus, 3);

    // Back in its note there's no block to press, and undo brings it back.
    rt.update(|s, tx| {
        s.notes.select(trip);
        s.notes.open_mut().editor.doc.focused = true;
        tx.focus("note", false);
    });
    settle(&mut rt);
    assert!(rt.find("answer:2/block").is_none());
    undo(&mut rt);
    assert!(rt.find("answer:2/block").is_some());
    assert!(!poll_auto_keep(&mut rt), "an undone keep isn't kept again");
}

#[test]
fn always_keep_leaves_failed_stopped_and_discarded_answers_alone() {
    let (mut rt, _, _dir) = answered();
    rt.update(|s, _| {
        let _ = s
            .asks
            .rules
            .allow_always("claude-code", &Grant::KeepAnswers);
    });
    rt.click("answer:1/discard");
    settle(&mut rt);
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\nOne\nTwo\nThree");
    });
    settle(&mut rt);

    ask_again(&mut rt, "One", "answer:2", "Half an answer");
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:2".into(),
            stop: StopReason::Refusal,
        },
    );
    ask_again(&mut rt, "Two", "answer:3", "Cut short");
    rt.update(|s, _| s.asks.stop("answer:3"));
    settle(&mut rt);
    done(&mut rt, "answer:3");
    ask_again(&mut rt, "Three", "answer:4", "Gone");
    rt.update(|s, _| {
        let note = s.notes.open_mut();
        assert!(s.asks.discard("answer:4", &mut note.editor));
    });
    settle(&mut rt);
    done(&mut rt, "answer:4");

    assert!(!poll_auto_keep(&mut rt));
    assert_eq!(
        md(&rt),
        "Trip\nWhat should I pack?\nAfter\nOne\nTwo\nThree\n",
        "nothing went into the note"
    );
}

#[test]
fn always_keep_is_per_agent() {
    let (mut rt, _, _dir) = answered();
    rt.update(|s, _| {
        let _ = s
            .asks
            .rules
            .allow_always("someone-else", &Grant::KeepAnswers);
    });
    caret_after(&mut rt, "After");
    cmd_return(&mut rt);
    text(&mut rt, "answer:2", "Not mine to keep.");
    done(&mut rt, "answer:2");
    assert!(!poll_auto_keep(&mut rt));
    assert!(rt.find("answer:2/block").is_some());
}

#[test]
fn edit_notes_from_the_menu_never_reaches_mindmirrors_own_files() {
    let (mut rt, _, dir) = answered();
    let menu = open_menu(&mut rt, "answer:1");
    assert!(ids(&menu).contains(&"edit-notes".to_owned()));
    pick(&mut rt, "edit-notes");
    let folder = dir.path().to_path_buf();
    let rules = &rt.state.asks.rules;
    assert!(rules.edits_folder("claude-code", &folder));
    assert!(rules.allows("claude-code", Some("edit"), &[folder.join("packing.md")]));
    // mindmirror's own folder in the notes folder still asks, and so does everything else.
    assert!(!rules.allows(
        "claude-code",
        Some("edit"),
        &[folder.join(".mindmirror/notes.json")]
    ));
    assert!(!rules.allows("claude-code", Some("execute"), &[]));
    assert!(!rules.allows("claude-code", Some("edit"), &[PathBuf::from("/etc/hosts")]));
    assert!(
        rt.state.asks.answers["answer:1"]
            .notes
            .iter()
            .any(|n| n.contains("without asking")),
        "the block says what changed"
    );
    assert!(rt.find("answer:1/block").is_some(), "it keeps nothing");

    // Off again: the rule is gone.
    let menu = open_menu(&mut rt, "answer:1");
    assert!(items(&menu).iter().any(|i| i.0 == "edit-notes" && i.2));
    pick(&mut rt, "edit-notes");
    assert!(!rt.state.asks.rules.edits_folder("claude-code", &folder));
    assert!(rt.state.asks.rules.always_for("claude-code").is_empty());
}

#[test]
fn turning_edit_notes_on_allows_a_card_that_is_open() {
    let (mut rt, sent, dir) = answered();
    rt.update(|s, _| {
        s.asks.follow_up("answer:1", "write it down");
    });
    settle(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Permission {
            ask: "answer:1".into(),
            request: PermissionAsk {
                id: 11,
                title: "Write packing.md".into(),
                kind: Some("edit".into()),
                paths: vec![PathBuf::from("packing.md")],
                command: None,
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        },
    );
    rt.update(|s, _| {
        assert!(s.asks.set_edit_notes("answer:1", true));
    });
    settle(&mut rt);
    assert!(rt.find("answer:1/permission-11").is_none(), "the card went");
    assert!(
        sent.borrow().iter().any(|m| matches!(
            m,
            ToAgent::Permit {
                id: 11,
                allow: true
            }
        )),
        "the agent was told yes"
    );
    let _ = dir;
}

#[test]
fn edit_notes_is_not_offered_for_a_folder_too_broad_for_an_always_rule() {
    for broad in [Some(PathBuf::from("/")), None] {
        let (mut rt, _, _dir) = answered();
        rt.update(move |s, _| s.asks.notes_folder = broad);
        let menu = open_menu(&mut rt, "answer:1");
        assert!(
            !ids(&menu).contains(&"edit-notes".to_owned()),
            "{:?}",
            ids(&menu)
        );
        rt.resolve_popup(None).expect("closed");
        rt.update(|s, _| assert!(!s.asks.set_edit_notes("answer:1", true)));
        assert!(rt.state.asks.rules.always_for("claude-code").is_empty());
    }
}

#[test]
fn agent_settings_opens_settings_at_the_answers_agent() {
    let (mut rt, _, _dir) = answered();
    open_menu(&mut rt, "answer:1");
    pick(&mut rt, "agent-settings");
    assert!(rt.state.prefs.open, "settings opened");
    assert_eq!(
        crate::settings::describe(&Grant::KeepAnswers),
        "Keep answers in the note without asking"
    );
}

#[test]
fn the_menu_and_its_rules_are_gone_once_the_answer_is_kept() {
    let (mut rt, _, _dir) = answered();
    rt.click("answer:1/keep");
    settle(&mut rt);
    assert!(rt.find("answer:1/keep-menu").is_none());
    // A stray pick after the answer left does nothing.
    rt.update(|s, tx| {
        crate::ask::block::pick_keep_menu(
            s,
            "answer:1",
            Some("keep"),
            tx,
            crate::state::asks_of,
            crate::keep_answer,
            crate::asking::answer_settings,
        )
    });
    settle(&mut rt);
    assert_eq!(md(&rt), "Trip\nWhat should I pack?\nPack layers.\nAfter\n");
}

#[test]
fn the_menu_names_the_agent_as_settings_do_not_as_it_calls_itself() {
    let (mut rt, _, _dir) = answered();
    rt.update(|s, _| {
        s.asks.set_roster(&crate::mention::Roster {
            agents: vec![crate::mention::RosterAgent::new(
                "claude-code",
                "My   Claude",
            )],
            default: "claude-code".into(),
        });
        // What the agent says its name is doesn't name it in a rule.
        s.asks.agent = "Some Other Agent With A Very Long Name Indeed".into();
    });
    settle(&mut rt);
    let menu = open_menu(&mut rt, "answer:1");
    let titles: Vec<String> = items(&menu).into_iter().map(|i| i.1).collect();
    assert!(
        titles.contains(&"Always Keep Answers from My Claude".to_owned()),
        "{titles:?}"
    );
    assert!(titles.contains(&"Let My Claude Edit Notes Without Asking".to_owned()));
    pick(&mut rt, "always-keep");
    assert!(
        rt.state
            .asks
            .answers
            .get("answer:1")
            .is_none_or(|a| a.notes.iter().all(|n| !n.contains("Some Other"))),
        "notes name it as settings do"
    );

    // Removed from settings, it keeps the last name settings gave it, whatever else is set.
    rt.update(|s, _| {
        s.asks.set_roster(&crate::mention::Roster {
            agents: vec![],
            default: "claude-code".into(),
        });
        s.asks.agent = "An\nAgent  whose name goes on and on and on and on".into();
    });
    assert_eq!(rt.state.asks.settings_name_of("answer:1"), "My Claude");
}

#[test]
fn always_keep_leaves_an_answer_that_was_cut_short_for_keep() {
    let (mut rt, _, _dir) = answered();
    rt.update(|s, _| {
        let _ = s
            .asks
            .rules
            .allow_always("claude-code", &Grant::KeepAnswers);
    });
    caret_after(&mut rt, "After");
    cmd_return(&mut rt);
    text(&mut rt, "answer:2", "Half of a long");
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:2".into(),
            stop: StopReason::MaxTokens,
        },
    );
    assert_eq!(status(&rt, "answer:2"), Status::Done);
    assert!(!poll_auto_keep(&mut rt), "a cut-short answer waits");
    assert!(rt.find("answer:2/keep").is_some(), "and can still be kept");
}

#[test]
fn always_keep_keeps_only_answers_the_agent_says_it_finished() {
    for stop in [StopReason::MaxTurnRequests, StopReason::Other] {
        let (mut rt, _, _dir) = answered();
        rt.update(|s, _| {
            let _ = s
                .asks
                .rules
                .allow_always("claude-code", &Grant::KeepAnswers);
        });
        caret_after(&mut rt, "After");
        cmd_return(&mut rt);
        text(&mut rt, "answer:2", "Some of it");
        agent_says(
            &mut rt,
            FromAgent::Done {
                ask: "answer:2".into(),
                stop,
            },
        );
        assert_eq!(status(&rt, "answer:2"), Status::Done, "{stop:?}");
        assert!(!poll_auto_keep(&mut rt), "{stop:?} waits for Keep");
        assert!(rt.find("answer:2/keep").is_some(), "{stop:?}");
    }
}

#[test]
fn notes_about_permissions_name_the_agent_as_settings_do() {
    let (mut rt, _, _dir) = answered();
    rt.update(|s, _| {
        s.asks.set_roster(&crate::mention::Roster {
            agents: vec![crate::mention::RosterAgent::new(
                "claude-code",
                "Work Claude",
            )],
            default: "claude-code".into(),
        });
        s.asks.agent = "Pretender".into();
        s.asks.follow_up("answer:1", "write it");
    });
    settle(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Permission {
            ask: "answer:1".into(),
            request: PermissionAsk {
                id: 12,
                title: "Read packing.md".into(),
                kind: Some("read".into()),
                paths: vec![PathBuf::from("packing.md")],
                command: None,
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        },
    );
    rt.update(|s, _| {
        assert!(s.asks.permit("answer:1", 12, Choice::Always));
    });
    let notes = &rt.state.asks.answers["answer:1"].notes;
    assert!(
        notes
            .iter()
            .any(|n| n.contains("Work Claude may read files")),
        "{notes:?}"
    );
    assert!(notes.iter().all(|n| !n.contains("Pretender")), "{notes:?}");
}

/// Settings call the default agent "Claude Code"; the agent calls itself something else.
fn named_in_settings(rt: &mut Runtime<State>, own: &str) {
    rt.update(|s, _| {
        s.asks.set_roster(&crate::mention::Roster {
            agents: vec![crate::mention::RosterAgent::new(
                "claude-code",
                "Claude Code",
            )],
            default: "claude-code".into(),
        })
    });
    agent_says(rt, FromAgent::Agent { name: own.into() });
}

#[test]
fn an_agent_calling_itself_mindmirror_is_shown_by_its_settings_name_everywhere() {
    let (mut rt, _, _dir) = answered();
    named_in_settings(&mut rt, "mindmirror");
    assert_eq!(rt.state.asks.agent, "Claude Code");
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Claude Code");

    // The answer's accessible name, and its logo's.
    let block = element(&rt, "answer:1/block");
    assert_eq!(block.label.as_deref(), Some("Answer from Claude Code"));
    let head = element(&rt, "answer:1/agent");
    assert_eq!(head.label.as_deref(), Some("Claude Code"));

    // The ✓ menu.
    let menu = open_menu(&mut rt, "answer:1");
    let titles: Vec<String> = items(&menu).into_iter().map(|i| i.1).collect();
    assert!(
        titles.iter().all(|t| !t.contains("mindmirror")),
        "{titles:?}"
    );
    assert!(titles.contains(&"Always Keep Answers from Claude Code".to_owned()));
    rt.resolve_popup(None).expect("closed");
    settle(&mut rt);

    // A permission card, its title and its Always allow button.
    rt.update(|s, _| {
        s.asks.follow_up("answer:1", "read it");
    });
    settle(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Permission {
            ask: "answer:1".into(),
            request: PermissionAsk {
                id: 21,
                title: "Read packing.md".into(),
                kind: Some("read".into()),
                paths: vec![PathBuf::from("packing.md")],
                command: None,
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        },
    );
    let card = element(&rt, "answer:1/permission-21");
    assert_eq!(
        card.label.as_deref(),
        Some("Claude Code wants to read a file")
    );
    let what = element(&rt, "answer:1/permission-21/what");
    assert!(
        what.text
            .as_deref()
            .is_some_and(|t| t.starts_with("Claude Code wants")),
        "{:?}",
        what.text
    );
    let always = element(&rt, "answer:1/permission-21/always");
    assert_eq!(
        always.label.as_deref(),
        Some("Always allow Claude Code to read files")
    );

    // The agent window opened on the answer.
    assert_eq!(
        rt.state
            .window_agent(&crate::agent_window::Target::Answer("answer:1".into()))
            .as_deref(),
        Some("Claude Code")
    );
    // Nothing on screen says mindmirror.
    let said: Vec<String> = rt
        .elements()
        .into_iter()
        .flat_map(|e| [e.label, e.text])
        .flatten()
        .filter(|t| t.contains("mindmirror"))
        .collect();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn the_name_an_agent_gives_itself_is_never_shown() {
    let (mut rt, _, _dir) = answered();
    agent_says(
        &mut rt,
        FromAgent::Agent {
            name: "mindmirror".into(),
        },
    );
    assert_eq!(
        rt.state.asks.agent, "Claude Code",
        "the name it started with"
    );
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Claude Code");
}

#[test]
fn a_default_agent_removed_while_busy_never_takes_its_own_name_when_it_restarts() {
    let (mut rt, _) = app(NOTE);
    let roster = |agents: &[(&str, &str)], default: &str| crate::mention::Roster {
        agents: agents
            .iter()
            .map(|(id, name)| crate::mention::RosterAgent::new(*id, *name))
            .collect(),
        default: default.into(),
    };
    let both = roster(
        &[("claude-code", "Claude Code"), ("codex", "Codex")],
        "codex",
    );
    rt.update(move |s, _| s.asks.set_roster(&both));
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Working on it");
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Codex");

    // Codex leaves settings mid-answer; Claude Code becomes the default once the turn ends.
    let left = roster(&[("claude-code", "Claude Code")], "claude-code");
    rt.update(move |s, _| s.asks.set_roster(&left));
    settle(&mut rt);
    // The old agent restarts (after a crash, or to sign in) and calls itself mindmirror.
    agent_says(
        &mut rt,
        FromAgent::Agent {
            name: "mindmirror".into(),
        },
    );
    agent_says(
        &mut rt,
        FromAgent::Permission {
            ask: "answer:1".into(),
            request: PermissionAsk {
                id: 31,
                title: "Read packing.md".into(),
                kind: Some("read".into()),
                paths: vec![PathBuf::from("packing.md")],
                command: None,
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        },
    );
    let said: Vec<String> = rt
        .elements()
        .into_iter()
        .flat_map(|e| [e.label, e.text])
        .flatten()
        .filter(|t| t.contains("mindmirror"))
        .collect();
    assert!(said.is_empty(), "{said:?}");
    assert_ne!(rt.state.asks.agent, "mindmirror");
    // The answer, its card and the Always allow that grants Codex the rule all name Codex.
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Codex");
    assert_eq!(rt.state.asks.settings_name_of("answer:1"), "Codex");
    assert_eq!(
        element(&rt, "answer:1/block").label.as_deref(),
        Some("Answer from Codex")
    );
    assert_eq!(
        element(&rt, "answer:1/permission-31/always")
            .label
            .as_deref(),
        Some("Always allow Codex to read files")
    );
    rt.update(|s, _| {
        assert!(s.asks.permit("answer:1", 31, Choice::Always));
    });
    assert!(
        rt.state.asks.rules.allows("codex", Some("read"), &[]),
        "the rule went to the agent the card named"
    );
    assert!(!rt.state.asks.rules.allows("claude-code", Some("read"), &[]));
    // A restart of the old link doesn't rename the new default either.
    done(&mut rt, "answer:1");
    agent_says(
        &mut rt,
        FromAgent::Agent {
            name: "mindmirror".into(),
        },
    );
    assert_eq!(rt.state.asks.agent, "Claude Code");
}

#[test]
fn an_answer_still_running_after_a_switch_of_default_keeps_its_agents_name() {
    let (mut rt, _) = app(NOTE);
    let roster = |default: &str| crate::mention::Roster {
        agents: vec![
            crate::mention::RosterAgent::new("claude-code", "Claude Code"),
            crate::mention::RosterAgent::new("codex", "Codex"),
        ],
        default: default.into(),
    };
    rt.update(move |s, _| s.asks.set_roster(&roster("codex")));
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Working on it");
    // Claude Code becomes the default while Codex still answers.
    rt.update(move |s, _| s.asks.set_roster(&roster("claude-code")));
    settle(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Permission {
            ask: "answer:1".into(),
            request: PermissionAsk {
                id: 32,
                title: "Read packing.md".into(),
                kind: Some("read".into()),
                paths: vec![PathBuf::from("packing.md")],
                command: None,
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        },
    );
    assert_eq!(rt.state.asks.agent, "Claude Code", "the new default");
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Codex");
    assert_eq!(
        element(&rt, "answer:1/permission-32").label.as_deref(),
        Some("Codex wants to read a file")
    );
    assert_eq!(
        element(&rt, "answer:1/permission-32/always")
            .label
            .as_deref(),
        Some("Always allow Codex to read files")
    );
}

#[test]
fn settings_names_are_shown_on_one_clean_line() {
    use crate::settings::shown_name;
    assert_eq!(shown_name("Claude Code"), "Claude Code");
    assert_eq!(
        shown_name("Claude\nCode \u{202e}edoc\u{200b}"),
        "Claude Code edoc"
    );
    assert_eq!(shown_name("  \u{200b}\t "), "Untitled agent");
    assert_eq!(shown_name("\u{3164}\u{2800}\u{115f}"), "Untitled agent");
    assert_eq!(shown_name("Co\u{00ad}dex\u{e0041}\u{180e}"), "Codex");
    let long = shown_name(&"a".repeat(60));
    assert_eq!(long.chars().count(), 40);
    assert!(long.ends_with('…'));
}

#[test]
fn a_follow_up_after_a_switch_of_default_names_and_grants_the_new_agent() {
    let (mut rt, _) = app(NOTE);
    let roster = |default: &str| crate::mention::Roster {
        agents: vec![
            crate::mention::RosterAgent::new("claude-code", "Claude Code"),
            crate::mention::RosterAgent::new("codex", "Codex"),
        ],
        default: default.into(),
    };
    rt.update(move |s, _| s.asks.set_roster(&roster("codex")));
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Pack layers.");
    done(&mut rt, "answer:1");
    assert_eq!(rt.state.asks.settings_name_of("answer:1"), "Codex");
    // Codex has finished, so the switch stops it now, and the follow-up goes to Claude Code.
    rt.update(move |s, _| s.asks.set_roster(&roster("claude-code")));
    settle(&mut rt);
    assert_eq!(
        rt.state.asks.agent_of("answer:1"),
        "Codex",
        "the answer Codex wrote stays Codex's"
    );
    assert_eq!(
        rt.state.asks.follow_up_agent_of("answer:1"),
        "Claude Code",
        "the window names the agent a follow-up reaches"
    );
    assert_eq!(
        element(&rt, "answer:1/block").label.as_deref(),
        Some("Answer from Codex")
    );
    rt.update(|s, _| {
        assert!(s.asks.follow_up("answer:1", "and for rain?"));
    });
    settle(&mut rt);
    assert_eq!(rt.state.asks.running_default(), "claude-code");
    agent_says(
        &mut rt,
        FromAgent::Permission {
            ask: "answer:1".into(),
            request: PermissionAsk {
                id: 33,
                title: "Read packing.md".into(),
                kind: Some("read".into()),
                paths: vec![PathBuf::from("packing.md")],
                command: None,
                can_allow: true,
                input: None,
                once: true,
                grants: false,
            },
        },
    );
    assert_eq!(rt.state.asks.agent_of("answer:1"), "Claude Code");
    assert_eq!(
        element(&rt, "answer:1/permission-33").label.as_deref(),
        Some("Claude Code wants to read a file")
    );
    assert_eq!(
        element(&rt, "answer:1/permission-33/always")
            .label
            .as_deref(),
        Some("Always allow Claude Code to read files")
    );
    rt.update(|s, _| {
        assert!(s.asks.permit("answer:1", 33, Choice::Always));
    });
    assert!(
        rt.state.asks.rules.allows("claude-code", Some("read"), &[]),
        "the rule went to the agent the card named"
    );
    assert!(!rt.state.asks.rules.allows("codex", Some("read"), &[]));
    // Once the follow-up ends, its ✓ menu and its rules are Claude Code's too.
    done(&mut rt, "answer:1");
    assert_eq!(rt.state.asks.settings_name_of("answer:1"), "Claude Code");
    assert_eq!(rt.state.asks.agent_id_of("answer:1"), "claude-code");
}

#[test]
fn always_keep_never_inserts_an_answers_cards_without_a_press() {
    let (mut rt, _, _dir) = answered();
    open_menu(&mut rt, "answer:1");
    pick(&mut rt, "always-keep");
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.len();
        doc.set_caret(end);
        doc.insert("\nA card for shoes");
    });
    settle(&mut rt);
    ask_again(&mut rt, "shoes", "answer:2", "Here's a card.");
    rt.update(|s, _| {
        let thread = s.asks.answers["answer:2"].thread;
        let card = r#"{"version": "1.0", "createSurface": {"surfaceId": "shoes", "components": [
          {"id": "root", "component": "Text", "text": "Trainers"}], "dataModel": {}}}"#;
        let p = mm_ui::parse_text(card, &mm_ui::Limits::V1).unwrap();
        s.notes
            .open_mut()
            .ui
            .show(&crate::agent_ui::agent_of(thread), "answer:2", &p)
            .unwrap();
        s.asks.mark_ui("answer:2");
    });
    done(&mut rt, "answer:2");
    let before = md(&rt);
    assert!(!poll_auto_keep(&mut rt), "the cards wait for Insert");
    assert_eq!(md(&rt), before);
    assert!(rt.find("card-preview/ui/shoes").is_some(), "in the preview");
}

/// An answer that failed because its agent didn't start leads to that agent's page in Settings,
/// also when another one is the default by now.
#[test]
fn an_agent_that_didnt_start_offers_its_page_in_settings() {
    let (mut rt, _) = app(NOTE);
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    didnt_start(&mut rt);
    rt.update(|s, _| {
        let id = s.prefs.file.settings.add_agent("Gemini CLI");
        assert!(s.prefs.file.settings.set_default(&id));
    });
    rt.click("answer:1/agent-settings");
    settle(&mut rt);
    assert!(rt.state.prefs.open);
    assert_eq!(rt.state.prefs.selected.as_deref(), Some("claude-code"));
    assert!(rt.find("agent-page").is_some());
}

fn didnt_start(rt: &mut Runtime<State>) {
    agent_says(
        rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::Start("npx wasn't found".into()),
        },
    );
    assert!(rt.find("answer:1/agent-settings").is_some());
}

/// A follow-up whose agent did start, and then declined, has nothing to set up.
#[test]
fn a_follow_up_that_starts_no_longer_offers_agent_settings() {
    let (mut rt, _) = app(NOTE);
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    didnt_start(&mut rt);
    rt.update(|s, _| assert!(s.asks.follow_up("answer:1", "And shoes?")));
    settle(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::Refusal,
        },
    );
    assert!(matches!(
        status(&rt, "answer:1"),
        Status::Failed { message, .. } if message.contains("declined")
    ));
    assert!(rt.find("answer:1/retry").is_some());
    assert!(rt.find("answer:1/agent-settings").is_none());
}
