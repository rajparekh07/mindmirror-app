//! Slash commands, headless: what opens the menu, what each command sends and to whom, and the
//! window for the user's own.

use std::rc::Rc;

use mm_acp::{PromptBlock, StopReason};
use mm_settings::{Settings, SettingsFile};
use rune::{Key, KeyEvent, Mods, PopupEntry, Runtime};

use super::*;
use crate::ask::{FromAgent, ToAgent, link};
use crate::mention::{Roster, RosterAgent};
use crate::notes::Notes;
use crate::test_support::{self, RecFor, SentTo, app_window, in_tree};

fn roster() -> Roster {
    let agent = |id: &str, name: &str| RosterAgent::new(id, name);
    Roster {
        agents: vec![
            agent("claude-code", "Claude Code"),
            agent("gemini", "Gemini CLI"),
        ],
        default: "claude-code".into(),
    }
}

/// Notes `mds`, the first open and focused with the caret at its end.
fn app(mds: &[&str]) -> (Runtime<State>, SentTo) {
    app_with(mds, roster(), None)
}

fn app_with(mds: &[&str], r: Roster, file: Option<SettingsFile>) -> (Runtime<State>, SentTo) {
    app_sized(mds, r, file, (900.0, 700.0))
}

fn app_sized(
    mds: &[&str],
    r: Roster,
    file: Option<SettingsFile>,
    size: (f32, f32),
) -> (Runtime<State>, SentTo) {
    let sent: SentTo = Rc::default();
    let (a, b) = (sent.clone(), sent.clone());
    let mut notes = Notes::from_markdown(mds);
    let doc = &mut notes.open_mut().editor.doc;
    doc.focused = true;
    doc.set_caret(doc.text.len());
    // Markdown has no empty line at its end; a note being written does.
    if mds[0].ends_with('\n') {
        doc.insert("\n");
    }
    let mut asks = Asks::new(Box::new(move |_: link::Outbox| {
        Box::new(RecFor(String::new(), a.clone()))
    }));
    asks.named = Some(Box::new(move |id, _| {
        Box::new(RecFor(id.to_owned(), b.clone()))
    }));
    asks.set_roster(&r);
    let mut state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        roster: r,
        ..State::default()
    };
    if let Some(file) = file {
        state.prefs = crate::settings::Prefs::new(file, None);
    }
    let mut rt = app_window(state, size, 1.0);
    settle(&mut rt);
    (rt, sent)
}

fn settle(rt: &mut Runtime<State>) {
    // A closed menu takes a few frames to leave the tree.
    test_support::settle(rt, 40);
}

fn press(rt: &mut Runtime<State>, k: Key) {
    test_support::key(rt, k, Mods::default(), 40);
}

fn cmd_return(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    settle(rt);
}

