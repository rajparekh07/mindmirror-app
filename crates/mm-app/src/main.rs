//! mm-app: the mindmirror window: a notes sidebar you can hide, and the open note's page.
//!
//! `cargo run -p mm-app` opens the window.
//! `target/debug/mm-app --snap empty.png --settle` renders it headless to a PNG.
//! `target/debug/mm-app --tree empty.json --settle` dumps the element tree.
//! Scenes (`--list-scenes`): `light` and `dark` (one empty note), `sample` and `sample-dark` (a
//! note using every v1 format), `notes` and `notes-dark` (several notes), and `hidden` and
//! `hidden-dark` (the sidebar hidden).
//!
//! The `agent-window*` scenes show the agent window a right-click opens.
//! The `ask-*` scenes show an answer block in each of its states, with no agent running. The
//! `cards*` scenes add an agent's cards: inline in the answer, in the margin, and kept.
//! The `board*` scenes show a note an agent turned into a board in the whole-note view: `board`,
//! `board-dark`, `board-text` (back on the text, with the Text and Board switch in the bar) and
//! `board-adding` (a card being typed, and the line where a dragged card would land).
//! `media` and `media-dark` show a note with images, attachment chips, and a missing image and
//! file (written to a temporary notes folder).
//!
//! `mm-app mcp` (shipped as `mindmirror mcp`) runs mindmirror's MCP server on stdio instead of
//! the window; the app starts it for each agent session (see `mm_mcp`).
//!
//! Keys: ⌘N new note, ⌃⌘S show or hide the sidebar, ⌘Return ask an agent from the line you're
//! on, ⇧⌘Return open the agent window for that line (see [`agent_window`]), Esc stop the newest
//! answer still coming in, ⌘Y show or hide the note's history, ⌘, settings (see [`settings`]),
//! ⌘⌫ on a note's row in the list delete it (it goes to Recently Deleted, see [`trash_view`]). Pinch on the trackpad, or ⌘+, ⌘− and ⌘0 (View menu), to zoom
//! the note (see [`zoom`]). Paste or drop images and files into a note. Type @ to mention an
//! agent, another note or a file (see [`mention`]), or / to run a command such as /canvas (see
//! [`commands`]). Right-click in a note's text and pick "Ask
//! {agent}…", or right-click an answer or its cards, for the agent window (see [`agent_window`]).
//!
//! The app updates itself: "Check for Updates…" in its menu, a line in the window when there's a
//! newer version, and a switch in settings (see [`updates`]).
//!
//! Every ask, its answer, the tools the agent used and whether the answer was kept go into the
//! note's history (`.mindmirror/history/<note-id>.jsonl`, see [`history`]), never into the note.
//!
//! Settings are a JSON file (`$MINDMIRROR_SETTINGS`, else the platform's settings folder; see
//! `mm_settings`): the agents, the default one for ⌘Return, and the notes folder.
//!
//! Notes are Markdown files in a folder: `$MINDMIRROR_NOTES` if set, else the folder chosen in
//! settings, else `~/mindmirror`. They
//! load into the sidebar when the window opens and save as you type (see [`library`]). Scenes,
//! tests and headless runs without `$MINDMIRROR_NOTES` keep notes in memory and never touch disk.
//!
//! The window's own code is in [`state`] (what it keeps), [`page`] (how it draws), [`keys`] and
//! [`menus`], [`saving`] (the notes folder), [`asking`] (agents and a note's history) and
//! [`mention_app`] (@mentions). This file starts the app, runs each frame's work, and holds what
//! the list and the bars do: new note, select, pin, duplicate, find.

#![forbid(unsafe_code)]

