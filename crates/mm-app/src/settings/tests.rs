//! The settings page: opening and closing it, choosing the default agent, editing agents, the
//! permission cards' rules, the file across launches, finding the agent's program, and moving to
//! another notes folder.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::Instant;

use mm_settings::{Agent, CLAUDE_CODE_ID, SettingsFile};
use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, Runtime, TextEdit};

use super::actions::{MENU_ID, app_menu};
use super::icloud;
use super::launch::{
    Located, agent_connector, launch_agent, locate, preset, preset_of, read_login_shell_path,
    resolve, resolve_with,
};
use super::prefs::Prefs;
use super::wording::describe;
use crate::State;
use crate::ask::{Grant, Launch};
use crate::{Disk, on_key, view};
use std::time::Duration;

fn rt(s: State) -> Runtime<State> {
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let mut rt = Runtime::new(s, view, (1000.0, 980.0), env);
    rt.on_key = Some(on_key);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    for _ in 0..30 {
        // As the app's poll does each frame.
        rt.update_if(|s, _| s.poll_settings());
        rt.frame(1.0 / 60.0);
    }
}

fn cmd() -> Mods {
    Mods {
        cmd: true,
        logo: true,
        ..Mods::default()
    }
}

/// Settings with Claude Code and Gemini CLI, agents working in `folder`.
fn with_two(folder: &std::path::Path) -> State {
    let mut s = State::default();
    s.prefs.root = Some(folder.to_owned());
    crate::scenes::settings_open(&mut s);
    s.close_settings();
    s
}

fn chosen(s: &State) -> Result<Launch, String> {
    s.prefs
        .chosen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[test]
fn cmd_comma_opens_settings_and_esc_or_done_close_them() {
    let mut rt = rt(State::default());
    assert!(rt.find("settings").is_none());
    rt.key(KeyEvent {
        key: Key::Command(','),
        mods: cmd(),
    });
    settle(&mut rt);
    assert!(rt.state.prefs.open);
    for key in [
        "settings",
        "agents",
        "add-custom",
        "folder-section",
        "settings-file",
    ] {
        assert!(rt.find(key).is_some(), "{key} is on screen");
    }
    assert!(rt.find("note").is_some(), "the note stays behind");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(!rt.state.prefs.open);
    assert!(rt.find("note").is_some());
    rt.key(KeyEvent {
        key: Key::Command(','),
        mods: cmd(),
    });
    settle(&mut rt);
    rt.click("settings-done");
    settle(&mut rt);
    assert!(!rt.state.prefs.open);
}

/// On a Mac the app menu has Settings… with ⌘, under About, and picking it opens the page from
/// the note (where the note's text has focus). Again, it closes them.
#[test]
fn the_app_menu_has_settings_with_cmd_comma() {
    let [line, item] = app_menu();
    assert!(line.title().is_empty(), "a line above Settings…");
    assert_eq!(item.title(), "Settings…");
    assert_eq!(item.item_id(), MENU_ID);
    assert_eq!(*item.location(), rune::MenuLocation::App);
    let key = item.key_equivalent_shortcut().expect("Settings… has a key");
    let comma: rune::Shortcut = "super+comma".parse().unwrap();
    assert_eq!(key, &comma, "the key is ⌘,");
    assert!(item.is_enabled());

    let pick = item.action().expect("Settings… does something");
    let mut rt = rt(State::default());
    assert!(rt.find("note").is_some());
    rt.update(|s, tx| pick.call(s, tx));
    settle(&mut rt);
    assert!(rt.state.prefs.open);
    assert!(rt.find("settings").is_some());
    assert!(
        rt.find("agents").is_some(),
        "the agents and their Add buttons"
    );
    rt.update(|s, tx| pick.call(s, tx));
    settle(&mut rt);
    assert!(!rt.state.prefs.open);
    assert!(rt.find("note").is_some());
}

#[test]
fn claude_code_is_the_preset_default_and_what_an_ask_starts() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.prefs.root = Some(dir.path().to_owned());
    s.apply_settings();
    let l = chosen(&s).expect("Claude Code can start");
    assert_eq!(l.name, "Claude Code");
    assert_eq!(l.command.program, std::path::Path::new("npx"));
    assert_eq!(l.command.args, mm_acp::AgentCommand::claude_code().args);
    assert_eq!(l.folder, dir.path());
    assert!(
        l.command.env.contains_key("PATH"),
        "the usual tool folders are added"
    );
}

#[test]
fn a_leading_tilde_in_the_start_command_is_the_home_folder() {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let a = Agent::new("mine", "Mine", "~/bin/agent").args(["~/agents/mine.js", "--dir=~/x"]);
    let l = launch_agent(&a, Some(std::path::Path::new("/notes"))).unwrap();
    assert_eq!(l.command.program, home.join("bin/agent"));
    assert_eq!(
        l.command.args,
        [home.join("agents/mine.js").to_str().unwrap(), "--dir=~/x"]
    );
}

#[test]
fn make_default_switches_the_agent_an_ask_starts() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_two(dir.path()));
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    rt.click("agent-gemini-cli");
    settle(&mut rt);
    rt.click("agent-default/make-default");
    settle(&mut rt);
    assert_eq!(
        rt.state.prefs.settings().default_agent.as_deref(),
        Some("gemini-cli")
    );
    let l = chosen(&rt.state).unwrap();
    assert_eq!(l.name, "Gemini CLI");
    assert_eq!(l.command.program, std::path::Path::new("gemini"));
    assert_eq!(l.command.args, ["--experimental-acp"]);
    assert_eq!(
        rt.state.asks.agent, "Gemini CLI",
        "answers name the new agent"
    );
    // The default's page says so instead of offering the button, and so does its row.
    assert!(rt.find("agent-default/make-default").is_none());
    rt.click("settings-back");
    settle(&mut rt);
    assert!(rt.find("agent-gemini-cli/default").is_some());
    assert!(rt.find("agent-claude-code/default").is_none());
}

