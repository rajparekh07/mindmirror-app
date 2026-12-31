//! Finding links into a note's assets folder, so a rename can point them at the new folder.
//!
//! mm-store never rewrites a note itself. It hands back [`TextEdit`]s and the app applies them to
//! its buffer as one undoable edit, which autosave then writes.

use std::ops::Range;

use crate::fsutil::encode_link;

/// Replace the bytes in `range` of the text with `replacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub replacement: String,
}

/// Applies edits sorted by position and not overlapping, as [`asset_link_edits`] returns them.
pub fn apply_edits(text: &str, edits: &[TextEdit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for e in edits {
        if e.range.start < at || e.range.end > text.len() {
            continue;
        }
        out.push_str(&text[at..e.range.start]);
        out.push_str(&e.replacement);
        at = e.range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// Edits that point links into `<old_title>.assets/` at `<new_title>.assets/`.
///
/// Covers inline links and images (`](…)` and `](<…>)`), reference definitions (`[x]: …`) and
/// HTML `src="…"`, each with or without a leading `./`, in the encoded form mm-store writes and the
/// raw form people type. Text inside code blocks and inline code is left alone.
pub fn asset_link_edits(text: &str, old_title: &str, new_title: &str) -> Vec<TextEdit> {
    let old_raw = format!("{old_title}.assets/");
    let new_raw = format!("{new_title}.assets/");
    let old_enc = encode_link(&old_raw);
    let new_enc = encode_link(&new_raw);
    let code = code_ranges(text);

    let mut starts: Vec<usize> = Vec::new();
    for marker in ["](", "src=\"", "src='"] {
        starts.extend(text.match_indices(marker).map(|(i, _)| i + marker.len()));
    }
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        if let Some(off) = reference_target(line) {
            starts.push(line_start + off);
        }
        line_start += line.len();
    }
    starts.sort_unstable();
    starts.dedup();

    let mut edits = Vec::new();
    for s in starts {
        if code.iter().any(|r| r.contains(&s)) {
            continue;
        }
        let mut p = s;
        let angle = text[p..].starts_with('<');
        if angle {
            p += 1;
        }
        if text[p..].starts_with("./") {
            p += 2;
        }
        let rest = &text[p..];
        // Inside <…> spaces are allowed, so prefer the raw form there; elsewhere the encoded one.
        let forms = if angle {
            [(&old_raw, &new_raw), (&old_enc, &new_enc)]
        } else {
            [(&old_enc, &new_enc), (&old_raw, &new_raw)]
        };
        if let Some((old, new)) = forms
            .into_iter()
            .find(|(old, _)| rest.starts_with(old.as_str()))
        {
            edits.push(TextEdit {
                range: p..p + old.len(),
                replacement: new.clone(),
            });
        }
    }
    edits
}

/// For a reference definition line like `[label]: target`, the byte offset of `target`.
fn reference_target(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    if !rest.starts_with('[') || rest.starts_with("[^") {
        return None;
    }
    let close = rest.find("]:")?;
    if close < 2 {
        return None;
    }
    let after = &rest[close + 2..];
    let ws = after.len() - after.trim_start_matches([' ', '\t']).len();
    Some(indent + close + 2 + ws)
}

/// Byte ranges of fenced code blocks and inline code spans.
fn code_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize, usize)> = None; // (char, run length, block start)
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        let line_end = line_start + line.len();
        let indent = line.len() - line.trim_start_matches(' ').len();
        let body = line[indent..].trim_end_matches(['\n', '\r']);
        let run = |c: u8| body.bytes().take_while(|b| *b == c).count();
        match fence {
            Some((c, n, start)) => {
                let r = run(c);
                if indent <= 3 && r >= n && body[r..].trim().is_empty() {
                    out.push(start..line_end);
                    fence = None;
                }
            }
            None => {
                let opener = (*b"`~")
                    .into_iter()
                    .map(|c| (c, run(c)))
                    .find(|(_, r)| *r >= 3);
                if let (true, Some((c, r))) = (indent <= 3, opener) {
                    fence = Some((c, r, line_start));
                } else {
                    inline_code(line, line_start, &mut out);
                }
            }
        }
        line_start = line_end;
    }
    if let Some((_, _, start)) = fence {
        out.push(start..text.len());
    }
    out
}

