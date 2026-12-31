//! Checking agents against real processes: mm-fake-agent, and programs that aren't agents.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mm_settings::Agent;
use rune::TextEdit;
use serde_json::{Value, json};

use super::agents::Health;
use super::check::{Check, Found, SignIn, Step};
use super::launch::launch_agent;
use crate::State;
use crate::ask::link::Pick;

/// mm-fake-agent, built by `cargo build --workspace` beside the test binary.
fn fake() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let file = test
        .ancestors()
        .nth(2)
        .unwrap()
        .join(format!("mm-fake-agent{}", std::env::consts::EXE_SUFFIX));
    assert!(file.exists(), "build it first: cargo build --workspace");
    file
}

/// The fake agent doing what `script` says, in `dir`.
fn scripted(dir: &Path, script: Value) -> Agent {
    let file = dir.join("script.json");
    std::fs::write(&file, script.to_string()).unwrap();
    let mut a = Agent::new("fake", "Fake", fake().to_string_lossy());
    a.env.insert(
        "MM_FAKE_AGENT_SCRIPT".into(),
        file.to_string_lossy().into_owned(),
    );
    a.env.insert(
        "MM_FAKE_AGENT_LOG".into(),
        dir.join("agent.log").to_string_lossy().into_owned(),
    );
    a
}

fn wait(check: &mut Check, ok: impl Fn(&Found) -> bool) -> Found {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok(&check.found) {
        assert!(Instant::now() < deadline, "stayed at {:?}", check.found);
        std::thread::sleep(Duration::from_millis(5));
        check.poll();
    }
    check.found.clone()
}

fn checked(a: &Agent, dir: &Path) -> Found {
    let mut c = Check::start(launch_agent(a, Some(dir)).unwrap(), None, None);
    wait(&mut c, |f| !f.under_way())
}