#[test]
fn typing_in_the_fields_edits_the_selected_agent() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_two(dir.path()));
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    rt.click("agent-gemini-cli");
    settle(&mut rt);
    assert_eq!(rt.state.prefs.selected.as_deref(), Some("gemini-cli"));
    // The start command is one quiet line until it's edited.
    assert!(rt.find("agent-fields").is_none());
    rt.click("edit-start");
    settle(&mut rt);
    assert!(rt.find("agent-fields").is_some());
    assert_eq!(
        rt.state.prefs.fields.command.text,
        "gemini --experimental-acp"
    );
    let vars = |all: &[(&str, &str)]| {
        all.iter()
            .map(|(k, v)| (TextEdit::new(*k), TextEdit::new(*v)))
            .collect::<Vec<_>>()
    };
    rt.update(|s, _| {
        let f = &mut s.prefs.fields;
        f.name = TextEdit::new("Gemini");
        f.command = TextEdit::new("LOG=1 gemini --experimental-acp --model 'gemini pro'");
        f.env = vars(&[("GEMINI_API_KEY", "a b"), ("DEBUG", "1"), ("", "")]);
    });
    settle(&mut rt);
    let gemini = |rt: &Runtime<State>| rt.state.prefs.settings().agent("gemini-cli").cloned();
    let a = gemini(&rt).unwrap();
    assert_eq!(a.name, "Gemini");
    assert_eq!(a.command, "gemini");
    assert_eq!(a.args, ["--experimental-acp", "--model", "gemini pro"]);
    assert_eq!(a.env["DEBUG"], "1");
    assert_eq!(a.env["GEMINI_API_KEY"], "a b");
    assert_eq!(a.env["LOG"], "1", "typed before the program");
    assert_eq!(a.env.len(), 3, "an empty row is nothing");
    // What doesn't read keeps the last start command that did, and says why.
    for (line, env, why) in [
        ("gemini --model 'gemini", vars(&[]), "quote"),
        ("gemini | tee log", vars(&[]), "shell"),
        ("gemini", vars(&[("NOT A NAME", "1")]), "NOT A NAME"),
        ("gemini", vars(&[("", "1")]), "no name"),
    ] {
        rt.update(|s, _| {
            s.prefs.fields.command = TextEdit::new(line);
            s.prefs.fields.env = env;
        });
        settle(&mut rt);
        assert_eq!(gemini(&rt).unwrap().env, a.env, "{line}");
        assert!(rt.find("agent-fields/agent-problem-0").is_some(), "{line}");
        let f = &rt.state.prefs.fields;
        let said = f.command_error.clone().or(f.env_error.clone()).unwrap();
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn agents_can_be_removed_after_asking_and_claude_code_put_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_two(dir.path()));
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    assert!(rt.find("add-claude-code").is_none(), "it's already there");
    rt.click(&format!("agent-{CLAUDE_CODE_ID}"));
    settle(&mut rt);
    rt.click("remove-agent");
    settle(&mut rt);
    rt.click("remove-cancel");
    settle(&mut rt);
    assert!(rt.state.prefs.settings().agent(CLAUDE_CODE_ID).is_some());
    rt.click("remove-agent");
    settle(&mut rt);
    rt.click("remove-confirm");
    settle(&mut rt);
    // Back on the list, with the default moved to the first agent left.
    assert!(rt.state.prefs.settings().agent(CLAUDE_CODE_ID).is_none());
    assert_eq!(
        rt.state.prefs.settings().default_agent.as_deref(),
        Some("gemini-cli")
    );
    assert!(rt.find("add-claude-code").is_some());
    rt.click("add-claude-code");
    settle(&mut rt);
    assert!(rt.state.prefs.settings().agent(CLAUDE_CODE_ID).is_some());
}

/// ⌘[ and the arrow go back from a page to the list, and Esc closes settings from any page, also
/// while a field is typed in. What was typed is kept either way.
#[test]
fn esc_closes_from_any_page_and_keeps_what_was_typed() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_two(dir.path()));
    let esc = |rt: &mut Runtime<State>| {
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        settle(rt);
    };
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    rt.click("agent-gemini-cli");
    settle(&mut rt);
    rt.click("edit-start");
    settle(&mut rt);
    rt.click("agent-name/input");
    settle(&mut rt);
    rt.update(|s, _| s.prefs.fields.name.text = "Gem".into());
    esc(&mut rt);
    assert!(!rt.state.prefs.open);
    let name = &rt.state.prefs.settings().agent("gemini-cli").unwrap().name;
    assert_eq!(name, "Gem");
    // A custom agent half typed in is still there the next time.
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    rt.click("add-custom");
    settle(&mut rt);
    assert!(rt.find("custom-page").is_some());
    rt.update(|s, _| s.prefs.draft.command = TextEdit::new("my-agent"));
    rt.key(KeyEvent {
        key: Key::Command('['),
        mods: cmd(),
    });
    settle(&mut rt);
    assert!(rt.find("agents").is_some());
    rt.click("add-custom");
    settle(&mut rt);
    assert_eq!(rt.state.prefs.draft.command.text, "my-agent");
    esc(&mut rt);
    assert!(!rt.state.prefs.open);
    assert_eq!(
        rt.state.prefs.settings().agents.len(),
        2,
        "nothing was added"
    );
}

#[test]
fn with_no_agent_or_no_command_the_ask_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    for id in [CLAUDE_CODE_ID, "gemini-cli"] {
        s.prefs.file.settings.remove_agent(id);
    }
    s.apply_settings();
    assert!(chosen(&s).unwrap_err().contains("No agent is set up"));
    let id = s.prefs.file.settings.add_agent("Mine");
    s.prefs.file.settings.set_default(&id);
    s.apply_settings();
    let why = chosen(&s).unwrap_err();
    assert!(why.contains("Mine has no start command"), "{why}");
    assert!(why.contains("Settings (⌘,)"), "{why}");
}

#[test]
fn the_page_lists_the_permission_cards_rules_and_forget_takes_one_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("permissions.json");
    let mut s = with_two(dir.path());
    // The permission cards' own store, on disk.
    s.asks.rules = crate::ask::Permissions::load(store.clone());
    let notes = dir.path().join("notes");
    s.asks
        .rules
        .allow_always(CLAUDE_CODE_ID, &Grant::Kind("read".into()))
        .unwrap();
    s.asks
        .rules
        .allow_always(CLAUDE_CODE_ID, &Grant::EditIn(notes.clone()))
        .unwrap();
    let mut rt = rt(s);
    rt.update(|s, _| s.open_agent_settings(CLAUDE_CODE_ID));
    settle(&mut rt);
    assert!(rt.find("permissions/rule-0").is_some());
    assert!(rt.find("permissions/rule-1").is_some());
    assert_eq!(describe(&Grant::Kind("read".into())), "Read files");
    assert!(describe(&Grant::EditIn(notes.clone())).starts_with("Edit files in "));
    rt.click("permissions/rule-0/forget");
    settle(&mut rt);
    let left = rt.state.asks.rules.always_for(CLAUDE_CODE_ID);
    assert_eq!(left, [Grant::EditIn(notes.clone())]);
    // Saved in the store's file, which the cards read on the next launch.
    let again = crate::ask::Permissions::load(store.clone());
    assert_eq!(again.always_for(CLAUDE_CODE_ID), [Grant::EditIn(notes)]);
    assert!(
        !dir.path().join("settings.json").exists() || {
            let t = fs::read_to_string(dir.path().join("settings.json")).unwrap();
            !t.contains("permissions")
        },
        "rules are never kept in settings.json"
    );
    // Another agent's rules aren't listed under this one.
    rt.click("settings-back");
    settle(&mut rt);
    rt.click("agent-gemini-cli");
    settle(&mut rt);
    assert!(rt.find("permissions/none").is_some());
}

