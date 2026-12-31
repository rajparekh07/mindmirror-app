//! Images and attachments in a note.
//!
//! In the editor, each one is an atomic pill:
//! - an image is `img:<target>`, drawn full width on a line of its own;
//! - any other file is `file:<target>`, drawn as a chip that opens the file when clicked.
//!
//! `<target>` is the link target exactly as the note's Markdown has it (without `<…>` and with
//! backslash escapes undone), relative to the folder the note's `.md` file is in. mm-store writes
//! targets percent-encoded (`Trip%20plan.assets/map%20%281%29.png`); notes written elsewhere may
//! use raw names (`<Trip plan.assets/map (1).png>`). Both read and write back as they were.
//! The pill's label is the image's alt text or the link's text: what copy, find and screen
//! readers get.
//!
//! In Markdown: `![label](target)` for an image, `[label](target)` for a file. Only local,
//! relative targets become pills; web links and absolute paths stay plain text.
//!
//! Files are only read from inside the note's folder: [`resolve`] follows symlinks and refuses
//! anything that ends up outside it, every time a file is drawn or opened.

use std::path::{Component, Path, PathBuf};

/// Pill id prefix of an image.
pub const IMAGE_PREFIX: &str = "img:";
/// Pill id prefix of an attachment.
pub const FILE_PREFIX: &str = "file:";

/// What a media pill shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Drawn full width on its own line.
    Image,
    /// Drawn as a chip; a click opens it with the system's app for it.
    File,
}

/// One image or attachment to put in a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub kind: Kind,
    /// The link target, relative to the note's folder (see the module docs).
    pub target: String,
    /// Alt text or link text; the file name when there is none.
    pub label: String,
}

/// The pill id for `kind` linking to `target`.
pub fn pill_id(kind: Kind, target: &str) -> String {
    match kind {
        Kind::Image => format!("{IMAGE_PREFIX}{target}"),
        Kind::File => format!("{FILE_PREFIX}{target}"),
    }
}

/// `Some((kind, target))` when `id` is an image's or attachment's pill id.
pub fn parse_id(id: &str) -> Option<(Kind, &str)> {
    if let Some(t) = id.strip_prefix(IMAGE_PREFIX) {
        return Some((Kind::Image, t));
    }
    id.strip_prefix(FILE_PREFIX).map(|t| (Kind::File, t))
}

/// File extensions drawn as images. Anything else is an attachment chip.
const IMAGE_EXTENSIONS: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif", "avif", "ico",
];

/// An image when the name's extension is one Rune decodes, otherwise a file.
pub fn kind_for_name(name: &str) -> Kind {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext {
        Some(e) if IMAGE_EXTENSIONS.contains(&e.as_str()) => Kind::Image,
        _ => Kind::File,
    }
}

// ---------------------------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------------------------

/// `![label](target)` or `[label](target)`.
pub fn to_markdown(kind: Kind, label: &str, target: &str) -> String {
    let bang = if kind == Kind::Image { "!" } else { "" };
    format!("{bang}[{}]({})", escape_label(label), format_dest(target))
}

/// Backslash-escapes what would end or nest the link text.
pub(crate) fn escape_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, '\\' | '[' | ']') {
            out.push('\\');
        }
        // A label never holds a line break; keep the Markdown on one line.
        out.push(if c == '\n' || c == '\r' { ' ' } else { c });
    }
    out
}

