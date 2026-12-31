//! The notes the window shows: a list that always has at least one note, and which one is open.
//!
//! Each note has an id for this run of the app (the sidebar row's key) and, once it has a file,
//! the store's id for that file ([`FileId`]). The window finds a note's file by that id only,
//! never by title or path. A note typed in the window gets its file on its first edit.

use std::collections::HashSet;
use std::time::{Instant, SystemTime};

use mm_store::NoteId as FileId;

use crate::agent_ui::NoteUi;
use crate::editor::markdown::{Doc, UI_MARK};
use crate::editor::media;
use crate::editor::{Editor, TASK_DONE, TASK_OPEN};
use rune::TextEdit;

/// The pill sentinel Rune uses for a pill with no text of its own (later answers and images).
const PILL: char = '\u{FFFC}';

/// Characters that stand in the text for something drawn, never shown in a title or preview:
/// the pill sentinel, a task's checkbox, a kept card's mark and a table's.
fn drawn(c: char) -> bool {
    c == PILL
        || TASK_OPEN.starts_with(c)
        || TASK_DONE.starts_with(c)
        || UI_MARK.starts_with(c)
        || crate::editor::table::TABLE_MARK.starts_with(c)
}

/// How many characters of the second line the sidebar keeps for a preview.
const PREVIEW_CHARS: usize = 120;

/// A note's identity for this run of the app: stable while notes are added and reordered, so the
/// sidebar's rows keep their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteId(u64);

impl NoteId {
    /// The id as the sidebar row's key part, `note-<n>`.
    pub fn key(self) -> String {
        format!("note-{}", self.0)
    }
}

/// What a note's row carries while it's dragged: the note, for a folder to take.
#[derive(Clone, Copy, Debug)]
pub struct NoteDrag(pub NoteId);

pub struct Note {
    pub id: NoteId,
    /// The note's file, once it has one.
    pub file: Option<FileId>,
    pub editor: Editor,
    /// Cards agents showed in this note, and the kept ones its text holds.
    pub ui: NoteUi,
    /// The editor's content as of the last [`Note::touch`], to tell edits apart cheaply.
    seen: Doc,
    /// The editor's Markdown as of the last [`Note::markdown_now`].
    markdown: String,
    /// When the content last changed, if [`Note::markdown`] doesn't show that change yet.
    /// Writing a long note's Markdown takes a while, so it waits until a save needs it.
    edited_at: Option<Instant>,
    /// When the note was last edited, as the list's groups and the page's date line show it:
    /// its file's modified time when loaded, then the time of each edit. `None` for notes kept
    /// in memory, which show no date.
    pub edited: Option<SystemTime>,
    /// Pinned to the top of the list, under "Pinned".
    pub pinned: bool,
    /// The note's Markdown after an edit that wasn't the user's (links pointed at a renamed
    /// note): when exactly this is handed over to be saved, the note keeps its date and place.
    pub keep_place: Option<String>,
    /// The folder of notes it's in, inside the notes folder; `None` at the top. A note without
    /// a file yet gets its file there.
    pub folder: Option<String>,
}

impl Note {
    fn new(id: NoteId, file: Option<FileId>, editor: Editor) -> Note {
        let seen = Doc::from_edit(&editor.doc);
        let markdown = editor.to_markdown();
        Note {
            id,
            file,
            editor,
            ui: NoteUi::new(),
            seen,
            markdown,
            edited_at: None,
            edited: None,
            pinned: false,
            keep_place: None,
            folder: None,
        }
    }

    /// The editor's Markdown as last worked out: for a note just loaded, its file's text as the
    /// editor writes it. May be behind the editor until [`Note::markdown_now`].
    pub fn markdown(&self) -> &str {
        &self.markdown
    }

    /// Notes whether the content changed since the last call, at `now`. Moving the caret or
    /// selecting changes nothing.
    pub fn touch(&mut self, now: Instant) -> bool {
        let doc = Doc::from_edit(&self.editor.doc);
        if doc == self.seen {
            return false;
        }
        self.seen = doc;
        self.edited_at = Some(now);
        true
    }

