//! What a file or folder name in the notes folder means (a note, an iCloud placeholder, a folder
//! of notes), and taking apart and joining a note's path relative to the notes folder.

use super::ASSETS_SUFFIX;
use crate::fsutil::fold_name;

pub(crate) fn is_note_file_name(name: &str) -> bool {
    !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && name.len() > 3
        && name.is_char_boundary(name.len() - 3)
        && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

/// The note file an iCloud Drive placeholder stands for: `.Packing list.md.icloud` is what
/// macOS leaves for `Packing list.md` while the file is in iCloud and not on this Mac.
pub(crate) fn placeholder_for(name: &str) -> Option<&str> {
    let inner = name.strip_prefix('.')?.strip_suffix(".icloud")?;
    is_note_file_name(inner).then_some(inner)
}

pub(crate) fn stem_of(file_name: &str) -> &str {
    let file_name = file_part(file_name);
    &file_name[..file_name.len() - 3]
}

/// Whether `name` can be a folder of notes: a plain name that isn't hidden, isn't a note's
/// assets folder and has no path in it.
pub(crate) fn is_folder_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !fold_name(name).ends_with(ASSETS_SUFFIX)
        && name.trim() == name
}

/// The `n`th name to try when `base` may be taken: `base` itself first, then `base 2`,
/// `base 3`, ...
pub(crate) fn numbered(base: &str, n: u32) -> String {
    if n == 1 {
        base.to_owned()
    } else {
        format!("{base} {n}")
    }
}

/// A note's place in the notes folder: its file name, or `<folder>/<file name>`.
pub(crate) fn is_note_path(rel: &str) -> bool {
    match rel.split_once('/') {
        None => is_note_file_name(rel),
        Some((folder, name)) => is_folder_name(folder) && is_note_file_name(name),
    }
}

/// The folder part of a note's place, if it's in a folder.
pub(crate) fn folder_part(rel: &str) -> Option<&str> {
    rel.split_once('/').map(|(f, _)| f)
}

/// The file name part of a note's place.
pub(crate) fn file_part(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, n)| n)
}

/// A note's place from its folder and file name.
pub(crate) fn join_rel(folder: Option<&str>, name: &str) -> String {
    match folder {
        Some(f) => format!("{f}/{name}"),
        None => name.to_owned(),
    }
}
