//! When the app can start again without anybody losing anything.

use std::time::{Duration, Instant};

use crate::ask::{Answer, Status};
use crate::{Disk, State};

/// How long after the last keystroke in a note.
const PAUSE: Duration = Duration::from_secs(3);

/// What an update waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// An agent is answering, is being tested, or waits for a permission or a sign-in.
    Agent,
    /// An answer in the note with this title is neither kept nor discarded.
    Answer(String),
    /// Something typed isn't in a note: a request in the agent window, a new command, a name.
    Unfinished,
    /// Somebody is typing in a note.
    Typing,
    /// A note or its history isn't in the notes folder yet.
    Saving,
}

impl State {
    /// Whether the app can start again now. When nothing else stands in the way, everything typed is
    /// saved first, and a save that fails is a reason to wait.
    pub(super) fn moment(&mut self, now: Instant) -> Result<(), Wait> {
        let busy = |a: &Answer| a.status.in_flight() || a.queued || a.signing_in;
        if self.asks.answers.values().any(busy) || self.prefs.checking() {
            return Err(Wait::Agent);
        }
        if let Some(title) = self.unsettled_answer() {
            return Err(Wait::Answer(title));
        }
        if self.something_half_typed() {
            return Err(Wait::Unfinished);
        }
        if self.updates.typed.is_some_and(|t| now < t + PAUSE) {
            return Err(Wait::Typing);
        }
        if self.copies.under_way() || self.share_jobs.busy() || !self.all_saved(now) {
            return Err(Wait::Saving);
        }
        Ok(())
    }

    /// The title of a note with an answer that's only on screen: it has something to keep, and
    /// nobody kept or discarded it.
    fn unsettled_answer(&self) -> Option<String> {
        let to_keep = |a: &Answer| {
            !matches!(a.status, Status::Failed { .. }) && (a.has_ui || !a.body.trim().is_empty())
        };
        self.notes
            .iter()
            .find(|n| {
                self.asks
                    .anchors(&n.editor)
                    .any(|(_, id)| self.asks.answers.get(id).is_some_and(to_keep))
            })
            .map(|n| n.title())
    }

    /// Text in a field that isn't part of a note, which starting again would lose.
    fn something_half_typed(&self) -> bool {
        let asking = self.agent_window.is_some() && !self.agent_text.text.trim().is_empty();
        let p = &self.prefs;
        let adding = p.open
            && p.adding
            && [&p.draft.command, &p.draft.name]
                .iter()
                .any(|f| !f.text.trim().is_empty());
        let naming = self.folders.draft.is_some() || self.folders.renaming.is_some();
        let on_a_board = self.notes.iter().any(|n| n.ui.ui.board.editing.is_some());
        // An input method's word that isn't in the note yet.
        let composing = self.notes.open().editor.doc.is_composing();
        asking || adding || naming || on_a_board || composing || self.custom.is_some()
    }

    /// Writes everything that's waiting, as leaving a note does. False when something still waits.
    fn all_saved(&mut self, now: Instant) -> bool {
        self.flush_cards(now);
        self.sync(now);
        self.history_retry = None;
        self.record_history(now);
        self.save(now, true);
        let history_waits = self.notes.iter().any(|n| {
            let unwritten = self.history.unwritten.get(&n.id);
            n.file.is_some() && unwritten.is_some_and(|e| !e.is_empty())
        });
        if history_waits {
            return false;
        }
        match &self.disk {
            Disk::Open(lib) => lib.next_due().is_none() && self.waiting_to_save.is_empty(),
            Disk::Closed { .. } => false,
            // No notes folder: what's typed is kept beside the settings, or it's only here.
            Disk::Off => {
                let kept = self.unsaved.is_some() && !self.unsaved_failed;
                kept || !self.window_has_text()
            }
        }
    }
}
