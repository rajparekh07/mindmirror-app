//! Text the PDF's base fonts can't print (Hindi, emoji, Cyrillic, Chinese, ...), drawn with the
//! computer's own fonts.
//!
//! The base fonts cover Windows-1252 only. Anything else is shaped here with rune-font (so a
//! Hindi conjunct or an emoji sequence comes out as the font draws it) in the first font on the
//! computer that has its characters, and goes into the PDF as a Type 3 font: each glyph's
//! outline, or for a colour emoji its picture. Every Type 3 font carries a ToUnicode map, so
//! the text can still be found, selected and copied in a PDF reader.
//!
//! Fonts are found by family name through Rune's font lookup (Core Text on macOS, Fontconfig on
//! Linux) and read only when a note needs them.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use rune_text_fonts::fonts::blob::FontBlob;

use rune_font::{
    BitmapData, BitmapFormat, BitmapOrigin, FontRef, GlyphId, GlyphScratch, OutlineSink,
    ShapeOptions, ShapePlan, ShaperData, UnicodeBuffer, guess_script_direction,
    select_bitmap_glyph,
};

/// Families tried for text, in order, as macOS and common Linux systems name them.
const TEXT_FAMILIES: &[&str] = &[
    "Kohinoor Devanagari",
    "Devanagari Sangam MN",
    "Noto Sans Devanagari",
    "Helvetica Neue",
    "Arial Unicode MS",
    "PingFang SC",
    "Hiragino Sans",
    "Apple SD Gothic Neo",
    "Noto Sans",
    "Noto Sans CJK SC",
    "DejaVu Sans",
    "FreeSans",
    "FreeSerif",
    "WenQuanYi Zen Hei",
    "Apple Symbols",
    "Unifont",
];

/// Families tried for emoji, colour first.
const EMOJI_FAMILIES: &[&str] = &[
    "Apple Color Emoji",
    "Noto Color Emoji",
    "Segoe UI Emoji",
    "Noto Emoji",
];

/// Most glyphs one PDF embeds, so a pathological note can't make a huge file.
const MAX_GLYPHS: usize = 4000;
/// The strike size asked of a colour emoji font: sharp in print without huge pictures.
const EMOJI_PPEM: f32 = 96.0;

/// Where fonts come from.
enum Source {
    /// Look families up on the computer.
    System,
    /// These files, in order (tests).
    #[cfg_attr(not(test), allow(dead_code))]
    Files(Vec<PathBuf>),
}

/// One font face read from disk. Its file is mapped from the system's font folders, not read
/// into memory (Apple Color Emoji is far bigger than any note), by Rune's loader, which also
/// caps a font file at 256 MB.
struct Face {
    data: FontBlob,
    index: u32,
    upem: f32,
    /// A colour bitmap table to draw glyphs from (emoji).
    bitmap: Option<BitmapFormat>,
    shaper: ShaperData,
    plans: HashMap<(u32, bool), ShapePlan>,
}

impl Face {
    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(self.data.as_ref(), self.index).ok()
    }
}

/// One glyph placed in a shaped run, in em from the run's start (y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// Which Type 3 font ([`Fallback::fonts`]) and which code in it.
    pub font: usize,
    pub code: u8,
    pub x: f32,
    pub y: f32,
}

/// A piece of text from [`Fallback::shape_parts`]: shaped, or not drawable by any font found.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Run(Run),
    Missing(String),
}

/// Text shaped in a fallback font: its glyphs and its advance, in em.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub glyphs: Vec<Glyph>,
    pub width: f32,
}

/// One glyph of a Type 3 font.
struct T3Glyph {
    gid: u16,
    /// The text the glyph stands for (empty for the second and later glyphs of a cluster).
    text: String,
    /// Advance in font units.
    advance: f32,
}

/// A Type 3 font: up to 255 glyphs of one face.
struct T3 {
    face: usize,
    glyphs: Vec<T3Glyph>,
}

