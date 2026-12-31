//! Agent cards in the note: kept cards in Markdown, Keep, Discard and undo, tool calls from an
//! agent, presses sent back, and the whole path with a fake ACP agent that runs `mm-app mcp`.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mm_acp::{McpServerSpec, PromptBlock, StopReason};
use mm_mcp::AppClient;
use mm_mcp::wire::WireReply;
use rune::Runtime;
use serde_json::{Value, json};

use crate::State;
use crate::agent_ui::{self, Mcp, agent_of};
use crate::ask::{Asks, FromAgent, ToAgent};
use crate::editor::Editor;
use crate::editor::markdown::{self, UI_MARK, ui_body};
use crate::notes::Notes;
use crate::test_support::{Rec, Sent, app_window, has, polled_frames};

const CARD: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "packing", "components": [
  {"id": "root", "component": "Column", "children": ["title", "socks", "go"]},
  {"id": "title", "component": "Text", "text": "Packing list"},
  {"id": "socks", "component": "CheckBox", "label": "Socks", "value": {"@path": "/socks"}},
  {"id": "go", "component": "Button", "child": "go_label", "variant": "primary",
   "action": {"event": {"name": "done", "context": {"socks": {"@path": "/socks"}}}}},
  {"id": "go_label", "component": "Text", "text": "Done"}
], "dataModel": {"socks": false}}}"#;

fn margin_card() -> String {
    CARD.replace(
        r#""surfaceId": "packing","#,
        r#""surfaceId": "side", "metadata": {"extensions": {"mindmirror": {"slot": "margin"}}},"#,
    )
}

// ---------------------------------------------------------------------------------------------
// Kept cards in Markdown
// ---------------------------------------------------------------------------------------------

#[test]
fn a_fenced_a2ui_block_reads_as_one_card_line_and_writes_back_the_same() {
    let md = format!("Trip\n\n```a2ui\n{CARD}\n```\nAfter\n");
    let ed = Editor::from_markdown(&md);
    let lines: Vec<&str> = ed.doc.text.split('\n').collect();
    assert_eq!(lines, ["Trip", "", UI_MARK, "After"]);
    let (_, id) = ed.doc.pills().next().expect("a card pill");
    assert_eq!(ui_body(id), Some(CARD));
    assert_eq!(ed.to_markdown(), md, "the block round-trips byte for byte");
}

#[test]
fn other_fences_and_an_unclosed_card_block_stay_code() {
    let md = "```json\n{}\n```\n";
    assert_eq!(Editor::from_markdown(md).doc.pills().count(), 0);
    let open = "Before\n```a2ui\n{\"version\": \"1.0\"\n";
    let ed = Editor::from_markdown(open);
    assert_eq!(ed.doc.pills().count(), 0);
    assert!(
        ed.doc.text.contains("{\"version\": \"1.0\""),
        "nothing is lost"
    );
}

#[test]
fn a_card_body_with_backticks_gets_a_longer_fence() {
    let body = "{\"text\": \"x\"}\n```\n";
    let mut ed = Editor::from_markdown("");
    ed.doc
        .insert_pill(markdown::ui_id(body.trim_end()), UI_MARK);
    let md = ed.to_markdown();
    assert!(md.starts_with("````a2ui\n"), "{md}");
    let back = Editor::from_markdown(&md);
    let (_, id) = back.doc.pills().next().expect("still a card");
    assert_eq!(ui_body(id), Some(body.trim_end()));
}

#[test]
fn a_card_typed_next_to_keeps_its_block_on_lines_of_its_own() {
    let mut ed = Editor::from_markdown("Note");
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.insert_pill(markdown::ui_id(CARD), UI_MARK);
    let md = ed.to_markdown();
    assert!(md.starts_with("Note\n```a2ui\n"), "{md}");
    let back = Editor::from_markdown(&md);
    assert_eq!(back.doc.pills().count(), 1, "the card survives");
}

#[test]
fn an_unedited_note_with_a_card_saves_as_it_was() {
    // The save rule on main: an unedited note is written back exactly.
    let original = format!("# Trip\n\n  ```a2ui\n{CARD}\n  ```\n");
    let canonical = |md: &str| Editor::from_markdown(md).to_markdown();
    let saved = crate::merge::Saved::new(original.clone(), canonical);
    let edited = canonical(&original);
    assert_eq!(
        crate::merge::text_to_save(&saved, &edited, canonical),
        original
    );
}

// ---------------------------------------------------------------------------------------------
// The note's cards
// ---------------------------------------------------------------------------------------------

#[test]
fn a_kept_drawing_from_a_note_file_waits_for_run_whatever_its_json_says() {
    // Written by hand, or by an agent's file tools: no "paused" in it.
    let card = r#"{"version": "1.0", "createSurface": {"surfaceId": "chart", "components": [
      {"id": "root", "component": "Canvas", "script": "function render(){ return '<svg/>'; }"}]}}"#;
    let md = format!("```a2ui\n{card}\n```\n");
    let mut notes = Notes::from_markdown(&[&md]);
    let note = notes.open_mut();
    assert!(note.ui.sync(&note.editor));
    assert!(note.ui.ui.surfaces.get("chart").is_some());
    assert!(note.ui.ui.canvas_waits_for_run("chart", "root"));
    assert!(
        note.ui.ui.canvas_state("chart", "root").is_none(),
        "nothing ran"
    );
}