fn typ(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

fn text(rt: &Runtime<State>) -> String {
    let doc = &rt.state.notes.open().editor.doc;
    doc.text.replace(ask::MARK, "")
}

fn names(rt: &Runtime<State>) -> Vec<String> {
    rt.state
        .typed_command()
        .map(|(_, r)| r.into_iter().map(|c| c.name).collect())
        .unwrap_or_default()
}

/// The asks sent, by link: link name, thread and the prompt's texts.
fn asks(sent: &SentTo) -> Vec<(String, u64, Vec<String>)> {
    sent.borrow()
        .iter()
        .filter_map(|(who, m)| match m {
            ToAgent::Ask { prompt, thread, .. } => Some((
                who.clone(),
                *thread,
                prompt
                    .iter()
                    .filter_map(|b| match b {
                        PromptBlock::Text(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

/// The last ask's own prompt: its last text.
fn prompt(sent: &SentTo) -> String {
    let all = asks(sent);
    let (_, _, texts) = all.last().expect("an ask was sent");
    texts.last().expect("it has text").clone()
}

fn answered(rt: &mut Runtime<State>, id: &str) {
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: id.into(),
            chunk: "Here you go.".into(),
        });
        s.asks.receive(FromAgent::Done {
            ask: id.into(),
            stop: StopReason::EndTurn,
        });
    });
    settle(rt);
}

fn set_caret(rt: &mut Runtime<State>, after: &str) {
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let at = doc.text.find(after).expect("there") + after.len();
        doc.set_caret(at);
        doc.focused = true;
    });
    settle(rt);
}

fn builtins() -> Vec<Command> {
    all(&[])
}

fn cmd(name: &str) -> Command {
    builtins()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("/{name}"))
}

/// What's typed at the end of `line`, as the menu reads it: the name, and the words.
fn read(line: &str) -> Option<(String, Option<String>)> {
    let mut ed = Editor::from_markdown(&format!("First\n{line}"));
    // Markdown drops blanks at a line's end; typing keeps them.
    ed.doc.set_caret(ed.doc.text.len());
    if line.ends_with(' ') && !ed.doc.text.ends_with(' ') {
        ed.doc.insert(" ");
    }
    read_doc(&ed.doc)
}

fn read_doc(doc: &TextEdit) -> Option<(String, Option<String>)> {
    let known = |n: &str| builtins().iter().any(|c| c.name == n);
    at_caret(doc, known).map(|t| (t.name, t.words.map(|w| doc.text[w].to_owned())))
}

// ---------------------------------------------------------------------------------------------
// The built-in set
// ---------------------------------------------------------------------------------------------

#[test]
fn every_built_in_command_can_be_typed_and_has_something_to_say() {
    let all = builtins();
    assert!(all.len() > 40, "{}", all.len());
    let mut seen = std::collections::HashSet::new();
    for b in builtin::BUILTINS {
        assert_eq!(
            mm_settings::command_name(b.name).as_deref(),
            Some(b.name),
            "a name as it's typed"
        );
        assert!(b.name != CUSTOM && seen.insert(b.name), "/{} twice", b.name);
        assert!(!b.title.is_empty() && !b.hint.is_empty(), "/{}", b.name);
        assert!(b.title.chars().count() <= 44, "/{} fits the menu", b.name);
        assert!(b.prompt.len() > 150, "/{} says what to make", b.name);
        assert!(
            !b.prompt.contains(INPUT) && !b.prompt.contains("  "),
            "/{}",
            b.name
        );
        assert!(b.shape != Shape::Own);
        for a in b.aliases {
            assert_eq!(a.to_lowercase(), *a, "/{}'s {a}", b.name);
        }
    }
    assert_eq!(all.last().map(|c| c.name.as_str()), Some(CUSTOM));
}

/// The words in backticks in `text`.
fn quoted(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

#[test]
fn prompts_name_only_tools_and_components_that_exist() {
    // What a Canvas script defines, and what the edit tool takes, as mm-mcp describes them.
    let canvas = ["render", "onEvent", "onFrame", "size.dark"];
    let edit = ["old_text"];
    let chart = mm_ui::kit::KIT.iter().find(|k| k.name == "Chart").unwrap();
    assert!(chart.props.contains("; data ("), "{}", chart.props);
    let guide = mm_mcp::tools::ui_show_description();
    for c in canvas {
        assert!(guide.contains(c), "agents are told about {c}");
    }
    let exists = |w: &str| {
        mm_mcp::tools::TOOL_NAMES.contains(&w)
            || mm_ui::catalog::BASIC_COMPONENTS.contains(&w)
            || mm_ui::catalog::MINDMIRROR_COMPONENTS.contains(&w)
            || mm_ui::kit::KIT.iter().any(|k| k.name == w)
            || canvas.contains(&w)
            || edit.contains(&w)
            || w == "data"
    };
    let abouts = [
        About::Words { note: true },
        About::Note,
        About::Mentions,
        About::Line,
        About::Selection,
        About::Answer,
        About::Card,
    ];
    for c in builtins().iter().filter(|c| c.name != CUSTOM) {
        for about in &abouts {
            let m = message(c, "", about);
            assert_eq!(m.matches('`').count() % 2, 0, "/{}: {m}", c.name);
            for w in quoted(&m) {
                assert!(
                    exists(w),
                    "/{} names `{w}`, which agents don't have",
                    c.name
                );
            }
        }
        // A component named without backticks would slip past this test.
        for k in mm_ui::kit::KIT
            .iter()
            .filter(|k| k.name.chars().filter(|ch| ch.is_uppercase()).count() > 1)
        {
            let bare = c.prompt.matches(k.name).count();
            let marked = c.prompt.matches(&format!("`{}`", k.name)).count();
            assert_eq!(bare, marked, "/{}: {}", c.name, k.name);
        }
        if c.shape == Shape::Card {
            let m = message(c, "x", &About::Line);
            assert!(m.contains("`ui_show`"), "/{} builds UI", c.name);
            assert!(
                quoted(&c.prompt)
                    .iter()
                    .any(|w| w.starts_with(char::is_uppercase)),
                "/{} says which components",
                c.name
            );
        }
    }
}

#[test]
fn a_search_finds_names_other_names_and_descriptions_best_first() {
    let all = builtins();
    let find = |q: &str| -> Vec<String> { matches(q, &all).into_iter().map(|c| c.name).collect() };
    assert_eq!(find("").len(), all.len(), "a bare / lists them all");
    assert_eq!(find("can")[0], "canvas");
    assert_eq!(find("CANVAS")[0], "canvas");
    assert_eq!(find("table")[0], "table", "the exact name first");
    assert_eq!(find("tldr"), ["summary"]);
    assert_eq!(find("draw")[0], "canvas");
    assert!(find("grammar").contains(&"fix".to_owned()));
    assert!(find("itinerary").contains(&"trip".to_owned()));
    for path in ["usr", "etc", "home", "bin", "tmp", "var", "Users", "dev"] {
        assert!(find(path).is_empty(), "/{path}: {:?}", find(path));
    }
}

// ---------------------------------------------------------------------------------------------
// When / is a command
// ---------------------------------------------------------------------------------------------

#[test]
fn a_slash_opens_the_menu_only_at_the_start_of_a_word() {
    for (line, name) in [
        ("/", ""),
        ("/can", "can"),
        ("Sales by month /ch", "ch"),
        ("(/ch", "ch"),
        ("- /to", "to"),
        ("- [ ] /to", "to"),
        ("# /ti", "ti"),
        ("> /re", "re"),
    ] {
        assert_eq!(read(line), Some((name.to_owned(), None)), "{line}");
    }
    for line in [
        "and/or",
        "25/12/2026",
        "https://example.com/chart",
        "~/notes",
        "km/h",
        "/usr/bin",
        "//",
        "1/2",
        "`/chart",
        "`/chart`",
        "run `ls /fix",
        "either / or",
        "/nothing here",
        "see /chart for more",
        "/ch!",
        "",
    ] {
        assert_eq!(read(line), None, "{line}");
    }
    // In a code block.
    let mut ed = Editor::from_markdown("```\nls /can\n/can\n```\n");
    for at in ["ls /can", "\n/can"] {
        let end = ed.doc.text.find(at).unwrap() + at.len();
        ed.doc.set_caret(end);
        assert_eq!(read_doc(&ed.doc), None, "{at}");
    }
    // The caret put inside a word that was already there: the word isn't taken for its start.
    for (line, before) in [
        ("/proc/cpuinfo", "/pr"),
        ("/re-check it", "/re"),
        ("see /can/do", "/can"),
        ("see /charts", "/ch"),
    ] {
        let mut ed = Editor::from_markdown(line);
        let at = ed.doc.text.find(before).unwrap() + before.len();
        ed.doc.set_caret(at);
        assert_eq!(read_doc(&ed.doc), None, "{line} after {before}");
    }
    // Before a space or a bracket, one is being typed.
    let mut ed = Editor::from_markdown("(/ch) and more");
    ed.doc.set_caret(4);
    assert_eq!(read_doc(&ed.doc), Some(("ch".into(), None)));
    // A selection isn't a caret.
    let mut ed = Editor::from_markdown("/can");
    ed.doc.set_selection(0, 4);
    assert_eq!(read_doc(&ed.doc), None);
}

#[test]
fn words_follow_a_whole_name_at_a_lines_start() {
    let words = |line: &str| read(line).and_then(|(n, w)| w.map(|w| (n, w)));
    assert_eq!(words("/canvas "), Some(("canvas".into(), " ".into())));
    assert_eq!(
        words("/Canvas a bar/line chart"),
        Some(("canvas".into(), " a bar/line chart".into()))
    );
    assert_eq!(
        words("- [ ] /plan the move"),
        Some(("plan".into(), " the move".into()))
    );
    assert_eq!(words("/canva a chart"), None, "not a command's whole name");
    // Longer than anyone types: text.
    assert_eq!(words(&format!("/canvas {}", "x".repeat(3000))), None);
    // The whole line counts, wherever the caret is after the slash.
    let mut ed = Editor::from_markdown("/canvas a chart");
    for at in [1, 4, 7, 9, 15] {
        ed.doc.set_caret(at);
        assert_eq!(
            read_doc(&ed.doc),
            Some(("canvas".into(), Some(" a chart".into()))),
            "at {at}"
        );
    }
    ed.doc.set_caret(0);
    assert_eq!(read_doc(&ed.doc), None);
}

// ---------------------------------------------------------------------------------------------
// The prompt
// ---------------------------------------------------------------------------------------------

#[test]
fn a_prompt_names_its_command_first_and_never_starts_with_a_slash() {
    let c = cmd("canvas");
    let m = message(
        &c,
        "  a bar  chart\nof sales ",
        &About::Words { note: true },
    );
    assert!(
        !m.starts_with('/'),
        "agents take that for their own command"
    );
    assert!(m.starts_with("I picked mindmirror's /canvas command: a bar chart of sales\n\n"));
    assert!(m.contains(&c.prompt));
    assert!(m.contains("`note_read`"), "the note may help: {m}");
    assert!(!message(&c, "x", &About::Words { note: false }).contains("`note_read`"));
    assert_eq!(shown(&m).as_deref(), Some("/canvas a bar chart of sales"));
    assert_eq!(
        shown(&message(&c, "", &About::Note)).as_deref(),
        Some("/canvas")
    );
    for other in [
        "What is 2+2?",
        "",
        "I picked mindmirror's /",
        "I picked mindmirror's /a b command",
    ] {
        assert_eq!(shown(other), None, "{other}");
    }
}

#[test]
fn each_shape_ends_with_its_rule_and_fits_what_its_about() {
    let edit = message(&cmd("fix"), "", &About::Line);
    assert!(edit.contains("`note_propose_edit`") && edit.contains("the line in my note"));
    let answer = message(&cmd("shorten"), "", &About::Answer);
    assert!(answer.contains("don't use `note_propose_edit`"), "{answer}");
    let card = message(&cmd("translate"), "Hindi", &About::Card);
    assert!(card.contains("its own surfaceId") && !card.contains("Answer in Markdown"));
    let sel = message(
        &cmd("translate"),
        "Hindi",
        &About::Selected("see you".into()),
    );
    assert!(
        sel.contains("“see you”") && sel.contains("says how"),
        "{sel}"
    );
}

#[test]
fn input_in_an_own_prompt_is_the_words_or_what_there_is() {
    let own = [
        mm_settings::Command::new("recipe", "A recipe for {input}.\n\n  - keep: {input}"),
        mm_settings::Command::new("standup", "Write my standup."),
    ];
    let all = all(&own);
    let (r, s) = (&all[0], &all[1]);
    assert_eq!((r.takes, s.takes), (Takes::Subject, Takes::Note));
    assert_eq!(
        (r.group, r.title.as_str()),
        (Group::Yours, "A recipe for ….")
    );
    let m = message(r, "dal", &About::Words { note: true });
    assert_eq!(
        m, "I picked mindmirror's /recipe command: dal\n\nA recipe for dal.\n\n  - keep: dal",
        "only the user's own words, their layout kept"
    );
    let m = message(r, "a {input} {x}\nwith\ttabs", &About::Words { note: true });
    assert!(m.starts_with("I picked mindmirror's /recipe command: a {input} {x} with tabs\n\n"));
    assert!(
        m.ends_with("- keep: a {input} {x} with tabs"),
        "what was typed isn't a template: {m}"
    );
    let m = message(r, "", &About::Selected("rice".into()));
    assert!(
        m.contains("A recipe for the words I selected: “rice”."),
        "{m}"
    );
    let m = message(r, "dal", &About::Line);
    assert!(m.contains("A recipe for dal.") && m.contains("the line in my note"));
    let m = message(s, "short", &About::Note);
    assert!(m.starts_with("I picked mindmirror's /standup command: short"));
    assert!(m.ends_with("Write my standup.") && m.contains("read it with `note_read`"));
}

// ---------------------------------------------------------------------------------------------
// In the note
// ---------------------------------------------------------------------------------------------

#[test]
fn typing_a_slash_lists_the_commands_under_the_caret() {
    let (mut rt, _) = app(&["Plans\n"]);
    assert!(!in_tree(&rt, "commands"));
    typ(&mut rt, "/");
    assert!(in_tree(&rt, "commands") && in_tree(&rt, "group-make"));
    assert_eq!(names(&rt).len(), builtins().len());
    let el = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key}"))
    };
    let menu = el(&rt, "commands").rect;
    let caret = el(&rt, "note").caret.expect("caret");
    assert!(menu[1] >= caret[1] + caret[3] - 0.5, "{menu:?} {caret:?}");
    assert!(menu[1] + menu[3] <= 700.0 && menu[3] < 380.0, "{menu:?}");
    // Up goes round to the last row and scrolls it into view.
    press(&mut rt, Key::Up);
    let last = builtins().len() - 1;
    assert_eq!(rt.state.command_menu.selected, last);
    let r = el(&rt, &format!("command-{last}")).rect;
    let list = el(&rt, LIST).rect;
    assert!(
        r[1] >= list[1] - 1.0 && r[1] + r[3] <= list[1] + list[3] + 1.0,
        "{r:?} in {list:?}"
    );
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.command_menu.selected, 0);
    typ(&mut rt, "cha");
    assert_eq!(names(&rt)[0], "chart");
    assert!(!in_tree(&rt, "group-make"), "a search has no headings");
    typ(&mut rt, "zzz");
    assert!(!in_tree(&rt, "commands"), "nothing matches, no menu");
}

