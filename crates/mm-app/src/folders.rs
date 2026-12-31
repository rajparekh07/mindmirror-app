//! Folders of notes, as Apple Notes has them, kept as real folders inside the notes folder.
//!
//! The sidebar lists All Notes, Notes (the ones at the top of the notes folder) and each folder,
//! once there is a folder. New Folder (⇧⌘N, File › New Folder, or New Folder… under a row's Move
//! to Folder) names one in a field in that list. Move to Folder, or dragging a note's row onto a
//! folder, moves a note's file, with its assets folder, through mm-store's
//! [`Library::move_to`]; it keeps its id, history and pin. A folder's own menu renames it, or
//! deletes it once asked: its notes go to Recently Deleted (they come back to it), and the
//! folder itself goes when nothing else is left in it. Folders made or removed outside
//! mindmirror show within a few seconds.
//!
//! Links follow a move as they follow a rename. Markdown links are relative to the note that
//! holds them, so:
//! - links in other notes to the moved note, or into its assets folder, are pointed at its new
//!   place, from each note's own folder;
//! - links in the moved note to anything else are written again from its new folder;
//!
//! each as one undoable change in that note, which keeps its date and its place in the list.
//! @mentions of a note name it by id, so they need nothing.

use std::time::{Duration, Instant};

use mm_store::{Moved, link_from, resolve_link};
use rune::{
    El, Icon, Key, KeyEvent, PayloadHoverPhase, PointerPress, PopupItem, PopupMenu, TextEdit,
    TextStyle, Tx, col, el, icon, row, text, text_input,
};

use crate::editor::{Editor, markdown, media};
use crate::mention;
use crate::notes::{NoteDrag, NoteId};
use crate::shell::Chrome;
use crate::{Disk, State};

const ROW: TextStyle = TextStyle::new(13.0, 400.0).lh(17.0);
const COUNT: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const HEADING: TextStyle = TextStyle::new(11.0, 600.0).lh(14.0);

/// The Move to Folder item for a folder: this, then its name.
pub const MOVE_IN: &str = "move-in:";

/// The focus key of the field that names a new folder.
pub const NEW_FIELD: &str = "new-folder-name";
/// The focus key of the field that renames a folder.
pub const RENAME_FIELD: &str = "rename-folder-name";
/// How often the folder list is read again, for folders made or removed outside mindmirror.
pub const READ_EVERY: Duration = Duration::from_secs(3);

static FOLDER_ICON: Icon = Icon {
    name: "mm-folder",
    view: 16.0,
    body: r#"<path d="M2.5 4.5C2.5 3.95 2.95 3.5 3.5 3.5H6.3L7.8 5H12.5C13.05 5 13.5 5.45 13.5 6V11.5C13.5 12.05 13.05 12.5 12.5 12.5H3.5C2.95 12.5 2.5 12.05 2.5 11.5V4.5Z" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" fill="none"/>"#,
};

/// Which notes the list shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Every note, in any folder.
    #[default]
    All,
    /// The notes at the top of the notes folder, in no folder.
    Top,
    /// The notes in one folder.
    In(String),
}

impl View {
    /// Whether a note in `folder` (`None`: at the top) shows in this view.
    pub fn shows(&self, folder: Option<&str>) -> bool {
        match self {
            View::All => true,
            View::Top => folder.is_none(),
            View::In(f) => folder == Some(f.as_str()),
        }
    }

    /// The folder a new note made in this view goes in.
    pub fn folder(&self) -> Option<String> {
        match self {
            View::In(f) => Some(f.clone()),
            _ => None,
        }
    }
}

/// The folders and which one the list shows.
#[derive(Default)]
pub struct Folders {
    /// The folders of notes in the notes folder, sorted by name, as last read.
    pub names: Vec<String>,
    pub view: View,
    /// The new folder's name while it's being typed.
    pub draft: Option<TextEdit>,
    /// The note to move into the new folder once it's made (New Folder… under Move to Folder).
    pub move_after: Option<NoteId>,
    /// The folder being renamed, and its new name as typed.
    pub renaming: Option<(String, TextEdit)>,
    /// The folder whose Delete Folder… is waiting to be confirmed.
    pub confirm_delete: Option<String>,
    /// The row a dragged note is over.
    pub drop_on: Option<View>,
    /// When the folder list was last read.
    pub read_at: Option<Instant>,
}