#[test]
fn removing_an_agent_forgets_its_rules_so_a_new_one_with_its_id_starts_with_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    s.asks.rules = crate::ask::Permissions::load(dir.path().join("permissions.json"));
    s.asks
        .rules
        .allow_always("gemini-cli", &Grant::Kind("search".into()))
        .unwrap();
    s.open_settings();
    s.prefs.select(Some("gemini-cli".into()));
    s.remove_selected_agent();
    assert!(s.asks.rules.always_for("gemini-cli").is_empty());
    let back = crate::ask::Permissions::load(dir.path().join("permissions.json"));
    assert!(back.always_for("gemini-cli").is_empty());
}

#[test]
fn permission_requests_are_checked_against_the_running_agents_own_rules() {
    use crate::ask::{FromAgent, NullLink};
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    s.asks = crate::ask::Asks::new(Box::new(|_| Box::new(NullLink)));
    s.apply_settings();
    assert_eq!(s.asks.agent_id, CLAUDE_CODE_ID);
    // Idle: the new default's rules apply at once.
    s.set_default_agent("gemini-cli");
    assert_eq!(s.asks.agent_id, "gemini-cli");
    // Mid-answer: the running agent keeps its own rules until its turn ends.
    s.notes = crate::notes::Notes::from_markdown(&["What should I pack?"]);
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    s.asks.ask(ed);
    let id = s.asks.answers.keys().next().cloned().unwrap();
    s.set_default_agent(CLAUDE_CODE_ID);
    assert_eq!(s.asks.agent_id, "gemini-cli");
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: mm_acp::StopReason::EndTurn,
    });
    s.asks.poll();
    assert_eq!(s.asks.agent_id, CLAUDE_CODE_ID);
}

#[test]
fn settings_are_saved_and_read_back_on_the_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (file, problem) = SettingsFile::load(&path, preset());
    assert!(problem.is_none());
    let mut s = State::default();
    s.prefs = Prefs::new(file, None);
    s.prefs.root = Some(dir.path().to_owned());
    s.open_settings();
    s.start_custom_agent();
    s.prefs.draft.command = TextEdit::new("opencode acp");
    s.add_draft();
    s.close_settings();
    s.set_default_agent("opencode");
    s.quit();

    let (again, problem) = SettingsFile::load(&path, preset());
    assert!(problem.is_none());
    let set = &again.settings;
    assert_eq!(set.default_agent().unwrap().command, "opencode");
    assert_eq!(set.default_agent().unwrap().args, ["acp"]);
}

#[test]
fn an_agent_the_user_adds_has_an_emoji() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    let shown = |s: &State, id: &str| s.prefs.roster().face(id).emoji;
    // One added before there were emoji shows the first.
    s.prefs
        .file
        .settings
        .agents
        .push(Agent::new("old", "Old", "old-one"));
    assert_eq!(shown(&s, "old").as_deref(), Some("🤖"));

    // A new one starts with an emoji no other agent has.
    s.open_settings();
    s.start_custom_agent();
    s.prefs.draft.command = TextEdit::new("scout --acp");
    s.add_draft();
    assert_eq!(shown(&s, "scout").as_deref(), Some("🦊"));
    assert_eq!(s.asks.face("scout").emoji.as_deref(), Some("🦊"));

    // Another one picked on its page, then one typed in the box: the last one typed counts.
    let mut rt = rt(s);
    rt.click("agent-emoji/emoji-3");
    settle(&mut rt);
    assert_eq!(shown(&rt.state, "scout").as_deref(), Some("🦉"));
    rt.update(|s, _| s.prefs.fields.other_emoji = TextEdit::new("no 🎈🎲"));
    settle(&mut rt);
    assert_eq!(rt.state.prefs.fields.other_emoji.text, "🎲");
    rt.update(|s, _| s.close_settings());
    assert_eq!(shown(&rt.state, "scout").as_deref(), Some("🎲"));
    assert_eq!(rt.state.asks.face("scout").emoji.as_deref(), Some("🎲"));

    // A word typed there, or written in the file by hand, is not one.
    rt.update(|s, _| {
        s.open_agent_settings("scout");
        s.prefs.fields.other_emoji = TextEdit::new("fox");
    });
    settle(&mut rt);
    assert_eq!(shown(&rt.state, "scout").as_deref(), Some("🎲"));
    rt.update(|s, _| {
        let settings = &mut s.prefs.file.settings;
        settings.agent_mut("scout").unwrap().emoji = Some("fox".into());
    });
    assert_eq!(shown(&rt.state, "scout").as_deref(), Some("🤖"));
}

#[test]
fn an_agent_people_know_has_its_logo_and_can_have_an_emoji() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    let shown = |s: &State, id: &str| {
        let f = s.prefs.roster().face(id);
        (f.logo, f.emoji)
    };
    assert_eq!(shown(&s, "gemini-cli"), (Some("gemini"), None));
    // Added by hand, it's told by its start command, and no emoji is picked for it.
    s.open_settings();
    s.start_custom_agent();
    s.prefs.draft.command = TextEdit::new("npx -y @qwen-code/qwen-code@1 --acp");
    s.prefs.draft.name = TextEdit::new("My coder");
    let mut rt = rt(s);
    assert!(rt.find("agent-emoji/logo").is_some());
    rt.update(|s, _| s.add_draft());
    settle(&mut rt);
    assert_eq!(shown(&rt.state, "my-coder"), (Some("qwen"), None));
    assert_eq!(
        rt.state.prefs.settings().agent("my-coder").unwrap().emoji,
        None
    );

    // An emoji goes over the logo, and pressing the logo brings it back.
    rt.click("agent-emoji/emoji-1");
    settle(&mut rt);
    assert_eq!(shown(&rt.state, "my-coder"), (None, Some("🦊".into())));
    rt.click("agent-emoji/logo");
    settle(&mut rt);
    assert_eq!(shown(&rt.state, "my-coder"), (Some("qwen"), None));
}

