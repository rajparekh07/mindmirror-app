//! The Always rules: what is offered, what a rule covers, the guard on mindmirror's own files
//! and version control's, and reading and saving the rules file.

use super::*;

fn kind(k: &str) -> Grant {
    Grant::Kind(k.into())
}

#[test]
fn the_settings_folder_is_the_platforms_and_can_be_moved() {
    let h = Some("/home/me".into());
    assert_eq!(
        settings_folder_from(None, None, h.clone(), true),
        Some(PathBuf::from(
            "/home/me/Library/Application Support/mindmirror"
        ))
    );
    assert_eq!(
        settings_folder_from(None, None, h.clone(), false),
        Some(PathBuf::from("/home/me/.config/mindmirror"))
    );
    assert_eq!(
        settings_folder_from(None, Some("/x/cfg".into()), h.clone(), false),
        Some(PathBuf::from("/x/cfg/mindmirror"))
    );
    // A relative XDG_CONFIG_HOME is invalid by the spec and ignored.
    assert_eq!(
        settings_folder_from(None, Some("cfg".into()), h.clone(), false),
        Some(PathBuf::from("/home/me/.config/mindmirror"))
    );
    assert_eq!(
        settings_folder_from(Some("/t/mm".into()), None, h, true),
        Some(PathBuf::from("/t/mm"))
    );
    assert_eq!(settings_folder_from(None, None, None, false), None);
}

#[test]
fn always_is_offered_only_for_narrow_kinds_and_edits_in_the_notes_folder() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir(&notes).unwrap();
    let inside = vec![notes.join("a.md"), notes.join("sub/new.md")];
    for k in KINDS {
        assert_eq!(offer(Some(k), &[], None), Some(kind(k)), "{k}");
    }
    assert_eq!(
        offer(Some("edit"), &inside, Some(&notes)),
        Some(Grant::EditIn(notes.clone()))
    );
    // Asked every time:
    for k in ["execute", "delete", "move", "fetch", "other", ""] {
        assert_eq!(offer(Some(k), &inside, Some(&notes)), None, "{k}");
    }
    assert_eq!(offer(None, &inside, Some(&notes)), None);
    let outside = vec![notes.join("a.md"), dir.path().join("elsewhere.md")];
    assert_eq!(offer(Some("edit"), &outside, Some(&notes)), None);
    assert_eq!(
        offer(Some("edit"), &[], Some(&notes)),
        None,
        "no file named"
    );
    assert_eq!(offer(Some("edit"), &inside, None), None, "no notes folder");
}

#[test]
fn agent_settings_and_skills_in_the_notes_folder_always_ask() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir(&notes).unwrap();
    let guard = Guard::default();
    for p in [
        ".claude/skills/mindmirror-ui/SKILL.md",
        ".claude/settings.json",
        ".agents/skills/mindmirror-ui/SKILL.md",
        ".Claude/skills/x/SKILL.md",
        ".AGENTS/skills/x/SKILL.md",
        ".mindmirror/history.jsonl",
    ] {
        let path = notes.join(p);
        assert!(!editable(&path, &notes), "{p} isn't editable always");
        assert!(guard.private(&path, &notes), "{p} is kept");
        assert!(
            guard.private(Path::new(p), &notes),
            "{p}, relative, is kept"
        );
        assert_eq!(offer(Some("edit"), &[path], Some(&notes)), None, "{p}");
    }
    // A rule that is already saved doesn't reach them either.
    let mut rules = Permissions::load(dir.path().join("p.json"));
    rules.guard = guard;
    rules
        .allow_always("Codex", &Grant::EditIn(notes.clone()))
        .unwrap();
    assert!(rules.allows("Codex", Some("edit"), &[notes.join("Trip.md")]));
    for p in [
        ".claude/settings.json",
        ".agents/skills/mindmirror-ui/SKILL.md",
    ] {
        assert!(
            !rules.allows("Codex", Some("edit"), &[notes.join(p)]),
            "{p}"
        );
    }
    // Notes and folders merely named like them stay editable.
    for p in ["Claude notes.md", "agents/plan.md", "sub/.claudes.md"] {
        assert!(editable(&notes.join(p), &notes), "{p}");
    }
}