/// A link destination CommonMark reads back as `target`: bare when it can be, otherwise in
/// `<…>` (spaces, unbalanced parentheses).
pub(crate) fn format_dest(target: &str) -> String {
    let mut depth: i32 = 0;
    let mut balanced = true;
    for c in target.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    balanced = false;
                }
            }
            _ => {}
        }
    }
    let bare = !target.is_empty()
        && balanced
        && depth == 0
        && !target.starts_with('<')
        && !target.chars().any(|c| c.is_whitespace() || c.is_control());
    let mut out = String::with_capacity(target.len() + 2);
    if bare {
        for c in target.chars() {
            if c == '\\' {
                out.push('\\');
            }
            out.push(c);
        }
        return out;
    }
    out.push('<');
    for c in target.chars() {
        if matches!(c, '\\' | '<' | '>') {
            out.push('\\');
        }
        // `<…>` can't hold a line break.
        if c == '\n' || c == '\r' {
            out.push_str("%0A");
            continue;
        }
        out.push(c);
    }
    out.push('>');
    out
}

/// An inline link or image read from Markdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub image: bool,
    /// The link text, escapes undone.
    pub label: String,
    /// The destination, escapes undone and `<…>` taken off.
    pub dest: String,
    /// Index just past the closing `)`.
    pub end: usize,
}

/// The inline link or image starting at `chars[i]` (`![` or `[`), if there is one. Follows
/// CommonMark for the destination and title; the text may not hold unescaped brackets.
pub fn parse_link(chars: &[char], i: usize) -> Option<Link> {
    let image = chars.get(i) == Some(&'!');
    let open = if image { i + 1 } else { i };
    if chars.get(open) != Some(&'[') {
        return None;
    }
    // Link text.
    let mut label = String::new();
    let mut j = open + 1;
    loop {
        let c = *chars.get(j)?;
        match c {
            '\\' if chars.get(j + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                label.push(chars[j + 1]);
                j += 2;
            }
            '[' => return None,
            ']' => break,
            _ => {
                label.push(c);
                j += 1;
            }
        }
    }
    j += 1;
    if chars.get(j) != Some(&'(') {
        return None;
    }
    j += 1;
    let skip_ws = |j: &mut usize| {
        while chars.get(*j).is_some_and(|c| *c == ' ' || *c == '\t') {
            *j += 1;
        }
    };
    skip_ws(&mut j);
    // Destination.
    let mut dest = String::new();
    if chars.get(j) == Some(&'<') {
        j += 1;
        loop {
            let c = *chars.get(j)?;
            match c {
                '\\' if chars.get(j + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                    dest.push(chars[j + 1]);
                    j += 2;
                }
                '>' => {
                    j += 1;
                    break;
                }
                '<' | '\n' => return None,
                _ => {
                    dest.push(c);
                    j += 1;
                }
            }
        }
    } else {
        let mut depth = 0usize;
        while let Some(&c) = chars.get(j) {
            match c {
                '\\' if chars.get(j + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                    dest.push(chars[j + 1]);
                    j += 2;
                    continue;
                }
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                c if c.is_whitespace() || c.is_control() => break,
                _ => {}
            }
            dest.push(c);
            j += 1;
        }
        if depth != 0 {
            return None;
        }
    }
    // Optional title, dropped.
    let before_title = j;
    skip_ws(&mut j);
    if j > before_title
        && let Some(&q) = chars.get(j)
        && matches!(q, '"' | '\'' | '(')
    {
        let close = if q == '(' { ')' } else { q };
        j += 1;
        loop {
            let c = *chars.get(j)?;
            if c == '\\' && chars.get(j + 1).is_some() {
                j += 2;
                continue;
            }
            j += 1;
            if c == close {
                break;
            }
        }
        skip_ws(&mut j);
    }
    if chars.get(j) != Some(&')') {
        return None;
    }
    Some(Link {
        image,
        label,
        dest,
        end: j + 1,
    })
}

/// A target that points at a file beside the note: not empty, no scheme (`https:`, `mailto:`,
/// `C:`), not absolute, not a fragment or query.
pub fn is_local(target: &str) -> bool {
    if target.is_empty() || target.starts_with(['/', '\\', '#', '?', '~']) {
        return false;
    }
    let first = target.split(['/', '\\']).next().unwrap_or("");
    !first.contains(':')
}

