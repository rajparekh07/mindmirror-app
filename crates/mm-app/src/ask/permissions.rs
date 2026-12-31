//! What the user has said an agent may always do without asking.
//!
//! A permission card's **Always allow** button records one rule for one agent. Always is only
//! offered where a standing yes is narrow enough to make sense:
//!
//! - reading and searching files, thinking, and switching modes (`read`, `search`, `think`,
//!   `switch_mode`), for any request of that kind;
//! - editing files (`edit`) when every file the request names is inside the notes folder. The
//!   rule covers edits inside that folder only; an edit anywhere else still shows a card. It is
//!   never offered or used for mindmirror's own files: its settings folder (`settings.json`,
//!   this file) and `.mindmirror/` in the notes folder, nor for version control's folders there
//!   (`.git/` and the like, at any depth: a hook written there runs as code outside the
//!   sandbox; see [`VERSION_CONTROL`]), nor for a notes folder that is `/`, a
//!   volume root, the home folder or a parent of it, or that holds the settings (see [`Guard`]).
//!
//! The answer block's ✓ menu records two more: **Always keep {agent}'s answers**
//! ([`Grant::KeepAnswers`]: a finished answer goes into the note as if Keep were pressed, one
//! undoable edit), and **Let {agent} edit notes without asking**, which is the same
//! [`Grant::EditIn`] rule for the notes folder that a card's Always allow records, with the same
//! guard: it is only offered for a folder [`Guard::edit_folder_ok`] accepts, and an edit to
//! mindmirror's own files still shows a card.
//!
//! Running commands, deleting, moving, fetching web pages, edits outside the notes folder and
//! tools mindmirror can't name ask every time. One yes to a command would otherwise let the agent
//! run anything later, including commands a fetched page or a note talked it into. Narrower rules
//! (such as per command) can come with the agent settings screen.
//!
//! The rules live in one small JSON file in mindmirror's own settings folder, where the agent
//! settings screen keeps the agents' settings (`settings.json`) too:
//!
//! - macOS: `~/Library/Application Support/mindmirror/permissions.json`
//! - elsewhere: `$XDG_CONFIG_HOME/mindmirror/permissions.json`, or `~/.config/mindmirror/…`
//! - `$MINDMIRROR_CONFIG` replaces the folder (tests, a second profile).
//!
//! The file is never inside the notes folder: that folder is the agent's working folder, and an
//! agent allowed to edit files there must not be able to write itself new permissions. (A
//! command the user allows once can still write anywhere; the location guards against the
//! agent's file tools, which is what a rule can let through without a card.)
//!
//! ```json
//! { "version": 1,
//!   "always_allow": { "claude-code": { "kinds": ["read", "search"],
//!                                      "edit_in": ["/Users/me/mindmirror"],
//!                                      "keep_answers": true } },
//!   "supervised": ["codex"] }
//! ```
//!
//! `supervised` is mindmirror's own record of the agents the user set to Supervised. What an
//! agent's access is lives in `settings.json`, which agents are invited to add themselves to (the
//! setup guide's prompt); the record is how mindmirror knows that a file saying Full access isn't
//! the user's choice (see [`crate::State::keep_supervised`]).
//!
//! Agents are keyed by the id mindmirror gives them (`claude-code` for the default agent; the
//! settings screen gives others theirs), never by the name an agent reports about itself, so an
//! agent can't pick up another's rules by calling itself the same thing. A file mindmirror can't
//! read is left untouched: no rules apply, and nothing is saved over it.
//!
//! Whether a file is inside the folder is checked when the request arrives, following symlinks
//! (a link in the notes folder that points elsewhere is outside). A link swapped in after that
//! check isn't caught.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

/// The default agent's id.
pub const CLAUDE_CODE: &str = "claude-code";

/// The file's name inside the settings folder.
pub const FILE: &str = "permissions.json";

/// Kinds that can be allowed always for any request of the kind.
pub const KINDS: &[&str] = &["read", "search", "think", "switch_mode"];

/// What one press of Always allow lets an agent do from now on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grant {
    /// Any request of this kind (one of [`KINDS`]).
    Kind(String),
    /// Edits to files inside this folder.
    EditIn(PathBuf),
    /// The agent's finished answers go into the note without a press of Keep (the answer
    /// block's ✓ menu). Each one is still an ordinary undoable edit.
    KeepAnswers,
}