#[test]
fn no_always_button_when_the_rules_file_is_inside_the_notes_folder() {
    // As when MINDMIRROR_SETTINGS points into the notes folder: the folder the rules were
    // read from is protected, so the card offers no Always that `allows` would refuse.
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(notes.join("conf")).unwrap();
    let mut rules = Permissions::load(notes.join("conf").join(FILE));
    let note = vec![notes.join("Packing.md")];
    assert_eq!(
        offer(Some("edit"), &note, Some(&notes)),
        Some(Grant::EditIn(notes.clone())),
        "the environment alone doesn't know about this folder"
    );
    assert_eq!(rules.offer(Some("edit"), &note, Some(&notes)), None);
    // The rule the free `offer` would have made is refused and never used.
    assert!(
        rules
            .allow_always("claude-code", &Grant::EditIn(notes.clone()))
            .is_err()
    );
    assert!(!rules.allows("claude-code", Some("edit"), &note));
    // Other kinds still get their Always button.
    assert_eq!(
        rules.offer(Some("read"), &note, Some(&notes)),
        Some(Grant::Kind("read".into()))
    );
}

/// A home folder with mindmirror's settings in it, and a notes folder beside them.
fn guarded() -> (tempfile::TempDir, Guard, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let settings = home.join(".config/mindmirror");
    let notes = home.join("mindmirror");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::create_dir_all(notes.join(APP_FOLDER)).unwrap();
    let guard = Guard {
        home: Some(home),
        protected: vec![settings],
    };
    (dir, guard, notes)
}

#[test]
fn edits_are_never_always_for_a_broad_folder_or_mindmirrors_own_files() {
    let (dir, guard, notes) = guarded();
    let home = dir.path().join("home");
    let note = vec![notes.join("Packing.md")];
    assert_eq!(
        offer_with(Some("edit"), &note, Some(&notes), &guard),
        Some(Grant::EditIn(notes.clone()))
    );
    // The home folder, its parents, `/`, a volume root and a folder holding the settings.
    for broad in [
        home.clone(),
        dir.path().to_path_buf(),
        PathBuf::from("/"),
        PathBuf::from("/Volumes/Backup"),
        home.join(".config"),
    ] {
        let p = vec![broad.join("x.md")];
        assert_eq!(
            offer_with(Some("edit"), &p, Some(&broad), &guard),
            None,
            "{broad:?}"
        );
        assert!(!guard.edit_folder_ok(&broad), "{broad:?}");
    }
    // mindmirror's history, registry and trash inside the notes folder.
    for p in [
        notes.join(".mindmirror/history/1.jsonl"),
        notes.join(".mindmirror/notes.json"),
        PathBuf::from(".mindmirror/trash/x"),
    ] {
        assert_eq!(
            offer_with(Some("edit"), std::slice::from_ref(&p), Some(&notes), &guard),
            None,
            "{p:?}"
        );
    }
    // A link in the notes folder to the settings is the settings.
    #[cfg(unix)]
    {
        let link = notes.join("cfg");
        std::os::unix::fs::symlink(home.join(".config/mindmirror"), &link).unwrap();
        assert!(guard.private(&link.join("settings.json"), &notes));
    }
}

#[test]
fn a_rule_for_the_home_folder_is_dropped_and_the_settings_are_never_editable() {
    let (dir, _, notes) = guarded();
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return;
    };
    let file = dir.path().join("permissions.json");
    let text = serde_json::json!({
        "version": 1,
        "always_allow": { "claude-code": { "edit_in": [home.to_string_lossy(), "/"] } }
    });
    std::fs::write(&file, text.to_string()).unwrap();
    let p = Permissions::load(file.clone());
    assert!(
        p.always_for(CLAUDE_CODE).is_empty(),
        "hand-written broad rules are dropped"
    );

    // Even a rule for a folder that holds the settings file never covers it.
    let mut p = Permissions::load(file.clone());
    p.always.insert(
        CLAUDE_CODE.into(),
        Rules {
            kinds: BTreeSet::new(),
            edit_in: [dir.path().to_path_buf()].into(),
            keep_answers: false,
        },
    );
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), std::slice::from_ref(&file)));
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("Note.md")]));
    let mut p = Permissions::load(file);
    assert!(
        p.allow_always(CLAUDE_CODE, &Grant::EditIn(PathBuf::from("/")))
            .is_err()
    );
}

