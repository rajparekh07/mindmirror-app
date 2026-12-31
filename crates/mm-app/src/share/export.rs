//! What leaves the app as Markdown: kept agent cards as the text they show, mentions as names,
//! and links to the note's images and files pointed at the copies the export makes.

use std::path::{Path, PathBuf};

use crate::editor::markdown::Fence;
use crate::editor::media;

/// The note's Markdown for sharing: each kept agent card's fenced `a2ui` block becomes the text
/// the card shows ([`mm_ui::card_markdown`]), and each mention (`[@Name](mindmirror:...)`)
/// becomes `@Name`. Code blocks are left as they are.
pub(super) fn export_markdown(md: &str) -> String {
    export(md, mm_ui::card_markdown)
}

/// [`export_markdown`] for the PDF, whose tables keep their column widths
/// ([`mm_ui::card_markdown_with_widths`]).
pub(super) fn export_for_print(md: &str) -> String {
    export(md, mm_ui::card_markdown_with_widths)
}

fn export(md: &str, card_markdown: fn(&str) -> Option<String>) -> String {
    let mut out = Vec::new();
    let lines: Vec<&str> = md.split('\n').collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some((fence, info)) = Fence::opened_by(line) {
            // The block's body, up to the closing fence (or the note's end).
            let mut j = i + 1;
            while j < lines.len() && !fence.closed_by(lines[j]) {
                j += 1;
            }
            let body = &lines[i + 1..j.min(lines.len())];
            if info.trim() == "a2ui" && j < lines.len() {
                match card_markdown(&body.join("\n")) {
                    Some(card) if !card.trim().is_empty() => out.push(card),
                    Some(_) => {}
                    None => out.push("\\[An agent card that couldn't be read\\]".to_owned()),
                }
            } else {
                out.push(line.to_owned());
                out.extend(body.iter().map(|l| (*l).to_owned()));
                if j < lines.len() {
                    out.push(lines[j].to_owned());
                }
            }
            i = j + 1;
            continue;
        }
        out.push(mentions_as_text(line));
        i += 1;
    }
    out.join("\n")
}

/// `[@Name](mindmirror:...)` as `@Name`, outside code spans.
fn mentions_as_text(line: &str) -> String {
    if !line.contains("](mindmirror:") {
        return line.to_owned();
    }
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut in_code = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            out.push(c);
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '`' {
            in_code = !in_code;
        }
        if !in_code
            && c == '['
            && let Some(link) = media::parse_link(&chars, i)
            && link.dest.starts_with("mindmirror:")
        {
            out.push_str(&media::escape_label(&link.label));
            i = link.end;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The note's images and files, copied beside an exported `.md` file: each local link that
/// resolves inside the notes folder is pointed at `<stem> files/<name>`.
pub(super) struct Linked {
    pub(super) markdown: String,
    /// (the file in the notes folder, its new path relative to the export's folder)
    pub(super) files: Vec<(PathBuf, String)>,
}

pub(super) fn relink(md: &str, folder: Option<&Path>, stem: &str) -> Linked {
    let Some(folder) = folder else {
        return Linked {
            markdown: md.to_owned(),
            files: Vec::new(),
        };
    };
    let dir = format!("{stem} files");
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut out = Vec::new();
    let mut fence: Option<Fence> = None;
    for line in md.split('\n') {
        let in_code = fence.is_some();
        fence = match fence {
            Some(f) => (!f.closed_by(line)).then_some(f),
            None => Fence::opened_by(line).map(|(f, _)| f),
        };
        if in_code || fence.is_some() {
            out.push(line.to_owned());
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut s = String::with_capacity(line.len());
        let mut i = 0;
        let mut in_code = false;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' && i + 1 < chars.len() {
                s.push(c);
                s.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '`' {
                in_code = !in_code;
            }
            if !in_code
                && (c == '[' || c == '!')
                && let Some(link) = media::parse_link(&chars, i)
                && let Some(m) = media::from_link(&link)
                && let Ok(path) = media::resolve(folder, &m.target)
            {
                // A link to another note leaves as its words: that note is another file of
                // the user's, never sent along without their choosing it.
                if crate::editor::attachments::is_note(&path) {
                    let words = link.label.trim();
                    if words.is_empty() {
                        let name = media::file_name(&m.target);
                        let stem = name.rsplit_once('.').map_or(name.as_str(), |(b, _)| b);
                        s.push_str(&escape_text(stem));
                    } else {
                        s.push_str(words);
                    }
                    i = link.end;
                    continue;
                }
                let rel = match files.iter().find(|(p, _)| *p == path) {
                    Some((_, rel)) => rel.clone(),
                    None => {
                        let name = unique_name(&files, &media::file_name(&m.target));
                        let rel = format!("{dir}/{name}");
                        files.push((path, rel.clone()));
                        rel
                    }
                };
                s.push_str(&media::to_markdown(
                    m.kind,
                    &link.label,
                    &media::encode_target(&rel),
                ));
                i = link.end;
                continue;
            }
            s.push(c);
            i += 1;
        }
        out.push(s);
    }
    Linked {
        markdown: out.join("\n"),
        files,
    }
}

/// `name`, or `name 2`, `name 3`, ... (before the extension) when another linked file took it.
/// Names are compared as a Mac's disk compares them, ignoring case and how accents are encoded,
/// so `Photo.png` and `photo.png` never land on one file.
fn unique_name(files: &[(PathBuf, String)], name: &str) -> String {
    let taken = |n: &str| {
        let n = fold(n);
        files
            .iter()
            .any(|(_, r)| r.rsplit('/').next().is_some_and(|r| fold(r) == n))
    };
    if !taken(name) {
        return name.to_owned();
    }
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b, format!(".{e}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| format!("{base} {n}{ext}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| name.to_owned())
}

/// A file name as a case- and normalization-insensitive disk sees it.
fn fold(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    name.nfc().collect::<String>().to_lowercase()
}

/// Backslash-escapes the characters that would turn plain words into Markdown markup.
fn escape_text(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if matches!(c, '\\' | '*' | '_' | '[' | ']' | '`' | '<' | '>') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
