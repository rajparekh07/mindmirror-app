//! Keeping the id registry right when several Macs share a notes folder through iCloud Drive.
//!
//! iCloud copies whole files, and the last one uploaded wins, so the registry can't be shared
//! by just writing it. Each copy instead stamps every change it makes to the registry with the
//! time it made it, and reads and saves by merging: per note, the latest change wins, whichever
//! Mac made it and whichever order iCloud delivers things in.
//!
//! - A note's entry (its id and file name) carries the time it was last given that name. A
//!   delete leaves a stamped tombstone, so an older registry that iCloud delivers late can't
//!   bring it back, and a restore made after it wins over it.
//! - A pin or unpin carries the time it was made, so the latest of the two wins.
//! - An id this copy only guessed (a file that arrived with no registry entry for it) carries no
//!   stamp: any stamped entry for that file name, from any Mac, takes its place.
//!
//! Stamps are wall-clock milliseconds, made strictly increasing within a process. A Mac whose
//! clock is behind can lose a change to an older one made elsewhere; nothing but the id, pin
//! or history link is at stake, never a note's text.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::NoteId;
use crate::fsutil::{fold_name, now_ms};

/// How long a tombstone or an unpin is kept. Long enough for any Mac that was offline to catch
/// up; a registry older than this landing late is very unlikely.
pub(crate) const KEEP_MS: u64 = 60 * 24 * 60 * 60 * 1000;

/// The registry's stamps. See the module docs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Stamps {
    /// When each live entry was given its current name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) notes: BTreeMap<NoteId, u64>,
    /// When each deleted note was deleted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) gone: BTreeMap<NoteId, u64>,
    /// When each note was last pinned or unpinned. Pinned is whether it's in the pin list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) pins: BTreeMap<NoteId, u64>,
}

impl Stamps {
    pub(crate) fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.gone.is_empty() && self.pins.is_empty()
    }
}

/// Reads stamps leniently: anything that isn't stamps (a hand edit, a bad sync) reads as none,
/// so it can never stop the folder from opening.
pub(crate) fn lenient_stamps<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Stamps, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

static LAST: AtomicU64 = AtomicU64::new(0);

/// How far past now a stamp may be. One from a Mac whose clock runs ahead counts as this.
pub(crate) const AHEAD_MS: u64 = 24 * 60 * 60 * 1000;

/// A stamp no later than [`AHEAD_MS`] past `now`. Comparisons read stamps this way.
pub(crate) fn clamp(stamp: u64, now: u64) -> u64 {
    stamp.min(now.saturating_add(AHEAD_MS))
}

/// How stamps compare as of `now`: clamped (see [`clamp`]), then as written, so of two stamps
/// both more than a day ahead the later one still wins.
pub(crate) fn order(stamp: Option<u64>, now: u64) -> Option<(u64, u64)> {
    stamp.map(|s| (clamp(s, now), s))
}

/// A stamp as a merge writes it: as it was, so two Macs whose clocks differ by more than a day
/// don't keep writing each other's stamps back, unless it's further ahead than any clock could
/// be ([`KEEP_MS`]), when it's [`clamp`]ed so it can still expire.
pub(crate) fn kept(stamp: u64, now: u64) -> u64 {
    if stamp > now.saturating_add(KEEP_MS) {
        clamp(stamp, now)
    } else {
        stamp
    }
}

/// A new stamp: now, later than any stamp this process made before, and later than `after`
/// (as far as [`clamp`] allows). Only now moves the process's own clock, so one far-future
/// stamp read from a file doesn't push every later stamp into the future.
pub(crate) fn tick(after: Option<u64>) -> u64 {
    let now = now_ms();
    let mut last = LAST.load(Ordering::Relaxed);
    let next = loop {
        let next = now.max(last + 1);
        match LAST.compare_exchange_weak(last, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break next,
            Err(seen) => last = seen,
        }
    };
    // At least 2 past `after`: a note that went away and came back here takes its old stamp
    // + 1 (see `Store::refresh`), and any real change made since must beat it.
    match after {
        Some(a) => next.max(kept(a, now).saturating_add(2)),
        None => next,
    }
}

/// What one side knows about a note's entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Live(String, Option<u64>),
    Gone(u64),
}

