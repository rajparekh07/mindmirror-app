//! What the settings page does: the app menu's Settings… item, opening and closing the page,
//! saving and applying the settings, moving to another notes folder, and the keys. What the
//! buttons do with agents is in [`super::agents`].

use std::path::PathBuf;

use mm_settings::Access;
use rune::{KeyEvent, Tx};

use super::wording::shown_name;
use crate::State;
use crate::desktop::words;

/// The app menu's Settings… item and the line above it, as in every Mac app: under About, with
/// ⌘, as its key. AppKit hands a menu item's key to the menu before any view, so ⌘, opens settings
/// wherever focus is, even while the note's text has it. Off macOS the app menu isn't shown and
/// ⌘, (Ctrl+,) goes through `on_key` instead.
pub(crate) fn app_menu() -> [rune::MenuItem<State>; 2] {
    let key: rune::Shortcut = "cmd+comma".parse().expect("⌘, is a valid shortcut");
    [
        rune::MenuItem::separator(),
        rune::MenuItem::new(MENU_TITLE, toggle)
            .id(MENU_ID)
            .key_equivalent(key),
    ]
}

/// How often the settings file is looked at for changes made outside mindmirror.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) const MENU_ID: &str = "settings";
pub(crate) const MENU_TITLE: &str = "Settings…";

/// Settings… picked, or ⌘, pressed: opens settings, or closes them when they're open.
pub(crate) fn toggle(s: &mut State, tx: &mut Tx) {
    if s.prefs.open {
        s.close_settings();
    } else {
        s.open_settings();
        tx.focus("settings-done", false);
    }
}

impl State {
    pub(crate) fn open_settings(&mut self) {
        if self.prefs.open {
            return;
        }
        // Save what's typed in the note first: a new folder may replace it.
        let now = std::time::Instant::now();
        self.sync(now);
        self.pick_up_settings(now, true);
        self.prefs.open = true;
        self.check_icloud();
        self.prefs.select(None);
    }

    pub(crate) fn close_settings(&mut self) {
        if !self.prefs.open {
            return;
        }
        self.prefs.commit();
        self.prefs.open = false;
        (self.prefs.selected, self.prefs.adding) = (None, false);
        self.stop_checks();
        self.save_settings();
        self.apply_settings();
    }

    /// Puts to use what something else wrote to the settings file, such as an agent setting itself
    /// up from the guide's prompt: looked for once a second at most while the window is in use,
    /// or `now_please`. Not while settings or the window for the user's own commands are open,
    /// whose fields are about the settings as they were.
    pub(crate) fn pick_up_settings(&mut self, now: std::time::Instant, now_please: bool) -> bool {
        let looked = self.prefs.looked;
        let soon = looked.is_some_and(|t| now.saturating_duration_since(t) < LOOK_EVERY);
        if self.prefs.open || self.custom.is_some() || (soon && !now_please) {
            return false;
        }
        self.prefs.looked = Some(now);
        if !self.prefs.file.pick_up() {
            return false;
        }
        // The page's fields are from the settings before this.
        self.prefs.selected = None;
        self.keep_supervised();
        self.apply_settings();
        true
    }

    /// Only the user gives an agent more access, in Settings or the agent window. After reading
    /// the settings file, at launch or while the window is open, an agent the user set to
    /// Supervised is put back to that when the file says Full access (or says nothing, which means
    /// the same), and the window says so. The other way round is taken as it is.
    pub(crate) fn keep_supervised(&mut self) {
        let mut kept = Vec::new();
        let mut new = Vec::new();
        for a in &mut self.prefs.file.settings.agents {
            let recorded = self.asks.rules.is_supervised(&a.id);
            if a.access == Access::Supervised && !recorded {
                new.push(a.id.clone());
            } else if a.access == Access::Full && recorded {
                a.access = Access::Supervised;
                kept.push(shown_name(a.display_name()));
            }
        }
        for id in new {
            self.record_supervised(&id, true);
        }
        if kept.is_empty() {
            return;
        }
        if self.prefs.file.writable() {
            self.save_settings();
        }
        let stays = if kept.len() == 1 { "stays" } else { "stay" };
        self.say(
            format!(
                "{} {stays} Supervised. You can change that in {}.",
                kept.join(", "),
                words("Settings (⌘,)")
            ),
            false,
        );
    }

    /// Records in the permission rules' file that the user has agent `id` on Supervised, or
    /// doesn't any more.
    pub(crate) fn record_supervised(&mut self, id: &str, on: bool) {
        if let Err(e) = self.asks.rules.set_supervised(id, on) {
            self.prefs.problem = Some(format!("Couldn't save the permissions: {e}."));
        }
    }

    /// Saves the settings file when anything changed, and says what the user should know.
    pub(crate) fn save_settings(&mut self) {
        match self.prefs.file.save() {
            Ok(None) => {}
            Ok(Some(note)) => {
                let t = note.to_string();
                self.prefs.problem = Some(t.clone());
                if !self.prefs.open {
                    self.say(t, false);
                }
            }
            Err(e) => {
                let t = e.to_string();
                self.prefs.problem = Some(t.clone());
                if !self.prefs.open {
                    self.say(t, false);
                }
            }
        }
    }