/// Where `place` (a place in the notes folder, as [`resolve_link`] gives) is after a note moved
/// or was renamed from `old` to `new`: the note itself, or something in its assets folder.
/// `None` when the move doesn't touch it.
pub fn moved_place(place: &str, old: &str, new: &str) -> Option<String> {
    if place == old {
        return Some(new.to_owned());
    }
    let assets = |rel: &str| {
        let stem = rel.rsplit_once('.').map_or(rel, |(stem, _)| stem);
        format!("{stem}{}/", mm_store::ASSETS_SUFFIX)
    };
    place
        .strip_prefix(&assets(old))
        .map(|rest| format!("{}{rest}", assets(new)))
}

/// Where `place` is after the folder `old` became `new`. `None` when it isn't in that folder.
/// The folder's name matches as the Mac's disk finds it, in any case and NFC or NFD spelling
/// (`work/Plan.md` is in `Work`), the same way the store compares names.
pub fn renamed_place(place: &str, old: &str, new: &str) -> Option<String> {
    let (first, rest) = place.split_once('/')?;
    mm_store::same_name(first, old).then(|| format!("{new}/{rest}"))
}

/// Points a note's pills at the new places of things that moved, as one undo step. `from` and
/// `to` are the note's own folder before and after (the same unless it's the note that moved);
/// `map` gives a place's new place, or `None` when it didn't move.
/// - Images and attachments: links are relative to the note, read from `from`, written for `to`.
/// - File mentions: relative to the notes folder.
/// - Kept cards' image paths: relative to the note, and never with `..` (cards refuse it), so a
///   path the card can't write from `to` is left as it was.
///
/// Returns how many pills changed.
pub fn follow_places(
    ed: &mut Editor,
    from: Option<&str>,
    to: Option<&str>,
    map: impl Fn(&str) -> Option<String>,
) -> usize {
    let relink = |link: &str| -> Option<String> {
        let was = resolve_link(from, link)?;
        let at = map(&was).unwrap_or(was);
        (resolve_link(to, link).as_deref() != Some(at.as_str())).then(|| link_from(to, &at))
    };
    ed.retarget_pills(|id| {
        if let Some((kind, target)) = media::parse_id(id) {
            if !media::is_local(target) {
                return None;
            }
            let link = relink(&media::decode_target(target)?)?;
            return Some(media::pill_id(kind, &media::encode_target(&link)));
        }
        if let Some((mention::Kind::File, target)) = mention::parse_id(id) {
            let at = map(&media::decode_target(target)?)?;
            let target = mention::encode_target(std::path::Path::new(&at));
            return Some(mention::pill_id(mention::Kind::File, &target));
        }
        let body = markdown::ui_body(id)?;
        let body = retarget_card(body, |url| {
            if !media::is_local(url) {
                return None; // a web or mail link, not a file beside the note
            }
            relink(url).filter(|l| !l.split('/').any(|seg| seg == ".."))
        })?;
        Some(markdown::ui_id(&body))
    })
}