/// The highlighted row's name, if any is.
fn lit(rt: &Runtime<State>) -> Option<String> {
    let s = &rt.state;
    let (t, rows) = s.typed_command()?;
    let q = t.query(&s.notes.open().editor.doc);
    highlighted(&s.command_menu, &q, &t, &rows).map(|i| rows[i].name.clone())
}

#[test]
fn return_never_runs_a_command_on_ordinary_text() {
    // Words that find a command only by what it does or by another name for it, one letter, and
    // a lone slash. Some show the menu, none has a row Return would run.
    for line in [
        "Install it under /opt",
        "/opt",
        "Look in /proc",
        "/me",
        "/the",
        "/s",
        "and /w",
        "/",
        "either /",
        "run `ls /fix",
        "/home",
        "/notacommand",
        // Names of commands, inside a sentence: Tab would run them.
        "The page is at /plan",
        "Kitchen /table",
        "It is under /ca",
    ] {
        let (mut rt, sent) = app(&["Notes\n"]);
        typ(&mut rt, line);
        if !["/plan", "/table", "/ca"].iter().any(|n| line.ends_with(n)) {
            assert_eq!(lit(&rt), None, "{line}");
        }
        press(&mut rt, Key::Enter);
        assert!(asks(&sent).is_empty(), "{line} asked");
        assert!(
            rt.state.agent_window.is_none() && rt.state.custom.is_none(),
            "{line} opened a window"
        );
        assert_eq!(text(&rt), format!("Notes\n{line}\n"), "a new line");
    }
}

