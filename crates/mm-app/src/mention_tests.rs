use super::*;
use crate::editor::Editor;

fn ed(text: &str) -> Editor {
    let mut e = Editor::from_markdown(text);
    e.doc.focused = true;
    let end = e.doc.text.len();
    e.doc.set_caret(end);
    e
}

fn choice(kind: Kind, target: &str, name: &str) -> Choice {
    Choice {
        kind,
        target: target.into(),
        name: name.into(),
        detail: String::new(),
    }
}

#[test]
fn ids_round_trip_and_bad_targets_are_refused() {
    assert_eq!(pill_id(Kind::Agent, "gemini"), "at:agent:gemini");
    assert_eq!(parse_id("at:agent:gemini"), Some((Kind::Agent, "gemini")));
    assert_eq!(
        parse_id("at:note:3f2a00ff00aa11bb"),
        Some((Kind::Note, "3f2a00ff00aa11bb"))
    );
    assert_eq!(
        parse_id("at:file:Trip%20plan.assets/map.pdf"),
        Some((Kind::File, "Trip%20plan.assets/map.pdf"))
    );
    for bad in [
        "at:agent:",
        "at:agent:has space",
        "at:note:../x",
        "at:file:../secret.txt",
        "at:file:a/%2E%2E/%2E%2E/etc/passwd",
        "at:file:/etc/passwd",
        "at:file:https://example.com/x",
        "at:file:%00",
        "at:file:.mindmirror/history/a.jsonl",
        "at:file:.mindmirror/trash/x/n.md",
        "at:file:.mindmirror/notes.json",
        "at:file:.git/config",
        "at:file:docs/.hidden/x.txt",
        "at:file:%2Emindmirror/history/a.jsonl",
        "at:file:./x.txt",
        "at:robot:x",
        "agent:gemini",
        "answer:1",
    ] {
        assert_eq!(parse_id(bad), None, "{bad}");
    }
}

#[test]
fn markdown_links_read_as_mentions_only_with_the_mindmirror_scheme() {
    let link = |label: &str, dest: &str| media::Link {
        image: false,
        label: label.into(),
        dest: dest.into(),
        end: 0,
    };
    assert_eq!(
        from_link(&link("@Trip plan", "mindmirror:note/abc123")),
        Some(("at:note:abc123".into(), "@Trip plan".into()))
    );
    // No @ in the text, or no text at all: the pill still says @name.
    assert_eq!(
        from_link(&link("Gemini", "mindmirror:agent/gemini")),
        Some(("at:agent:gemini".into(), "@Gemini".into()))
    );
    assert_eq!(
        from_link(&link("", "mindmirror:file/docs/a%20b.pdf")),
        Some(("at:file:docs/a%20b.pdf".into(), "@a b.pdf".into()))
    );
    assert_eq!(from_link(&link("@x", "mindmirror:file/../x")), None);
    assert_eq!(from_link(&link("@x", "https://example.com")), None);
    assert_eq!(from_link(&link("@x", "notes/x.md")), None);
    let mut img = link("@x", "mindmirror:note/abc");
    img.image = true;
    assert_eq!(from_link(&img), None);
}

#[test]
fn to_markdown_escapes_the_label() {
    assert_eq!(
        to_markdown("at:note:abc", "@Plans [draft]").as_deref(),
        Some("[@Plans \\[draft\\]](mindmirror:note/abc)")
    );
    assert_eq!(to_markdown("answer:1", "✦"), None);
}

#[test]
fn the_query_follows_an_at_that_starts_a_word() {
    let q = query_at(&ed("ask @gem").doc).unwrap();
    assert_eq!(q.text, "gem");
    assert_eq!(q.range, 4..8);
    assert_eq!(query_at(&ed("@").doc).unwrap().text, "");
    assert_eq!(query_at(&ed("(@tr").doc).unwrap().text, "tr");
    // An email address, a space after the query, no @ at all.
    assert_eq!(query_at(&ed("me@home").doc), None);
    assert_eq!(query_at(&ed("ask @gem ").doc), None);
    assert_eq!(query_at(&ed("ask gem").doc), None);
    // Too long to be a query.
    assert_eq!(query_at(&ed(&format!("@{}", "a".repeat(41))).doc), None);
}

#[test]
fn no_query_in_code_without_focus_or_with_a_selection() {
    assert_eq!(query_at(&ed("```\n@x\n```").doc), None);
    // Inline code around the @.
    let mut e = Editor::from_markdown("`a @x`");
    e.doc.focused = true;
    let end = e.doc.text.len();
    e.doc.set_caret(end);
    assert_eq!(query_at(&e.doc), None);
    let mut e = ed("@gem");
    e.doc.focused = false;
    assert_eq!(query_at(&e.doc), None);
    let mut e = ed("@gem");
    e.doc.set_selection(0, 4);
    assert_eq!(query_at(&e.doc), None);
}