#[test]
fn mindmirrors_own_folder_is_never_always_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(notes.join(".mindmirror/history")).unwrap();
    let history = vec![notes.join(".mindmirror/history/abc.jsonl")];
    let ids = vec![notes.join(".mindmirror/notes.json")];
    let trash = vec![notes.join(".mindmirror/trash/abc-1/Trip.md")];
    for paths in [&history, &ids, &trash] {
        assert_eq!(offer(Some("edit"), paths, Some(&notes)), None, "{paths:?}");
    }
    // Another spelling of the same folder on a disk that ignores case.
    let shouty = vec![notes.join(".MindMirror/history/abc.jsonl")];
    assert_eq!(offer(Some("edit"), &shouty, Some(&notes)), None);
    // One such file among notes takes Always off the whole request.
    let mixed = vec![notes.join("a.md"), history[0].clone()];
    assert_eq!(offer(Some("edit"), &mixed, Some(&notes)), None);
    // A file that only starts with the name is a note like any other.
    let lookalike = vec![notes.join(".mindmirror-notes.md")];
    assert_eq!(
        offer(Some("edit"), &lookalike, Some(&notes)),
        Some(Grant::EditIn(notes.clone()))
    );
    // A rule saved before this still asks there.
    let mut p = Permissions::in_memory();
    p.allow_always(CLAUDE_CODE, &Grant::EditIn(notes.clone()))
        .unwrap();
    assert!(p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("a.md")]));
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &history));
    #[cfg(unix)]
    {
        // A link in the notes folder that points into it.
        std::os::unix::fs::symlink(notes.join(".mindmirror"), notes.join("app")).unwrap();
        assert!(!p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("app/notes.json")]));
    }
}

#[test]
fn version_control_folders_always_ask_at_any_depth_and_case() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(notes.join(".git/hooks")).unwrap();
    std::fs::create_dir_all(notes.join("sub/.git")).unwrap();
    std::fs::create_dir_all(notes.join(".husky")).unwrap();
    let mut p = Permissions::in_memory();
    p.allow_always(CLAUDE_CODE, &Grant::EditIn(notes.clone()))
        .unwrap();
    assert!(p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("a.md")]));
    for bad in [
        ".git/hooks/pre-commit",
        ".git/config",
        ".git",
        ".GIT/hooks/post-checkout",
        "sub/.git/hooks/pre-commit",
        ".husky/pre-commit",
        ".githooks/pre-push",
        ".hg/hgrc",
        ".jj/repo/config.toml",
        ".svn/entries",
    ] {
        let path = notes.join(bad);
        assert!(
            !p.allows(CLAUDE_CODE, Some("edit"), std::slice::from_ref(&path)),
            "{bad}"
        );
        assert!(
            !p.allows(CLAUDE_CODE, Some("edit"), &[PathBuf::from(bad)]),
            "{bad}, relative"
        );
        assert_eq!(offer(Some("edit"), &[path], Some(&notes)), None, "{bad}");
    }
    // One such file among notes takes Always off the whole request.
    let mixed = vec![notes.join("a.md"), notes.join(".git/hooks/pre-commit")];
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &mixed));
    assert_eq!(offer(Some("edit"), &mixed, Some(&notes)), None);
    // Files that only look like it are notes like any other.
    for fine in [
        ".gitignore",
        ".gitattributes",
        "git/notes.md",
        ".git-notes.md",
    ] {
        assert!(
            p.allows(CLAUDE_CODE, Some("edit"), &[notes.join(fine)]),
            "{fine}"
        );
    }
    // A notes folder that itself sits under such a name is still a notes folder.
    let held = dir.path().join(".jj-backup/notes");
    std::fs::create_dir_all(&held).unwrap();
    let mut q = Permissions::in_memory();
    q.allow_always(CLAUDE_CODE, &Grant::EditIn(held.clone()))
        .unwrap();
    assert!(q.allows(CLAUDE_CODE, Some("edit"), &[held.join("a.md")]));
    assert!(!q.allows(CLAUDE_CODE, Some("edit"), &[held.join(".git/config")]));
    // But one inside a hooks folder is never covered.
    let under = dir.path().join(".husky/notes");
    std::fs::create_dir_all(&under).unwrap();
    assert!(
        q.allow_always(CLAUDE_CODE, &Grant::EditIn(under.clone()))
            .is_err()
    );
    assert!(!q.allows(CLAUDE_CODE, Some("edit"), &[under.join("a.md")]));
    // Invisible marks HFS+ drops don't hide `.git`, and neither do other systems' folders.
    for odd in [
        ".g\u{200c}it/hooks/pre-commit",
        ".\u{feff}GIT/config",
        ".bzr/branch.conf",
        "_darcs/prefs/defaults",
        ".pijul/config",
    ] {
        assert!(
            !p.allows(CLAUDE_CODE, Some("edit"), &[notes.join(odd)]),
            "{odd}"
        );
    }
    #[cfg(unix)]
    {
        // A link in the notes folder that points into a repository's hooks.
        std::os::unix::fs::symlink(notes.join(".git/hooks"), notes.join("hooks")).unwrap();
        assert!(!p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("hooks/pre-commit")]));
    }
}

