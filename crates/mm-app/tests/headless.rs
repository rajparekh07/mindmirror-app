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
    let status = Command::new(env!("CARGO_BIN_EXE_mm-app"))
        .args(["--scene", scene, "--settle", "--tree"])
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
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{scene} renders");
    assert!(out.is_file(), "{scene} wrote its tree");
    let started = fs::read_to_string(bin.join("started")).unwrap_or_default();
    let left = fs::read_dir(&home)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    (started, left)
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
