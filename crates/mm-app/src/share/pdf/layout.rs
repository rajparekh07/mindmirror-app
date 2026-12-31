//! Laying blocks out on pages: where the next line goes, page breaks, lists, tables and images,
//! and writing the finished file with its fonts, page numbers and cross-reference table.

use std::fmt::Write as _;
use std::path::Path;

use mm_ui::CellAlign;
use mm_ui::render::widths::with_floors;

use super::super::glyphs::{Fallback, stream};
use super::blocks::Block;
use super::image::{Encoded, encode_image};
use super::text::{
    Face, Line, Span, longest_word, pdf_string, pdf_text_string, spans, width, win_ansi, wrap,
    wrap_code,
};
use super::{
    BODY, BODY_LH, CELL, CELL_LH, CELL_PAD, CODE, CODE_LH, CONTENT_W, GREY, HEADINGS, IMAGE_PX,
    INDENT, MARGIN_BOTTOM, MARGIN_TOP, MARGIN_X, MAX_CELL_LINES, MAX_IMAGE_TOTAL, MAX_IMAGES,
    MAX_WORD_W, PAGE_H, PAGE_W,
};
use crate::editor::attachments::MAX_IMAGE_BYTES;
use crate::editor::media;

/// Code's size beside the text around it.
const CODE_SCALE: f32 = 0.92;

pub(super) struct Doc<'a> {
    /// Each page's content stream.
    pub(super) pages: Vec<String>,
    /// Distance from the page's top to the next line's top.
    y: f32,
    /// Something has been drawn on the current page.
    used: bool,
    fallback: Fallback,
    /// The notes folder, for the note's images.
    folder: Option<&'a Path>,
    /// Images drawn on the pages, encoded, by their XObject number (`P1`, `P2`, ...).
    pub(super) images: Vec<Encoded>,
    /// Each picture file met so far: its XObject number and pixel size in `images`, so a picture
    /// shown many times is stored once, or `None` when it was refused, so it isn't read again.
    pub(super) placed: std::collections::HashMap<std::path::PathBuf, Option<(usize, u32, u32)>>,
    /// Bytes in `images`, held under `image_budget` ([`MAX_IMAGE_TOTAL`]).
    pub(super) image_bytes: usize,
    pub(super) image_budget: usize,
}

/// A table's column: which it is, how it lines up, the least width it should get, and the width
/// that fits its widest cell on one line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Column {
    pub(super) at: usize,
    pub(super) align: CellAlign,
    pub(super) least: f32,
    pub(super) natural: f32,
}

/// `columns` in parts that each fit in `max` with every column at its least width. The first
/// column, which says what a row is, starts each part.
pub(super) fn in_parts(columns: &[Column], max: f32) -> Vec<Vec<Column>> {
    let Some((first, rest)) = columns.split_first() else {
        return Vec::new();
    };
    let mut parts = vec![vec![*first]];
    let mut used = first.least;
    for c in rest {
        if used + c.least > max
            && let Some(part) = parts.last()
            && part.len() > 1
        {
            parts.push(vec![*first]);
            used = first.least;
        }
        if let Some(part) = parts.last_mut() {
            part.push(*c);
        }
        used += c.least;
    }
    parts
}

/// The columns' widths in `max`: what each asks for when that fits. Otherwise every column gets
/// up to the same width, and what narrower ones don't need goes to the others.
pub(super) fn share_width(columns: &[Column], max: f32) -> Vec<f32> {
    let at = |level: f32| -> Vec<f32> {
        columns
            .iter()
            .map(|c| level.clamp(c.least, c.natural.max(c.least)))
            .collect()
    };
    let (mut low, mut high) = (0.0, columns.iter().map(|c| c.natural).fold(0.0, f32::max));
    if at(high).iter().sum::<f32>() <= max {
        return at(high);
    }
    for _ in 0..24 {
        let level = (low + high) / 2.0;
        if at(level).iter().sum::<f32>() <= max {
            low = level;
        } else {
            high = level;
        }
    }
    at(low)
}