/// A git directory with no working tree: `HEAD`, `objects/`, `refs/` and `hooks/`.
fn bare_repo(at: &Path) {
    for d in ["objects", "refs/heads", "hooks"] {
        std::fs::create_dir_all(at.join(d)).unwrap();
    }
    std::fs::write(at.join("HEAD"), "ref: refs/heads/main\n").unwrap();
}

#[test]
fn git_directories_with_other_names_always_ask() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let mut p = Permissions::in_memory();
    p.allow_always(CLAUDE_CODE, &Grant::EditIn(notes.clone()))
        .unwrap();

    // A bare repository kept in the notes folder, by a name ending in `.git`…
    bare_repo(&notes.join("backup.git"));
    let hook = notes.join("backup.git/hooks/post-update");
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), std::slice::from_ref(&hook)));
    assert_eq!(offer(Some("edit"), &[hook], Some(&notes)), None);
    assert!(!p.allows(
        CLAUDE_CODE,
        Some("edit"),
        &[notes.join("Backup.GIT/config")]
    ));
    // …or by any other name: it looks like a git directory.
    bare_repo(&notes.join("sync"));
    let hook = notes.join("sync/hooks/post-receive");
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), std::slice::from_ref(&hook)));
    assert_eq!(offer(Some("edit"), &[hook], Some(&notes)), None);
    // A new file in it too.
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("sync/hooks/new/x")]));
    // Folders that only have some of it are notes.
    std::fs::create_dir_all(notes.join("ideas/refs")).unwrap();
    std::fs::write(notes.join("ideas/HEAD"), "a note called HEAD").unwrap();
    assert!(p.allows(CLAUDE_CODE, Some("edit"), &[notes.join("ideas/a.md")]));

    // A notes folder that is a repository's own folder gets no Always for edits at all.
    let repo = dir.path().join("repo");
    bare_repo(&repo.join(".git"));
    let gitdir = repo.join(".git");
    assert_eq!(
        offer(
            Some("edit"),
            &[gitdir.join("hooks/pre-commit")],
            Some(&gitdir)
        ),
        None
    );
    let mut q = Permissions::in_memory();
    assert!(
        q.allow_always(CLAUDE_CODE, &Grant::EditIn(gitdir.clone()))
            .is_err()
    );
    assert!(!q.allows(
        CLAUDE_CODE,
        Some("edit"),
        &[gitdir.join("hooks/pre-commit")]
    ));
    // One called something else, found by what is in it.
    let plain = dir.path().join("store");
    bare_repo(&plain);
    assert_eq!(
        offer(Some("edit"), &[plain.join("a.md")], Some(&plain)),
        None
    );
    // A folder inside one.
    let inner = plain.join("hooks");
    assert_eq!(offer(Some("edit"), &[inner.join("x")], Some(&inner)), None);
    #[cfg(unix)]
    {
        // A notes folder that is a link to one.
        let link = dir.path().join("linked-notes");
        std::os::unix::fs::symlink(&gitdir, &link).unwrap();
        assert_eq!(
            offer(Some("edit"), &[link.join("hooks/pre-commit")], Some(&link)),
            None
        );
        assert!(
            q.allow_always(CLAUDE_CODE, &Grant::EditIn(link.clone()))
                .is_err()
        );
    }
    // A rule saved before this check, for such a folder, is dropped when read.
    let file = dir.path().join("cfg").join(FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        format!(
            "{{\"version\": 1, \"always_allow\": {{\"claude-code\": {{\"edit_in\": [{:?}]}}}}}}",
            gitdir.display().to_string()
        ),
    )
    .unwrap();
    let loaded = Permissions::load(file);
    assert!(loaded.always_for(CLAUDE_CODE).is_empty());
}