#[test]
fn return_inside_a_word_already_there_only_breaks_the_line() {
    let (mut rt, sent) = app(&["/proc/cpuinfo has it"]);
    set_caret(&mut rt, "/pr");
    press(&mut rt, Key::Enter);
    assert!(asks(&sent).is_empty() && rt.state.agent_window.is_none());
    assert_eq!(text(&rt), "/pr\noc/cpuinfo has it");
}

#[test]
fn return_runs_what_a_name_or_the_arrow_keys_picked() {
    for (line, name) in [("Teh cat /fi", "fix"), ("/su", "summary"), ("/fix", "fix")] {
        let (mut rt, _) = app(&["Notes\n"]);
        typ(&mut rt, line);
        assert_eq!(lit(&rt).as_deref(), Some(name), "{line}");
    }
    // Down from nothing is the first row, and Return runs it.
    let (mut rt, sent) = app(&["Teh cat "]);
    typ(&mut rt, "/grammar");
    assert_eq!(lit(&rt), None);
    press(&mut rt, Key::Down);
    assert_eq!(lit(&rt).as_deref(), Some("fix"));
    press(&mut rt, Key::Enter);
    assert!(prompt(&sent).starts_with("I picked mindmirror's /fix command"));
    // A name inside a sentence: Tab runs it, and so does Return once the arrows picked it.
    for keys in [&[Key::Tab][..], &[Key::Down, Key::Up, Key::Enter]] {
        let (mut rt, sent) = app(&["Teh cat "]);
        typ(&mut rt, "/fix");
        for k in keys {
            press(&mut rt, k.clone());
        }
        assert!(prompt(&sent).starts_with("I picked mindmirror's /fix command"));
        assert_eq!(text(&rt), "Teh cat");
    }
    // More typing starts over: the row the arrows were on doesn't count for a new word.
    let (mut rt, _) = app(&[""]);
    typ(&mut rt, "/");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    assert_eq!(lit(&rt).as_deref(), Some("chart"));
    typ(&mut rt, "s");
    assert_eq!(lit(&rt), None);
    // Tab with nothing picked isn't the menu's.
    let (mut rt, sent) = app(&["Under "]);
    typ(&mut rt, "/opt");
    press(&mut rt, Key::Tab);
    assert!(text(&rt).contains("/opt") && asks(&sent).is_empty());
}

#[test]
fn tab_runs_a_command_on_the_rest_of_its_line() {
    let (mut rt, sent) = app(&["Trip\nSales were 3, 5 and 8 "]);
    typ(&mut rt, "/chart");
    press(&mut rt, Key::Tab);
    assert_eq!(
        text(&rt),
        "Trip\nSales were 3, 5 and 8",
        "the command is gone"
    );
    let a = asks(&sent);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].0, "", "the default agent");
    assert!(
        a[0].2
            .contains(&format!("{}Sales were 3, 5 and 8", ask::LINE_LEAD)),
        "{:?}",
        a[0].2
    );
    assert!(prompt(&sent).starts_with("I picked mindmirror's /chart command\n\n"));
    assert!(prompt(&sent).contains("the line in my note I'm asking from"));
    assert!(!in_tree(&rt, "commands"));
    // Undo, past the answer, gives back what was typed.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        doc.undo();
        doc.undo();
    });
    assert_eq!(text(&rt), "Trip\nSales were 3, 5 and 8 /chart");
}

#[test]
fn words_after_the_name_go_with_it_and_return_runs_it() {
    let (mut rt, sent) = app(&[""]);
    typ(&mut rt, "/canvas a cat on a skateboard");
    assert_eq!(names(&rt), ["canvas"], "the menu stays on that command");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "");
    let p = prompt(&sent);
    assert!(p.starts_with("I picked mindmirror's /canvas command: a cat on a skateboard\n"));
    assert!(!p.contains("note_read"), "the note is empty: {p}");
}

#[test]
fn command_return_runs_the_command_a_line_starts_with() {
    let (mut rt, sent) = app(&["/summary only the dates\nLunch on the 4th\n"]);
    set_caret(&mut rt, "/sum");
    cmd_return(&mut rt);
    assert!(prompt(&sent).starts_with("I picked mindmirror's /summary command: only the dates\n"));
    assert!(prompt(&sent).contains("It's about this note"));
    assert!(text(&rt).starts_with("\nLunch"));
    // One that needs words asks under its line, though the menu never showed.
    let (mut rt, _) = app(&["Trip\n/translate\nLunch"]);
    set_caret(&mut rt, "Trip\n");
    assert!(!in_tree(&rt, "commands"));
    cmd_return(&mut rt);
    let w = rt.state.agent_window.as_ref().expect("the window opens");
    assert!(w.at.0 > 0.0 && w.at.1 > 60.0, "under its line: {:?}", w.at);
    // A line that starts with some other word after a slash is asked as it is.
    let (mut rt, sent) = app(&["/compact now"]);
    cmd_return(&mut rt);
    assert_eq!(prompt(&sent), "/compact now");
}

#[test]
fn escape_keeps_the_text_and_return_is_a_new_line_again() {
    let (mut rt, sent) = app(&[""]);
    typ(&mut rt, "/table for two");
    assert!(in_tree(&rt, "commands"));
    press(&mut rt, Key::Escape);
    assert!(!in_tree(&rt, "commands"));
    typ(&mut rt, " at 8");
    assert!(!in_tree(&rt, "commands"), "it stays closed on that line");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "/table for two at 8\n");
    assert!(asks(&sent).is_empty());
}

