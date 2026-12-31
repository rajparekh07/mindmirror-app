//! What every end-to-end test stands on: a world of temporary folders with the fake agent's
//! script in it, the app started in that world the way `main` starts it, and short ways to press,
//! type, wait and read what the agent received.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, Runtime};
use serde_json::{Value, json};

use crate::ask::Status;
use crate::*;

/// How long any one thing may take before a test gives up.
pub(super) const PATIENCE: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------------------------
// The world a test runs in
// ---------------------------------------------------------------------------------------------

/// A binary cargo built beside this test.
pub(super) fn built(name: &str) -> PathBuf {
    let exe = std::env::current_exe().expect("test binary");
    let bin = exe
        .parent()
        .and_then(|deps| deps.parent())
        .map(|d| d.join(name))
        .expect("target folder");
    assert!(
        bin.exists(),
        "run `cargo build --workspace` first: {} is missing",
        bin.display()
    );
    bin
}

/// A temporary folder holding the notes folder, the settings file, the agents' scripts and logs.
/// The MCP socket gets a short folder of its own under /tmp (socket paths are capped near 104
/// bytes on macOS).
pub(super) struct World {
    dir: tempfile::TempDir,
    sockets: PathBuf,
    runs: u32,
    /// Start the agent and a session ahead of the first ask, as the window does. Off in most
    /// tests, which count the agent's sessions.
    pub(super) warm: bool,
    /// Start as on a new install, which has no settings file yet (the world's has the agents).
    pub(super) first_launch: bool,
}

impl World {
    /// A world whose default agent ("Fake agent") follows `script`, with a second agent
    /// ("Second agent", id `second`) following `second`.
    pub(super) fn new(script: Value, second: Value) -> World {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = tempfile::tempdir().expect("temp folder");
        let sockets = PathBuf::from(format!(
            "/tmp/mm-e2e-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&sockets);
        fs::create_dir_all(&sockets).expect("socket folder");
        let w = World {
            dir,
            sockets,
            runs: 0,
            warm: false,
            first_launch: false,
        };
        fs::create_dir(w.notes()).expect("notes folder");
        fs::write(w.path("script.json"), script.to_string()).unwrap();
        fs::write(w.path("second.json"), second.to_string()).unwrap();
        let agent = |id: &str, name: &str, script: &str, log: &str| {
            json!({"id": id, "name": name, "command": built("mm-fake-agent").display().to_string(),
                "args": [], "env": {
                    "MM_FAKE_AGENT_SCRIPT": w.path(script).display().to_string(),
                    "MM_FAKE_AGENT_LOG": w.path(log).display().to_string()}})
        };
        let settings = json!({
            "version": 1,
            "notes_folder": w.notes().display().to_string(),
            "default_agent": "fake",
            "agents": [
                agent("fake", "Fake agent", "script.json", "agent.log"),
                agent("second", "Second agent", "second.json", "second.log"),
            ]
        });
        // Settings live in a folder of their own, as they do on a Mac: the permission rules
        // guard the folder they're read from, so it must not hold the notes folder.
        fs::create_dir(w.path("config")).unwrap();
        fs::write(w.path("config/settings.json"), settings.to_string()).unwrap();
        w
    }

    /// No notes folder yet and a session ahead of the first ask: the window as a new person
    /// gets it.
    pub(super) fn brand_new(&mut self) {
        fs::remove_dir(self.notes()).expect("an empty notes folder");
        self.first_launch = true;
        self.warm = true;
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub(super) fn notes(&self) -> PathBuf {
        self.path("notes")
    }

    pub(super) fn write(&self, name: &str, text: &str) {
        fs::write(self.notes().join(name), text).unwrap();
    }

    pub(super) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.notes().join(name)).unwrap()
    }

    pub(super) fn modified(&self, name: &str) -> SystemTime {
        fs::metadata(self.notes().join(name))
            .and_then(|m| m.modified())
            .unwrap()
    }

    /// The `.md` files in the notes folder, sorted.
    pub(super) fn files(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.notes())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .collect();
        out.sort();
        out
    }

