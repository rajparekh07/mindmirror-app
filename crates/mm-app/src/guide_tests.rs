use std::fs;
use std::path::{Path, PathBuf};

use mm_settings::SettingsFile;
use rune::Runtime;

use super::*;
use crate::editor::Editor;
use crate::settings::{self, Prefs};
use crate::test_support::{app_window, settle};

const FILE: &str = "Set up mindmirror.md";

/// One Mac: its home, with the settings file and the notes folder in it.
struct Mac(tempfile::TempDir);

impl Mac {
    fn new() -> Mac {
        Mac(tempfile::tempdir().unwrap())
    }

    fn notes(&self) -> PathBuf {
        self.0.path().join("mindmirror")
    }

    fn settings(&self) -> PathBuf {
        self.0.path().join("config/settings.json")
    }

    /// Starts the app as `main` does and opens its notes folder, as the first frame does.
    fn launch(&self) -> State {
        let (mut file, problem) = SettingsFile::load(&self.settings(), settings::preset());
        assert_eq!(problem, None);
        if file.settings.notes_folder.is_none() {
            // In place of ~/mindmirror, which would be the real one.
            file.settings.notes_folder = Some(self.notes());
        }
        let mut prefs = Prefs::new(file, None);
        prefs.home = Some(self.0.path().to_owned());
        let mut s = State::starting(prefs, None, crate::ask::Permissions::in_memory());
        s.asks.warm = false;
        assert!(s.open_disk());
        assert!(matches!(s.disk, Disk::Open(_)), "the folder opened");
        s
    }

    fn files(&self) -> Vec<String> {
        notes_in(&self.notes())
    }
}

/// The notes in `folder`, by file name.
fn notes_in(folder: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    out.sort();
    out
}

fn titles(s: &State) -> Vec<String> {
    s.notes.iter().map(|n| n.title()).collect()
}

/// Whether the window opened on the empty note, as it does without the guide.
fn empty(s: &State) -> bool {
    titles(s) == ["New Note"] && s.notes.open().file.is_none()
}

#[test]
fn a_new_install_opens_on_the_guide_ready_to_ask() {
    let mac = Mac::new();
    let s = mac.launch();
    assert_eq!(titles(&s), ["Set up mindmirror"]);
    assert!(s.focus_note);
    let open = s.notes.open();
    assert!(open.edited.is_some(), "dated like any note on disk");
    let doc = &open.editor.doc;
    assert!(doc.focused);
    assert!(doc.text[..doc.focus].ends_with(READY));
    assert_eq!(fs::read_to_string(mac.notes().join(FILE)).unwrap(), TEXT);
}

#[test]
fn an_empty_folder_gets_the_guide_and_only_once() {
    let mac = Mac::new();
    fs::create_dir(mac.notes()).unwrap();
    fs::write(mac.notes().join("photo.jpg"), "not a note").unwrap();
    let mut s = mac.launch();
    assert_eq!(titles(&s), ["Set up mindmirror"]);
    s.quit();
    let s = mac.launch();
    assert_eq!(titles(&s), ["Set up mindmirror"]);

    assert_eq!(mac.files(), [FILE]);
}

#[test]
fn a_deleted_guide_stays_deleted() {
    let mac = Mac::new();
    let mut s = mac.launch();
    let id = s.notes.open_id();
    s.delete_note(id);
    assert!(empty(&s));
    s.quit();
    assert!(empty(&mac.launch()));
    // Also when the settings are gone (an uninstaller took them) and only the folder is left.
    fs::remove_dir_all(mac.settings().parent().unwrap()).unwrap();
    assert!(empty(&mac.launch()));
    assert!(mac.files().is_empty());
}

#[test]
fn a_guide_removed_in_the_finder_stays_removed_without_a_clean_quit() {
    let mac = Mac::new();
    drop(mac.launch());
    fs::remove_file(mac.notes().join(FILE)).unwrap();
    assert!(empty(&mac.launch()));
}

#[test]
fn someone_with_notes_gets_no_guide() {
    let cases: [(&str, &[u8]); 3] = [
        ("Groceries.md", b"Groceries\n\nmilk\n"),
        ("Work/Roadmap.md", b"Roadmap\n"),
        // Not text: left out of the list, but still a note of theirs.
        ("Old.md", b"\xff\xfe\x00"),
    ];
    for (name, text) in cases {
        let mac = Mac::new();
        let path = mac.notes().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let s = mac.launch();
        assert!(
            s.notes.iter().all(|n| n.title() != "Set up mindmirror"),
            "{name}"
        );
        assert!(!mac.notes().join(FILE).exists(), "{name}");
    }
}