#[test]
fn tab_completes_the_name_ready_for_words() {
    let (mut rt, sent) = app(&[""]);
    typ(&mut rt, "/mind");
    press(&mut rt, Key::Tab);
    assert_eq!(text(&rt), "/mindmap ");
    assert_eq!(names(&rt), ["mindmap"]);
    assert!(asks(&sent).is_empty(), "nothing asked yet");
    typ(&mut rt, "tea");
    press(&mut rt, Key::Enter);
    assert!(prompt(&sent).contains("/mindmap command: tea"));
    // In the middle of a line words can't follow, so Tab runs it.
    let (mut rt, sent) = app(&["Tea in the morning "]);
    typ(&mut rt, "/mind");
    press(&mut rt, Key::Tab);
    assert_eq!(asks(&sent).len(), 1);
}

#[test]
fn clicking_a_row_runs_it() {
    let (mut rt, sent) = app(&["Groceries\noat milk, lemons "]);
    typ(&mut rt, "/checkl");
    rt.click("commands/command-list/command-0");
    settle(&mut rt);
    assert!(prompt(&sent).contains("/checklist command"));
    assert_eq!(text(&rt), "Groceries\noat milk, lemons");
}

#[test]
fn a_command_that_works_on_the_note_runs_at_once() {
    let (mut rt, sent) = app(&["Trip\nFly on the 4th\n"]);
    typ(&mut rt, "/summary");
    press(&mut rt, Key::Enter);
    assert!(prompt(&sent).contains("It's about this note: read it with `note_read` first."));
    assert!(rt.state.agent_window.is_none());
}

#[test]
fn a_command_with_nothing_to_go_on_asks_and_may_use_the_note() {
    let (mut rt, sent) = app(&["Trip\nFly on the 4th\n"]);
    typ(&mut rt, "/canvas");
    press(&mut rt, Key::Enter);
    assert!(asks(&sent).is_empty());
    assert_eq!(text(&rt), "Trip\nFly on the 4th\n");
    assert!(in_tree(&rt, "agent-window-command"), "the window asks");
    assert!(in_tree(&rt, "agent-window-empty-ok"));
    typ(&mut rt, "the route");
    press(&mut rt, Key::Enter);
    let p = prompt(&sent);
    assert!(
        p.starts_with("I picked mindmirror's /canvas command: the route\n"),
        "{p}"
    );
    assert!(p.contains("My note may hold facts"));

    // Sent empty: the note.
    let (mut rt, sent) = app(&["Trip\nFly on the 4th\n"]);
    typ(&mut rt, "/canvas");
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Enter);
    assert!(prompt(&sent).contains("It's about this note"));

    // In an empty note there's nothing to use, so an empty Send waits, for any command.
    for name in ["/canvas", "/summary"] {
        let (mut rt, sent) = app(&[""]);
        typ(&mut rt, name);
        press(&mut rt, Key::Enter);
        press(&mut rt, Key::Enter);
        assert!(asks(&sent).is_empty() && rt.state.agent_window.is_some());
        assert!(!in_tree(&rt, "agent-window-empty-ok"));
        press(&mut rt, Key::Escape);
        assert!(rt.state.agent_window.is_none());
        assert_eq!(text(&rt), "");
    }
}

#[test]
fn a_command_that_needs_to_know_how_always_asks() {
    let (mut rt, sent) = app(&["See you at eight "]);
    typ(&mut rt, "/translate");
    press(&mut rt, Key::Tab);
    assert!(asks(&sent).is_empty());
    press(&mut rt, Key::Enter);
    assert!(asks(&sent).is_empty(), "it can't go without a language");
    typ(&mut rt, "Estonian");
    press(&mut rt, Key::Enter);
    let p = prompt(&sent);
    assert!(p.contains("/translate command: Estonian") && p.contains("the line in my note"));
    // With the language typed, it goes; on a line of its own it's about the note.
    let (mut rt, sent) = app(&["See you at eight\n"]);
    typ(&mut rt, "/translate Hindi");
    press(&mut rt, Key::Enter);
    assert!(prompt(&sent).contains("It's about this note"));
}

#[test]
fn a_command_goes_to_the_default_agent_unless_another_is_named() {
    // Under an answer of Gemini's, where ⌘Return would follow up with Gemini.
    let (mut rt, sent) = app(&["Hi [@Gemini CLI](mindmirror:agent/gemini)"]);
    cmd_return(&mut rt);
    assert_eq!(asks(&sent)[0].0, "gemini");
    answered(&mut rt, "answer:1");
    typ(&mut rt, "\n");
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        doc.set_caret(doc.text.len());
        doc.insert("\nTea ");
    });
    settle(&mut rt);
    typ(&mut rt, "/explain");
    press(&mut rt, Key::Tab);
    assert_eq!(asks(&sent)[1].0, "", "the default agent, not Gemini");

    // Named on the line, or among the words.
    for (md, key) in [
        (
            "Tea [@Gemini CLI](mindmirror:agent/gemini) /explain",
            Key::Tab,
        ),
        (
            "/explain tea [@Gemini CLI](mindmirror:agent/gemini)",
            Key::Enter,
        ),
    ] {
        let (mut rt, sent) = app(&[md]);
        press(&mut rt, key);
        assert_eq!(asks(&sent)[0].0, "gemini", "{md}");
        assert!(!prompt(&sent).contains("@Gemini"), "{}", prompt(&sent));
    }
}

#[test]
fn a_note_mentioned_in_the_words_goes_along() {
    let (mut rt, sent) = app(&["", "Trip plan\n\nFly on the 4th.\n"]);
    typ(&mut rt, "/summary @tri");
    press(&mut rt, Key::Enter);
    assert_eq!(text(&rt), "/summary @Trip plan ", "Return picked the note");
    assert!(asks(&sent).is_empty());
    press(&mut rt, Key::Enter);
    let a = asks(&sent);
    assert!(
        a[0].2.iter().any(|t| t.contains("Fly on the 4th.")),
        "{:?}",
        a[0].2
    );
    let p = prompt(&sent);
    assert!(p.contains("/summary command: @Trip plan") && p.contains("what I mentioned"));
    assert_eq!(text(&rt), "");
}

