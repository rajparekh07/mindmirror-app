//! Copying a picture out of a note, so other apps paste the picture itself.
//!
//! A click on a picture selects it. ⌘C, the Edit menu's Copy and Copy Image in its right-click
//! menu then put the picture's file on the clipboard, at its full size: a PNG as it is, any other
//! kind turned into a PNG, which is what other apps take. A selection with text in it still
//! copies its text.
//!
//! Turning a big photo into a PNG can take a second, so it runs on a thread of its own.
//! Until it's done the clipboard holds what a copy of the selection always has (the picture's
//! name, and the picture for a paste into a note), never what was copied before. The PNG then
//! takes its place, unless something else was copied meanwhile.
//!
//! Pasted back into the same note, a copied picture links to the file it came from; in another
//! note the original file is copied in, not the PNG made for the clipboard.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rune::{ClipboardContent, ClipboardImage, ImageLimits, PopupItem, PopupMenu, Tx};

use super::Editor;
use super::attach::{Attach, Attached, attach_paths};
use super::attachments::{self, Attachments, MAX_IMAGE_BYTES};
use super::media::{self, Kind, Media, Unavailable};
use crate::notes::NoteId;

/// The id of the menu's Copy Image: this, then the picture's pill id.
const ITEM: &str = "copy-image:";
/// The longest side a picture is copied at: its own, or, when its PNG passes the clipboard's
/// limit, the first of these it fits at.
const SIDES: [u32; 3] = [u32::MAX, 4096, 2048];

/// `Some(id)` when `id` is a picture's pill id.
pub fn picture(id: &str) -> Option<&str> {
    matches!(media::parse_id(id), Some((Kind::Image, _))).then_some(id)
}

impl Editor {
    /// Selects the picture `id`: the one nearest byte `near` when the note shows it more than
    /// once. False when it isn't in the note.
    pub fn select_picture(&mut self, id: &str, near: Option<usize>) -> bool {
        let near = near.unwrap_or(0);
        let found = self
            .doc
            .pills()
            .filter(|(_, pill)| *pill == id)
            .map(|(range, _)| range)
            .min_by_key(|r| near.abs_diff(r.start).min(near.abs_diff(r.end)));
        let Some(range) = found else {
            return false;
        };
        self.doc.set_selection(range.start, range.end);
        true
    }

    /// The pointer let go: a click on a picture selects it, so ⌘C copies it. A drag that
    /// selected something keeps what it selected.
    pub fn release_picture(&mut self) {
        let Some(id) = self.pressed_picture.take() else {
            return;
        };
        let (a, b) = self.doc.range();
        if a == b {
            self.select_picture(&id, Some(a));
        }
    }

    /// The picture that is all the selection holds, besides spaces and line breaks around it:
    /// where it is, and its id.
    pub fn selected_picture(&self) -> Option<(Range<usize>, &str)> {
        if self.doc.has_extra_carets() {
            return None;
        }
        let (a, b) = self.doc.range();
        let (range, id) = self
            .doc
            .pills()
            .find(|(r, _)| a <= r.start && r.end <= b && r.start < r.end)?;
        let blank = |from, to| {
            let text = self.doc.text.get(from..to);
            text.is_some_and(|t| t.trim().is_empty())
        };
        let alone = blank(a, range.start) && blank(range.end, b);
        picture(id).filter(|_| alone).map(|id| (range, id))
    }
}

/// A picture in a note, to copy.
#[derive(Clone, Debug)]
struct Picture {
    /// Its file, links followed.
    path: PathBuf,
    media: Media,
    /// The note it's in.
    note: Option<NoteId>,
}

/// The picture copied last, to know it again in a paste.
#[derive(Debug)]
pub struct Copied {
    picture: Picture,
    /// The PNG that went on the clipboard, hashed.
    png: u64,
}

fn hash(image: &ClipboardImage) -> u64 {
    let mut h = DefaultHasher::new();
    image.png().hash(&mut h);
    h.finish()
}

/// A picture being turned into a PNG on its own thread.
#[derive(Debug)]
pub struct Converting {
    picture: Picture,
    done: Arc<Mutex<Option<Option<ClipboardImage>>>>,
}

enum Copy {
    /// The picture, for the clipboard.
    Now(ClipboardContent),
    /// Its PNG is being made: [`poll`] copies it.
    Soon,
}