/// What Always allow would record for a request, guarded only by the folders the environment
/// names, or `None` when the request can't be allowed always. The app asks
/// [`Permissions::offer`], which also guards the folder its rules file was read from.
#[cfg(test)]
pub fn offer(kind: Option<&str>, paths: &[PathBuf], notes: Option<&Path>) -> Option<Grant> {
    offer_with(kind, paths, notes, &Guard::from_env())
}

/// [`offer`] with the folders a rule must never reach given.
pub fn offer_with(
    kind: Option<&str>,
    paths: &[PathBuf],
    notes: Option<&Path>,
    guard: &Guard,
) -> Option<Grant> {
    match kind? {
        k if KINDS.contains(&k) => Some(Grant::Kind(k.to_owned())),
        "edit" => {
            let notes = notes?;
            (guard.edit_folder_ok(notes)
                && !paths.is_empty()
                && paths
                    .iter()
                    .all(|p| editable(p, notes) && !guard.private(p, notes)))
            .then(|| Grant::EditIn(notes.to_path_buf()))
        }
        _ => None,
    }
}

/// The name of mindmirror's own folder inside the notes folder (note ids, history, trash).
pub const APP_FOLDER: &str = ".mindmirror";

/// Folders in the notes folder that an Always rule for edits never covers: mindmirror's own,
/// and the agents' own configuration (`.claude`, which holds Claude Code's settings and skills,
/// and `.agents`, where Codex, Gemini CLI and Agy read skills). mindmirror installs its skill
/// in both ([`mm_mcp::skill`]); an agent changing either, its settings or its skills, asks first.
/// `.codex` is Codex's own (its `config.toml` sets how much it may do without asking).
pub const KEPT_FOLDERS: [&str; 4] = [APP_FOLDER, ".claude", ".agents", ".codex"];

/// Files anywhere that agents read as instructions at the start of every session (Codex,
/// Claude Code and others): an agent changing one changes what every later session is told,
/// so a write to one always asks.
pub const KEPT_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// `name` is one of [`KEPT_FOLDERS`]. macOS folders usually ignore case, so `.Claude` is too.
fn kept_folder(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    KEPT_FOLDERS.iter().any(|k| name.eq_ignore_ascii_case(k))
}

/// Folders that hold version control's own files and hooks. A write in one is code that runs
/// outside any sandbox (a hook runs on the next commit; `config` can name any program), so edits
/// there always ask, at any depth (a nested repository has its own), in any letter case. Any
/// name ending in `.git` counts too (a bare repository such as `notes.git`), and so does any
/// folder that looks like a git directory whatever its name ([`git_dir`]).
///
/// Not covered, so a card's Always or the ✓ menu's edit rule can still reach them: a hard link
/// to a file inside `.git`; `core.hooksPath` or `include.path` in a repository's config pointing
/// at an ordinary folder or file in the notes folder; hook managers' config files such as
/// `.pre-commit-config.yaml` or `lefthook.yml`, and `.github/workflows`, which run only once
/// someone installs or pushes them.
pub const VERSION_CONTROL: &[&str] = &[
    ".git",
    ".hg",
    ".jj",
    ".svn",
    ".bzr",
    "_darcs",
    ".pijul",
    ".husky",
    ".githooks",
];

/// `name` as a folder that ignores case and some invisible characters would see it: lower case,
/// with the zero-width and direction marks HFS+ drops taken out (so `.g\u{200c}it` is `.git`
/// there, as in git's CVE-2014-9390).
fn folded(name: &std::ffi::OsStr) -> String {
    name.to_string_lossy()
        .chars()
        .filter(|c| {
            !matches!(c,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}'
                    | '\u{206a}'..='\u{206f}' | '\u{feff}')
        })
        .collect::<String>()
        .to_lowercase()
}

/// `name` is one of [`VERSION_CONTROL`], or ends in `.git`, ignoring case and invisible marks.
fn version_control(name: &std::ffi::OsStr) -> bool {
    let name = folded(name);
    name.ends_with(".git") || VERSION_CONTROL.contains(&name.as_str())
}