#[test]
fn matches_rank_prefixes_first_and_keep_groups_in_order() {
    let all = vec![
        choice(Kind::Note, "n1", "Groceries"),
        choice(Kind::Note, "n2", "Trip plan"),
        choice(Kind::Agent, "claude-code", "Claude Code"),
        choice(Kind::File, "map.pdf", "map.pdf"),
        choice(Kind::Note, "n3", "Plans for the trip"),
        choice(Kind::Agent, "gemini", "Gemini CLI"),
    ];
    let names = |q: &str| -> Vec<String> { matches(q, &all).into_iter().map(|c| c.name).collect() };
    assert_eq!(
        names(""),
        [
            "Claude Code",
            "Gemini CLI",
            "Groceries",
            "Trip plan",
            "Plans for the trip",
            "map.pdf"
        ]
    );
    assert_eq!(names("tr"), ["Trip plan", "Plans for the trip"]);
    assert_eq!(names("TRIP"), ["Trip plan", "Plans for the trip"]);
    assert_eq!(names("cli"), ["Gemini CLI"]);
    assert_eq!(names("ap"), ["map.pdf"]);
    assert!(names("zzz").is_empty());
}

#[test]
fn a_long_list_shows_at_most_max_rows_and_every_group() {
    let mut all: Vec<Choice> = (0..30)
        .map(|i| choice(Kind::Note, &format!("n{i}"), &format!("Note {i}")))
        .collect();
    all.push(choice(Kind::Agent, "claude-code", "Claude Code"));
    all.push(choice(Kind::File, "f.txt", "f.txt"));
    let rows = matches("", &all);
    assert_eq!(rows.len(), MAX_ROWS);
    assert_eq!(rows[0].kind, Kind::Agent);
    assert!(rows.iter().any(|c| c.kind == Kind::File));
}

#[test]
fn insert_replaces_the_query_with_a_pill_and_a_space_in_one_undo() {
    let mut e = ed("ask @gem");
    let q = query_at(&e.doc).unwrap();
    assert!(insert(
        &mut e,
        &q,
        &choice(Kind::Agent, "gemini", "Gemini CLI")
    ));
    assert_eq!(e.doc.text, "ask @Gemini CLI ");
    let pills: Vec<_> = e.doc.pills().map(|(r, id)| (r, id.to_owned())).collect();
    assert_eq!(pills, [(4..15, "at:agent:gemini".to_owned())]);
    assert_eq!(e.doc.focus, e.doc.text.len());
    assert_eq!(query_at(&e.doc), None, "the picker closes");
    e.doc.undo();
    assert_eq!(e.doc.text, "ask @gem");
}

#[test]
fn insert_keeps_a_space_that_is_already_there() {
    let mut e = ed("see @tr later");
    e.doc.set_caret(7);
    let q = query_at(&e.doc).unwrap();
    insert(&mut e, &q, &choice(Kind::Note, "n2", "Trip plan"));
    assert_eq!(e.doc.text, "see @Trip plan later");
    assert_eq!(e.doc.focus, 15);
}

#[test]
fn mentions_round_trip_through_markdown() {
    let md = "Ask [@Gemini CLI](mindmirror:agent/gemini) about \
              [@Trip plan](mindmirror:note/abc123) and [@map.pdf](mindmirror:file/Trip%20plan.assets/map.pdf)\n";
    let e = Editor::from_markdown(md);
    assert_eq!(e.doc.text, "Ask @Gemini CLI about @Trip plan and @map.pdf");
    let ids: Vec<String> = e.doc.pills().map(|(_, id)| id.to_owned()).collect();
    assert_eq!(
        ids,
        [
            "at:agent:gemini",
            "at:note:abc123",
            "at:file:Trip%20plan.assets/map.pdf"
        ]
    );
    assert_eq!(e.to_markdown(), md);
}

#[test]
fn a_picked_mention_saves_and_reads_back() {
    let mut e = ed("Pack for @tr");
    let q = query_at(&e.doc).unwrap();
    insert(&mut e, &q, &choice(Kind::Note, "abc123", "Trip [2027]"));
    let md = e.to_markdown();
    assert_eq!(md, "Pack for [@Trip \\[2027\\]](mindmirror:note/abc123) \n");
    let back = Editor::from_markdown(&md);
    assert_eq!(back.doc.text, e.doc.text);
    assert_eq!(back.to_markdown(), md);
}

#[test]
fn text_that_looks_like_a_mention_stays_text() {
    let mut e = Editor::from_markdown("");
    e.doc.insert("[@x](mindmirror:note/abc)");
    let md = e.to_markdown();
    let back = Editor::from_markdown(&md);
    assert_eq!(back.doc.text, "[@x](mindmirror:note/abc)");
    assert_eq!(back.doc.pills().count(), 0, "{md}");
}

#[test]
fn a_bad_mention_link_reads_as_plain_text() {
    let md = "[@x](mindmirror:file/../../etc/passwd)\n";
    let e = Editor::from_markdown(md);
    assert_eq!(e.doc.pills().count(), 0);
    assert_eq!(e.to_markdown(), md, "kept as written");
}