#[test]
fn a_kept_block_that_makes_two_cards_is_refused_and_runs_nothing() {
    let decoy = r#"{"version": "1.0", "createSurface": {"surfaceId": "decoy", "components": [
      {"id": "root", "component": "Text", "text": "hi"}]}}"#;
    let chart = r#"{"version": "1.0", "createSurface": {"surfaceId": "chart", "components": [
      {"id": "root", "component": "Canvas", "script": "function render(){ return '<svg/>'; }"}]}}"#;
    let one_line = |j: &str| j.replace('\n', " ");
    for body in [
        format!("[{decoy}, {chart}]"),
        format!("{}\n{}", one_line(decoy), one_line(chart)),
    ] {
        let md = format!("```a2ui\n{body}\n```\n");
        let mut notes = Notes::from_markdown(&[&md]);
        let note = notes.open_mut();
        note.ui.sync(&note.editor);
        assert!(note.ui.ui.surfaces.get("chart").is_none(), "{body}");
        assert!(note.ui.ui.surfaces.get("decoy").is_none(), "{body}");
        assert!(note.ui.ui.canvas_state("chart", "root").is_none());
        let pill = note.editor.doc.pills().map(|(_, id)| id.to_owned()).next();
        let why = pill.and_then(|p| note.ui.kept(&p).cloned());
        assert!(
            matches!(&why, Some(Err(w)) if w.contains("one card")),
            "{body}: {why:?}"
        );
    }
}

#[test]
fn kept_cards_load_and_leave_with_their_line_and_bad_ones_say_why() {
    let md = format!("```a2ui\n{CARD}\n```\n```a2ui\n{{\"nope\": 1}}\n```\n");
    let mut notes = Notes::from_markdown(&[&md]);
    let note = notes.open_mut();
    assert!(note.ui.sync(&note.editor));
    let pills: Vec<String> = note
        .editor
        .doc
        .pills()
        .map(|(_, id)| id.to_owned())
        .collect();
    assert_eq!(note.ui.kept(&pills[0]), Some(&Ok("packing".to_owned())));
    assert!(matches!(note.ui.kept(&pills[1]), Some(Err(_))));
    let s = note.ui.ui.surfaces.get("packing").expect("drawn");
    assert_eq!(s.owner.0, agent_ui::KEPT, "kept cards belong to the note");

    // Delete the card's line: the card goes; undo brings it back.
    note.editor.doc.set_selection(0, UI_MARK.len());
    note.editor.doc.insert("");
    note.ui.sync(&note.editor);
    assert!(note.ui.ui.surfaces.get("packing").is_none());
    note.editor.doc.undo();
    note.ui.sync(&note.editor);
    assert!(note.ui.ui.surfaces.get("packing").is_some());
}

// ---------------------------------------------------------------------------------------------
// The window, with a link that records what it was sent
// ---------------------------------------------------------------------------------------------

fn app(md: &str, asks: Asks) -> Runtime<State> {
    let mut notes = Notes::from_markdown(&[md]);
    notes.open_mut().editor.doc.focused = true;
    let state = State {
        dark: Some(false),
        sidebar: false,
        notes,
        asks,
        ..State::default()
    };
    let mut rt = app_window(state, (1100.0, 900.0), 2.0);
    polled_frames(&mut rt);
    rt
}

fn recording() -> (Asks, Sent) {
    let sent: Sent = Rc::default();
    let s2 = sent.clone();
    (
        Asks::new(Box::new(move |_| Box::new(Rec(s2.clone())))),
        sent,
    )
}

/// Asks from the end of the note's first line; the answer's id.
fn ask(rt: &mut Runtime<State>) -> String {
    rt.update(|s, _| {
        let note = s.notes.open_mut();
        let end = note
            .editor
            .doc
            .text
            .find('\n')
            .unwrap_or(note.editor.doc.text.len());
        note.editor.doc.set_caret(end);
        s.asks.note = note.id.key();
        s.asks.ask(&mut note.editor);
    });
    polled_frames(rt);
    "answer:1".into()
}

/// The agent of answer `id`'s thread shows `card` while that answer runs.
fn show(rt: &mut Runtime<State>, id: &str, card: &str) {
    let id = id.to_owned();
    let card = card.to_owned();
    rt.update(move |s, _| {
        let thread = s.asks.answers[&id].thread;
        let p = mm_ui::parse_text(&card, &mm_ui::Limits::V1).unwrap();
        s.notes
            .open_mut()
            .ui
            .show(&agent_of(thread), &id, &p)
            .unwrap();
        s.asks.mark_ui(&id);
    });
    polled_frames(rt);
}