/// A kept card's A2UI `body` with each image path (a string under a `url` key) that `to` gives
/// a new one for replaced, or `None` when none changed. Each string is replaced where it stands,
/// so other strings with the same text (a Text that reads like the path) and the rest of the
/// body stay byte for byte.
fn retarget_card(body: &str, to: impl Fn(&str) -> Option<String>) -> Option<String> {
    // The body is one JSON value, or one per line; only text that parses is scanned.
    let mut pieces = Vec::new();
    if serde_json::from_str::<serde_json::Value>(body).is_ok() {
        pieces.push((0, body.len()));
    } else {
        let mut at = 0;
        for line in body.split_inclusive('\n') {
            if serde_json::from_str::<serde_json::Value>(line).is_ok() {
                pieces.push((at, at + line.len()));
            }
            at += line.len();
        }
    }
    let mut edits = Vec::new();
    for (a, b) in pieces {
        for (s, e) in url_strings(&body[a..b]) {
            let Ok(url) = serde_json::from_str::<String>(&body[a + s..a + e]) else {
                continue;
            };
            let Some(new) = to(&url) else { continue };
            let Ok(new) = serde_json::to_string(&new) else {
                continue;
            };
            edits.push((a + s, a + e, new));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = body.to_owned();
    for (s, e, new) in edits.into_iter().rev() {
        out.replace_range(s..e, &new);
    }
    Some(out)
}

/// The byte spans (quotes included) of the string values found under a `url` key, at any depth
/// below it, in a piece of valid JSON.
fn url_strings(json: &str) -> Vec<(usize, usize)> {
    // One frame per open object or array: is everything in it under `url`, and (objects) is
    // the next string a key, and the last key read.
    struct Frame {
        under: bool,
        object: bool,
        want_key: bool,
        key_is_url: bool,
    }
    let bytes = json.as_bytes();
    let mut stack: Vec<Frame> = Vec::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                let end = (i + 1).min(bytes.len());
                match stack.last_mut() {
                    Some(f) if f.object && f.want_key => {
                        f.key_is_url = &json[start..end] == "\"url\"";
                        f.want_key = false;
                    }
                    Some(f) if f.under || (f.object && f.key_is_url) => {
                        out.push((start, end));
                    }
                    _ => {}
                }
            }
            c @ (b'{' | b'[') => {
                let under = stack
                    .last()
                    .is_some_and(|f| f.under || (f.object && f.key_is_url));
                stack.push(Frame {
                    under,
                    object: c == b'{',
                    want_key: c == b'{',
                    key_is_url: false,
                });
            }
            b'}' | b']' => {
                stack.pop();
            }
            b',' => {
                if let Some(f) = stack.last_mut()
                    && f.object
                {
                    f.want_key = true;
                    f.key_is_url = false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// A note's place in the notes folder: `name`, or `<folder>/<name>`.
pub fn place(folder: Option<&str>, name: &str) -> String {
    match folder {
        Some(f) => format!("{f}/{name}"),
        None => name.to_owned(),
    }
}

impl State {
    /// Reads the folders again: the ones on disk, and any a saved note is in.
    pub(crate) fn refresh_folders(&mut self) {
        let Disk::Open(lib) = &self.disk else {
            self.folders.names.clear();
            return;
        };
        let names = lib.folders().unwrap_or_default();
        self.show_folders(names);
    }

    /// Shows `names`, read from the disk, as the folder list (see [`State::refresh_folders`]).
    fn show_folders(&mut self, mut names: Vec<String>) {
        // A note with a file is in its folder, whatever the disk read said. A new note's folder
        // only counts once the note has its file there.
        for n in self.notes.iter().filter(|n| n.file.is_some()) {
            if let Some(f) = &n.folder
                && !names.contains(f)
            {
                names.push(f.clone());
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        self.folders.names = names;
        self.folders.read_at = Some(Instant::now());
        // A folder removed outside mindmirror: back to All Notes, and its rename field or
        // delete question goes.
        if let View::In(f) = &self.folders.view
            && !self.folders.names.contains(f)
        {
            self.folders.view = View::All;
        }
        let names = &self.folders.names;
        if self
            .folders
            .renaming
            .as_ref()
            .is_some_and(|(f, _)| !names.contains(f))
        {
            self.folders.renaming = None;
        }
        if self
            .folders
            .confirm_delete
            .as_ref()
            .is_some_and(|f| !names.contains(f))
        {
            self.folders.confirm_delete = None;
        }
    }

    /// Reads the folder list again, at most every [`READ_EVERY`], on a frame the app draws
    /// anyway (the pointer or a key, coming back to the window), so folders made or removed
    /// outside mindmirror show when the user is there to see them. It asks for no wake of its
    /// own, so an idle app stays asleep. True when the list changed.
    pub(crate) fn poll_folders(&mut self, now: Instant) -> bool {
        if !matches!(self.disk, Disk::Open(_)) {
            return false;
        }
        let due = self
            .folders
            .read_at
            .is_none_or(|t| now.saturating_duration_since(t) >= READ_EVERY);
        if due {
            let (before, view) = (self.folders.names.clone(), self.folders.view.clone());
            // Reads the folder list too.
            let renamed = self.adopt_folder_renames();
            if self.folders.view != view {
                self.fit_view();
            }
            renamed || self.folders.names != before || self.folders.view != view
        } else {
            false
        }
    }

    /// Rename Folder…: a field over the folder's row, holding its name.
    pub(crate) fn start_rename_folder(&mut self, name: &str) -> bool {
        if !self.folders.names.iter().any(|f| f == name) {
            return false;
        }
        let mut edit = TextEdit::new(name);
        edit.set_selection(0, name.len());
        self.folders.renaming = Some((name.to_owned(), edit));
        self.folders.confirm_delete = None;
        true
    }

    /// Return in the rename field. True when the folder was renamed (or kept its name).
    pub(crate) fn finish_rename_folder(&mut self) -> bool {
        let Some((old, edit)) = self.folders.renaming.take() else {
            return false;
        };
        let new = edit.text.trim().to_owned();
        if new == old {
            return true;
        }
        if self.rename_folder(&old, &new) {
            true
        } else {
            // Keep the field, so the name can be fixed.
            self.folders.renaming = Some((old, edit));
            false
        }
    }

    /// Esc in the rename field.
    pub(crate) fn cancel_rename_folder(&mut self) {
        self.folders.renaming = None;
    }

    /// Renames folder `old` to `new` on disk. Its notes stay in it; links to them from notes
    /// outside it, file mentions and kept cards follow (see [`follow_places`]), each note as one
    /// undoable change that keeps its date. Links inside the folder are relative, so they need
    /// nothing. True when it was renamed.
    pub(crate) fn rename_folder(&mut self, old: &str, new: &str) -> bool {
        self.leave_note();
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        let made = match lib.rename_folder(old, new) {
            Ok(made) => made,
            Err(e) => {
                let why = match e {
                    mm_store::Error::AlreadyExists(n) => format!("“{n}” is already taken."),
                    mm_store::Error::InvalidName(_) => "that name can't be a folder's.".into(),
                    e => e.to_string(),
                };
                self.say(format!("Couldn't rename “{old}”: {why}"), false);
                return false;
            }
        };
        self.follow_folder_rename(old, &made);
        self.refresh_folders();
        true
    }

    /// After folder `old` became `new` on disk, here or in the Finder: its notes say so, links
    /// and file mentions into it follow (one undoable edit per note, written at once), and its
    /// view follows.
    fn follow_folder_rename(&mut self, old: &str, new: &str) {
        let now = Instant::now();
        let mut touched = Vec::new();
        for n in self.notes.iter_mut() {
            // Notes in the folder keep their relative links; their file mentions, relative to
            // the notes folder, follow like everyone else's.
            let from = n.folder.clone();
            if from.as_deref() == Some(old) {
                n.folder = Some(new.to_owned());
            }
            let to = n.folder.clone();
            let map = |p: &str| renamed_place(p, old, new);
            if follow_places(&mut n.editor, from.as_deref(), to.as_deref(), map) > 0 {
                touched.push(n.id);
            }
        }
        for t in touched {
            self.sync_note(t, now);
            self.keep_place(t);
        }
        if self.folders.view == View::In(old.to_owned()) {
            self.folders.view = View::In(new.to_owned());
        }
        if let Some((f, _)) = &mut self.folders.renaming
            && f == old
        {
            *f = new.to_owned();
        }
        if self.folders.confirm_delete.as_deref() == Some(old) {
            self.folders.confirm_delete = Some(new.to_owned());
        }
        // Written now, as after a move. Last, so a folder list read in the save already finds
        // the view on the new name. Once every note is on disk, the store forgets the rename;
        // until then, the next open follows its links again.
        self.save(now, true);
        if let Disk::Open(lib) = &self.disk
            && lib.next_due().is_none()
        {
            let _ = lib.links_followed(old, new);
        }
    }

    /// Folder renames whose links weren't all written before mindmirror stopped (a crash right
    /// after a rename): followed now, when the folder opens. Following is safe to repeat, since a
    /// link already on the new name doesn't match the old one.
    pub(crate) fn follow_pending_renames(&mut self) {
        let Disk::Open(lib) = &self.disk else {
            return;
        };
        for (old, new) in lib.links_to_follow() {
            self.follow_folder_rename(&old, &new);
        }
    }

    /// Folders renamed in the Finder while mindmirror is open: the store follows each one, so its
    /// notes keep their ids, and the window follows too. The folder list is read again as well.
    /// True when one was found.
    pub(crate) fn adopt_folder_renames(&mut self) -> bool {
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        let Ok((renames, names)) = lib.scan_folders() else {
            self.refresh_folders();
            return false;
        };
        for (old, new) in &renames {
            self.follow_folder_rename(old, new);
        }
        // The list read for the renames: the folder list needs no second read. A folder in view
        // that's gone takes the view back to All Notes, so the list shows where the open note is.
        let view = self.folders.view.clone();
        self.show_folders(names);
        if self.folders.view != view {
            self.fit_view();
        }
        !renames.is_empty()
    }

    /// Delete Folder…: asks first, in the folder list.
    pub(crate) fn ask_delete_folder(&mut self, name: &str) -> bool {
        if !self.folders.names.iter().any(|f| f == name) {
            return false;
        }
        self.folders.renaming = None;
        self.folders.confirm_delete = Some(name.to_owned());
        true
    }

    /// Delete Folder, confirmed: its notes go to Recently Deleted, each as Delete moves a note
    /// (they come back to this folder, made again if needed). Then the folder goes, if nothing
    /// else is left in it. A note that can't be deleted yet stays, and so does the folder. True
    /// when the folder is gone.
    pub(crate) fn delete_folder(&mut self, name: &str) -> bool {
        self.folders.confirm_delete = None;
        let ids: Vec<NoteId> = self
            .notes
            .iter()
            .filter(|n| n.folder.as_deref() == Some(name))
            .map(|n| n.id)
            .collect();
        for id in ids {
            self.delete_note(id);
        }
        let left = self.notes.iter().any(|n| n.folder.as_deref() == Some(name));
        if left {
            // `delete_note` said why.
            self.refresh_folders();
            return false;
        }
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        let gone = match lib.remove_folder(name) {
            Ok(true) => true,
            Ok(false) => {
                self.say(
                    format!(
                        "Its notes are in Recently Deleted, but “{name}” still holds other files, so the folder stays."
                    ),
                    false,
                );
                false
            }
            Err(e) => {
                self.say(format!("Couldn't delete the folder “{name}”: {e}"), false);
                false
            }
        };
        if self.folders.view == View::In(name.to_owned()) && gone {
            self.folders.view = View::All;
        }
        self.refresh_folders();
        self.fit_view();
        gone
    }

    /// A note's row dropped on the row for `view`: the note moves there.
    pub(crate) fn drop_note(&mut self, id: NoteId, view: &View) -> bool {
        self.folders.drop_on = None;
        match view {
            View::All => false,
            View::Top => self.move_note(id, None),
            View::In(f) => self.move_note(id, Some(f.clone())),
        }
    }

    /// Shows the notes in `view`. The open note stays open if the view shows it; otherwise the
    /// view's first note opens, or a new empty note in that folder when it has none.
    pub(crate) fn show_folder(&mut self, view: View) {
        self.leave_note();
        self.trash.shown = false;
        self.folders.view = view;
        self.fit_view();
    }

    /// Makes sure the open note is one the folder view shows (see [`State::show_folder`]).
    pub(crate) fn fit_view(&mut self) {
        let view = self.folders.view.clone();
        if view.shows(self.notes.open().folder.as_deref()) {
            return;
        }
        let first = self
            .notes
            .iter()
            .find(|n| view.shows(n.folder.as_deref()))
            .map(|n| n.id);
        match first {
            Some(id) => {
                self.notes.select(id);
                self.reload_open_if_changed();
            }
            None => self.new_note(),
        }
    }

    /// New Folder: a field for its name in the sidebar's folder list. `then_move` is a note to
    /// move into it once it's made.
    pub(crate) fn start_new_folder(&mut self, then_move: Option<NoteId>) -> bool {
        if !matches!(self.disk, Disk::Open(_)) {
            return false;
        }
        self.sidebar = true;
        self.trash.shown = false;
        self.folders.draft = Some(TextEdit::new("New Folder"));
        if let Some(d) = &mut self.folders.draft {
            let end = d.text.len();
            d.set_selection(0, end);
        }
        self.folders.move_after = then_move;
        true
    }

    /// Return in the new folder's field: makes the folder and shows it (or moves the note that
    /// asked for it there). True when the folder was made.
    pub(crate) fn finish_new_folder(&mut self) -> bool {
        let Some(draft) = self.folders.draft.take() else {
            return false;
        };
        let then_move = self.folders.move_after.take();
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        let name = draft.text.trim().to_owned();
        match lib.create_folder(&name) {
            Ok(made) => {
                self.refresh_folders();
                match then_move {
                    Some(id) => {
                        self.move_note(id, Some(made));
                    }
                    None => self.show_folder(View::In(made)),
                }
                true
            }
            Err(e) => {
                let why = match e {
                    mm_store::Error::AlreadyExists(n) => format!("“{n}” is already taken."),
                    mm_store::Error::InvalidName(_) => "that name can't be a folder's.".into(),
                    e => e.to_string(),
                };
                // Keep the field, so the name can be fixed.
                self.folders.draft = Some(draft);
                self.folders.move_after = then_move;
                self.say(format!("Couldn't make the folder: {why}"), false);
                false
            }
        }
    }

    /// Esc in the new folder's field.
    pub(crate) fn cancel_new_folder(&mut self) {
        self.folders.draft = None;
        self.folders.move_after = None;
    }

    /// Moves note `id` into `to` (`None`: the top of the notes folder), saving it first. Links
    /// follow it (see the module's notes). True when it moved.
    pub(crate) fn move_note(&mut self, id: NoteId, to: Option<String>) -> bool {
        let now = Instant::now();
        self.sync_note(id, now);
        self.sync(now);
        self.save(now, true);
        let Some(note) = self.notes.get_mut(id) else {
            return false;
        };
        if note.folder == to {
            return false;
        }
        let title = note.title();
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        let Some(file) = note.file.clone() else {
            // No file yet: it gets one in the folder when it's first typed in.
            note.folder = to;
            self.fit_view();
            return true;
        };
        match lib.move_to(&file, to.as_deref()) {
            Ok(moved) => {
                self.follow_move(id, &moved, now);
                self.refresh_folders();
                self.fit_view();
                true
            }
            Err(e) => {
                let why = match e {
                    mm_store::Error::Conflict(_) => {
                        "its latest typing isn't saved yet. Try again in a moment.".to_owned()
                    }
                    e => e.to_string(),
                };
                let into = match &to {
                    Some(f) => format!("to “{f}”"),
                    None => "out of its folder".into(),
                };
                self.say(format!("Couldn't move “{title}” {into}: {why}"), false);
                false
            }
        }
    }

    /// After note `id`'s file moved: the note knows its folder, and links in it and to it are
    /// written for the new places, each note as one undoable change.
    fn follow_move(&mut self, id: NoteId, moved: &Moved, now: Instant) {
        let old = moved.old_rel.clone();
        let new = moved.new_rel();
        let from = old.split_once('/').map(|(f, _)| f.to_owned());
        let to = moved.renamed.meta.folder.clone();
        let mut touched = Vec::new();
        for n in self.notes.iter_mut() {
            let map = |p: &str| moved_place(p, &old, &new);
            let changed = if n.id == id {
                n.folder = to.clone();
                // Renamed for a clash: links in its text (not pills) to its assets folder.
                let edits: Vec<_> = moved
                    .renamed
                    .link_edits(&n.editor.doc.text)
                    .into_iter()
                    .map(|e| (e.range, e.replacement))
                    .collect();
                let text = n.editor.replace_ranges(&edits);
                text + follow_places(&mut n.editor, from.as_deref(), to.as_deref(), map)
            } else {
                let f = n.folder.clone();
                follow_places(&mut n.editor, f.as_deref(), f.as_deref(), map)
            };
            if changed > 0 {
                touched.push(n.id);
            }
        }
        for t in touched {
            self.sync_note(t, now);
            self.keep_place(t);
        }
        // Written now, not when autosave gets to them: until then the moved note's links on
        // disk point the wrong way.
        self.save(now, true);
    }
}

/// The row menu's Move to Folder: Notes (the top) and each folder, the note's own left out,
/// then New Folder….
pub fn move_menu(s: &State, id: NoteId) -> Option<PopupMenu> {
    if !matches!(s.disk, Disk::Open(_)) {
        return None;
    }
    let here = s.notes.iter().find(|n| n.id == id)?.folder.clone();
    let mut menu = PopupMenu::new();
    if here.is_some() {
        menu = menu.item(PopupItem::new("move-top", "Notes"));
    }
    for f in &s.folders.names {
        if here.as_ref() != Some(f) {
            // By name, not place in the list: the list can be read again while the menu is open.
            menu = menu.item(PopupItem::new(format!("{MOVE_IN}{f}"), f.clone()));
        }
    }
    Some(
        menu.separator()
            .item(PopupItem::new("move-new", "New Folder…")),
    )
}

/// What a Move to Folder item does. True when `picked` was one.
pub fn pick_move(s: &mut State, id: NoteId, picked: &str, tx: &mut Tx) -> bool {
    match picked {
        "move-top" => {
            s.move_note(id, None);
        }
        "move-new" => {
            if s.start_new_folder(Some(id)) {
                tx.focus(NEW_FIELD, false);
            }
        }
        p => {
            let Some(name) = p.strip_prefix(MOVE_IN) else {
                return false;
            };
            s.move_note(id, Some(name.to_owned()));
        }
    }
    true
}

/// A folder's own menu: Rename Folder…, Delete Folder….
pub fn folder_menu(name: String, at: PointerPress, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("rename-folder", "Rename Folder…"))
        .separator()
        .item(PopupItem::new("delete-folder", "Delete Folder…").destructive(true));
    tx.popup_menu(menu, at, move |s: &mut State, picked, tx| {
        pick_folder_menu(s, &name, picked, tx)
    });
}

/// What a folder's menu does with the item picked.
pub fn pick_folder_menu(s: &mut State, name: &str, picked: Option<&str>, tx: &mut Tx) {
    match picked {
        Some("rename-folder") if s.start_rename_folder(name) => tx.focus(RENAME_FIELD, false),
        Some("delete-folder") if s.ask_delete_folder(name) => {
            tx.focus("delete-folder-cancel", false)
        }
        _ => {}
    }
}

/// New Folder from the keyboard or the menu bar.
pub fn new_folder(s: &mut State, tx: &mut Tx) {
    if s.start_new_folder(None) {
        tx.focus(NEW_FIELD, false);
    }
}

/// The sidebar's folder list, over the notes: All Notes, Notes and each folder, with how many
/// notes each holds. Shown once there's a folder, or while one is being named.
pub fn block(s: &State, c: &Chrome) -> Option<El> {
    if !matches!(s.disk, Disk::Open(_)) || (s.folders.names.is_empty() && s.folders.draft.is_none())
    {
        return None;
    }
    let count = |v: &View| {
        s.notes
            .iter()
            .filter(|n| v.shows(n.folder.as_deref()))
            .filter(|n| n.file.is_some() || !n.editor.doc.text.is_empty())
            .count()
    };
    let item = |key: String, label: &str, view: View| {
        let selected = s.folders.view == view;
        let dropping = s.folders.drop_on.as_ref() == Some(&view);
        let n = count(&view);
        let mut r = row()
            .key(key)
            .role("button")
            .label(format!(
                "{label}, {n} {}",
                if n == 1 { "note" } else { "notes" }
            ))
            .a11y_selected(selected)
            .focusable(true)
            .press_on_return()
            .w_full()
            .px(10.0)
            .py(5.0)
            .gap(8.0)
            .radius(6.0)
            .center_y()
            .on_press({
                let view = view.clone();
                move |s: &mut State, tx: &mut Tx| {
                    s.show_folder(view.clone());
                    tx.focus("list", true);
                }
            })
            .child(icon(&FOLDER_ICON, 15.0).color(c.secondary).a11y_hidden())
            .child(
                text(label.to_owned())
                    .font(ROW)
                    .color(c.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .a11y_hidden(),
            )
            .child(
                text(n.to_string())
                    .font(COUNT)
                    .color(c.secondary)
                    .a11y_hidden(),
            );
        r = if selected || dropping {
            r.fill(c.selected)
        } else {
            r.hover(c.hover).press(c.press)
        };
        // A note's row dropped here moves the note into this folder (or out of every folder,
        // on Notes).
        if view != View::All {
            let (hover, drop) = (view.clone(), view.clone());
            r = r
                .accepts_payload(|_: &State, p| p.is::<NoteDrag>())
                .on_payload_hover(move |s: &mut State, h, _| {
                    s.folders.drop_on = match h.phase() {
                        PayloadHoverPhase::Leave => None,
                        _ => Some(hover.clone()),
                    };
                })
                .on_payload_drop_as(move |s: &mut State, d: &NoteDrag, _, tx| {
                    if s.drop_note(d.0, &drop) {
                        tx.focus("list", true);
                    }
                });
        }
        if let View::In(name) = &view {
            let name = name.clone();
            r = r.on_secondary_press(move |_: &mut State, at, tx: &mut Tx| {
                folder_menu(name.clone(), at, tx)
            });
        }
        r
    };
    let mut list = col()
        .key("folders")
        .role("list")
        .label("Folders")
        .w_full()
        .px(10.0)
        .pb(6.0)
        .gap(1.0)
        .child(
            text("Folders")
                .key("folders-heading")
                .role("heading")
                .font(HEADING)
                .color(c.secondary)
                .px(10.0)
                .pt(2.0)
                .pb(2.0),
        )
        .child(item("folder-all".into(), "All Notes", View::All))
        .child(item("folder-top".into(), "Notes", View::Top));
    for (i, f) in s.folders.names.iter().enumerate() {
        match &s.folders.renaming {
            Some((old, edit)) if old == f => list = list.child(rename_row(edit, c)),
            _ => list = list.child(item(format!("folder-{i}"), f, View::In(f.clone()))),
        }
        if s.folders.confirm_delete.as_ref() == Some(f) {
            list = list.child(confirm_row(s, f, c));
        }
    }
    if let Some(draft) = &s.folders.draft {
        let field = text_input(draft, ROW)
            .key(NEW_FIELD)
            .role("textbox")
            .label("New folder's name")
            .grow(1.0)
            .min_w(0.0)
            .color(c.text)
            .single_line()
            .on_edit(|s: &mut State| match &mut s.folders.draft {
                Some(d) => d,
                // The field only shows while there's a draft; this keeps the closure total.
                None => &mut s.query,
            });
        list = list.child(
            row()
                .key("new-folder")
                .w_full()
                .px(10.0)
                .py(4.0)
                .gap(8.0)
                .radius(6.0)
                .center_y()
                .fill(c.field)
                .on_key_preview(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.mods != rune::Mods::default() {
                        return false;
                    }
                    match ev.key {
                        Key::Enter => {
                            if s.finish_new_folder() {
                                tx.focus("list", true);
                            }
                            true
                        }
                        Key::Escape => {
                            s.cancel_new_folder();
                            tx.focus("list", true);
                            true
                        }
                        _ => false,
                    }
                })
                .child(icon(&FOLDER_ICON, 15.0).color(c.secondary).a11y_hidden())
                .child(field),
        );
    }
    Some(list)
}

/// The field that renames a folder, in place of its row.
fn rename_row(edit: &TextEdit, c: &Chrome) -> El {
    let field = text_input(edit, ROW)
        .key(RENAME_FIELD)
        .role("textbox")
        .label("Folder's new name")
        .grow(1.0)
        .min_w(0.0)
        .color(c.text)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.folders.renaming {
            Some((_, e)) => e,
            // The field only shows while a folder is being renamed; this keeps the closure
            // total.
            None => &mut s.query,
        });
    row()
        .key("rename-folder")
        .w_full()
        .px(10.0)
        .py(4.0)
        .gap(8.0)
        .radius(6.0)
        .center_y()
        .fill(c.field)
        .on_key_preview(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods != rune::Mods::default() {
                return false;
            }
            match ev.key {
                Key::Enter => {
                    if s.finish_rename_folder() {
                        tx.focus("list", true);
                    }
                    true
                }
                Key::Escape => {
                    s.cancel_rename_folder();
                    tx.focus("list", true);
                    true
                }
                _ => false,
            }
        })
        .child(icon(&FOLDER_ICON, 15.0).color(c.secondary).a11y_hidden())
        .child(field)
}

/// Under a folder whose Delete Folder… was picked: what happens, with Cancel and Delete.
fn confirm_row(s: &State, name: &str, c: &Chrome) -> El {
    let n = s
        .notes
        .iter()
        .filter(|n| n.folder.as_deref() == Some(name))
        .filter(|n| n.file.is_some() || !n.editor.doc.text.is_empty())
        .count();
    let what = match n {
        0 => format!("Delete “{name}”?"),
        1 => format!("Delete “{name}”? Its note goes to Recently Deleted."),
        n => format!("Delete “{name}”? Its {n} notes go to Recently Deleted."),
    };
    let button = |key: &'static str, label: &'static str, c: &Chrome| {
        el().key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .px(10.0)
            .py(4.0)
            .radius(6.0)
            .hover(c.hover)
            .press(c.press)
            .child(text(label).font(COUNT).color(c.text))
    };
    let target = name.to_owned();
    col()
        .key("delete-folder-confirm")
        .role("group")
        .label(what.clone())
        .on_key_preview(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key != Key::Escape || ev.mods != rune::Mods::default() {
                return false;
            }
            s.folders.confirm_delete = None;
            tx.focus("list", true);
            true
        })
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .radius(6.0)
        .fill(c.field)
        .child(text(what).font(COUNT).color(c.text).wrap())
        .child(
            row()
                .gap(6.0)
                .justify_end()
                .w_full()
                .child(button("delete-folder-cancel", "Cancel", c).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        s.folders.confirm_delete = None;
                        tx.focus("list", true);
                    },
                ))
                .child(button("delete-folder-ok", "Delete", c).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        s.delete_folder(&target);
                        tx.focus("list", true);
                    },
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_maps_the_note_and_its_assets_and_nothing_else() {
        assert_eq!(
            moved_place("Plan.md", "Plan.md", "Work/Plan.md").as_deref(),
            Some("Work/Plan.md")
        );
        assert_eq!(
            moved_place("Plan.assets/a b.png", "Plan.md", "Work/Plan 2.md").as_deref(),
            Some("Work/Plan 2.assets/a b.png")
        );
        assert_eq!(moved_place("Plans.md", "Plan.md", "Work/Plan.md"), None);
        assert_eq!(
            moved_place("Plan.assetsx/a", "Plan.md", "Work/Plan.md"),
            None
        );
        assert_eq!(moved_place("Other.md", "Plan.md", "Work/Plan.md"), None);
    }

    #[test]
    fn a_folder_rename_maps_its_places_and_nothing_else() {
        assert_eq!(
            renamed_place("Work/Plan.md", "Work", "Projects").as_deref(),
            Some("Projects/Plan.md")
        );
        assert_eq!(
            renamed_place("Work/Plan.assets/a.png", "Work", "Projects").as_deref(),
            Some("Projects/Plan.assets/a.png")
        );
        assert_eq!(renamed_place("Workshop/Plan.md", "Work", "Projects"), None);
        assert_eq!(renamed_place("Work.md", "Work", "Projects"), None);
    }

    #[test]
    fn views_show_their_notes() {
        assert!(View::All.shows(None) && View::All.shows(Some("Work")));
        assert!(View::Top.shows(None) && !View::Top.shows(Some("Work")));
        let work = View::In("Work".into());
        assert!(work.shows(Some("Work")) && !work.shows(None) && !work.shows(Some("Home")));
        assert_eq!(work.folder().as_deref(), Some("Work"));
        assert_eq!(View::Top.folder(), None);
    }
}