fn methods(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|l| l["in"]["method"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn an_agent_that_opens_a_session_is_ready_and_is_asked_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let a = scripted(
        dir.path(),
        json!({"name": "My \u{202e}Agent",
               "models": [{"id": "quick", "name": "Quick", "efforts": ["low", "high"]}]}),
    );
    match checked(&a, dir.path()) {
        Found::Ready {
            name,
            options,
            answered,
        } => {
            assert_eq!(name.as_deref(), Some("My Agent"), "made plain text");
            assert_eq!(answered, None);
            assert_eq!(crate::agent_picker::offered(&options).models.len(), 1);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        methods(&dir.path().join("agent.log")),
        ["initialize", "session/new", "session/close"],
        "no prompt is sent"
    );
}

#[cfg(unix)]
#[test]
fn what_isnt_an_agent_says_why_in_plain_words() {
    let dir = tempfile::tempdir().unwrap();
    let sh = |script: &str| Agent::new("x", "X", "/bin/sh").args(["-c", script]);
    let said = |found: Found| match found {
        Found::Failed { step, what, log } => {
            assert_eq!(step, Step::Start, "{what}");
            (what, log)
        }
        other => panic!("{other:?}"),
    };
    let (what, log) = said(checked(
        &sh("echo one >&2; echo 'bad: option' >&2; exit 3"),
        dir.path(),
    ));
    assert_eq!(what, "It closed with code 3.");
    assert_eq!(log.as_deref(), Some("one\nbad: option"));
    let (what, log) = said(checked(&sh("exit 3"), dir.path()));
    assert_eq!(what, "It closed with code 3 and said nothing.");
    assert_eq!(log, None);
    // Prints something and ends well, as `ls` or `agent --help` do.
    let (what, _) = said(checked(&sh("echo hello"), dir.path()));
    assert!(what.contains("It may not speak ACP"), "{what}");
    // Only repeats what it's sent, as `cat` does.
    let (what, _) = said(checked(&Agent::new("x", "X", "cat"), dir.path()));
    assert!(what.contains("ACP"), "{what}");
    let gone = Agent::new("x", "X", "mindmirror-no-such-agent");
    assert_eq!(
        checked(&gone, dir.path()),
        Found::Missing {
            program: "mindmirror-no-such-agent".into()
        }
    );
}

#[test]
fn an_agent_that_wont_open_a_session_says_what_it_said() {
    let dir = tempfile::tempdir().unwrap();
    let a = scripted(dir.path(), json!({"refuse_session": "no licence"}));
    match checked(&a, dir.path()) {
        Found::Failed { step, what, log } => {
            assert_eq!(step, Step::Session);
            assert!(what.starts_with("It started"), "{what}");
            assert!(log.unwrap().contains("no licence"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn signing_in_from_a_check_checks_again() {
    let dir = tempfile::tempdir().unwrap();
    let ways = json!([{"id": "browser", "name": "Log in with a browser"}]);
    let a = scripted(dir.path(), json!({"sign_in": ways}));
    let launch = || launch_agent(&a, Some(dir.path())).unwrap();
    let mut c = Check::start(launch(), None, None);
    let found = wait(&mut c, |f| !f.under_way());
    let Found::SignIn(SignIn { methods, .. }) = found else {
        panic!("{found:?}");
    };
    assert_eq!(methods[0].name, "Log in with a browser");
    assert!(!c.sign_in("another"), "not a way it offered");
    assert!(c.sign_in("browser"));
    assert!(c.running());
    wait(&mut c, |f| matches!(f, Found::Ready { .. }));
    assert!(c.signed_in);

    // The agent that offered it has stopped since: a new check signs in by itself.
    let mut c = Check::start(launch(), Some("browser".into()), None);
    assert!(c.running());
    wait(&mut c, |f| matches!(f, Found::Ready { .. }));

    // It doesn't work: the ways stay, with why.
    let a = scripted(
        dir.path(),
        json!({"sign_in": [{"id": "browser", "name": "Log in"}], "sign_in_fails": "closed the page"}),
    );
    let mut c = Check::start(launch_agent(&a, Some(dir.path())).unwrap(), None, None);
    wait(&mut c, |f| matches!(f, Found::SignIn(_)));
    assert!(c.sign_in("browser"));
    let found = wait(
        &mut c,
        |f| matches!(f, Found::SignIn(s) if s.problem.is_some()),
    );
    let Found::SignIn(s) = found else {
        panic!("{found:?}");
    };
    assert!(s.problem.unwrap().contains("closed the page"));
    assert!(!s.running && s.methods.len() == 1, "it can be tried again");
}

/// Letting go of a check ends the agent it started, even one still starting.
#[cfg(unix)]
#[test]
fn dropping_a_check_stops_its_agent() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let script = format!("echo $$ > '{}'; exec sleep 600", pid.display());
    let a = Agent::new("x", "X", "/bin/sh").args(["-c", &script]);
    let c = Check::start(launch_agent(&a, Some(dir.path())).unwrap(), None, None);
    let deadline = Instant::now() + Duration::from_secs(30);
    let started = loop {
        match std::fs::read_to_string(&pid) {
            Ok(p) if p.ends_with('\n') => break p.trim().to_owned(),
            _ => assert!(Instant::now() < deadline, "never started"),
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", &started])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(alive());
    drop(c);
    while alive() {
        assert!(Instant::now() < deadline, "still running");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A program that writes its process id to `pid`, then stays until it's stopped.
#[cfg(unix)]
fn stays(pid: &Path) -> Agent {
    let script = format!("echo $$ > '{}'; exec sleep 600", pid.display());
    Agent::new("mine", "Mine", "/bin/sh").args(["-c", &script])
}

/// Only a press starts a program: opening settings, a row, an answer's Agent Settings and Add
/// Without Testing don't, also in the app itself, where a ready-made agent is checked once added.
#[cfg(unix)]
#[test]
fn nothing_starts_an_agent_unasked() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.prefs.check_added = true;
    let a = stays(&pid);
    s.prefs.file.settings.agents.push(a.clone());
    s.prefs.file.settings.set_default("mine");
    s.open_settings();
    s.show_agent("mine");
    s.settings_back();
    s.close_settings();
    s.open_agent_settings("mine");
    s.settings_back();
    s.start_custom_agent();
    s.prefs.draft.command = TextEdit::new(a.command_line());
    s.add_draft();
    s.poll_settings();
    assert!(s.prefs.selected.is_some(), "its page shows");
    assert!(s.prefs.checks.is_empty() && s.prefs.draft_check.is_none());
    std::thread::sleep(Duration::from_millis(200));
    assert!(!pid.exists(), "it was started");
    // Adding a ready-made one checks it, as the list says. With no notes folder that fails
    // before anything starts.
    s.prefs.root = None;
    s.settings_back();
    s.add_ready_made(mm_settings::presets::AGY_ID);
    assert!(s.prefs.checks.contains_key(mm_settings::presets::AGY_ID));
}

/// An agent that wants a sign-in is kept only while its page shows, also when the page was left
/// before the check got that far. Coming back and signing in starts it again.
#[test]
fn a_check_nobody_watches_doesnt_keep_its_agent() {
    let dir = tempfile::tempdir().unwrap();
    let a = scripted(
        dir.path(),
        json!({"sign_in": [{"id": "browser", "name": "Log in"}]}),
    );
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.prefs.file.settings.agents.push(a.clone());
    let wants = |s: &State| matches!(s.prefs.health(&a), Health::Found(Found::SignIn(_)));
    s.open_settings();
    s.show_agent("fake");
    s.test_selected();
    until(&mut s, "it asks for a sign-in", wants);
    assert!(s.prefs.checks["fake"].check.live(), "the page shows it");
    s.settings_back();
    assert!(!s.prefs.checks["fake"].check.live());

    s.show_agent("fake");
    s.test_selected();
    s.settings_back();
    until(&mut s, "the list still hears about it", wants);
    assert!(!s.prefs.checks["fake"].check.live());

    s.show_agent("fake");
    s.sign_in_agent("fake", "browser");
    until(&mut s, "signing in starts it again", |s| {
        matches!(s.prefs.health(&a), Health::Found(Found::Ready { .. }))
    });
    // The same for one being added.
    s.settings_back();
    s.start_custom_agent();
    s.prefs.draft = super::fields::Fields::of(&a);
    s.test_draft();
    s.settings_back();
    until(&mut s, "the check of the draft ends", |s| {
        matches!(s.prefs.draft_found(), Some(Found::SignIn(_)))
    });
    assert!(!s.prefs.draft_check.as_ref().unwrap().check.live());
    s.start_custom_agent();
    s.sign_in_draft("browser");
    until(&mut s, "signing in starts that one again", |s| {
        matches!(s.prefs.draft_found(), Some(Found::Ready { .. }))
    });
}

/// Closing settings, or changing the start command, stops the agent a check is starting.
#[cfg(unix)]
#[test]
fn closing_settings_stops_a_check_under_way() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.prefs.file.settings.agents.push(stays(&pid));
    let running = |pid: &str| {
        let mut kill = std::process::Command::new("kill");
        kill.args(["-0", pid]).stderr(std::process::Stdio::null());
        kill.status().unwrap().success()
    };
    for change in [false, true] {
        let _ = std::fs::remove_file(&pid);
        s.open_agent_settings("mine");
        s.test_selected();
        let started = || std::fs::read_to_string(&pid).unwrap_or_default();
        until(&mut s, "it starts", |_| started().ends_with('\n'));
        let id = started().trim().to_owned();
        assert!(running(&id));
        if change {
            s.prefs.fields.command = TextEdit::new("another-agent");
            s.poll_settings();
        } else {
            s.close_settings();
        }
        assert!(s.prefs.checks.is_empty());
        until(&mut s, "it stops", |_| !running(&id));
    }
}

/// Runs the page's frames until `ok`.
fn until(s: &mut State, what: &str, ok: impl Fn(&State) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok(s) {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
        s.poll_settings();
        s.keep_offered();
    }
}

#[test]
fn a_custom_agent_is_checked_named_and_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.asks.rules = crate::ask::Permissions::in_memory();
    let a = scripted(
        dir.path(),
        json!({"name": "claude code",
               "models": [{"id": "quick", "name": "Quick", "efforts": []}]}),
    );
    s.open_settings();
    s.start_custom_agent();
    // Nothing typed: nothing to check or add.
    s.test_draft();
    s.add_draft();
    assert!(s.prefs.draft_check.is_none());
    assert_eq!(s.prefs.settings().agents.len(), 1);

    s.prefs.draft.command = TextEdit::new(a.command_line());
    s.prefs.draft.env = a
        .env
        .iter()
        .map(|(k, v)| (TextEdit::new(k.clone()), TextEdit::new(v.clone())))
        .collect();
    s.test_draft();
    until(&mut s, "the check passes", |s| {
        matches!(s.prefs.draft_found(), Some(Found::Ready { .. }))
    });
    assert_eq!(
        s.prefs.draft.name.text, "claude code 2",
        "the name it gave, told apart from the one there is"
    );
    // Another start command: the result is no longer about it.
    let line = s.prefs.draft.command.text.clone();
    s.prefs.draft.command = TextEdit::new(format!("{line} --more"));
    assert_eq!(s.prefs.draft_found(), None);
    s.prefs.draft.command = TextEdit::new(line);
    s.add_draft();
    assert!(!s.prefs.adding);
    let id = s.prefs.selected.clone().unwrap();
    assert_eq!(id, "claude-code-2");
    let added = s.prefs.settings().agent(&id).unwrap().clone();
    assert_eq!((&added.command, &added.env), (&a.command, &a.env));
    assert!(matches!(
        s.prefs.health(&added),
        Health::Found(Found::Ready { .. })
    ));
    until(&mut s, "its models are kept in settings", |s| {
        s.prefs
            .settings()
            .agent("claude-code-2")
            .unwrap()
            .offered
            .models
            .len()
            == 1
    });
    // It can be asked with @, and the default is still what it was.
    assert!(s.roster.agents.iter().any(|a| a.id == id));
    assert_eq!(s.roster.default, mm_settings::CLAUDE_CODE_ID);
    // The next one starts from nothing.
    assert!(s.prefs.draft.command.text.is_empty());
}

#[test]
fn a_custom_agent_can_be_added_without_a_check_and_named_after_its_program() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.open_settings();
    s.start_custom_agent();
    s.prefs.draft.command = TextEdit::new("~/bin/my-agent.sh --acp");
    s.add_draft();
    let a = s.prefs.settings().agent("my-agent").unwrap().clone();
    assert_eq!(a.name, "my-agent");
    assert_eq!(s.prefs.health(&a), Health::Unknown { before: false });
}

/// What an ask found out shows in settings, until the start command changes or a check says more.
#[test]
fn asks_tell_settings_how_the_agent_is() {
    use crate::ask::{AskError, FromAgent, NullLink, SignInOption};
    let mut s = State::default();
    s.asks = crate::ask::Asks::new(Box::new(|_| Box::new(NullLink)));
    s.notes = crate::notes::Notes::from_markdown(&["What should I pack?"]);
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    s.asks.ask(ed);
    let ask = s.asks.answers.keys().next().cloned().unwrap();
    let health = |s: &State| s.prefs.health(s.prefs.settings().default_agent().unwrap());
    assert_eq!(health(&s), Health::Unknown { before: false });
    s.asks.receive(FromAgent::Session {
        ask: ask.clone(),
        session: "s1".into(),
        resumed: false,
    });
    s.poll_settings();
    assert!(matches!(health(&s), Health::Found(Found::Ready { .. })));
    let methods = vec![SignInOption {
        id: "browser".into(),
        name: "Log in".into(),
    }];
    s.asks.receive(FromAgent::Failed {
        ask,
        error: AskError::SignIn(crate::ask::SignIn {
            methods: methods.clone(),
            ..Default::default()
        }),
    });
    s.poll_settings();
    match health(&s) {
        Health::Found(Found::SignIn(si)) => assert_eq!(si.methods, methods),
        other => panic!("{other:?}"),
    }
    let id = s.prefs.settings().default_agent().unwrap().id.clone();
    s.prefs.file.settings.agent_mut(&id).unwrap().command = "other".into();
    assert_eq!(health(&s), Health::Unknown { before: false });
}

/// The fake agent answering whatever it's asked with `steps`.
fn answering(dir: &Path, steps: Value) -> Agent {
    scripted(dir, json!({"default": steps}))
}

fn test(a: &Agent, dir: &Path) -> Check {
    let launch = launch_agent(a, Some(dir)).unwrap();
    Check::test(launch, Pick::default(), None, None)
}

fn tested(a: &Agent, dir: &Path) -> Found {
    wait(&mut test(a, dir), |f| !f.under_way())
}

fn messages(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

/// A test is a real question and answer, in an empty folder that goes away, with none of
/// mindmirror's tools. What it asks permission for is refused, and any word will do.
#[test]
fn a_test_asks_one_question_and_gives_the_agent_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Diary.md"), "Private.").unwrap();
    let steps = json!([
        {"permission": {"title": "Look around", "kind": "read", "paths": ["/"], "command": "ls"}},
        {"say": "Certainly! "},
        {"say": "All good."},
    ]);
    let a = answering(dir.path(), steps);
    let mut c = test(&a, dir.path());
    assert!(c.test);
    match wait(&mut c, |f| !f.under_way()) {
        Found::Ready { answered, .. } => assert!(answered.unwrap() < Duration::from_secs(30)),
        other => panic!("{other:?}"),
    }
    let log = dir.path().join("agent.log");
    assert_eq!(
        methods(&log),
        [
            "initialize",
            "session/new",
            "session/prompt",
            "session/close"
        ]
    );
    let sent = messages(&log);
    let of = |method: &str| {
        let found = sent.iter().find(|m| m["in"]["method"] == method);
        found.unwrap()["in"]["params"].clone()
    };
    let opened = of("session/new");
    let cwd = PathBuf::from(opened["cwd"].as_str().unwrap());
    assert!(!cwd.starts_with(dir.path()), "not the notes folder");
    assert_eq!(opened["mcpServers"], json!([]), "no tools");
    let prompt = of("session/prompt")["prompt"].clone();
    assert_eq!(prompt.as_array().unwrap().len(), 1);
    let question = prompt[0]["text"].as_str().unwrap();
    assert!(question.contains("connection test from mindmirror"));
    let answer = sent.iter().find(|m| !m["permission"].is_null()).unwrap();
    assert!(!answer["outcome"].to_string().contains("allow"), "{answer}");
    // The folder goes with the check's thread, a moment after what it found.
    let deadline = Instant::now() + Duration::from_secs(30);
    while cwd.exists() {
        assert!(
            Instant::now() < deadline,
            "{} is still there",
            cwd.display()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Each thing that can go wrong once it's asked says which, with what the agent said.
#[test]
fn a_test_says_which_part_went_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let said = |steps: Value| match tested(&answering(dir.path(), steps), dir.path()) {
        Found::Failed { step, what, log } => (step, what, log.unwrap_or_default()),
        other => panic!("{other:?}"),
    };
    let (step, what, log) = said(json!([{"fail": "the model is on fire"}]));
    assert_eq!(step, Step::Answer);
    assert!(what.contains("an error instead of an answer"), "{what}");
    assert!(log.contains("the model is on fire"), "{log}");
    // Out of usage: as an error, and as an ordinary answer, which some agents give.
    for steps in [
        json!([{"fail": "You've hit your limit \u{b7} resets 3pm"}]),
        json!([{"say": "You've hit your usage limit. Try again later."}]),
    ] {
        let (step, _, log) = said(steps);
        assert_eq!(step, Step::Usage);
        assert!(log.contains("hit your"), "{log}");
    }
    // It ends its turn and says nothing, or refuses.
    for steps in [json!([]), json!([{"say": "No."}, {"stop": "refusal"}])] {
        let (step, what, _) = said(steps);
        assert_eq!(step, Step::Answer);
        assert!(what.contains("without giving an answer"), "{what}");
    }
    let (step, what, _) = said(json!([{"say": "O"}, {"exit": 3}]));
    assert_eq!(step, Step::Answer);
    assert!(what.contains("stopped before it answered"), "{what}");
    // It can't be found, or doesn't start: as before.
    let gone = Agent::new("x", "X", "mindmirror-no-such-agent");
    let found = tested(&gone, dir.path());
    assert!(matches!(found, Found::Missing { .. }), "{found:?}");
}

#[test]
fn a_test_has_a_time_limit() {
    let dir = tempfile::tempdir().unwrap();
    let a = answering(dir.path(), json!([{"say": "Hm"}, {"sleep_ms": 20000}]));
    let launch = launch_agent(&a, Some(dir.path())).unwrap();
    let mut c = Check::test_within(launch, Duration::from_millis(500));
    match wait(&mut c, |f| !f.under_way()) {
        Found::Failed { step, log, .. } => {
            assert_eq!(step, Step::Time);
            assert_eq!(log.as_deref(), Some("Hm"));
        }
        other => panic!("{other:?}"),
    }
}

/// An agent that only finds out it's signed out when it's asked: its ways to sign in show with
/// what it said, and the test goes on once one of them worked.
#[test]
fn signing_in_from_a_test_goes_on_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let a = scripted(
        dir.path(),
        json!({"sign_in": [{"id": "browser", "name": "Log in"}], "sign_in_late": true,
               "default": [{"fail_sign_in": "run login first"}, {"say": "OK"}]}),
    );
    let mut c = test(&a, dir.path());
    let Found::SignIn(si) = wait(&mut c, |f| !f.under_way()) else {
        panic!("it wants a sign-in");
    };
    assert_eq!(si.methods.len(), 1);
    assert!(si.said.unwrap().contains("run login first"));
    assert!(c.sign_in("browser"));
    let found = wait(&mut c, |f| matches!(f, Found::Ready { .. }));
    assert!(
        matches!(
            found,
            Found::Ready {
                answered: Some(_),
                ..
            }
        ),
        "{found:?}"
    );
}

#[test]
fn an_agents_own_words_tell_usage_and_sign_in_apart() {
    use super::answer::{out_of_usage, wants_sign_in};
    for said in [
        "You've hit your limit \u{b7} resets 3pm",
        "Claude AI usage limit reached|1767200000",
        "429 Too Many Requests",
        "RESOURCE_EXHAUSTED: Quota exceeded",
        "Your credit balance is too low",
    ] {
        assert!(out_of_usage(said) && !wants_sign_in(said), "{said}");
    }
    for said in [
        "Please run /login",
        "Not logged in",
        "HTTP 401 Unauthorized",
        "Invalid API key",
    ] {
        assert!(wants_sign_in(said) && !out_of_usage(said), "{said}");
    }
    for said in ["OK", "ok.", "Yes, I can hear you.", ""] {
        assert!(!out_of_usage(said) && !wants_sign_in(said), "{said}");
    }
}

/// A test runs with the model picked for the agent, in a mode that asks, as an ask does.
#[test]
fn a_test_uses_the_picked_model_and_a_mode_that_asks() {
    let dir = tempfile::tempdir().unwrap();
    let models = json!([{"id": "quick", "name": "Quick", "efforts": []},
                        {"id": "deep", "name": "Deep", "efforts": ["low", "max"]}]);
    let run = |modes: Value| {
        let script = json!({"models": models, "modes": modes, "default": [{"config": true}]});
        let a = scripted(dir.path(), script);
        let launch = launch_agent(&a, Some(dir.path())).unwrap();
        let pick = Pick {
            model: Some("deep".into()),
            effort: Some("max".into()),
            ..Pick::default()
        };
        wait(&mut Check::test(launch, pick, None, None), |f| {
            !f.under_way()
        })
    };
    let Found::Ready { options, .. } = run(json!(["bypassPermissions", "default"])) else {
        panic!("it answers");
    };
    let now = |kind| {
        let option = mm_acp::option_of(&options, kind);
        option.unwrap().current.clone()
    };
    assert_eq!(now(mm_acp::OptionKind::Model), "deep");
    assert_eq!(now(mm_acp::OptionKind::Effort), "max");
    assert_eq!(now(mm_acp::OptionKind::Mode), "default");
    // One that only knows how to go ahead without asking isn't asked anything.
    let log = dir.path().join("agent.log");
    std::fs::remove_file(&log).unwrap();
    match run(json!(["bypassPermissions"])) {
        Found::Failed { step, what, .. } => {
            assert_eq!(step, Step::Session);
            assert!(what.contains("doesn't ask before it acts"), "{what}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!methods(&log).iter().any(|m| m == "session/prompt"));
}

/// The button on an agent's page: its hint says what a test costs, it turns into Stop while one
/// runs, and Return in the start command goes to it without pressing it. What the agent said is
/// one more press away.
#[test]
fn the_page_tests_an_agent_and_shows_what_came_of_it() {
    use crate::test_support::{app_window, settle};
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.asks.rules = crate::ask::Permissions::in_memory();
    let steps = json!([{"wait_for_file": "go"}, {"say": "OK"}]);
    s.prefs
        .file
        .settings
        .agents
        .push(answering(dir.path(), steps));
    s.open_agent_settings("fake");
    let mut rt = app_window(s, (1000.0, 860.0), 1.0);
    settle(&mut rt, 5);
    let hint = |rt: &rune::Runtime<State>| {
        let found = rt.elements().into_iter();
        let test = found.filter(|e| e.path.ends_with("/test-agent")).last();
        test.and_then(|e| e.help).unwrap_or_default()
    };
    assert!(hint(&rt).contains("uses a little of your plan"));
    let until = |rt: &mut rune::Runtime<State>, words: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            rt.update(|s, _| {
                s.poll_settings();
            });
            settle(rt, 2);
            let said = |e: rune::ElementInfo| e.text.is_some_and(|t| t.contains(words));
            if rt.elements().into_iter().any(said) {
                return;
            }
            assert!(Instant::now() < deadline, "never says {words}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    rt.click("test-agent");
    until(&mut rt, "Waiting for its answer");
    assert!(rt.find("stop-test").is_some() && rt.find("test-agent").is_none());
    std::fs::write(dir.path().join("go"), "").unwrap();
    until(&mut rt, "Answered in ");
    assert!(rt.find("test-agent").is_some());

    // Now it fails: the step in words, and its message on a press.
    answering(dir.path(), json!([{"fail": "the model is on fire"}]));
    rt.click("test-agent");
    until(&mut rt, "Didn't answer");
    assert!(rt.find("agent-output").is_none());
    rt.click("agent-said");
    until(&mut rt, "the model is on fire");
}

/// A known agent's name is enough to add it: Test, Add and Return fill in how it starts. One
/// that was added with only its program says what's missing, and a press puts it right.
#[test]
fn a_known_agents_start_command_is_filled_in() {
    let mut s = State::default();
    s.asks.rules = crate::ask::Permissions::in_memory();
    s.open_settings();
    s.start_custom_agent();
    s.prefs.draft.command = TextEdit::new("cursor");
    s.add_draft();
    let id = s.prefs.selected.clone().unwrap();
    let of = |s: &State| s.prefs.settings().agent(&id).unwrap().clone();
    assert_eq!(of(&s).command_line(), "cursor-agent acp");
    assert_eq!(of(&s).name, "Cursor");
    assert_eq!(s.prefs.health(&of(&s)), Health::Unknown { before: false });

    // As someone's settings may have it already.
    s.prefs.fields.command = TextEdit::new("/opt/bin/cursor-agent");
    s.poll_settings();
    assert!(matches!(s.prefs.health(&of(&s)), Health::Incomplete(_)));
    s.complete_selected();
    assert_eq!(of(&s).command_line(), "/opt/bin/cursor-agent acp");
    assert_eq!(s.prefs.fields.command.text, "/opt/bin/cursor-agent acp");
    assert_eq!(s.prefs.health(&of(&s)), Health::Unknown { before: false });
    // Pressed again, or for any other agent, it changes nothing.
    s.complete_selected();
    assert_eq!(of(&s).command_line(), "/opt/bin/cursor-agent acp");
}
