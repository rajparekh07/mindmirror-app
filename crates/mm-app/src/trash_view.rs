//! Delete and Recently Deleted, as Apple Notes does them.
//!
//! Delete (the row's menu, or ⌘⌫ in the list) saves the note, then moves it to the notes
//! folder's trash with mm-store's [`Library::delete`], file, images and history together. The
//! sidebar's Recently Deleted row lists what's there, newest first. A deleted note opens
//! read-only, with Recover (it comes back with its id, images and history) and Delete Forever
//! (asked about first, as it can't be undone).
//!
//! Rows and actions track deleted notes by the store's [`TrashKey`], never by title.

use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use mm_store::TrashKey;
use rune::{
    El, Icon, PointerPress, PopupItem, PopupMenu, ScrollSpec, TextStyle, Tx, col, icon, row, text,
};

use crate::ask::block;
use crate::editor::attach::{Attach, NoFiles};
use crate::editor::attachments::Attachments;
use crate::editor::{self, Editor, Look};
use crate::library::Outcome;
use crate::notes::{NoteId, preview_of, shown_text, title_of};
use crate::shell::Chrome;
use crate::{Disk, State};

const ROW_TITLE: TextStyle = TextStyle::new(13.0, 700.0).lh(17.0);
const ROW_PREVIEW: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const HEADER: TextStyle = TextStyle::new(13.0, 600.0).lh(17.0);
const BANNER: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

/// A trash can: the Recently Deleted row.
pub static TRASH_ICON: Icon = Icon {
    name: "mm-trash",
    view: 16.0,
    body: r#"<path d="M2.75 4.25H13.25" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><path d="M6.25 4.25V3A.75.75 0 0 1 7 2.25H9A.75.75 0 0 1 9.75 3V4.25" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M4 4.25L4.7 12.6A1.25 1.25 0 0 0 5.95 13.75H10.05A1.25 1.25 0 0 0 11.3 12.6L12 4.25" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/>"#,
};
/// A chevron pointing back: from Recently Deleted to the notes.
static BACK_ICON: Icon = Icon {
    name: "mm-back",
    view: 16.0,
    body: r#"<path d="M10 3.5L5.5 8L10 12.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// One note in Recently Deleted.
pub struct Item {
    pub key: TrashKey,
    pub title: String,
    pub preview: String,
    /// Its trash folder: its images' links resolve from here.
    pub folder: PathBuf,
    /// Its text, or `None` when it couldn't be read.
    pub md: Option<String>,
}

/// Recently Deleted: whether the sidebar shows it, what's in it, and the open deleted note.
#[derive(Default)]
pub struct Trash {
    pub shown: bool,
    /// How many notes are in the trash, for the sidebar's row. Read when the folder opens and
    /// after each delete, recover and delete forever.
    pub count: usize,
    pub items: Vec<Item>,
    pub open: usize,
    /// The open deleted note, for showing only: a copy of its text that is never saved.
    pub editor: Editor,
    /// The editor's text as shown, to notice a change to the copy.
    shown_text: String,
    pub attachments: Attachments,
    /// Delete Forever was pressed for the open note: the page asks to be sure.
    pub confirm: bool,
}

impl Trash {
    pub fn open_item(&self) -> Option<&Item> {
        self.items.get(self.open)
    }

    /// Shows item `i` on the page.
    fn show(&mut self, i: usize) {
        self.open = i.min(self.items.len().saturating_sub(1));
        self.confirm = false;
        self.attachments = Attachments::default();
        self.editor = Editor::from_markdown(
            self.open_item()
                .and_then(|it| it.md.as_deref())
                .unwrap_or_default(),
        );
        self.shown_text = self.editor.doc.text.clone();
    }

    /// The page shows the note read-only, but a key or a click on a checkbox could still change
    /// the copy. Put it back if so. True when it did.
    pub fn keep_read_only(&mut self) -> bool {
        if !self.shown || self.editor.doc.text == self.shown_text {
            return false;
        }
        let (focused, confirm, open) = (self.editor.doc.focused, self.confirm, self.open);
        self.show(open);
        self.editor.doc.focused = focused;
        self.confirm = confirm;
        true
    }
}

/// "Today", "Yesterday" or "N days ago", for a note deleted at `deleted`.
pub fn deleted_label(deleted: SystemTime, now: SystemTime) -> String {
    let days = now
        .duration_since(deleted)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0);
    match days {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        n => format!("{n} days ago"),
    }
}