/// `dir` is a git directory, whatever it is called: it holds `HEAD`, `objects/` and `refs/`.
pub fn git_dir(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// `root`, or a folder on the way from it down `rest`, is a git directory.
fn git_dir_on_the_way(root: &Path, rest: &Path) -> bool {
    let mut at = root.to_path_buf();
    if git_dir(&at) {
        return true;
    }
    for c in rest.components() {
        at.push(c);
        if !at.is_dir() {
            break;
        }
        if git_dir(&at) {
            return true;
        }
    }
    false
}

/// The part of `path` below `folder` (all of it when relative, or not under `folder` as
/// written), so the folders holding the notes folder never count.
fn below<'a>(path: &'a Path, folder: &Path) -> &'a Path {
    path.strip_prefix(folder).unwrap_or(path)
}

/// Any part of `path` is a version control folder (or, for `.git`, the file a worktree has in
/// its place, which says where the repository is).
fn in_version_control(path: &Path) -> bool {
    path.components().any(|c| version_control(c.as_os_str()))
}

/// An edit to `path` can come under an Always allow for `folder`: it is inside the folder, not
/// in one of [`KEPT_FOLDERS`] there, and not in a version control folder ([`VERSION_CONTROL`],
/// [`git_dir`]). Edits to the history, the note ids or the trash always ask, because what is in
/// them goes back to agents and into the History view; edits to an agent's settings or skills
/// always ask, because every later session loads them; edits to a repository's hooks or config
/// always ask, because they run as code.
pub fn editable(path: &Path, folder: &Path) -> bool {
    if !inside(path, folder) {
        return false;
    }
    let (Some(real), Ok(root)) = (resolve(path, folder), folder.canonicalize()) else {
        return false;
    };
    let Ok(rest) = real.strip_prefix(&root) else {
        return false;
    };
    !rest
        .components()
        .next()
        .is_some_and(|c| kept_folder(c.as_os_str()))
        && !in_version_control(rest)
        && !in_version_control(below(path, folder))
        && !git_dir_on_the_way(&root, rest)
}

/// What an Always rule for edits must never reach, whatever the rules say: mindmirror's
/// settings (`settings.json`, `permissions.json`) and the `.mindmirror` folder in the notes
/// folder. A rule that could reach the settings would let the agent change an agent's command,
/// add its own rules or move the notes folder without a card. So edits are never allowed always
/// for a folder that is `/`, a volume root, the home folder or one of its parents, or one holding
/// the settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard {
    pub home: Option<PathBuf>,
    /// Folders holding mindmirror's settings.
    pub protected: Vec<PathBuf>,
}