    /// The window, started as `main` starts it but on this world's settings and folder.
    pub(super) fn start(&mut self) -> App {
        self.runs += 1;
        let (file, problem) =
            mm_settings::SettingsFile::load(&self.path("config/settings.json"), settings::preset());
        assert!(problem.is_none(), "settings read cleanly: {problem:?}");
        let mut s = State::starting(
            settings::Prefs::new(file, None),
            Some(self.notes()),
            // Never the user's own rules: a file in the world.
            ask::Permissions::load(self.path("config/permissions.json")),
        );
        s.dark = Some(false);
        s.first_launch = self.first_launch;
        // The window starts its MCP server at the user's socket on the first ask; this one
        // listens in the world, and sessions start `mm-app mcp` as they do from the app.
        s.asks.mcp_auto = false;
        s.asks.warm = self.warm;
        s.asks.mcp = Some(
            agent_ui::Mcp::bind(
                self.sockets.join(format!("run{}/app.sock", self.runs)),
                built("mm-app"),
            )
            .expect("the app's socket"),
        );
        let env = Env {
            system_dark: false,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, (1100.0, 800.0), env);
        rt.poll = Some(poll);
        rt.on_key = Some(on_key);
        rt.set_key_platform(KeyPlatform::Mac);
        let mut app = App { rt };
        app.frames();
        assert!(
            matches!(app.rt.state.disk, Disk::Open(_)),
            "the notes folder opened"
        );
        app
    }

    /// Every JSON line an agent logged (`agent.log` or `second.log`).
    pub(super) fn log_of(&self, name: &str) -> Vec<Value> {
        fs::read_to_string(self.path(name))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// The params of every message the default agent received with `method`.
    pub(super) fn received(&self, method: &str) -> Vec<Value> {
        received(&self.log_of("agent.log"), method)
    }

    /// The skills the default agent found in its folder at the start of each session.
    pub(super) fn skills(&self) -> Vec<Value> {
        let log = self.log_of("agent.log");
        let found = log.iter().filter_map(|l| l.get("skills"));
        found.cloned().collect()
    }

    /// The text blocks of every prompt the default agent received, each prompt joined.
    pub(super) fn prompts(&self) -> Vec<String> {
        prompt_texts(&self.log_of("agent.log"))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.sockets);
    }
}

pub(super) fn received(log: &[Value], method: &str) -> Vec<Value> {
    log.iter()
        .filter(|l| l["in"]["method"] == method)
        .map(|l| l["in"]["params"].clone())
        .collect()
}