impl Entry {
    /// Whether this record for an id wins over `other`, comparing stamps as of `now` (see
    /// [`order`]): a later stamp, an unstamped live entry losing to any stamped one. Equal stamps
    /// are settled the same way on every Mac, so they agree: a delete over an entry, then the
    /// later name. Records keep their stamps as written; only the comparison clamps them.
    pub(crate) fn beats(&self, other: &Entry, now: u64) -> bool {
        self.key(now) > other.key(now)
    }

    fn key(&self, now: u64) -> (Option<(u64, u64)>, u8, &str) {
        match self {
            Entry::Live(name, s) => (order(*s, now), 0, name.as_str()),
            Entry::Gone(s) => (order(Some(*s), now), 1, ""),
        }
    }

    pub(crate) fn stamp(&self) -> Option<u64> {
        match self {
            Entry::Live(_, s) => *s,
            Entry::Gone(s) => Some(*s),
        }
    }
}

/// One side's view of the registry, for a merge.
pub(crate) struct Side<'a> {
    pub(crate) notes: &'a BTreeMap<NoteId, String>,
    pub(crate) pinned: &'a [NoteId],
    pub(crate) stamps: &'a Stamps,
}

impl Side<'_> {
    pub(crate) fn entry(&self, id: &NoteId) -> Option<Entry> {
        match self.notes.get(id) {
            Some(name) => Some(Entry::Live(
                name.clone(),
                self.stamps.notes.get(id).copied(),
            )),
            None => self.stamps.gone.get(id).map(|s| Entry::Gone(*s)),
        }
    }

    /// Whether the note is pinned, and when that was decided (`None`: no stamp, as in a
    /// registry from before stamps). `None` overall: nothing known.
    pub(crate) fn pin(&self, id: &NoteId) -> Option<(bool, Option<u64>)> {
        let pinned = self.pinned.contains(id);
        let stamp = self.stamps.pins.get(id).copied();
        (pinned || stamp.is_some()).then_some((pinned, stamp))
    }
}

/// Whether pin decision `a` beats `b`, comparing stamps as of `now` (see [`order`]): the
/// later stamp; on equal stamps, a pin, the same way on every Mac so they agree.
pub(crate) fn pin_beats(a: (bool, Option<u64>), b: (bool, Option<u64>), now: u64) -> bool {
    (order(a.1, now), a.0) > (order(b.1, now), b.0)
}

/// The merged registry contents.
#[derive(Debug, Default)]
pub(crate) struct Merged {
    pub(crate) notes: BTreeMap<NoteId, String>,
    pub(crate) pinned: Vec<NoteId>,
    pub(crate) stamps: Stamps,
}