#[test]
fn what_a_command_is_about_decides_if_its_edits_are_shown_first() {
    let first = |rt: &Runtime<State>| rt.state.asks.answers["answer:1"].edits_first;
    for (md, line, key, want) in [
        ("Teh cat\n", "/shorten", Key::Enter, true),
        ("Teh cat\n", "/translate Hindi", Key::Enter, true),
        ("Teh cat\n", "/draft a letter", Key::Enter, true),
        ("Teh cat ", "/shorten", Key::Tab, false),
    ] {
        let (mut rt, _) = app(&[md]);
        typ(&mut rt, line);
        press(&mut rt, key);
        assert_eq!(first(&rt), want, "{md:?} {line}");
    }
    // An ordinary ask.
    let (mut rt, _) = app(&["Shorten this note"]);
    cmd_return(&mut rt);
    assert!(!first(&rt));

    // Try again keeps it, and an ordinary follow-up doesn't take it over.
    let (mut rt, _) = app(&["Teh cat\n"]);
    typ(&mut rt, "/shorten");
    press(&mut rt, Key::Enter);
    rt.update(|s, _| {
        s.asks.stop("answer:1");
        s.asks.receive(FromAgent::Done {
            ask: "answer:1".into(),
            stop: StopReason::Cancelled,
        });
        assert!(s.asks.retry("answer:1"));
    });
    assert!(first(&rt));
    // A command waiting behind the running turn has it for its own turn.
    let tidy = |rt: &mut Runtime<State>| {
        rt.update(|s, _| {
            let target = Target::Answer("answer:1".into());
            assert!(s.run_command(&cmd("tidy"), "", &[], &target, None));
        });
    };
    rt.update(|s, _| assert!(s.asks.follow_up("answer:1", "and warmer")));
    tidy(&mut rt);
    answered(&mut rt, "answer:1");
    assert!(!first(&rt), "the ordinary follow-up's turn");
    answered(&mut rt, "answer:1");
    assert!(first(&rt), "the command's turn");
}

#[test]
fn on_a_line_with_its_answer_a_command_follows_up_in_it() {
    let (mut rt, sent) = app(&["Teh cat "]);
    typ(&mut rt, "/fix");
    press(&mut rt, Key::Tab);
    answered(&mut rt, "answer:1");
    // On that line again, right after the answer's mark.
    typ(&mut rt, " /translate Hindi");
    // Words follow only at a line's start, so the space ended it: it's text there.
    assert!(!in_tree(&rt, "commands"));
    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    set_caret(&mut rt, "Teh cat");
    typ(&mut rt, " /explain");
    press(&mut rt, Key::Tab);
    let a = asks(&sent);
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].1, a[1].1, "the same session");
    assert!(
        prompt(&sent).contains("this line in my note: “Teh cat"),
        "{}",
        prompt(&sent)
    );
    assert_eq!(rt.state.asks.answers.len(), 1, "in the same block");
}

#[test]
fn an_ask_that_cant_go_leaves_the_text_as_typed() {
    // Gemini is still answering on this line; the command is for the default agent.
    let (mut rt, sent) = app(&["Tea [@Gemini CLI](mindmirror:agent/gemini)"]);
    cmd_return(&mut rt);
    // The mention goes, so nothing on the line names Gemini.
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let r = doc
            .pills()
            .find(|(_, id)| id.starts_with("at:"))
            .map(|(r, _)| r)
            .unwrap();
        doc.set_selection(r.start, r.end);
        doc.insert("");
    });
    settle(&mut rt);
    typ(&mut rt, "/explain");
    press(&mut rt, Key::Tab);
    assert_eq!(asks(&sent).len(), 1, "nothing new was asked");
    assert!(text(&rt).contains("/explain"), "{:?}", text(&rt));
}

#[test]
fn with_no_agent_the_window_says_so_and_the_text_stays() {
    let none = Roster {
        agents: Vec::new(),
        default: String::new(),
    };
    let (mut rt, sent) = app_with(&["Tea "], none, None);
    typ(&mut rt, "/explain");
    press(&mut rt, Key::Tab);
    assert!(in_tree(&rt, "agent-window-no-agent"));
    assert_eq!(text(&rt), "Tea /explain");
    assert!(asks(&sent).is_empty());
}

#[test]
fn an_agent_that_needs_signing_in_keeps_the_command_for_after() {
    let (mut rt, sent) = app(&["Tea "]);
    typ(&mut rt, "/explain");
    press(&mut rt, Key::Tab);
    let first = prompt(&sent);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Failed {
            ask: "answer:1".into(),
            error: ask::link::AskError::SignIn(ask::SignIn {
                why: "Authentication required".into(),
                hint: None,
                methods: Vec::new(),
            }),
        });
        assert!(s.asks.retry("answer:1"));
    });
    assert_eq!(prompt(&sent), first, "Try again sends the same prompt");
}

#[test]
fn a_command_in_the_agent_window_runs_on_what_its_about() {
    let (mut rt, sent) = app(&["Tea is good "]);
    typ(&mut rt, "/explain");
    press(&mut rt, Key::Tab);
    answered(&mut rt, "answer:1");
    let send = |rt: &mut Runtime<State>, target: Target, typed: &str| {
        rt.update(|s, tx| {
            s.open_agent_window(rune::PointerPress { x: 200.0, y: 200.0 }, target, tx);
        });
        settle(rt);
        typ(rt, typed);
        press(rt, Key::Enter);
    };
    send(&mut rt, Target::Answer("answer:1".into()), "/shorten");
    let p = prompt(&sent);
    assert!(p.contains("your answer above") && p.contains("don't use `note_propose_edit`"));
    answered(&mut rt, "answer:1");
    // Another word after a slash is the agent's own business.
    send(&mut rt, Target::Answer("answer:1".into()), "/compact");
    assert_eq!(prompt(&sent), "/compact");
}