#[test]
fn another_empty_folder_chosen_later_gets_no_guide() {
    let mac = Mac::new();
    let mut s = mac.launch();
    let other = mac.0.path().join("Other notes");
    s.set_notes_folder(Some(other.clone()));
    assert!(s.open_disk());
    assert!(empty(&s));
    assert!(notes_in(&other).is_empty());
}

#[test]
fn an_update_of_an_app_that_was_used_brings_no_guide() {
    let mac = Mac::new();
    fs::create_dir_all(mac.settings().parent().unwrap()).unwrap();
    fs::write(mac.settings(), r#"{"version": 1}"#).unwrap();
    assert!(empty(&mac.launch()));
}

#[test]
fn a_guide_that_cant_be_written_leaves_the_empty_note() {
    let mac = Mac::new();
    let mut s = mac.launch();
    let Disk::Open(lib) = &mut s.disk else {
        panic!("the folder is open")
    };
    lib.refuse_hand_offs = true;
    s.notes = Notes::default();
    assert!(!s.add_guide(&[]));
    assert!(empty(&s));
}

// ---- iCloud ----

/// Turns on iCloud Drive in `drive` for the window on `mac`, and presses Sync with iCloud.
fn sync(s: &mut State, drive: &Path) {
    s.prefs.icloud = mm_icloud::Status::Ready(drive.to_owned());
    s.sync_with_icloud();
    assert!(s.open_disk(), "{:?}", s.prefs.icloud_note);
}

/// Two Macs that share iCloud Drive: the first one's window, already synced, the second Mac
/// before its first launch, and the notes folder in iCloud Drive.
fn first_synced() -> (Mac, State, Mac, PathBuf) {
    let (one, two) = (Mac::new(), Mac::new());
    let drive = mm_icloud::drive_folder(one.0.path());
    fs::create_dir_all(&drive).unwrap();
    let mut s = one.launch();
    sync(&mut s, &drive);
    let shared = mm_icloud::notes_folder(&drive);
    assert_eq!(titles(&s), ["Set up mindmirror"], "it comes along");
    assert_eq!(notes_in(&shared), [FILE]);
    (one, s, two, drive)
}

#[test]
fn a_second_macs_guide_doesnt_join_the_first_ones() {
    let (_one, mut first, two, drive) = first_synced();
    let shared = mm_icloud::notes_folder(&drive);
    // The first Mac's was used.
    ready(&mut first.notes);
    first.notes.open_mut().editor.doc.insert(" Quickly.");
    first.quit();

    let mut s = two.launch();
    assert_eq!(titles(&s), ["Set up mindmirror"]);
    sync(&mut s, &drive);
    assert_eq!(notes_in(&shared), [FILE]);
    assert_eq!(titles(&s), ["Set up mindmirror"]);
    assert!(s.notes.open().markdown().contains("spinach? Quickly."));
    assert_eq!(two.files(), [FILE], "the old folder stays as it was");
}

#[test]
fn a_second_mac_doesnt_bring_back_a_deleted_guide() {
    let (_one, mut first, two, drive) = first_synced();
    let id = first.notes.open_id();
    first.delete_note(id);
    first.quit();

    let mut s = two.launch();
    sync(&mut s, &drive);
    assert!(empty(&s));
    assert!(notes_in(&mm_icloud::notes_folder(&drive)).is_empty());
}

#[test]
fn a_guide_changed_on_the_second_mac_is_kept_like_any_note() {
    let (_one, mut first, two, drive) = first_synced();
    first.quit();
    let mut s = two.launch();
    s.notes.open_mut().editor.doc.insert(" And cheese.");
    sync(&mut s, &drive);
    let shared = mm_icloud::notes_folder(&drive);
    assert_eq!(notes_in(&shared), ["Set up mindmirror 2.md", FILE]);
    let kept = fs::read_to_string(shared.join("Set up mindmirror 2.md")).unwrap();
    assert!(kept.contains("spinach? And cheese."), "{kept}");
}

// ---- The text ----

#[test]
fn the_guide_reads_back_as_it_was_written() {
    assert_eq!(Editor::from_markdown(TEXT).to_markdown(), TEXT);
    assert!(is_guide(TEXT.as_bytes()));
    assert!(!is_guide(b"# Set up mindmirror\n"));
}

#[test]
fn the_guide_has_the_line_thats_ready_and_both_ways_to_set_up() {
    assert!(TEXT.lines().any(|l| l == READY));
    let ed = Editor::from_markdown(TEXT);
    let opens: Vec<_> = ed.doc.pills().filter_map(|(_, id)| opened_by(id)).collect();
    let pages = PAGES.map(Opens::Page);
    assert_eq!(
        opens,
        [&pages[..], &[Opens::Prompt, Opens::Settings]].concat()
    );
}

// ---- The prompt ----

/// Does what the prompt says to the agent with id `id`, reading only the prompt.
fn follow(prompt: &str, id: &str) -> PathBuf {
    let file = PathBuf::from(prompt.lines().nth(1).unwrap());
    let entry = prompt
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v["id"] == id)
        .unwrap_or_else(|| panic!("{id} isn't in the prompt"));
    let text = fs::read_to_string(&file).unwrap();
    let mut settings: serde_json::Value = serde_json::from_str(&text).unwrap();
    let agents = settings["agents"].as_array_mut().unwrap();
    if !agents.iter().any(|a| a["id"] == id) {
        agents.push(entry);
    }
    settings["default_agent"] = id.into();
    fs::write(&file, settings.to_string()).unwrap();
    file
}

