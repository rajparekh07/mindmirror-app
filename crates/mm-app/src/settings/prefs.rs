//! [`Prefs`]: the settings file with the page's fields and what the app is using now.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use mm_settings::{Settings, SettingsFile};

use super::agents::Checked;
use super::fields::{Fields, face};
use super::launch::{Launches, launch, launches, preset};
use super::wording::home;
use crate::ask::{Chosen, Launch};

/// The settings, the page's fields, and what the app is using now.
pub struct Prefs {
    pub file: SettingsFile,
    /// The settings page is showing.
    pub open: bool,
    /// The agent whose page is open; `None` for the list.
    pub selected: Option<String>,
    /// What's typed about that agent.
    pub fields: Fields,
    /// Its start command's fields show.
    pub editing: bool,
    /// Its Remove button was pressed, and asks once more.
    pub removing: bool,
    /// The page for adding a custom agent is open, in place of the list.
    pub adding: bool,
    /// What's typed about that agent, kept while settings are used for something else.
    pub draft: Fields,
    pub draft_check: Option<Checked>,
    /// What the agent itself said about its trouble shows, on the page that's open.
    pub said: bool,
    /// Each agent's last check, by id (see [`super::agents`]).
    pub checks: HashMap<String, Checked>,
    /// Check a ready-made agent as it's added. Only the app itself does: scenes and tests start
    /// agents only where they say so.
    pub check_added: bool,
    /// Wakes the window when a check finds something.
    pub wake: Option<rune::Waker>,
    /// Something about the settings file to tell the user.
    pub problem: Option<String>,
    /// What the next ask starts; shared with the agent link.
    pub chosen: Chosen,
    /// What each agent starts as, by id, for asks that name an agent with @.
    pub launches: Launches,
    /// `$MINDMIRROR_NOTES`, which beats the folder in settings for this launch.
    pub env_folder: Option<PathBuf>,
    /// The notes folder in use. `None` with notes kept in memory.
    pub root: Option<PathBuf>,
    /// The app reads and writes the notes folder, so a new one in settings opens it. Off for
    /// scenes and tests that keep notes in memory.
    pub manages_folder: bool,
    /// Whether this Mac can keep the notes in iCloud Drive, as last checked.
    pub icloud: mm_icloud::Status,
    /// Check iCloud when settings open. Only the app itself does: scenes and tests set
    /// [`Prefs::icloud`] themselves, so they never read the Mac they run on.
    pub probe_icloud: bool,
    /// What the last iCloud sync did, shown under its row.
    pub icloud_note: Option<String>,
    /// When notes were last picked up from iCloud Drive.
    pub icloud_seen: Option<std::time::Instant>,
    /// When the settings file was last looked at for changes made outside mindmirror.
    pub looked: Option<std::time::Instant>,
    /// The home folder, which says where iCloud Drive is. Tests point it at a temp folder.
    pub home: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs::new(SettingsFile::in_memory(Settings::first_run(preset())), None)
    }
}

impl Prefs {
    /// Where this Mac keeps its own copy of the id registry of the notes folder at `root` (see
    /// `Store::open_remembering`): beside the settings file, one file per folder. `None` when
    /// settings aren't kept in a file.
    pub fn registry_cache(&self, root: &std::path::Path) -> Option<PathBuf> {
        let dir = self.file.path()?.parent()?;
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        // FNV-1a: the same folder always gets the same file, on every launch.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in root.to_string_lossy().bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Some(dir.join("folders").join(format!("{hash:016x}.json")))
    }

    pub fn new(file: SettingsFile, problem: Option<String>) -> Prefs {
        let chosen = Arc::new(Mutex::new(launch(&file.settings, None)));
        Prefs {
            launches: Arc::new(Mutex::new(launches(&file.settings, None))),
            file,
            open: false,
            selected: None,
            fields: Fields::default(),
            editing: false,
            removing: false,
            adding: false,
            draft: Fields::default(),
            draft_check: None,
            said: false,
            checks: HashMap::new(),
            check_added: false,
            wake: None,
            problem,
            chosen,
            env_folder: None,
            root: None,
            manages_folder: false,
            icloud: mm_icloud::Status::Unsupported,
            probe_icloud: false,
            icloud_note: None,
            icloud_seen: None,
            looked: None,
            home: home(),
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.file.settings
    }

    /// The folder settings ask for: `$MINDMIRROR_NOTES`, else the one chosen in settings, else
    /// `~/mindmirror`.
    pub fn wanted_folder(&self) -> Option<PathBuf> {
        self.env_folder
            .clone()
            .or_else(|| self.file.settings.notes_folder.clone())
            .or_else(mm_store::default_root)
    }

    /// Opens agent `id`'s page (`None`: the list), after keeping what was typed on the last one.
    pub fn select(&mut self, id: Option<String>) {
        self.commit();
        let agent = id.as_deref().and_then(|id| self.file.settings.agent(id));
        self.fields = agent.map(Fields::of).unwrap_or_default();
        self.selected = agent.map(|a| a.id.clone());
        (self.editing, self.removing, self.adding) = (false, false, false);
        self.said = false;
    }

    /// Writes the fields into the selected agent (see [`Fields::write`]). Returns whether the
    /// agent or what the page says about it changed.
    pub fn commit(&mut self) -> bool {
        let Some(a) = self
            .selected
            .as_deref()
            .and_then(|id| self.file.settings.agent_mut(id))
        else {
            return false;
        };
        self.fields.write(a)
    }

    /// An agent is being checked, tested or signed in to from settings.
    pub fn checking(&self) -> bool {
        let running = |c: &Checked| c.check.running();
        self.checks.values().any(running) || self.draft_check.as_ref().is_some_and(running)
    }

    /// The agents @mentions offer, and the default.
    pub fn roster(&self) -> crate::mention::Roster {
        let s = self.settings();
        crate::mention::Roster {
            agents: s
                .agents
                .iter()
                .map(|a| {
                    let f = face(a);
                    crate::mention::RosterAgent {
                        id: a.id.clone(),
                        logo: f.logo,
                        name: f.name,
                        emoji: f.emoji,
                    }
                })
                .collect(),
            default: s.default_agent().map(|a| a.id.clone()).unwrap_or_default(),
        }
    }

    /// The agent link's [`Launch`] for these settings. Returns the new one when it changed.
    pub fn relaunch(&mut self) -> Option<Result<Launch, String>> {
        *self.launches.lock().unwrap_or_else(PoisonError::into_inner) =
            launches(&self.file.settings, self.root.as_deref());
        let next = launch(&self.file.settings, self.root.as_deref());
        let mut cur = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        if *cur == next {
            return None;
        }
        *cur = next.clone();
        Some(next)
    }
}