impl State {
    /// Reads how many notes are in Recently Deleted, for the sidebar's row.
    pub(crate) fn refresh_trash_count(&mut self) {
        self.trash.count = match &self.disk {
            Disk::Open(lib) => lib.trashed().map(|t| t.len()).unwrap_or(0),
            _ => 0,
        };
    }

    /// Delete: saves note `id`, then moves it to Recently Deleted. A note with no text and no
    /// file just goes. A note whose typing couldn't be saved stays, and the sidebar says why, so
    /// nothing typed is lost. True when it was deleted.
    pub(crate) fn delete_note(&mut self, id: NoteId) -> bool {
        let now = Instant::now();
        // Save it (and everything else) first, so the trash holds what the window shows.
        self.sync_note(id, now);
        self.sync(now);
        self.save(now, true);
        // Saving can replace the note (a conflicted copy), so look it up again.
        let Some(note) = self.notes.get_mut(id) else {
            return false;
        };
        let title = note.title();
        let empty = note.markdown().trim().is_empty() && note.editor.doc.text.trim().is_empty();
        let in_flight: Vec<String> = self
            .asks
            .anchors(&note.editor)
            .map(|(_, a)| a.to_owned())
            .filter(|a| {
                self.asks
                    .answers
                    .get(a)
                    .is_some_and(|x| x.status.in_flight())
            })
            .collect();
        let file = note.file.clone();
        // Everything that can refuse the delete is checked before anything is stopped.
        let refused = match (&self.disk, &file) {
            (Disk::Open(lib), Some(f)) if lib.is_pending(f) => {
                Some("its latest typing isn't saved yet, so it stays here for now")
            }
            (Disk::Open(_), Some(_)) => None,
            (_, None) if empty => None,
            (Disk::Open(_), None) => Some("it isn't saved yet, so it stays here for now"),
            (_, Some(_) | None) => {
                Some("notes aren't being saved, so it can't go to Recently Deleted")
            }
        };
        if let Some(why) = refused {
            self.say(format!("Couldn't delete “{title}”: {why}."), true);
            return false;
        }
        self.record_history(now);
        if !self.history.pending(id).is_empty() {
            self.say(
                format!(
                    "Couldn't delete “{title}”: its history isn't saved yet, so it stays here for now."
                ),
                true,
            );
            return false;
        }
        // It goes. Answers still coming in for it have nowhere to go: stop them, and write that
        // to its history so the history goes to the trash whole.
        for a in &in_flight {
            self.asks.stop(a);
        }
        let also = if in_flight.is_empty() {
            ""
        } else {
            " Its answers that were still coming in were stopped."
        };
        self.record_history(now);
        if !self.history.pending(id).is_empty() {
            self.say(
                format!(
                    "Couldn't delete “{title}”: its history isn't saved yet, so it stays here for now.{also}"
                ),
                true,
            );
            return false;
        }
        let result = match (&mut self.disk, file) {
            (Disk::Open(lib), Some(file)) => lib.delete(&file).map_err(|e| match e {
                mm_store::Error::Conflict(_) => {
                    "its latest typing isn't saved yet, so it stays here for now".to_owned()
                }
                e => e.to_string(),
            }),
            _ => Ok(()),
        };
        if let Err(why) = result {
            self.say(format!("Couldn't delete “{title}”: {why}.{also}"), true);
            return false;
        }
        if self.history_view.as_ref().is_some_and(|v| v.note == id) {
            self.history_view = None;
        }
        let was_open = id == self.notes.open_id();
        self.notes.remove(id);
        if was_open {
            self.attachments = Attachments::default();
            self.reload_open_if_changed();
        }
        self.refresh_trash_count();
        true
    }

