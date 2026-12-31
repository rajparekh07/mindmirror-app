//! The mindmirror UI skill: what agents are taught about building UI in a note, installed into
//! the notes folder (the agents' working folder) in the skill formats the agents read.
//!
//! An Agent Skill is a folder with a `SKILL.md`: YAML frontmatter (`name`, `description`) and
//! Markdown instructions. Agents list skills by name and description at session start and read
//! the rest when a request fits. mindmirror writes the same skill to two places in the notes
//! folder:
//!
//! - `.agents/skills/mindmirror-ui/SKILL.md`: Codex, Gemini CLI and Antigravity (Agy) read
//!   workspace skills here.
//! - `.claude/skills/mindmirror-ui/SKILL.md`: Claude Code's project skills, which Grok Build reads
//!   too as part of its Claude Code compatibility.
//!
//! Both sit in dot-folders, so they never show up as notes. The skill's last line records a
//! hash of everything above it. [`install`] rewrites a copy only while that hash still matches
//! (the user hasn't edited it) and the skill has changed, so a growing catalog reaches agents on
//! the next ask and a user's own edits are never overwritten. [`remove`] takes out only
//! unedited copies, and the folders mindmirror made for them when they are left empty.
//!
//! The component reference is [`crate::tools::ui_reference`], generated from mm-ui's catalog,
//! so new components appear in the skill without anyone editing it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::tools::{UI_GUIDE, ui_reference};

/// The skill's name: its folder and its frontmatter `name`.
pub const NAME: &str = "mindmirror-ui";

/// Where the skill goes, relative to the notes folder.
pub const PLACES: [&str; 2] = [".agents/skills", ".claude/skills"];

/// When agents should use the skill. Agents see this before they read the skill.
/// One line with no `: ` in it, so it stays a plain YAML string.
pub const DESCRIPTION: &str = "Use whenever the user asks, from a mindmirror note, to make or \
show something such as a card, form, checklist, tracker, picker, table, chart or board. Build it \
with mindmirror's ui_show tool from mindmirror's components, with no text around it.";

/// How to pick components. The generated reference below it is the full list.
const PICKING: &str = "## Picking components\n\
\n\
- Something to tick off: a Column of CheckBoxes, each bound to its own path in the data model.\n\
- Something to fill in (an expense, a contact, a booking): a Card holding TextFields, a \
DateTimeInput or a ChoicePicker, and a primary Button when the user should send it back to you.\n\
- One choice among a few: a ChoicePicker (chips for short labels).\n\
- A number in a range: a Slider with a label.\n\
- The note itself as columns: a Board, only as the root of a wholeNote surface.\n\
- A heading and a few facts: Text components in a Column; use variant caption for small print.\n\
- Several separate things: one surface each, so the user can insert them one at a time.\n\
- Keep a surface to what was asked. Leave out placeholders, instructions and decoration; the \
user can ask for more.\n\
\n\
Labels and text are plain words in the user's language. Put today's date or other facts you \
know straight into the components instead of describing them in text.";

/// The marker that ends every copy mindmirror writes: the skill's hash.
const MARK_LEAD: &str = "<!-- mindmirror-ui skill, written by mindmirror. Edit it and mindmirror stops updating it. hash ";
const MARK_END: &str = " -->";

/// The skill's text, without its hash line.
pub fn body() -> String {
    format!(
        "---\nname: {NAME}\ndescription: {DESCRIPTION}\n---\n\n\
# Building UI in mindmirror\n\n\
{UI_GUIDE}\n\n\
Call the tool as mindmirror gave it to you (often mcp__mindmirror__ui_show). Its description \
is the same reference as below, for this version of mindmirror.\n\n\
{PICKING}\n\n\
## Reference\n\n\
{}\n",
        ui_reference()
    )
}

/// The skill as mindmirror writes it: [`body`] and its hash line.
pub fn text() -> String {
    let body = body();
    format!("{body}\n{MARK_LEAD}{}{MARK_END}\n", hash(&body))
}

/// The skill's version: the hash of its body.
pub fn version() -> String {
    hash(&body())
}

/// FNV-1a: enough to tell two texts apart, not a security measure.
fn hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// What a copy on disk is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copy {
    /// No file.
    Missing,
    /// mindmirror's own, unedited, at this version.
    Ours { version: String },
    /// Someone changed it, or wrote it themselves: mindmirror leaves it alone.
    Edited,
}