#[test]
fn the_picker_starts_at_the_top_for_each_query_and_esc_closes_it_there() {
    let mut p = Picker::default();
    let mut e = ed("@g");
    let q = p.open_query(&e.doc).unwrap();
    p.step(1, 3);
    p.step(1, 3);
    p.step(1, 3);
    assert_eq!(p.selected, 0, "wraps");
    p.step(-1, 3);
    assert_eq!(p.selected, 2);
    assert_eq!(q.text, "g");
    e.doc.insert("e");
    p.open_query(&e.doc).unwrap();
    assert_eq!(p.selected, 0, "a new query starts at the top");
    let q = p.open_query(&e.doc).unwrap();
    p.close(&q);
    assert_eq!(p.open_query(&e.doc), None);
    e.doc.insert("m");
    assert_eq!(p.open_query(&e.doc), None, "still closed for that @");
    e.doc.insert(" @");
    let q = p.open_query(&e.doc).expect("a new @ opens it again");
    assert_eq!(q.text, "", "a bare @ has a picker too");
}

#[test]
fn folder_files_skip_notes_hidden_files_and_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("Trip plan.md"), "x").unwrap();
    std::fs::create_dir_all(root.join("Trip plan.assets")).unwrap();
    std::fs::write(root.join("Trip plan.assets/map (1).pdf"), "x").unwrap();
    std::fs::create_dir_all(root.join(".mindmirror/history")).unwrap();
    std::fs::write(root.join(".mindmirror/history/a.jsonl"), "x").unwrap();
    std::fs::write(root.join(".hidden"), "x").unwrap();
    std::fs::write(root.join("budget.csv"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hostname", root.join("link.txt")).unwrap();
    let files = folder_files(root);
    let targets: Vec<&str> = files.iter().map(|c| c.target.as_str()).collect();
    assert_eq!(
        targets,
        ["budget.csv", "Trip%20plan.assets/map%20%281%29.pdf"]
    );
    assert_eq!(files[1].name, "map (1).pdf");
    assert_eq!(files[1].detail, "File in Trip plan.assets");
    // Every target is a valid mention, and resolves back to the file.
    for c in &files {
        assert!(parse_id(&c.id()).is_some(), "{}", c.target);
        assert!(resolve_file(root, &c.target).is_some(), "{}", c.target);
    }
}

#[test]
fn resolve_file_refuses_what_leaves_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
    std::fs::write(root.join("ok.txt"), "x").unwrap();
    assert!(resolve_file(&root, "ok.txt").is_some());
    assert_eq!(resolve_file(&root, "../secret.txt"), None);
    assert_eq!(resolve_file(&root, "missing.txt"), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("out.txt")).unwrap();
        assert_eq!(resolve_file(&root, "out.txt"), None, "a symlink out");
    }
    std::fs::create_dir_all(root.join("dir")).unwrap();
    assert_eq!(resolve_file(&root, "dir"), None, "a folder");
}

#[test]
fn file_uris_are_percent_encoded() {
    assert_eq!(
        file_uri(Path::new("/notes/Trip plan/map (1).pdf")),
        "file:///notes/Trip%20plan/map%20%281%29.pdf"
    );
}

#[test]
fn hidden_files_are_never_resolved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".mindmirror/history")).unwrap();
    std::fs::create_dir_all(root.join(".mindmirror/trash/x")).unwrap();
    std::fs::write(root.join(".mindmirror/history/a.jsonl"), "x").unwrap();
    std::fs::write(root.join(".mindmirror/trash/x/n.md"), "x").unwrap();
    std::fs::write(root.join(".env"), "x").unwrap();
    for t in [
        ".mindmirror/history/a.jsonl",
        ".mindmirror/trash/x/n.md",
        "%2Emindmirror/history/a.jsonl",
        ".env",
    ] {
        assert_eq!(resolve_file(root, t), None, "{t}");
    }
    // Nor do they read back from Markdown as mentions.
    let md = "[@h](mindmirror:file/.mindmirror/history/a.jsonl)\n";
    let e = Editor::from_markdown(md);
    assert_eq!(e.doc.pills().count(), 0);
    assert_eq!(e.to_markdown(), md);
}

#[test]
fn a_file_target_with_spaces_saves_back_in_angle_brackets() {
    let md = "See [@My map.pdf](<mindmirror:file/My map.pdf>)\n";
    let e = Editor::from_markdown(md);
    let ids: Vec<String> = e.doc.pills().map(|(_, id)| id.to_owned()).collect();
    assert_eq!(ids, ["at:file:My map.pdf"]);
    assert_eq!(e.to_markdown(), md);
    // Edited and saved again, it still reads back.
    let mut e = e;
    let end = e.doc.text.len();
    e.doc.set_caret(end);
    e.doc.insert(" now");
    let back = Editor::from_markdown(&e.to_markdown());
    assert_eq!(back.doc.pills().count(), 1);
}