#[test]
fn inside_follows_links_and_refuses_parent_steps() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let out = dir.path().join("out");
    std::fs::create_dir_all(notes.join("sub")).unwrap();
    std::fs::create_dir(&out).unwrap();
    assert!(inside(&notes.join("a.md"), &notes));
    assert!(
        inside(Path::new("sub/b.md"), &notes),
        "relative to the folder"
    );
    assert!(
        inside(&notes.join("new/deeper/c.md"), &notes),
        "not made yet"
    );
    assert!(!inside(&notes.join("../out/x.md"), &notes));
    assert!(!inside(&out.join("x.md"), &notes));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&out, notes.join("link")).unwrap();
        assert!(!inside(&notes.join("link/x.md"), &notes), "a link out");
        std::os::unix::fs::symlink(out.join("gone.md"), notes.join("dangling.md")).unwrap();
        assert!(
            !inside(&notes.join("dangling.md"), &notes),
            "a dangling link"
        );
    }
}

#[test]
fn always_is_saved_and_read_back_per_agent() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir(&notes).unwrap();
    let path = dir.path().join("cfg").join(FILE);
    let mut p = Permissions::load(path.clone());
    let file = vec![notes.join("a.md")];
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &file));
    p.allow_always(CLAUDE_CODE, &Grant::EditIn(notes.clone()))
        .unwrap();
    p.allow_always(CLAUDE_CODE, &kind("read")).unwrap();
    assert!(p.allows(CLAUDE_CODE, Some("edit"), &file));
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &[dir.path().join("x.md")]));
    assert!(!p.allows(CLAUDE_CODE, Some("edit"), &[]));
    assert!(p.allows(CLAUDE_CODE, Some("read"), &[]));
    assert!(
        !p.allows(CLAUDE_CODE, Some("search"), &[]),
        "only that kind"
    );
    assert!(!p.allows("gemini", Some("read"), &[]), "only that agent");

    let mut again = Permissions::load(path.clone());
    assert!(again.allows(CLAUDE_CODE, Some("edit"), &file));
    assert_eq!(
        again.always_for(CLAUDE_CODE),
        vec![kind("read"), Grant::EditIn(notes.clone())]
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"version\": 1"), "{text}");

    again.forget(CLAUDE_CODE, &kind("read")).unwrap();
    again
        .forget(CLAUDE_CODE, &Grant::EditIn(notes.clone()))
        .unwrap();
    let last = Permissions::load(path);
    assert!(!last.allows(CLAUDE_CODE, Some("edit"), &file));
    assert!(last.always_for(CLAUDE_CODE).is_empty());
}

