//! Where the settings file lives, and reading and writing it safely.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Agent, CONFIG_ENV, SETTINGS_ENV, Settings, VERSION};

/// The settings file's path: `$MINDMIRROR_SETTINGS` if set, else `settings.json` in
/// `$MINDMIRROR_CONFIG` (the folder the permission cards keep `permissions.json` in), else
/// `~/Library/Application Support/mindmirror/settings.json` on macOS, else
/// `$XDG_CONFIG_HOME/mindmirror/settings.json` or `~/.config/mindmirror/settings.json`.
/// `None` without a home folder.
pub fn default_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(CONFIG_ENV).filter(|d| !d.is_empty())
        && std::env::var_os(SETTINGS_ENV).is_none_or(|s| s.is_empty())
    {
        return Some(PathBuf::from(dir).join("settings.json"));
    }
    path_from(
        std::env::var_os(SETTINGS_ENV),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
        std::env::var_os("XDG_CONFIG_HOME"),
        cfg!(target_os = "macos"),
    )
}

/// [`default_path`] from the given variables, for tests.
pub fn path_from(
    named: Option<OsString>,
    home: Option<OsString>,
    xdg: Option<OsString>,
    macos: bool,
) -> Option<PathBuf> {
    if let Some(p) = named.filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let home = home.filter(|h| !h.is_empty()).map(PathBuf::from);
    let dir = if macos {
        home?.join("Library/Application Support")
    } else {
        // XDG says a relative XDG_CONFIG_HOME is invalid and should be ignored.
        match xdg.map(PathBuf::from).filter(|x| x.is_absolute()) {
            Some(x) => x,
            None => home?.join(".config"),
        }
    };
    Some(dir.join("mindmirror").join("settings.json"))
}

/// Something about the settings file the user should know, as a sentence for the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file couldn't be read or isn't valid settings. The defaults are in use, and the file
    /// is set aside (not overwritten) on the next save.
    Unreadable { path: PathBuf, error: String },
    /// The file is from a newer mindmirror. It is used as far as this version understands it, and
    /// never saved over.
    Newer { path: PathBuf, version: u32 },
    /// The file was moved aside before saving, because it couldn't be read or it changed outside
    /// mindmirror. Nothing in it is lost.
    SetAside { to: PathBuf, changed_outside: bool },
    /// Saving failed. The settings stay as they are on screen and saving is tried again.
    Save { path: PathBuf, error: String },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unreadable { path, error } => write!(
                f,
                "mindmirror couldn't read its settings in {} ({error}), so it's using the \
                 defaults. The file will be kept beside the new one when you change a setting.",
                path.display()
            ),
            Problem::Newer { path, version } => write!(
                f,
                "The settings in {} are from a newer mindmirror (version {version}). This \
                 version uses what it understands and won't save over them.",
                path.display()
            ),
            Problem::SetAside {
                to,
                changed_outside,
            } => {
                let why = if *changed_outside {
                    "The settings file changed outside mindmirror"
                } else {
                    "The old settings file couldn't be read"
                };
                write!(f, "{why}, so it was kept as {}.", to.display())
            }
            Problem::Save { path, error } => write!(
                f,
                "Couldn't save the settings to {}: {error}.",
                path.display()
            ),
        }
    }
}

/// The settings and the file they came from.
#[derive(Debug)]
pub struct SettingsFile {
    /// `None` keeps the settings in memory only (tests, headless runs).
    path: Option<PathBuf>,
    pub settings: Settings,
    /// What was last read or written, to tell when there is something to save.
    saved: Settings,
    /// The file's bytes when last read or written; `None` when there was no file.
    on_disk: Option<Vec<u8>>,
    /// The file couldn't be read: set it aside before writing.
    broken: bool,
    /// The file's version, when it is newer than this crate's: never write.
    newer: Option<u32>,
}

impl SettingsFile {
    /// Settings that are never written anywhere.
    pub fn in_memory(settings: Settings) -> SettingsFile {
        SettingsFile {
            path: None,
            saved: settings.clone(),
            settings,
            on_disk: None,
            broken: false,
            newer: None,
        }
    }