    /// Shows Recently Deleted in the sidebar (or the notes again), saving the open note first.
    pub(crate) fn show_trash(&mut self, shown: bool) {
        if !shown {
            self.trash.shown = false;
            self.trash.confirm = false;
            self.reload_open_if_changed();
            return;
        }
        self.leave_note();
        self.history_view = None;
        self.notes.open_mut().editor.doc.focused = false;
        self.load_trash(0);
        self.trash.shown = true;
    }

    /// Reads Recently Deleted again and shows item `open`.
    fn load_trash(&mut self, open: usize) {
        let now = SystemTime::now();
        let Disk::Open(lib) = &self.disk else {
            self.trash.items.clear();
            self.trash.count = 0;
            self.trash.show(0);
            return;
        };
        let (trashed, problem) = match lib.trashed() {
            Ok(t) => (t, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        let items = trashed
            .into_iter()
            .map(|t| {
                let md = lib.read_trashed(&t.key).ok();
                let shown = md
                    .as_deref()
                    .map(|m| shown_text(&Editor::from_markdown(m).doc));
                let (title, preview) = match &shown {
                    Some(text) => (title_of(text), preview_of(text)),
                    None => (t.title.clone(), "Can't be read".to_owned()),
                };
                Item {
                    preview: format!("{}  {preview}", deleted_label(t.deleted, now)),
                    title,
                    folder: t.path.parent().map(PathBuf::from).unwrap_or_default(),
                    key: t.key,
                    md,
                }
            })
            .collect();
        self.trash.items = items;
        self.trash.count = self.trash.items.len();
        self.trash.show(open);
        if let Some(e) = problem {
            self.say(format!("Couldn't read Recently Deleted: {e}"), false);
        }
    }

    /// Opens deleted note `i` on the page.
    pub(crate) fn select_deleted(&mut self, i: usize) {
        self.trash.show(i);
    }

    /// Recover: the open deleted note goes back in the notes list, with its id, images and
    /// history, and opens. Its links follow if its name was taken and it got a number.
    pub(crate) fn recover(&mut self) -> bool {
        let Some(key) = self.trash.open_item().map(|it| it.key.clone()) else {
            return false;
        };
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        let (file, text, renamed) = match lib.restore(&key) {
            Ok(r) => r,
            Err(e) => {
                let title = self
                    .trash
                    .open_item()
                    .map(|it| it.title.clone())
                    .unwrap_or_default();
                self.load_trash(self.trash.open);
                let still_there = self.trash.items.iter().any(|it| it.key == key);
                if still_there {
                    self.say(format!("Couldn't recover “{title}”: {e}"), false);
                } else {
                    // The files are back but couldn't be read: they show in the list once they
                    // can be (mindmirror reads the folder when it opens).
                    self.say(
                        format!(
                            "“{title}” is back in the notes folder, but couldn't be opened: {e}"
                        ),
                        false,
                    );
                }
                return false;
            }
        };
        let id = self.notes.insert_file(file.clone(), &text);
        // Back in the folder it was deleted from (made again if it's gone).
        let folder = renamed.meta.folder.clone();
        if let Some(note) = self.notes.get_mut(id) {
            note.folder = folder.clone();
        }
        if !self.folders.view.shows(folder.as_deref()) {
            self.folders.view = crate::folders::View::All;
        }
        self.refresh_folders();
        if let (Disk::Open(lib), Some(note)) = (&mut self.disk, self.notes.get_mut(id)) {
            lib.track(&file, note.markdown(), &note.title());
        }
        // Back at its place by when it was last edited, which a delete and recover keep.
        let at = self.file_time(&file);
        self.notes.dated(id, at);
        // A new name means new links to its images: fixed as an undoable edit, then saved.
        let now = Instant::now();
        self.apply(
            Outcome {
                renamed: vec![(file, renamed)],
                ..Outcome::default()
            },
            now,
        );
        self.trash.shown = false;
        self.trash.confirm = false;
        self.notes.select(id);
        self.attachments = Attachments::default();
        self.refresh_trash_count();
        true
    }

    /// Delete Forever, asked first: the page shows a line to be sure.
    pub(crate) fn ask_purge(&mut self) {
        if self.trash.open_item().is_some() {
            self.trash.confirm = true;
        }
    }

    /// Delete Forever, confirmed: the open deleted note, its images and history are gone.
    pub(crate) fn purge(&mut self) -> bool {
        if !self.trash.confirm {
            return false;
        }
        self.trash.confirm = false;
        let Some(key) = self.trash.open_item().map(|it| it.key.clone()) else {
            return false;
        };
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        if let Err(e) = lib.purge(&key) {
            self.say(format!("Couldn't delete the note forever: {e}"), false);
            return false;
        }
        self.load_trash(self.trash.open);
        true
    }
}

/// The row at the bottom of the notes list that opens Recently Deleted.
pub fn footer<S: 'static>(c: &Chrome, count: usize, open: fn(&mut S, bool, &mut Tx)) -> El {
    let label = format!(
        "Recently Deleted, {count} {}",
        if count == 1 { "note" } else { "notes" }
    );
    row()
        .key("recently-deleted")
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .mx(10.0)
        .mb(10.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .hover(c.hover)
        .press(c.press)
        .on_press(move |s: &mut S, tx: &mut Tx| open(s, true, tx))
        .child(icon(&TRASH_ICON, 15.0).color(c.secondary).a11y_hidden())
        .child(
            text("Recently Deleted")
                .font(ROW_PREVIEW)
                .color(c.text)
                .grow(1.0)
                .a11y_hidden(),
        )
        .child(
            text(count.to_string())
                .key("count")
                .font(ROW_PREVIEW)
                .color(c.secondary)
                .a11y_hidden(),
        )
}

/// The row menu for a note: Pin Note (or Unpin Note), Duplicate Note, Move to Folder (on disk),
/// Delete.
pub fn note_menu(s: &mut State, id: NoteId, at: PointerPress, tx: &mut Tx) {
    let pinned = s.notes.iter().any(|n| n.id == id && n.pinned);
    let pin = if pinned {
        PopupItem::new("unpin", "Unpin Note")
    } else {
        PopupItem::new("pin", "Pin Note")
    };
    let mut menu = PopupMenu::new()
        .item(pin)
        .item(PopupItem::new("duplicate", "Duplicate Note"));
    if let Some(moves) = crate::folders::move_menu(s, id) {
        menu = menu.submenu("Move to Folder", moves);
    }
    let menu = menu
        .separator()
        .item(PopupItem::new("delete", "Delete").destructive(true));
    tx.popup_menu(menu, at, move |s: &mut State, picked, tx| {
        pick_note_menu(s, id, picked, tx)
    });
}

/// What the note row's menu does with the item picked.
pub fn pick_note_menu(s: &mut State, id: NoteId, picked: Option<&str>, tx: &mut Tx) {
    match picked {
        Some("delete") if s.delete_note(id) => tx.focus("list", true),
        Some("pin") => {
            s.set_pinned(id, true);
        }
        Some("unpin") => {
            s.set_pinned(id, false);
        }
        Some("duplicate") if s.duplicate_note(id) => tx.focus("note", false),
        Some(p) if p.starts_with("move-") => {
            crate::folders::pick_move(s, id, p, tx);
        }
        _ => {}
    }
}

/// The row menu for a deleted note: Recover, Delete Forever.
fn deleted_menu(i: usize, at: PointerPress, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("recover", "Recover"))
        .separator()
        .item(PopupItem::new("delete-forever", "Delete Forever…").destructive(true));
    tx.popup_menu(menu, at, move |s: &mut State, picked, tx| {
        pick_deleted_menu(s, i, picked, tx)
    });
}

/// What the deleted note row's menu does with the item picked.
pub fn pick_deleted_menu(s: &mut State, i: usize, picked: Option<&str>, tx: &mut Tx) {
    match picked {
        Some("recover") => {
            s.select_deleted(i);
            if s.recover() {
                tx.focus("note", false);
            }
        }
        Some("delete-forever") => {
            s.select_deleted(i);
            s.ask_purge();
        }
        _ => {}
    }
}

/// The sidebar while it shows Recently Deleted: a way back, then the deleted notes.
pub fn sidebar(s: &State, c: &Chrome) -> El {
    let header = col()
        .key("trash-header")
        .mx(12.0)
        .mb(8.0)
        .gap(6.0)
        .child(
            row()
                .key("back-to-notes")
                .role("button")
                .label("Back to notes")
                .focusable(true)
                .press_on_return()
                .px(4.0)
                .py(3.0)
                .gap(2.0)
                .radius(6.0)
                .center_y()
                .hover(c.hover)
                .press(c.press)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.show_trash(false);
                    tx.focus("note", false);
                })
                .child(icon(&BACK_ICON, 14.0).color(c.secondary).a11y_hidden())
                .child(text("Notes").font(ROW_PREVIEW).color(c.secondary)),
        )
        .child(
            text("Recently Deleted")
                .key("trash-title")
                .role("heading")
                .font(HEADER)
                .color(c.text)
                .px(10.0),
        );
    let mut list = col()
        .key("deleted-list")
        .role("listbox")
        .label("Recently Deleted")
        .w_full()
        .px(10.0)
        .pb(10.0)
        .gap(2.0)
        .on_key(|s: &mut State, ev: &rune::KeyEvent, _: &mut Tx| {
            let m = ev.mods;
            let plain = m == rune::Mods::default();
            match ev.key {
                rune::Key::Down if plain => step(s, true),
                rune::Key::Up if plain => step(s, false),
                rune::Key::Backspace if m.primary() && !m.shift && !m.alt => {
                    s.ask_purge();
                    true
                }
                _ => false,
            }
        });
    if s.trash.items.is_empty() {
        list = list.child(
            text("No notes in Recently Deleted")
                .key("trash-empty")
                .font(ROW_PREVIEW)
                .color(c.secondary)
                .wrap()
                .px(10.0)
                .py(16.0),
        );
    }
    for (i, it) in s.trash.items.iter().enumerate() {
        let selected = i == s.trash.open;
        let mut item = col()
            .key(format!("deleted-{i}"))
            .role("option")
            .label(it.title.clone())
            .a11y_selected(selected)
            .focusable(true)
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(2.0)
            .radius(8.0)
            .on_press(move |s: &mut State, _: &mut Tx| s.select_deleted(i))
            .on_secondary_press(move |_: &mut State, at, tx: &mut Tx| deleted_menu(i, at, tx))
            .child(
                text(it.title.clone())
                    .key("title")
                    .font(ROW_TITLE)
                    .color(c.text)
                    .truncate()
                    .a11y_hidden(),
            )
            .child(
                text(it.preview.clone())
                    .key("preview")
                    .font(ROW_PREVIEW)
                    .color(c.secondary)
                    .truncate()
                    .a11y_hidden(),
            );
        item = if selected {
            item.fill(c.selected)
        } else {
            item.hover(c.hover).press(c.press)
        };
        list = list.child(item);
    }
    col()
        .key("trash")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn step(s: &mut State, down: bool) -> bool {
    let n = s.trash.items.len();
    let i = s.trash.open;
    let next = if down { i + 1 } else { i.wrapping_sub(1) };
    if next < n {
        s.select_deleted(next);
        true
    } else {
        false
    }
}

