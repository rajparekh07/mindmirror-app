//! [`Store::refresh`]: bringing the registry in line with the files on disk and with what other
//! Macs sharing the folder wrote to the registry.

use std::collections::{HashMap, HashSet};
use std::fs;

use super::Store;
use super::names::{
    file_part, is_folder_name, is_note_file_name, is_note_path, join_rel, placeholder_for,
};
use super::registry::{Candidate, Registry, SyncState, same_registry};
use crate::fsutil::{fold_name, now_ms};
use crate::sync::{Entry, order, pin_beats};
use crate::{NoteId, Result};

/// How long a note whose file went away can still be matched to a file that turns up.
const CANDIDATE_MS: u64 = 60 * 60 * 1000;

impl Store {
    /// Matches the registry to the files on disk. Returns true if anything changed.
    ///
    /// The steps run in this order, each on what the one before left: a file or entry one step
    /// lets go of is what the next one picks up.
    pub fn refresh(&mut self) -> Result<bool> {
        let (on_disk, pending) = self.read_note_files()?;
        let exists = |n: &str| on_disk.contains(n) || pending.contains(n);
        let now = now_ms();
        let mut st = std::mem::take(self.sync.get_mut());
        let mut changed = false;
        let disk = self.registry_on_disk();

        changed |=
            self.take_changes_from_other_macs(disk.as_ref(), &mut st, &on_disk, &exists, now);
        changed |= self.drop_missing_notes(&mut st, &exists, now);
        self.pending = pending.clone();
        changed |= self.keep_one_id_per_file(&mut st);
        changed |= self.claim_new_files(&mut st, &on_disk, &pending, now);
        changed |= self.settle_pins(disk.as_ref(), &mut st, now);

        *self.sync.get_mut() = st;
        // Also when nothing changed here but the file lacks something this copy knows (iCloud
        // kept another Mac's file over this one's): write it back.
        let behind = !changed && {
            let st = self.sync.borrow();
            let file = self.merged_file(&st, disk.as_ref());
            disk.as_ref().is_none_or(|d| !same_registry(&file, d, now))
        };
        if changed {
            self.save_registry()?;
        } else if behind {
            // Not a change of this copy's: a failure only means trying again next time.
            let _ = self.save_registry();
        }
        Ok(changed)
    }

