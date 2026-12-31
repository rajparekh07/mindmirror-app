//! Text for the page: the base fonts' faces and widths, a line's Markdown as spans in WinAnsi
//! bytes or embedded glyphs, wrapping spans to a width, and PDF string literals.

use std::fmt::Write as _;

use rune::Mark;

use super::super::glyphs::{Fallback, Part, Run, joins_previous};
use super::super::widths::{HELVETICA, HELVETICA_BOLD};
use crate::editor::markdown::parse_inline_with;
use crate::editor::media;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Face {
    Regular,
    Bold,
    Italic,
    BoldItalic,
    Code,
}

impl Face {
    pub(super) fn name(self) -> &'static str {
        match self {
            Face::Regular => "F1",
            Face::Bold => "F2",
            Face::Italic => "F3",
            Face::BoldItalic => "F4",
            Face::Code => "F5",
        }
    }

    fn bold(self) -> Face {
        match self {
            Face::Regular => Face::Bold,
            Face::Italic => Face::BoldItalic,
            f => f,
        }
    }

    fn italic(self) -> Face {
        match self {
            Face::Regular => Face::Italic,
            Face::Bold => Face::BoldItalic,
            f => f,
        }
    }

    /// Width of WinAnsi byte `b` at size 1.
    fn width(self, b: u8) -> f32 {
        let i = usize::from(b.max(32) - 32);
        let w = match self {
            Face::Regular | Face::Italic => HELVETICA[i],
            Face::Bold | Face::BoldItalic => HELVETICA_BOLD[i],
            Face::Code => 600,
        };
        f32::from(w) / 1000.0
    }
}

/// A run of text in one face and colour.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Span {
    /// WinAnsi bytes, for the base fonts.
    pub(super) text: Vec<u8>,
    pub(super) face: Face,
    pub(super) grey: bool,
    pub(super) underline: bool,
    pub(super) strike: bool,
    /// Text the base fonts can't print, shaped in a fallback font ([`glyphs`]); `text` is then
    /// empty.
    pub(super) run: Option<Run>,
}

impl Span {
    fn ansi(text: Vec<u8>, face: Face, grey: bool) -> Span {
        Span {
            text,
            face,
            grey,
            underline: false,
            strike: false,
            run: None,
        }
    }

    /// Whether `other` is drawn the same way, so the two can be one piece.
    fn looks_like(&self, other: &Span) -> bool {
        (self.face, self.grey, self.underline, self.strike)
            == (other.face, other.grey, other.underline, other.strike)
    }

    pub(super) fn width(&self, size: f32) -> f32 {
        match &self.run {
            Some(r) => r.width * size,
            None => width(&self.text, self.face, size),
        }
    }
}

/// The width of the longest word in `spans`: what a column needs so no word breaks.
pub(super) fn longest_word(spans: &[Span], size: f32) -> f32 {
    let (mut longest, mut word) = (0.0_f32, 0.0);
    for s in spans {
        if s.run.is_some() {
            word += s.width(size);
            continue;
        }
        for &b in &s.text {
            if b == b' ' {
                longest = longest.max(word);
                word = 0.0;
            } else {
                word += s.face.width(b) * size;
            }
        }
    }
    longest.max(word)
}

/// One laid-out line: spans with their x offsets from the line's start.
pub(super) type Line = Vec<(f32, Span)>;

/// Pill id of a link to a web page, which the editor keeps as text and the page prints as its
/// words.
const WEB: &str = "web:";