#[test]
fn a_ready_made_agent_offers_no_emoji() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    s.open_agent_settings(CLAUDE_CODE_ID);
    s.prefs.editing = true;
    let mut rt = rt(s);
    assert!(rt.find("agent-fields").is_some());
    assert!(rt.find("agent-emoji").is_none());
    rt.update(|s, _| s.open_agent_settings("gemini-cli"));
    settle(&mut rt);
    assert!(rt.find("agent-emoji").is_some());
}

#[test]
fn a_new_notes_folder_saves_the_old_notes_and_opens_the_new_ones() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    fs::write(
        b.path().join("Waiting.md"),
        "Waiting\n\nIn the new folder.\n",
    )
    .unwrap();
    let mut s = State {
        disk: Disk::Closed {
            root: a.path().to_owned(),
            named: true,
        },
        ..State::default()
    };
    s.prefs.root = Some(a.path().to_owned());
    s.prefs.manages_folder = true;
    assert!(s.open_disk());
    let ed = &mut s.notes.open_mut().editor;
    ed.doc.focused = true;
    ed.doc.insert("Typed before the move");
    s.set_notes_folder(Some(b.path().to_owned()));
    assert!(
        fs::read_dir(a.path())
            .unwrap()
            .any(|e| e.unwrap().file_name() == "Typed before the move.md"),
        "what was typed is saved in the old folder"
    );
    assert_eq!(s.prefs.root.as_deref(), Some(b.path()));
    assert!(s.open_disk());
    assert_eq!(s.notes.open().title(), "Waiting");
    assert_eq!(chosen(&s).unwrap().folder, b.path(), "the agent moves too");
    // Back to the default: settings forget the folder.
    s.set_notes_folder(None);
    assert_eq!(s.prefs.settings().notes_folder, None);
}

#[cfg(unix)]
#[test]
fn the_agent_program_is_found_on_the_login_shell_path_or_explained() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("nvm-node/bin");
    fs::create_dir_all(&bin).unwrap();
    let npx = bin.join("npx");
    fs::write(&npx, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&npx, fs::Permissions::from_mode(0o755)).unwrap();
    let empty = dir.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let base = || mm_acp::AgentCommand::new("npx").env("PATH", empty.to_string_lossy());

    // Found on mindmirror's own PATH: no login shell needed.
    let mut called = false;
    let own = mm_acp::AgentCommand::new("npx").env("PATH", bin.to_string_lossy());
    let r = resolve(own, || {
        called = true;
        None
    })
    .unwrap();
    assert_eq!(r.program, npx);
    assert!(!called);

    // The agent sets PATH itself: only that is searched.
    let why = resolve(base(), || Some(OsString::from(&bin))).unwrap_err();
    assert!(why.contains("Couldn't find “npx”"), "{why}");
    assert!(why.contains("Node.js"), "{why}");

    // mindmirror's PATH misses it; the login shell's has it.
    let mut c = mm_acp::AgentCommand::new("npx");
    c.env.clear();
    let saved = std::env::var_os("PATH");
    let r = resolve(c.clone(), || Some(OsString::from(&bin)));
    if saved
        .as_deref()
        .is_some_and(|p| mm_settings::find_program("npx", p).is_some())
    {
        // This machine has its own npx; it wins, as the PATH comes first.
        assert!(r.is_ok());
    } else {
        let r = r.unwrap();
        assert_eq!(r.program, npx);
        assert!(r.env["PATH"].contains(&*bin.to_string_lossy()));
    }

    // A full path that isn't there says to fix the command.
    let gone = mm_acp::AgentCommand::new(dir.path().join("nope"));
    let why = resolve(gone, || None).unwrap_err();
    assert!(why.contains("fix the command in Settings"), "{why}");
}

/// What an ask starts always carries a `PATH` (the usual tool folders are added); the login
/// shell's is still searched after it, and left alone only when the agent's settings set `PATH`.
#[cfg(unix)]
#[test]
fn an_agent_only_the_login_shell_finds_starts() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("mindmirror-test-agent");
    fs::write(&agent, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();
    let login = || Some(OsString::from(dir.path()));
    let mut a = Agent::new("mine", "Mine", "mindmirror-test-agent");
    let l = launch_agent(&a, Some(dir.path())).unwrap();
    assert!(l.command.env.contains_key("PATH") && !l.own_path);
    match locate(l.command, l.own_path, login) {
        Located::Found(c) => assert_eq!(c.program, agent),
        Located::Missing { program } => panic!("{program} wasn't found"),
    }
    a.env.insert("PATH".into(), "/usr/bin".into());
    let l = launch_agent(&a, Some(dir.path())).unwrap();
    assert!(matches!(
        locate(l.command, l.own_path, login),
        Located::Missing { .. }
    ));
}