mod agent_picker;
mod agent_ui;
mod agent_window;
mod ask;
mod asking;
mod board;
mod card_preview;
mod commands;
mod copy_card;
mod dates;
mod desktop;
mod duplicate;
mod editor;
mod faces;
mod find;
mod folders;
mod guide;
mod history;
mod keys;
mod library;
mod licences;
mod logos;
mod mention;
mod mention_app;
mod menus;
mod merge;
mod notes;
mod page;
mod panic_log;
mod proposal;
mod saving;
mod scenes;
// The media scene's picture and temp folder are fixtures for tests and the trash scenes too.
use scenes::media as scenes_media;
mod settings;
mod share;
mod shell;
mod snapshot_compare;
mod state;
mod timing;
mod toolbar;
mod trash_view;
mod unsaved;
mod updates;
mod zoom;

#[cfg(test)]
mod agent_ui_tests;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod canvas_animation_tests;
#[cfg(test)]
mod dates_tests;
#[cfg(test)]
mod disk_tests;
#[cfg(test)]
mod duplicate_tests;
#[cfg(test)]
mod e2e_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod folders_tests;
#[cfg(test)]
mod main_tests;
#[cfg(test)]
mod mention_app_tests;
#[cfg(test)]
mod pins_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod toolbar_tests;
#[cfg(test)]
mod zoom_tests;

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;

use rune::{App, AppSpec, Tx, Waker};

use asking::{auto_keep, keep_answer};
use editor::Editor;
use keys::on_key;
use mention_app::{caret_at, hang_from, look_up, mentioned, refresh_files};
use menus::{edit_menu, file_menu, open_format_menu, zoom_menu};
use notes::NoteId;
use page::view;
use saving::attachments_of;
use shell::Actions;
use state::{Disk, MORE_NOTES, State, editor_of, in_memory, with_notes};

/// A note that uses every v1 format, for the `sample` scenes and tests.
pub const SAMPLE: &str = include_str!("editor/sample.md");

/// The editor's round trip, which saving uses to keep what the editor can't show.
fn canonical(md: &str) -> String {
    Editor::from_markdown(md).to_markdown()
}

impl State {
    fn toggle_sidebar(&mut self) {
        self.sidebar = !self.sidebar;
    }

    fn new_note(&mut self) {
        self.leave_note();
        self.trash.shown = false;
        self.notes.new_note();
        if self.notes.open().file.is_none() {
            // Made in the folder the list shows, as in Notes.
            self.notes.open_mut().folder = self.folders.view.folder();
        }
        if matches!(self.disk, Disk::Open(_)) && self.notes.open().edited.is_none() {
            // Dated now, as Notes files a new note under Today.
            let now = self.clock().wall();
            let id = self.notes.open_id();
            self.notes.edited(id, now);
        }
        self.notes.open_mut().editor.doc.focused = true;
    }

    fn select(&mut self, id: NoteId) {
        if id != self.notes.open_id() {
            self.leave_note();
        }
        if self.notes.select(id) {
            self.reload_open_if_changed();
            self.notes.open_mut().editor.doc.focused = true;
        }
    }

    /// Up and Down in the list, through the notes the search shows.
    fn step(&mut self, down: bool) -> bool {
        let shown = self.shown();
        match self.notes.neighbour(down, shown.as_ref()) {
            Some(id) => {
                if id != self.notes.open_id() {
                    self.leave_note();
                }
                self.notes.select(id);
                self.reload_open_if_changed();
                true
            }
            None => false,
        }
    }

    /// Pins note `id` to the top of the list, or unpins it. A note with a file keeps the pin in
    /// the notes folder; if that can't be saved, the note stays as it was and the window says so.
    fn set_pinned(&mut self, id: NoteId, pinned: bool) -> bool {
        let Some(note) = self.notes.get_mut(id) else {
            return false;
        };
        if note.pinned == pinned {
            return false;
        }
        if let (Disk::Open(lib), Some(file)) = (&mut self.disk, note.file.clone())
            && let Err(e) = lib.set_pinned(&file, pinned)
        {
            let title = note.title();
            let what = if pinned { "pin" } else { "unpin" };
            self.say(format!("Couldn't {what} “{title}”: {e}"), false);
            return false;
        }
        self.notes.set_pinned(id, pinned)
    }