    /// The editor's Markdown and when it was last edited, if it changed since it was last
    /// [handed over](Note::handed_over). It stays offered until then, so a hand-off that fails
    /// is tried again on the next save, not only after the next keystroke.
    pub fn markdown_now(&mut self) -> Option<(String, Instant)> {
        let at = self.edited_at?;
        // As `Editor::to_markdown`: answer anchors aren't note text.
        let md = crate::editor::markdown::doc_to_markdown(&self.seen, &|id, _| {
            crate::ask::is_answer(id).then(String::new)
        });
        if md == self.markdown {
            self.edited_at = None;
            return None;
        }
        Some((md, at))
    }

    /// `md`, from [`Note::markdown_now`], was taken (saved, queued or indexed).
    pub fn handed_over(&mut self, md: String) {
        self.markdown = md;
        self.edited_at = None;
    }

    /// Shows `md` in place of the note's text (its file changed outside mindmirror). The undo
    /// history starts over, and the editor keeps its focus.
    pub fn replace(&mut self, md: &str) {
        let focused = self.editor.doc.focused;
        let file = self.file.take();
        let (edited, pinned) = (self.edited, self.pinned);
        *self = Note::new(self.id, file, Editor::from_markdown(md));
        self.editor.doc.focused = focused;
        self.edited = edited;
        self.pinned = pinned;
    }

    /// The first line with text, as Notes titles a note; "New Note" while there is none.
    pub fn title(&self) -> String {
        title_of(&shown_text(&self.editor.doc))
    }

    /// The next line with text after the title, cut to a sidebar line; "No additional text" as
    /// Notes says when there is none.
    pub fn preview(&self) -> String {
        preview_of(&shown_text(&self.editor.doc))
    }
}

/// The editor's text for a title and preview: images and attachments taken out, since a pill's
/// text is its alt text or file name ("sea.png"), and a picture at the top of a note isn't what
/// the note is called. Their lines stay, empty, so the next line with text comes first.
pub fn shown_text(edit: &TextEdit) -> String {
    let text = &edit.text;
    let media_ranges: Vec<std::ops::Range<usize>> = edit
        .marks()
        .iter()
        .filter(|m| {
            m.mark
                .pill_id()
                .is_some_and(|id| media::parse_id(id).is_some())
        })
        .map(|m| m.start.min(text.len())..m.end.min(text.len()))
        .collect();
    if media_ranges.is_empty() {
        return text.clone();
    }
    text.char_indices()
        .filter(|&(i, c)| c == '\n' || !media_ranges.iter().any(|r| r.contains(&i)))
        .map(|(_, c)| c)
        .collect()
}

/// [`Note::title`] for an editor's text, after [`shown_text`].
pub fn title_of(text: &str) -> String {
    lines(text).next().unwrap_or_else(|| "New Note".to_string())
}

/// [`Note::preview`] for an editor's text, after [`shown_text`].
pub fn preview_of(text: &str) -> String {
    match lines(text).nth(1) {
        Some(line) => line.chars().take(PREVIEW_CHARS).collect(),
        None => "No additional text".to_string(),
    }
}

/// The lines of `text` that have something to show, trimmed, with pills taken out.
fn lines(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines()
        .map(|l| {
            l.chars()
                .filter(|&c| !drawn(c))
                .collect::<String>()
                .trim()
                .to_string()
        })
        .filter(|l| !l.is_empty())
}

/// The notes, pinned ones first, then newest first, and the open one. Never empty: the list
/// starts with one empty note, and removing the last one leaves an empty note in its place.
pub struct Notes {
    notes: Vec<Note>,
    open: usize,
    next_id: u64,
}

impl Default for Notes {
    fn default() -> Self {
        Notes::from_markdown(&[""])
    }
}

impl Notes {
    /// Notes holding each of `texts` (Markdown), in that order, the first one open. An empty
    /// slice gives one empty note.
    pub fn from_markdown(texts: &[&str]) -> Notes {
        Notes::from_files(texts.iter().map(|md| (None, *md)))
    }