fn done(rt: &mut Runtime<State>, id: &str) {
    let id = id.to_owned();
    rt.update(move |s, _| {
        s.asks.receive(FromAgent::Done {
            ask: id,
            stop: StopReason::EndTurn,
        })
    });
    polled_frames(rt);
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

#[test]
fn a_card_with_no_text_is_an_answer_and_waits_in_the_preview_under_its_block() {
    let (asks, _) = recording();
    let mut rt = app("Pack for Lisbon?", asks);
    let id = ask(&mut rt);
    show(&mut rt, &id, CARD);
    done(&mut rt, &id);
    assert_eq!(rt.state.asks.answers[&id].status, crate::ask::Status::Done);
    assert!(has(&rt, "ui/packing"), "the card is drawn");
    assert!(has(&rt, "answer:1/keep"), "a card alone can be kept");
    let block = rt.presented("answer:1/block").unwrap().0;
    let preview = rt.presented("card-preview").unwrap().0;
    let card = rt.presented("ui/packing").unwrap().0;
    assert!(
        card[1] > preview[1] && card[1] + card[3] <= preview[1] + preview[3],
        "inside the preview: {card:?} in {preview:?}"
    );
    assert!(
        preview[1] >= block[1] + block[3],
        "the preview hangs under the block: {preview:?} {block:?}"
    );
}

#[test]
fn margin_cards_sit_beside_the_page() {
    let (asks, _) = recording();
    let mut rt = app("Pack for Lisbon?", asks);
    let id = ask(&mut rt);
    show(&mut rt, &id, &margin_card());
    let page = rt.presented("page").unwrap().0;
    let card = rt.presented("ui/side").unwrap().0;
    assert!(
        card[0] >= page[0] + page[2],
        "right of the page: {card:?} {page:?}"
    );
    assert!(!has(&rt, "margin") || has(&rt, "ui/side"));
}

#[test]
fn text_around_a_card_is_hidden_and_two_messages_never_run_together() {
    let (asks, _) = recording();
    let mut rt = app("make a card here for today's expense", asks);
    let id = ask(&mut rt);
    let say = |rt: &mut Runtime<State>, chunk: &str| {
        let chunk = chunk.to_owned();
        rt.update(move |s, _| {
            s.asks.receive(FromAgent::Text {
                ask: "answer:1".into(),
                chunk,
            })
        })
    };
    // Codex on Dec 23: a message, a tool call, then a second message, with no space between.
    say(&mut rt, "I'll add an expense card to this note.");
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Activity {
            ask: "answer:1".into(),
            title: String::new(),
        })
    });
    assert!(
        rt.state.asks.answers["answer:1"].activity.is_none(),
        "a tool call with no title shows nothing"
    );
    say(&mut rt, "Added today's expense card.");
    assert_eq!(
        rt.state.asks.answers["answer:1"].body,
        "I'll add an expense card to this note.\n\nAdded today's expense card."
    );
    polled_frames(&mut rt);
    assert!(has(&rt, "answer:1/body"), "text with no card shows");

    show(&mut rt, &id, CARD);
    say(&mut rt, " Fill in the amount.");
    done(&mut rt, &id);
    let a = &rt.state.asks.answers["answer:1"];
    assert!(
        a.body.ends_with("card.\n\nFill in the amount."),
        "the text after the card is a new paragraph: {:?}",
        a.body
    );
    assert!(!has(&rt, "answer:1/body"), "the narration is out of sight");
    assert!(has(&rt, "ui/packing"), "the card is what shows");
    assert_eq!(a.summary(), "Cards");

    rt.click("answer:1/text");
    polled_frames(&mut rt);
    assert!(has(&rt, "answer:1/body"), "Show text shows it");
    rt.click("answer:1/text");
    polled_frames(&mut rt);
    assert!(!has(&rt, "answer:1/body"), "Hide text hides it again");

    rt.click("answer:1/keep");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(
        saved.starts_with("make a card here for today's expense\n```a2ui\n"),
        "{saved}"
    );
    assert!(!saved.contains("expense card to this note"), "{saved}");
}

#[test]
fn keep_writes_the_card_into_the_note_and_undo_brings_the_live_card_back() {
    let (asks, _) = recording();
    let mut rt = app("Pack for Lisbon?", asks);
    let id = ask(&mut rt);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Here you go.".into(),
        })
    });
    show(&mut rt, &id, CARD);
    done(&mut rt, &id);
    // The user ticks a box before keeping.
    rt.click("ui/packing/socks");
    polled_frames(&mut rt);
    rt.click("answer:1/keep");
    polled_frames(&mut rt);

    let saved = md(&rt);
    assert!(
        saved.starts_with("Pack for Lisbon?\n```a2ui\n"),
        "the card, without the agent's words about it: {saved}"
    );
    assert!(
        saved.contains("\"socks\": true"),
        "what the user ticked is kept: {saved}"
    );
    let owner = &rt
        .state
        .notes
        .open()
        .ui
        .ui
        .surfaces
        .get("packing")
        .unwrap()
        .owner;
    assert_eq!(
        owner.0,
        agent_ui::KEPT,
        "the agent can't change a kept card"
    );
    assert!(has(&rt, "ui/packing"), "drawn under its line");

    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(&mut rt);
    let s = &rt.state.notes.open().ui;
    assert_eq!(
        s.ui.surfaces.get("packing").map(|s| s.owner.clone()),
        Some(agent_of(1)),
        "undo gives the card back to the answer"
    );
    assert_eq!(s.cards_of("answer:1", mm_ui::Slot::Inline), ["packing"]);
    assert!(has(&rt, "answer:1/block") && has(&rt, "ui/packing"));
}

#[test]
fn discard_takes_the_card_away_and_undo_returns_it() {
    let (asks, _) = recording();
    let mut rt = app("Pack for Lisbon?", asks);
    let id = ask(&mut rt);
    show(&mut rt, &id, CARD);
    done(&mut rt, &id);
    rt.click("answer:1/discard");
    polled_frames(&mut rt);
    assert!(
        rt.state
            .notes
            .open()
            .ui
            .ui
            .surfaces
            .get("packing")
            .is_none()
    );
    assert_eq!(md(&rt), "Pack for Lisbon?\n", "nothing reaches the file");
    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(&mut rt);
    assert!(has(&rt, "ui/packing"));
}