    /// Makes a copy of note `id` at the top of the list and opens it, as Notes' Duplicate Note
    /// does. A note on disk is saved first, then copied with its images and attachments; the
    /// copy's file is named like it, with " 2" added. A note with images or attachments has
    /// them copied off the UI thread, and the copy appears when they're in (see
    /// [`State::poll_copies`]). True when the copy was made or started.
    fn duplicate_note(&mut self, id: NoteId) -> bool {
        let now = Instant::now();
        // Save it first, so the copy holds what the window shows.
        self.sync_note(id, now);
        self.sync(now);
        self.save(now, true);
        let Some(note) = self.notes.iter().find(|n| n.id == id) else {
            return false;
        };
        let title = note.title();
        let md = note.markdown().to_owned();
        let folder = note.folder.clone();
        let plan = match (&self.disk, note.file.clone()) {
            (Disk::Open(lib), Some(file)) => lib.plan_duplicate(&file),
            // An empty note with no file yet: nothing to copy.
            (Disk::Open(_), None) if md.trim().is_empty() => return false,
            (Disk::Open(_), None) => {
                self.say(
                    format!("Couldn't duplicate “{title}”: it isn't saved yet."),
                    false,
                );
                return false;
            }
            // Notes kept in memory: a copy in memory.
            _ => {
                let copy = self.notes.insert(None, &md);
                self.open_copy(copy);
                return true;
            }
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(e) => {
                self.couldnt_duplicate(&title, e);
                return false;
            }
        };
        if plan.assets().is_some() {
            if self.copies.copying(id) {
                self.say(format!("“{title}” is still being copied."), false);
                return false;
            }
            match self.copies.start(id, title.clone(), folder.clone(), plan) {
                Ok(()) => {
                    self.say(format!("Copying “{title}” with its files…"), false);
                    return true;
                }
                // No worker could start: the files are copied here, on this thread.
                Err(plan) => {
                    let copied = plan.assets().map_or(Ok(()), mm_store::AssetCopy::run);
                    return self.finish_copy(&title, folder, plan, copied, true);
                }
            }
        }
        self.finish_copy(&title, folder, plan, Ok(()), true)
    }

    /// Makes a copy once its files are copied, and puts it at the top. `open`: opens it, as
    /// when it was made at once.
    fn finish_copy(
        &mut self,
        title: &str,
        folder: Option<String>,
        plan: mm_store::DuplicatePlan,
        copied: Result<(), mm_store::Error>,
        open: bool,
    ) -> bool {
        let Disk::Open(lib) = &mut self.disk else {
            // The folder isn't open (copies are dropped when it changes, see
            // `Copies::clear`): the staged files are cleared when it next opens.
            return false;
        };
        let (copy, text) = match lib.finish_duplicate(plan, copied) {
            Ok(made) => made,
            Err(e) => {
                self.couldnt_duplicate(title, e);
                return false;
            }
        };
        let nid = self.notes.insert_file(copy.clone(), &text);
        if let Some(n) = self.notes.get_mut(nid) {
            n.folder = folder;
        }
        if let (Disk::Open(lib), Some(n)) = (&mut self.disk, self.notes.get_mut(nid)) {
            lib.track(&copy, n.markdown(), &n.title());
        }
        let wall = self.clock().wall();
        self.notes.edited(nid, wall);
        if open {
            self.open_copy(nid);
        } else {
            self.say(format!("Made a copy of “{title}”."), false);
        }
        true
    }

    fn open_copy(&mut self, copy: NoteId) {
        self.leave_note();
        self.notes.select(copy);
        self.notes.open_mut().editor.doc.focused = true;
    }

    fn couldnt_duplicate(&mut self, title: &str, e: mm_store::Error) {
        let why = match e {
            mm_store::Error::Conflict(_) => {
                "its latest typing isn't saved yet. Try again in a moment.".to_owned()
            }
            e => format!("{e}"),
        };
        self.say(format!("Couldn't duplicate “{title}”: {why}"), false);
    }