#[test]
fn keep_answers_is_saved_per_agent_and_anything_but_true_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cfg").join(FILE);
    let mut p = Permissions::load(path.clone());
    assert!(!p.keeps_answers(CLAUDE_CODE));
    p.allow_always(CLAUDE_CODE, &Grant::KeepAnswers).unwrap();
    assert!(p.keeps_answers(CLAUDE_CODE));
    assert!(!p.keeps_answers("gemini"), "only that agent");
    assert!(
        !p.allows(CLAUDE_CODE, Some("edit"), &[dir.path().join("a.md")]),
        "keeping answers allows no edits"
    );

    let mut again = Permissions::load(path.clone());
    assert!(again.keeps_answers(CLAUDE_CODE));
    assert_eq!(again.always_for(CLAUDE_CODE), vec![Grant::KeepAnswers]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"keep_answers\": true"), "{text}");
    again.forget(CLAUDE_CODE, &Grant::KeepAnswers).unwrap();
    let last = Permissions::load(path.clone());
    assert!(!last.keeps_answers(CLAUDE_CODE));
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("keep_answers"),
        "nothing left for the agent"
    );

    for odd in ["\"yes\"", "1", "false", "null"] {
        std::fs::write(
            &path,
            format!(
                "{{\"version\": 1, \"always_allow\": {{\"claude-code\": \
                     {{\"kinds\": [\"read\"], \"keep_answers\": {odd}}}}}}}"
            ),
        )
        .unwrap();
        let p = Permissions::load(path.clone());
        assert!(p.problem.is_none(), "{odd}: {:?}", p.problem);
        assert!(!p.keeps_answers(CLAUDE_CODE), "{odd} is off");
        assert!(
            p.allows(CLAUDE_CODE, Some("read"), &[]),
            "the rest still reads"
        );
    }
}

#[test]
fn edits_folder_and_forget_edits_covering_follow_the_folder_rule() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(notes.join("sub")).unwrap();
    let mut p = Permissions::load(dir.path().join("cfg").join(FILE));
    assert!(!p.edits_folder(CLAUDE_CODE, &notes));
    p.allow_always(CLAUDE_CODE, &Grant::EditIn(notes.clone()))
        .unwrap();
    assert!(p.edits_folder(CLAUDE_CODE, &notes));
    assert!(p.edits_folder(CLAUDE_CODE, &notes.join("sub")), "inside");
    assert!(!p.edits_folder(CLAUDE_CODE, dir.path()), "not a parent");
    assert!(!p.edits_folder("gemini", &notes));
    p.allow_always(CLAUDE_CODE, &kind("read")).unwrap();
    p.forget_edits_covering(CLAUDE_CODE, &notes.join("sub"))
        .unwrap();
    assert!(!p.edits_folder(CLAUDE_CODE, &notes));
    assert_eq!(
        p.always_for(CLAUDE_CODE),
        vec![kind("read")],
        "the rest stays"
    );
}

#[test]
fn broad_kinds_are_never_always() {
    let mut p = Permissions::in_memory();
    for k in ["execute", "delete", "move", "fetch", "edit", "other"] {
        assert!(p.allow_always(CLAUDE_CODE, &kind(k)).is_err(), "{k}");
        assert!(!p.allows(CLAUDE_CODE, Some(k), &[]), "{k}");
    }
    assert!(
        p.allow_always(CLAUDE_CODE, &Grant::EditIn("relative".into()))
            .is_err()
    );
    assert!(p.always_for(CLAUDE_CODE).is_empty());
    assert!(!p.allows(CLAUDE_CODE, None, &[]));
}

#[test]
fn a_broken_file_gives_no_rules_and_is_never_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    for bad in [
        "{not json",
        "[]",
        r#"{"always_allow":{}}"#,
        r#"{"version":2,"always_allow":{"claude-code":{"kinds":["read"]}}}"#,
        r#"{"version":1,"always_allow":{"claude-code":["read"]}}"#,
        r#"{"version":1,"always_allow":{"claude-code":{"kinds":"read"}}}"#,
        r#"{"version":1,"always_allow":{"claude-code":{"kinds":[1]}}}"#,
    ] {
        std::fs::write(&path, bad).unwrap();
        let mut p = Permissions::load(path.clone());
        assert!(p.problem.is_some(), "{bad}");
        assert!(!p.allows(CLAUDE_CODE, Some("read"), &[]), "{bad}");
        // Allowing still works for this run, but the file stays as the user left it.
        assert!(p.allow_always(CLAUDE_CODE, &kind("read")).is_err(), "{bad}");
        assert!(p.allows(CLAUDE_CODE, Some("read"), &[]), "{bad}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
    }
}

#[test]
fn broad_rules_written_by_hand_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(
        &path,
        r#"{"version":1,"always_allow":{"claude-code":{
                "kinds":["execute","other","everything","read"],
                "edit_in":["relative","/a/../b","/notes"]}}}"#,
    )
    .unwrap();
    let p = Permissions::load(path);
    assert!(p.problem.is_none());
    assert_eq!(
        p.always_for(CLAUDE_CODE),
        vec![kind("read"), Grant::EditIn("/notes".into())]
    );
}