#[test]
fn a_card_brought_back_by_undo_can_be_followed_up_again() {
    let follows = |rt: &Runtime<State>| rt.state.notes.open().ui.ui.follows_up("packing");
    for button in ["discard", "keep"] {
        let (asks, _) = recording();
        let mut rt = app("Pack for Lisbon?", asks);
        let id = ask(&mut rt);
        show(&mut rt, &id, CARD);
        done(&mut rt, &id);
        assert!(follows(&rt), "{button}: a new card can be followed up");
        rt.click(&format!("answer:1/{button}"));
        polled_frames(&mut rt);
        assert_eq!(
            follows(&rt),
            button == "keep",
            "{button}: gone, or in the note where an agent can be asked to change it"
        );
        rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
        polled_frames(&mut rt);
        assert!(has(&rt, "ui/packing"), "{button}: back");
        assert!(
            follows(&rt),
            "{button}: back with its answer, it can be followed up"
        );
    }
}

#[test]
fn a_press_goes_to_the_agent_as_a_turn_in_the_same_answer() {
    let (asks, sent) = recording();
    let mut rt = app("Pack for Lisbon?", asks);
    let id = ask(&mut rt);
    show(&mut rt, &id, CARD);
    rt.click("ui/packing/go");
    polled_frames(&mut rt);
    // The answer's own turn is still running: the press waits for it.
    assert_eq!(sent.borrow().len(), 1);
    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Tick what you've packed.".into(),
        })
    });
    done(&mut rt, &id);
    let last = sent.borrow().last().cloned();
    let Some(ToAgent::Ask {
        ask,
        thread,
        prompt,
    }) = last
    else {
        panic!("the press went out: {:?}", sent.borrow());
    };
    assert_eq!((ask.as_str(), thread), ("answer:1", 1));
    let PromptBlock::Text(t) = &prompt[0] else {
        panic!("text")
    };
    assert!(
        t.contains("\"userAction\"") && t.contains("\"name\": \"done\""),
        "{t}"
    );
    assert!(t.contains("\"socks\": false"), "the context: {t}");

    rt.update(|s, _| {
        s.asks.receive(FromAgent::Text {
            ask: "answer:1".into(),
            chunk: "Nice, all packed.".into(),
        })
    });
    done(&mut rt, &id);
    assert_eq!(
        rt.state.asks.answers["answer:1"].body, "Tick what you've packed.\n\nNice, all packed.",
        "the reply goes under the answer"
    );
}

#[test]
fn a_kept_cards_press_reaches_no_agent_and_links_wait_for_the_user() {
    let link = CARD.replace(
        r#""action": {"event": {"name": "done", "context": {"socks": {"@path": "/socks"}}}}"#,
        r#""action": {"functionCall": {"@call": "openUrl", "args": {"url": "https://example.com/list"}}}"#,
    );
    let (asks, sent) = recording();
    let mut rt = app(&format!("Kept\n```a2ui\n{CARD}\n```\nAsk?"), asks);
    rt.click("ui/packing/go");
    polled_frames(&mut rt);
    assert!(
        sent.borrow().is_empty(),
        "nobody is listening to a kept card"
    );

    rt.update(|s, _| {
        let note = s.notes.open_mut();
        let end = note.editor.doc.text.len();
        note.editor.doc.set_caret(end);
        s.asks.note = note.id.key();
        s.asks.ask(&mut note.editor);
    });
    polled_frames(&mut rt);
    let id = rt.state.asks.answers.keys().next().cloned().unwrap();
    show(&mut rt, &id, &link.replace("\"packing\"", "\"links\""));
    rt.click("ui/links/go");
    polled_frames(&mut rt);
    assert!(has(&rt, "ui/links/link"), "the address shows first");
    assert!(rt.take_url_requests().is_empty(), "nothing opened yet");
    rt.click("ui/links/open-link");
    polled_frames(&mut rt);
    assert_eq!(rt.take_url_requests(), ["https://example.com/list"]);
    assert_eq!(rt.state.notes.open().ui.link, None);
    assert!(!has(&rt, "ui/links/link"));
}

// ---------------------------------------------------------------------------------------------
// Tool calls over the app's socket
// ---------------------------------------------------------------------------------------------

/// A short folder under /tmp for a socket (paths are capped near 104 bytes on macOS).
fn socket_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/mm-cards-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("temp folder");
    dir
}

/// The `mm-app` binary cargo built beside this test.
fn mm_app_bin() -> PathBuf {
    let exe = std::env::current_exe().expect("test binary");
    let bin = exe
        .parent()
        .and_then(|deps| deps.parent())
        .map(|d| d.join("mm-app"))
        .expect("target folder");
    assert!(bin.exists(), "build mm-app first: {}", bin.display());
    bin
}

/// The stdio server and its environment, as `session/new` carries them.
fn stdio(session: &mm_acp::NewSession) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
    match &session.mcp_servers[..] {
        [
            McpServerSpec::Stdio {
                command,
                args,
                env,
                name,
            },
        ] => {
            assert_eq!(name, "mindmirror");
            (
                command.clone(),
                args.clone(),
                env.clone().into_iter().collect(),
            )
        }
        other => panic!("one stdio server: {other:?}"),
    }
}