    /// Copies whose files are done: each is made and put at the top. It opens when the note it
    /// copies is still the open one, so typing elsewhere meanwhile isn't taken away. True when
    /// one was made or failed.
    fn poll_copies(&mut self) -> bool {
        let done = self.copies.finished();
        let any = !done.is_empty();
        for (p, copied) in done {
            let open = self.notes.open().id == p.source && self.history_view.is_none();
            if self.finish_copy(&p.title, p.folder, p.plan, copied, open) && open {
                self.status = None;
            }
        }
        any
    }

    /// The notes the search shows, or `None` for all of them.
    fn shown(&self) -> Option<HashSet<NoteId>> {
        let found = self.found();
        let view = &self.folders.view;
        if *view == folders::View::All {
            return found;
        }
        Some(
            self.notes
                .iter()
                .filter(|n| view.shows(n.folder.as_deref()))
                .filter(|n| found.as_ref().is_none_or(|f| f.contains(&n.id)))
                .map(|n| n.id)
                .collect(),
        )
    }

    /// The notes the search finds, or `None` for all of them.
    fn found(&self) -> Option<HashSet<NoteId>> {
        let q = self.query.text.trim();
        if q.is_empty() {
            return None;
        }
        Some(match &self.disk {
            Disk::Open(lib) => lib
                .search(q)
                .unwrap_or_default()
                .iter()
                .filter_map(|f| self.notes.by_file(f))
                .collect(),
            _ => {
                // Notes kept in memory: a plain match on the text, ignoring case.
                let q = q.to_lowercase();
                self.notes
                    .iter()
                    .filter(|n| n.markdown().to_lowercase().contains(&q))
                    .map(|n| n.id)
                    .collect()
            }
        })
    }

    /// Every frame: open the folder, pass on edits, write what's due, and ask to be woken for
    /// the next save.
    fn poll(&mut self, tx: &mut Tx) -> bool {
        let now = Instant::now();
        let mut changed = self.open_disk();
        changed |= self.pick_up_settings(now, false);
        if std::mem::take(&mut self.focus_note) && !self.prefs.open && self.text_shown() {
            // As a new note opens ready to type in. The setup guide and a note opened again
            // after an update have their caret already; in any other, typing goes on at the end.
            let editor = &mut self.notes.open_mut().editor;
            if !editor.doc.focused {
                editor.caret_to_end();
            }
            tx.focus("note", false);
        }
        changed |= self.trash.keep_read_only();
        changed |= self.open_linked_note(tx);
        if std::mem::take(&mut self.attachments.open_settings) {
            self.open_settings();
            tx.focus("settings-done", false);
            changed = true;
        }
        if std::mem::take(&mut self.attachments.copy_prompt) {
            tx.copy(self.agent_prompt());
            self.say("Copied. Paste it to your agent.", true);
            changed = true;
        }
        // What was typed in a table cell goes into the note before the note is synced.
        changed |= self.notes.open_mut().editor.sync_cell();
        changed |= self.sync(now);
        changed |= self.record_history(now);
        changed |= self.save(now, false);
        changed |= self.pick_up_from_icloud(now, tx);
        changed |= self.poll_copies();
        changed |= self.poll_folders(now);
        if let Some(t) = self.warm_resume(now) {
            tx.wake_after(t.saturating_duration_since(now));
        }
        if let Disk::Open(lib) = &self.disk
            && let Some(due) = lib.next_due()
        {
            tx.wake_after(due.saturating_duration_since(now));
        }
        if let Some(t) = self.unsaved_due() {
            tx.wake_after(t.saturating_duration_since(now));
        }
        if let Some(t) = self.history_syncs.poll(now) {
            tx.wake_after(t.saturating_duration_since(now));
        }
        if let Some(t) = self.history_retry {
            tx.wake_after(t.saturating_duration_since(now));
        }
        if let Some(t) = self.notes.open().ui.due() {
            tx.wake_after(t.saturating_duration_since(now));
        }
        changed |= self.animate_canvases(now, tx);
        changed
    }

