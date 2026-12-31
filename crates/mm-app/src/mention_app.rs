//! @mentions in the open note: what can be mentioned, the picker's keys and picks, what a mention
//! in an ask points at, and the folder's files it offers.

use std::path::PathBuf;
use std::time::Instant;

use rune::{Cx, Key, KeyEvent, Tx};

use crate::ask::Asks;
use crate::state::{Disk, FILES_FRESH_FOR, State};
use crate::{ask, mention, notes};

/// What @mentions can point at right now: the agents, the other notes (newest first) and the
/// files in the notes folder.
fn choices(s: &State) -> Vec<mention::Choice> {
    let mut out: Vec<mention::Choice> = s
        .roster
        .agents
        .iter()
        .map(|a| mention::Choice {
            kind: mention::Kind::Agent,
            target: a.id.clone(),
            name: a.name.clone(),
            detail: if a.id == s.roster.default {
                "Agent, answers by default".into()
            } else {
                "Agent".into()
            },
        })
        .collect();
    let open = s.notes.open_id();
    let on_disk = matches!(s.disk, Disk::Open(_));
    for n in s.notes.iter().filter(|n| n.id != open) {
        // On disk a note is mentioned by its file's stable id; one without a file yet is new and
        // empty. In memory (scenes, tests) by the window's own key.
        let target = match (&n.file, on_disk) {
            (Some(f), true) => f.to_string(),
            (_, true) => continue,
            (_, false) => n.id.key(),
        };
        out.push(mention::Choice {
            kind: mention::Kind::Note,
            target,
            name: n.title(),
            detail: n.preview(),
        });
    }
    if on_disk {
        out.extend(s.files.iter().cloned());
    }
    out
}

/// The note with mention target `target` (see [`choices`]).
fn note_for<'a>(s: &'a State, target: &str) -> Option<&'a notes::Note> {
    match &s.disk {
        Disk::Open(_) => {
            let file = mm_store::NoteId::parse(target)?;
            s.notes.iter().find(|n| n.file.as_ref() == Some(&file))
        }
        _ => s.notes.iter().find(|n| n.id.key() == target),
    }
}

/// The notes and files the line holding byte `at` mentions, read now (unsaved text included).
pub(super) fn mentioned(s: &State, at: usize) -> Found {
    look_up(s, &Asks::mentions_on(&s.notes.open().editor, at))
}

/// The notes and files `mentions` name, read now (unsaved text included).
pub(super) fn look_up(s: &State, mentions: &[ask::Mention]) -> Found {
    let mut found = Found::default();
    for (kind, target, _) in mentions {
        match kind {
            mention::Kind::Note => {
                if let Some(n) = note_for(s, target) {
                    let path = match (&s.disk, &n.file) {
                        (Disk::Open(lib), Some(f)) => lib.path(f),
                        _ => None,
                    };
                    found.notes.insert(
                        target.clone(),
                        ask::NoteText {
                            title: n.title(),
                            markdown: n.editor.to_markdown(),
                            path,
                        },
                    );
                }
            }
            mention::Kind::File => {
                if let Disk::Open(lib) = &s.disk
                    && let Some(path) = mention::resolve_file(lib.root(), target)
                {
                    found.files.insert(target.clone(), path);
                }
            }
            mention::Kind::Agent => {}
        }
    }
    found
}

/// Mentioned notes and files, looked up before the ask (see [`ask::Lookup`]).
#[derive(Default)]
pub(super) struct Found {
    pub(super) notes: std::collections::HashMap<String, ask::NoteText>,
    files: std::collections::HashMap<String, PathBuf>,
}

impl ask::Lookup for Found {
    fn note(&self, id: &str) -> Option<ask::NoteText> {
        self.notes.get(id).cloned()
    }
    fn file(&self, target: &str) -> Option<PathBuf> {
        self.files.get(target).cloned()
    }
}

/// The picker's rows for the open note's `@query`, and the query, when the picker is open.
pub(super) fn picker_rows(s: &State) -> Option<(mention::Query, Vec<mention::Choice>)> {
    let q = s.picker.shown_query(&s.notes.open().editor.doc)?;
    let rows = mention::matches(&q.text, &choices(s));
    (!rows.is_empty()).then_some((q, rows))
}