/// The columns' widths in `max` when some were `set`, in percent: those as set, the rest sharing
/// what's left as their text asks. Every column keeps its least, which must fit in `max`.
pub(super) fn set_width(columns: &[Column], set: &[Option<f64>], max: f32) -> Vec<f32> {
    let set = |i: usize| set.get(i).copied().flatten();
    let (given, open): (Vec<Column>, Vec<Column>) =
        columns.iter().partition(|c| set(c.at).is_some());
    let least = |cs: &[Column]| cs.iter().map(|c| c.least).collect::<Vec<f32>>();
    let mut wide: Vec<f32> = given
        .iter()
        .map(|c| set(c.at).map_or(0.0, |w| w as f32 / 100.0 * max))
        .collect();
    let taken = if open.is_empty() {
        max
    } else {
        let (low, kept): (f32, f32) = (least(&given).iter().sum(), least(&open).iter().sum());
        wide.iter().sum::<f32>().min(max - kept).max(low)
    };
    with_floors(&mut wide, &least(&given), taken);
    let mut rest = share_width(&open, max - taken);
    with_floors(&mut rest, &least(&open), max - taken);
    let (mut wide, mut rest) = (wide.into_iter(), rest.into_iter());
    columns
        .iter()
        .map(|c| {
            if set(c.at).is_some() {
                wide.next()
            } else {
                rest.next()
            }
        })
        .map(Option::unwrap_or_default)
        .collect()
}

/// A table row's height: its tallest cell, and the space around it.
fn row_height(row: &[Vec<Line>]) -> f32 {
    row.iter().map(Vec::len).max().unwrap_or(1).max(1) as f32 * CELL_LH + 4.0
}

/// How wide `line` is as [`Doc::draw_line`] draws it, code a little smaller.
fn drawn_width(line: &Line, size: f32) -> f32 {
    line.last().map_or(0.0, |(x, s)| {
        let code = s.face == Face::Code && s.run.is_none();
        x + s.width(if code { size * CODE_SCALE } else { size })
    })
}

