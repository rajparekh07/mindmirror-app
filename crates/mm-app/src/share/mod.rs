//! Sharing a note: the Share button beside History at the far end of the page's bar, as in
//! Notes, and its menu.
//!
//! - **Share…** (macOS) opens the system share sheet (Mail, Messages, AirDrop, Notes, ...) for
//!   the note as a Markdown file, with the images and files it links.
//! - **Export as Markdown** saves the note as a `.md` file in Downloads, with the images and
//!   files it links copied into a folder beside it, then shows it in Finder.
//! - **Export as PDF** saves the note as a PDF in Downloads ([`pdf`]), with its images, then
//!   shows it in Finder. Text the PDF's base fonts lack (Hindi, emoji, ...) is drawn with the
//!   computer's own fonts ([`glyphs`]).
//!
//! Every way out goes through [`export::export_markdown`]: an agent's kept card leaves as the
//! text it shows rather than its A2UI JSON, and a mention leaves as `@name`. The note itself never
//! changes. A link to another note leaves as its words: that note isn't copied or shared. A file
//! that's there already isn't replaced: the export gets " 2", " 3", ... instead. The note is read
//! when the item is picked and written on a worker thread ([`Jobs`]), so the window keeps
//! drawing while a long note is exported.
//!
//! This file holds the button, its menu and the jobs. [`export`] makes the Markdown that leaves,
//! and [`files`] names and writes the files.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rune::{El, Icon, PopupItem, PopupMenu, Share, ShareError, Tx, Waker};

use crate::State;
use files::{write_markdown, write_markdown_with_files, write_pdf};

mod export;
mod files;
mod glyphs;
mod pdf;
mod widths;

/// The Share button's key in the page bar (the menu and the share sheet hang from it).
pub const KEY: &str = "share";

/// The menu's items.
pub const MENU_SHARE: &str = "share-sheet";
pub const MENU_MARKDOWN: &str = "export-markdown";
pub const MENU_PDF: &str = "export-pdf";

