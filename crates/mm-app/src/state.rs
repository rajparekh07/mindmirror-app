//! The window's state: everything the app keeps while it runs, how it starts (from the notes
//! folder, or in memory for scenes and tests), and the short ways to its parts.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use rune::TextEdit;

use crate::SAMPLE;
use crate::answer_style::AnswerStyle;
use crate::ask::Asks;
use crate::editor::Editor;
use crate::editor::attachments::Attachments;
use crate::history::Histories;
use crate::history::view::HistoryView;
use crate::library::Library;
use crate::notes::{NoteId, Notes};
use crate::{
    agent_window, ask, board, card_preview, commands, dates, duplicate, find, folders, mention,
    settings, share, trash_view, unsaved, updates, zoom,
};

/// The environment variable naming the notes folder.
const NOTES_ENV: &str = "MINDMIRROR_NOTES";

/// A few short notes for the `notes` scenes, after the sample note.
pub(super) const MORE_NOTES: [&str; 4] = [
    "Groceries\n\n- [ ] oat milk\n- [ ] coffee beans\n- [x] lemons\n",
    "Ideas for the app\n\nAsk from the line with Cmd+Return, answer as a block under it.\n",
    "Reading list\n\n- The Design of Everyday Things\n- A Pattern Language\n",
    "Untitled thoughts on a very long title that will not fit in the list column\n\n\
     And a second line that is also far too long to fit, so it ends with an ellipsis.\n",
];