#[cfg(unix)]
#[test]
fn the_login_shell_path_is_read_and_a_slow_shell_is_given_up_on() {
    let dir = tempfile::tempdir().unwrap();
    // A fake shell that prints noise around what it's asked to print, like a chatty .zshrc.
    let shell = dir.path().join("fakesh");
    fs::write(
        &shell,
        "#!/bin/sh\necho 'hello from rc'\nPATH=/from/login:$PATH; export PATH\nshift\neval \"$1\"\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
    let p = read_login_shell_path(shell.as_os_str(), Duration::from_secs(5)).unwrap();
    assert!(p.starts_with("/from/login:"), "{p}");

    // A startup file that leaves a background process holding the pipe open: the answer
    // still comes back at once.
    let marker = dir.path().join("still-running");
    let daemon = dir.path().join("daemonsh");
    fs::write(
        &daemon,
        format!(
            "#!/bin/sh\n(sleep 30; touch '{}') &\nPATH=/from/rc:$PATH; export PATH\nshift\neval \"$1\"\n",
            marker.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&daemon, fs::Permissions::from_mode(0o755)).unwrap();
    let start = Instant::now();
    let p = read_login_shell_path(daemon.as_os_str(), Duration::from_secs(5)).unwrap();
    assert!(p.starts_with("/from/rc:"), "{p}");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    // A background process that prints nothing and never exits doesn't hang the lookup either.
    let quiet = dir.path().join("quietsh");
    fs::write(&quiet, "#!/bin/sh\nsleep 30 &\nexit 0\n").unwrap();
    fs::set_permissions(&quiet, fs::Permissions::from_mode(0o755)).unwrap();
    let start = Instant::now();
    assert_eq!(
        read_login_shell_path(quiet.as_os_str(), Duration::from_millis(500)),
        None
    );
    assert!(start.elapsed() < Duration::from_secs(3));

    let slow = dir.path().join("slowsh");
    fs::write(&slow, "#!/bin/sh\nsleep 5\n").unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
    let start = Instant::now();
    assert_eq!(
        read_login_shell_path(slow.as_os_str(), Duration::from_millis(200)),
        None
    );
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn an_ask_with_a_missing_agent_fails_with_what_to_do() {
    use crate::ask::{AskError, FromAgent, link};
    let dir = tempfile::tempdir().unwrap();
    let connect = agent_connector(
        mm_acp::AgentCommand::new("mindmirror-no-such-agent")
            .env("PATH", dir.path().to_string_lossy()),
        true,
        dir.path().to_path_buf(),
        None,
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let mut l = link::AcpLink::start(connect, "Agent".into(), link::Outbox::new(tx, None)).unwrap();
    link::AgentLink::send(
        &mut l,
        link::ToAgent::Ask {
            ask: "answer:1".into(),
            thread: 1,
            prompt: vec!["hi".into()],
        },
    );
    let msg = rx.recv_timeout(Duration::from_secs(20)).unwrap();
    match msg {
        FromAgent::Failed {
            error: AskError::Start(why),
            ..
        } => assert!(
            why.contains("Couldn't find “mindmirror-no-such-agent”"),
            "{why}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_new_agent_waits_for_the_running_answer_to_end() {
    use crate::ask::{FromAgent, NullLink};
    let mut s = State::default();
    s.asks = crate::ask::Asks::new(Box::new(|_| Box::new(NullLink)));
    s.notes = crate::notes::Notes::from_markdown(&["What should I pack?"]);
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.focused = true;
    s.asks.ask(ed);
    assert!(s.asks.has_link());
    let id = s.asks.answers.keys().next().cloned().unwrap();
    // Mid-answer: the agent keeps running until the turn ends.
    s.asks.restart_agent("gemini-cli", "Gemini CLI");
    assert!(s.asks.has_link());
    assert_eq!(s.asks.agent, "Gemini CLI");
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: mm_acp::StopReason::EndTurn,
    });
    s.asks.poll();
    assert!(
        !s.asks.has_link(),
        "stopped once idle; the next ask starts the new agent"
    );
    // Idle from the start: stopped at once.
    s.asks.restart_agent(CLAUDE_CODE_ID, "Claude Code");
    assert!(!s.asks.has_link());
}

#[test]
fn mentions_offer_the_agents_in_settings_and_start_the_one_named() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = with_two(dir.path());
    s.apply_settings();
    let ids: Vec<&str> = s.roster.agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, [CLAUDE_CODE_ID, "gemini-cli"]);
    assert_eq!(s.roster.default, CLAUDE_CODE_ID);
    let launches = s
        .prefs
        .launches
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let gemini = launches["gemini-cli"].as_ref().unwrap();
    assert_eq!(gemini.command.program, std::path::Path::new("gemini"));
    assert_eq!(gemini.folder, dir.path());
    drop(launches);
    // A new default moves the roster too.
    s.set_default_agent("gemini-cli");
    assert_eq!(s.roster.default, "gemini-cli");
    assert_eq!(s.asks.default_agent, "gemini-cli");
}

#[test]
fn the_ready_made_agents_can_each_be_added_once_and_asked_with_at() {
    use mm_settings::presets::{AGY_ID, CODEX_ID, GROK_BUILD_ID};
    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_two(dir.path()));
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    for id in [CODEX_ID, AGY_ID, GROK_BUILD_ID] {
        let key = format!("add-{id}");
        assert!(rt.find(&key).is_some(), "{key}");
        rt.click(&key);
        settle(&mut rt);
        assert_eq!(rt.state.prefs.selected.as_deref(), Some(id));
        rt.click("settings-back");
        settle(&mut rt);
        assert!(rt.find(&key).is_none(), "{key} is gone once added");
    }
    let settings = rt.state.prefs.settings();
    let agy = settings.agent(AGY_ID).unwrap();
    assert_eq!(
        (agy.name.as_str(), agy.command_line()),
        ("Agy", "agy acp".into())
    );
    assert_eq!(
        settings.agent(CODEX_ID).unwrap().command_line(),
        format!("npx -y {}", mm_settings::presets::CODEX_ACP_PACKAGE)
    );
    assert_eq!(
        settings.agent(CLAUDE_CODE_ID).map(|a| a.id.as_str()),
        settings.default_agent.as_deref(),
        "adding one doesn't change the default"
    );
    // The @ picker lists them, under their names.
    let names: Vec<&str> = rt
        .state
        .roster
        .agents
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Claude Code", "Gemini CLI", "Codex", "Agy", "Grok Build"]
    );
    let launches = rt
        .state
        .prefs
        .launches
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let grok = launches[GROK_BUILD_ID].as_ref().unwrap();
    assert!(
        grok.sign_in
            .as_deref()
            .unwrap()
            .contains("@xai-official/grok")
    );
    let agy = launches[AGY_ID].as_ref().unwrap();
    assert!(
        agy.install
            .as_deref()
            .unwrap()
            .contains("antigravity.google")
    );
    // Gemini CLI isn't ready-made: no hints of anyone else's.
    let gemini = launches["gemini-cli"].as_ref().unwrap();
    assert_eq!((&gemini.install, &gemini.sign_in), (&None, &None));
}

#[test]
fn a_ready_made_agent_pointed_elsewhere_keeps_none_of_its_hints() {
    let p = mm_settings::preset(mm_settings::presets::AGY_ID).unwrap();
    let mut a = p.agent();
    assert_eq!(preset_of(&a), Some(p));
    a.command = "/opt/agy-nightly/agy".into();
    assert_eq!(preset_of(&a), None);
}

#[test]
fn claude_code_is_the_same_command_everywhere() {
    assert_eq!(
        preset(),
        mm_settings::preset(CLAUDE_CODE_ID).unwrap().agent()
    );
    assert_eq!(
        mm_acp::CLAUDE_AGENT_ACP_PACKAGE,
        mm_settings::presets::CLAUDE_AGENT_ACP_PACKAGE
    );
}

#[cfg(unix)]
#[test]
fn a_missing_ready_made_agent_says_where_to_get_it() {
    let dir = tempfile::tempdir().unwrap();
    let agy = mm_acp::AgentCommand::new("agy").env("PATH", dir.path().to_string_lossy());
    let p = mm_settings::preset(mm_settings::presets::AGY_ID).unwrap();
    let why = resolve_with(agy.clone(), true, || None, Some(p.install)).unwrap_err();
    assert!(why.contains("Couldn't find “agy”"), "{why}");
    assert!(why.contains("antigravity.google"), "{why}");
    assert!(!why.contains("Node.js"), "{why}");
    let npx = mm_acp::AgentCommand::new("npx").env("PATH", dir.path().to_string_lossy());
    let why = resolve_with(npx, true, || None, None).unwrap_err();
    assert!(why.contains("The agent needs Node.js"), "{why}");
    assert!(!why.contains("Claude Code"), "{why}");
}