#[test]
fn an_agent_that_follows_the_prompt_is_the_one_asked() {
    for preset in mm_settings::PRESETS {
        let mac = Mac::new();
        let mut s = mac.launch();
        assert!(!mac.settings().exists());
        // Copying the prompt writes the file, for the agent to find.
        let prompt = s.agent_prompt();
        assert_eq!(follow(&prompt, preset.id), mac.settings());

        // Back in the window, with it open all along.
        let changed = s.pick_up_settings(std::time::Instant::now(), true);
        assert_eq!(changed, preset.id != mm_settings::CLAUDE_CODE_ID);
        let agent = s.prefs.settings().default_agent().unwrap();
        assert_eq!(*agent, preset.agent(), "as Settings would add it");
        let asked = s.prefs.chosen.lock().unwrap().clone().unwrap();
        assert_eq!(asked.id, preset.id);
        // Nothing here writes over it, now or on the next launch.
        s.quit();
        let s = mac.launch();
        assert_eq!(s.prefs.settings().default_agent().unwrap().id, preset.id);
        let folder = fs::read_dir(mac.settings().parent().unwrap()).unwrap();
        let aside = folder.filter(|f| {
            let name = f.as_ref().unwrap().file_name();
            name.to_string_lossy().contains(".json.")
        });
        assert_eq!(aside.count(), 0, "no copy was set aside");
    }
}

#[test]
fn an_agent_set_up_while_settings_are_open_is_picked_up_when_they_close() {
    let mac = Mac::new();
    let mut s = mac.launch();
    let prompt = s.agent_prompt();
    s.open_settings();
    follow(&prompt, "codex");
    let now = std::time::Instant::now();
    assert!(!s.pick_up_settings(now, true));
    s.poll_settings();
    s.close_settings();
    assert!(s.pick_up_settings(now, true));
    assert_eq!(s.prefs.settings().default_agent().unwrap().id, "codex");
    // The page shows it, and its old fields aren't written over anything.
    s.open_settings();
    s.close_settings();
    assert_eq!(s.prefs.settings().agents.len(), 2);
    assert_eq!(s.prefs.settings().agents[0], settings::preset());
}

#[test]
fn settings_are_looked_at_once_a_second_at_most() {
    let mac = Mac::new();
    let mut s = mac.launch();
    let prompt = s.agent_prompt();
    let now = std::time::Instant::now();
    assert!(!s.pick_up_settings(now, false));
    follow(&prompt, "codex");
    let ms = std::time::Duration::from_millis;
    assert!(!s.pick_up_settings(now + ms(900), false));
    assert!(s.pick_up_settings(now + ms(1100), false));
}

/// The prompt asks for one change to one file and nothing to be installed.
#[test]
fn the_prompt_is_filled_in() {
    let text = prompt("/Users/me/settings.json");
    assert_eq!(text.lines().nth(1), Some("/Users/me/settings.json"));
    assert!(
        !text.contains("{settings}") && !text.contains("{agents}"),
        "{text}"
    );
    assert!(text.contains("Don't install anything yourself."));
    assert!(text.contains("Change nothing else on this Mac."));
}

// ---- The links ----

#[test]
fn the_settings_link_is_a_pill_that_reads_back() {
    let md = "Go: [Open Settings](mindmirror:settings) now\n";
    let ed = Editor::from_markdown(md);
    let (range, id) = ed.doc.pills().next().unwrap();
    assert_eq!(opened_by(id), Some(Opens::Settings));
    assert_eq!(&ed.doc.text[range], "Open Settings");
    assert_eq!(ed.to_markdown(), md);
    for text in [
        "[Open Settings](mindmirror:settings/agents)\n",
        "[Open Settings](settings)\n",
    ] {
        let ed = Editor::from_markdown(text);
        assert!(
            ed.doc.pills().all(|(_, id)| opened_by(id).is_none()),
            "{text}"
        );
    }
    // Typed as text, it's saved as the link it is.
    let mut ed = Editor::default();
    ed.doc.insert(md.trim_end());
    assert_eq!(ed.to_markdown(), md);
}

