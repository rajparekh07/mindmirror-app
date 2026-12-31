//! How the settings, and the rest of the app, word an agent's name, a remembered permission and
//! a folder: on one line, with nothing invisible in it, and with `~` for the home folder.

use std::path::{Path, PathBuf};

use crate::ask::{self, Grant};

/// `text` as one line of plain text: control characters and blank fillers become spaces, runs
/// of spaces become one, and direction, zero-width and other invisible characters are dropped, so
/// a name can't reverse or hide the text around it. Empty when nothing visible is left.
pub fn one_line(text: &str) -> String {
    let kept: String = text
        .chars()
        // Control characters and blank fillers (Hangul fillers, the braille blank) read as
        // spaces, so a name of nothing but them is empty.
        .map(|c| {
            if c.is_control()
                || matches!(
                    c,
                    '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{2800}'
                )
            {
                ' '
            } else {
                c
            }
        })
        .filter(|c| {
            !matches!(c,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
                    | '\u{061c}' | '\u{feff}' | '\u{00ad}' | '\u{180e}' | '\u{fff9}'..='\u{fffb}'
                    | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e007f}')
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An agent's name as mindmirror shows it on answers, cards and menus: one line, without
/// control, direction or zero-width characters, at most 40 characters, and "Untitled agent"
/// when nothing is left. Settings are the user's, but this keeps a hand-edited name from
/// reversing or hiding text around it.
pub fn shown_name(name: &str) -> String {
    const MAX: usize = 40;
    let one = one_line(name);
    if one.is_empty() {
        return "Untitled agent".into();
    }
    if one.chars().count() <= MAX {
        return one;
    }
    let mut cut: String = one.chars().take(MAX - 1).collect();
    cut.push('…');
    cut
}

/// A rule as the settings page says it: "Read files", "Edit files in ~/mindmirror".
pub fn describe(grant: &Grant) -> String {
    let what = match grant {
        Grant::Kind(k) => ask::kind_plural(Some(k)).to_owned(),
        Grant::EditIn(f) => format!("edit files in {}", tilde(f)),
        Grant::KeepAnswers => "keep answers in the note without asking".to_owned(),
    };
    let mut chars = what.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => what,
    }
}

/// A folder as the Finder names it: `iCloud Drive › mindmirror` in iCloud Drive, else `~/x`.
pub(super) fn shown_path(p: &Path, home: Option<&Path>) -> String {
    home.and_then(|home| mm_icloud::shown(p, home))
        .unwrap_or_else(|| tilde(p))
}

pub(super) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// `/Users/me/x` as `~/x`.
pub(super) fn tilde(p: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty())
        && let Ok(rest) = p.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    p.display().to_string()
}