/// Keys for the open picker: Up and Down move, Return or Tab picks the highlighted row (even
/// after a bare `@`), Esc closes it.
pub(super) fn mention_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.notes.open().editor.doc.focused {
        return false;
    }
    let Some(q) = s.picker.open_query(&s.notes.open().editor.doc) else {
        return false;
    };
    let rows = mention::matches(&q.text, &choices(s));
    if rows.is_empty() {
        return false;
    }
    let m = ev.mods;
    let plain = !m.cmd && !m.alt && !m.shift && !m.ctrl;
    match ev.key {
        Key::Down if plain => s.picker.step(1, rows.len()),
        Key::Up if plain => s.picker.step(-1, rows.len()),
        Key::Enter | Key::Tab if plain => {
            let i = s.picker.selected.min(rows.len() - 1);
            pick_mention(s, i, tx);
        }
        Key::Escape if plain => s.picker.close(&q),
        _ => return false,
    }
    true
}

/// Puts picker row `i` (a note or a file) in place of the `@query` as a pill. An agent takes the
/// `@query` out and opens the agent window at the caret, for that agent; Esc there leaves the
/// note as it was before the `@`.
pub(super) fn pick_mention(s: &mut State, i: usize, tx: &mut Tx) {
    let Some(q) = s.picker.clicked_query(&s.notes.open().editor.doc) else {
        return;
    };
    let rows = mention::matches(&q.text, &choices(s));
    let Some(choice) = rows.get(i) else {
        return;
    };
    let choice = choice.clone();
    let ed = &mut s.notes.open_mut().editor;
    let done = match choice.kind {
        // An agent opens the agent window for it; the `@query` goes, so the note reads as it
        // did before the `@`.
        mention::Kind::Agent => mention::remove_query(ed, &q),
        _ => mention::insert(ed, &q, &choice),
    };
    if !done {
        return;
    }
    s.picker = mention::Picker::default();
    match choice.kind {
        mention::Kind::Agent => {
            hang_from(s, q.range.start);
            s.open_for_mention(&choice.target, tx);
        }
        _ => tx.focus("note", false),
    }
}

/// Has the agent window hang where the caret was at byte `at` (the `@` or `/` typed), on the line
/// the picker hung from.
pub(super) fn hang_from(s: &State, at: usize) {
    if let (Some(line), Some(at)) = (s.picker_caret.get(), caret_at(s, at))
        && (at[1] - line[1]).abs() < 0.5
        && at[0] <= line[0]
    {
        s.picker_caret.set(Some([at[0], line[1], line[2], line[3]]));
    }
}

/// How many of the note's drawn caret lines [`State::drawn_carets`] keeps.
const DRAWN_CARETS: usize = 64;

/// The caret line drawn with the note's caret at byte `at`, the newest one, if one was drawn
/// lately.
pub(super) fn caret_at(s: &State, at: usize) -> Option<[f32; 4]> {
    s.drawn_carets
        .borrow()
        .iter()
        .rev()
        .find(|(byte, _)| *byte == at)
        .map(|(_, rect)| *rect)
}

/// Keeps the note's caret line as drawn, with the byte it was drawn for: the caret the last
/// frame drew belongs to the state the view last ran with.
pub(super) fn note_caret_drawn(s: &State, cx: &mut Cx<State>) {
    let doc = &s.notes.open().editor.doc;
    if !doc.focused || doc.anchor != doc.focus {
        s.caret_drawn_for.set(None);
        return;
    }
    if let (Some(byte), Some(rect)) = (s.caret_drawn_for.get(), cx.caret("note")) {
        let mut carets = s.drawn_carets.borrow_mut();
        if carets.back() != Some(&(byte, rect)) {
            carets.retain(|(b, _)| *b != byte);
            carets.push_back((byte, rect));
            while carets.len() > DRAWN_CARETS {
                carets.pop_front();
            }
        }
    }
    s.caret_drawn_for.set(Some(doc.focus));
}

/// Reads the notes folder's files for the picker when it opens, at most every few seconds.
pub(super) fn refresh_files(s: &mut State, now: Instant) {
    let Disk::Open(lib) = &s.disk else {
        return;
    };
    if s.picker.shown_query(&s.notes.open().editor.doc).is_none() {
        return;
    }
    if s.files_read
        .is_some_and(|t| now.duration_since(t) < FILES_FRESH_FOR)
    {
        return;
    }
    s.files = mention::folder_files(lib.root());
    s.files_read = Some(now);
}