/// The fallback fonts one PDF uses.
pub struct Fallback {
    source: Source,
    faces: Vec<Face>,
    /// For each face, whether it's an emoji face.
    emoji: Vec<bool>,
    /// How far into the family lists (text, emoji) faces have been looked for.
    next_text: usize,
    next_emoji: usize,
    fonts: Vec<T3>,
    /// (face, glyph, the text it stands for) -> (Type 3 font, code). A glyph that stands for
    /// different text in different places (a vowel sign drawn before its consonant) gets a
    /// code for each, so copied text comes out right.
    codes: HashMap<(usize, u16, String), (usize, u8)>,
    glyph_count: usize,
}

impl Fallback {
    /// Fonts from the computer.
    pub fn system() -> Fallback {
        Fallback::new(Source::System)
    }

    /// Fonts from these files only, in order (tests).
    #[cfg(test)]
    pub fn files(paths: Vec<PathBuf>) -> Fallback {
        Fallback::new(Source::Files(paths))
    }

    fn new(source: Source) -> Fallback {
        Fallback {
            source,
            faces: Vec::new(),
            emoji: Vec::new(),
            next_text: 0,
            next_emoji: 0,
            fonts: Vec::new(),
            codes: HashMap::new(),
            glyph_count: 0,
        }
    }

    /// `text` shaped in the fonts that have its characters. `None` when no font has some of
    /// them (the base fonts then print `?`).
    #[cfg(test)]
    pub fn shape(&mut self, text: &str) -> Option<Run> {
        match self.shape_parts(text).as_slice() {
            [Part::Run(run)] => Some(run.clone()),
            _ => None,
        }
    }

