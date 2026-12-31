//! The programs an update runs, each by its full path and in an environment of its own.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::Error;

/// The longest any check or copy may take. A program that hangs is ended.
const LIMIT: Duration = Duration::from_secs(300);
/// How often a running program is looked at.
pub(crate) const LOOK: Duration = Duration::from_millis(50);
/// How much of what a program says is kept.
const KEEP: u64 = 16 * 1024;

/// Where each program is.
#[derive(Clone, Debug)]
pub struct Tools {
    pub curl: PathBuf,
    pub codesign: PathBuf,
    pub spctl: PathBuf,
    pub hdiutil: PathBuf,
    pub ditto: PathBuf,
    pub plutil: PathBuf,
    pub sw_vers: PathBuf,
}

impl Tools {
    /// The ones that come with macOS, in folders macOS keeps read-only.
    pub(crate) fn of_this_mac() -> Tools {
        Tools {
            curl: "/usr/bin/curl".into(),
            codesign: "/usr/bin/codesign".into(),
            spctl: "/usr/sbin/spctl".into(),
            hdiutil: "/usr/bin/hdiutil".into(),
            ditto: "/usr/bin/ditto".into(),
            plutil: "/usr/bin/plutil".into(),
            sw_vers: "/usr/bin/sw_vers".into(),
        }
    }

    /// Runs `program` to its end. Setting `stop` ends it.
    pub(crate) fn run<A: AsRef<OsStr>>(
        &self,
        program: &Path,
        args: impl IntoIterator<Item = A>,
        stop: &AtomicBool,
    ) -> Result<Ran, Error> {
        let mut running = start(program, args)?;
        let since = Instant::now();
        let status = loop {
            if let Some(status) = running.finished()? {
                break status;
            }
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Stopped);
            }
            if since.elapsed() > LIMIT {
                return Err(Error::Program(format!(
                    "{} didn't finish",
                    program.display()
                )));
            }
            std::thread::sleep(LOOK);
        };
        Ok(running.ran(status))
    }
}

/// What a program did.
pub(crate) struct Ran {
    pub worked: bool,
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

impl Ran {
    /// The error for a program that failed at a copy or a mount: a full disk by name, else its own
    /// words.
    pub fn failed(&self, what: &str) -> Error {
        if self.err.contains("No space left on device") {
            Error::NoRoom
        } else {
            Error::Program(format!("{what}: {}", self.err.trim()))
        }
    }
}

/// A program that's running. Dropped before it's done, it's ended.
pub(crate) struct Running {
    child: Child,
    said: [Option<std::thread::JoinHandle<String>>; 2],
}

/// Starts `program`. Nothing of the app's own environment reaches it, so no variable can change
/// where it looks, what it trusts or which proxy it uses.
pub(crate) fn start<A: AsRef<OsStr>>(
    program: &Path,
    args: impl IntoIterator<Item = A>,
) -> Result<Running, Error> {
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("LC_ALL", "C")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Program(format!("can't run {}: {e}", program.display())))?;
    let said = [
        child.stdout.take().map(|out| read(out)),
        child.stderr.take().map(|err| read(err)),
    ];
    Ok(Running { child, said })
}

/// Reads all a program says, so it never waits for room to say it, and keeps the start.
fn read(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let _ = from.by_ref().take(KEEP).read_to_end(&mut kept);
        let _ = std::io::copy(&mut from, &mut std::io::sink());
        String::from_utf8_lossy(&kept).into_owned()
    })
}

impl Running {
    pub fn finished(&mut self) -> Result<Option<ExitStatus>, Error> {
        self.child
            .try_wait()
            .map_err(|e| Error::Program(e.to_string()))
    }

    /// What it said, once it has [finished](Running::finished).
    pub fn ran(mut self, status: ExitStatus) -> Ran {
        let [out, err] = std::mem::take(&mut self.said)
            .map(|said| said.and_then(|s| s.join().ok()).unwrap_or_default());
        Ran {
            worked: status.success(),
            code: status.code(),
            out,
            err,
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