impl Guard {
    /// From `$HOME`, `$MINDMIRROR_CONFIG` (or the platform's settings folder) and the settings
    /// file's own folder (`$MINDMIRROR_SETTINGS` can put it elsewhere).
    pub fn from_env() -> Guard {
        let mut protected = Vec::new();
        if let Some(d) = settings_folder() {
            protected.push(d);
        }
        if let Some(d) = mm_settings::default_path().and_then(|f| f.parent().map(Path::to_path_buf))
            && !protected.contains(&d)
        {
            protected.push(d);
        }
        Guard {
            home: std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from),
            protected,
        }
    }

    /// Whether Always for edits may cover `folder`.
    pub fn edit_folder_ok(&self, folder: &Path) -> bool {
        if !folder.is_absolute() || folder.components().any(|c| c == Component::ParentDir) {
            return false;
        }
        let f = resolved(folder);
        // `/`, and a volume root on macOS.
        if f.parent().is_none_or(|p| p == Path::new("/Volumes")) {
            return false;
        }
        if let Some(h) = &self.home
            && resolved(h).starts_with(&f)
        {
            return false;
        }
        // A folder that is, or is inside, a repository's own folder: its hooks and config are
        // code (a notes folder that is `repo/.git`, a link to one, or a bare `notes.git`).
        if in_version_control(&f) || in_version_control(folder) || f.ancestors().any(git_dir) {
            return false;
        }
        !self.protected.iter().any(|p| resolved(p).starts_with(&f))
    }

    /// `text` (a command, or a tool's input) names one of the places [`Guard::private`] keeps:
    /// a [`KEPT_FOLDERS`] or [`KEPT_FILES`] name, a version control folder ([`VERSION_CONTROL`],
    /// and `.gitconfig`) or a settings folder, in any letter case. Full access asks before such
    /// a request, since a command names files the agent doesn't list as paths. Plain text
    /// matching: it catches `cat .mindmirror/permissions.json`, not a path the command builds
    /// itself (`cat .mind$X`), and a mention in passing (`grep .git README`) asks too.
    pub fn mentioned(&self, text: &str) -> bool {
        // As a shell reads it: `Application\ Support` and quoted paths name the same folder.
        let text = text.replace(['\\', '\'', '"'], "").to_lowercase();
        let home = self
            .home
            .as_ref()
            .map(|h| h.display().to_string().to_lowercase());
        // `name` as a whole path part: `.git` in `x/.git/hooks` or `.git` alone, not in
        // `.gitignore` or `.github`.
        let part = |name: &str| {
            let name = name.to_lowercase();
            text.match_indices(&name).any(|(i, _)| {
                let after = text[i + name.len()..].chars().next();
                after.is_none_or(|c| !(c.is_alphanumeric() || "_-.".contains(c)))
            })
        };
        KEPT_FOLDERS
            .iter()
            .chain(KEPT_FILES.iter())
            .any(|k| part(k))
            || VERSION_CONTROL.iter().any(|k| part(k))
            || part(".gitconfig")
            || self.protected.iter().any(|d| {
                let d = d.display().to_string().to_lowercase();
                let short = home
                    .as_deref()
                    .filter(|h| !h.is_empty())
                    .and_then(|h| d.strip_prefix(h))
                    .map(|rest| format!("~{rest}"));
                text.contains(&d) || short.is_some_and(|s| text.contains(&s))
            })
    }

    /// `path` (taken from `folder` when relative) is a folder that holds a place
    /// [`Guard::private`] keeps: `folder` itself (it holds `.mindmirror`, and may hold version
    /// control and the agents' folders), the home folder (its `.claude`, `.codex` and
    /// settings), a settings folder, or any folder above one of those. Access to such a folder
    /// as a whole reaches them too.
    pub fn holds_private(&self, path: &Path, folder: &Path) -> bool {
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            folder.join(path)
        };
        let holds = |p: &Path, inner: &Path| {
            inner.starts_with(p) || resolved(inner).starts_with(resolved(p))
        };
        [Some(folder.to_path_buf()), self.home.clone()]
            .into_iter()
            .flatten()
            .chain(self.protected.iter().cloned())
            .any(|inner| holds(&full, &inner))
    }

    /// `path` (taken from `folder` when relative) is one mindmirror keeps for itself, or in an
    /// agent's own configuration folder ([`KEPT_FOLDERS`]), or an agents' instructions file
    /// ([`KEPT_FILES`]).
    pub fn private(&self, path: &Path, folder: &Path) -> bool {
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            folder.join(path)
        };
        let real = resolved(&full);
        let named = |p: &Path| {
            p.components().any(|c| kept_folder(c.as_os_str()))
                || p.file_name().is_some_and(|n| {
                    let n = n.to_string_lossy();
                    KEPT_FILES.iter().any(|k| n.eq_ignore_ascii_case(k))
                })
        };
        named(&full)
            || named(&real)
            || in_version_control(below(&full, folder))
            || in_version_control(below(&real, &resolved(folder)))
            || self
                .protected
                .iter()
                .any(|d| real.starts_with(resolved(d)) || full.starts_with(d))
    }
}

/// `path` with symlinks followed as far as it exists, then the rest added. `path` itself when
/// nothing of it can be resolved.
fn resolved(path: &Path) -> PathBuf {
    let mut existing = path.to_path_buf();
    let mut rest = Vec::new();
    loop {
        if let Ok(mut real) = existing.canonicalize() {
            for name in rest.iter().rev() {
                real.push(name);
            }
            return real;
        }
        let Some(name) = existing.file_name() else {
            return path.to_path_buf();
        };
        rest.push(name.to_owned());
        if !existing.pop() {
            return path.to_path_buf();
        }
    }
}

/// `path` is `folder` itself or inside it, after following symlinks. A relative path is taken
/// from `folder`. A path with `..`, or one that exists but can't be resolved (a dangling or
/// unreadable link), is outside.
pub fn inside(path: &Path, folder: &Path) -> bool {
    let Ok(root) = folder.canonicalize() else {
        return false;
    };
    resolve(path, folder).is_some_and(|real| real.starts_with(&root))
}