    /// `text` shaped as far as the fonts go: runs, and between them the characters no font has
    /// (or that no longer fit under [`MAX_GLYPHS`]), so one missing character never loses its
    /// neighbours.
    pub fn shape_parts(&mut self, text: &str) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut run = Run::default();
        let mut missing = String::new();
        for (face, piece) in self.split(text) {
            let shaped = match face {
                Some(face) => {
                    let (glyphs, width) = (run.glyphs.len(), run.width);
                    let ok = self.shape_piece(face, &piece, &mut run).is_some();
                    if !ok {
                        run.glyphs.truncate(glyphs);
                        run.width = width;
                    }
                    ok
                }
                None => false,
            };
            if shaped {
                if !missing.is_empty() {
                    parts.push(Part::Missing(std::mem::take(&mut missing)));
                }
            } else {
                if !run.glyphs.is_empty() || run.width > 0.0 {
                    parts.push(Part::Run(std::mem::take(&mut run)));
                }
                missing.push_str(&piece);
            }
        }
        if !run.glyphs.is_empty() || run.width > 0.0 {
            parts.push(Part::Run(run));
        }
        if !missing.is_empty() {
            parts.push(Part::Missing(missing));
        }
        parts
    }

    /// `text` in pieces, each with the face that draws it (`None`: no font found has it). Marks,
    /// joiners and variation selectors stay with the character before them, so a sequence is
    /// shaped whole.
    fn split(&mut self, text: &str) -> Vec<(Option<usize>, String)> {
        let chars: Vec<char> = text.chars().collect();
        let mut out: Vec<(Option<usize>, String)> = Vec::new();
        for (i, &c) in chars.iter().enumerate() {
            if let Some(last) = out.last_mut()
                && (joins_previous(c) || chars.get(i.wrapping_sub(1)) == Some(&'\u{200d}'))
            {
                last.1.push(c);
                continue;
            }
            let emoji = is_emoji(c) || chars.get(i + 1) == Some(&'\u{fe0f}');
            let face = self.face_for(c, emoji);
            match out.last_mut() {
                Some(last) if last.0 == face => last.1.push(c),
                _ => out.push((face, c.to_string())),
            }
        }
        out
    }

    /// The first face that has `c`, reading more fonts from disk as needed.
    fn face_for(&mut self, c: char, emoji: bool) -> Option<usize> {
        let has = |f: &Face| {
            f.font()
                .and_then(|font| font.cmap().ok())
                .and_then(|cmap| cmap.map(c))
                .is_some_and(|g| g.to_u16() != 0)
        };
        // Emoji faces first for emoji, text faces first for the rest.
        for pass in [emoji, !emoji] {
            loop {
                if let Some(i) =
                    (0..self.faces.len()).find(|&i| self.emoji[i] == pass && has(&self.faces[i]))
                {
                    return Some(i);
                }
                if !self.load_next(pass) {
                    break;
                }
            }
        }
        None
    }

    /// Reads the next font family of one list (`emoji` or text). False when the list is done.
    fn load_next(&mut self, emoji: bool) -> bool {
        let paths = match &self.source {
            Source::Files(files) => {
                // Test fonts are one list for both passes.
                if self.next_text >= files.len() {
                    return false;
                }
                self.next_text += 1;
                vec![files[self.next_text - 1].clone()]
            }
            Source::System => {
                let (list, next) = if emoji {
                    (EMOJI_FAMILIES, &mut self.next_emoji)
                } else {
                    (TEXT_FAMILIES, &mut self.next_text)
                };
                let Some(family) = list.get(*next) else {
                    return false;
                };
                *next += 1;
                rune_text_fonts::fonts::system_fonts::installed_family_files(family)
            }
        };
        // A family's files are its styles (bold, italic, ...): take its regular face, else the
        // first face that reads.
        let mut first: Option<(FontBlob, u32)> = None;
        let mut regular: Option<(FontBlob, u32)> = None;
        for path in paths {
            let Some(data) = rune_text_fonts::fonts::system_fonts::mmap::load_file(&path) else {
                continue;
            };
            let count = rune_font::face_count(data.as_ref())
                .unwrap_or(1)
                .clamp(1, 64);
            let found = (0..count).find(|&i| is_regular(data.as_ref(), i));
            if let Some(i) = found {
                regular = Some((data, i));
                break;
            }
            if first.is_none() && FontRef::from_index(data.as_ref(), 0).is_ok() {
                first = Some((data, 0));
            }
        }
        if let Some((data, index)) = regular.or(first) {
            let Some(face) = make_face(data, index) else {
                return true;
            };
            let is_emoji = match self.source {
                Source::Files(_) => face.bitmap.is_some(),
                Source::System => emoji || face.bitmap.is_some(),
            };
            self.faces.push(face);
            self.emoji.push(is_emoji);
        }
        true
    }

    fn shape_piece(&mut self, face: usize, text: &str, run: &mut Run) -> Option<()> {
        let f = &mut self.faces[face];
        let font = FontRef::from_index(f.data.as_ref(), f.index).ok()?;
        let (script, dir) = guess_script_direction(text);
        let rtl = dir == rune_font::Direction::Rtl;
        let shaper = f.shaper.shaper(&font).build();
        let key = (script.to_u32(), rtl);
        if let std::collections::hash_map::Entry::Vacant(e) = f.plans.entry(key) {
            e.insert(ShapePlan::for_shaper(&shaper, dir, Some(script), None, &[]).ok()?);
        }
        let plan = f.plans.get(&key)?;
        let mut buf = UnicodeBuffer::new();
        buf.set_direction(dir);
        buf.set_script(script);
        // Clusters are byte offsets, so each cluster's text can be cut out of `text`.
        for (i, c) in text.char_indices() {
            buf.add(c, i as u32);
        }
        let shaped = shaper
            .try_shape(buf, ShapeOptions::new().plan(Some(plan)))
            .ok()?;
        let upem = f.upem;
        let infos = shaped.glyph_infos();
        let positions = shaped.glyph_positions();
        // Cluster starts, sorted, to find each cluster's end.
        let mut starts: Vec<u32> = infos.iter().map(|g| g.cluster).collect();
        starts.sort_unstable();
        starts.dedup();
        let mut seen = std::collections::HashSet::new();
        let mut x = run.width;
        for (info, pos) in infos.iter().zip(positions) {
            let gid = u16::try_from(info.glyph_id).ok()?;
            let start = info.cluster as usize;
            let end = starts
                .iter()
                .find(|&&s| s as usize > start)
                .map_or(text.len(), |&s| s as usize);
            let cluster_text = if seen.insert(info.cluster) {
                text.get(start..end).unwrap_or("").to_owned()
            } else {
                String::new()
            };
            let advance = pos.x_advance as f32;
            let (font_i, code) = self.code_for(face, gid, cluster_text, advance)?;
            run.glyphs.push(Glyph {
                font: font_i,
                code,
                x: x + pos.x_offset as f32 / upem,
                y: pos.y_offset as f32 / upem,
            });
            x += advance / upem;
        }
        run.width = x;
        Some(())
    }

    /// The Type 3 font and code for glyph `gid` of `face`, adding it the first time.
    fn code_for(
        &mut self,
        face: usize,
        gid: u16,
        text: String,
        advance: f32,
    ) -> Option<(usize, u8)> {
        if let Some(&c) = self.codes.get(&(face, gid, text.clone())) {
            return Some(c);
        }
        if self.glyph_count >= MAX_GLYPHS {
            return None;
        }
        let font = match self.fonts.iter().rposition(|f| f.face == face) {
            Some(i) if self.fonts[i].glyphs.len() < 255 => i,
            _ => {
                self.fonts.push(T3 {
                    face,
                    glyphs: Vec::new(),
                });
                self.fonts.len() - 1
            }
        };
        self.fonts[font].glyphs.push(T3Glyph {
            gid,
            text: text.clone(),
            advance,
        });
        let code = self.fonts[font].glyphs.len() as u8;
        self.codes.insert((face, gid, text), (font, code));
        self.glyph_count += 1;
        Some((font, code))
    }

    /// Writes the Type 3 fonts as PDF objects. `obj` adds an object and returns its number. Returns each font's object number, in [`Glyph::font`] order.
    pub fn write(&self, obj: &mut dyn FnMut(Vec<u8>) -> usize) -> Vec<usize> {
        let mut out = Vec::new();
        for t3 in &self.fonts {
            out.push(self.write_font(t3, obj));
        }
        out
    }

    fn write_font(&self, t3: &T3, obj: &mut dyn FnMut(Vec<u8>) -> usize) -> usize {
        let face = &self.faces[t3.face];
        let upem = face.upem;
        let mut procs = String::new();
        let mut images = String::new();
        let mut widths = String::new();
        let mut names = String::new();
        let mut bbox = [0.0f32, 0.0, 0.0, 0.0];
        for (i, g) in t3.glyphs.iter().enumerate() {
            let name = format!("g{}", i + 1);
            let drawn = face
                .font()
                .and_then(|font| glyph_proc(face, &font, g, i, obj));
            let (body, b, image) =
                drawn.unwrap_or_else(|| (format!("{:.0} 0 d0\n", g.advance), [0.0; 4], None));
            bbox = [
                bbox[0].min(b[0]),
                bbox[1].min(b[1]),
                bbox[2].max(b[2]),
                bbox[3].max(b[3]),
            ];
            if let Some((im_name, im_obj)) = image {
                let _ = write!(images, "/{im_name} {im_obj} 0 R ");
            }
            let n = obj(stream(body.as_bytes(), ""));
            let _ = write!(procs, "/{name} {n} 0 R ");
            let _ = write!(names, "/{name} ");
            let _ = write!(widths, "{:.0} ", g.advance);
        }
        let to_unicode = obj(stream(to_unicode_cmap(&t3.glyphs).as_bytes(), ""));
        let resources = if images.is_empty() {
            String::new()
        } else {
            format!("/Resources << /XObject << {images}>> >> ")
        };
        let dict = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [{:.0} {:.0} {:.0} {:.0}] \
             /FontMatrix [{s} 0 0 {s} 0 0] /CharProcs << {procs}>> \
             /Encoding << /Type /Encoding /Differences [1 {names}] >> \
             /FirstChar 1 /LastChar {} /Widths [{widths}] {resources}/ToUnicode {to_unicode} 0 R >>",
            bbox[0],
            bbox[1],
            bbox[2],
            bbox[3],
            t3.glyphs.len(),
            s = format_args!("{:.8}", 1.0 / upem),
        );
        obj(dict.into_bytes())
    }
}