fn trash_editor(s: &mut State) -> &mut Editor {
    &mut s.trash.editor
}

/// What a paste or drop on the deleted note works with: nothing goes in.
fn trash_attach(s: &mut State) -> Attach<'_> {
    Attach {
        ed: &mut s.trash.editor,
        att: &mut s.trash.attachments,
        files: Box::new(NoFiles),
        note: None,
    }
}

/// The page while Recently Deleted is shown: a line saying the note can't be edited, Recover and
/// Delete Forever, and the note itself, read-only.
pub fn page(s: &State, look: &Look, text_w: f32) -> El {
    let Some(it) = s.trash.open_item() else {
        return col().key("trash-page").w_full().child(
            block::quiet(
                "Notes you delete stay here until you delete them forever.",
                look,
            )
            .key("trash-page-empty")
            .pt(24.0),
        );
    };
    let banner = if s.trash.confirm {
        row()
            .key("confirm-delete")
            .role("alert")
            .gap(8.0)
            .center_y()
            .child(
                text(format!(
                    "Delete “{}” forever? Its text, images and history can't be brought back.",
                    it.title
                ))
                .font(BANNER)
                .color(look.text)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
            )
            .child(block::button(
                "delete-forever-confirm".into(),
                "Delete Forever",
                look,
                |s: &mut State| {
                    s.purge();
                },
            ))
            .child(block::button(
                "cancel-delete".into(),
                "Cancel",
                look,
                |s: &mut State| s.trash.confirm = false,
            ))
    } else {
        row()
            .key("trash-banner")
            .role("status")
            .gap(8.0)
            .center_y()
            .child(
                text(match it.md {
                    Some(_) => "Deleted notes can't be edited. Recover this note to edit it.",
                    None => "This deleted note can't be read.",
                })
                .font(BANNER)
                .color(look.secondary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
            )
            .child(block::button(
                "recover".into(),
                "Recover",
                look,
                |s: &mut State| {
                    s.recover();
                },
            ))
            .child(block::button(
                "delete-forever".into(),
                "Delete Forever…",
                look,
                |s: &mut State| s.ask_purge(),
            ))
    };
    let shown = s
        .trash
        .attachments
        .show(&s.trash.editor, Some(&it.folder), text_w);
    let note = editor::page(
        &s.trash.editor,
        look,
        &[],
        &shown,
        trash_editor,
        trash_attach,
    )
    .read_only(true)
    .placeholder("", look.secondary);
    col()
        .key("trash-page")
        .w_full()
        .gap(12.0)
        .child(
            banner
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(8.0)
                .fill(look.secondary.alpha(0.08)),
        )
        .child(note)
}

/// What a Recently Deleted scene shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    /// The notes, with the Recently Deleted row under them.
    Notes,
    /// Recently Deleted open, its newest note on the page.
    Trash,
    /// Delete Forever pressed: the page asks to be sure.
    Confirm,
}