fn inline_code(line: &str, offset: usize, out: &mut Vec<Range<usize>>) {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let n = b[i..].iter().take_while(|c| **c == b'`').count();
        let mut j = i + n;
        let mut closed = None;
        while j < b.len() {
            if b[j] == b'`' {
                let m = b[j..].iter().take_while(|c| **c == b'`').count();
                if m == n {
                    closed = Some(j + m);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match closed {
            Some(end) => {
                out.push(offset + i..offset + end);
                i = end;
            }
            None => i += n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewrite(text: &str, old: &str, new: &str) -> String {
        apply_edits(text, &asset_link_edits(text, old, new))
    }

    #[test]
    fn rewrites_every_link_form() {
        let text = "![a](Trip%20plan.assets/a.png)\n\
                    ![b](<Trip plan.assets/b c.png>)\n\
                    ![c](./Trip%20plan.assets/c.png)\n\
                    [ref]: Trip%20plan.assets/d.pdf\n\
                    <img src=\"Trip%20plan.assets/e.png\"> <img src='./Trip plan.assets/f.png'>\n\
                    [other](Trip plan notes.md) Trip plan.assets/ plain text stays\n";
        assert_eq!(
            rewrite(text, "Trip plan", "Lisbon (Dec)"),
            "![a](Lisbon%20%28Dec%29.assets/a.png)\n\
             ![b](<Lisbon (Dec).assets/b c.png>)\n\
             ![c](./Lisbon%20%28Dec%29.assets/c.png)\n\
             [ref]: Lisbon%20%28Dec%29.assets/d.pdf\n\
             <img src=\"Lisbon%20%28Dec%29.assets/e.png\"> <img src='./Lisbon (Dec).assets/f.png'>\n\
             [other](Trip plan notes.md) Trip plan.assets/ plain text stays\n"
        );
    }

    #[test]
    fn leaves_code_alone() {
        let text = "![x](Old.assets/x.png)\n\
                    ```md\n![y](Old.assets/y.png)\n```\n\
                    ~~~~\n[r]: Old.assets/r.png\n~~~~\n\
                    see `![z](Old.assets/z.png)` and ``![w](Old.assets/w.png)``\n\
                    ![v](Old.assets/v.png)\n";
        assert_eq!(
            rewrite(text, "Old", "New"),
            "![x](New.assets/x.png)\n\
             ```md\n![y](Old.assets/y.png)\n```\n\
             ~~~~\n[r]: Old.assets/r.png\n~~~~\n\
             see `![z](Old.assets/z.png)` and ``![w](Old.assets/w.png)``\n\
             ![v](New.assets/v.png)\n"
        );
    }

    #[test]
    fn unclosed_fence_runs_to_the_end() {
        let text = "```\n![y](Old.assets/y.png)\n";
        assert!(asset_link_edits(text, "Old", "New").is_empty());
    }

    #[test]
    fn non_ascii_and_no_matches() {
        let text = "Pärnu ![é](Café.assets/é.png) `x`";
        assert_eq!(
            rewrite(text, "Café", "Kohvik"),
            "Pärnu ![é](Kohvik.assets/é.png) `x`"
        );
        assert!(asset_link_edits("nothing here", "Old", "New").is_empty());
    }
}

/// Where a link written in a note resolves to, as a place in the notes folder (`<name>` or
/// `<folder>/<name>`): `target` (decoded, as in the Markdown) read from the note's `folder`
/// (`None` at the top). `./` and one `../` are understood. `None` when it leaves the notes
/// folder, goes more than one folder down, or isn't a relative path.
pub fn resolve_link(folder: Option<&str>, target: &str) -> Option<String> {
    if target.is_empty()
        || target.starts_with('/')
        || target.contains('\\')
        || target.contains("://")
        || target.starts_with('#')
    {
        return None;
    }
    let mut parts: Vec<&str> = folder.into_iter().collect();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    (!parts.is_empty() && parts.len() <= 3).then(|| parts.join("/"))
}

/// The link to write in a note in `folder` (`None` at the top) to reach `to`, a place in the
/// notes folder (`<name>`, `<folder>/<name>` or deeper, as [`resolve_link`] gives): relative to
/// the note, as Markdown links are.
pub fn link_from(folder: Option<&str>, to: &str) -> String {
    match folder {
        None => to.to_owned(),
        Some(f) => match to.strip_prefix(f).and_then(|r| r.strip_prefix('/')) {
            Some(inside) => inside.to_owned(),
            None => format!("../{to}"),
        },
    }
}

#[cfg(test)]
mod folder_link_tests {
    use super::*;

    #[test]
    fn links_resolve_from_the_notes_folder() {
        assert_eq!(resolve_link(None, "Plan.md").as_deref(), Some("Plan.md"));
        assert_eq!(
            resolve_link(None, "./Work/Plan.md").as_deref(),
            Some("Work/Plan.md")
        );
        assert_eq!(
            resolve_link(Some("Work"), "Plan.md").as_deref(),
            Some("Work/Plan.md")
        );
        assert_eq!(
            resolve_link(Some("Work"), "../Top.md").as_deref(),
            Some("Top.md")
        );
        assert_eq!(
            resolve_link(Some("Work"), "../Home/Garden.md").as_deref(),
            Some("Home/Garden.md")
        );
        assert_eq!(
            resolve_link(Some("Work"), "Plan.assets/x.png").as_deref(),
            Some("Work/Plan.assets/x.png")
        );
        assert_eq!(resolve_link(None, "../outside.md"), None);
        assert_eq!(resolve_link(Some("Work"), "../../outside.md"), None);
        assert_eq!(resolve_link(None, "/etc/passwd"), None);
        assert_eq!(resolve_link(None, "https://example.com/x.md"), None);
        assert_eq!(resolve_link(None, ""), None);
    }

    #[test]
    fn links_are_written_relative_to_the_note() {
        assert_eq!(link_from(None, "Work/Plan.md"), "Work/Plan.md");
        assert_eq!(link_from(Some("Work"), "Work/Plan.md"), "Plan.md");
        assert_eq!(link_from(Some("Work"), "Top.md"), "../Top.md");
        assert_eq!(
            link_from(Some("Work"), "Home/Garden.md"),
            "../Home/Garden.md"
        );
        // A folder whose name starts like another's is still another folder.
        assert_eq!(link_from(Some("Work"), "Workshop/X.md"), "../Workshop/X.md");
        for (folder, to) in [
            (None, "Top.md"),
            (Some("Work"), "Top.md"),
            (Some("Work"), "Work/Plan.md"),
            (None, "Home/Garden.md"),
            (Some("Home"), "Work/Plan.md"),
        ] {
            assert_eq!(
                resolve_link(folder, &link_from(folder, to)).as_deref(),
                Some(to),
                "round trip from {folder:?} to {to}"
            );
        }
    }
}
