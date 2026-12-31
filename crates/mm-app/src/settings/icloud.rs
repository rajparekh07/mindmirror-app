//! Syncing the notes with iCloud: the iCloud section of settings, and what its buttons do.
//!
//! The notes sync by living in iCloud Drive (`iCloud Drive/mindmirror`), so macOS uploads every
//! save and downloads what other Macs save. "Sync with iCloud" copies the notes there (with their
//! assets and history, overwriting nothing, see `mm_store::Store::copy_in`) and makes it the notes
//! folder; the old folder stays as it was. A second Mac does the same, and its notes join the
//! ones already there. From then on nothing needs pressing: while the folder is in iCloud Drive
//! the window picks up notes other Macs add every [`PICK_UP_EVERY`], and "Sync Now" does it at
//! once and asks macOS to download anything still only in iCloud.
//!
//! An app can't sign anyone in to iCloud, so when this Mac is signed out or iCloud Drive is off,
//! the section says so and opens System Settings at the Apple Account page.

use std::path::Path;
use std::time::{Duration, Instant};

use mm_icloud::Status;
use rune::{El, Tx, col, row, text};

use super::view::{BODY, SMALL, button, danger, group, section};
use super::wording::tilde;
use crate::shell::Chrome;
use crate::{Disk, State};

/// How often the window looks for notes other Macs added, while the folder is in iCloud Drive.
pub const PICK_UP_EVERY: Duration = Duration::from_secs(15);

impl State {
    /// Checks again whether this Mac can sync (when the app checks iCloud at all).
    pub(crate) fn check_icloud(&mut self) {
        if self.prefs.probe_icloud {
            self.prefs.icloud = mm_icloud::status();
        }
    }

    /// The notes folder in use is in iCloud Drive.
    pub(crate) fn notes_in_icloud(&self) -> bool {
        match (&self.prefs.root, &self.prefs.home) {
            (Some(root), Some(home)) => mm_icloud::in_drive(root, home),
            _ => false,
        }
    }

