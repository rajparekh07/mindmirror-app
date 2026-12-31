//! Writing an export's files: a file name from the note's title that no system refuses and that
//! isn't taken, the `.md` file with its linked files beside it, the PDF, and never replacing a
//! file that's there.

use std::path::{Path, PathBuf};

use super::export::{export_for_print, export_markdown, relink};
use super::{Source, pdf};

/// The most bytes in a file name's stem. File systems allow 255 bytes in a name; this leaves room
/// for " 9999", " files" and an extension. A cut never splits a character.
pub(super) const STEM_BYTES: usize = 200;

/// A file name for a note called `title`: no path separators, characters Finder or other systems
/// refuse, or invisible format characters (such as a right-to-left override that would make
/// `invoice\u{202E}fdp.exe` read as a PDF); at most [`STEM_BYTES`] bytes; "Untitled" when nothing is left.
pub(super) fn file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .filter(|c| !is_format(*c))
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let mut end = 0;
    for (i, c) in cleaned.char_indices() {
        if i + c.len_utf8() > STEM_BYTES {
            break;
        }
        end = i + c.len_utf8();
    }
    let cut = cleaned[..end].trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if cut.is_empty() {
        "Untitled".into()
    } else {
        cut.to_owned()
    }
}

/// Unicode's format characters (category Cf) that change how a name reads without showing:
/// direction marks and overrides, zero-width spaces and joiners outside emoji, and the like.
/// Zero-width joiners stay, as emoji sequences need them.
fn is_format(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}' | '\u{200C}' | '\u{200E}' | '\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0001}')
}

/// `dir/stem.ext`, or `dir/stem 2.ext`, ... when that's taken (as is the files folder, for a
/// Markdown export).
fn free_stem(dir: &Path, stem: &str, ext: &str) -> String {
    let taken = |s: &str| {
        dir.join(format!("{s}.{ext}")).exists() || dir.join(format!("{s} files")).exists()
    };
    if !taken(stem) {
        return stem.to_owned();
    }
    (2..10_000)
        .map(|n| format!("{stem} {n}"))
        .find(|s| !taken(s))
        .unwrap_or_else(|| format!("{stem} {}", std::process::id()))
}

/// Saves `note` as Markdown in `dir`, with its linked files copied beside it. Returns the
/// `.md` file's path.
pub(super) fn write_markdown(dir: &Path, note: &Source) -> Result<PathBuf, String> {
    write_markdown_with_files(dir, note).map(|(p, _)| p)
}

/// [`write_markdown`], also returning the linked files' copies.
pub(super) fn write_markdown_with_files(
    dir: &Path,
    note: &Source,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let stem = free_stem(dir, &file_stem(&note.title), "md");
    let md = export_markdown(&note.markdown);
    let linked = relink(&md, note.folder.as_deref(), &stem);
    let path = dir.join(format!("{stem}.md"));
    let mut text = linked.markdown;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    write_new(&path, text.as_bytes())?;
    let mut copies = Vec::with_capacity(linked.files.len());
    if !linked.files.is_empty() {
        // `free_stem` picked a stem whose files folder isn't there, so this makes a new one:
        // nothing already in Downloads is written into.
        let folder = dir.join(format!("{stem} files"));
        std::fs::create_dir(&folder).map_err(|e| describe(&folder, &e))?;
    }
    for (from, rel) in &linked.files {
        let to = dir.join(rel);
        copy_new(from, &to)?;
        copies.push(to);
    }
    Ok((path, copies))
}

/// Saves `note` as a PDF in `dir`. Returns its path.
pub(super) fn write_pdf(dir: &Path, note: &Source) -> Result<PathBuf, String> {
    let stem = free_stem(dir, &file_stem(&note.title), "pdf");
    let md = export_for_print(&note.markdown);
    let path = dir.join(format!("{stem}.pdf"));
    write_new(
        &path,
        &pdf::to_pdf(&note.title, &md, note.folder.as_deref()),
    )?;
    Ok(path)
}

/// Writes a file that mustn't be there already, so an export never replaces anything.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| describe(path, &e))?;
    f.write_all(bytes).map_err(|e| describe(path, &e))
}

/// Copies `from` to `to`, which mustn't be there already.
fn copy_new(from: &Path, to: &Path) -> Result<(), String> {
    let mut src = std::fs::File::open(from).map_err(|e| describe(from, &e))?;
    let mut dst = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|e| describe(to, &e))?;
    std::io::copy(&mut src, &mut dst).map_err(|e| describe(from, &e))?;
    Ok(())
}

fn describe(path: &Path, e: &std::io::Error) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("mindmirror can't write “{name}”"),
        std::io::ErrorKind::NotFound => format!("“{name}” isn't there"),
        _ => format!("“{name}”: {e}"),
    }
}