    /// Reads `path`. A missing file gives first-run settings with `preset`; a file that can't be
    /// read gives the same, with a [`Problem`] to show. Never writes.
    pub fn load(path: &Path, preset: Agent) -> (SettingsFile, Option<Problem>) {
        let fresh = Settings::first_run(preset.clone());
        let mut file = SettingsFile {
            path: Some(path.to_owned()),
            saved: fresh.clone(),
            settings: fresh,
            on_disk: None,
            broken: false,
            newer: None,
        };
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => return (file, None),
            Err(e) => {
                file.broken = true;
                let problem = Problem::Unreadable {
                    path: path.to_owned(),
                    error: e.to_string(),
                };
                return (file, Some(problem));
            }
        };
        file.on_disk = Some(bytes.clone());
        let text = String::from_utf8_lossy(&bytes);
        // The version first, so a newer file that this version can't parse is still never
        // overwritten.
        let version = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("version").and_then(|n| n.as_u64()));
        if let Some(v) = version.filter(|&v| v > u64::from(VERSION)) {
            let v = u32::try_from(v).unwrap_or(u32::MAX);
            file.newer = Some(v);
            if let Ok(s) = Settings::from_json(&text) {
                file.saved = s.clone();
                file.settings = s;
            }
            let problem = Problem::Newer {
                path: path.to_owned(),
                version: v,
            };
            return (file, Some(problem));
        }
        match Settings::from_json(&text) {
            Ok(s) => {
                file.saved = s.clone();
                file.settings = s;
                // An older pin of a preset's adapter moves to this version's; saved with the
                // next change.
                file.settings.refresh_preset(&preset);
                file.settings.refresh_presets();
                (file, None)
            }
            Err(e) => {
                file.broken = true;
                let problem = Problem::Unreadable {
                    path: path.to_owned(),
                    error: e.to_string(),
                };
                (file, Some(problem))
            }
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether there was no settings file to read, and none has been written since: mindmirror
    /// hasn't been used with this settings file before. Never for settings kept in memory.
    pub fn is_first_run(&self) -> bool {
        self.path.is_some() && self.on_disk.is_none() && !self.broken
    }

    /// Whether the settings differ from what was last read or written.
    pub fn changed(&self) -> bool {
        self.settings != self.saved
    }

    /// Whether saving is possible at all (not a newer version's file, not in memory only).
    pub fn writable(&self) -> bool {
        self.path.is_some() && self.newer.is_none()
    }

    /// Takes in what something else wrote to the file since it was last read or written, such as
    /// an agent that set itself up. Returns whether the settings are different now. Nothing
    /// happens while a change here waits to be saved (see [`SettingsFile::save`] for that), or
    /// when the file is gone, half written, not valid settings or from a newer mindmirror.
    pub fn pick_up(&mut self) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        if self.broken || self.newer.is_some() || self.changed() {
            return false;
        }
        let Ok(bytes) = fs::read(path) else {
            return false;
        };
        if self.on_disk.as_ref() == Some(&bytes) {
            return false;
        }
        let read = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| Settings::from_json(text).ok());
        let Some(next) = read.filter(|s| s.version <= VERSION) else {
            return false;
        };
        let different = next != self.settings;
        self.saved = next.clone();
        self.settings = next;
        self.on_disk = Some(bytes);
        different
    }

    /// Writes the settings when they changed, or when there is no file yet so the user can find
    /// and edit one. Returns a [`Problem`] worth showing even when the save worked (a file set
    /// aside), and `Err` when it didn't.
    pub fn save(&mut self) -> Result<Option<Problem>, Problem> {
        let Some(path) = self.path.clone() else {
            self.saved = self.settings.clone();
            return Ok(None);
        };
        let missing = self.on_disk.is_none() && !self.broken;
        if !self.changed() && !missing {
            return Ok(None);
        }
        if let Some(version) = self.newer {
            return Err(Problem::Newer { path, version });
        }
        let fail = |e: std::io::Error| Problem::Save {
            path: path.clone(),
            error: e.to_string(),
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(fail)?;
        }
        let mut note = None;
        let now = match fs::read(&path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) if self.broken => {
                // Unreadable before and still: try to move it aside below.
                let _ = e;
                None
            }
            Err(e) => return Err(fail(e)),
        };
        if now.is_some() && !self.broken && !self.changed() {
            // There was no file and now there is, with nothing here to add to it: it stays as
            // it is, for `pick_up` or the next launch.
            return Ok(None);
        }
        let outside = !self.broken && now.is_some() && now != self.on_disk;
        if self.broken || outside {
            let kind = if outside { "outside" } else { "unreadable" };
            let to = aside_path(&path, kind);
            match fs::rename(&path, &to) {
                Ok(()) => {
                    note = Some(Problem::SetAside {
                        to,
                        changed_outside: outside,
                    })
                }
                // Gone in the meantime: nothing to keep.
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(fail(e)),
            }
        }
        let text = self.settings.to_json();
        write_atomic(&path, text.as_bytes()).map_err(fail)?;
        self.on_disk = Some(text.into_bytes());
        self.saved = self.settings.clone();
        self.broken = false;
        Ok(note)
    }
}

/// `settings.json.<kind>-<ms>` beside `path`, not yet taken.
fn aside_path(path: &Path, kind: &str) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".into());
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut n = 0u32;
    loop {
        let suffix = if n == 0 {
            String::new()
        } else {
            format!("-{n}")
        };
        let p = dir.join(format!("{name}.{kind}-{ms}{suffix}"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Writes a hidden temp file beside `path`, syncs it, and renames it over `path`, so a reader
/// never sees half a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".into());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = File::create(&tmp)?;
        // Agents' variables may hold keys: only the user reads the file.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
