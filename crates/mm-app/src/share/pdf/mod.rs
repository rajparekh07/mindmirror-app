//! A note as a PDF: its text laid out on A4 pages, with its images.
//!
//! Text uses the base fonts every reader has (Helvetica in four faces and Courier) wherever they
//! can print it: they cover the Windows-1252 letters (Western European text, Estonian included,
//! curly quotes, dashes, bullets, €), and need no embedding. Anything else (Hindi, emoji,
//! Cyrillic, Chinese, ...) is shaped in the computer's own fonts and embedded ([`super::glyphs`]);
//! with no font for it at all, it prints as `?`. An image on a line of its own is drawn as wide
//! as the text (photos as JPEG); pages are numbered at the foot, and every stream is compressed.
//!
//! Input is the export's Markdown ([`super::export::export_markdown`]): the note's own dialect
//! (`crate::editor::markdown`) with agent cards already turned into text.
//!
//! [`blocks`] reads the Markdown as blocks, [`text`] turns a line into spans and wraps them,
//! [`layout`] puts them on pages and writes the file, and [`image`] compresses the pictures.

use std::path::Path;

use super::glyphs::Fallback;
use blocks::blocks;
use layout::Doc;

mod blocks;
mod image;
mod layout;
mod text;

pub(super) use image::image_object;

/// A4, in points.
const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN_X: f32 = 64.0;
const MARGIN_TOP: f32 = 64.0;
const MARGIN_BOTTOM: f32 = 64.0;
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN_X;

const BODY: f32 = 11.0;
const BODY_LH: f32 = 15.5;
const CODE: f32 = 9.5;
const CODE_LH: f32 = 13.0;
/// Table cells: their text, its lines and the space at each side.
const CELL: f32 = 10.0;
const CELL_LH: f32 = 14.0;
const CELL_PAD: f32 = 6.0;
/// The longest word a table's column always makes room for; a longer one may break.
const MAX_WORD_W: f32 = 50.0;
/// Heading sizes for `#` to `######`.
const HEADINGS: [f32; 6] = [20.0, 16.0, 13.5, 12.0, 11.0, 11.0];
/// Indent per list level.
const INDENT: f32 = 18.0;
/// Grey of secondary text (image lines, page numbers, done tasks' boxes).
const GREY: f32 = 0.45;
/// Most pages one export writes, so a huge note can't make a huge file.
const MAX_PAGES: usize = 500;
/// Images: the most pixels a side keeps, the most per PDF. The largest file read is the page's
/// own limit ([`crate::editor::attachments::MAX_IMAGE_BYTES`]).
const IMAGE_PX: u32 = 1600;
const MAX_IMAGES: usize = 200;
/// Most bytes of pictures one PDF holds. Past it, the next pictures print as their names.
const MAX_IMAGE_TOTAL: usize = 256 * 1024 * 1024;
/// Most lines one table cell prints, so every row fits on a page.
const MAX_CELL_LINES: usize = 40;

/// `md` as a PDF titled `title`. Images whose links resolve inside `folder` (the notes folder)
/// are drawn; text the base fonts lack is drawn with the computer's fonts ([`glyphs`]).
pub fn to_pdf(title: &str, md: &str, folder: Option<&Path>) -> Vec<u8> {
    render(title, md, folder, Fallback::system())
}

fn render(title: &str, md: &str, folder: Option<&Path>, fallback: Fallback) -> Vec<u8> {
    render_within(title, md, folder, fallback, MAX_IMAGE_TOTAL)
}

/// [`render`] holding at most `image_budget` bytes of pictures.
fn render_within(
    title: &str,
    md: &str,
    folder: Option<&Path>,
    fallback: Fallback,
    image_budget: usize,
) -> Vec<u8> {
    let mut doc = Doc::new(fallback, folder);
    doc.image_budget = image_budget;
    for block in blocks(md) {
        if doc.pages.len() >= MAX_PAGES {
            break;
        }
        doc.block(&block);
    }
    doc.finish(title)
}

#[cfg(test)]
mod tests;