    /// Steps the open note's animating canvases and asks for their next frame. Only while the
    /// window shows: hidden, minimised or covered, nothing animates and nothing wakes for it.
    /// Canvases off screen or resting don't ask either ([`mm_ui::UiState::canvas_frame_due`]).
    fn animate_canvases(&mut self, now: Instant, tx: &mut Tx) -> bool {
        // A drawing that finished rastering in the background needs a frame to show.
        let drawn = self
            .card_images
            .as_ref()
            .is_some_and(|i| i.take_new_drawings());
        if !tx.window_visible() {
            return drawn;
        }
        let ui = &mut self.notes.open_mut().ui.ui;
        let stepped = ui.tick_canvases(now);
        if let Some(t) = ui.canvas_frame_due() {
            tx.wake_after(t.saturating_duration_since(now));
        }
        drawn || stepped
    }

    /// A link to another note was clicked: open that note, or, when the file isn't one of the
    /// notes (a Markdown file in an assets folder), open it with the system's app.
    fn open_linked_note(&mut self, tx: &mut Tx) -> bool {
        let Some(path) = self.attachments.open_note.take() else {
            return false;
        };
        let id = match &self.disk {
            Disk::Open(lib) => lib.file_at(&path).and_then(|f| self.notes.by_file(&f)),
            _ => None,
        };
        match id {
            Some(id) => {
                self.select(id);
                tx.focus("note", false);
                true
            }
            // Not one of the notes (a Markdown file in an assets folder): the same rule as an
            // attachment chip, so something the system would run is only shown in Finder.
            None => {
                if editor::attachments::opens_safely(&path) {
                    let _ = tx.open_path(path);
                } else {
                    let _ = tx.reveal_path(path);
                }
                false
            }
        }
    }

    /// Quitting or closing the window: save everything now.
    fn quit(&mut self) {
        let now = Instant::now();
        // Cards agents are still changing are saved as far as they got, in every note.
        let mut elsewhere = asking::settle_cards(&mut self.notes, now, |_| false);
        self.flush_cards(now);
        self.sync(now);
        for n in self.notes.iter_mut() {
            if self.asks.take_own_lines(&mut n.editor) {
                elsewhere.push(n.id);
            }
        }
        for id in elsewhere {
            self.sync_note(id, now);
        }
        self.history_retry = None;
        self.record_history(now);
        self.history_syncs.finish();
        self.save(now, true);
        self.prefs.commit();
        if let Err(e) = self.prefs.file.save() {
            eprintln!("mindmirror: {e}");
        }
        // Last, since it can take a moment.
        self.quit_updates();
    }

    /// The agent link follows the settings, without touching the notes folder.
    fn apply_agent(&mut self) {
        let manages = std::mem::replace(&mut self.prefs.manages_folder, false);
        self.apply_settings();
        self.prefs.manages_folder = manages;
    }
}

const HISTORY_ACTS: history::view::Acts<State> = history::view::Acts {
    close: |s| s.toggle_history(),
    reopen: |s, key| s.reopen(key),
    toggle: |s, key| {
        if let Some(v) = &mut s.history_view {
            v.toggle(key);
        }
    },
};

/// The formatting toolbar's buttons (see [`toolbar`]).
const TOOLS: toolbar::Tools<State> = toolbar::Tools {
    format: open_format_menu,
    checklist: |s, tx| {
        editor_of(s).toggle_checklist();
        back_to_note(s, tx);
    },
    table: |s, _| {
        // The new table's first cell takes the caret.
        editor_of(s).insert_table();
    },
    attach: |_, tx| {
        let options = rune::FileDialogOptions {
            title: "Attach".into(),
            ..Default::default()
        };
        tx.open_files(options, |s: &mut State, picked, tx| match picked {
            Ok(Some(paths)) => editor::attach_at_caret(s, attachments_of, &paths, tx),
            Ok(None) => back_to_note(s, tx),
            Err(e) => {
                s.attachments.notice = Some(format!("Couldn't open the file dialog: {e}"));
                back_to_note(s, tx);
            }
        });
    },
};