/// The spans of one line of Markdown, read as the editor reads it: bold, italic, underline,
/// strikethrough and code as they look, links as their text and images as a grey line naming
/// them.
pub(super) fn spans(s: &str, base: Face, fb: &mut Fallback) -> Vec<Span> {
    let (text, marks) = parse_inline_with(s, &|link| {
        let name = |label: &str| match label.trim() {
            "" => media::file_name(&link.dest),
            _ => label.to_owned(),
        };
        Some(if link.image {
            let id = media::pill_id(media::Kind::Image, &link.dest);
            (id, name(&link.label))
        } else {
            (format!("{WEB}{}", link.dest), link.label.clone())
        })
    });
    // Where the look can change: each mark's start and end, but a link looks like its line.
    let image = |id: &str| id.starts_with(media::IMAGE_PREFIX);
    let mut cuts: Vec<usize> = marks
        .iter()
        .filter(|m| m.mark.pill_id().is_none_or(image))
        .flat_map(|m| [m.start, m.end])
        .collect();
    cuts.extend([0, text.len()]);
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<Span> = Vec::new();
    for w in cuts.windows(2) {
        let (start, end) = (w[0], w[1]);
        let Some(words) = text.get(start..end) else {
            continue;
        };
        let (mut face, mut code, mut named) = (base, false, false);
        let (mut underline, mut strike) = (false, false);
        for m in marks.iter().filter(|m| m.start <= start && m.end >= end) {
            match &m.mark {
                Mark::Bold => face = face.bold(),
                Mark::Italic => face = face.italic(),
                Mark::Underline => underline = true,
                Mark::Strike => strike = true,
                Mark::Code => code = true,
                Mark::Pill(id) => named |= image(id),
                _ => {}
            }
        }
        let from = out.len();
        if named {
            plain(
                &mut out,
                &format!("[Image: {words}]"),
                Face::Italic,
                true,
                fb,
            );
        } else {
            plain(
                &mut out,
                words,
                if code { Face::Code } else { face },
                false,
                fb,
            );
        }
        for s in &mut out[from..] {
            (s.underline, s.strike) = (underline, strike);
        }
    }
    out
}

/// `s` as spans in `face`: what the base fonts print as WinAnsi text, the rest shaped in the
/// computer's fonts, or `?` where no font has it.
pub(super) fn plain(out: &mut Vec<Span>, s: &str, face: Face, grey: bool, fb: &mut Fallback) {
    // Composed first, so a letter typed with a separate accent (as macOS often stores it)
    // prints as the one character Windows-1252 has.
    use unicode_normalization::UnicodeNormalization as _;
    let s: String = s.nfc().collect();
    let s = s.as_str();
    let mut ansi = String::new();
    let mut other = String::new();
    let flush_other = |out: &mut Vec<Span>, other: &mut String, fb: &mut Fallback| {
        if other.is_empty() {
            return;
        }
        for part in fb.shape_parts(other) {
            match part {
                Part::Run(run) => out.push(Span {
                    run: Some(run),
                    ..Span::ansi(Vec::new(), face, grey)
                }),
                Part::Missing(text) => out.push(Span::ansi(question_marks(&text), face, grey)),
            }
        }
        other.clear();
    };
    for c in s.chars() {
        // A mark or selector after a base-font character takes that character along, so a
        // keycap (1, U+FE0F, U+20E3) is shaped whole.
        if other.is_empty()
            && joins_previous(c)
            && let Some(last) = ansi.pop()
        {
            if !ansi.is_empty() {
                out.push(Span::ansi(win_ansi(&ansi), face, grey));
                ansi.clear();
            }
            other.push(last);
            other.push(c);
            continue;
        }
        // Joiners and marks stay with what they follow.
        let joins = !other.is_empty() && (is_joiner(c) || other.ends_with('\u{200d}'));
        if !joins && in_win_ansi(c) {
            flush_other(out, &mut other, fb);
            ansi.push(c);
        } else {
            if !ansi.is_empty() {
                out.push(Span::ansi(win_ansi(&ansi), face, grey));
                ansi.clear();
            }
            other.push(c);
        }
    }
    flush_other(out, &mut other, fb);
    if !ansi.is_empty() {
        out.push(Span::ansi(win_ansi(&ansi), face, grey));
    }
}

/// One `?` for each character no font has, counting a sequence (an emoji joined with U+200D,
/// a letter with its marks) as one.
fn question_marks(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut after_zwj = false;
    for c in text.chars() {
        if !(joins_previous(c) || after_zwj) || out.is_empty() {
            out.push(b'?');
        }
        after_zwj = c == '\u{200d}';
    }
    out
}

/// `c` is in Windows-1252 (or prints as a space there).
fn in_win_ansi(c: char) -> bool {
    !win_ansi(c.encode_utf8(&mut [0; 4])).contains(&b'?') || c == '?'
}