/// Face `index` of `data` is a family's plain face (Regular, Book, Roman or Normal).
fn is_regular(data: &[u8], index: u32) -> bool {
    FontRef::from_index(data, index)
        .ok()
        .and_then(|f| f.name().ok())
        .and_then(|n| n.get(rune_font::name_id::SUBFAMILY))
        .is_some_and(|s| {
            ["regular", "book", "roman", "normal"]
                .iter()
                .any(|r| s.eq_ignore_ascii_case(r))
        })
}

fn make_face(data: FontBlob, index: u32) -> Option<Face> {
    let font = FontRef::from_index(data.as_ref(), index).ok()?;
    let upem = f32::from(font.head().ok()?.units_per_em);
    let bitmap = if font.sbix().ok().flatten().is_some() {
        Some(BitmapFormat::Sbix)
    } else if font.color_bitmaps().ok().flatten().is_some() {
        Some(BitmapFormat::Cbdt)
    } else {
        None
    };
    let shaper = ShaperData::new(&font);
    Some(Face {
        data,
        index,
        upem,
        bitmap,
        shaper,
        plans: HashMap::new(),
    })
}

/// A glyph's content stream, its box in font units, and its picture's XObject name and object.
type GlyphProc = (String, [f32; 4], Option<(String, usize)>);