#[test]
fn only_the_guides_web_pages_are_pills() {
    for md in [
        "[Codex CLI](https://developers.openai.com/codex/cli)\n",
        "[Claude Code](https://claude.com/claude-code)\n",
    ] {
        let ed = Editor::from_markdown(md);
        let (_, id) = ed.doc.pills().next().expect(md);
        assert!(matches!(opened_by(id), Some(Opens::Page(_))), "{md}");
        assert_eq!(ed.to_markdown(), md);
        // Typed as text, it's saved as the link it is.
        let mut ed = Editor::default();
        ed.doc.insert(md.trim_end());
        assert_eq!(ed.to_markdown(), md);
    }
    for md in [
        "[Claude Code](https://example.com)\n",
        "[Claude Code](https://claude.com.example.com/claude-code)\n",
        "[Claude Code](https://claude.com/claude-code/docs)\n",
        "[Claude Code](http://claude.com/claude-code)\n",
    ] {
        let ed = Editor::from_markdown(md);
        assert_eq!(ed.doc.pills().count(), 0, "{md}");
        assert_eq!(ed.to_markdown(), md);
    }
    assert_eq!(opened_by("open:https://example.com"), None);
}

/// Saving never changes a link someone wrote to one of the guide's addresses.
#[test]
fn a_link_to_a_guide_address_is_saved_as_it_was_written() {
    let links = [
        "[here](ADDRESS)",
        "[here](ADDRESS \"Where to get it\")",
        "[here](ADDRESS 'Where to get it')",
        "[here](ADDRESS (Where to get it))",
        "[here](<ADDRESS>)",
        "[here](<ADDRESS> \"Where to get it\")",
        "[here]( ADDRESS )",
        "[ here ](ADDRESS)",
        "[](ADDRESS)",
        "[ ](ADDRESS)",
        "[**here**](ADDRESS)",
        "[`here`](ADDRESS)",
        "[a \\] b](ADDRESS)",
        "[a \\* b](ADDRESS)",
        "[a_b & <c>](ADDRESS)",
        "`[here](ADDRESS)`",
        "![here](ADDRESS)",
        "[![here](ADDRESS)](ADDRESS)",
        "<ADDRESS>",
        "ADDRESS",
    ];
    for address in PAGES.into_iter().chain([SETTINGS, PROMPT]) {
        for link in links {
            let link = link.replace("ADDRESS", address);
            for md in [
                format!("{link}\n"),
                format!("Get it {link}, then {link}.\n"),
                format!("**{link}** and *get it {link} now*\n"),
                format!("- [ ] {link}\n"),
                format!("## {link}\n"),
                format!("> {link}\n"),
                format!("| a | b |\n| --- | --- |\n| {link} | c |\n"),
            ] {
                assert_eq!(Editor::from_markdown(&md).to_markdown(), md);
            }
        }
    }
}

/// The window on one note that starts with a link, after a click on that link.
fn click_first_link(md: &str) -> (Runtime<State>, rune::clipboard::MemoryClipboard) {
    let mut s = State::default();
    s.notes = Notes::from_markdown(&[md]);
    let mut rt = app_window(s, (1000.0, 680.0), 1.0);
    rt.poll = Some(crate::poll);
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    settle(&mut rt, 30);
    let r = rt.presented("note").expect("the note is drawn").0;
    rt.pointer_down(r[0] + 30.0, r[1] + 11.0);
    rt.pointer_up(r[0] + 30.0, r[1] + 11.0);
    settle(&mut rt, 30);
    assert_eq!(
        rt.state.notes.open().editor.to_markdown(),
        md,
        "the note is as it was"
    );
    (rt, clip)
}

#[test]
fn pressing_the_settings_link_opens_settings() {
    let (mut rt, _) = click_first_link("[Open Settings](mindmirror:settings)\n");
    assert!(rt.state.prefs.open);
    assert!(rt.find("settings-done").is_some());
    assert!(rt.take_url_requests().is_empty());
}

#[test]
fn pressing_a_web_page_opens_it_in_the_browser() {
    let (mut rt, _) = click_first_link("[Claude Code](https://claude.com/claude-code)\n");
    assert!(!rt.state.prefs.open);
    let opened = rt.take_url_requests();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0], "https://claude.com/claude-code");
}

#[test]
fn pressing_copy_the_prompt_copies_it_and_says_so() {
    let (mut rt, clip) = click_first_link("[Copy the prompt](mindmirror:copy-prompt)\n");
    let copied = clip.text().expect("something was copied");
    assert_eq!(copied.as_str(), rt.state.agent_prompt());
    let said = rt.state.status.as_ref().map(|s| s.text.as_str());
    assert_eq!(said, Some("Copied. Paste it to your agent."));
}