/// Copies the note's selection when all it holds is a picture: what goes on the clipboard, or
/// `None` for the copy every selection gets (also while the picture's PNG is being made).
pub fn copy_selection(a: &mut Attach<'_>) -> Option<ClipboardContent> {
    // A note that isn't on disk has no files to copy.
    a.files.folder()?;
    let id = a.ed.selected_picture()?.1.to_owned();
    match copy(a, &id) {
        Ok(Copy::Now(content)) => Some(content),
        Ok(Copy::Soon) => None,
        Err(why) => {
            a.att.notice = Some(why);
            None
        }
    }
}

/// `menu` with Copy Image under Copy, for the picture `id`; unchanged when its file isn't there.
pub fn with_item(menu: PopupMenu, folder: Option<&Path>, id: &str) -> PopupMenu {
    let there = match media::parse_id(id) {
        Some((Kind::Image, target)) => attachments::resolve(folder, target).is_ok(),
        _ => false,
    };
    if !there {
        return menu;
    }
    crate::menus::append(PopupMenu::new(), &menu, |after| {
        (after == "copy").then(|| PopupItem::new(format!("{ITEM}{id}"), "Copy Image"))
    })
}

/// A pick in the note's menu: copies the picture when it was Copy Image. False when it wasn't.
pub fn pick(a: &mut Attach<'_>, item: &str, tx: &mut Tx) -> bool {
    let Some(id) = item.strip_prefix(ITEM) else {
        return false;
    };
    let selected = a.ed.selected_picture().is_some_and(|(_, p)| p == id);
    if !selected && !a.ed.select_picture(id, None) {
        return true;
    }
    match copy(a, id) {
        Ok(Copy::Now(content)) => tx.copy_rich(content),
        Ok(Copy::Soon) => tx.copy_rich(
            ClipboardContent::new(a.ed.doc.selected()).with_html(a.ed.doc.selected_html()),
        ),
        Err(why) => a.att.notice = Some(why),
    }
    true
}

fn failed(why: &str) -> String {
    format!("Couldn't copy the picture: {why}.")
}

fn copy(a: &mut Attach<'_>, id: &str) -> Result<Copy, String> {
    a.att.converting = None;
    let Some((Kind::Image, target)) = media::parse_id(id) else {
        return Err(failed("it isn't a picture"));
    };
    let path = attachments::resolve(a.files.folder().as_deref(), target).map_err(|why| {
        failed(match why {
            Unavailable::Missing => "its file is missing",
            Unavailable::Outside => "its file is outside the notes folder",
            Unavailable::Unreadable | Unavailable::NoFolder => "its file can't be read",
        })
    })?;
    if a.att.broken(&path) {
        return Err(failed("its file can't be read"));
    }
    let bytes: Arc<[u8]> = match std::fs::metadata(&path) {
        Ok(m) if m.len() > MAX_IMAGE_BYTES => return Err(failed("it's too large")),
        Ok(_) => std::fs::read(&path).map_err(|_| failed("its file can't be read"))?,
        Err(_) => return Err(failed("its file can't be read")),
    }
    .into();
    let label = a.ed.doc.pills().find(|(_, pill)| *pill == id);
    let label = label.and_then(|(r, _)| a.ed.doc.text.get(r));
    let picture = Picture {
        path,
        media: Media {
            kind: Kind::Image,
            target: target.to_owned(),
            label: label.unwrap_or_default().to_owned(),
        },
        note: a.note,
    };
    if let Some(png) = ClipboardImage::from_png(bytes.clone()) {
        return Ok(Copy::Now(a.att.copied(picture, png)));
    }
    if let Some(wake) = a.att.waker() {
        let done = Arc::new(Mutex::new(None));
        let (out, bytes) = (done.clone(), bytes.clone());
        let started = std::thread::Builder::new()
            .name("mm-image-copy".into())
            .spawn(move || {
                let png = to_png(&bytes);
                if let Ok(mut out) = out.lock() {
                    *out = Some(png);
                }
                wake();
            });
        if started.is_ok() {
            a.att.converting = Some(Converting { picture, done });
            return Ok(Copy::Soon);
        }
    }
    let png = to_png(&bytes).ok_or_else(|| failed("its file can't be read"))?;
    Ok(Copy::Now(a.att.copied(picture, png)))
}

