//! How images and attachments look and behave in the page: decoded images drawn full width, file
//! chips with a paperclip, quiet greyed chips for anything missing, and opening a file on click.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use rune::{Color, Icon, ImageLimits, InlineImage, PillStyle, Pixels, Tx, Waker};

use super::Editor;
use super::copy_image::{Converting, Copied};
use super::media::{self, Kind, Unavailable};
use crate::guide::Opens;

/// Images never draw taller than this (points); a tall one is narrowed to fit.
pub const MAX_IMAGE_H: f32 = 720.0;
/// Largest image file read, to draw on the page or to put in a PDF.
pub(crate) const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
/// Decoded images are kept at most this many pixels across (sharp at 2x on a full page).
const DECODE_W: u32 = 1600;
const DECODE_H: u32 = 3200;
/// Image files up to this size decode as the page is drawn; bigger ones decode on a worker
/// thread (when the window gave a waker) while a placeholder of the right shape holds their place.
pub const DECODE_NOW_BYTES: u64 = 256 * 1024;
/// How much of a big image is read up front to learn its size for the placeholder.
const PROBE_BYTES: u64 = 64 * 1024;

/// A paperclip: an attachment chip.
pub static PAPERCLIP: Icon = Icon {
    name: "mm-paperclip",
    view: 16.0,
    body: r#"<path d="M10.5 4.5L5.6 9.4A1.4 1.4 0 0 0 7.6 11.4L12.3 6.7A2.8 2.8 0 0 0 8.3 2.7L3.6 7.4A4.2 4.2 0 0 0 9.5 13.3L13.2 9.6" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// A page with lines: a link to another note.
pub static NOTE: Icon = Icon {
    name: "mm-note",
    view: 16.0,
    body: r#"<path d="M4.75 2.25H11.25A1 1 0 0 1 12.25 3.25V12.75A1 1 0 0 1 11.25 13.75H4.75A1 1 0 0 1 3.75 12.75V3.25A1 1 0 0 1 4.75 2.25Z" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round" fill="none"/><path d="M6 6H10M6 8.5H10M6 11H8.5" stroke="currentColor" stroke-width="1.1" stroke-linecap="round"/>"#,
};

/// A page with a corner folded and a slash: a file or image that isn't there.
pub static MISSING: Icon = Icon {
    name: "mm-missing",
    view: 16.0,
    body: r#"<path d="M9.25 2.25H4.75A1 1 0 0 0 3.75 3.25V12.75A1 1 0 0 0 4.75 13.75H11.25A1 1 0 0 0 12.25 12.75V5.25Z" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round" fill="none"/><path d="M5.5 11.5L10.5 6.5" stroke="currentColor" stroke-width="1.1" stroke-linecap="round"/>"#,
};

/// The page's attachment state: decoded images, and the last problem attaching something (shown
/// above the note until the caret moves).
#[derive(Default)]
pub struct Attachments {
    pub notice: Option<String>,
    /// A link to another note was clicked: the window opens that note (or, when it isn't one of
    /// the notes, the file).
    pub open_note: Option<PathBuf>,
    /// The link that opens settings was clicked (see [`crate::guide`]).
    pub open_settings: bool,
    /// The link that copies the prompt for an agent was clicked (see [`crate::guide`]).
    pub copy_prompt: bool,
    /// The picture (its pill id) just right-clicked, for the menu about to open.
    pub menu_picture: Option<String>,
    /// The picture copied last, and one still being made ready to copy (see
    /// [`super::copy_image`]).
    pub(super) copied: Option<Copied>,
    pub(super) converting: Option<Converting>,
    images: RefCell<HashMap<PathBuf, Decoded>>,
    /// Decodes big images off the main thread. `None` (tests, scenes): everything decodes as
    /// it's drawn.
    background: Option<Background>,
}

struct Background {
    /// Wakes the window when an image is ready.
    wake: Waker,
    done: Arc<Mutex<Vec<Done>>>,
    /// Images waiting to decode, and how many workers are running.
    queue: Arc<Mutex<Queue>>,
}

/// At most this many images decode at once, so a note full of photos doesn't hold dozens of
/// files in memory together.
const DECODE_WORKERS: usize = 2;

#[derive(Default)]
struct Queue {
    jobs: std::collections::VecDeque<(PathBuf, Stamp)>,
    workers: usize,
    /// Most workers that ever ran at once (tests).
    #[cfg(test)]
    peak: usize,
}

impl Background {
    /// Queues `path` and starts a worker when fewer than [`DECODE_WORKERS`] run. False when no
    /// worker could be started and none is running.
    fn decode(&self, path: PathBuf, stamp: Stamp) -> bool {
        let Ok(mut q) = self.queue.lock() else {
            return false;
        };
        q.jobs.push_back((path, stamp));
        if q.workers >= DECODE_WORKERS {
            return true;
        }
        let (queue, done, wake) = (self.queue.clone(), self.done.clone(), self.wake.clone());
        let started = std::thread::Builder::new()
            .name("mm-image-decode".into())
            .spawn(move || work(&queue, &done, &wake));
        match started {
            Ok(_) => {
                q.workers += 1;
                #[cfg(test)]
                {
                    q.peak = q.peak.max(q.workers);
                }
                true
            }
            Err(_) => {
                if q.workers == 0 {
                    q.jobs.pop_back();
                    return false;
                }
                true
            }
        }
    }
}

/// A decode worker: takes images off the queue until it's empty.
fn work(queue: &Mutex<Queue>, done: &Mutex<Vec<Done>>, wake: &Waker) {
    loop {
        let job = match queue.lock() {
            Ok(mut q) => match q.jobs.pop_front() {
                Some(job) => job,
                None => {
                    // Under the lock, so a job queued meanwhile sees this worker gone.
                    q.workers -= 1;
                    return;
                }
            },
            Err(_) => return,
        };
        let (path, stamp) = job;
        let rgba = decode_rgba(&path, stamp.0);
        if let Ok(mut done) = done.lock() {
            done.push(Done { path, stamp, rgba });
        }
        wake();
    }
}

/// A finished background decode.
struct Done {
    path: PathBuf,
    stamp: Stamp,
    rgba: Option<(u32, u32, Vec<u8>)>,
}

type Stamp = (u64, Option<SystemTime>);

/// The file a media pill points at, checked to be inside the note's `folder`.
pub fn resolve(folder: Option<&Path>, target: &str) -> Result<PathBuf, Unavailable> {
    media::resolve(folder.ok_or(Unavailable::NoFolder)?, target)
}

impl Attachments {
    /// Big images decode on a worker thread from now on; `wake` asks for a frame when one is
    /// ready.
    pub fn set_waker(&mut self, wake: Waker) {
        self.background = Some(Background {
            wake,
            done: Arc::default(),
            queue: Arc::default(),
        });
    }

    /// Asks for a frame, when the window gave a way to.
    pub(super) fn waker(&self) -> Option<Waker> {
        self.background.as_ref().map(|bg| bg.wake.clone())
    }

    /// Whether the image at `path` was found not to be one that can be drawn.
    pub(super) fn broken(&self, path: &Path) -> bool {
        matches!(self.decoded(path), Slot::Ready(None))
    }

    /// Everything the page needs to draw the note's images and chips, `width` points wide, for a
    /// note whose file is in `folder` (`None`: not on disk).
    pub fn show(&self, ed: &Editor, folder: Option<&Path>, width: f32) -> Shown {
        self.show_zoomed(ed, folder, width, 1.0)
    }

    /// [`Self::show`] with the page at `zoom`: images narrower than the page grow with it, up
    /// to the page's width.
    pub fn show_zoomed(&self, ed: &Editor, folder: Option<&Path>, width: f32, zoom: f32) -> Shown {
        self.take_finished();
        let mut shown = Shown::default();
        for (range, id) in ed.doc.pills() {
            let Some((kind, target)) = media::parse_id(id) else {
                continue;
            };
            if shown.state.contains_key(id) {
                continue;
            }
            let label = ed.doc.text.get(range.clone()).unwrap_or_default();
            let path = resolve(folder, target);
            let state = match (kind, path) {
                (Kind::File, Ok(path)) if is_note(&path) => PillState::Note,
                (Kind::File, Ok(_)) => PillState::File,
                (Kind::Image, Ok(path)) => match self.decoded(&path) {
                    Slot::Ready(Some(px)) => {
                        shown.put(id, image_box(&px, width, zoom, label));
                        PillState::Image
                    }
                    Slot::Ready(None) => PillState::Unavailable(Unavailable::Unreadable),
                    Slot::Loading(size) => {
                        shown.put(id, placeholder(size, width, zoom, label));
                        PillState::Loading
                    }
                },
                (_, Err(why)) => PillState::Unavailable(why),
            };
            shown.state.insert(id.to_owned(), state);
        }
        shown
    }

    /// The decoded image at `path`, from the cache while the file's size and time are the same.
    /// A big one starts decoding in the background and is [`Slot::Loading`] meanwhile.
    fn decoded(&self, path: &Path) -> Slot {
        let Ok(meta) = std::fs::metadata(path) else {
            return Slot::Ready(None);
        };
        let stamp = (meta.len(), meta.modified().ok());
        let mut cache = self.images.borrow_mut();
        if let Some(d) = cache.get(path)
            && d.stamp == stamp
        {
            return d.slot.clone();
        }
        let slot = match &self.background {
            Some(bg) if meta.len() > DECODE_NOW_BYTES && meta.len() <= MAX_IMAGE_BYTES => {
                let size = probe(path);
                if bg.decode(path.to_path_buf(), stamp) {
                    Slot::Loading(size)
                } else {
                    Slot::Ready(decode(path, meta.len()))
                }
            }
            _ => Slot::Ready(decode(path, meta.len())),
        };
        cache.insert(
            path.to_path_buf(),
            Decoded {
                stamp,
                slot: slot.clone(),
            },
        );
        slot
    }

    /// Every frame: true when a background decode finished, so the page is drawn again.
    pub fn poll(&self) -> bool {
        self.take_finished()
    }

    /// Moves finished background decodes into the cache (unless the file changed meanwhile).
    fn take_finished(&self) -> bool {
        let Some(bg) = &self.background else {
            return false;
        };
        let finished = match bg.done.lock() {
            Ok(mut done) => std::mem::take(&mut *done),
            Err(_) => return false,
        };
        let any = !finished.is_empty();
        let mut cache = self.images.borrow_mut();
        for d in finished {
            if let Some(entry) = cache.get_mut(&d.path)
                && entry.stamp == d.stamp
            {
                entry.slot = Slot::Ready(d.rgba.map(|(w, h, rgba)| pixels(w, h, rgba)));
            }
        }
        any
    }

    /// Most decode workers that ran at once (tests).
    #[cfg(test)]
    pub fn peak_workers(&self) -> usize {
        self.background
            .as_ref()
            .and_then(|bg| bg.queue.lock().ok().map(|q| q.peak))
            .unwrap_or(0)
    }

    /// Images still decoding in the background (tests wait on it).
    #[cfg(test)]
    pub fn loading(&self) -> usize {
        self.take_finished();
        self.images
            .borrow()
            .values()
            .filter(|d| matches!(d.slot, Slot::Loading(_)))
            .count()
    }
}

/// Extensions the system would run, install or follow rather than show: scripts, launchers,
/// installers, link files, and pages a browser would run script in. Their chips reveal the file in Finder instead of opening it.
const NEVER_OPEN: &[&str] = &[
    "command",
    "tool",
    "terminal",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "jar",
    "pkg",
    "mpkg",
    "webloc",
    "inetloc",
    "url",
    "fileloc",
    "desktop",
    "app",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "prefpane",
    "mobileconfig",
    "dmg",
    "exe",
    "msi",
    "bat",
    "cmd",
    "ps1",
    "vbs",
    "appimage",
    "run",
    "bin",
    "py",
    "pl",
    "rb",
    "js",
    "jsa",
    "osax",
    "kext",
    "plugin",
    "service",
    "alias",
    // Web pages and SVG open in the browser as file:// pages, which can run script; a shortcut
    // opens the Shortcuts import.
    "html",
    "htm",
    "xhtml",
    "shtml",
    "webarchive",
    "svg",
    "svgz",
    "shortcut",
];

/// Whether `path` can be handed to the system's app for it: not executable, and not a type
/// the system would run, install or follow. Goes by the file on disk, never the chip's label.
pub fn opens_safely(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if NEVER_OPEN.contains(&ext.as_str()) {
        return false;
    }
    match std::fs::metadata(path) {
        Ok(m) => !executable(&m) && !finder_alias(path),
        Err(_) => false,
    }
}

/// A macOS Finder alias: a bookmark file, usually with no extension, that opens what it points
/// at. Its data starts with `book` and `mark` headers.
fn finder_alias(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 16];
    let Ok(mut f) = std::fs::File::open(path) else {
        return true;
    };
    match f.read(&mut head) {
        Ok(n) if n >= 12 => &head[..4] == b"book" && &head[8..12] == b"mark",
        Ok(_) => false,
        Err(_) => true,
    }
}