/// A box with an arrow out of its top: Share, as in Notes.
pub static SHARE_ICON: Icon = Icon {
    name: "mm-share",
    view: 16.0,
    body: r#"<path d="M5.5 6.25H4.25A1.25 1.25 0 0 0 3 7.5V13A1.25 1.25 0 0 0 4.25 14.25H11.75A1.25 1.25 0 0 0 13 13V7.5A1.25 1.25 0 0 0 11.75 6.25H10.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M8 1.75V9.5M5.5 4.25L8 1.75L10.5 4.25" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// The Share button: a box with an arrow, as a glass button in the bar's trailing capsule
/// beside History. It opens [`menu`] under itself.
pub fn button(c: &crate::shell::Chrome, g: &crate::toolbar::Glass) -> El {
    crate::toolbar::button(
        c,
        g,
        KEY,
        "Share",
        None,
        crate::toolbar::glyph(&SHARE_ICON),
        open_menu,
    )
    .help("Share or export this note")
    .press_on_return()
}

/// The Share menu. `sheet`: the system share sheet is there (macOS).
pub fn menu(sheet: bool) -> PopupMenu {
    let mut m = PopupMenu::new();
    if sheet {
        m = m.item(PopupItem::new(MENU_SHARE, "Share…")).separator();
    }
    m.item(PopupItem::new(MENU_MARKDOWN, "Export as Markdown"))
        .item(PopupItem::new(MENU_PDF, "Export as PDF"))
}

#[cfg(test)]
thread_local! {
    /// Where a test's exports go, in place of Downloads.
    static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    /// A test's menu offers Share… off macOS too.
    static TEST_SHEET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the menu offers the system share sheet: macOS has one.
fn sheet_here() -> bool {
    #[cfg(test)]
    if TEST_SHEET.with(|t| t.get()) {
        return true;
    }
    cfg!(target_os = "macos")
}

/// The Share button's press: its menu, under the button.
pub fn open_menu(_: &mut State, tx: &mut Tx) {
    tx.popup_menu(menu(sheet_here()), KEY, |s: &mut State, picked, _| {
        if let Some(p) = picked {
            pick(s, p, &export_dir());
        }
    });
}

/// What the Share menu does with the item picked: the open note is read now, and written off the
/// UI thread ([`Jobs`]), exports into `dir`. [`poll`] then shows the file in Finder, or opens the
/// share sheet, and the status line under the search field says where it went, or what went
/// wrong.
pub fn pick(s: &mut State, picked: &str, dir: &Path) {
    let what = match picked {
        MENU_MARKDOWN => What::Markdown,
        MENU_PDF => What::Pdf,
        MENU_SHARE => What::Sheet,
        _ => return,
    };
    let note = Source::of(s);
    s.share_jobs.start(what, note, dir.to_owned());
}

/// The open note, as the menu exports it.
pub struct Source {
    pub title: String,
    pub markdown: String,
    /// The notes folder its links are relative to; `None` while notes are only in memory.
    pub folder: Option<PathBuf>,
}

impl Source {
    fn of(s: &State) -> Source {
        let open = s.notes.open();
        Source {
            title: open.title(),
            markdown: open.editor.to_markdown(),
            folder: match &s.disk {
                crate::Disk::Open(lib) => Some(lib.root().to_path_buf()),
                _ => None,
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Off the UI thread
// ---------------------------------------------------------------------------------------------

/// Exports and shares being written on worker threads, so a long note with big pictures never
/// holds up typing, and the ones finished, waiting for [`poll`].
#[derive(Default)]
pub struct Jobs {
    done: Arc<Mutex<Vec<Done>>>,
    /// Asks for a frame when one finishes. `None` (tests, scenes): the next frame finds it.
    wake: Option<Waker>,
    running: usize,
    /// The files handed to the last share sheet (tests).
    #[cfg(test)]
    shared: Vec<PathBuf>,
    /// The next jobs' workers can't start (tests).
    #[cfg(test)]
    no_worker: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Markdown,
    Pdf,
    Sheet,
}

/// A finished job: what it was, for which note, and the file written or why not.
struct Done {
    what: What,
    title: String,
    dir: PathBuf,
    result: Result<Written, String>,
}

/// What a job wrote: the note's file, and for the share sheet the pictures and attachments that
/// go along with it.
#[derive(Debug)]
struct Written {
    file: PathBuf,
    also: Vec<PathBuf>,
}

impl Jobs {
    pub fn set_waker(&mut self, wake: Waker) {
        self.wake = Some(wake);
    }

    /// Whether a job is still being written.
    pub fn busy(&self) -> bool {
        self.running > 0
    }

    fn start(&mut self, what: What, note: Source, dir: PathBuf) {
        let (done, wake) = (self.done.clone(), self.wake.clone());
        let title = note.title.clone();
        let worker = std::thread::Builder::new().name("mm-share".into());
        // No computer has room for a stack this big, so the worker can't start.
        #[cfg(test)]
        let worker = if self.no_worker {
            worker.stack_size(usize::MAX / 2)
        } else {
            worker
        };
        let started = worker.spawn(move || {
            let result = write(what, &dir, &note);
            if let Ok(mut d) = done.lock() {
                d.push(Done {
                    what,
                    title: note.title,
                    dir,
                    result,
                });
            }
            if let Some(wake) = wake {
                wake();
            }
        });
        // Counted even when it couldn't start: [`poll`] takes one off for every job it finds done.
        self.running += 1;
        match started {
            Ok(_) => {}
            Err(e) => {
                if let Ok(mut d) = self.done.lock() {
                    d.push(Done {
                        what,
                        title,
                        dir: PathBuf::new(),
                        result: Err(e.to_string()),
                    });
                }
            }
        }
    }
}

/// Writes what was picked: an export into `dir`, or the share sheet's files into a fresh
/// temporary folder.
fn write(what: What, dir: &Path, note: &Source) -> Result<Written, String> {
    match what {
        What::Markdown => write_markdown(dir, note).map(|file| Written {
            file,
            also: Vec::new(),
        }),
        What::Pdf => write_pdf(dir, note).map(|file| Written {
            file,
            also: Vec::new(),
        }),
        What::Sheet => {
            // The note's pictures and attachments go along, so Mail or AirDrop send them with
            // it. Other notes it links to don't: they leave as their words.
            let dir = share_dir().map_err(|e| e.to_string())?;
            write_markdown_with_files(&dir, note).map(|(file, also)| Written { file, also })
        }
    }
}

/// Every frame: finished exports are shown in Finder and named in the status line, and a note
/// ready to share opens the share sheet under the Share button. True when one finished.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let done: Vec<Done> = match s.share_jobs.done.lock() {
        Ok(mut d) => std::mem::take(&mut *d),
        Err(_) => return false,
    };
    let any = !done.is_empty();
    for d in done {
        s.share_jobs.running = s.share_jobs.running.saturating_sub(1);
        finish(s, d, tx);
    }
    any
}

fn finish(s: &mut State, d: Done, tx: &mut Tx) {
    let w = match d.result {
        Ok(w) => w,
        Err(e) => return s.say(format!("Couldn't share the note: {e}"), true),
    };
    match d.what {
        What::Sheet => {
            #[cfg(test)]
            {
                s.share_jobs.shared = std::iter::once(w.file.clone())
                    .chain(w.also.iter().cloned())
                    .collect();
            }
            let mut share = Share::new().title(d.title).file(w.file);
            for f in w.also {
                share = share.file(f);
            }
            // The sheet itself is the answer; only a sheet that couldn't open says why.
            tx.share(share, KEY, |s: &mut State, result, _| match result {
                Ok(_) => {}
                Err(ShareError::Busy) => s.say("A share sheet is already open.", true),
                Err(ShareError::Empty) => {}
                Err(ShareError::Unsupported(_)) => s.say(
                    "Couldn't share the note: the share sheet isn't available here",
                    true,
                ),
                Err(ShareError::Failed(why)) => {
                    s.say(format!("Couldn't share the note: {why}"), true)
                }
            });
        }
        What::Markdown | What::Pdf => {
            // Finder selects the file; where nothing can be asked, the status line says enough.
            let _ = tx.reveal_path(&w.file);
            s.say(
                format!("Exported “{}” to {}.", file_name(&w.file), place(&d.dir)),
                true,
            );
        }
    }
}

/// A fresh folder under the temporary folder for one share. Folders from earlier shares are
/// removed once they're a day old (a share can still be reading its file a while after the
/// sheet closes, as AirDrop does).
fn share_dir() -> std::io::Result<PathBuf> {
    let root = std::env::temp_dir().join("mindmirror-share");
    if let Ok(entries) = std::fs::read_dir(&root) {
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        for e in entries.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > day);
            if old && e.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // Two shares in one nanosecond on two threads still get two folders.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = root.join(format!("{}-{stamp}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Where the menu's exports go: [`downloads`] (a test's own folder in tests).
fn export_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = TEST_DIR.with(|d| d.borrow().clone()) {
        return d;
    }
    downloads()
}

/// Where exports go: Downloads, or the home folder when there's no Downloads folder.
pub fn downloads() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home {
        Some(h) if h.join("Downloads").is_dir() => h.join("Downloads"),
        Some(h) => h,
        None => std::env::temp_dir(),
    }
}

/// "Downloads" for the Downloads folder, else the folder's path.
fn place(dir: &Path) -> String {
    match dir.file_name().and_then(|n| n.to_str()) {
        Some("Downloads") => "Downloads".into(),
        _ => dir.display().to_string(),
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