/// The note's text takes the keys again after a toolbar button.
fn back_to_note(s: &mut State, tx: &mut Tx) {
    editor_of(s).doc.focused = true;
    tx.focus("note", false);
}

/// A click on the empty page under the note's text puts the caret at the end of the note, as in
/// Notes. Beside the text, or above it, nothing changes.
fn press_page(_: &mut State, tx: &mut Tx) {
    let Some(at) = tx.press_point() else {
        return;
    };
    tx.read_layout("note", move |s: &mut State, note, tx: &mut Tx| {
        if note.is_some_and(|[_, y, _, h]| at.window_y >= y + h) {
            editor_of(s).caret_to_end();
            back_to_note(s, tx);
        }
    });
}

const ACTIONS: Actions<State> = Actions {
    toggle_sidebar: |s, _| s.toggle_sidebar(),
    new_note: |s, tx| {
        s.new_note();
        tx.focus("note", false);
    },
    select: |s, id, tx| {
        s.select(id);
        tx.focus("note", false);
    },
    // Moving through the list keeps focus in the list, as Notes does.
    step: |s, down, _| s.step(down),
    history: |s, tx| {
        s.toggle_history();
        if s.history_view.is_none() {
            tx.focus("note", false);
        }
    },
    query: |s| &mut s.query,
    delete: |s, id, _| {
        s.delete_note(id);
    },
    row_menu: trash_view::note_menu,
    press_page,
    magnify: |s, ev, _| s.magnify(ev),
    show_trash: |s, shown, tx| {
        s.show_trash(shown);
        if shown {
            tx.focus("deleted-list", true);
        }
    },
};

fn setup(s: &mut State, wake: Waker) {
    s.attachments.set_waker(wake.clone());
    s.copies.set_waker(wake.clone());
    s.share_jobs.set_waker(wake.clone());
    // A Canvas script that finishes loading draws again.
    mm_sandbox::set_waker(wake.clone());
    let images = mm_ui::render::FileImages::new(wake.clone());
    // Headless renders take one frame's picture: canvases raster before it, not after.
    images.wait_for_svgs(rune::is_headless());
    s.card_images = Some(Rc::new(images));
    s.prefs.wake = Some(wake.clone());
    s.updates.set_waker(wake.clone());
    s.asks.set_waker(wake);
}

/// Every frame: answers coming in, images decoded in the background, cards and presses, then
/// notes to save.
fn poll(s: &mut State, _clock: f64, tx: &mut Tx) -> bool {
    let ed = &mut s.notes.open_mut().editor;
    let taken_back = s.asks.after_edit(ed);
    s.asks.hide_left_prompts(ed);
    s.asks.heights.frame(&ed.doc.text, tx);
    refresh_files(s, Instant::now());
    let answers = s.asks.poll();
    let answers = auto_keep(s) || answers;
    let offered = s.keep_offered();
    let images = s.attachments.poll();
    let copied = editor::copy_image::poll(s, |s| &mut s.attachments, tx);
    let cards = s.cards();
    if let Some((card, (x, y))) = s.follow_up.take() {
        agent_window::card_menu(s, &card, rune::PointerPress { x, y }, tx);
    }
    let notes = s.poll(tx);
    let settings = s.poll_settings();
    let shared = share::poll(s, tx);
    let found = poll_find(s, tx);
    let updates = s.poll_updates(Instant::now(), tx);
    updates
        || taken_back
        || answers
        || offered
        || images
        || copied
        || cards
        || notes
        || settings
        || shared
        || found
}

/// Find in Note: keeps the current match with the note's text and the query, and scrolls the
/// page to it when it moved. True when the bar needs drawing again.
fn poll_find(s: &mut State, tx: &mut Tx) -> bool {
    if !s.find.open {
        return false;
    }
    let before = (s.find.current, s.find.scroll);
    let open = s.notes.open();
    let found = s.find.sync(open.id, &open.editor.doc);
    let scroll = std::mem::take(&mut s.find.scroll);
    if scroll && !found.is_empty() {
        tx.scroll_center_highlight_unless_visible_in("page-scroll", "note", find::CURRENT);
    }
    before != (s.find.current, scroll)
}