#[cfg(unix)]
fn executable(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}

/// A Markdown file: a link to it is a link to another note.
pub fn is_note(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// A click on a pill: the settings link asks the window to open settings
/// ([`Attachments::open_settings`]), and its other one copies the prompt for an agent; one of the setup guide's web pages opens in the browser; a
/// link to another note asks the window to open it
/// ([`Attachments::open_note`]); an attachment inside the note's `folder` opens with the
/// system's app for it, or, when it's something the system would run (see [`opens_safely`]), is
/// shown in Finder instead. True when the click was ours.
pub fn press(folder: Option<&Path>, id: &str, att: &mut Attachments, tx: &mut Tx) -> bool {
    match crate::guide::opened_by(id) {
        Some(Opens::Settings) => {
            att.open_settings = true;
            return true;
        }
        Some(Opens::Prompt) => {
            att.copy_prompt = true;
            return true;
        }
        Some(Opens::Page(url)) => {
            let _ = tx.open_url(url);
            return true;
        }
        None => {}
    }
    match media::parse_id(id) {
        Some((Kind::File, target)) => {
            if let Ok(path) = resolve(folder, target) {
                if is_note(&path) {
                    att.open_note = Some(path);
                } else if opens_safely(&path) {
                    let _ = tx.open_path(path);
                } else {
                    let _ = tx.reveal_path(path);
                }
            }
            // A missing file does nothing; its chip already says it's missing.
            true
        }
        // Images and other pills leave the click to the caret.
        _ => false,
    }
}

struct Decoded {
    stamp: Stamp,
    slot: Slot,
}

/// An image in the cache.
#[derive(Clone)]
enum Slot {
    /// Decoded (`None`: it couldn't be).
    Ready(Option<Pixels>),
    /// Decoding in the background; its pixel size when the header said.
    Loading(Option<(u32, u32)>),
}

fn decode(path: &Path, len: u64) -> Option<Pixels> {
    decode_rgba(path, len).map(|(w, h, rgba)| pixels(w, h, rgba))
}

/// The image's pixels, at most [`DECODE_W`]×[`DECODE_H`]. Runs on any thread.
fn decode_rgba(path: &Path, len: u64) -> Option<(u32, u32, Vec<u8>)> {
    if len == 0 || len > MAX_IMAGE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let (w, h, rgba) =
        rune::raster_rgba_contain(&bytes, DECODE_W, DECODE_H, ImageLimits::new()).ok()?;
    (w > 0 && h > 0).then_some((w, h, rgba))
}

fn pixels(w: u32, h: u32, rgba: Vec<u8>) -> Pixels {
    let px = Pixels::new();
    px.set(w, h, rgba);
    px
}

/// The image's upright pixel size from the start of its file, without decoding it.
fn probe(path: &Path) -> Option<(u32, u32)> {
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(PROBE_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    let info = rune::probe_raster(&head, ImageLimits::new()).ok()?;
    let [w, h] = info.upright_size.unwrap_or(info.encoded_size);
    Some((w, h))
}

/// A faint box the size the image will be (3:2 when its size isn't known yet).
fn placeholder(
    size: Option<(u32, u32)>,
    width: f32,
    zoom: f32,
    label: &str,
) -> (InlineImage, (f32, f32)) {
    let (pw, ph) = size.unwrap_or((1500, 1000));
    let (w, h) = image_size_at(pw, ph, width, zoom);
    let px = pixels(1, 1, vec![128, 128, 128, 28]);
    let image = InlineImage::new(px, w, h, 0.0).label(format!("Loading image: {label}"));
    (image, (w, h))
}

/// The image's box with the page at `zoom`. At actual size (`zoom` 1) it is the page's width (or
/// the image's own, when smaller), at most [`MAX_IMAGE_H`] tall. The image's own size and the
/// height limit grow with `zoom`, and it still never gets wider than the page.
pub fn image_size_at(px_w: u32, px_h: u32, width: f32, zoom: f32) -> (f32, f32) {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let (pw, ph) = (px_w.max(1) as f32, px_h.max(1) as f32);
    let mut w = width.max(1.0).min(pw * zoom);
    let mut h = w * ph / pw;
    let max_h = MAX_IMAGE_H * zoom;
    if h > max_h {
        h = max_h;
        w = h * pw / ph;
    }
    (w, h)
}

fn image_box(px: &Pixels, width: f32, zoom: f32, label: &str) -> (InlineImage, (f32, f32)) {
    let (pw, ph) = px.size();
    let (w, h) = image_size_at(pw, ph, width, zoom);
    let image = InlineImage::new(px.clone(), w, h, 0.0).label(format!("Image: {label}"));
    (image, (w, h))
}

/// How a media pill is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PillState {
    /// Drawn as the decoded image.
    Image,
    /// A big image still decoding: a faint box its size holds its place.
    Loading,
    /// An attachment chip that opens its file.
    File,
    /// A link to another note: opens it in mindmirror.
    Note,
    /// A quiet chip: the file isn't there, can't be read, or is outside the note's folder.
    Unavailable(Unavailable),
}

/// What [`Attachments::show`] worked out for one frame.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    images: HashMap<String, (InlineImage, (f32, f32))>,
    state: HashMap<String, PillState>,
}