pub(super) fn prompt_texts(log: &[Value]) -> Vec<String> {
    received(log, "session/prompt")
        .iter()
        .map(|p| {
            p["prompt"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

/// The window, headless.
pub(super) struct App {
    pub(super) rt: Runtime<State>,
}

impl App {
    /// Every agent set to Supervised, so its requests wait on cards (Full access, the default,
    /// allows them without one).
    pub(super) fn supervise(&mut self) {
        self.rt.update(|s, _| {
            let ids: Vec<String> = s
                .prefs
                .settings()
                .agents
                .iter()
                .map(|a| a.id.clone())
                .collect();
            for id in ids {
                s.set_access(&id, mm_settings::Access::Supervised);
            }
        });
        self.frames();
    }

    pub(super) fn frames(&mut self) {
        self.rt.frame(0.0);
        for _ in 0..8 {
            self.rt.frame(1.0 / 60.0);
        }
    }

    /// Runs frames until `ok` holds.
    pub(super) fn until(&mut self, what: &str, ok: impl Fn(&State) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !ok(&self.rt.state) {
            assert!(
                Instant::now() < deadline,
                "never happened: {what}\nanswers: {:#?}",
                self.rt
                    .state
                    .asks
                    .answers
                    .iter()
                    .map(|(k, a)| (k.clone(), a.status.clone(), a.body.clone()))
                    .collect::<Vec<_>>()
            );
            self.frames();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frames();
    }

    /// Runs frames for a while, for things that must not happen.
    pub(super) fn idle(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.frames();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn has(&self, key: &str) -> bool {
        self.rt.find(key).is_some()
    }

    pub(super) fn click(&mut self, key: &str) {
        assert!(self.has(key), "nothing to click at {key}");
        self.rt.click(key);
        self.frames();
    }

    pub(super) fn key(&mut self, k: Key, mods: Mods) {
        self.rt.key(KeyEvent { key: k, mods });
        self.frames();
    }

    pub(super) fn typ(&mut self, s: &str) {
        for c in s.chars() {
            let k = if c == '\n' {
                Key::Enter
            } else {
                Key::Text(c.to_string())
            };
            self.key(k, Mods::default());
        }
    }

    /// Opens the note titled `title`.
    pub(super) fn open(&mut self, title: &str) {
        let id = self.id_of(title);
        self.rt.update(move |s, _| s.select(id));
        self.frames();
        assert_eq!(self.rt.state.notes.open().title(), title);
    }

    pub(super) fn id_of(&self, title: &str) -> NoteId {
        self.rt
            .state
            .notes
            .iter()
            .find(|n| n.title() == title)
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("no note titled {title}"))
    }

    /// Puts the caret right after `needle` in the open note.
    pub(super) fn caret_after(&mut self, needle: &str) {
        let needle = needle.to_owned();
        self.rt.update(move |s, _| {
            let doc = &mut s.notes.open_mut().editor.doc;
            let at = doc.text.find(&needle).expect("needle in the note") + needle.len();
            doc.focused = true;
            doc.set_caret(at);
        });
        self.frames();
    }

    /// ⌘Return.
    pub(super) fn ask(&mut self) {
        self.key(Key::Enter, cmd());
    }

    /// Asks from the line ending in `needle` and waits for the answer to end; its id.
    pub(super) fn ask_after(&mut self, needle: &str) -> String {
        let before = self.rt.state.asks.answers.len();
        self.caret_after(needle);
        self.ask();
        assert_eq!(
            self.rt.state.asks.answers.len(),
            before + 1,
            "the ask made an answer"
        );
        let id = format!("answer:{}", self.newest());
        self.wait_done(&id);
        id
    }

    /// The number of the newest answer.
    pub(super) fn newest(&self) -> u64 {
        self.rt
            .state
            .asks
            .answers
            .keys()
            .filter_map(|k| k.strip_prefix("answer:")?.parse().ok())
            .max()
            .expect("an answer")
    }

    pub(super) fn wait_done(&mut self, id: &str) {
        let id = id.to_owned();
        self.until(&format!("{id} ends"), |s| {
            s.asks
                .answers
                .get(&id)
                .is_some_and(|a| !matches!(a.status, Status::Waiting | Status::Streaming))
        });
    }

    pub(super) fn answer(&self, id: &str) -> &ask::Answer {
        &self.rt.state.asks.answers[id]
    }

    pub(super) fn md(&self) -> String {
        self.rt.state.notes.open().editor.to_markdown()
    }

    /// Quits as the window does: everything pending is written.
    pub(super) fn quit(mut self) {
        self.rt.state.quit();
    }
}

/// ⌘ on a Mac.
pub(super) fn cmd() -> Mods {
    Mods {
        cmd: true,
        logo: true,
        ..Mods::default()
    }
}

/// A card for `ui_show`: a title, a checkbox bound to `/socks` and a Done button.
pub(super) fn card(surface: &str, slot: Option<&str>) -> Value {
    let mut c = json!({"version": "1.0", "createSurface": {"surfaceId": surface, "components": [
        {"id": "root", "component": "Column", "children": ["title", "socks", "go"]},
        {"id": "title", "component": "Text", "text": "Packing list"},
        {"id": "socks", "component": "CheckBox", "label": "Socks", "value": {"@path": "/socks"}},
        {"id": "go", "component": "Button", "child": "go_label", "variant": "primary",
         "action": {"event": {"name": "done", "context": {"socks": {"@path": "/socks"}}}}},
        {"id": "go_label", "component": "Text", "text": "Done"}
    ], "dataModel": {"socks": false}}});
    if let Some(slot) = slot {
        c["createSurface"]["metadata"] = json!({"extensions": {"mindmirror": {"slot": slot}}});
    }
    c
}

pub(super) fn show(messages: Value) -> Value {
    json!({"mcp": {"tool": "ui_show", "arguments": {"messages": messages}}})
}

pub(super) fn label(app: &App, key: &str) -> String {
    app.rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.label.clone())
        .unwrap_or_else(|| panic!("{key} is on screen"))
}