/// The picture in `bytes`, upright and at its full size, as a PNG the clipboard takes. Runs on
/// any thread.
fn to_png(bytes: &[u8]) -> Option<ClipboardImage> {
    SIDES.iter().find_map(|&side| {
        let (w, h, rgba) = rune::raster_rgba_contain(bytes, side, side, ImageLimits::new()).ok()?;
        ClipboardImage::from_png(encode_png(w, h, &rgba)?)
    })
}

/// `rgba` as an sRGB PNG, made fast rather than small: Rune's own encoder takes several seconds
/// for a phone's photo, and this about half of one, for a file about as big.
pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let pixels = rgba.as_chunks::<4>().0;
    let opaque = pixels.iter().all(|p| p[3] == 255);
    let depth = if opaque { 3 } else { 4 };
    let bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|p| p[..depth].iter().copied())
        .collect();
    let width = (w as usize).checked_mul(depth)?;
    if width == 0 || bytes.len() != width.checked_mul(h as usize)? {
        return None;
    }
    // Every row is what changed from the row above it (PNG's Up filter).
    let mut rows = Vec::with_capacity(bytes.len() + h as usize);
    let first = vec![0; width];
    let mut above = &first[..];
    for row in bytes.chunks_exact(width) {
        rows.push(2);
        rows.extend(row.iter().zip(above).map(|(a, b)| a.wrapping_sub(*b)));
        above = row;
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| -> Option<()> {
        out.extend(u32::try_from(data.len()).ok()?.to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let crc = rune_deflate::crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
        Some(())
    };
    let mut header = Vec::with_capacity(13);
    header.extend(w.to_be_bytes());
    header.extend(h.to_be_bytes());
    // 8 bits a channel, RGB or RGBA, not interlaced.
    header.extend([8, if opaque { 2 } else { 6 }, 0, 0, 0]);
    chunk(b"IHDR", &header)?;
    chunk(b"sRGB", &[0])?;
    chunk(b"IDAT", &rune_deflate::compress_zlib(&rows, 1))?;
    chunk(b"IEND", &[])?;
    Some(out)
}

impl Attachments {
    /// `png` for the clipboard, remembered as `picture`'s.
    fn copied(&mut self, picture: Picture, png: ClipboardImage) -> ClipboardContent {
        self.copied = Some(Copied {
            picture,
            png: hash(&png),
        });
        ClipboardContent::default().with_image(png)
    }
}

/// Every frame: copies a picture whose PNG is ready. True when the page needs drawing again.
pub fn poll<S: 'static>(s: &mut S, att: fn(&mut S) -> &mut Attachments, tx: &mut Tx) -> bool {
    let a = att(s);
    let finished = a.converting.as_ref().and_then(|c| {
        let mut done = c.done.lock().ok()?;
        done.take()
    });
    let Some(png) = finished else {
        return false;
    };
    let Some(Converting { picture, .. }) = a.converting.take() else {
        return false;
    };
    let Some(png) = png else {
        a.notice = Some(failed("its file can't be read"));
        return true;
    };
    // Only over our own copy of it: something else may have been copied since.
    tx.read_clipboard(move |s: &mut S, now, tx| {
        if now.has_own_pills() && now.text().trim() == picture.media.label.trim() {
            let content = att(s).copied(picture, png);
            tx.copy_rich(content);
        }
    });
    false
}

/// A paste of the picture copied last: a link to the same file in the same note, else a copy of
/// the original file. `None` for any other paste.
pub fn paste(a: &mut Attach<'_>, content: &ClipboardContent) -> Option<Attached> {
    let image = content.image().filter(|_| content.files().is_empty())?;
    let Copied { picture, .. } = a.att.copied.as_ref().filter(|c| c.png == hash(image))?;
    let Picture { path, media, note } = picture;
    let here = attachments::resolve(a.files.folder().as_deref(), &media.target);
    if note.is_some() && *note == a.note && here.as_ref() == Ok(path) {
        let added = vec![media.clone()];
        a.ed.insert_media(&added);
        return Some(Attached {
            added,
            problems: Vec::new(),
        });
    }
    // Still the file that was copied, not a link put in its place.
    if path.canonicalize().ok().as_ref() != Some(path) {
        return None;
    }
    Some(attach_paths(
        a.ed,
        a.files.as_mut(),
        std::slice::from_ref(path),
    ))
}