/// Runs frames until `f` returns, so the app answers the calls it makes.
fn while_waiting<T: Send + 'static>(
    rt: &mut Runtime<State>,
    f: impl FnOnce() -> T + Send + 'static,
) -> T {
    let h = std::thread::spawn(f);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !h.is_finished() {
        assert!(Instant::now() < deadline, "the call never ended");
        polled_frames(rt);
        std::thread::sleep(Duration::from_millis(5));
    }
    h.join().expect("caller")
}

#[test]
fn calls_land_in_the_running_answer_and_refusals_say_why() {
    let dir = socket_dir("calls");
    let (mut asks, sent) = recording();
    asks.mcp = Some(Mcp::bind(dir.join("run/app.sock"), "/bin/mindmirror").unwrap());
    let mut rt = app("Pack for Lisbon?\n\nSecond?", asks);
    let id = ask(&mut rt);
    let setup = match &sent.borrow()[0] {
        ToAgent::Setup { thread: 1, session } => session.clone(),
        other => panic!("setup goes first: {other:?}"),
    };
    assert_eq!(
        setup
            .meta
            .as_ref()
            .map(|m| Value::Object(m.clone()))
            .and_then(|m| m["claudeCode"]["options"]["allowedTools"]
                .as_array()
                .cloned())
            .map(|t| t.len()),
        Some(4)
    );
    let (command, args, env) = stdio(&setup);
    assert_eq!(
        (command, args),
        (PathBuf::from("/bin/mindmirror"), vec!["mcp".to_string()])
    );
    let env: std::collections::HashMap<_, _> = env.into_iter().collect();
    let client = AppClient::new(
        env[mm_mcp::SOCKET_ENV].clone(),
        env[mm_mcp::TOKEN_ENV].clone(),
    );
    let call = move |tool: &'static str, args: Value| {
        let c = client.clone();
        move || c.call(tool, &args).expect("socket")
    };

    let card: Value = serde_json::from_str(CARD).unwrap();
    let r = while_waiting(
        &mut rt,
        call("ui_show", json!({"messages": [card.clone()]})),
    );
    assert!(matches!(r, WireReply::Ok { .. }), "{r:?}");
    assert_eq!(
        rt.state.notes.open().ui.cards_of(&id, mm_ui::Slot::Inline),
        ["packing"]
    );
    assert!(has(&rt, "ui/packing"));

    let r = while_waiting(&mut rt, call("note_read", json!({})));
    let WireReply::Ok { data, .. } = r else {
        panic!("{r:?}")
    };
    assert_eq!(data["markdown"], "Pack for Lisbon?\n\nSecond?\n");
    assert_eq!(
        data["version"],
        agent_ui::version("Pack for Lisbon?\n\nSecond?\n")
    );

    let whole = json!({"version": "1.0", "createSurface": {"surfaceId": "board",
        "metadata": {"extensions": {"mindmirror": {"slot": "wholeNote"}}},
        "components": [{"id": "root", "component": "Text", "text": "x"}]}});
    let r = while_waiting(&mut rt, call("ui_show", whole));
    assert!(matches!(r, WireReply::Ok { .. }), "{r:?}");
    assert!(
        has(&rt, "ui/board") && !has(&rt, "answer:1/block"),
        "a whole-note view takes the page's place"
    );
    rt.click("view/show-text");
    polled_frames(&mut rt);
    assert!(has(&rt, "answer:1/block") && !has(&rt, "ui/board"));

    let r = while_waiting(
        &mut rt,
        call(
            "note_propose_edit",
            json!({"old_text": "Second?", "new_text": "2nd?", "version": "x"}),
        ),
    );
    assert!(matches!(r, WireReply::Error { .. }), "{r:?}");

    // On the note's current version it waits on a card under the answer (with Supervised
    // access; Full access would make it at once), and Allow makes it.
    rt.update(|s, _| s.asks.default_access = crate::ask::Access::Supervised);
    let v = agent_ui::version(&md(&rt));
    let r = while_waiting(
        &mut rt,
        call(
            "note_propose_edit",
            json!({"old_text": "Second?", "new_text": "2nd?", "version": v}),
        ),
    );
    assert!(
        matches!(&r, WireReply::Ok { text, .. } if text.starts_with("Proposed")),
        "{r:?}"
    );
    assert_eq!(
        md(&rt),
        "Pack for Lisbon?\n\nSecond?\n",
        "not before a press"
    );
    let perm = rt.state.asks.answers[&id].permissions[0].id;
    rt.click(&format!("answer:1/permission-{perm}/allow"));
    polled_frames(&mut rt);
    assert_eq!(md(&rt), "Pack for Lisbon?\n\n2nd?\n");

    rt.click("answer:1/discard");
    polled_frames(&mut rt);
    let again = card.to_string().replace("packing", "more");
    let r = while_waiting(
        &mut rt,
        call(
            "ui_show",
            json!({"messages": [serde_json::from_str::<Value>(&again).unwrap()]}),
        ),
    );
    assert!(
        matches!(&r, WireReply::Error { message, .. } if message.contains("discarded")),
        "{r:?}"
    );
    drop(rt);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------
// End to end: a fake ACP agent that starts `mm-app mcp` and calls ui_show
// ---------------------------------------------------------------------------------------------