/// `path` with symlinks followed, taking a relative path from `folder`. `None` for a path with
/// `..`, or one that exists but can't be resolved (a dangling or unreadable link).
fn resolve(path: &Path, folder: &Path) -> Option<std::path::PathBuf> {
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    };
    if full.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    // The file may not exist yet: resolve its nearest existing folder, then add the rest.
    let mut existing = full;
    let mut rest = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut real) => {
                for name in rest.iter().rev() {
                    real.push(name);
                }
                return Some(real);
            }
            Err(_) => {
                if existing.symlink_metadata().is_ok() {
                    return None;
                }
                rest.push(existing.file_name()?.to_owned());
                if !existing.pop() {
                    return None;
                }
            }
        }
    }
}

/// One agent's rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Rules {
    kinds: BTreeSet<String>,
    edit_in: BTreeSet<PathBuf>,
    keep_answers: bool,
}

impl Rules {
    fn is_empty(&self) -> bool {
        self.kinds.is_empty() && self.edit_in.is_empty() && !self.keep_answers
    }
}

/// The settings folder: `$MINDMIRROR_CONFIG`, or the platform's place for app settings.
pub fn settings_folder() -> Option<PathBuf> {
    settings_folder_from(
        std::env::var_os("MINDMIRROR_CONFIG"),
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        cfg!(target_os = "macos"),
    )
}

fn settings_folder_from(
    over: Option<std::ffi::OsString>,
    xdg: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    mac: bool,
) -> Option<PathBuf> {
    let set = |v: Option<std::ffi::OsString>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = set(over) {
        return Some(dir);
    }
    let home = set(home);
    if mac {
        return home.map(|h| h.join("Library/Application Support/mindmirror"));
    }
    set(xdg)
        .filter(|x| x.is_absolute())
        .or_else(|| home.map(|h| h.join(".config")))
        .map(|c| c.join("mindmirror"))
}

/// The user's "always allow" rules, and where they are saved.
#[derive(Debug, Default)]
pub struct Permissions {
    /// Where the rules are saved. `None` keeps them in memory only.
    path: Option<PathBuf>,
    always: BTreeMap<String, Rules>,
    /// The agents the user set to Supervised.
    supervised: BTreeSet<String>,
    /// What no rule reaches.
    pub guard: Guard,
    /// Why the file couldn't be read or written, for the answer block to say once.
    pub problem: Option<String>,
}

impl Permissions {
    /// No rules, kept in memory: headless scenes and tests.
    pub fn in_memory() -> Permissions {
        Permissions {
            guard: Guard::from_env(),
            ..Permissions::default()
        }
    }

    /// The user's rules from the settings folder. A missing file is no rules.
    pub fn from_settings() -> Permissions {
        match settings_folder() {
            Some(dir) => Permissions::load(dir.join(FILE)),
            None => Permissions {
                problem: Some("there is no settings folder (HOME isn't set)".into()),
                guard: Guard::from_env(),
                ..Permissions::default()
            },
        }
    }

    /// The rules in `path`. When the file is there but can't be read, no rules apply and the
    /// file is never saved over, so a hand edit with a typo isn't lost.
    pub fn load(path: PathBuf) -> Permissions {
        let mut guard = Guard::from_env();
        if let Some(dir) = path.parent().map(Path::to_path_buf)
            && !guard.protected.contains(&dir)
        {
            guard.protected.push(dir);
        }
        let mut p = Permissions::load_unguarded(path);
        // A rule for a folder too broad to allow (written by hand, or from before this check)
        // is dropped rather than trusted.
        for rules in p.always.values_mut() {
            rules.edit_in.retain(|f| guard.edit_folder_ok(f));
        }
        p.always.retain(|_, r| !r.is_empty());
        p.guard = guard;
        p
    }

    /// What Always allow would record for a request under these rules, or `None` when the card
    /// should have no Always button. Uses the folders this store protects, which include the
    /// folder its own file was read from, so the button is never offered for a rule that
    /// [`Permissions::allows`] would refuse.
    pub fn offer(
        &self,
        kind: Option<&str>,
        paths: &[PathBuf],
        notes: Option<&Path>,
    ) -> Option<Grant> {
        offer_with(kind, paths, notes, &self.guard)
    }