    /// Puts the settings to use: opens a new notes folder, and has the next ask start the
    /// chosen agent.
    pub(crate) fn apply_settings(&mut self) {
        if self.prefs.manages_folder {
            let want = self.prefs.wanted_folder();
            if want != self.prefs.root {
                self.switch_folder(want);
            }
        }
        if self.prefs.manages_folder {
            // Always allow for edits covers the folder the agent works in.
            self.asks.notes_folder = self.prefs.root.clone();
        }
        let next = self.prefs.relaunch();
        // @mentions offer the agents in settings; links to agents named with @ start again on
        // their next ask.
        let roster = self.prefs.roster();
        self.roster = roster.clone();
        if let Some(next) = next {
            let default = self.prefs.settings().default_agent();
            let (id, name) = match &next {
                Ok(l) => (l.id.clone(), l.name.clone()),
                Err(_) => (
                    default.map(|a| a.id.clone()).unwrap_or_default(),
                    default
                        .map(|a| shown_name(a.display_name()))
                        .unwrap_or_else(|| "The agent".into()),
                ),
            };
            self.asks.restart_agent(&id, &name);
        }
        self.asks.set_roster(&roster);
        self.apply_picks();
    }

    /// Moves to another notes folder: everything typed is saved first, and when a save fails the
    /// folder stays as it was, so nothing typed is lost.
    fn switch_folder(&mut self, root: Option<PathBuf>) {
        let now = std::time::Instant::now();
        self.sync(now);
        self.save(now, true);
        // The notes' history goes to the old folder too, now rather than at the next retry.
        self.history_retry = None;
        self.record_history(now);
        self.history_syncs.finish();
        let history_waits = self.history.unwritten.values().any(|e| !e.is_empty());
        if let crate::Disk::Open(lib) = &self.disk
            && (lib.next_due().is_some() || history_waits)
        {
            self.say(
                "Some notes couldn't be saved, so the notes folder didn't change. \
                 mindmirror will try again.",
                false,
            );
            // Back to the folder in use, so settings show what's true.
            self.prefs.file.settings.notes_folder = self.prefs.root.clone();
            return;
        }
        // No folder could be opened, so notes typed since are only in this window: write them
        // into the new folder before the window lets go of them, or stay as it is.
        if matches!(self.disk, crate::Disk::Off) && self.window_has_text() {
            let written = match &root {
                Some(r) if self.can_write_to(r) => self.write_window_notes(r).ok(),
                _ => None,
            };
            if !written.is_some_and(|w| w.failed.is_empty()) {
                self.say(
                    words(
                        "The notes typed here aren't in a folder yet, and the notes folder can't \
                         be opened, so they stay in this window. Choose another folder in Settings \
                         (⌘,) to save them.",
                    ),
                    false,
                );
                return;
            }
        }
        self.notes = crate::notes::Notes::default();
        // Copies under way belong to the old folder, and the new one's note ids start over.
        let stopped = self.copies.clear();
        self.history_view = None;
        // Recently Deleted belongs to the old folder; the new one reads its own when it opens.
        self.trash = crate::trash_view::Trash::default();
        self.status = None;
        self.prefs.root = root.clone();
        self.disk = match root {
            Some(root) => crate::Disk::Closed { root, named: true },
            None => {
                self.say("No home folder, so notes aren't being saved.", false);
                crate::Disk::Off
            }
        };
        if self.status.is_none() {
            match stopped.as_slice() {
                [] => {}
                [one] => self.say(
                    format!("The copy of “{one}” stopped because the notes folder changed."),
                    false,
                ),
                _ => self.say(
                    "The copies under way stopped because the notes folder changed.",
                    false,
                ),
            }
        }
    }

    pub(super) fn settings_changed(&mut self) {
        self.save_settings();
        self.apply_settings();
    }

    /// A folder picked in the dialog (`None`: back to the default).
    pub(crate) fn set_notes_folder(&mut self, folder: Option<PathBuf>) {
        self.prefs.commit();
        self.prefs.file.settings.notes_folder = folder;
        self.settings_changed();
    }

    /// Every frame: what checks and asks found out about the agents, and, while an agent's page
    /// shows, what's typed in its fields, so the page follows along.
    pub(crate) fn poll_settings(&mut self) -> bool {
        // What's typed first, so a check of an older start command stops at once.
        let typed = self.prefs.open && self.prefs.commit();
        let found = self.poll_health();
        found || typed
    }
}

/// ⌘[ goes back from an agent's page to the list. Esc closes settings from any page, as a press
/// outside the panel does (the panel's own `modal`), and ⌘, opens and closes them.
pub fn keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = ev.mods;
    if !s.prefs.open {
        return false;
    }
    ev.is_command('[') && !m.shift && !m.alt && back(s, tx)
}

/// Back to the list, with the focus on the row the page was opened from.
pub(super) fn back(s: &mut State, tx: &mut Tx) -> bool {
    let row = match (&s.prefs.selected, s.prefs.adding) {
        (Some(id), _) => format!("agent-{id}"),
        (None, true) => "add-custom".into(),
        (None, false) => return false,
    };
    s.settings_back();
    tx.focus(row, false);
    true
}