/// Marks and selectors that belong to the character before them.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036f}' | '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}')
}

/// `s` in Windows-1252, the base fonts' encoding. Anything it lacks becomes `?`; tabs and line
/// breaks become spaces.
pub(super) fn win_ansi(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| match c {
            '\t' | '\n' | '\r' => b' ',
            ' '..='~' => c as u8,
            '\u{a0}'..='\u{ff}' => c as u32 as u8,
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            'ˆ' => 0x88,
            '‰' => 0x89,
            'Š' => 0x8a,
            '‹' => 0x8b,
            'Œ' => 0x8c,
            'Ž' => 0x8e,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '˜' => 0x98,
            '™' => 0x99,
            'š' => 0x9a,
            '›' => 0x9b,
            'œ' => 0x9c,
            'ž' => 0x9e,
            'Ÿ' => 0x9f,
            '−' | '‐' | '‑' => b'-',
            '\u{2009}' | '\u{202f}' | '\u{2002}' | '\u{2003}' => b' ',
            _ => b'?',
        })
        .collect()
}

pub(super) fn width(bytes: &[u8], face: Face, size: f32) -> f32 {
    bytes.iter().map(|b| face.width(*b)).sum::<f32>() * size
}

/// WinAnsi's no-break space, which [`wrap`] takes as part of a word.
const NO_BREAK: u8 = 0xa0;

/// How many columns apart a tab's stops are in code.
const TAB: usize = 4;