    /// Reads the notes folder and its folders of notes, one level down. Returns the places of
    /// the note files that are here, and of the notes that are only an iCloud placeholder right
    /// now (in iCloud, not downloaded to this Mac). Changes nothing.
    fn read_note_files(&self) -> Result<(HashSet<String>, HashSet<String>)> {
        let mut on_disk = HashSet::new();
        let mut pending = HashSet::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let kind = entry.file_type()?;
            if is_note_file_name(&name) && kind.is_file() {
                on_disk.insert(name);
            } else if let Some(note) = placeholder_for(&name)
                && kind.is_file()
            {
                pending.insert(note.to_owned());
            } else if is_folder_name(&name) && kind.is_dir() {
                // A folder of notes, one level down. `file_type` doesn't follow links, so a link
                // to a folder elsewhere is never read.
                for inner in fs::read_dir(entry.path())? {
                    let inner = inner?;
                    let Ok(file) = inner.file_name().into_string() else {
                        continue;
                    };
                    let inner_kind = inner.file_type()?;
                    if is_note_file_name(&file) && inner_kind.is_file() {
                        on_disk.insert(join_rel(Some(&name), &file));
                    } else if let Some(note) = placeholder_for(&file)
                        && inner_kind.is_file()
                    {
                        pending.insert(join_rel(Some(&name), note));
                    }
                }
            }
        }
        pending.retain(|n| !on_disk.contains(n));
        Ok((on_disk, pending))
    }

    /// Takes from `disk`, the registry file as another Mac may have written it, the entries
    /// that Mac changed later than this copy did (a note it made, renamed, moved or restored),
    /// for files that are here (`exists`), along with its deletes and the folder's id. Then keeps
    /// the notes deleted on another Mac whose file is still here (`on_disk`). Returns whether
    /// anything changed.
    fn take_changes_from_other_macs(
        &mut self,
        disk: Option<&Registry>,
        st: &mut SyncState,
        on_disk: &HashSet<String>,
        exists: &dyn Fn(&str) -> bool,
        now: u64,
    ) -> bool {
        let mut changed = false;
        // Entries another Mac changed later than this copy did (a note it made, renamed,
        // moved or restored), for files that are here: this copy takes them.
        if let Some(d) = disk {
            // A few passes: an entry that moves away frees its file for the one that comes after.
            for _ in 0..3 {
                let mut placed = false;
                for (id, dname) in &d.notes {
                    if !is_note_path(dname) {
                        continue;
                    }
                    // Stamps as written: only comparisons read them clamped.
                    let theirs = Entry::Live(dname.clone(), d.stamps.notes.get(id).copied());
                    let ours = match self.registry.notes.get(id) {
                        Some(n) => Some(Entry::Live(n.clone(), st.stamps.notes.get(id).copied())),
                        None => st.stamps.gone.get(id).map(|s| Entry::Gone(*s)),
                    };
                    if self.registry.notes.get(id) == Some(dname) {
                        // Same place: an id this copy guessed is now known.
                        if theirs.stamp().is_some() && st.guessed.remove(id) {
                            st.stamps
                                .notes
                                .insert(id.clone(), theirs.stamp().unwrap_or(0));
                        }
                        continue;
                    }
                    if ours.as_ref().is_some_and(|o| !theirs.beats(o, now)) || !exists(dname) {
                        continue;
                    }
                    // Another id here has that file: it gives way if it was only guessed, or
                    // changed earlier.
                    let folded = fold_name(dname);
                    let holder = self
                        .registry
                        .notes
                        .iter()
                        .find(|(o, n)| *o != id && fold_name(n) == folded)
                        .map(|(o, n)| (o.clone(), n.clone()));
                    if let Some((o, _)) = holder {
                        // The same way a merge settles two ids on one file: the later stamp, then
                        // the id. An unstamped guess loses to any stamped entry, and a note that went
                        // away and came back here only to stamps no later than its own + 1.
                        let held = (order(st.stamps.notes.get(&o).copied(), now), o.clone());
                        // One that the other Mac deleted (later than this copy's entry) gives way.
                        let deleted_there = d
                            .stamps
                            .gone
                            .get(&o)
                            .is_some_and(|g| order(Some(*g), now) > held.0);
                        let claim = (order(theirs.stamp(), now), id.clone());
                        if !deleted_there && claim <= held {
                            continue;
                        }
                        self.registry.notes.remove(&o);
                        st.stamps.notes.remove(&o);
                        st.stamped_notes.remove(&o);
                        st.guessed.remove(&o);
                        // Its pin, pinned or not, stays with its id for wherever that turns up.
                        let pinned = self.registry.pinned.contains(&o);
                        if let Some(s) = st.stamps.pins.remove(&o) {
                            st.other_pins.insert(o.clone(), (pinned, Some(s)));
                        } else if pinned {
                            st.other_pins.insert(o.clone(), (true, None));
                        }
                        self.registry.pinned.retain(|p| *p != o);
                        st.stamped_pins.retain(|p| *p != o);
                    }
                    self.registry.notes.insert(id.clone(), dname.clone());
                    st.stamped_notes.insert(id.clone(), dname.clone());
                    match theirs.stamp() {
                        Some(s) => st.stamps.notes.insert(id.clone(), s),
                        None => st.stamps.notes.remove(id),
                    };
                    st.stamps.gone.remove(id);
                    st.guessed.remove(id);
                    st.candidates.retain(|c| c.id != *id);
                    changed = true;
                    placed = true;
                }
                if !placed {
                    break;
                }
            }
            // Deletes made elsewhere, so an older registry can't bring those notes back here.
            for (id, g) in &d.stamps.gone {
                if st.stamps.gone.get(id).is_none_or(|s| s < g) {
                    st.stamps.gone.insert(id.clone(), *g);
                }
            }
            if d.folder.is_some() && d.folder != self.registry.folder {
                self.registry.folder = d.folder.clone();
                changed = true;
            }
        }
        // A note deleted on another Mac whose file is still here: kept, as a restore, so both
        // Macs keep one id for it if iCloud keeps the file (an edit here). If iCloud takes the
        // file away after all, its going away ends the entry again.
        let deleted_there: Vec<NoteId> = self
            .registry
            .notes
            .iter()
            .filter(|(id, name)| {
                let Some(g) = st.stamps.gone.get(*id) else {
                    return false;
                };
                order(Some(*g), now) > order(st.stamps.notes.get(*id).copied(), now)
                    && on_disk.contains(name.as_str())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in deleted_there {
            // Stamped anew by the save below.
            st.stamped_notes.remove(&id);
            changed = true;
        }
        changed
    }

    /// Drops the entries whose file went away, remembering each for a while in case its file
    /// turns up under another name. Returns whether anything changed.
    fn drop_missing_notes(
        &mut self,
        st: &mut SyncState,
        exists: &dyn Fn(&str) -> bool,
        now: u64,
    ) -> bool {
        let mut changed = false;
        // Notes whose file went away. A note still in iCloud keeps its id (and so its
        // history) until it's downloaded. One that went away isn't deleted: if it turns up
        // under another name it takes its id back, and another Mac's entry decides.
        let gone_here: Vec<(NoteId, String)> = self
            .registry
            .notes
            .iter()
            .filter(|(_, name)| !(is_note_path(name) && exists(name)))
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect();
        for (id, name) in gone_here {
            self.registry.notes.remove(&id);
            st.stamped_notes.remove(&id);
            st.guessed.remove(&id);
            let stamp = st.stamps.notes.remove(&id);
            let pinned = self.registry.pinned.contains(&id);
            self.registry.pinned.retain(|p| *p != id);
            st.stamped_pins.retain(|p| *p != id);
            if st.here.contains(&id) {
                // Its file was here and went away: deleted here (outside mindmirror). The
                // tombstone has the entry's own stamp, so it ends the entry here but any later
                // change from another Mac (a move, a restore) wins over it.
                let weak = stamp.unwrap_or(0);
                if st.stamps.gone.get(&id).is_none_or(|g| *g < weak) {
                    st.stamps.gone.insert(id.clone(), weak);
                }
            } else if pinned {
                // Never here: another Mac's note on its way, its pin kept for when it arrives.
                st.other_pins
                    .insert(id.clone(), (true, st.stamps.pins.get(&id).copied()));
            }
            st.candidates.push(Candidate {
                id,
                name,
                stamp,
                pinned,
                at: now,
            });
            changed = true;
        }
        changed
    }

    /// Leaves each file with one id. Returns whether anything changed.
    fn keep_one_id_per_file(&mut self, st: &mut SyncState) -> bool {
        let mut changed = false;
        // One id per file. If a hand-edited registry has two, keep the one with a history.
        let mut by_name: HashMap<String, Vec<NoteId>> = HashMap::new();
        for (id, name) in &self.registry.notes {
            by_name.entry(name.clone()).or_default().push(id.clone());
        }
        for ids in by_name.values().filter(|ids| ids.len() > 1) {
            let keep = ids
                .iter()
                .find(|id| self.history_path(id).is_file())
                .unwrap_or(&ids[0])
                .clone();
            for id in ids.iter().filter(|id| **id != keep) {
                self.registry.notes.remove(id);
                st.stamped_notes.remove(id);
                st.stamps.notes.remove(id);
                changed = true;
            }
        }
        changed
    }

    /// Gives an entry to every file in `on_disk`, and every placeholder in `pending`, that has
    /// none yet: the id of a note that went away when it is that note come back, else a new id.
    /// Then notes which entries have their file here. Returns whether anything changed.
    fn claim_new_files(
        &mut self,
        st: &mut SyncState,
        on_disk: &HashSet<String>,
        pending: &HashSet<String>,
        now: u64,
    ) -> bool {
        let mut changed = false;
        // Files (and iCloud placeholders) with no entry yet. A note that moved on another
        // Mac (its folder renamed, or moved to another folder) can arrive as a file going
        // away and one turning up, in one look or two, before its registry: it takes its id,
        // pin and history back when it's the only new file with that name and only one note
        // with that name went away. Its entry stays a guess until a registry says so.
        let known: HashSet<String> = self.registry.notes.values().cloned().collect();
        let mut new_names: Vec<(String, bool)> = on_disk
            .iter()
            .map(|n| (n.clone(), true))
            .chain(pending.iter().map(|n| (n.clone(), false)))
            .filter(|(n, _)| !known.contains(n) && is_note_path(n))
            .collect();
        new_names.sort();
        st.candidates.retain(|c| {
            now.saturating_sub(c.at) < CANDIDATE_MS && !self.registry.notes.contains_key(&c.id)
        });
        let trashed: HashSet<NoteId> = if new_names.is_empty() || st.candidates.is_empty() {
            HashSet::new()
        } else {
            self.trashed()
                .map(|t| t.into_iter().map(|t| t.id).collect())
                .unwrap_or_default()
        };
        // Deleted for real (in Recently Deleted, or a delete stamped later than the entry).
        let deleted = |c: &Candidate, st: &SyncState| {
            trashed.contains(&c.id)
                || st
                    .stamps
                    .gone
                    .get(&c.id)
                    .is_some_and(|g| *g > c.stamp.unwrap_or(0) + 1)
        };
        let mut names_by: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, (n, _)) in new_names.iter().enumerate() {
            names_by.entry(fold_name(file_part(n))).or_default().push(i);
        }
        let mut cands_by: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, c) in st.candidates.iter().enumerate() {
            if !deleted(c, st) {
                cands_by
                    .entry(fold_name(file_part(&c.name)))
                    .or_default()
                    .push(i);
            }
        }
        let mut matched: HashMap<usize, usize> = HashMap::new();
        for (file, names) in &names_by {
            if let (Some(&[n]), Some(&[c])) = (
                Some(names.as_slice()),
                cands_by.get(file).map(|v| v.as_slice()),
            ) {
                matched.insert(n, c);
            }
        }
        let mut taken_candidates = Vec::new();
        for (i, (name, is_file)) in new_names.iter().enumerate() {
            let id = if let Some(&c) = matched.get(&i) {
                let cand = st.candidates[c].clone();
                taken_candidates.push(c);
                // Just past the tombstone its going away left here (the entry's own stamp), and
                // before any real change made since: those are at least 2 later.
                st.stamps
                    .notes
                    .insert(cand.id.clone(), cand.stamp.unwrap_or(0) + 1);
                st.stamps.gone.remove(&cand.id);
                if cand.pinned {
                    st.other_pins.remove(&cand.id);
                    self.registry.pinned.insert(0, cand.id.clone());
                    st.stamped_pins.insert(0, cand.id.clone());
                }
                cand.id
            } else if *is_file {
                // Nobody's entry: a new id of this copy's own, a guess until a registry
                // has the file.
                self.new_id()
            } else {
                continue;
            };
            st.guessed.insert(id.clone());
            st.stamped_notes.insert(id.clone(), name.clone());
            self.registry.notes.insert(id, name.clone());
            changed = true;
        }
        taken_candidates.sort_unstable();
        for c in taken_candidates.into_iter().rev() {
            st.candidates.remove(c);
        }

        for (id, name) in &self.registry.notes {
            if on_disk.contains(name.as_str()) {
                st.here.insert(id.clone());
            }
        }
        changed
    }

    /// Settles the pins: takes the pins and unpins `disk` (the registry file as another Mac may
    /// have written it) decided later, gives notes that just arrived the pin kept for them, and
    /// drops pins whose note is gone. Returns whether anything changed.
    fn settle_pins(&mut self, disk: Option<&Registry>, st: &mut SyncState, now: u64) -> bool {
        let mut changed = false;
        // Pins and unpins: another Mac's later decision wins, also for a note that isn't
        // here yet (kept for when it arrives).
        if let Some(d) = disk {
            let ids: Vec<NoteId> = d
                .pinned
                .iter()
                .chain(d.stamps.pins.keys())
                .cloned()
                .collect();
            for id in ids.iter().rev() {
                let theirs = (d.pinned.contains(id), d.stamps.pins.get(id).copied());
                let live = self.registry.notes.contains_key(id);
                let ours = if live {
                    let pinned = self.registry.pinned.contains(id);
                    let stamp = st.stamps.pins.get(id).copied();
                    (pinned || stamp.is_some()).then_some((pinned, stamp))
                } else {
                    st.other_pins.get(id).copied()
                };
                if ours.is_some_and(|o| !pin_beats(theirs, o, now)) {
                    continue;
                }
                if !live {
                    st.other_pins.insert(id.clone(), theirs);
                    continue;
                }
                let before = self.registry.pinned.clone();
                self.registry.pinned.retain(|p| p != id);
                st.stamped_pins.retain(|p| p != id);
                if theirs.0 {
                    self.registry.pinned.insert(0, id.clone());
                    st.stamped_pins.insert(0, id.clone());
                }
                match theirs.1 {
                    Some(s) => st.stamps.pins.insert(id.clone(), s),
                    None => st.stamps.pins.remove(id),
                };
                changed |= self.registry.pinned != before;
            }
        }
        // Pins for notes that just arrived.
        let arrived: Vec<NoteId> = st
            .other_pins
            .keys()
            .filter(|id| self.registry.notes.contains_key(*id))
            .cloned()
            .collect();
        for id in arrived {
            let (pinned, stamp) = st.other_pins.remove(&id).unwrap_or((false, None));
            if pinned && !self.registry.pinned.contains(&id) {
                self.registry.pinned.insert(0, id.clone());
                st.stamped_pins.insert(0, id.clone());
                changed = true;
            }
            if let Some(s) = stamp {
                st.stamps.pins.insert(id, s);
            }
        }
        // A pin whose note is gone (deleted outside mindmirror, a hand-edited registry) goes too.
        let notes = &self.registry.notes;
        let pins = self.registry.pinned.len();
        self.registry.pinned.retain(|id| notes.contains_key(id));
        st.stamped_pins.retain(|id| notes.contains_key(id));
        changed |= self.registry.pinned.len() != pins;
        changed
    }
}

#[cfg(test)]
mod tests;
