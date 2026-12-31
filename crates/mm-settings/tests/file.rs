//! Reading and writing the settings file.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use mm_settings::{Agent, CLAUDE_CODE_ID, Problem, Settings, SettingsFile, path_from};

fn preset() -> Agent {
    Agent::new(CLAUDE_CODE_ID, "Claude Code", "npx")
        .args(["-y", "@agentclientprotocol/claude-agent-acp@0.119.2"])
}

fn asides(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().contains(".json."))
        .collect();
    v.sort();
    v
}

#[test]
fn a_missing_file_gives_claude_code_and_is_written_on_the_first_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/mindmirror/settings.json");
    let (mut f, problem) = SettingsFile::load(&path, preset());
    assert_eq!(problem, None);
    assert!(!path.exists(), "loading never writes");
    assert!(f.is_first_run());
    assert_eq!(f.settings.default_agent().unwrap().id, CLAUDE_CODE_ID);
    assert_eq!(f.save(), Ok(None));
    assert!(!f.is_first_run());
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("\"default_agent\": \"claude-code\""),
        "{text}"
    );
    assert!(text.ends_with('\n'));
    // Nothing changed: no second write.
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(f.save(), Ok(None));
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
}

#[test]
fn changes_survive_a_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    let id = f.settings.add_agent("Gemini CLI");
    {
        let a = f.settings.agent_mut(&id).unwrap();
        a.command = "gemini".into();
        a.args = vec!["--experimental-acp".into()];
        a.env.insert("GEMINI_MODEL".into(), "pro".into());
    }
    f.settings.set_default(&id);
    f.settings.notes_folder = Some(dir.path().join("My Notes"));
    assert!(f.changed());
    f.save().unwrap();
    assert!(!f.changed());

    let (g, problem) = SettingsFile::load(&path, preset());
    assert_eq!(problem, None);
    assert_eq!(g.settings, f.settings);
    assert_eq!(g.settings.default_agent().unwrap().command, "gemini");
    assert!(!g.changed());
}

#[test]
fn an_unreadable_file_is_kept_aside_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, "{ this is not json").unwrap();
    let (mut f, problem) = SettingsFile::load(&path, preset());
    assert!(matches!(problem, Some(Problem::Unreadable { .. })));
    assert!(!f.is_first_run(), "there was a file");
    assert_eq!(f.settings.default_agent().unwrap().id, CLAUDE_CODE_ID);
    // Saving with nothing changed leaves the broken file alone.
    assert_eq!(f.save(), Ok(None));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ this is not json");
    // A change saves, after moving the old file aside.
    f.settings.add_agent("Other");
    let note = f.save().unwrap();
    assert!(matches!(
        note,
        Some(Problem::SetAside {
            changed_outside: false,
            ..
        })
    ));
    let kept = asides(dir.path());
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), "{ this is not json");
    assert!(Settings::from_json(&fs::read_to_string(&path).unwrap()).is_ok());
}

#[test]
fn a_file_from_a_newer_version_is_used_but_never_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let text = r#"{"version": 2, "agents": [{"id": "a", "name": "A", "command": "a"}], "new": 1}"#;
    fs::write(&path, text).unwrap();
    let (mut f, problem) = SettingsFile::load(&path, preset());
    assert!(matches!(problem, Some(Problem::Newer { version: 2, .. })));
    assert_eq!(f.settings.default_agent().unwrap().id, "a");
    assert!(!f.writable());
    f.settings.add_agent("B");
    assert!(matches!(f.save(), Err(Problem::Newer { .. })));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);

    // Even a newer file this version can't parse is left alone.
    fs::write(&path, r#"{"version": 9, "agents": "a new shape"}"#).unwrap();
    let (mut f, problem) = SettingsFile::load(&path, preset());
    assert!(matches!(problem, Some(Problem::Newer { version: 9, .. })));
    f.settings.add_agent("B");
    assert!(f.save().is_err());
}

#[test]
fn a_file_changed_outside_mindmirror_is_kept_before_saving() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    f.save().unwrap();
    let by_hand = fs::read_to_string(&path)
        .unwrap()
        .replace("Claude Code", "Claude (mine)");
    fs::write(&path, &by_hand).unwrap();
    f.settings.add_agent("Other");
    let note = f.save().unwrap();
    assert!(matches!(
        note,
        Some(Problem::SetAside {
            changed_outside: true,
            ..
        })
    ));
    let kept = asides(dir.path());
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), by_hand);
}

/// What an agent that follows the setup guide's prompt does to the file.
fn add_codex(path: &std::path::Path) -> Settings {
    let mut s = Settings::from_json(&fs::read_to_string(path).unwrap()).unwrap();
    s.agents.push(mm_settings::preset("codex").unwrap().agent());
    s.default_agent = Some("codex".into());
    fs::write(path, s.to_json()).unwrap();
    s
}

#[test]
fn a_change_made_outside_is_picked_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    assert!(!f.pick_up(), "there's no file yet");
    f.save().unwrap();
    assert!(!f.pick_up(), "nothing changed");

    let wrote = add_codex(&path);
    assert!(f.pick_up());
    assert_eq!(f.settings, wrote);
    assert!(!f.pick_up(), "once");

    // The next change here goes on top of it, and nothing is set aside.
    f.settings.add_agent("Other");
    assert_eq!(f.save(), Ok(None));
    assert!(asides(dir.path()).is_empty());
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("codex-acp") && text.contains("Other"));
}