#[test]
fn the_texts_menu_runs_commands_on_the_selection() {
    let (mut rt, sent) = app(&["Trip\nFly on the 4th\nPack light\nEnd\n"]);
    let items = |m: &PopupMenu| -> Vec<String> {
        m.entries()
            .iter()
            .map(|e| match e {
                PopupEntry::Item(i) => i.title().to_owned(),
                PopupEntry::Submenu { title, .. } => format!("{title} ▸"),
                _ => "-".into(),
            })
            .collect()
    };
    let menu = submenu(&rt.state);
    assert_eq!(
        items(&menu),
        [
            "Make ▸",
            "Plan ▸",
            "Write ▸",
            "Think ▸",
            "How it answers ▸",
            "-",
            "New Command…"
        ]
    );
    let point = rune::PointerPress { x: 200.0, y: 200.0 };
    let select = |rt: &mut Runtime<State>, from: &str, to: &str| {
        rt.update(|s, _| {
            let doc = &mut s.notes.open_mut().editor.doc;
            let a = doc.text.find(from).unwrap();
            let b = doc.text.find(to).unwrap() + to.len();
            doc.set_selection(a, b);
        });
    };
    // Whole lines: they go along, and the answer lands under the last one.
    select(&mut rt, "Fly", "light\n");
    rt.update(|s, tx| assert!(pick_menu(s, "mm-command:summary", 6, point, tx)));
    let a = asks(&sent);
    assert!(
        a[0].2
            .contains(&format!("{}Fly on the 4th\nPack light", ask::CONTEXT_LEAD)),
        "{:?}",
        a[0].2
    );
    assert!(prompt(&sent).contains("the text I selected"));
    assert_eq!(
        rt.state.notes.open().editor.doc.text,
        format!("Trip\nFly on the 4th\nPack light{}\nEnd\n", ask::MARK)
    );
    // Words within a line: named in the prompt.
    select(&mut rt, "on the", "4th");
    rt.update(|s, tx| assert!(pick_menu(s, "mm-command:explain", 6, point, tx)));
    assert!(prompt(&sent).contains("words I selected in my note: “on the 4th”"));
    // One that needs words asks in the window, and the selection is still there for it.
    select(&mut rt, "on the", "4th");
    rt.update(|s, tx| assert!(pick_menu(s, "mm-command:translate", 6, point, tx)));
    settle(&mut rt);
    typ(&mut rt, "Hindi");
    press(&mut rt, Key::Enter);
    assert!(prompt(&sent).contains("“on the 4th”"), "{}", prompt(&sent));
    rt.update(|s, tx| assert!(!pick_menu(s, "copy", 6, point, tx), "not ours"));
}

#[test]
fn the_history_keeps_the_command_as_typed() {
    let (mut rt, _) = app(&["Trip\n"]);
    typ(&mut rt, "/ideas for the weekend");
    press(&mut rt, Key::Enter);
    rt.update(|s, _| {
        s.record_history(std::time::Instant::now());
    });
    let id = rt.state.notes.open_id();
    let questions: Vec<String> = rt
        .state
        .history_of(id)
        .0
        .into_iter()
        .map(|e| e.question)
        .collect();
    assert_eq!(questions, ["/ideas for the weekend"]);
}

// ---------------------------------------------------------------------------------------------
// The user's own
// ---------------------------------------------------------------------------------------------

fn button(rt: &mut Runtime<State>, key: &str) {
    rt.click(&format!("custom/custom-body/custom-buttons/{key}"));
    settle(rt);
}

fn problem(rt: &Runtime<State>) -> Option<String> {
    rt.state.custom.as_ref().and_then(|w| w.problem.clone())
}

#[test]
fn custom_makes_a_command_that_outlives_the_app_and_runs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let load = || SettingsFile::load(&path, crate::settings::preset()).0;
    let (mut rt, sent) = app_with(&["Yesterday: shipped it\n"], roster(), Some(load()));
    typ(&mut rt, "/custom");
    press(&mut rt, Key::Enter);
    assert!(in_tree(&rt, "custom"), "its window opens");
    assert_eq!(text(&rt), "Yesterday: shipped it\n");
    typ(&mut rt, "Stand Up");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "Write my standup.");
    press(&mut rt, Key::Enter);
    typ(&mut rt, "One line each.");
    assert!(in_tree(&rt, "custom"), "Return is a new line in the prompt");
    button(&mut rt, "custom-save");
    assert!(!in_tree(&rt, "custom"));

    // Another launch, from the file.
    drop(rt);
    let (mut rt, _) = app_with(&["Yesterday: shipped it\n"], roster(), Some(load()));
    drop(sent);
    typ(&mut rt, "/");
    assert_eq!(names(&rt)[0], "stand-up", "the user's own come first");
    assert!(in_tree(&rt, "group-yours"));
    let sent: SentTo = Rc::default();
    let link = sent.clone();
    rt.update(|s, _| {
        s.asks = Asks::new(Box::new(move |_: link::Outbox| {
            Box::new(RecFor(String::new(), link.clone()))
        }));
        s.asks.set_roster(&roster());
    });
    typ(&mut rt, "stand");
    press(&mut rt, Key::Enter);
    let p = prompt(&sent);
    assert!(p.ends_with("Write my standup.\nOne line each."), "{p}");
}

#[test]
fn custom_refuses_names_that_are_taken_or_cant_be_typed() {
    let (mut rt, _) = app(&[""]);
    rt.update(|s, tx| {
        s.prefs.file.settings.put_command(None, "standup", "Mine.");
        custom::open(s, "", tx);
    });
    settle(&mut rt);
    let try_name = |rt: &mut Runtime<State>, name: &str, says: &str| {
        rt.update(|s, tx| {
            let w = s.custom.as_mut().unwrap();
            w.name = TextEdit::new(name);
            w.prompt = TextEdit::new("Do it.");
            custom::save(s, tx);
        });
        let why = problem(rt).unwrap_or_default();
        assert!(why.contains(says), "{name:?}: {why}");
        assert_eq!(rt.state.prefs.settings().commands.len(), 1);
    };
    try_name(&mut rt, "canvas", "/canvas is built in");
    try_name(&mut rt, "/Custom", "/custom is built in");
    try_name(&mut rt, "standup", "You already have /standup");
    try_name(&mut rt, "a/b", "letters, digits");
    try_name(&mut rt, "", "Give it a name");
    settle(&mut rt);
    assert!(in_tree(&rt, "custom-problem"));
    for (prompt, says) in [("  \n", "Say what"), (&*"x".repeat(9000), "too long")] {
        rt.update(|s, tx| {
            let w = s.custom.as_mut().unwrap();
            w.name = TextEdit::new("mine");
            w.prompt = TextEdit::new(prompt);
            custom::save(s, tx);
        });
        assert!(problem(&rt).unwrap().contains(says));
    }
}