    /// "Sync with iCloud": copies the notes into iCloud Drive and makes that the notes folder.
    /// When anything can't be saved or copied first, the folder stays as it was and says why.
    pub(crate) fn sync_with_icloud(&mut self) {
        self.check_icloud();
        let Status::Ready(drive) = self.prefs.icloud.clone() else {
            return;
        };
        if self.notes_in_icloud() {
            self.sync_now();
            return;
        }
        if self.prefs.env_folder.is_some() {
            self.prefs.icloud_note =
                Some("MINDMIRROR_NOTES is set, so this launch can't change the folder.".into());
            return;
        }
        let target = mm_icloud::notes_folder(&drive);
        // Everything typed goes to the current folder first, so the copy has it.
        let now = Instant::now();
        self.sync(now);
        self.save(now, true);
        self.history_retry = None;
        self.record_history(now);
        self.history_syncs.finish();
        let history_waits = self.history.unwritten.values().any(|e| !e.is_empty());
        // Notes added on disk since the folder opened show in the list and are copied too.
        if let Err(e) = self.pick_up_notes() {
            self.prefs.icloud_note = Some(format!("Couldn't read the notes folder: {e}."));
            return;
        }
        let report = match &mut self.disk {
            Disk::Open(lib) if lib.next_due().is_some() || history_waits => {
                self.prefs.icloud_note = Some(
                    "Some notes couldn't be saved yet, so nothing moved. Try again in a moment."
                        .into(),
                );
                return;
            }
            Disk::Open(lib) => match lib.copy_into(&target) {
                Ok(report) => report,
                Err(e) => {
                    self.prefs.icloud_note =
                        Some(format!("Couldn't copy the notes to iCloud Drive: {e}."));
                    return;
                }
            },
            Disk::Closed { .. } => {
                self.prefs.icloud_note =
                    Some("The notes folder is still opening. Try again in a moment.".into());
                return;
            }
            // No folder could be opened, so the notes are only in this window: write them into
            // iCloud Drive, so the switch doesn't lose them.
            Disk::Off => match self.write_window_notes(&target) {
                // Written: the window can let go of them, so the switch doesn't write them again.
                Ok(report) if report.failed.is_empty() => {
                    self.notes = crate::notes::Notes::default();
                    report
                }
                Ok(report) => report,
                Err(e) => {
                    self.prefs.icloud_note =
                        Some(format!("Couldn't copy the notes to iCloud Drive: {e}."));
                    return;
                }
            },
        };
        if !report.failed.is_empty() {
            let names: Vec<&str> = report.failed.iter().map(|(t, _)| t.as_str()).collect();
            self.prefs.icloud_note = Some(format!(
                "Couldn't copy {} to iCloud Drive, so the notes folder didn't change: {}.",
                count(names.len()),
                names.join(", ")
            ));
            return;
        }
        let _ = mm_icloud::download(&target);
        let old = self.prefs.root.as_deref().map(tilde);
        self.set_notes_folder(Some(target.clone()));
        if self.prefs.root.as_deref() != Some(target.as_path()) {
            // The switch didn't happen (it says why in the status line).
            return;
        }
        self.prefs.icloud_seen = Some(now);
        let mut note = String::from("Your notes are in iCloud Drive now");
        let r = report;
        if r.already > 0 {
            note.push_str(&format!(
                ": {} copied, {} already there",
                r.copied.len(),
                r.already
            ));
        } else {
            note.push_str(&format!(": {} copied", count(r.copied.len())));
        }
        if !r.renamed.is_empty() {
            note.push_str(&format!(
                " ({} renamed because iCloud Drive had a different note with the same name)",
                r.renamed.len()
            ));
        }
        note.push('.');
        if let Some(old) = old {
            note.push_str(&format!(
                " {old} is still there as it was, with Recently Deleted and any other files in it."
            ));
        }
        self.prefs.icloud_note = Some(note);
    }

    /// "Sync Now": picks up notes other Macs added, reloads the open note if it changed, and asks
    /// macOS to download anything still only in iCloud.
    pub(crate) fn sync_now(&mut self) {
        let found = self.pick_up_notes();
        self.prefs.icloud_seen = Some(Instant::now());
        let waiting = match &self.disk {
            Disk::Open(lib) => {
                let _ = mm_icloud::download(lib.root());
                lib.not_downloaded()
            }
            _ => 0,
        };
        let mut note = match found {
            Ok(0) => "Up to date.".to_owned(),
            Ok(n) => format!("{} from your other Macs.", count_new(n)),
            Err(e) => format!("Couldn't read the notes folder: {e}."),
        };
        if waiting > 0 {
            note.push_str(&format!(
                " {} still downloading from iCloud.",
                if waiting == 1 {
                    "1 note is".to_owned()
                } else {
                    format!("{waiting} notes are")
                }
            ));
        }
        self.prefs.icloud_note = Some(note);
    }

    /// Every frame: while the folder is in iCloud Drive, picks up notes other Macs added, every
    /// [`PICK_UP_EVERY`].
    pub(crate) fn pick_up_from_icloud(&mut self, now: Instant, tx: &mut Tx) -> bool {
        if !matches!(self.disk, Disk::Open(_)) || !self.notes_in_icloud() {
            return false;
        }
        let due = self.prefs.icloud_seen.map_or(now, |t| t + PICK_UP_EVERY);
        if due > now {
            tx.wake_after(due - now);
            return false;
        }
        self.prefs.icloud_seen = Some(now);
        tx.wake_after(PICK_UP_EVERY);
        let changed = self.pick_up_notes().is_ok_and(|n| n > 0);
        if let Disk::Open(lib) = &self.disk
            && lib.waits_on_icloud()
        {
            let _ = mm_icloud::download(lib.root());
        }
        changed
    }