/// Reads what is at `file`.
pub fn read_copy(file: &Path) -> io::Result<Copy> {
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Copy::Missing),
        // Not UTF-8: not ours.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ok(Copy::Edited),
        Err(e) => return Err(e),
    };
    let trimmed = text.strip_suffix('\n').unwrap_or(&text);
    let Some((body, last)) = trimmed.rsplit_once('\n') else {
        return Ok(Copy::Edited);
    };
    let Some(recorded) = last
        .strip_prefix(MARK_LEAD)
        .and_then(|r| r.strip_suffix(MARK_END))
    else {
        return Ok(Copy::Edited);
    };
    if hash(body) != recorded {
        return Ok(Copy::Edited);
    }
    Ok(Copy::Ours {
        version: recorded.to_owned(),
    })
}

/// The skill file for `place` (one of [`PLACES`]) in `folder`.
pub fn file_in(folder: &Path, place: &str) -> PathBuf {
    folder.join(place).join(NAME).join("SKILL.md")
}

/// What [`install`] did with each copy.
#[derive(Debug)]
pub enum Installed {
    Written(PathBuf),
    Updated(PathBuf),
    AlreadyCurrent(PathBuf),
    /// Edited by the user, or a link: left as it is.
    LeftAlone(PathBuf),
    /// This copy couldn't be checked or written; the other place was still tried.
    Failed(PathBuf, io::Error),
}

/// Writes the skill into the notes folder `folder` for every agent, or brings unedited copies up
/// to date. The folder must exist. Copies the user edited are left alone. Each place is tried on
/// its own, so a problem with one still installs the other.
///
/// The caller decides whether `folder` is a notes folder mindmirror may write agent settings
/// into (mm-app refuses `/`, volume roots, the home folder and its parents): in the home folder
/// these paths are the agents' global settings.
///
/// Nothing is written through a link. A folder on the way (`.claude`, `skills`,
/// `mindmirror-ui`) that is a link, or that resolves outside `folder`, fails that place; a
/// `SKILL.md` that is a link is left alone. The new text goes to a temporary file made fresh
/// (never one that is already there) and is renamed over `SKILL.md`, so an agent never reads
/// half a skill.
pub fn install(folder: &Path) -> io::Result<Vec<Installed>> {
    let root = real_folder(folder)?;
    let text = text();
    let version = version();
    Ok(PLACES
        .iter()
        .map(|place| {
            let file = file_in(folder, place);
            install_one(&root, folder, place, &text, &version)
                .unwrap_or_else(|e| Installed::Failed(file, e))
        })
        .collect())
}

/// `folder`, resolved, when it is a folder.
fn real_folder(folder: &Path) -> io::Result<PathBuf> {
    let root = folder.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} isn't a folder", folder.display()),
        ));
    }
    Ok(root)
}

fn install_one(
    root: &Path,
    folder: &Path,
    place: &str,
    text: &str,
    version: &str,
) -> io::Result<Installed> {
    let Some(dir) = skill_dir(root, folder, place, true)? else {
        return Err(io::Error::other("the skill's folder wasn't made"));
    };
    let file = dir.join("SKILL.md");
    if is_link(&file)? {
        return Ok(Installed::LeftAlone(file));
    }
    Ok(match read_copy(&file)? {
        Copy::Edited => Installed::LeftAlone(file),
        Copy::Ours { version: v } if v == version => Installed::AlreadyCurrent(file),
        Copy::Ours { .. } => {
            write_atomic(&dir, &file, text)?;
            Installed::Updated(file)
        }
        Copy::Missing => {
            write_atomic(&dir, &file, text)?;
            Installed::Written(file)
        }
    })
}