/// What the find bar's controls do.
const FIND_ACTS: find::Acts<State> = find::Acts {
    query: |s| &mut s.find.query,
    step: |s, forward, _| {
        let n = s.find.found(&s.notes.open().editor.doc).len();
        s.find.step(forward, n);
    },
    close: |s, tx| close_find(s, tx),
};

/// Closes the find bar and goes back to the note with the current match selected, as Notes does.
fn close_find(s: &mut State, tx: &mut Tx) {
    let found = s.find.found(&s.notes.open().editor.doc);
    let current = s.find.current_of(&found);
    s.find.hide();
    let note = s.notes.open_mut();
    if let Some(r) = current {
        note.editor.doc.set_selection(r.start, r.end);
    }
    note.editor.doc.focused = true;
    tx.focus("note", false);
}

/// Opens the find bar over the note, with its field focused.
fn open_find(s: &mut State, tx: &mut Tx) {
    s.find.show();
    s.find.query.focused = true;
    tx.focus("find-query", tx.by_keys());
}

/// The bar above the list and the page is the window's titlebar: macOS centres its traffic lights
/// in it, on the same line as the bar's buttons, as in Notes. Without it AppKit keeps them in its
/// standard 28 pt band, above the buttons.
fn titlebar() -> rune::Titlebar {
    rune::Titlebar::new(shell::BAR_H)
}

fn main() {
    // A Canvas script's helper: the same binary, started with mm-sandbox's flag. It serves one
    // script over stdin and stdout, and the app kills it when a call runs over.
    if mm_sandbox::run_worker_if_asked() {
        return;
    }
    match std::env::current_exe() {
        Ok(exe) => mm_sandbox::use_helper_process(exe),
        // A thread couldn't stop a stuck script, so with no helper, drawings run no scripts.
        Err(e) => mm_sandbox::refuse_scripts(format!("mindmirror can't find itself ({e})")),
    }
    // `mindmirror mcp`: the MCP server handed to agents. No window, nothing but MCP on stdout.
    if std::env::args_os().nth(1).is_some_and(|a| a == "mcp") {
        std::process::exit(mm_mcp::run_stdio_from_env());
    }
    // `mindmirror compare-snapshots REF OUT`: scripts/snapshot.sh's check of the renders
    // against the references. No window.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "compare-snapshots") {
        std::process::exit(snapshot_compare::run(&args[1..]));
    }
    // `mindmirror check-release DIR VERSION`: scripts/release-mac.sh's check that people on
    // VERSION can update to the release in DIR. No window.
    if args.first().is_some_and(|a| a == "check-release") {
        std::process::exit(updates::check_release(&args[1..]));
    }
    // Started with a session token but without `mcp`: a launch meant for the MCP server. Don't
    // open a second window where an agent expects MCP on stdout.
    if std::env::var_os(mm_mcp::TOKEN_ENV).is_some() {
        eprintln!(
            "mindmirror: {} is set, so this was meant to run `mindmirror mcp`; not opening a window.",
            mm_mcp::TOKEN_ENV
        );
        std::process::exit(2);
    }
    let spec = AppSpec::<State> {
        scenes: scenes::ALL,
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((520.0, 360.0)),
        ..AppSpec::new("mindmirror", (1000.0, 680.0), State::on_disk, view)
    };
    let mut app = App::new(spec).titlebar(titlebar());
    for item in (updates::UPDATES.then(updates::app_menu))
        .into_iter()
        .chain([licences::app_menu()])
        .chain(settings::app_menu())
        .chain(file_menu())
        .chain(edit_menu())
        .chain(zoom_menu())
    {
        app = app.menu_item(item);
    }
    // Asked for only where the system has no pop-up menus of its own: on Linux.
    app = app.on_popup_menu(desktop::popup).app_id(desktop::APP_ID);
    app.on_quit(|s, _| s.quit()).on_close(|s, _| s.quit()).run();
}