    /// Brings the list up to date with the folder: notes that appeared are added, notes whose
    /// file changed show the file, and notes whose file is gone come off the list (none of them
    /// with typing waiting to be saved). Returns how many were added.
    pub(crate) fn pick_up_notes(&mut self) -> Result<usize, mm_store::Error> {
        let Disk::Open(lib) = &mut self.disk else {
            return Ok(0);
        };
        let found = lib.pick_up()?;
        for p in &found.problems {
            eprintln!("mindmirror: can't read {p}");
        }
        for (file, text) in &found.changed {
            if let Some(id) = self.notes.by_file(file)
                && let Some(note) = self.notes.get_mut(id)
            {
                note.replace(text);
                let (md, title) = (note.markdown().to_owned(), note.title());
                if let Disk::Open(lib) = &mut self.disk {
                    lib.track(file, &md, &title);
                }
                // Dated by its file, which the other Mac just changed.
                let at = self.file_time(file);
                self.notes.dated(id, at);
            }
        }
        for (file, pinned) in &found.pins {
            if let Some(id) = self.notes.by_file(file) {
                self.notes.set_pinned(id, *pinned);
            }
        }
        for file in &found.gone {
            if let Some(id) = self.notes.by_file(file) {
                self.notes.remove(id);
            }
        }
        let n = found.added.len();
        for l in found.added {
            let id = self.notes.insert_file(l.file.clone(), &l.text);
            if let Some(note) = self.notes.get_mut(id) {
                let (md, title) = (note.markdown().to_owned(), note.title());
                if let Disk::Open(lib) = &mut self.disk {
                    lib.track(&l.file, &md, &title);
                }
            }
            // In the list by when it was last edited, as at open, and pinned if another Mac
            // pinned it.
            let at = self.file_time(&l.file);
            self.notes.dated(id, at);
            if l.pinned.is_some() {
                self.notes.set_pinned(id, true);
            }
            if let Some(note) = self.notes.get_mut(id) {
                note.folder = l.folder.clone();
            }
        }
        if n > 0 {
            // A note from another Mac may be in a folder this one hasn't listed yet.
            self.refresh_folders();
        }
        Ok(n)
    }

    /// Whether a note in the window holds any text.
    pub(super) fn window_has_text(&mut self) -> bool {
        self.notes
            .iter_mut()
            .any(|n| !window_text(n).trim().is_empty())
    }

    /// Whether notes can be written into the folder `root`: anywhere but a folder in iCloud
    /// Drive that isn't on this Mac, which must never be made empty.
    pub(super) fn can_write_to(&self, root: &Path) -> bool {
        match &self.prefs.home {
            Some(home) if mm_icloud::in_drive(root, home) => root.is_dir(),
            _ => true,
        }
    }

    /// Writes the notes kept in this window (no folder could be opened) into the notes folder at
    /// `root`, each as a new note. A note that's already there, with the same name and text (a
    /// press that failed half way), isn't written again. Nothing there is overwritten.
    pub(super) fn write_window_notes(
        &mut self,
        root: &Path,
    ) -> Result<mm_store::Copied, mm_store::Error> {
        let mut store = mm_store::Store::open(root)?;
        let mut out = mm_store::Copied::default();
        for note in self.notes.iter_mut() {
            let md = window_text(note);
            if md.trim().is_empty() {
                continue;
            }
            let title = note.title();
            if store.find_same(None, &title, &md).is_some() {
                out.already += 1;
                continue;
            }
            match store.create(&title, &md) {
                Ok(meta) => out.copied.push(meta.title),
                Err(e) => out.failed.push((title, e.to_string())),
            }
        }
        if out.failed.is_empty() {
            // Every window note is in the folder now: the copies kept for them must not come
            // in again when it opens.
            self.forget_kept_unsaved();
        }
        Ok(out)
    }