impl Shown {
    fn put(&mut self, id: &str, image: (InlineImage, (f32, f32))) {
        self.images.insert(id.to_owned(), image);
    }

    /// Draws pill `id`, which isn't an attachment, as `image`.
    pub fn put_inline(&mut self, id: &str, image: InlineImage) {
        self.put(id, (image, (0.0, 0.0)));
    }

    /// The size an image pill is drawn at, in points (tests).
    #[cfg(test)]
    pub fn size(&self, id: &str) -> Option<(f32, f32)> {
        self.images.get(id).map(|(_, size)| *size)
    }

    pub fn image(&self, id: &str) -> Option<InlineImage> {
        self.images.get(id).map(|(image, _)| image.clone())
    }

    /// How the pill `id` is drawn.
    #[cfg(test)]
    pub fn state(&self, id: &str) -> Option<&PillState> {
        self.state.get(id)
    }

    /// The chip look for a pill: a paperclip on attachments, greyed with a crossed page when
    /// unavailable, and Rune's default for every other pill.
    pub fn pill_style(&self, id: &str, secondary: Color) -> PillStyle {
        match self.state.get(id) {
            Some(PillState::File) => PillStyle::new().icon(&PAPERCLIP),
            Some(PillState::Note) => PillStyle::new().icon(&NOTE),
            Some(PillState::Unavailable(_)) => PillStyle::new()
                .icon(&MISSING)
                .fg(secondary)
                .bg(Color::TRANSPARENT)
                .ring(secondary.alpha(0.35), 1.0),
            _ => PillStyle::new(),
        }
    }
}