#[test]
fn a_file_that_cant_be_used_is_not_picked_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    f.save().unwrap();
    let before = f.settings.clone();
    let good = fs::read_to_string(&path).unwrap();
    for bad in [
        "",
        &good[..good.len() / 2],
        "[]",
        r#"{"version": 99, "agents": []}"#,
    ] {
        fs::write(&path, bad).unwrap();
        assert!(!f.pick_up(), "{bad}");
        assert_eq!(f.settings, before, "{bad}");
    }
    fs::remove_file(&path).unwrap();
    assert!(!f.pick_up());
    assert_eq!(f.settings, before);
}

#[test]
fn a_change_here_that_isnt_saved_yet_is_not_lost_to_one_outside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    f.save().unwrap();
    add_codex(&path);
    f.settings.add_agent("Other");
    assert!(!f.pick_up());
    assert!(f.settings.agents.iter().any(|a| a.name == "Other"));
}

#[test]
fn a_file_written_during_the_first_launch_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    fs::write(&path, Settings::first_run(preset()).to_json()).unwrap();
    add_codex(&path);
    let theirs = fs::read_to_string(&path).unwrap();
    // As on quit, with nothing changed here.
    assert_eq!(f.save(), Ok(None));
    assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
    assert!(f.pick_up());
    assert_eq!(f.settings.default_agent.as_deref(), Some("codex"));
}

#[test]
fn an_older_preset_pin_moves_up_and_saves_with_the_next_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let old = Settings::first_run(
        Agent::new(CLAUDE_CODE_ID, "Claude Code", "npx")
            .args(["-y", "@agentclientprotocol/claude-agent-acp@0.90.0"]),
    );
    fs::write(&path, old.to_json()).unwrap();
    let (mut f, _) = SettingsFile::load(&path, preset());
    assert_eq!(f.settings.agents[0].args, preset().args);
    assert!(f.changed());
    f.save().unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("@0.119.2"));
}

#[test]
fn a_save_that_fails_says_where() {
    let dir = tempfile::tempdir().unwrap();
    // The parent "folder" is a file, so nothing can be written under it.
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, "").unwrap();
    let path = blocker.join("settings.json");
    let (mut f, _) = SettingsFile::load(&path, preset());
    f.settings.add_agent("Other");
    match f.save() {
        Err(p @ Problem::Save { .. }) => assert!(p.to_string().contains("settings.json")),
        other => panic!("expected a save error, got {other:?}"),
    }
}

#[test]
fn in_memory_settings_never_touch_disk() {
    let mut f = SettingsFile::in_memory(Settings::first_run(preset()));
    f.settings.add_agent("X");
    assert_eq!(f.save(), Ok(None));
    assert!(f.path().is_none());
    assert!(!f.changed());
}

#[test]
fn the_file_lives_where_each_platform_keeps_settings() {
    let h = || Some(OsString::from("/home/me"));
    assert_eq!(
        path_from(Some("/tmp/s.json".into()), h(), None, true),
        Some(PathBuf::from("/tmp/s.json"))
    );
    assert_eq!(
        path_from(None, h(), None, true),
        Some(PathBuf::from(
            "/home/me/Library/Application Support/mindmirror/settings.json"
        ))
    );
    assert_eq!(
        path_from(None, h(), Some("/xdg".into()), false),
        Some(PathBuf::from("/xdg/mindmirror/settings.json"))
    );
    assert_eq!(
        path_from(None, h(), Some("relative".into()), false),
        Some(PathBuf::from("/home/me/.config/mindmirror/settings.json"))
    );
    assert_eq!(path_from(Some("".into()), None, None, false), None);
}

/// Agents' variables may hold keys, so nobody else on the computer reads the file, also one that
/// an older version left open to others.
#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_saved_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    let (mut file, _) = SettingsFile::load(&path, preset());
    file.save().unwrap();
    assert_eq!(mode(), 0o600);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    file.settings.add_agent("Mine");
    file.save().unwrap();
    assert_eq!(mode(), 0o600);
}

#[test]
fn looking_for_updates_is_on_until_the_file_says_otherwise() {
    let read = |json: &str| Settings::from_json(json).unwrap().look_for_updates;
    assert!(read("{}"));
    assert!(read(r#"{"look_for_updates": true}"#));
    assert!(!read(r#"{"look_for_updates": false}"#));
    // Whoever wrote something else there most likely meant no.
    assert!(!read(r#"{"look_for_updates": "no"}"#));
    assert!(!read(r#"{"look_for_updates": null}"#));
    // Only a no is written.
    let mut s = Settings::from_json("{}").unwrap();
    assert!(
        !serde_json::to_string(&s)
            .unwrap()
            .contains("look_for_updates")
    );
    s.look_for_updates = false;
    let kept = serde_json::to_string(&s).unwrap();
    assert!(kept.contains(r#""look_for_updates":false"#), "{kept}");
}