pub(crate) struct State {
    /// `Some` forces light or dark (scenes, tests); `None` follows the system.
    pub(super) dark: Option<bool>,
    pub(super) sidebar: bool,
    pub(super) notes: Notes,
    /// Answers in every note, and the way to the agent.
    pub(super) asks: Asks,
    /// The open note's images and attachments: its folder on disk, decoded images, notices.
    pub(super) attachments: Attachments,
    /// Exports and shares from the Share menu, written off the UI thread.
    pub(super) share_jobs: share::Jobs,
    /// Images in agents' cards, loaded off the UI thread once the event loop's waker is known.
    pub(super) card_images: Option<Rc<mm_ui::render::FileImages>>,
    /// The sidebar's search field.
    pub(super) query: TextEdit,
    pub(super) disk: Disk,
    /// A line under the search field when saving needs the user to know something.
    pub(super) status: Option<Status>,
    /// The settings (⌘,) and the agent they choose.
    pub(super) prefs: settings::Prefs,
    /// The agents @mentions offer (agent settings fill it in; see [`mention::Roster`]).
    pub(super) roster: mention::Roster,
    /// The @mention picker's selection.
    pub(super) picker: mention::Picker,
    /// The slash commands' menu: its selection (see [`commands`]).
    pub(super) command_menu: mention::Picker,
    /// The window for the user's own commands (`/custom`), when it's open.
    pub(super) custom: Option<commands::custom::Window>,
    /// The pop-up menu that's open where the window draws its own (see [`crate::desktop`]).
    pub(super) popup: Option<rune::PopupMenuRequest>,
    /// The note's caret line, in window points, as last drawn while the picker showed: where the
    /// agent window opens when an agent is picked (the caret is gone once the window has focus).
    pub(super) picker_caret: std::cell::Cell<Option<[f32; 4]>>,
    /// The formatting capsule shows Aa alone (a narrow window), as last drawn: Aa's menu then
    /// takes the capsule's other buttons.
    pub(super) format_compact: std::cell::Cell<bool>,
    /// The note's caret lines as last drawn, newest last, each with the byte the caret was at:
    /// picking an agent with @ opens its window where the `@` was, which the caret passed
    /// before the `@` was typed (see [`caret_at`]).
    pub(super) drawn_carets: std::cell::RefCell<std::collections::VecDeque<(usize, [f32; 4])>>,
    /// The byte the note's caret was at when the view last ran: what the next caret rect drawn
    /// belongs to.
    pub(super) caret_drawn_for: std::cell::Cell<Option<usize>>,
    /// Files in the notes folder the picker offers, and when they were last read.
    pub(super) files: Vec<mention::Choice>,
    pub(super) files_read: Option<Instant>,
    /// Duplicate Note's copies of files under way.
    pub(super) copies: duplicate::Copies,
    /// While a Finder rename is being followed (it saves, and a save looks for renames).
    pub(super) following_renames: bool,
    /// Every note's history: what the ask flow recorded, and what's waiting to be written.
    pub(super) history: Histories,
    /// The History view, shown in place of the open note.
    pub(super) history_view: Option<HistoryView>,
    /// After a history write failed: when to try again.
    pub(super) history_retry: Option<Instant>,
    /// History files to put on the disk itself.
    pub(super) history_syncs: crate::history::sync::Syncs,
    /// The open note, and since when: once it has been open a moment, its earlier session is
    /// loaded ahead of its first ask ([`State::warm_resume`]). `true` once that was tried.
    pub(super) open_since: Option<(NoteId, Instant, bool)>,
    /// How each note's asks are answered, for the notes whose choice is known: made in this run,
    /// or read from the note's history (see [`crate::answer_style`]).
    pub(super) answer_styles: HashMap<NoteId, AnswerStyle>,
    /// The menu for that is open from the note, which gave up the focus to it.
    pub(super) answer_menu: bool,
    /// Recently Deleted.
    pub(super) trash: trash_view::Trash,
    /// The agent window (right-click in a note), when it's open.
    pub(super) agent_window: Option<agent_window::AgentWindow>,
    /// A follow-up the user picked from an agent's ContextMenu ("Ask {agent}…"): the card it's
    /// on and where to open the agent window, opened at the next poll.
    pub(super) follow_up: Option<(String, (f32, f32))>,
    /// What's typed in the agent window.
    pub(super) agent_text: TextEdit,
    /// The card preview: which answers' previews were closed, and which was asked for.
    pub(super) preview: card_preview::Preview,
    /// The note page's zoom (pinch, ⌘+, ⌘−, ⌘0), the same for every note.
    pub(super) zoom: zoom::Zoom,
    /// Notes that can't be saved in the notes folder (none could be opened, or a file couldn't
    /// be written), kept until they can ([`unsaved`]). `None` for scenes and tests that don't
    /// name a place.
    pub(super) unsaved: Option<mm_store::Unsaved>,
    /// What was last kept for each note, and when that was last looked at.
    pub(super) unsaved_kept: HashMap<NoteId, String>,
    pub(super) unsaved_seen: Option<Instant>,
    /// Notes whose copy is one an earlier launch kept, and its key.
    pub(super) unsaved_keys: HashMap<NoteId, String>,
    /// Something was typed since then in a note that can't be saved now.
    pub(super) unsaved_behind: bool,
    /// Keeping failed, and the status line said so.
    pub(super) unsaved_failed: bool,
    /// Notes whose last save into the open notes folder failed, until one works
    /// ([`State::not_saved`]).
    pub(super) waiting_to_save: HashSet<NoteId>,
    /// This launch's time in milliseconds, so kept notes from two launches never share a name.
    pub(super) launch_ms: u128,
    /// The clock for notes' dates. `None` reads the real time, except in headless renders,
    /// which use [`dates::Clock::scene`] so their pictures don't change by day.
    pub(super) clock: Option<dates::Clock>,
    /// Find in Note (⌘F).
    pub(super) find: find::Find,
    /// Folders of notes, and which one the list shows.
    pub(super) folders: folders::Folders,
    /// There was no settings file when the app started, and no notes folder has opened yet: the
    /// first one gets the setup guide if it's new (see [`crate::guide`]).
    pub(super) first_launch: bool,
    /// The note takes the keys on the next frame: the setup guide was just written, or the app
    /// started again after an update.
    pub(super) focus_note: bool,
    /// A newer version of the app (see [`crate::updates`]).
    pub(super) updates: updates::Updates,
}

/// How long a note stays open before its earlier session is loaded ahead of its first ask.
pub(super) const WARM_RESUME_AFTER: std::time::Duration = std::time::Duration::from_millis(800);

/// How long the picker's list of the notes folder's files is good for before it is read again.
pub(super) const FILES_FRESH_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// How long to wait before writing a history again after a write failed.
pub(super) const HISTORY_RETRY: std::time::Duration = std::time::Duration::from_secs(5);

/// Where notes are kept.
pub(super) enum Disk {
    /// In memory only: scenes, tests, or a folder that couldn't be opened.
    Off,
    /// A folder to open on the first frame. `named` when `$MINDMIRROR_NOTES` (or a test) chose
    /// it rather than the default.
    Closed {
        root: PathBuf,
        named: bool,
    },
    Open(Box<Library>),
}