    fn load_unguarded(path: PathBuf) -> Permissions {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Permissions {
                    path: Some(path),
                    ..Permissions::default()
                };
            }
            Err(e) => {
                return Permissions {
                    problem: Some(format!("couldn't read {}: {e}", path.display())),
                    ..Permissions::default()
                };
            }
        };
        match parse(&text) {
            Ok((always, supervised)) => Permissions {
                path: Some(path),
                always,
                supervised,
                ..Permissions::default()
            },
            Err(e) => Permissions {
                problem: Some(format!("couldn't read {}: {e}", path.display())),
                ..Permissions::default()
            },
        }
    }

    /// `agent` may do this request without asking.
    pub fn allows(&self, agent: &str, kind: Option<&str>, paths: &[PathBuf]) -> bool {
        let Some(rules) = self.always.get(agent) else {
            return false;
        };
        match kind {
            Some(k) if KINDS.contains(&k) => rules.kinds.contains(k),
            Some("edit") => {
                !paths.is_empty()
                    && paths.iter().all(|p| {
                        rules.edit_in.iter().any(|f| {
                            self.guard.edit_folder_ok(f)
                                && editable(p, f)
                                && !self.guard.private(p, f)
                        })
                    })
            }
            _ => false,
        }
    }

    /// `agent`'s finished answers are kept without a press of Keep.
    pub fn keeps_answers(&self, agent: &str) -> bool {
        self.always.get(agent).is_some_and(|r| r.keep_answers)
    }

    /// `agent` may edit any file in `folder` that a rule can cover: what the ✓ menu's "edit
    /// notes" item shows as on. A rule for a folder holding `folder` counts too.
    pub fn edits_folder(&self, agent: &str, folder: &Path) -> bool {
        self.always.get(agent).is_some_and(|r| {
            r.edit_in
                .iter()
                .any(|f| self.guard.edit_folder_ok(f) && resolved(folder).starts_with(resolved(f)))
        })
    }

    /// What `agent` may always do, for the settings screen.
    pub fn always_for(&self, agent: &str) -> Vec<Grant> {
        let Some(r) = self.always.get(agent) else {
            return Vec::new();
        };
        r.kinds
            .iter()
            .map(|k| Grant::Kind(k.clone()))
            .chain(r.edit_in.iter().map(|f| Grant::EditIn(f.clone())))
            .chain(r.keep_answers.then_some(Grant::KeepAnswers))
            .collect()
    }

    /// Lets `agent` do what `grant` covers from now on, and saves. The rule holds for this run
    /// even when the save fails; the error says why it won't last.
    pub fn allow_always(&mut self, agent: &str, grant: &Grant) -> Result<(), String> {
        let rules = self.always.entry(agent.to_owned()).or_default();
        match grant {
            Grant::Kind(k) if KINDS.contains(&k.as_str()) => {
                rules.kinds.insert(k.clone());
            }
            Grant::EditIn(f) if f.is_absolute() && self.guard.edit_folder_ok(f) => {
                rules.edit_in.insert(f.clone());
            }
            Grant::KeepAnswers => rules.keep_answers = true,
            other => {
                if rules.is_empty() {
                    self.always.remove(agent);
                }
                return Err(format!("{other:?} can't be allowed always"));
            }
        }
        self.save()
    }

    /// Takes a rule back (the settings screen's Remove), and saves.
    pub fn forget(&mut self, agent: &str, grant: &Grant) -> Result<(), String> {
        if let Some(r) = self.always.get_mut(agent) {
            match grant {
                Grant::Kind(k) => r.kinds.remove(k),
                Grant::EditIn(f) => r.edit_in.remove(f),
                Grant::KeepAnswers => std::mem::take(&mut r.keep_answers),
            };
            if r.is_empty() {
                self.always.remove(agent);
            }
        }
        self.save()
    }

    /// Takes back every edit rule of `agent` that covers `folder` (its own, or a folder holding
    /// it), and saves: what turning the ✓ menu's edit item off does.
    pub fn forget_edits_covering(&mut self, agent: &str, folder: &Path) -> Result<(), String> {
        let target = resolved(folder);
        if let Some(r) = self.always.get_mut(agent) {
            r.edit_in.retain(|f| !target.starts_with(resolved(f)));
            if r.is_empty() {
                self.always.remove(agent);
            }
        }
        self.save()
    }

    /// The user set `agent` to Supervised, and hasn't given it full access since.
    pub fn is_supervised(&self, agent: &str) -> bool {
        self.supervised.contains(agent)
    }

    /// Records whether the user has `agent` on Supervised, and saves when that's new.
    pub fn set_supervised(&mut self, agent: &str, on: bool) -> Result<(), String> {
        let new = if on {
            self.supervised.insert(agent.to_owned())
        } else {
            self.supervised.remove(agent)
        };
        if new { self.save() } else { Ok(()) }
    }

    fn save(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return match &self.problem {
                Some(p) => Err(p.clone()),
                None => Ok(()),
            };
        };
        let result = write(path, &render(&self.always, &self.supervised));
        if let Err(e) = &result {
            self.problem = Some(e.clone());
        }
        result
    }
}