    /// Notes for files read from disk (or `None` for notes without a file), in that order, the
    /// first one open. None gives one empty note.
    pub fn from_files<'a>(files: impl IntoIterator<Item = (Option<FileId>, &'a str)>) -> Notes {
        let mut list = Notes {
            notes: Vec::new(),
            open: 0,
            next_id: 0,
        };
        for (file, md) in files {
            list.push(file, Editor::from_markdown(md));
        }
        if list.notes.is_empty() {
            list.push(None, Editor::default());
        }
        list
    }

    fn next_id(&mut self) -> NoteId {
        let id = NoteId(self.next_id);
        self.next_id += 1;
        id
    }

    fn push(&mut self, file: Option<FileId>, editor: Editor) {
        let id = self.next_id();
        self.notes.push(Note::new(id, file, editor));
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Note> {
        self.notes.iter_mut()
    }

    pub fn get_mut(&mut self, id: NoteId) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }

    /// The note whose file has the store id `file`.
    pub fn by_file(&self, file: &FileId) -> Option<NoteId> {
        self.notes
            .iter()
            .find(|n| n.file.as_ref() == Some(file))
            .map(|n| n.id)
    }

    /// Adds a note for `file` holding `md` at the top of the list (under the pinned notes),
    /// without opening it.
    pub fn insert_file(&mut self, file: FileId, md: &str) -> NoteId {
        self.insert(Some(file), md)
    }

    /// Adds a note holding `md` at the top of the list (under the pinned notes), with `file` if
    /// it has one, without opening it.
    pub fn insert(&mut self, file: Option<FileId>, md: &str) -> NoteId {
        let id = self.next_id();
        let at = self.pinned_count();
        self.notes
            .insert(at, Note::new(id, file, Editor::from_markdown(md)));
        if self.open >= at {
            self.open += 1;
        }
        id
    }

    /// How many notes are pinned. They come first in the list.
    pub fn pinned_count(&self) -> usize {
        self.notes.iter().take_while(|n| n.pinned).count()
    }

    /// Pins note `id` to the top of the list, or unpins it back among the others by when it was
    /// edited. The open note stays open. Returns false, changing nothing, when no note has that
    /// id or it's already so.
    pub fn set_pinned(&mut self, id: NoteId, pinned: bool) -> bool {
        let Some(i) = self.notes.iter().position(|n| n.id == id) else {
            return false;
        };
        if self.notes[i].pinned == pinned {
            return false;
        }
        let open = self.open_id();
        let mut note = self.notes.remove(i);
        note.pinned = pinned;
        let at = if pinned {
            0
        } else {
            // After the pinned notes, and after every note edited since (or with no date).
            let start = self.pinned_count();
            let edited = note.edited;
            start
                + self.notes[start..]
                    .iter()
                    .take_while(|n| n.edited.is_none() || n.edited >= edited)
                    .count()
        };
        self.notes.insert(at, note);
        self.open = self.notes.iter().position(|n| n.id == open).unwrap_or(0);
        true
    }

    /// Puts the pinned notes first, in the order `rank` gives them (0 first), keeping the order
    /// of the rest, and opens the top note. For a list just loaded, after each note's
    /// [`Note::pinned`] is set.
    pub fn pinned_first(&mut self, rank: impl Fn(NoteId) -> Option<usize>) {
        self.notes.sort_by_key(|n| {
            if n.pinned {
                rank(n.id).unwrap_or(usize::MAX - 1)
            } else {
                usize::MAX
            }
        });
        self.open = 0;
    }

    /// Takes a note off the list (its file is already gone). The open note stays open, or the
    /// one after it opens; the list keeps at least one note.
    pub fn remove(&mut self, id: NoteId) {
        let Some(i) = self.notes.iter().position(|n| n.id == id) else {
            return;
        };
        self.notes.remove(i);
        if i < self.open || self.open >= self.notes.len() {
            self.open = self.open.saturating_sub(1);
        }
        if self.notes.is_empty() {
            self.push(None, Editor::default());
            self.open = 0;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Note> {
        self.notes.iter()
    }

    pub fn open(&self) -> &Note {
        &self.notes[self.open.min(self.notes.len() - 1)]
    }

    pub fn open_mut(&mut self) -> &mut Note {
        let i = self.open.min(self.notes.len() - 1);
        &mut self.notes[i]
    }

    pub fn open_id(&self) -> NoteId {
        self.open().id
    }

    /// Opens the note `id`. Returns false, changing nothing, when no note has that id.
    pub fn select(&mut self, id: NoteId) -> bool {
        match self.notes.iter().position(|n| n.id == id) {
            Some(i) => {
                if i != self.open {
                    // The note being left keeps its text and history but not the caret's focus.
                    self.open_mut().editor.doc.focused = false;
                    self.open = i;
                }
                true
            }
            None => false,
        }
    }

    /// Opens the next (`down`) or previous note in the list. Returns false at either end.
    #[cfg(test)]
    pub fn step(&mut self, down: bool) -> bool {
        match self.neighbour(down, None) {
            Some(id) => self.select(id),
            None => false,
        }
    }

    /// The note after (`down`) or before the open one among `shown` (every note when `None`).
    /// With the open note hidden by a search, the first or last shown note.
    pub fn neighbour(&self, down: bool, shown: Option<&HashSet<NoteId>>) -> Option<NoteId> {
        let ids: Vec<NoteId> = self
            .notes
            .iter()
            .map(|n| n.id)
            .filter(|id| shown.is_none_or(|s| s.contains(id)))
            .collect();
        let open = self.open_id();
        match ids.iter().position(|&id| id == open) {
            Some(i) if down => ids.get(i + 1).copied(),
            Some(i) => i.checked_sub(1).and_then(|j| ids.get(j).copied()),
            None if down => ids.first().copied(),
            None => ids.last().copied(),
        }
    }

    /// Note `id` was edited at `at`: it moves to the top of the list (of the pinned notes, if
    /// it's pinned), as the most recently edited note does in Notes, and the open note stays
    /// open.
    pub fn edited(&mut self, id: NoteId, at: SystemTime) {
        let Some(i) = self.notes.iter().position(|n| n.id == id) else {
            return;
        };
        self.notes[i].edited = Some(at);
        let top = if self.notes[i].pinned {
            0
        } else {
            self.pinned_count()
        };
        if i == top {
            return;
        }
        let open = self.open_id();
        let note = self.notes.remove(i);
        self.notes.insert(top, note);
        self.open = self.notes.iter().position(|n| n.id == open).unwrap_or(0);
    }

    /// Note `id` was last edited at `at` (a note back from Recently Deleted, say): it goes to its
    /// place by that time among the notes that aren't pinned, after those with no date. A pinned
    /// note keeps its place among the pinned ones. The open note stays open.
    pub fn dated(&mut self, id: NoteId, at: SystemTime) {
        let Some(i) = self.notes.iter().position(|n| n.id == id) else {
            return;
        };
        if self.notes[i].pinned {
            self.notes[i].edited = Some(at);
            return;
        }
        let open = self.open_id();
        let mut note = self.notes.remove(i);
        note.edited = Some(at);
        let start = self.pinned_count();
        let place = start
            + self.notes[start..]
                .iter()
                .take_while(|n| n.edited.is_none_or(|t| t >= at))
                .count();
        self.notes.insert(place, note);
        self.open = self.notes.iter().position(|n| n.id == open).unwrap_or(0);
    }

    /// Adds an empty note at the top of the list (under the pinned notes) and opens it, as
    /// Notes' New Note does. An empty note already there that has no file yet is reused instead
    /// of stacking another.
    pub fn new_note(&mut self) -> NoteId {
        let at = self.pinned_count();
        if let Some(first) = self.notes.get(at)
            && first.file.is_none()
            && first.editor.doc.text.is_empty()
        {
            let id = first.id;
            self.select(id);
            return id;
        }
        self.open_mut().editor.doc.focused = false;
        let id = self.next_id();
        self.notes
            .insert(at, Note::new(id, None, Editor::default()));
        self.open = at;
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_preview_come_from_the_first_two_lines_with_text() {
        let list = Notes::from_markdown(&["# Weekend in Lisbon\n\n\nFlights land at **10:40**.\n"]);
        let n = list.open();
        assert_eq!(n.title(), "Weekend in Lisbon");
        assert_eq!(n.preview(), "Flights land at 10:40.");
    }

    #[test]
    fn an_empty_note_reads_as_new_note() {
        let list = Notes::default();
        assert_eq!(list.iter().count(), 1);
        assert_eq!(list.open().title(), "New Note");
        assert_eq!(list.open().preview(), "No additional text");
    }

    #[test]
    fn checkboxes_and_blank_lines_never_show_in_the_sidebar() {
        let list = Notes::from_markdown(&["\n\n- [ ] milk\n- [x] eggs\n"]);
        let n = list.open();
        assert_eq!(n.title(), "milk");
        assert_eq!(n.preview(), "eggs");
        assert!(!n.title().chars().any(drawn));
    }

    #[test]
    fn pictures_and_attachments_are_never_a_title_or_preview() {
        let list = Notes::from_markdown(&[
            "![sea.png](Trip.assets/sea.png)\n[ticket.pdf](Trip.assets/ticket.pdf)\nTrip\n\n![map](Trip.assets/map.png)\nPhotos\n",
        ]);
        let n = list.open();
        assert_eq!(n.title(), "Trip");
        assert_eq!(n.preview(), "Photos");
    }

    #[test]
    fn a_picture_beside_text_leaves_the_text() {
        let list = Notes::from_markdown(&["Lisbon ![sea.png](L.assets/sea.png) trip\n"]);
        assert_eq!(list.open().title(), "Lisbon  trip");
    }

    #[test]
    fn a_note_of_only_a_picture_reads_as_new_note() {
        let list = Notes::from_markdown(&["![sea.png](N.assets/sea.png)\n"]);
        assert_eq!(list.open().title(), "New Note");
        assert_eq!(list.open().preview(), "No additional text");
    }

    #[test]
    fn a_long_line_is_cut_for_the_preview() {
        let long = "word ".repeat(100);
        let list = Notes::from_markdown(&[&format!("Title\n{long}\n")]);
        assert_eq!(list.open().preview().chars().count(), PREVIEW_CHARS);
    }

    #[test]
    fn no_texts_still_gives_one_note() {
        let list = Notes::from_markdown(&[]);
        assert_eq!(list.iter().count(), 1);
    }

    #[test]
    fn new_note_goes_on_top_and_opens() {
        let mut list = Notes::from_markdown(&["One", "Two"]);
        let id = list.new_note();
        assert_eq!(list.iter().count(), 3);
        assert_eq!(list.open_id(), id);
        assert_eq!(list.iter().next().map(|n| n.id), Some(id));
        assert_eq!(list.open().title(), "New Note");
        // A second New Note while the top one is still empty reuses it.
        assert_eq!(list.new_note(), id);
        assert_eq!(list.iter().count(), 3);
    }

    #[test]
    fn selecting_keeps_each_notes_text() {
        let mut list = Notes::from_markdown(&["One", "Two"]);
        let two = list.iter().nth(1).map(|n| n.id).expect("two notes");
        assert!(list.select(two));
        assert_eq!(list.open().title(), "Two");
        assert!(list.step(false));
        assert_eq!(list.open().title(), "One");
        assert!(!list.step(false), "already at the top");
        assert!(list.step(true));
        assert!(!list.step(true), "already at the bottom");
    }

    #[test]
    fn an_edited_note_moves_to_the_top_and_the_open_note_stays_open() {
        let mut list = Notes::from_markdown(&["One", "Two", "Three"]);
        let ids: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert!(list.select(ids[1]));
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        list.edited(ids[2], at);
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![ids[2], ids[0], ids[1]]);
        assert_eq!(list.open_id(), ids[1], "the open note stays open");
        assert_eq!(list.open().title(), "Two");
        let three = list.get_mut(ids[2]).expect("three");
        assert_eq!(three.edited, Some(at));
        // The top note again: it stays, with its new time.
        let later = at + std::time::Duration::from_secs(60);
        list.edited(ids[2], later);
        assert_eq!(list.iter().next().map(|n| n.id), Some(ids[2]));
        assert_eq!(list.iter().next().and_then(|n| n.edited), Some(later));
        // A missing note changes nothing.
        list.edited(NoteId(99), later);
        assert_eq!(list.iter().count(), 3);
    }

    #[test]
    fn a_pinned_note_goes_first_and_unpinning_puts_it_back_by_date() {
        let t = |s: u64| Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
        let mut list = Notes::from_markdown(&["One", "Two", "Three"]);
        let ids: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        for (n, at) in list.iter_mut().zip([t(300), t(200), t(100)]) {
            n.edited = at;
        }
        assert!(list.select(ids[1]));
        assert!(list.set_pinned(ids[2], true));
        assert!(!list.set_pinned(ids[2], true), "already pinned");
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![ids[2], ids[0], ids[1]]);
        assert_eq!(list.open_id(), ids[1]);
        assert_eq!(list.pinned_count(), 1);
        // An edit moves a note to the top of its own part.
        list.edited(
            ids[1],
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(400),
        );
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![ids[2], ids[1], ids[0]]);
        list.edited(
            ids[2],
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(50),
        );
        assert_eq!(
            list.iter().next().map(|n| n.id),
            Some(ids[2]),
            "still pinned first"
        );
        // Unpinned, it goes back among the others by when it was edited: the oldest, last.
        assert!(list.set_pinned(ids[2], false));
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![ids[1], ids[0], ids[2]]);
        assert_eq!(list.open_id(), ids[1]);
        assert!(!list.set_pinned(NoteId(99), true));
    }

    #[test]
    fn new_notes_go_under_the_pinned_ones() {
        let mut list = Notes::from_markdown(&["One", "Two"]);
        let one = list.open_id();
        list.set_pinned(one, true);
        let id = list.new_note();
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order[0], one);
        assert_eq!(order[1], id);
        assert_eq!(list.open_id(), id);
        assert_eq!(list.new_note(), id, "the empty one is reused");
        let file = FileId::parse("copy").expect("an id");
        let copy = list.insert_file(file, "Copy");
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order[..3], [one, copy, id]);
        assert_eq!(list.open_id(), id, "the open note stays open");
    }

    #[test]
    fn loaded_notes_put_the_pinned_ones_first() {
        let mut list = Notes::from_markdown(&["One", "Two", "Three"]);
        let ids: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        list.iter_mut().nth(2).expect("three").pinned = true;
        list.iter_mut().nth(1).expect("two").pinned = true;
        // Three was pinned last, so it's first.
        let rank = |id: NoteId| [ids[2], ids[1]].iter().position(|p| *p == id);
        list.pinned_first(rank);
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![ids[2], ids[1], ids[0]]);
        assert_eq!(list.open_id(), ids[2]);
    }

    #[test]
    fn a_dated_note_goes_to_its_place_by_time() {
        let t = |s: u64| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s);
        let mut list = Notes::from_markdown(&["One", "Two", "Three", "Back"]);
        let ids: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        for (n, at) in list.iter_mut().zip([t(300), t(200), t(100)]) {
            n.edited = Some(at);
        }
        assert!(list.select(ids[1]));
        list.dated(ids[3], t(150));
        let order: Vec<NoteId> = list.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![ids[0], ids[1], ids[3], ids[2]]);
        assert_eq!(list.open_id(), ids[1]);
        list.dated(ids[3], t(50));
        assert_eq!(list.iter().last().map(|n| n.id), Some(ids[3]));
    }

    #[test]
    fn replacing_the_text_keeps_the_date() {
        let mut list = Notes::from_markdown(&["One"]);
        let id = list.open_id();
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        list.edited(id, at);
        list.open_mut().replace("Uno");
        assert_eq!(list.open().edited, Some(at));
        assert_eq!(list.open().title(), "Uno");
    }

    #[test]
    fn selecting_a_missing_note_changes_nothing() {
        let mut list = Notes::from_markdown(&["One"]);
        let before = list.open_id();
        assert!(!list.select(NoteId(99)));
        assert_eq!(list.open_id(), before);
    }
}