/// One line of code laid out in lines no wider than `max`, its indentation and runs of spaces
/// kept and its tabs taken to their stops. The lines it wraps to keep its indentation too, unless
/// that takes more than half the width. An empty line is one empty line.
pub(super) fn wrap_code(code: &str, size: f32, max: f32, fb: &mut Fallback) -> Vec<Line> {
    let mut text = String::with_capacity(code.len());
    let mut column = 0;
    for c in code.trim_end().chars() {
        let n = if c == '\t' { TAB - column % TAB } else { 1 };
        text.extend(std::iter::repeat_n(if c == '\t' { ' ' } else { c }, n));
        column += n;
    }
    let lead = text.len() - text.trim_start_matches(' ').len();
    let space = Face::Code.width(b' ') * size;
    let hang = if lead as f32 * space <= max / 2.0 {
        lead
    } else {
        0
    };
    let hang_w = hang as f32 * space;
    // Only the last space of a run after some code is a place to break the line at. The others
    // hold together, so `wrap` keeps them.
    let mut spans = Vec::new();
    let mut held = String::with_capacity(text.len());
    let mut chars = text[hang..].chars().peekable();
    let mut indent = true;
    while let Some(c) = chars.next() {
        indent &= c == ' ';
        let hold = c == ' ' && (indent || chars.peek() == Some(&' '));
        held.push(if hold { char::from(NO_BREAK) } else { c });
    }
    plain(&mut spans, &held, Face::Code, false, fb);
    let mut lines = wrap(&spans, size, max - hang_w);
    if hang > 0 {
        for line in &mut lines {
            indent_line(line, hang, hang_w);
        }
    }
    // Plain spaces again, so code copied out of the PDF still runs.
    for b in lines.iter_mut().flatten().flat_map(|(_, s)| &mut s.text) {
        if *b == NO_BREAK {
            *b = b' ';
        }
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines
}

/// Puts `n` spaces of code, `w` wide, before what's on `line`.
fn indent_line(line: &mut Line, n: usize, w: f32) {
    for (x, _) in line.iter_mut() {
        *x += w;
    }
    let spaces = vec![b' '; n];
    match line.first_mut() {
        Some((x, first)) if first.run.is_none() => {
            *x = 0.0;
            first.text.splice(..0, spaces);
        }
        _ => line.insert(0, (0.0, Span::ansi(spaces, Face::Code, false))),
    }
}

/// Lays `spans` out in lines no wider than `max`, breaking at spaces, and inside a word only
/// when the word alone is too wide.
pub(super) fn wrap(spans: &[Span], size: f32, max: f32) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut line: Line = Vec::new();
    let mut x = 0.0;
    // Words, each a list of pieces that look alike, with the space that came before it.
    let mut words: Vec<(Option<Span>, Vec<Span>)> = Vec::new();
    let mut space_before = None;
    let mut word: Vec<Span> = Vec::new();
    for s in spans {
        // A shaped run is part of a word: the spaces around it are WinAnsi text.
        if s.run.is_some() {
            word.push(s.clone());
            continue;
        }
        let mut piece = Vec::new();
        for &b in &s.text {
            if b == b' ' {
                if !piece.is_empty() {
                    word.push(Span {
                        text: std::mem::take(&mut piece),
                        ..s.clone()
                    });
                }
                if !word.is_empty() {
                    words.push((space_before.take(), std::mem::take(&mut word)));
                }
                space_before = Some(Span {
                    text: vec![b' '],
                    ..s.clone()
                });
            } else {
                piece.push(b);
            }
        }
        if !piece.is_empty() {
            word.push(Span {
                text: piece,
                ..s.clone()
            });
        }
    }
    if !word.is_empty() {
        words.push((space_before, word));
    }
    for (space, w) in words {
        let ww: f32 = w.iter().map(|p| p.width(size)).sum();
        let space = space.filter(|_| !line.is_empty());
        let sp = space.as_ref().map_or(0.0, |s| s.width(size));
        // The word's first piece can join the last one on the line: nothing undrawn is between.
        let mut joins = true;
        if !line.is_empty() && x + sp + ww > max {
            lines.push(std::mem::take(&mut line));
            x = 0.0;
        } else if let Some(space) = space {
            // A space is only drawn between words it looks like, or for the line under or
            // through it.
            let marked = space.underline || space.strike;
            let same = w[0].looks_like(&space) && w[0].run.is_none();
            match line.last_mut() {
                Some((_, last))
                    if last.looks_like(&space) && last.run.is_none() && (same || marked) =>
                {
                    last.text.push(b' ');
                }
                _ if marked => line.push((x, space)),
                _ => joins = false,
            }
            x += sp;
        }
        if ww <= max {
            for p in w {
                let pw = p.width(size);
                // Runs in one face join up, so a line is drawn in as few pieces as it can be.
                match line.last_mut() {
                    Some((_, last))
                        if joins
                            && last.looks_like(&p)
                            && last.run.is_none()
                            && p.run.is_none() =>
                    {
                        last.text.extend_from_slice(&p.text);
                    }
                    _ => line.push((x, p)),
                }
                joins = true;
                x += pw;
            }
            continue;
        }
        // A word wider than the line: break it by bytes (a shaped run stays whole).
        for p in w {
            if p.run.is_some() {
                let pw = p.width(size);
                if x > 0.0 && x + pw > max {
                    lines.push(std::mem::take(&mut line));
                    x = 0.0;
                }
                line.push((x, p));
                x += pw;
                continue;
            }
            let mut chunk = Vec::new();
            for &b in &p.text {
                let bw = p.face.width(b) * size;
                if x + width(&chunk, p.face, size) + bw > max && (!chunk.is_empty() || x > 0.0) {
                    if !chunk.is_empty() {
                        line.push((
                            x,
                            Span {
                                text: std::mem::take(&mut chunk),
                                ..p.clone()
                            },
                        ));
                    }
                    lines.push(std::mem::take(&mut line));
                    x = 0.0;
                }
                chunk.push(b);
            }
            if !chunk.is_empty() {
                let cw = width(&chunk, p.face, size);
                line.push((x, Span { text: chunk, ..p }));
                x += cw;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// A PDF literal string body for WinAnsi bytes: `(`, `)` and `\` escaped, other bytes outside
/// printable ASCII written in octal so the content stream stays ASCII.
pub(super) fn pdf_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(b as char);
            }
            32..=126 => s.push(b as char),
            _ => {
                let _ = write!(s, "\\{b:03o}");
            }
        }
    }
    s
}

/// A PDF text string (for the document's title) in UTF-16, so any language reads right.
pub(super) fn pdf_text_string(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(out, "{u:04X}");
    }
    out.push('>');
    out
}