/// The agents' rules, and the agents on Supervised.
type Parsed = (BTreeMap<String, Rules>, BTreeSet<String>);

fn parse(text: &str) -> Result<Parsed, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let obj = v.as_object().ok_or("not a JSON object")?;
    match obj.get("version").and_then(|v| v.as_u64()) {
        Some(1) => {}
        Some(n) => return Err(format!("version {n} is newer than this mindmirror")),
        None => return Err("no version".into()),
    }
    let supervised = match obj.get("supervised") {
        None => BTreeSet::new(),
        Some(v) => v
            .as_array()
            .and_then(|l| l.iter().map(|x| x.as_str().map(str::to_owned)).collect())
            .ok_or("supervised is not a list of agents")?,
    };
    let mut out = BTreeMap::new();
    let Some(always) = obj.get("always_allow") else {
        return Ok((out, supervised));
    };
    let always = always.as_object().ok_or("always_allow is not an object")?;
    let strings = |agent: &str, v: Option<&serde_json::Value>, field: &str| {
        let Some(v) = v else {
            return Ok(Vec::new());
        };
        let list = v
            .as_array()
            .ok_or_else(|| format!("always_allow.{agent}.{field} is not a list"))?;
        list.iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("always_allow.{agent}.{field} holds a non-string"))
            })
            .collect::<Result<Vec<_>, String>>()
    };
    for (agent, rules) in always {
        let rules = rules
            .as_object()
            .ok_or_else(|| format!("always_allow.{agent} is not an object"))?;
        let mut r = Rules::default();
        // Kinds and folders that can't be allowed always are dropped rather than trusted.
        for k in strings(agent, rules.get("kinds"), "kinds")? {
            if KINDS.contains(&k.as_str()) {
                r.kinds.insert(k);
            }
        }
        for f in strings(agent, rules.get("edit_in"), "edit_in")? {
            let f = PathBuf::from(f);
            if f.is_absolute() && !f.components().any(|c| c == Component::ParentDir) {
                r.edit_in.insert(f);
            }
        }
        // Anything but `true` (a typo, a string) is off: the safe reading.
        r.keep_answers = rules.get("keep_answers") == Some(&serde_json::Value::Bool(true));
        if !r.is_empty() {
            out.insert(agent.clone(), r);
        }
    }
    Ok((out, supervised))
}

fn render(always: &BTreeMap<String, Rules>, supervised: &BTreeSet<String>) -> String {
    let list = |items: Vec<String>| {
        serde_json::Value::Array(items.into_iter().map(serde_json::Value::String).collect())
    };
    let always: serde_json::Map<String, serde_json::Value> = always
        .iter()
        .map(|(agent, r)| {
            let mut rules = serde_json::json!({
                "kinds": list(r.kinds.iter().cloned().collect()),
                "edit_in": list(r.edit_in.iter().map(|f| f.display().to_string()).collect()),
            });
            if r.keep_answers {
                rules["keep_answers"] = serde_json::Value::Bool(true);
            }
            (agent.clone(), rules)
        })
        .collect();
    let mut doc = serde_json::json!({ "version": 1, "always_allow": always });
    if !supervised.is_empty() {
        doc["supervised"] = list(supervised.iter().cloned().collect());
    }
    let mut s = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into());
    s.push('\n');
    s
}

/// Writes `text` to `path` through a temp file and a rename, so a crash never leaves half a file.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("couldn't save {}: {e}", path.display());
    let dir = path
        .parent()
        .ok_or_else(|| fail(std::io::ErrorKind::NotFound.into()))?;
    std::fs::create_dir_all(dir).map_err(fail)?;
    let tmp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(e)
    })
}

#[cfg(test)]
#[path = "permission_rules_tests.rs"]
mod tests;