/// A glyph's content stream: its outline filled, or its colour picture. Returns the stream,
/// the glyph's box in font units, and the picture's XObject when it has one.
fn glyph_proc(
    face: &Face,
    font: &FontRef<'_>,
    g: &T3Glyph,
    index: usize,
    obj: &mut dyn FnMut(Vec<u8>) -> usize,
) -> Option<GlyphProc> {
    if let Some(kind) = face.bitmap
        && let Some(drawn) = bitmap_proc(face, font, kind, g, index, obj)
    {
        return Some(drawn);
    }
    let mut sink = PathSink::default();
    let mut scratch = GlyphScratch::default();
    font.outline_glyph(GlyphId::new(g.gid), &[], &mut scratch, &mut sink)
        .ok()?;
    let b = if sink.any { sink.bbox } else { [0.0; 4] };
    let mut body = format!(
        "{:.0} 0 {:.0} {:.0} {:.0} {:.0} d1\n",
        g.advance, b[0], b[1], b[2], b[3]
    );
    if sink.any {
        body.push_str(&sink.path);
        body.push_str("f\n");
    }
    Some((body, b, None))
}

/// A colour emoji's picture as an image XObject the glyph draws.
fn bitmap_proc(
    face: &Face,
    font: &FontRef<'_>,
    kind: BitmapFormat,
    g: &T3Glyph,
    index: usize,
    obj: &mut dyn FnMut(Vec<u8>) -> usize,
) -> Option<GlyphProc> {
    let bm = select_bitmap_glyph(font, kind, Some(EMOJI_PPEM), GlyphId::new(g.gid))?;
    let (w, h, rgba) = match bm.data {
        BitmapData::Png(png) => rune::image::png_rgba_bytes(png)?,
        BitmapData::Bgra(bgra) => {
            let mut rgba = bgra.to_vec();
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            (bm.width, bm.height, rgba)
        }
        BitmapData::Mask(_) => return None,
    };
    let bytes = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4));
    if w == 0 || h == 0 || bytes.is_none_or(|n| rgba.len() < n) {
        return None;
    }
    let image = super::pdf::image_object(w, h, &rgba, false, obj)?;
    let upem = face.upem;
    // Size and place in font units.
    let iw = w as f32 / bm.ppem_x * upem;
    let ih = h as f32 / bm.ppem_y * upem;
    let x = bm.bearing_x + bm.inner_bearing_x / bm.ppem_x * upem;
    let y = match bm.placement_origin {
        BitmapOrigin::BottomLeft => bm.bearing_y + bm.inner_bearing_y / bm.ppem_y * upem,
        BitmapOrigin::TopLeft => bm.inner_bearing_y / bm.ppem_y * upem - ih,
    };
    let name = format!("I{}", index + 1);
    let body = format!(
        "{:.0} 0 d0\nq {iw:.2} 0 0 {ih:.2} {x:.2} {y:.2} cm /{name} Do Q\n",
        g.advance
    );
    Some((body, [x, y, x + iw, y + ih], Some((name, image))))
}