/// Merges two views of the registry, per note the latest change winning. Two ids left with
/// the same file name keep only the one with the later stamp.
pub(crate) fn merge(local: &Side, disk: &Side, now: u64) -> Merged {
    let mut out = Merged::default();
    let ids: std::collections::BTreeSet<&NoteId> = local
        .notes
        .keys()
        .chain(local.stamps.gone.keys())
        .chain(disk.notes.keys())
        .chain(disk.stamps.gone.keys())
        .collect();
    for id in ids {
        let winner = match (local.entry(id), disk.entry(id)) {
            (Some(l), Some(d)) => {
                if d.beats(&l, now) {
                    d
                } else {
                    l
                }
            }
            (Some(l), None) => l,
            (None, Some(d)) => d,
            (None, None) => continue,
        };
        match winner {
            Entry::Live(name, stamp) => {
                out.notes.insert(id.clone(), name);
                if let Some(s) = stamp {
                    out.stamps.notes.insert(id.clone(), kept(s, now));
                }
            }
            Entry::Gone(s) => {
                if now.saturating_sub(clamp(s, now)) < KEEP_MS {
                    out.stamps.gone.insert(id.clone(), kept(s, now));
                }
            }
        }
    }
    // One id per file name.
    let mut by_name: HashMap<String, Vec<NoteId>> = HashMap::new();
    for (id, name) in &out.notes {
        by_name.entry(fold_name(name)).or_default().push(id.clone());
    }
    for ids in by_name.into_values().filter(|ids| ids.len() > 1) {
        // The later stamp; on a tie the same id on every Mac, so they agree.
        let keep = ids
            .iter()
            .max_by_key(|id| {
                (
                    order(out.stamps.notes.get(*id).copied(), now),
                    (*id).clone(),
                )
            })
            .cloned();
        for id in ids.into_iter().filter(|id| Some(id) != keep.as_ref()) {
            out.notes.remove(&id);
            out.stamps.notes.remove(&id);
        }
    }
    // Pins: the latest decision per note. Pinned notes keep this copy's order, and pins from
    // the other side go on top, latest first.
    let pin_ids: std::collections::BTreeSet<&NoteId> = local
        .pinned
        .iter()
        .chain(local.stamps.pins.keys())
        .chain(disk.pinned.iter())
        .chain(disk.stamps.pins.keys())
        .collect();
    let mut decided: HashMap<NoteId, (bool, Option<u64>)> = HashMap::new();
    for id in pin_ids {
        let d = match (local.pin(id), disk.pin(id)) {
            (Some(l), Some(d)) => {
                if pin_beats(d, l, now) {
                    d
                } else {
                    l
                }
            }
            (Some(l), None) => l,
            (None, Some(d)) => d,
            (None, None) => continue,
        };
        // A deleted note's pin goes with it.
        if out.stamps.gone.contains_key(id) && !out.notes.contains_key(id) {
            continue;
        }
        // An unpin is kept a while, so a late older pin can't undo it.
        if let (false, Some(s)) = d
            && now.saturating_sub(clamp(s, now)) >= KEEP_MS
        {
            continue;
        }
        decided.insert(id.clone(), d);
        if let Some(s) = d.1 {
            out.stamps.pins.insert(id.clone(), kept(s, now));
        }
    }
    let pinned = |id: &NoteId| decided.get(id).is_some_and(|d| d.0);
    let mut list: Vec<NoteId> = local
        .pinned
        .iter()
        .filter(|id| pinned(id))
        .cloned()
        .collect();
    let mut theirs: Vec<&NoteId> = disk
        .pinned
        .iter()
        .filter(|id| pinned(id) && !list.contains(id))
        .collect();
    theirs.sort_by_key(|id| std::cmp::Reverse(decided[*id].1));
    for id in theirs.into_iter().rev() {
        list.insert(0, id.clone());
    }
    out.pinned = list;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct S {
        notes: BTreeMap<NoteId, String>,
        pinned: Vec<NoteId>,
        stamps: Stamps,
    }

    impl S {
        fn new() -> S {
            S {
                notes: BTreeMap::new(),
                pinned: Vec::new(),
                stamps: Stamps::default(),
            }
        }
        fn live(mut self, id: &NoteId, name: &str, s: Option<u64>) -> S {
            self.notes.insert(id.clone(), name.into());
            if let Some(s) = s {
                self.stamps.notes.insert(id.clone(), s);
            }
            self
        }
        fn gone(mut self, id: &NoteId, s: u64) -> S {
            self.stamps.gone.insert(id.clone(), s);
            self
        }
        fn pin(mut self, id: &NoteId, pinned: bool, s: u64) -> S {
            if pinned {
                self.pinned.push(id.clone());
            }
            self.stamps.pins.insert(id.clone(), s);
            self
        }
        fn side(&self) -> Side<'_> {
            Side {
                notes: &self.notes,
                pinned: &self.pinned,
                stamps: &self.stamps,
            }
        }
    }

    const NOW: u64 = 1_000_000_000;

    #[test]
    fn the_latest_change_to_a_note_wins_either_way_round() {
        let x = NoteId::generate();
        let a = S::new().live(&x, "Work/Plan.md", Some(10));
        let b = S::new().live(&x, "Office/Plan.md", Some(20));
        for (l, d) in [(&a, &b), (&b, &a)] {
            let m = merge(&l.side(), &d.side(), NOW);
            assert_eq!(m.notes[&x], "Office/Plan.md");
        }
    }

    #[test]
    fn a_delete_beats_older_entries_and_loses_to_a_later_restore() {
        let y = NoteId::generate();
        let deleted = S::new().gone(&y, 20).pin(&y, true, 5);
        let older = S::new().live(&y, "Y.md", Some(10)).pin(&y, true, 5);
        let m = merge(&deleted.side(), &older.side(), NOW);
        assert!(!m.notes.contains_key(&y));
        assert!(m.pinned.is_empty(), "the deleted note's pin goes too");
        let restored = S::new().live(&y, "Y.md", Some(30));
        let m = merge(&deleted.side(), &restored.side(), NOW);
        assert_eq!(m.notes[&y], "Y.md");
    }

    #[test]
    fn a_guessed_id_gives_way_to_a_stamped_one_for_the_same_file() {
        let (guess, real) = (NoteId::generate(), NoteId::generate());
        let here = S::new().live(&guess, "Plan.md", None);
        let there = S::new().live(&real, "plan.md", Some(5));
        let m = merge(&here.side(), &there.side(), NOW);
        assert_eq!(m.notes.len(), 1);
        assert!(m.notes.contains_key(&real));
    }

    #[test]
    fn pins_and_unpins_the_latest_wins_and_both_sides_agree() {
        let (x, y) = (NoteId::generate(), NoteId::generate());
        let a = S::new()
            .live(&x, "X.md", Some(1))
            .live(&y, "Y.md", Some(1))
            .pin(&x, true, 10)
            .pin(&y, false, 30);
        let b = S::new()
            .live(&x, "X.md", Some(1))
            .live(&y, "Y.md", Some(1))
            .pin(&x, false, 20)
            .pin(&y, true, 25);
        let ab = merge(&a.side(), &b.side(), NOW);
        let ba = merge(&b.side(), &a.side(), NOW);
        assert!(ab.pinned.is_empty() && ba.pinned.is_empty());
        assert_eq!(ab.stamps, ba.stamps);
    }

    #[test]
    fn a_pin_for_a_note_not_here_yet_is_kept() {
        let x = NoteId::generate();
        let here = S::new();
        let there = S::new().live(&x, "X.md", Some(1)).pin(&x, true, 2);
        let m = merge(&here.side(), &there.side(), NOW);
        assert_eq!(m.pinned, vec![x]);
    }

    #[test]
    fn old_tombstones_and_unpins_are_let_go() {
        let (x, y) = (NoteId::generate(), NoteId::generate());
        let s = S::new()
            .gone(&x, 1)
            .live(&y, "Y.md", Some(1))
            .pin(&y, false, 1);
        let m = merge(&s.side(), &S::new().side(), KEEP_MS + 10);
        assert!(m.stamps.gone.is_empty());
        assert!(m.stamps.pins.is_empty());
    }

    #[test]
    fn ticks_only_go_up_and_a_far_future_stamp_doesnt_carry_over() {
        let a = tick(None);
        let b = tick(Some(a + 1000));
        assert!(b > a + 1000, "later than what it follows");
        assert!(tick(None) > a);
        assert!(tick(None) < b, "the process's own clock didn't move to it");
        // A change after a stamp from a clock days ahead still follows it, so it wins.
        let now = now_ms();
        let ahead = now + 30 * AHEAD_MS;
        assert_eq!(tick(Some(ahead)), ahead + 2);
        // One further ahead than any clock could be counts as a day ahead.
        let c = tick(Some(now + 10 * KEEP_MS));
        assert!(c <= now_ms() + AHEAD_MS + 2);
    }

    #[test]
    fn of_two_stamps_both_days_ahead_the_later_wins() {
        let now = NOW;
        let (early, late) = (now + 20 * AHEAD_MS, now + 30 * AHEAD_MS);
        let a = Entry::Live("A.md".into(), Some(late));
        let b = Entry::Gone(early);
        assert!(a.beats(&b, now) && !b.beats(&a, now));
        assert!(pin_beats((false, Some(late)), (true, Some(early)), now));
    }

    #[test]
    fn a_far_future_tombstone_still_expires() {
        let x = NoteId::generate();
        let s = S::new().gone(&x, u64::MAX / 2);
        let m = merge(&s.side(), &S::new().side(), NOW);
        assert!(m.stamps.gone[&x] <= NOW + AHEAD_MS);
        let kept = Side {
            notes: &m.notes,
            pinned: &m.pinned,
            stamps: &m.stamps,
        };
        let gone = merge(&kept, &S::new().side(), NOW + AHEAD_MS + KEEP_MS + 1);
        assert!(gone.stamps.gone.is_empty());
    }
}