/// A window on the notes folder `notes`, on a Mac whose home is `home`, with iCloud Drive on.
fn with_icloud(home: &std::path::Path, notes: &std::path::Path) -> State {
    let drive = mm_icloud::drive_folder(home);
    fs::create_dir_all(&drive).unwrap();
    let mut s = State {
        disk: Disk::Closed {
            root: notes.to_owned(),
            named: true,
        },
        ..State::default()
    };
    s.prefs.root = Some(notes.to_owned());
    s.prefs.manages_folder = true;
    s.prefs.home = Some(home.to_owned());
    s.prefs.icloud = mm_icloud::Status::Ready(drive);
    assert!(s.open_disk());
    s
}

fn titles(s: &State) -> Vec<String> {
    let mut t: Vec<String> = s.notes.iter().map(|n| n.title()).collect();
    t.sort();
    t
}

#[test]
fn sync_with_icloud_copies_the_notes_to_icloud_drive_and_keeps_them_there() {
    let home = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    fs::write(local.path().join("Groceries.md"), "Groceries\n\nmilk\n").unwrap();
    let mut s = with_icloud(home.path(), local.path());
    s.new_note();
    s.notes
        .open_mut()
        .editor
        .doc
        .insert("Typed before the sync");
    // Added on disk after the folder opened: it comes too.
    fs::write(local.path().join("Dropped.md"), "Dropped\n").unwrap();

    s.sync_with_icloud();
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    for name in ["Dropped.md", "Groceries.md", "Typed before the sync.md"] {
        assert!(target.join(name).is_file(), "{name} is in iCloud Drive");
        assert!(
            local.path().join(name).is_file(),
            "{name} is still in the old folder"
        );
    }
    assert_eq!(s.prefs.root.as_deref(), Some(target.as_path()));
    assert_eq!(
        s.prefs.settings().notes_folder.as_deref(),
        Some(target.as_path())
    );
    assert!(s.notes_in_icloud());
    assert!(s.open_disk());
    assert_eq!(
        titles(&s),
        ["Dropped", "Groceries", "Typed before the sync"]
    );
    assert_eq!(
        chosen(&s).unwrap().folder,
        target,
        "the agent works there too"
    );
    let note = s.prefs.icloud_note.clone().unwrap();
    assert!(
        note.starts_with("Your notes are in iCloud Drive now: 3 notes copied"),
        "{note}"
    );
    assert!(note.contains("Recently Deleted"), "{note}");

    // Another Mac adds a note: Sync Now picks it up.
    fs::write(target.join("From the laptop.md"), "From the laptop\n").unwrap();
    s.sync_now();
    assert_eq!(
        titles(&s),
        [
            "Dropped",
            "From the laptop",
            "Groceries",
            "Typed before the sync"
        ]
    );
    assert_eq!(
        s.prefs.icloud_note.as_deref(),
        Some("1 new note from your other Macs.")
    );
    s.sync_now();
    assert_eq!(s.prefs.icloud_note.as_deref(), Some("Up to date."));
    // Pressing Sync with iCloud again only syncs.
    s.sync_with_icloud();
    assert_eq!(s.prefs.root.as_deref(), Some(target.as_path()));
}

#[test]
fn a_second_mac_joins_the_notes_already_in_icloud_drive() {
    let home = tempfile::tempdir().unwrap();
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("Shared.md"), "Shared\n\nsame\n").unwrap();
    fs::write(target.join("Trip.md"), "Trip\n\nthe first Mac's\n").unwrap();
    let local = tempfile::tempdir().unwrap();
    fs::write(local.path().join("Shared.md"), "Shared\n\nsame\n").unwrap();
    fs::write(local.path().join("Trip.md"), "Trip\n\nthis Mac's\n").unwrap();
    let mut s = with_icloud(home.path(), local.path());

    s.sync_with_icloud();
    assert_eq!(
        fs::read_to_string(target.join("Trip.md")).unwrap(),
        "Trip\n\nthe first Mac's\n",
        "nothing in iCloud Drive is overwritten"
    );
    assert_eq!(
        fs::read_to_string(target.join("Trip 2.md")).unwrap(),
        "Trip\n\nthis Mac's\n"
    );
    assert!(
        !target.join("Shared 2.md").exists(),
        "the same note isn't doubled"
    );
    assert!(s.open_disk());
    assert_eq!(titles(&s), ["Shared", "Trip", "Trip"]);
    let note = s.prefs.icloud_note.clone().unwrap();
    assert!(note.contains("1 copied, 1 already there"), "{note}");
    assert!(note.contains("1 renamed"), "{note}");
}

#[test]
fn when_the_notes_cant_be_copied_the_folder_stays() {
    let home = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    fs::write(local.path().join("Kept.md"), "Kept\n").unwrap();
    let mut s = with_icloud(home.path(), local.path());
    // Something that isn't a folder is where the notes would go.
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    fs::write(&target, "in the way").unwrap();
    s.sync_with_icloud();
    assert_eq!(s.prefs.root.as_deref(), Some(local.path()));
    assert_eq!(s.prefs.settings().notes_folder, None);
    let note = s.prefs.icloud_note.clone().unwrap();
    assert!(
        note.starts_with("Couldn't copy the notes to iCloud Drive"),
        "{note}"
    );
    assert!(local.path().join("Kept.md").is_file());
}

#[test]
fn a_mac_that_isnt_signed_in_is_sent_to_system_settings() {
    let mut s = State::default();
    s.prefs.icloud = mm_icloud::Status::SignedOut;
    crate::scenes::settings_open(&mut s);
    let rt = rt(s);
    assert!(rt.find("icloud-section").is_some());
    assert!(rt.find("icloud-open-settings").is_some());
    assert!(rt.find("icloud-check").is_some());
    assert!(rt.find("icloud-sync").is_none(), "nothing to sync with yet");
    let mut s = State::default();
    s.prefs.icloud = mm_icloud::Status::DriveOff;
    crate::scenes::settings_open(&mut s);
    assert!(rt_find(s, "icloud-open-settings"));
}