pub(super) struct Status {
    pub(super) text: String,
    /// Cleared by the next save that works.
    pub(super) clears_on_save: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            dark: None,
            sidebar: true,
            notes: Notes::default(),
            asks: Asks::default(),
            attachments: Attachments::default(),
            share_jobs: share::Jobs::default(),
            card_images: None,
            query: TextEdit::new(""),
            disk: Disk::Off,
            status: None,
            prefs: settings::Prefs::default(),
            roster: mention::Roster::default(),
            picker: mention::Picker::default(),
            command_menu: mention::Picker::default(),
            custom: None,
            popup: None,
            picker_caret: std::cell::Cell::new(None),
            format_compact: std::cell::Cell::new(false),
            drawn_carets: Default::default(),
            caret_drawn_for: std::cell::Cell::new(None),
            files: Vec::new(),
            files_read: None,
            copies: duplicate::Copies::default(),
            following_renames: false,
            history: Histories::default(),
            history_view: None,
            history_retry: None,
            history_syncs: Default::default(),
            open_since: None,
            answer_styles: HashMap::new(),
            answer_menu: false,
            trash: trash_view::Trash::default(),
            agent_window: None,
            follow_up: None,
            agent_text: TextEdit::new(""),
            preview: card_preview::Preview::default(),
            zoom: zoom::Zoom::default(),
            unsaved: None,
            unsaved_kept: HashMap::new(),
            unsaved_seen: None,
            unsaved_keys: HashMap::new(),
            unsaved_behind: false,
            unsaved_failed: false,
            waiting_to_save: HashSet::new(),
            launch_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis()),
            clock: None,
            find: find::Find::default(),
            folders: folders::Folders::default(),
            first_launch: false,
            focus_note: false,
            updates: updates::Updates::default(),
        }
    }
}

impl State {
    /// The window's first state: notes come from the notes folder on the first frame.
    pub(super) fn on_disk() -> State {
        // First, so a panic while the rest starts is logged too. A headless render writes nothing
        // to the home folder.
        if !rune::is_headless() {
            crate::panic_log::install();
        }
        let named = std::env::var_os(NOTES_ENV)
            .filter(|v| !v.is_empty() && !is_scene())
            .map(PathBuf::from);
        let mut prefs = load_prefs();
        // The app itself checks iCloud on the Mac it runs on; scenes and tests never do.
        prefs.probe_icloud = !rune::is_headless();
        prefs.check_added = !rune::is_headless();
        // Notes typed while no folder opens are kept beside the settings file.
        let unsaved = prefs
            .file
            .path()
            .and_then(|p| p.parent())
            .map(|dir| mm_store::Unsaved::new(dir.join(unsaved::FOLDER)));
        let mut s = State::starting(prefs, named, ask::Permissions::from_settings());
        s.unsaved = unsaved;
        s.updates.on = updates::UPDATES && !rune::is_headless();
        if !ask::agents_may_start() {
            // Nothing for an agent that won't run: no session ahead of the first ask, no tool
            // server, and so no skill files in the notes folder.
            s.asks.warm = false;
            s.asks.mcp_auto = false;
        }
        s
    }

    /// The window's first state from `prefs`, with `named` (`$MINDMIRROR_NOTES`) as the notes
    /// folder when given, and the permission cards' `rules`. The end-to-end tests start here with
    /// their own settings, folder and rules, never the user's.
    pub(super) fn starting(
        prefs: settings::Prefs,
        named: Option<PathBuf>,
        rules: ask::Permissions,
    ) -> State {
        let mut s = State {
            first_launch: prefs.file.is_first_run(),
            prefs,
            ..State::default()
        };
        s.prefs.env_folder = named;
        s.prefs.manages_folder = true;
        // $MINDMIRROR_NOTES, then the folder in settings, then ~/mindmirror. Only the default
        // stays closed in headless runs (see `open_disk`).
        let chosen = s.prefs.env_folder.is_some() || s.prefs.settings().notes_folder.is_some();
        match s.prefs.wanted_folder() {
            Some(root) => {
                s.prefs.root = Some(root.clone());
                s.disk = Disk::Closed {
                    root,
                    named: chosen,
                };
            }
            None => s.say("No home folder, so notes aren't being saved.", false),
        }
        if let Some(p) = s.prefs.problem.clone() {
            s.say(p, false);
        }
        s.asks = Asks::new(ask::chosen_link(s.prefs.chosen.clone()));
        s.asks.named = Some(settings::named_link(s.prefs.launches.clone()));
        s.asks.rules = rules;
        // mindmirror's MCP server starts with the first ask.
        s.asks.mcp_auto = true;
        s.asks.warm = true;
        s.keep_supervised();
        s.apply_settings();
        s
    }