#[test]
fn custom_changes_and_deletes_a_command() {
    let (mut rt, _) = app(&[""]);
    rt.update(|s, _| {
        s.prefs.file.settings.put_command(None, "standup", "Mine.");
        s.prefs
            .file
            .settings
            .put_command(None, "recipe", "For {input}.");
    });
    typ(&mut rt, "/custom");
    press(&mut rt, Key::Enter);
    assert!(!in_tree(&rt, "custom-delete"), "nothing to delete yet");
    rt.click("custom/custom-body/custom-list/own-0");
    settle(&mut rt);
    let w = rt.state.custom.as_ref().unwrap();
    assert_eq!(
        (w.name.text.as_str(), w.prompt.text.as_str()),
        ("standup", "Mine.")
    );
    // A click outside keeps it open; what's typed isn't lost.
    rt.pointer_move(20.0, 650.0);
    rt.pointer_down(20.0, 650.0);
    rt.pointer_up(20.0, 650.0);
    settle(&mut rt);
    assert!(in_tree(&rt, "custom"));
    // A new name and prompt, saved with ⌘Return.
    rt.update(|s, tx| {
        s.custom.as_mut().unwrap().name = TextEdit::new("daily");
        s.custom.as_mut().unwrap().prompt = TextEdit::new("Mine, daily.");
        tx.focus(custom::PROMPT, false);
    });
    settle(&mut rt);
    cmd_return(&mut rt);
    assert!(!in_tree(&rt, "custom"));
    let kept = |rt: &Runtime<State>| -> Vec<String> {
        let own = &rt.state.prefs.settings().commands;
        own.iter()
            .map(|c| format!("{}: {}", c.name, c.prompt))
            .collect()
    };
    assert_eq!(kept(&rt), ["daily: Mine, daily.", "recipe: For {input}."]);
    // `/custom daily` opens that one. Delete asks once more.
    typ(&mut rt, "/custom daily");
    press(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.custom.as_ref().unwrap().editing,
        Some((0, "daily".to_owned()))
    );
    button(&mut rt, "custom-delete");
    assert_eq!(kept(&rt).len(), 2, "not yet");
    button(&mut rt, "custom-delete");
    assert_eq!(kept(&rt), ["recipe: For {input}."]);
    assert!(in_tree(&rt, "custom"), "ready for the next one");
    press(&mut rt, Key::Escape);
    assert!(!in_tree(&rt, "custom"));
    typ(&mut rt, "x");
    assert_eq!(text(&rt), "x", "typing goes to the note again");
}

#[test]
fn two_commands_of_one_name_can_be_told_apart_and_nothing_is_lost() {
    // Only a settings file changed by hand has two.
    let mut s = Settings::first_run(crate::settings::preset());
    s.commands = ["One.", "Two."]
        .map(|p| mm_settings::Command::new("standup", p))
        .to_vec();
    let (mut rt, _) = app_with(&[""], roster(), Some(SettingsFile::in_memory(s)));
    let kept = |rt: &Runtime<State>| -> Vec<(String, String)> {
        let own = rt.state.prefs.settings().commands.iter();
        own.map(|c| (c.name.clone(), c.prompt.clone())).collect()
    };
    rt.update(|s, tx| custom::open(s, "", tx));
    settle(&mut rt);
    rt.click("custom/custom-body/custom-list/own-1");
    settle(&mut rt);
    let w = rt.state.custom.as_ref().unwrap();
    assert_eq!(w.prompt.text, "Two.", "the one that was clicked");
    rt.update(|s, tx| {
        s.custom.as_mut().unwrap().prompt = TextEdit::new("Two, changed.");
        custom::save(s, tx);
    });
    settle(&mut rt);
    assert!(in_tree(&rt, "custom"), "stays open with what was typed");
    assert!(problem(&rt).unwrap().contains("another /standup"));
    rt.update(|s, tx| {
        s.custom.as_mut().unwrap().name = TextEdit::new("daily");
        custom::save(s, tx);
    });
    let pair = |n: &str, p: &str| (n.to_owned(), p.to_owned());
    assert_eq!(
        kept(&rt),
        [pair("standup", "One."), pair("daily", "Two, changed.")]
    );
    // One that isn't where it was is never written over.
    rt.update(|s, tx| {
        custom::open(s, "standup", tx);
        s.prefs.file.settings.commands.reverse();
        custom::save(s, tx);
    });
    settle(&mut rt);
    assert!(problem(&rt).unwrap().contains("changed meanwhile"));
    // Delete takes out the one that's open.
    rt.update(|s, tx| custom::open(s, "daily", tx));
    settle(&mut rt);
    button(&mut rt, "custom-delete");
    button(&mut rt, "custom-delete");
    assert_eq!(kept(&rt), [pair("standup", "One.")]);
}

#[test]
fn customs_window_stays_inside_the_smallest_window() {
    let (mut rt, _) = app_sized(&[""], roster(), None, (520.0, 360.0));
    rt.update(|s, tx| {
        for n in ["a", "b", "c", "d", "e", "f"] {
            s.prefs.file.settings.put_command(None, n, "Do it.");
        }
        custom::open(s, "a", tx);
    });
    settle(&mut rt);
    let r = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("custom"))
        .unwrap()
        .rect;
    assert!(r[0] >= 0.0 && r[0] + r[2] <= 520.0, "{r:?}");
    assert!(r[1] >= 0.0 && r[1] + r[3] <= 360.0, "{r:?}");
}

#[test]
fn a_command_of_the_users_wins_over_a_built_in_added_later() {
    // As kept by a mindmirror that had no /canvas yet, and entries only a hand could write.
    let own = [
        mm_settings::Command::new("canvas", "My own canvas."),
        mm_settings::Command::new("Bad Name", "x"),
        mm_settings::Command::new("empty", " "),
        mm_settings::Command::new("custom", "x"),
        mm_settings::Command::new("canvas", "Twice."),
    ];
    let got = all(&own);
    let canvas: Vec<&Command> = got.iter().filter(|c| c.name == "canvas").collect();
    assert_eq!(canvas.len(), 1);
    assert_eq!(canvas[0].prompt, "My own canvas.");
    assert_eq!(
        got.len(),
        builtins().len(),
        "the unusable ones aren't listed"
    );
    // Changing it keeps the name.
    let mut s = Settings::first_run(crate::settings::preset());
    s.commands = own[..1].to_vec();
    let (mut rt, _) = app_with(&[""], roster(), Some(SettingsFile::in_memory(s)));
    rt.update(|s, tx| {
        custom::open(s, "canvas", tx);
        s.custom.as_mut().unwrap().prompt = TextEdit::new("Changed.");
        custom::save(s, tx);
        assert_eq!(s.prefs.settings().commands[0].prompt, "Changed.");
    });
}