/// `path` is a link (without following it). False when nothing is there.
fn is_link(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(m.file_type().is_symlink()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// The skill's folder for `place` in `folder`, checked one part at a time: each part must be a
/// real folder, not a link, and the result must resolve inside `root` (`folder` resolved). With
/// `make`, missing parts are made; without it, `None` when a part is missing.
fn skill_dir(root: &Path, folder: &Path, place: &str, make: bool) -> io::Result<Option<PathBuf>> {
    let mut dir = folder.to_path_buf();
    for part in Path::new(place).join(NAME).components() {
        dir.push(part);
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(io::Error::other(format!(
                    "{} is a link; mindmirror doesn't write through links",
                    dir.display()
                )));
            }
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} isn't a folder",
                    dir.display()
                )));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && make => {
                // One part at a time, so a link made meanwhile isn't followed into.
                fs::create_dir(&dir)?;
                if !fs::symlink_metadata(&dir)?.is_dir() {
                    return Err(io::Error::other(format!(
                        "{} changed while it was made",
                        dir.display()
                    )));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    if !dir.canonicalize()?.starts_with(root) {
        return Err(io::Error::other(format!(
            "{} is outside the notes folder",
            dir.display()
        )));
    }
    Ok(Some(dir))
}

const TMP: &str = ".SKILL.md.mindmirror-tmp";

fn write_atomic(dir: &Path, file: &Path, text: &str) -> io::Result<()> {
    let tmp = dir.join(TMP);
    // A leftover, or anything planted there, goes (a link is removed, not followed).
    match fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let written = io::Write::write_all(&mut f, text.as_bytes())
        .and_then(|()| f.sync_all())
        .and_then(|()| fs::rename(&tmp, file));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Takes the skill out of the notes folder `folder`: every unedited copy, then the folders it
/// sat in when they are left empty (never a folder with anything else in it). Edited copies,
/// copies reached through a link and copies that can't be read stay. Returns the files removed.
pub fn remove(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let root = real_folder(folder)?;
    let mut removed = Vec::new();
    for place in PLACES {
        // A place reached through a link, or missing, is left as it is.
        let Ok(Some(dir)) = skill_dir(&root, folder, place, false) else {
            continue;
        };
        let file = dir.join("SKILL.md");
        let ours =
            !is_link(&file).unwrap_or(true) && matches!(read_copy(&file), Ok(Copy::Ours { .. }));
        if !ours {
            continue;
        }
        fs::remove_file(&file)?;
        removed.push(file.clone());
        // `mindmirror-ui`, `skills`, then `.agents` or `.claude`, each only if empty.
        let mut dir = file.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == folder || !d.starts_with(folder) || fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skill_has_frontmatter_the_rule_and_the_generated_catalog() {
        let t = text();
        assert!(
            t.starts_with("---\nname: mindmirror-ui\ndescription: "),
            "{t}"
        );
        let front = t.split("\n---\n").next().unwrap();
        assert_eq!(front.lines().count(), 3, "two keys, one line each: {front}");
        assert!(!DESCRIPTION.contains('\n') && !DESCRIPTION.contains(": "));
        assert!(t.contains(UI_GUIDE));
        for name in crate::tools::catalog_components() {
            assert!(t.contains(&format!("- {name}:")), "{name} is in the skill");
        }
        for spec in mm_ui::kit::KIT {
            assert!(
                t.contains(spec.name),
                "the kit's {} is in the skill",
                spec.name
            );
        }
        for icon in mm_ui::catalog::ICON_NAMES {
            assert!(t.contains(icon), "{icon}");
        }
        assert!(t.contains("write no text at all"));
        assert!(t.ends_with(&format!("hash {}{MARK_END}\n", version())));
    }

    #[test]
    fn install_writes_both_places_once_and_updates_only_unedited_copies() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = install(root).unwrap();
        assert!(matches!(first[0], Installed::Written(_)));
        assert!(matches!(first[1], Installed::Written(_)));
        for place in PLACES {
            assert_eq!(fs::read_to_string(file_in(root, place)).unwrap(), text());
        }
        assert!(
            install(root)
                .unwrap()
                .iter()
                .all(|i| matches!(i, Installed::AlreadyCurrent(_)))
        );

        // An older version of mindmirror's own skill is brought up to date.
        let old_body = "---\nname: mindmirror-ui\ndescription: old\n---\n\nOld.\n";
        let old = format!("{old_body}\n{MARK_LEAD}{}{MARK_END}\n", hash(old_body));
        let agents = file_in(root, PLACES[0]);
        fs::write(&agents, &old).unwrap();
        assert!(matches!(read_copy(&agents).unwrap(), Copy::Ours { .. }));
        // The user's own edit to the other copy is kept.
        let claude = file_in(root, PLACES[1]);
        let edited = text().replace("Picking components", "Picking parts");
        fs::write(&claude, &edited).unwrap();
        assert_eq!(read_copy(&claude).unwrap(), Copy::Edited);

        let again = install(root).unwrap();
        assert!(matches!(again[0], Installed::Updated(_)), "{again:?}");
        assert!(matches!(again[1], Installed::LeftAlone(_)), "{again:?}");
        assert_eq!(fs::read_to_string(&agents).unwrap(), text());
        assert_eq!(fs::read_to_string(&claude).unwrap(), edited);
        assert!(!agents.with_file_name(".SKILL.md.mindmirror-tmp").exists());
    }

    #[test]
    fn a_file_the_user_wrote_there_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = file_in(dir.path(), PLACES[1]);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        for own in ["My own skill.", "", "\n", "\u{0}\u{ff}"] {
            fs::write(&file, own).unwrap();
            assert_eq!(read_copy(&file).unwrap(), Copy::Edited, "{own:?}");
            install(dir.path()).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), own);
        }
        fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read_copy(&file).unwrap(), Copy::Edited, "not UTF-8");
    }

    #[test]
    fn install_needs_the_folder_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("not here");
        assert!(install(&gone).is_err());
        assert!(!gone.exists(), "nothing was made");
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_written_through_a_link() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        let precious = outside.path().join("zshrc");
        fs::write(&precious, "export KEEP=1\n").unwrap();

        // A planted temp file that links to a file outside: removed, never written through.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let skill = file_in(root, PLACES[1]);
        fs::create_dir_all(skill.parent().unwrap()).unwrap();
        symlink(&precious, skill.with_file_name(TMP)).unwrap();
        let done = install(root).unwrap();
        assert!(
            done.iter().all(|i| matches!(i, Installed::Written(_))),
            "{done:?}"
        );
        assert_eq!(fs::read_to_string(&precious).unwrap(), "export KEEP=1\n");
        assert!(!skill.is_symlink() && fs::read_to_string(&skill).unwrap() == text());

        // `.claude` linked to a global folder: that place fails, the other is installed.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let global = outside.path().join("dot-claude");
        fs::create_dir(&global).unwrap();
        symlink(&global, root.join(".claude")).unwrap();
        let done = install(root).unwrap();
        assert!(matches!(done[0], Installed::Written(_)), "{done:?}");
        assert!(matches!(done[1], Installed::Failed(..)), "{done:?}");
        assert_eq!(fs::read_dir(&global).unwrap().count(), 0, "nothing in it");

        // The skill's own folder linked elsewhere: refused too, and remove leaves it.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let elsewhere = outside.path().join("skill-folder");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("SKILL.md"), text()).unwrap();
        fs::create_dir_all(root.join(".agents/skills")).unwrap();
        symlink(&elsewhere, root.join(".agents/skills").join(NAME)).unwrap();
        let done = install(root).unwrap();
        assert!(matches!(done[0], Installed::Failed(..)), "{done:?}");
        assert!(matches!(done[1], Installed::Written(_)), "{done:?}");
        assert_eq!(remove(root).unwrap(), vec![file_in(root, PLACES[1])]);
        assert!(
            elsewhere.join("SKILL.md").exists(),
            "not removed through the link"
        );

        // A SKILL.md that is a link is left alone, and never removed.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let linked = file_in(root, PLACES[0]);
        fs::create_dir_all(linked.parent().unwrap()).unwrap();
        symlink(&precious, &linked).unwrap();
        let done = install(root).unwrap();
        assert!(matches!(done[0], Installed::LeftAlone(_)), "{done:?}");
        remove(root).unwrap();
        assert!(linked.is_symlink());
        assert_eq!(fs::read_to_string(&precious).unwrap(), "export KEEP=1\n");
    }

    #[test]
    fn a_place_that_cant_be_read_or_written_fails_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // SKILL.md is a folder: it can't be read.
        fs::create_dir_all(file_in(root, PLACES[0])).unwrap();
        // The skill's folder is a file: nothing can be written there.
        let blocked = root.join(PLACES[1]).join(NAME);
        fs::create_dir_all(blocked.parent().unwrap()).unwrap();
        fs::write(&blocked, "a file").unwrap();
        let done = install(root).unwrap();
        assert!(matches!(done[0], Installed::Failed(..)), "{done:?}");
        assert!(matches!(done[1], Installed::Failed(..)), "{done:?}");
        assert_eq!(fs::read_to_string(&blocked).unwrap(), "a file");
        assert!(remove(root).unwrap().is_empty());
    }

    #[test]
    fn remove_takes_out_only_unedited_copies_and_empty_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        install(root).unwrap();
        // Another skill of the user's beside ours keeps `.claude/skills`.
        let theirs = root.join(".claude/skills/theirs/SKILL.md");
        fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        fs::write(&theirs, "theirs").unwrap();

        let removed = remove(root).unwrap();
        assert_eq!(removed.len(), 2);
        assert!(!root.join(".agents").exists(), "empty folders went");
        assert!(!root.join(".claude/skills/mindmirror-ui").exists());
        assert!(theirs.exists(), "the user's own skill stayed");
        assert!(root.exists());

        // An edited copy stays.
        install(root).unwrap();
        let file = file_in(root, PLACES[0]);
        fs::write(&file, "mine now").unwrap();
        let removed = remove(root).unwrap();
        assert_eq!(removed, vec![file_in(root, PLACES[1])]);
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine now");
        // Nothing to remove is fine.
        let empty = tempfile::tempdir().unwrap();
        assert!(remove(empty.path()).unwrap().is_empty());
    }
}