impl<'a> Doc<'a> {
    pub(super) fn new(fallback: Fallback, folder: Option<&'a Path>) -> Doc<'a> {
        Doc {
            pages: vec![String::new()],
            y: MARGIN_TOP,
            used: false,
            fallback,
            folder,
            images: Vec::new(),
            placed: std::collections::HashMap::new(),
            image_bytes: 0,
            image_budget: MAX_IMAGE_TOTAL,
        }
    }

    fn spans(&mut self, s: &str, face: Face) -> Vec<Span> {
        spans(s, face, &mut self.fallback)
    }

    fn page(&mut self) -> &mut String {
        if self.pages.is_empty() {
            self.pages.push(String::new());
        }
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }

    /// Makes room for `h` points, starting a new page when the current one is full.
    fn room(&mut self, h: f32) {
        if self.used && self.y + h > PAGE_H - MARGIN_BOTTOM {
            self.pages.push(String::new());
            self.y = MARGIN_TOP;
            self.used = false;
        }
        self.used = true;
    }

    fn gap(&mut self, h: f32) {
        if self.used {
            self.y = (self.y + h).min(PAGE_H - MARGIN_BOTTOM);
        }
    }

    /// Draws one laid-out line with its baseline `size` below `self.y`, starting at `x`.
    fn draw_line(&mut self, x: f32, line: &Line, size: f32, lh: f32) {
        self.room(lh);
        let baseline = PAGE_H - self.y - (lh + size * 0.7) / 2.0;
        let mut s = String::new();
        for (dx, span) in line {
            let size = if span.face == Face::Code {
                size * CODE_SCALE
            } else {
                size
            };
            let g = if span.grey { GREY } else { 0.0 };
            // The lines under and through the text, as Helvetica's own metrics place them.
            for (on, rise) in [(span.underline, -0.12), (span.strike, 0.26)] {
                if on {
                    let (x0, y) = (x + dx, baseline + rise * size);
                    let _ = writeln!(
                        s,
                        "{g} G {:.2} w {x0:.2} {y:.2} m {:.2} {y:.2} l S",
                        0.06 * size,
                        x0 + span.width(size)
                    );
                }
            }
            if let Some(run) = &span.run {
                // Each glyph where the shaper put it, in its Type 3 font.
                let _ = write!(s, "BT {g} g");
                let mut font = usize::MAX;
                for gl in &run.glyphs {
                    if gl.font != font {
                        font = gl.font;
                        let _ = write!(s, " /T{font} {size:.2} Tf");
                    }
                    let _ = write!(
                        s,
                        " 1 0 0 1 {:.2} {:.2} Tm <{:02X}> Tj",
                        x + dx + gl.x * size,
                        baseline + gl.y * size,
                        gl.code
                    );
                }
                s.push_str(" ET\n");
                continue;
            }
            let _ = writeln!(
                s,
                "BT {g} g /{} {size:.2} Tf {:.2} {baseline:.2} Td ({}) Tj ET",
                span.face.name(),
                x + dx,
                pdf_string(&span.text)
            );
        }
        self.page().push_str(&s);
        self.y += lh;
    }

    /// Text wrapped at `x` to the content's right edge, each line `lh` tall.
    fn text(&mut self, x: f32, spans: &[Span], size: f32, lh: f32) -> usize {
        let lines = wrap(spans, size, MARGIN_X + CONTENT_W - x);
        for l in &lines {
            self.draw_line(x, l, size, lh);
        }
        lines.len()
    }

    pub(super) fn block(&mut self, b: &Block) {
        match b {
            Block::Blank => self.gap(BODY_LH * 0.5),
            Block::Heading(n, t) => {
                let size = HEADINGS[(*n).clamp(1, 6) - 1];
                self.gap(size * 0.5);
                let sp = self.spans(t, Face::Bold);
                self.text(MARGIN_X, &sp, size, size * 1.3);
                self.gap(2.0);
            }
            Block::Para(t) => {
                let sp = self.spans(t, Face::Regular);
                self.text(MARGIN_X, &sp, BODY, BODY_LH);
            }
            Block::Bullet(level, t) => self.item(*level, b"\x95", t, None),
            Block::Numbered(level, n, t) => {
                let marker = win_ansi(&format!("{n}."));
                self.item(*level, &marker, t, None);
            }
            Block::Task(level, done, t) => self.item(*level, b"", t, Some(*done)),
            Block::Quote(t) => {
                let top = self.y;
                let x = MARGIN_X + 14.0;
                self.room(BODY_LH);
                let start = self.pages.len();
                let sp = self.spans(t, Face::Italic);
                let n = self.text(x, &sp, BODY, BODY_LH);
                // The bar beside the quote, on the page it ended on.
                if n > 0 && self.pages.len() == start {
                    let (y0, y1) = (PAGE_H - top, PAGE_H - self.y);
                    let _ = writeln!(
                        self.page(),
                        "0.8 G 2 w {:.2} {y0:.2} m {:.2} {y1:.2} l S",
                        MARGIN_X + 3.0,
                        MARGIN_X + 3.0
                    );
                }
            }
            Block::Code(lines) => {
                self.gap(4.0);
                for l in lines {
                    let wrapped = wrap_code(l, CODE, CONTENT_W - 16.0, &mut self.fallback);
                    for w in wrapped {
                        self.room(CODE_LH);
                        let top = PAGE_H - self.y;
                        let _ = writeln!(
                            self.page(),
                            "0.95 g {MARGIN_X:.2} {:.2} {CONTENT_W:.2} {CODE_LH:.2} re f",
                            top - CODE_LH
                        );
                        self.draw_line(MARGIN_X + 8.0, &w, CODE / CODE_SCALE, CODE_LH);
                    }
                }
                self.gap(6.0);
            }
            Block::Table(aligns, rows, widths) => self.table(aligns, rows, widths),
            Block::Image(label, target) => self.image(label, target),
            Block::Rule => {
                self.gap(6.0);
                self.room(8.0);
                let y = PAGE_H - self.y - 4.0;
                let _ = writeln!(
                    self.page(),
                    "0.8 G 0.75 w {MARGIN_X:.2} {y:.2} m {:.2} {y:.2} l S",
                    MARGIN_X + CONTENT_W
                );
                self.y += 8.0;
                self.gap(6.0);
            }
        }
    }

    /// A list item: its marker (or a task's box) in the gutter, its text beside it.
    fn item(&mut self, level: usize, marker: &[u8], t: &str, task: Option<bool>) {
        let x = MARGIN_X + INDENT * level.min(8) as f32;
        let text_x = x + 16.0;
        self.room(BODY_LH);
        let top = self.y;
        let lines = wrap(
            &spans(t, Face::Regular, &mut self.fallback),
            BODY,
            MARGIN_X + CONTENT_W - text_x,
        );
        // The marker goes on the item's first line.
        let first = PAGE_H - top - (BODY_LH + BODY * 0.7) / 2.0;
        match task {
            Some(done) => {
                let (bx, by, s) = (x + 1.0, first - 1.0, 9.0);
                let mut d = format!("0.4 G 0.8 w {bx:.2} {by:.2} {s:.2} {s:.2} re S\n");
                if done {
                    let _ = writeln!(
                        d,
                        "0 G 1.2 w {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S",
                        bx + 1.8,
                        by + 4.6,
                        bx + 3.8,
                        by + 2.2,
                        bx + 7.4,
                        by + 7.4
                    );
                }
                self.page().push_str(&d);
            }
            None => {
                let _ = writeln!(
                    self.page(),
                    "BT 0 g /F1 {BODY:.2} Tf {x:.2} {first:.2} Td ({}) Tj ET",
                    pdf_string(marker)
                );
            }
        }
        self.used = true;
        if lines.is_empty() {
            self.y += BODY_LH;
        }
        for l in &lines {
            self.draw_line(text_x, l, BODY, BODY_LH);
        }
    }

    /// An image on a line of its own, as wide as it can be up to the text's width, or a grey
    /// line naming it when it can't be read.
    fn image(&mut self, label: &str, target: &str) {
        let path = self.folder.and_then(|f| media::resolve(f, target).ok());
        let placed = match path {
            Some(p) => match self.placed.get(&p) {
                Some(&seen) => seen,
                None => {
                    let seen = self.add_image(&p);
                    self.placed.insert(p, seen);
                    seen
                }
            },
            None => None,
        };
        let Some((k, w, h)) = placed else {
            let name = if label.trim().is_empty() {
                media::file_name(target)
            } else {
                label.to_owned()
            };
            let sp = self.spans(&format!("\\[Image: {name}\\]"), Face::Italic);
            let sp: Vec<Span> = sp.into_iter().map(|s| Span { grey: true, ..s }).collect();
            self.text(MARGIN_X, &sp, BODY, BODY_LH);
            return;
        };
        // Points from pixels as a screen shows them (2 px a point on Retina), at most the
        // text's width and a page's height.
        let mut dw = (w as f32 / 2.0).min(CONTENT_W);
        let mut dh = dw * h as f32 / w as f32;
        let max_h = PAGE_H - MARGIN_TOP - MARGIN_BOTTOM - 16.0;
        if dh > max_h {
            dw *= max_h / dh;
            dh = max_h;
        }
        self.gap(4.0);
        self.room(dh + 8.0);
        let y = PAGE_H - self.y - 4.0 - dh;
        let _ = writeln!(
            self.page(),
            "q {dw:.2} 0 0 {dh:.2} {MARGIN_X:.2} {y:.2} cm /P{k} Do Q"
        );
        self.y += dh + 8.0;
    }

    /// Reads, decodes and encodes the picture at `path` and keeps it for the file: its XObject
    /// number and pixel size. `None` when it can't be read, or the PDF has no room for it (past
    /// [`MAX_IMAGES`] pictures nothing more is read, and past [`MAX_IMAGE_TOTAL`] bytes nothing
    /// more is kept).
    fn add_image(&mut self, path: &Path) -> Option<(usize, u32, u32)> {
        if self.images.len() >= MAX_IMAGES || self.image_bytes >= self.image_budget {
            return None;
        }
        if !std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_IMAGE_BYTES) {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let (w, h, rgba) =
            rune::raster_rgba_contain(&bytes, IMAGE_PX, IMAGE_PX, rune::ImageLimits::new()).ok()?;
        drop(bytes);
        let encoded = encode_image(w, h, &rgba, true)?;
        let size = encoded.len();
        if self.image_bytes + size > self.image_budget {
            // Full: later pictures aren't read or decoded only to be dropped.
            self.image_bytes = self.image_budget;
            return None;
        }
        self.image_bytes += size;
        self.images.push(encoded);
        Some((self.images.len(), w, h))
    }

    /// A table: each column as wide as its widest cell when they all fit, else sharing the page.
    /// With `set` widths, in percent, it takes the page's width and shares it as they say. One with too many columns for that prints in parts, one under the other, each starting
    /// with the table's first column.
    fn table(&mut self, aligns: &[CellAlign], rows: &[Vec<String>], set: &[Option<f64>]) {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let mut cells: Vec<Vec<Vec<Span>>> = Vec::with_capacity(rows.len());
        for (r, row) in rows.iter().enumerate() {
            let face = if r == 0 { Face::Bold } else { Face::Regular };
            let texts = (0..cols).map(|c| row.get(c).map_or("", String::as_str));
            cells.push(texts.map(|t| self.spans(t, face)).collect());
        }
        let widest = |c: usize, of: &dyn Fn(&[Span]) -> f32| {
            let w = cells.iter().map(|row| of(&row[c])).fold(24.0_f32, f32::max);
            w + 2.0 * CELL_PAD + 1.0
        };
        let columns: Vec<Column> = (0..cols)
            .map(|c| Column {
                at: c,
                align: aligns.get(c).copied().unwrap_or(CellAlign::Start),
                least: widest(c, &|s| longest_word(s, CELL).min(MAX_WORD_W)),
                natural: widest(c, &|s| s.iter().map(|s| s.width(CELL)).sum()),
            })
            .collect();
        self.gap(4.0);
        let parts = in_parts(&columns, CONTENT_W);
        // One that prints in parts has no room to share.
        let fits = columns.iter().map(|c| c.least).sum::<f32>() <= CONTENT_W;
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                self.gap(10.0);
            }
            let widths = if fits && set.iter().any(Option::is_some) {
                set_width(part, set, CONTENT_W)
            } else {
                share_width(part, CONTENT_W)
            };
            self.table_part(part, &widths, &cells);
        }
        self.gap(6.0);
    }

    /// The columns of `part`, all its rows. The header prints again at the top of every page the
    /// rows run on to.
    fn table_part(&mut self, part: &[Column], widths: &[f32], cells: &[Vec<Vec<Span>>]) {
        let rows: Vec<Vec<Vec<Line>>> = cells
            .iter()
            .map(|row| {
                part.iter()
                    .zip(widths)
                    .map(|(c, w)| {
                        let mut l = wrap(&row[c.at], CELL, w - 2.0 * CELL_PAD);
                        l.truncate(MAX_CELL_LINES);
                        l
                    })
                    .collect()
            })
            .collect();
        let Some((header, body)) = rows.split_first() else {
            return;
        };
        let page = PAGE_H - MARGIN_TOP - MARGIN_BOTTOM;
        let header_h = row_height(header);
        // The header stays with the first row under it.
        let first = header_h + body.first().map_or(0.0, |r| row_height(r));
        self.room(if first <= page { first } else { header_h });
        self.table_row(part, widths, header, true);
        for row in body {
            let (h, pages) = (row_height(row), self.pages.len());
            self.room(h);
            if self.pages.len() > pages && header_h + h <= page {
                self.table_row(part, widths, header, true);
            }
            self.table_row(part, widths, row, false);
        }
    }

    /// One row's cells and the line under it, at `self.y`, where there's room for them.
    fn table_row(&mut self, part: &[Column], widths: &[f32], row: &[Vec<Line>], header: bool) {
        let top = self.y + 2.0;
        let mut x = MARGIN_X;
        for ((column, cell), w) in part.iter().zip(row).zip(widths) {
            for (i, line) in cell.iter().enumerate() {
                let spare = (w - 2.0 * CELL_PAD - drawn_width(line, CELL)).max(0.0);
                let dx = match column.align {
                    CellAlign::Start => 0.0,
                    CellAlign::Center => spare / 2.0,
                    CellAlign::End => spare,
                };
                self.y = top + i as f32 * CELL_LH;
                self.draw_line(x + CELL_PAD + dx, line, CELL, CELL_LH);
            }
            x += w;
        }
        self.used = true;
        self.y = top + row_height(row) - 2.0;
        let y = PAGE_H - self.y;
        let (g, lw) = if header { (0.55, 0.8) } else { (0.85, 0.5) };
        let _ = writeln!(
            self.page(),
            "{g} G {lw} w {MARGIN_X:.2} {y:.2} m {x:.2} {y:.2} l S"
        );
    }

    /// The PDF file: catalog, pages, the five fonts, each page's content and its number.
    pub(super) fn finish(mut self, title: &str) -> Vec<u8> {
        let n = self.pages.len();
        for (i, p) in self.pages.iter_mut().enumerate() {
            let label = win_ansi(&format!("{} of {n}", i + 1));
            let w = width(&label, Face::Regular, 9.0);
            let _ = writeln!(
                p,
                "BT {GREY} g /F1 9 Tf {:.2} {:.2} Td ({}) Tj ET",
                (PAGE_W - w) / 2.0,
                MARGIN_BOTTOM / 2.0,
                pdf_string(&label)
            );
        }
        let mut objects: Vec<Vec<u8>> = Vec::new();
        // 1 catalog, 2 pages, 3-7 fonts, 8 info, then a page and its content per page.
        let first_page = 9;
        objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
        let kids: Vec<String> = (0..n)
            .map(|i| format!("{} 0 R", first_page + 2 * i))
            .collect();
        objects
            .push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
        for base in [
            "Helvetica",
            "Helvetica-Bold",
            "Helvetica-Oblique",
            "Helvetica-BoldOblique",
            "Courier",
        ] {
            objects.push(
                format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"
                )
                .into_bytes(),
            );
        }
        objects.push(
            format!(
                "<< /Title {} /Producer (mindmirror) >>",
                pdf_text_string(title)
            )
            .into_bytes(),
        );
        // Page objects first (filled in below, once the fonts and images have numbers).
        objects.resize(objects.len() + 2 * n, Vec::new());
        let mut xobjects = String::new();
        let t3 = {
            let mut add = |o: Vec<u8>| {
                objects.push(o);
                objects.len()
            };
            let t3 = self.fallback.write(&mut add);
            for (k, image) in std::mem::take(&mut self.images).into_iter().enumerate() {
                let num = image.write(&mut add);
                let _ = write!(xobjects, "/P{} {num} 0 R ", k + 1);
            }
            t3
        };
        let mut fonts = String::from("/F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R /F5 7 0 R");
        for (i, num) in t3.iter().enumerate() {
            let _ = write!(fonts, " /T{i} {num} 0 R");
        }
        let xobjects = if xobjects.is_empty() {
            String::new()
        } else {
            format!(" /XObject << {xobjects}>>")
        };
        for (i, content) in self.pages.iter().enumerate() {
            let at = first_page - 1 + 2 * i;
            objects[at] = format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] \
                 /Resources << /Font << {fonts} >>{xobjects} >> /Contents {} 0 R >>",
                at + 2
            )
            .into_bytes();
            objects[at + 1] = stream(content.as_bytes(), "");
        }
        let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for o in offsets {
            let _ = writeln!(table, "{o:010} 00000 n ");
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {} /Root 1 0 R /Info 8 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        );
        out.extend_from_slice(table.as_bytes());
        out
    }
}