#[test]
fn the_icloud_section_offers_sync_and_shows_only_on_a_mac() {
    let home = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.icloud = mm_icloud::Status::Ready(mm_icloud::drive_folder(home.path()));
    crate::scenes::settings_open(&mut s);
    assert!(rt_find(s, "icloud-sync"));
    let mut s = State::default();
    crate::scenes::settings_open(&mut s);
    assert!(!rt_find(s, "icloud-section"), "off a Mac there's no iCloud");
    // In iCloud Drive already: Sync Now.
    let mut s = State::default();
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.icloud = mm_icloud::Status::Ready(mm_icloud::drive_folder(home.path()));
    s.prefs.root = Some(mm_icloud::notes_folder(&mm_icloud::drive_folder(
        home.path(),
    )));
    crate::scenes::settings_open(&mut s);
    assert!(rt_find(s, "icloud-sync-now"));
}

fn rt_find(s: State, key: &str) -> bool {
    rt(s).find(key).is_some()
}

#[test]
fn notes_from_other_macs_are_picked_up_every_little_while() {
    let home = tempfile::tempdir().unwrap();
    let drive = mm_icloud::drive_folder(home.path());
    let target = mm_icloud::notes_folder(&drive);
    fs::create_dir_all(&target).unwrap();
    let s = with_icloud(home.path(), &target);
    let mut rt = Runtime::new(
        s,
        view,
        (1000.0, 980.0),
        Env {
            system_dark: false,
            scale: 2.0,
        },
    );
    let now = Instant::now();
    assert!(
        !rt.update_if(|s, tx| s.pick_up_from_icloud(now, tx)),
        "nothing new"
    );
    fs::write(target.join("Arrived.md"), "Arrived\n").unwrap();
    assert!(
        !rt.update_if(|s, tx| s.pick_up_from_icloud(now, tx)),
        "not again so soon"
    );
    let later = now + icloud::PICK_UP_EVERY;
    assert!(rt.update_if(|s, tx| s.pick_up_from_icloud(later, tx)));
    // The empty note the window always has, and the one that arrived.
    rt.update(|s, _| assert_eq!(titles(s), ["Arrived", "New Note"]));
}

#[test]
fn notes_kept_only_in_the_window_go_to_icloud_drive_too() {
    let home = tempfile::tempdir().unwrap();
    let drive = mm_icloud::drive_folder(home.path());
    fs::create_dir_all(&drive).unwrap();
    // No notes folder could be opened: the notes are only in the window.
    let mut s = State::default();
    s.prefs.manages_folder = true;
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.icloud = mm_icloud::Status::Ready(drive.clone());
    s.notes.open_mut().editor.doc.focused = true;
    s.notes.open_mut().editor.doc.insert("Only in the window");
    s.sync_with_icloud();
    let target = mm_icloud::notes_folder(&drive);
    assert_eq!(
        fs::read_to_string(target.join("Only in the window.md")).unwrap(),
        "Only in the window\n"
    );
    assert_eq!(s.prefs.root.as_deref(), Some(target.as_path()));
    assert!(s.open_disk());
    assert_eq!(titles(&s), ["Only in the window"]);
}

#[test]
fn notes_deleted_or_changed_on_another_mac_follow() {
    let home = tempfile::tempdir().unwrap();
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("Goes.md"), "Goes\n").unwrap();
    fs::write(target.join("Changes.md"), "Changes\n\nbefore\n").unwrap();
    let mut s = with_icloud(home.path(), &target);
    assert_eq!(titles(&s), ["Changes", "Goes"]);
    fs::remove_file(target.join("Goes.md")).unwrap();
    fs::write(target.join("Changes.md"), "Changes\n\nafter\n").unwrap();
    s.sync_now();
    assert_eq!(titles(&s), ["Changes"]);
    let changed = s.notes.iter().find(|n| n.title() == "Changes").unwrap();
    assert!(
        changed.markdown().contains("after"),
        "{}",
        changed.markdown()
    );
    // Nothing was written back: the other Mac's text stays.
    assert_eq!(
        fs::read_to_string(target.join("Changes.md")).unwrap(),
        "Changes\n\nafter\n"
    );
}

#[test]
fn a_notes_folder_in_icloud_drive_that_isnt_here_is_never_made_empty() {
    let home = tempfile::tempdir().unwrap();
    // Signed out: iCloud Drive's folder and the notes folder in it are gone.
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    let mut s = State {
        disk: Disk::Closed {
            root: target.clone(),
            named: true,
        },
        ..State::default()
    };
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.root = Some(target.clone());
    assert!(s.open_disk());
    assert!(matches!(s.disk, Disk::Off));
    assert!(!target.exists(), "no empty folder in its place");
    assert!(
        s.status
            .as_ref()
            .unwrap()
            .text
            .contains("isn't on this Mac"),
        "it says why"
    );
}

#[test]
fn notes_typed_while_no_folder_is_open_survive_settings_closing() {
    let home = tempfile::tempdir().unwrap();
    // Signed out: the notes folder in iCloud Drive isn't on this Mac.
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    let mut s = State {
        disk: Disk::Closed {
            root: target.clone(),
            named: true,
        },
        ..State::default()
    };
    s.prefs.manages_folder = true;
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.root = Some(target.clone());
    s.prefs.file.settings.notes_folder = Some(target.clone());
    assert!(s.open_disk());
    assert!(matches!(s.disk, Disk::Off));
    s.notes.open_mut().editor.doc.focused = true;
    s.notes.open_mut().editor.doc.insert("Typed with no folder");
    // Settings open and close while iCloud still isn't there.
    s.open_settings();
    s.close_settings();
    assert_eq!(
        titles(&s),
        ["Typed with no folder"],
        "nothing typed is lost"
    );
    assert!(!target.exists(), "and no empty iCloud folder is made");
    assert_eq!(
        s.prefs.settings().notes_folder.as_deref(),
        Some(target.as_path()),
        "the folder in settings is kept for the next launch"
    );
    // Another folder can take them.
    let other = tempfile::tempdir().unwrap();
    s.set_notes_folder(Some(other.path().to_owned()));
    assert!(other.path().join("Typed with no folder.md").is_file());
    assert!(s.open_disk());
    assert_eq!(titles(&s), ["Typed with no folder"]);
}