/// The media pill for an inline link read from Markdown, when it points at a local file. An
/// image (`![…](…)`) stays an image whatever its extension; a link is an attachment.
pub fn from_link(link: &Link) -> Option<Media> {
    if !is_local(&link.dest) {
        return None;
    }
    let label = if link.label.trim().is_empty() {
        file_name(&link.dest)
    } else {
        link.label.clone()
    };
    Some(Media {
        kind: if link.image { Kind::Image } else { Kind::File },
        target: link.dest.clone(),
        label,
    })
}

// ---------------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------------

/// Encodes a path relative to the notes folder as a link target, as mm-store writes its links:
/// spaces and the characters that would end or confuse a Markdown link are percent-encoded.
pub fn encode_target(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            '\\' => out.push_str("%5C"),
            c => out.push(c),
        }
    }
    out
}

/// `target` with `%XX` escapes decoded. `None` when the bytes aren't UTF-8.
pub fn decode_target(target: &str) -> Option<String> {
    let b = target.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// The file name a target ends with, decoded; the target itself when that fails.
pub fn file_name(target: &str) -> String {
    let decoded = decode_target(target).unwrap_or_else(|| target.to_owned());
    decoded
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(&decoded)
        .to_owned()
}

/// Why a linked file can't be shown or opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// Nothing at that path (deleted, renamed, or not synced yet).
    Missing,
    /// The link, after following symlinks, leaves the note's folder, or isn't a relative path.
    Outside,
    /// It's there but isn't a regular file, or can't be read.
    Unreadable,
    /// The note isn't in a folder yet (not saved to disk).
    NoFolder,
}

/// The notes folder a note in `dir` belongs to: `dir` itself, or its parent when `dir` is one of
/// its folders of notes (the notes folder holds `.mindmirror`, a folder of notes doesn't). Links
/// in a note in a folder can reach notes and files anywhere in the notes folder, never outside.
pub fn notes_root(dir: &Path) -> &Path {
    let marked = |d: &Path| d.join(".mindmirror").is_dir();
    match dir.parent() {
        Some(parent) if !marked(dir) && marked(parent) => parent,
        _ => dir,
    }
}