    fn open_icloud_settings(&mut self) {
        if let Err(e) = mm_icloud::open_settings() {
            self.prefs.icloud_note = Some(format!("Couldn't open System Settings: {e}."));
        }
    }
}

/// A window note's Markdown as typed now.
fn window_text(note: &mut crate::notes::Note) -> String {
    match note.markdown_now() {
        Some((md, _)) => md,
        None => note.markdown().to_owned(),
    }
}

fn count(n: usize) -> String {
    if n == 1 {
        "1 note".into()
    } else {
        format!("{n} notes")
    }
}

fn count_new(n: usize) -> String {
    if n == 1 {
        "1 new note".into()
    } else {
        format!("{n} new notes")
    }
}

/// The iCloud section, under the notes folder. `None` off a Mac.
pub fn view(s: &State, c: &Chrome, dark: bool) -> Option<El> {
    let p = &s.prefs;
    let synced = s.notes_in_icloud();
    let (line, actions): (&str, Vec<El>) = match (&p.icloud, synced) {
        (Status::Unsupported, false) => return None,
        (Status::Ready(_), true) | (Status::Unsupported, true) => (
            "Your notes are in iCloud Drive and stay the same on every Mac signed in to it.",
            vec![button(c, "icloud-sync-now", "Sync Now", |s, _| {
                s.sync_now()
            })],
        ),
        (Status::Ready(_), false) if p.env_folder.is_some() => (
            "MINDMIRROR_NOTES is set, so this launch keeps its own folder.",
            Vec::new(),
        ),
        (Status::Ready(_), false) => (
            "Your notes are only on this Mac. Sync copies them to iCloud Drive, and the folder \
             they're in now stays as it is.",
            vec![button(c, "icloud-sync", "Sync with iCloud", |s, _| {
                s.sync_with_icloud()
            })],
        ),
        (Status::SignedOut, _) => (
            "This Mac isn't signed in to iCloud. Sign in with your Apple Account in System \
             Settings, then come back.",
            signed_out_actions(c),
        ),
        (Status::DriveOff, _) => (
            "iCloud Drive is off on this Mac. Turn it on in System Settings (Apple Account, \
             iCloud, iCloud Drive), then come back.",
            signed_out_actions(c),
        ),
    };
    let mut buttons = row().key("icloud-actions").gap(8.0).center_y();
    for b in actions {
        buttons = buttons.child(b);
    }
    let card = group(c).key("icloud-card").child(
        row()
            .key("icloud-row")
            .w_full()
            .padding(12.0)
            .gap(12.0)
            .center_y()
            .child(
                text(line)
                    .key("icloud-status")
                    .font(BODY)
                    .color(c.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            )
            .child(buttons),
    );
    let mut out = col()
        .key("icloud-section")
        .w_full()
        .gap(10.0)
        .child(section(
            "iCloud",
            "Keep your notes in iCloud Drive, so every Mac you use has them.",
            c,
        ))
        .child(card);
    if synced && !matches!(p.icloud, Status::Ready(_) | Status::Unsupported) {
        out = out.child(
            text("Until then, changes stay on this Mac and sync when iCloud is back.")
                .key("icloud-paused")
                .font(SMALL)
                .color(danger(dark))
                .wrap()
                .px(4.0),
        );
    }
    if let Some(note) = &p.icloud_note {
        out = out.child(
            text(note.clone())
                .key("icloud-note")
                .role("status")
                .font(SMALL)
                .color(c.secondary)
                .wrap()
                .px(4.0),
        );
    }
    Some(out)
}

fn signed_out_actions(c: &Chrome) -> Vec<El> {
    vec![
        button(c, "icloud-open-settings", "Open System Settings", |s, _| {
            s.open_icloud_settings()
        }),
        button(c, "icloud-check", "Check Again", |s, _| {
            s.check_icloud();
            s.prefs.icloud_note = None;
        }),
    ]
}