#[test]
fn a_second_press_doesnt_write_window_notes_twice() {
    let home = tempfile::tempdir().unwrap();
    let drive = mm_icloud::drive_folder(home.path());
    let target = mm_icloud::notes_folder(&drive);
    fs::create_dir_all(&target).unwrap();
    // A press cut short already wrote this note.
    fs::write(target.join("Twice.md"), "Twice\n").unwrap();
    let mut s = State::default();
    s.prefs.manages_folder = true;
    s.prefs.home = Some(home.path().to_owned());
    s.prefs.icloud = mm_icloud::Status::Ready(drive);
    s.notes.open_mut().editor.doc.focused = true;
    s.notes.open_mut().editor.doc.insert("Twice");
    s.sync_with_icloud();
    assert!(!target.join("Twice 2.md").exists());
    assert!(s.open_disk());
    assert_eq!(titles(&s), ["Twice"]);
}

#[test]
fn a_note_another_mac_pinned_is_pinned_here_too() {
    let home = tempfile::tempdir().unwrap();
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    fs::create_dir_all(&target).unwrap();
    let mut s = with_icloud(home.path(), &target);
    // The other Mac's mindmirror makes a note and pins it.
    let mut there = mm_store::Store::open(&target).unwrap();
    let id = there.create("Pinned there", "Pinned there\n").unwrap().id;
    there.set_pinned(&id, true).unwrap();
    s.sync_now();
    let note = s
        .notes
        .iter()
        .find(|n| n.title() == "Pinned there")
        .unwrap();
    assert!(note.pinned);
}

#[test]
fn pins_another_mac_changes_on_notes_both_have_follow() {
    let home = tempfile::tempdir().unwrap();
    let target = mm_icloud::notes_folder(&mm_icloud::drive_folder(home.path()));
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("Shared.md"), "Shared\n").unwrap();
    let mut s = with_icloud(home.path(), &target);
    let mut there = mm_store::Store::open(&target).unwrap();
    let id = there.list().unwrap()[0].id.clone();
    there.set_pinned(&id, true).unwrap();
    s.sync_now();
    let pinned = |s: &State| {
        s.notes
            .iter()
            .find(|n| n.title() == "Shared")
            .unwrap()
            .pinned
    };
    assert!(pinned(&s));
    there.refresh().unwrap();
    there.set_pinned(&id, false).unwrap();
    s.sync_now();
    assert!(!pinned(&s));
}

#[test]
fn each_notes_folder_has_its_own_registry_copy_beside_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let (file, _) = SettingsFile::load(&dir.path().join("settings.json"), preset());
    let prefs = Prefs::new(file, None);
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let cache = prefs.registry_cache(&a).unwrap();
    assert!(cache.starts_with(dir.path().join("folders")));
    assert_eq!(
        prefs.registry_cache(&a),
        Some(cache.clone()),
        "the same every time"
    );
    assert_ne!(prefs.registry_cache(&b), Some(cache));
}

// ---- The panel over the note ----

fn press_at(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn open(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Command(','),
        mods: cmd(),
    });
    settle(rt);
    assert!(rt.state.prefs.open);
}

/// The note stays where it was behind the panel, and a press beside the panel closes it without
/// reaching the note.
#[test]
fn a_press_beside_the_panel_closes_it() {
    let mut rt = rt(State::default());
    settle(&mut rt);
    let note = rt.presented("note").unwrap().0;
    let caret = |rt: &Runtime<State>| {
        let doc = &rt.state.notes.open().editor.doc;
        (doc.anchor, doc.focus)
    };
    let before = caret(&rt);
    for (x, y) in [(6.0, 300.0), (6.0, 6.0)] {
        open(&mut rt);
        assert_eq!(rt.presented("note").unwrap().0, note, "it doesn't move");
        let panel = rt.presented("settings").unwrap().0;
        // Inside, it stays open.
        press_at(&mut rt, panel[0] + 20.0, panel[1] + panel[3] - 12.0);
        assert!(rt.state.prefs.open);
        press_at(&mut rt, x, y);
        assert!(!rt.state.prefs.open, "a press at {x}, {y}");
        assert_eq!(caret(&rt), before);
    }
}

/// Every page of settings has the panel's one size, in the middle; a small window is filled.
#[test]
fn the_panel_keeps_its_size() {
    use super::view::{Room, panel_rect};
    let room = |w, h| Room {
        w,
        h,
        leading: 0.0,
        trailing: 0.0,
        contrast: false,
    };
    assert_eq!(panel_rect(room(1200.0, 900.0)), [260.0, 90.0, 680.0, 720.0]);
    let [x, y, w, h] = panel_rect(room(1000.0, 600.0));
    assert_eq!([x, w], [160.0, 680.0]);
    assert!(y >= 28.0 && y + h <= 600.0 - 28.0);
    assert_eq!(panel_rect(room(520.0, 360.0)), [0.0, 0.0, 520.0, 360.0]);

    let dir = tempfile::tempdir().unwrap();
    let mut rt = rt(with_two(dir.path()));
    open(&mut rt);
    let first = rt.presented("settings").unwrap().0;
    for page in ["agent-gemini-cli", "add-custom"] {
        rt.click(page);
        settle(&mut rt);
        assert_eq!(rt.presented("settings").unwrap().0, first, "{page}");
        rt.click("settings-back");
        settle(&mut rt);
    }
}

/// The keyboard stays in the panel while it's open, and goes back to the same place in the note.
#[test]
fn focus_comes_back_to_the_note() {
    let mut s = State::default();
    s.notes = crate::notes::Notes::from_markdown(&["Trip\n\nBuy tickets\n"]);
    let mut rt = rt(s);
    let note = rt.presented("note").unwrap().0;
    press_at(&mut rt, note[0] + 60.0, note[1] + 60.0);
    let doc = &rt.state.notes.open().editor.doc;
    let at = (doc.anchor, doc.focus);
    assert!(rt.state.notes.open().editor.doc.focused);
    let text = rt.state.notes.open().editor.to_markdown();
    for how in ["esc", "done", "comma", "beside"] {
        open(&mut rt);
        rt.key(KeyEvent {
            key: Key::Text("x".into()),
            mods: Mods::default(),
        });
        settle(&mut rt);
        match how {
            "esc" => {
                rt.key(KeyEvent {
                    key: Key::Escape,
                    mods: Mods::default(),
                });
            }
            "done" => {
                rt.click("settings-done");
            }
            "comma" => {
                rt.key(KeyEvent {
                    key: Key::Command(','),
                    mods: cmd(),
                });
            }
            _ => press_at(&mut rt, 6.0, 300.0),
        }
        settle(&mut rt);
        assert!(!rt.state.prefs.open, "{how}");
        let doc = &rt.state.notes.open().editor;
        assert_eq!(doc.to_markdown(), text, "{how}: typing didn't reach it");
        assert!(doc.doc.focused, "{how}: the note has the keyboard again");
        assert_eq!((doc.doc.anchor, doc.doc.focus), at, "{how}");
    }
}