/// The Recently Deleted scenes: a notes folder under the system temp folder with two notes and
/// three deleted ones (one with an image), deleted today, yesterday and 12 days ago.
pub fn scene(s: &mut State, dark: bool, scene: Scene) {
    s.dark = Some(dark);
    let root = crate::scenes_media::temp_folder("trash-scene");
    if let Err(e) = scene_folder(&root) {
        eprintln!("mindmirror: trash scene: {e}");
        return;
    }
    s.disk = Disk::Closed { root, named: true };
    s.open_disk();
    if scene != Scene::Notes {
        s.show_trash(true);
    }
    if scene == Scene::Confirm {
        s.ask_purge();
    }
}

fn scene_folder(root: &std::path::Path) -> Result<(), String> {
    let e = |e: mm_store::Error| e.to_string();
    let mut store = mm_store::Store::open(root).map_err(e)?;
    store
        .create(
            "Groceries",
            "Groceries\n\n- [ ] oat milk\n- [ ] coffee beans\n- [x] lemons\n",
        )
        .map_err(e)?;
    store
        .create(
            "Reading list",
            "Reading list\n\n- The Design of Everyday Things\n",
        )
        .map_err(e)?;
    let day = 86_400_000u64;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let deleted = [
        (
            "Old packing list",
            "Old packing list\n\n- [ ] Passport\n- [ ] Charger\n",
            12 * day,
            false,
        ),
        (
            "Weekend plans",
            "Weekend plans\n\nMarket on Saturday morning, then the museum.\n",
            day,
            false,
        ),
        ("Lisbon photos", "", 0, true),
    ];
    for (title, text, ago, image) in deleted {
        let id = store.create(title, text).map_err(e)?.id;
        if image {
            let sea = store
                .add_asset(
                    &id,
                    "Sea view.png",
                    &crate::scenes_media::landscape_png(1200, 640),
                )
                .map_err(e)?;
            let md = format!(
                "# Lisbon photos\n\nThe view from the hotel on the first evening.\n{}\n",
                sea.image_markdown()
            );
            store.overwrite(&id, &md).map_err(e)?;
        }
        let bin = store.delete(&id).map_err(e)?;
        // Backdate the delete: the trash folder's name holds its time.
        if ago > 0 {
            let older = bin.with_file_name(format!("{id}-{}", now.saturating_sub(ago)));
            std::fs::rename(&bin, older).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