#[test]
fn a_save_that_fails_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("cfg");
    let mut p = Permissions::load(blocker.join(FILE));
    // The settings "folder" turns out to be a file, so nothing can be made inside it.
    std::fs::write(&blocker, "").unwrap();
    let err = p.allow_always(CLAUDE_CODE, &kind("read")).unwrap_err();
    assert!(err.contains("couldn't save"), "{err}");
    assert!(p.problem.is_some());
    assert!(
        p.allows(CLAUDE_CODE, Some("read"), &[]),
        "holds for this run"
    );
}

#[test]
fn a_guard_sees_folders_that_hold_its_places() {
    let g = Guard {
        home: Some(PathBuf::from("/Users/me")),
        protected: vec![PathBuf::from(
            "/Users/me/Library/Application Support/mindmirror",
        )],
    };
    let notes = Path::new("/Users/me/notes");
    assert!(g.holds_private(Path::new("/"), notes));
    assert!(g.holds_private(Path::new("/Users/me"), notes));
    assert!(g.holds_private(Path::new("/Users/me/notes"), notes));
    assert!(
        g.holds_private(Path::new("."), notes),
        "the notes folder itself"
    );
    assert!(g.holds_private(Path::new("/Users/me/Library"), notes));
    assert!(!g.holds_private(Path::new("/Users/me/notes/trip.md"), notes));
    assert!(!g.holds_private(Path::new("trips"), notes));
    assert!(!g.holds_private(Path::new("/tmp/build"), notes));
}

#[test]
fn a_guard_sees_its_places_named_in_text() {
    let g = Guard {
        home: Some(PathBuf::from("/Users/me")),
        protected: vec![PathBuf::from(
            "/Users/me/Library/Application Support/mindmirror",
        )],
    };
    assert!(g.mentioned("cat .mindmirror/permissions.json"));
    assert!(g.mentioned("rm -rf .Claude/skills"));
    assert!(g.mentioned("cat '/Users/me/Library/Application Support/mindmirror/settings.json'"));
    assert!(
        g.mentioned("cat ~/Library/Application\\ Support/mindmirror/x"),
        "escaped"
    );
    assert!(!g.mentioned("ls -la"));
    assert!(!g.mentioned("cat notes/mindmirror.md"));
    // Version control, Codex's settings and the agents' instructions.
    assert!(g.mentioned("echo x > .git/hooks/pre-commit"));
    assert!(g.mentioned("git -C .git config core.hooksPath x"));
    assert!(g.mentioned("cat ~/.codex/config.toml"));
    assert!(g.mentioned("echo rule >> AGENTS.md"));
    assert!(g.mentioned("sed -i s/a/b/ Claude.md"));
    assert!(g.mentioned("cat ~/.gitconfig"));
    assert!(!g.mentioned("cat .gitignore .github/workflows/ci.yml"));
    assert!(!g.mentioned("git status"));
}

#[test]
fn the_agents_on_supervised_are_kept_with_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let mut p = Permissions::load(path.clone());
    p.allow_always("codex", &kind("read")).unwrap();
    p.set_supervised("codex", true).unwrap();
    p.set_supervised("agy", true).unwrap();
    p.set_supervised("agy", false).unwrap();
    let mut p = Permissions::load(path.clone());
    assert!(p.is_supervised("codex") && !p.is_supervised("agy"));
    // Forgetting a rule leaves it, and the other way round.
    p.forget("codex", &kind("read")).unwrap();
    assert!(Permissions::load(path.clone()).is_supervised("codex"));
    p.set_supervised("codex", false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("supervised"), "{text}");

    // One that can't be read isn't taken for "none", and isn't saved over.
    for bad in [r#""codex""#, "[1]", "{}"] {
        let text = format!(r#"{{"version": 1, "supervised": {bad}}}"#);
        std::fs::write(&path, &text).unwrap();
        let mut p = Permissions::load(path.clone());
        assert!(p.problem.is_some(), "{bad}");
        assert!(p.set_supervised("codex", true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}