/// An outline as PDF path operators, in font units, with its box.
#[derive(Default)]
struct PathSink {
    path: String,
    bbox: [f32; 4],
    any: bool,
    cur: (f32, f32),
}

impl PathSink {
    fn point(&mut self, x: f32, y: f32) {
        if self.any {
            self.bbox = [
                self.bbox[0].min(x),
                self.bbox[1].min(y),
                self.bbox[2].max(x),
                self.bbox[3].max(y),
            ];
        } else {
            self.bbox = [x, y, x, y];
            self.any = true;
        }
    }
}

impl OutlineSink for PathSink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.point(x, y);
        let _ = writeln!(self.path, "{x:.1} {y:.1} m");
        self.cur = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.point(x, y);
        let _ = writeln!(self.path, "{x:.1} {y:.1} l");
        self.cur = (x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        // A quadratic as the cubic PDF draws.
        let (x0, y0) = self.cur;
        let (c1x, c1y) = (x0 + 2.0 / 3.0 * (cx - x0), y0 + 2.0 / 3.0 * (cy - y0));
        let (c2x, c2y) = (x + 2.0 / 3.0 * (cx - x), y + 2.0 / 3.0 * (cy - y));
        self.curve_to(c1x, c1y, c2x, c2y, x, y);
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.point(c1x, c1y);
        self.point(c2x, c2y);
        self.point(x, y);
        let _ = writeln!(
            self.path,
            "{c1x:.1} {c1y:.1} {c2x:.1} {c2y:.1} {x:.1} {y:.1} c"
        );
        self.cur = (x, y);
    }
    fn close(&mut self) {
        self.path.push_str("h\n");
    }
}

/// The ToUnicode CMap mapping each code to the text its glyph stands for.
fn to_unicode_cmap(glyphs: &[T3Glyph]) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<01> <FF>\nendcodespacerange\n",
    );
    let mapped: Vec<(usize, &T3Glyph)> = glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.text.is_empty())
        .collect();
    for chunk in mapped.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (i, g) in chunk {
            let hex: String = g.text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            let _ = writeln!(s, "<{:02X}> <{hex}>", i + 1);
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}

/// A stream object (`extra` goes in its dictionary), compressed.
pub fn stream(body: &[u8], extra: &str) -> Vec<u8> {
    let packed = rune_deflate::compress_zlib(body, 6);
    let mut out = format!(
        "<< /Length {} /Filter /FlateDecode {extra}>>\nstream\n",
        packed.len()
    )
    .into_bytes();
    out.extend_from_slice(&packed);
    out.extend_from_slice(b"\nendstream");
    out
}

/// Characters that belong to the character before them: combining marks, joiners, variation
/// selectors, emoji modifiers and tags, and the keycap mark.
pub(super) fn joins_previous(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036f}'
        | '\u{200c}' | '\u{200d}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{20d0}'..='\u{20ff}'
        | '\u{1f3fb}'..='\u{1f3ff}'
        | '\u{e0020}'..='\u{e007f}'
        | '\u{e0100}'..='\u{e01ef}')
}

/// Characters drawn from an emoji font when there is one.
fn is_emoji(c: char) -> bool {
    matches!(c, '\u{1f000}'..='\u{1faff}')
}

#[cfg(test)]
#[path = "glyphs_tests.rs"]
mod tests;
