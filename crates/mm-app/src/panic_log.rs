//! The crash log: a small file on this computer that says where in the code mindmirror stopped.
//!
//! A panic on the main thread closes the window with one line on stderr, which nobody sees when
//! the app was opened from the Dock, and macOS writes no crash report for it. This keeps the part
//! of that line that's safe to paste into a bug report: the time, the version, the place in the
//! code and which thread it was.
//!
//! The panic's own message is never written, since it can quote what's in a note. Nor is any
//! folder of the computer mindmirror was built on. Nothing is sent anywhere.
//!
//! The file is `~/Library/Logs/mindmirror/crashes.log` on macOS, else
//! `$XDG_STATE_HOME/mindmirror/crashes.log` or `~/.local/state/mindmirror/crashes.log`. It stays
//! under [`MAX`] bytes: past that, the oldest lines go.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::Once;

/// The most the file holds, in bytes.
const MAX: u64 = 16 * 1024;
/// What's kept of the newest lines when it would grow past [`MAX`].
const KEEP: u64 = MAX / 2;

/// Logs every panic from now on, and still prints it to stderr as before. The app calls this for
/// a real window; headless renders, tests and the helper processes don't.
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Some(path) = default_path() {
            install_at(path);
        }
    });
}

fn install_at(path: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Nowhere to say that this failed: the panic itself still goes to stderr.
        let _ = append(&path, &entry(info));
        before(info);
    }));
}

fn default_path() -> Option<PathBuf> {
    path_from(
        std::env::var_os("HOME"),
        std::env::var_os("XDG_STATE_HOME"),
        cfg!(target_os = "macos"),
    )
}

fn path_from(home: Option<OsString>, xdg: Option<OsString>, macos: bool) -> Option<PathBuf> {
    let absolute = |v: Option<OsString>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let dir = if macos {
        absolute(home)?.join("Library/Logs")
    } else {
        match absolute(xdg) {
            Some(x) => x,
            None => absolute(home)?.join(".local/state"),
        }
    };
    Some(dir.join("mindmirror").join("crashes.log"))
}

/// One line for the log. Only the panic's location is read, never its message.
fn entry(info: &PanicHookInfo<'_>) -> String {
    let place = info.location().map_or_else(
        || "unknown place".to_owned(),
        |l| format!("{}:{}:{}", source(l.file()), l.line(), l.column()),
    );
    // Off the main thread the window can stay open, so this says if the app closed.
    let thread = match std::thread::current().name() {
        Some("main") => "main thread",
        _ => "another thread",
    };
    line(&jiff::Timestamp::now(), &place, thread)
}

fn line(at: &jiff::Timestamp, place: &str, thread: &str) -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("{at:.0} mindmirror {version} {place} ({thread})\n")
}

/// A source file's path without the folders of the computer it was built on: from the package's
/// folder for a dependency, and only the file's name for anything else with a full path.
fn source(file: &str) -> String {
    let file = file.replace('\\', "/");
    // Cargo's `git/checkouts/NAME/REV/…` is kept from NAME. In `registry/src/INDEX/NAME/…` and
    // the standard library's `/rustc/HASH/…`, the folder after the marker goes too.
    if let Some((_, rest)) = file.split_once("/git/checkouts/") {
        return rest.to_owned();
    }
    for marker in ["/registry/src/", "/rustc/"] {
        if let Some((_, rest)) = file.split_once(marker)
            && let Some((_, rest)) = rest.split_once('/')
        {
            return rest.to_owned();
        }
    }
    // mindmirror's own files are already relative to the repository.
    let full = file.starts_with('/') || file.get(1..2) == Some(":");
    match file.rsplit_once('/') {
        Some((_, name)) if full => name.to_owned(),
        _ => file,
    }
}

fn append(path: &Path, line: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    match fs::metadata(path) {
        // Opening a pipe or a device could wait forever.
        Ok(m) if !m.is_file() => return Err(io::ErrorKind::InvalidInput.into()),
        Ok(m) if m.len() + line.len() as u64 > MAX => trim(path)?,
        _ => {}
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())
}

/// Keeps the newest whole lines, at most [`KEEP`] bytes of them.
fn trim(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(KEEP)))?;
    let mut tail = Vec::new();
    file.take(KEEP).read_to_end(&mut tail)?;
    // The first line is most likely cut in half.
    let whole = tail.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
    fs::write(path, tail.get(whole..).unwrap_or_default())
}

#[cfg(test)]
#[path = "panic_log_tests.rs"]
mod tests;
