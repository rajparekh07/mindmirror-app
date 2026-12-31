//! Checking agents against real processes: mm-fake-agent, and programs that aren't agents.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mm_settings::Agent;
use rune::TextEdit;
use serde_json::{Value, json};

use super::agents::Health;
use super::check::{Check, Found, SignIn};
use super::launch::launch_agent;
use crate::State;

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
    wait(&mut c, |f| *f != Found::Checking)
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
        Found::Ready { name, options } => {
            assert_eq!(name.as_deref(), Some("My Agent"), "made plain text");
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
        Found::Failed { what, log } => (what, log),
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
        Found::Failed { what, log } => {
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
    let found = wait(&mut c, |f| *f != Found::Checking);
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
/// Without Checking don't, also in the app itself, where a ready-made agent is checked once added.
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
    s.check_selected();
    until(&mut s, "it asks for a sign-in", wants);
    assert!(s.prefs.checks["fake"].check.live(), "the page shows it");
    s.settings_back();
    assert!(!s.prefs.checks["fake"].check.live());

    s.show_agent("fake");
    s.check_selected();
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
    s.check_draft();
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
        s.check_selected();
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
    s.check_draft();
    s.add_draft();
    assert!(s.prefs.draft_check.is_none());
    assert_eq!(s.prefs.settings().agents.len(), 1);

    s.prefs.draft.command = TextEdit::new(a.command_line());
    s.prefs.draft.env = a
        .env
        .iter()
        .map(|(k, v)| (TextEdit::new(k.clone()), TextEdit::new(v.clone())))
        .collect();
    s.check_draft();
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