    /// Whether the note is on screen, as text or as a whole-note view, so zooming has something
    /// to zoom: not settings, Recently Deleted or the History view.
    pub(super) fn page_zooms(&self) -> bool {
        !self.prefs.open && self.note_shown()
    }

    /// Whether Find in Note has text to look through: a whole-note view covers it.
    pub(super) fn can_find(&self) -> bool {
        !self.prefs.open && self.text_shown()
    }

    /// Whether the note's text is on the page, also with settings open over it.
    pub(super) fn text_shown(&self) -> bool {
        self.note_shown() && board::showing(&self.notes.open().ui).is_none()
    }

    /// Whether the open note is what the page shows, as text or as a board: not Recently
    /// Deleted and not the History view.
    pub(super) fn note_shown(&self) -> bool {
        !self.trash.shown && self.history_view.is_none()
    }

    /// A pinch over the page. It's taken even when nothing zooms, so it doesn't reach anything
    /// under the page.
    pub(super) fn magnify(&mut self, ev: rune::MagnifyEvent) -> bool {
        if self.page_zooms() {
            self.zoom.pinch(&ev);
        }
        true
    }

    /// ⌘+, ⌘− or ⌘0, from a key or the View menu.
    pub(super) fn zoom_command(&mut self, cmd: zoom::Command) {
        if self.page_zooms() {
            self.zoom.run(cmd);
        }
    }

    pub(super) fn say(&mut self, text: impl Into<String>, clears_on_save: bool) {
        self.status = Some(Status {
            text: text.into(),
            clears_on_save,
        });
    }

    /// The clock notes' dates are read with.
    pub(super) fn clock(&self) -> dates::Clock {
        match &self.clock {
            Some(c) => c.clone(),
            None if rune::is_headless() => dates::Clock::scene(),
            None => dates::Clock::live(),
        }
    }
}

pub(super) fn editor_of(s: &mut State) -> &mut Editor {
    &mut s.notes.open_mut().editor
}

pub(super) fn asks_of(s: &mut State) -> (&mut Asks, &mut Editor) {
    (&mut s.asks, &mut s.notes.open_mut().editor)
}

pub(super) fn ui_of(s: &mut State) -> &mut mm_ui::UiState {
    &mut s.notes.open_mut().ui.ui
}

/// Whether this run draws a scene (`--scene`), as scripts/snapshot.sh does. A scene brings all it
/// shows, so the settings and notes folder named in the shell it runs in aren't for it.
fn is_scene() -> bool {
    let names_one = |a: std::ffi::OsString| {
        a.to_str()
            .is_some_and(|a| a == "--scene" || a.starts_with("--scene="))
    };
    rune::is_headless() && std::env::args_os().skip(1).any(names_one)
}

/// Whether `$MINDMIRROR_SETTINGS` names a settings file for this run.
pub(super) fn settings_named() -> bool {
    !is_scene() && std::env::var_os(mm_settings::SETTINGS_ENV).is_some_and(|v| !v.is_empty())
}

/// The settings file: `$MINDMIRROR_SETTINGS`, or the platform's place for it. Headless runs
/// without `$MINDMIRROR_SETTINGS`, and scenes, keep settings in memory, so snapshots never read
/// the user's.
fn load_prefs() -> settings::Prefs {
    let path = if rune::is_headless() && !settings_named() {
        None
    } else {
        mm_settings::default_path()
    };
    match path {
        Some(path) => {
            let (file, problem) = mm_settings::SettingsFile::load(&path, settings::preset());
            settings::Prefs::new(file, problem.map(|p| p.to_string()))
        }
        None => settings::Prefs::default(),
    }
}

pub(super) fn with_notes(s: &mut State) {
    let mut texts = vec![SAMPLE];
    texts.extend(MORE_NOTES);
    s.notes = Notes::from_markdown(&texts);
}

/// Scenes show notes kept in memory: they never read or write the notes folder.
pub(super) fn in_memory(s: &mut State) {
    s.disk = Disk::Off;
}