/// The file `target` points at, read from the note's `folder`, checked to be a regular file
/// inside the notes folder ([`notes_root`]) after following every symlink. Call it each time
/// the file is used: a link that was fine can change.
pub fn resolve(folder: &Path, target: &str) -> Result<PathBuf, Unavailable> {
    if !is_local(target) {
        return Err(Unavailable::Outside);
    }
    let decoded = decode_target(target).ok_or(Unavailable::Unreadable)?;
    if decoded.contains('\0') {
        return Err(Unavailable::Unreadable);
    }
    let rel = Path::new(&decoded);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return Err(Unavailable::Outside);
    }
    let base = folder.canonicalize().map_err(|_| Unavailable::NoFolder)?;
    let root = notes_root(&base).to_path_buf();
    let path = base.join(rel);
    let real = match path.canonicalize() {
        Ok(p) => p,
        // Nothing there, or a symlink to nothing.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Unavailable::Missing),
        Err(_) => return Err(Unavailable::Unreadable),
    };
    if !real.starts_with(&root) {
        return Err(Unavailable::Outside);
    }
    match std::fs::metadata(&real) {
        Ok(m) if m.is_file() => Ok(real),
        Ok(_) => Err(Unavailable::Unreadable),
        Err(_) => Err(Unavailable::Missing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(s: &str) -> Option<Link> {
        let chars: Vec<char> = s.chars().collect();
        parse_link(&chars, 0)
    }

    #[test]
    fn ids_carry_the_kind_and_target() {
        let id = pill_id(Kind::Image, "Note.assets/a%20b.png");
        assert_eq!(id, "img:Note.assets/a%20b.png");
        assert_eq!(parse_id(&id), Some((Kind::Image, "Note.assets/a%20b.png")));
        assert_eq!(parse_id("file:x.pdf"), Some((Kind::File, "x.pdf")));
        assert_eq!(parse_id("task:1:open"), None);
    }

    #[test]
    fn kinds_come_from_the_extension() {
        assert_eq!(kind_for_name("Photo.JPG"), Kind::Image);
        assert_eq!(kind_for_name("map.webp"), Kind::Image);
        assert_eq!(kind_for_name("drawing.svg"), Kind::File);
        assert_eq!(kind_for_name("README"), Kind::File);
        assert_eq!(kind_for_name("report.pdf"), Kind::File);
    }

    #[test]
    fn links_parse_with_bare_and_angle_destinations_and_titles() {
        let l = link("![map](Trip%20plan.assets/map.png)").unwrap();
        assert!(l.image);
        assert_eq!(
            (l.label.as_str(), l.dest.as_str()),
            ("map", "Trip%20plan.assets/map.png")
        );
        let l = link("[a \\] b](<My Note.assets/a (1).pdf> \"title\")").unwrap();
        assert!(!l.image);
        assert_eq!(l.label, "a ] b");
        assert_eq!(l.dest, "My Note.assets/a (1).pdf");
        let l = link("[x](f(1).txt 'title')").unwrap();
        assert_eq!(l.dest, "f(1).txt");
        assert_eq!(
            link("[x](a b)"),
            None,
            "a bare destination can't hold a space"
        );
        assert_eq!(link("[x](a(b)"), None, "unbalanced parentheses");
        assert_eq!(link("[x] (a)"), None);
        assert_eq!(link("[[x]](a)"), None, "nested brackets aren't links here");
        assert_eq!(link("[x](a"), None);
    }

    #[test]
    fn destinations_round_trip_through_markdown() {
        for target in [
            "Note.assets/photo%202.png",
            "Lisbon (Dec).assets/map (1).png",
            "Ünïcödé 日本.assets/写真.jpg",
            "a\\b.png",
            "weird<name>.png",
            "x)y.pdf",
            "has\ttab.txt",
        ] {
            let md = to_markdown(Kind::File, "label [1]", target);
            let l = link(&md).unwrap_or_else(|| panic!("{md} parses"));
            assert_eq!(l.dest, target, "{md}");
            assert_eq!(l.label, "label [1]");
            assert_eq!(l.end, md.chars().count());
        }
        assert_eq!(
            to_markdown(Kind::Image, "map.png", "Trip%20plan.assets/map.png"),
            "![map.png](Trip%20plan.assets/map.png)",
            "mm-store's encoded links stay bare"
        );
        assert_eq!(
            to_markdown(Kind::File, "a.pdf", "My Note.assets/a.pdf"),
            "[a.pdf](<My Note.assets/a.pdf>)"
        );
    }

    #[test]
    fn only_relative_local_targets_count() {
        for t in [
            "a.png",
            "Note.assets/a.png",
            "./a.png",
            "../other/a.png",
            "a%3Ab.png",
        ] {
            assert!(is_local(t), "{t}");
        }
        for t in [
            "",
            "https://example.com/a.png",
            "mailto:a@b.c",
            "file:///etc/passwd",
            "C:/x.png",
            "/etc/passwd",
            "\\\\server\\share",
            "#top",
            "~/x.png",
        ] {
            assert!(!is_local(t), "{t}");
        }
    }

    #[test]
    fn targets_decode_and_name_their_file() {
        assert_eq!(
            decode_target("a%20b%28%29.png").as_deref(),
            Some("a b().png")
        );
        assert_eq!(decode_target("100%25").as_deref(), Some("100%"));
        assert_eq!(decode_target("bad%zz").as_deref(), Some("bad%zz"));
        assert_eq!(decode_target("%E6%97%A5.png").as_deref(), Some("日.png"));
        assert_eq!(decode_target("%FF"), None, "not UTF-8");
        assert_eq!(file_name("Note.assets/my%20photo.png"), "my photo.png");
    }
}