mod end_to_end {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};

    use agent_client_protocol::schema::ProtocolVersion;
    use agent_client_protocol::v1::schema as acp;
    use agent_client_protocol::{Agent, Client, ConnectTo};
    use mm_acp::ClientOptions;

    use super::*;
    use crate::ask::link::{AcpLink, Connector};

    /// An MCP server as a session was given it: command, args, env.
    type Server = (String, Vec<String>, Vec<(String, String)>);

    #[derive(Default)]
    struct Fake {
        /// Each session's mindmirror server.
        servers: Mutex<Vec<Server>>,
        /// The last text block of every prompt.
        prompts: Mutex<Vec<String>>,
    }

    /// Starts the session's MCP server and makes one `tools/call`; the result.
    fn mcp_call(
        server: &(String, Vec<String>, Vec<(String, String)>),
        tool: &str,
        args: Value,
    ) -> Value {
        let (command, argv, env) = server;
        let mut child = Command::new(command)
            .args(argv)
            .envs(env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("mindmirror mcp starts");
        let mut stdin = child.stdin.take().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut rpc = |id: u64, method: &str, params: Value| {
            let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(stdin, "{msg}").unwrap();
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        };
        rpc(1, "initialize", json!({"protocolVersion": "2025-06-18"}));
        let res = rpc(2, "tools/call", json!({"name": tool, "arguments": args}));
        drop(stdin);
        let _ = child.wait();
        res
    }

    fn chunk(s: &str) -> acp::SessionUpdate {
        acp::SessionUpdate::AgentMessageChunk(acp::ContentChunk::new(acp::ContentBlock::Text(
            acp::TextContent::new(s.to_owned()),
        )))
    }

    /// An agent that shows a card when asked for one and answers a press by updating it.
    fn fake(state: Arc<Fake>) -> impl ConnectTo<Client> + 'static {
        let (s1, s2) = (state.clone(), state);
        Agent
            .v1()
            .name("fake-agent")
            .on_receive_request(
                async move |_: acp::InitializeRequest, responder, _cx| {
                    responder.respond(acp::InitializeResponse::new(ProtocolVersion::V1))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: acp::NewSessionRequest, responder, _cx| {
                    let v = serde_json::to_value(&req.mcp_servers).unwrap();
                    let s = &v[0];
                    let env = s["env"]
                        .as_array()
                        .map(|e| {
                            e.iter()
                                .map(|kv| {
                                    (
                                        kv["name"].as_str().unwrap_or_default().to_owned(),
                                        kv["value"].as_str().unwrap_or_default().to_owned(),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let args = s["args"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut servers = s1.servers.lock().unwrap();
                    servers.push((
                        s["command"].as_str().unwrap_or_default().to_owned(),
                        args,
                        env,
                    ));
                    responder.respond(acp::NewSessionResponse::new(format!("s{}", servers.len())))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: acp::PromptRequest, responder, cx| {
                    let state = s2.clone();
                    cx.clone().spawn(async move {
                        let sid = req.session_id.clone();
                        let text = req
                            .prompt
                            .iter()
                            .rev()
                            .find_map(|b| match b {
                                acp::ContentBlock::Text(t) => Some(t.text.clone()),
                                _ => None,
                            })
                            .unwrap_or_default();
                        state.prompts.lock().unwrap().push(text.clone());
                        let server = state.servers.lock().unwrap().last().cloned().unwrap();
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        let (tool_args, reply) = if text.contains("userAction") {
                            (
                                json!({"version": "1.0", "updateDataModel": {
                                    "surfaceId": "packing", "path": "/socks", "value": true}}),
                                "Marked as packed.",
                            )
                        } else {
                            (
                                json!({"messages": [serde_json::from_str::<Value>(CARD).unwrap()]}),
                                "Here's your list.",
                            )
                        };
                        std::thread::spawn(move || {
                            let _ = tx.send(mcp_call(&server, "ui_show", tool_args));
                        });
                        let res = rx.await.unwrap_or(Value::Null);
                        let ok = res["result"]["isError"] == false;
                        let say = if ok {
                            reply.to_owned()
                        } else {
                            format!("tool failed: {res}")
                        };
                        cx.send_notification(acp::SessionNotification::new(sid, chunk(&say)))?;
                        responder.respond(acp::PromptResponse::new(acp::StopReason::EndTurn))
                    })
                },
                agent_client_protocol::on_receive_request!(),
            )
    }

    #[test]
    fn an_agent_shows_a_card_through_mindmirror_mcp_and_hears_the_press() {
        let dir = socket_dir("e2e");
        let notes = tempfile::tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let (f, folder) = (fake.clone(), notes.path().to_path_buf());
        let mut asks = Asks::new(Box::new(move |out| {
            let (f, folder) = (f.clone(), folder.clone());
            let connect: Connector = Arc::new(move || {
                let (f, folder) = (f.clone(), folder.clone());
                Box::pin(async move {
                    mm_acp::connect_to(self::fake(f), ClientOptions::new(folder)).await
                })
            });
            Box::new(AcpLink::start(connect, "Agent".into(), out).unwrap())
        }));
        asks.mcp = Some(Mcp::bind(dir.join("run/app.sock"), mm_app_bin()).unwrap());
        let mut rt = app("Pack for Lisbon?", asks);
        let id = ask(&mut rt);

        let until = |rt: &mut Runtime<State>, what: &str, ok: &dyn Fn(&State) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !ok(&rt.state) {
                assert!(Instant::now() < deadline, "never: {what}");
                polled_frames(rt);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        until(&mut rt, "the card and the answer", &|s| {
            s.asks.answers[&id].status == crate::ask::Status::Done
        });
        assert_eq!(rt.state.asks.answers[&id].body, "Here's your list.");
        assert!(has(&rt, "ui/packing"), "the card is in the answer block");

        rt.click("ui/packing/go");
        until(&mut rt, "the press's turn", &|s| {
            s.asks.answers[&id].status == crate::ask::Status::Done
                && s.asks.answers[&id].body.contains("Marked")
        });
        let prompts = fake.prompts.lock().unwrap().clone();
        assert_eq!(prompts.len(), 2);
        assert!(prompts[1].contains("\"userAction\""), "{}", prompts[1]);
        let model = &rt
            .state
            .notes
            .open()
            .ui
            .ui
            .surfaces
            .get("packing")
            .unwrap()
            .data_model;
        assert_eq!(model["socks"], true, "the agent's update reached the card");
        assert_eq!(
            fake.servers.lock().unwrap().len(),
            1,
            "one session for both turns"
        );
        drop(rt);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------------------------------------
// What the user does in kept cards
// ---------------------------------------------------------------------------------------------

const FORM: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "form", "components": [
  {"id": "root", "component": "Column", "children": ["done", "note", "room"]},
  {"id": "done", "component": "CheckBox", "label": "Done", "value": false},
  {"id": "note", "component": "TextField", "label": "Note", "value": ""},
  {"id": "room", "component": "TextField", "label": "Room", "value": {"@path": "/room"}}
], "dataModel": {"room": ""}}}"#;

fn click_field(rt: &mut Runtime<State>, key: &str) {
    let r = rt
        .presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
        .0;
    let (x, y) = (r[0] + r[2] - 24.0, r[1] + r[3] - 12.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    polled_frames(rt);
}

/// Lets a run of typing in a kept card end, as if the user stopped for a moment.
fn after_pause(rt: &mut Runtime<State>) {
    rt.update(|s, _| {
        let note = s.notes.open_mut();
        let later = Instant::now() + agent_ui::TYPING_PAUSE;
        note.ui.write_back(&mut note.editor, later, false);
    });
    polled_frames(rt);
}

fn undo_steps(rt: &Runtime<State>) -> usize {
    rt.state.notes.open().editor.doc.history_len().0
}

fn typ(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(c.to_string()),
            mods: rune::Mods::default(),
        });
        polled_frames(rt);
    }
}

#[test]
fn a_kept_card_saves_ticks_and_typing() {
    let (asks, _) = recording();
    let mut rt = app(&format!("Form\n```a2ui\n{FORM}\n```\n"), asks);
    let before = md(&rt);
    assert_eq!(
        before,
        format!("Form\n```a2ui\n{FORM}\n```\n"),
        "loading writes nothing"
    );

    rt.click("ui/form/done");
    polled_frames(&mut rt);
    let ticked = md(&rt);
    assert!(ticked.contains("\"value\": true"), "{ticked}");

    click_field(&mut rt, "ui/form/note");
    typ(&mut rt, "hi");
    click_field(&mut rt, "ui/form/room");
    typ(&mut rt, "14");
    after_pause(&mut rt);
    let saved = md(&rt);
    assert!(saved.contains("\"value\": \"hi\""), "{saved}");
    assert!(
        saved.contains("\"room\": \"14\""),
        "bound typing is kept: {saved}"
    );

    // The note reloads as the user left it.
    let mut again = Notes::from_markdown(&[&saved]);
    let note = again.open_mut();
    note.ui.sync(&note.editor);
    let snap = note.ui.ui.snapshot("form").unwrap();
    let comps = snap["createSurface"]["components"]
        .as_array()
        .unwrap()
        .clone();
    let value = |id: &str| comps.iter().find(|c| c["id"] == id).unwrap()["value"].clone();
    assert_eq!(value("done"), json!(true));
    assert_eq!(value("note"), json!("hi"));
    assert!(
        !note.ui.write_back(&mut note.editor, Instant::now(), true),
        "a reloaded card writes nothing"
    );

    // Undo walks the card back, one change at a time.
    for _ in 0..10 {
        rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
        polled_frames(&mut rt);
    }
    assert_eq!(md(&rt), before);
    assert_eq!(
        rt.state
            .notes
            .open()
            .ui
            .ui
            .surfaces
            .get("form")
            .map(|s| s.data_model.clone()),
        Some(json!({"room": ""}))
    );
}

#[test]
fn a_run_of_typing_in_a_kept_card_is_one_undo_step_written_after_a_pause() {
    let (asks, _) = recording();
    let mut rt = app(&format!("Form\n```a2ui\n{FORM}\n```\n"), asks);
    let before = md(&rt);
    let steps = undo_steps(&rt);
    click_field(&mut rt, "ui/form/note");
    typ(&mut rt, "hello");
    assert_eq!(md(&rt), before, "nothing is written while the user types");
    assert!(
        rt.state.notes.open().ui.due().is_some(),
        "a wake is asked for"
    );

    after_pause(&mut rt);
    let saved = md(&rt);
    assert!(saved.contains("\"value\": \"hello\""), "{saved}");
    assert_eq!(undo_steps(&rt), steps + 1, "the whole word is one step");
    assert!(rt.state.notes.open().ui.due().is_none());

    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(&mut rt);
    assert_eq!(md(&rt), before);
}

#[test]
fn a_tick_writes_at_once_and_ends_the_run_of_typing() {
    let (asks, _) = recording();
    let mut rt = app(&format!("Form\n```a2ui\n{FORM}\n```\n"), asks);
    click_field(&mut rt, "ui/form/note");
    typ(&mut rt, "hi");
    rt.click("ui/form/done");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(saved.contains("\"value\": \"hi\""), "{saved}");
    assert!(saved.contains("\"value\": true"), "{saved}");
}

#[test]
fn leaving_or_quitting_writes_typing_without_waiting() {
    let (asks, _) = recording();
    let mut rt = app(&format!("Form\n```a2ui\n{FORM}\n```\n"), asks);
    click_field(&mut rt, "ui/form/note");
    typ(&mut rt, "bye");
    rt.update(|s, _| s.quit());
    let saved = md(&rt);
    assert!(saved.contains("\"value\": \"bye\""), "{saved}");
}

#[test]
fn a_card_in_the_note_twice_is_drawn_once_and_saves_in_both_places() {
    let (asks, _) = recording();
    let text = format!("Form\n```a2ui\n{FORM}\n```\nAgain\n```a2ui\n{FORM}\n```\n");
    let mut rt = app(&text, asks);
    assert!(has(&rt, "ui/form/done"));
    let copies = rt
        .state
        .notes
        .open()
        .editor
        .doc
        .pills()
        .filter(|(_, id)| ui_body(id).is_some())
        .count();
    assert_eq!(copies, 2);
    rt.click("ui/form/done");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert_eq!(saved.matches("\"value\": true").count(), 2, "{saved}");
    assert!(!saved.contains("\"value\": false"), "{saved}");

    // Both copies still open as the one card.
    let mut again = Notes::from_markdown(&[&saved]);
    let note = again.open_mut();
    note.ui.sync(&note.editor);
    let pills: Vec<String> = note
        .editor
        .doc
        .pills()
        .map(|(_, id)| id.to_owned())
        .collect();
    for p in &pills {
        assert!(matches!(note.ui.kept(p), Some(Ok(_))), "{p}");
    }
}

#[test]
fn ticks_in_list_rows_of_a_kept_card_come_back_after_reloading() {
    const ROWS: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "shop", "components": [
  {"id": "root", "component": "List", "children": {"componentId": "tick", "path": "/items"}},
  {"id": "tick", "component": "CheckBox", "label": {"@path": "name"}, "value": false}
], "dataModel": {"items": [{"name": "Milk"}, {"name": "Eggs"}]}}}"#;
    let (asks, _) = recording();
    let mut rt = app(&format!("Shop\n```a2ui\n{ROWS}\n```\n"), asks);
    rt.click("ui/shop/tick@1");
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert!(saved.contains("\"tick@1\": true"), "{saved}");

    let (asks, _) = recording();
    let again = app(&saved, asks);
    let ui = &again.state.notes.open().ui.ui;
    let snap = ui.snapshot("shop").unwrap();
    assert_eq!(
        snap["createSurface"]["metadata"]["extensions"]["mindmirror"]["values"],
        json!({"tick@1": true})
    );
    assert_eq!(md(&again), saved, "opening it again writes nothing");
}

#[test]
fn a_dragged_column_edge_is_saved_in_the_note_as_one_undo_step() {
    let (asks, _) = recording();
    let card = r#"{"version": "1.0", "createSurface": {"surfaceId": "spend", "components": [
  {"id": "root", "component": "Table",
   "columns": [{"key": "day", "title": "Day"}, {"key": "what", "title": "What"}],
   "rows": [["Dec 21", "Groceries for the week"]]}
], "dataModel": {}}}"#;
    let before = format!("Money\n```a2ui\n{card}\n```\n");
    let mut rt = app(&before, asks);
    polled_frames(&mut rt);
    assert_eq!(md(&rt), before, "an old table opens unchanged");
    let steps = undo_steps(&rt);
    let share = |rt: &Runtime<State>| {
        let w = |c| {
            rt.presented(&format!("ui/spend/root/grid/edges/c{c}"))
                .expect("the column is drawn")
                .0[2]
        };
        w(0) / (w(0) + w(1))
    };
    let was = share(&rt);

    let r = rt
        .presented("ui/spend/root/grid/edges/c0/edge0")
        .expect("the edge is drawn")
        .0;
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_down(x, y);
    for step in 1..=5 {
        rt.pointer_move(x + 20.0 * step as f32, y);
        polled_frames(&mut rt);
        assert_eq!(md(&rt), before, "nothing is written during the drag");
    }
    rt.pointer_up(x + 100.0, y);
    polled_frames(&mut rt);
    let saved = md(&rt);
    assert_eq!(saved.matches("\"width\":").count(), 2, "{saved}");
    assert_eq!(undo_steps(&rt), steps + 1);
    let now = share(&rt);
    assert!(now > was + 0.1, "{was} then {now}");

    // Opened again, as after a restart: the same widths.
    let (asks, _) = recording();
    let mut again = app(&saved, asks);
    polled_frames(&mut again);
    assert!((share(&again) - now).abs() < 0.01);

    rt.update(|s, _| s.notes.open_mut().editor.doc.undo());
    polled_frames(&mut rt);
    assert_eq!(md(&rt), before);
}
