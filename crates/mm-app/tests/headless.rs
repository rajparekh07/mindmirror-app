//! Headless renders leave the machine they run on alone: no agent starts, and nothing is written
//! to the home folder. Whoever runs `scripts/snapshot.sh` has their own agents signed in.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// A program called `name` in `dir` that leaves a file called `started` there when it runs.
fn tripwire(dir: &Path, name: &str) {
    let path = dir.join(name);
    let started = dir.join("started");
    fs::write(
        &path,
        format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", started.display()),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Renders `scene` with every ready-made agent's program replaced by a tripwire. Returns what
/// started, and what turned up in the home folder.
fn render(scene: &str) -> (String, Vec<String>) {
    let run = run(&["--scene", scene], false);
    (run.started, run.home)
}

/// What a headless run left behind.
struct Run {
    /// The agents that started.
    started: String,
    /// What's in the home folder.
    home: Vec<String>,
    /// The user's settings file is as it was.
    settings_kept: bool,
    /// What's in the notes folder `$MINDMIRROR_NOTES` names.
    notes: Vec<String>,
}

fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Runs the app headless with `args` as [`render`] does. With `own`, the shell it runs in names
/// the user's own settings, whose agent is a tripwire too, and their notes folder.
fn run(args: &[&str], own: bool) -> Run {
    let tmp = tempfile::tempdir().unwrap();
    let (bin, home, out) = (
        tmp.path().join("bin"),
        tmp.path().join("home"),
        tmp.path().join("tree.json"),
    );
    fs::create_dir(&bin).unwrap();
    fs::create_dir(&home).unwrap();
    for preset in mm_settings::PRESETS {
        tripwire(&bin, preset.command);
    }
    tripwire(&bin, "my-agent");
    let (settings, notes) = (tmp.path().join("settings.json"), tmp.path().join("notes"));
    let mine = format!(
        r#"{{"version": 1, "default_agent": "mine",
             "agents": [{{"id": "mine", "name": "Mine", "command": "{}"}}]}}"#,
        bin.join("my-agent").display()
    );
    fs::write(&settings, &mine).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mm-app"));
    command
        .args(args)
        .args(["--settle", "--tree"])
        .arg(&out)
        // Only the tripwires and the system's own folders: /bin/sh runs them.
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", &home)
        .env("TMPDIR", tmp.path())
        .env("RUNE_CPU_FIRST", "only")
        .env_remove("SHELL")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("MINDMIRROR_NOTES")
        .env_remove(mm_settings::SETTINGS_ENV)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if own {
        command
            .env(mm_settings::SETTINGS_ENV, &settings)
            .env("MINDMIRROR_NOTES", &notes);
    }
    assert!(command.status().unwrap().success(), "{args:?} renders");
    assert!(out.is_file(), "{args:?} wrote its tree");
    Run {
        started: fs::read_to_string(bin.join("started")).unwrap_or_default(),
        home: names(&home),
        settings_kept: fs::read_to_string(&settings).unwrap() == mine,
        notes: names(&notes),
    }
}

#[test]
fn a_headless_render_starts_no_agent_and_leaves_the_home_folder_alone() {
    // An empty note, a note with an answer, and the settings that list the agents.
    for scene in ["light", "ask-done", "settings"] {
        let (started, left) = render(scene);
        assert_eq!(started, "", "{scene} started an agent");
        assert_eq!(
            left,
            Vec::<String>::new(),
            "{scene} wrote to the home folder"
        );
    }
}

#[test]
fn a_scene_leaves_the_settings_and_notes_a_shell_names_alone() {
    for scene in ["light", "settings"] {
        let run = run(&["--scene", scene], true);
        assert_eq!(run.started, "", "{scene} started the user's own agent");
        assert!(run.settings_kept, "{scene} wrote to the user's settings");
        assert_eq!(run.notes, Vec::<String>::new(), "{scene} wrote a note");
    }
}
