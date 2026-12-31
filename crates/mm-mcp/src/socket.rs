//! Where the app's socket lives, and the checks that keep it to one user.
//!
//! The socket sits alone in a folder only its owner can open (mode 0700), and the socket itself
//! is mode 0600. Both sides check before trusting it: the folder is a real folder (not a link),
//! it belongs to the current user, nobody else has any access to it, and the socket belongs to
//! the folder's owner. Another user
//! can't create anything in such a folder, and can't reach into it.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Environment variable naming the socket. The app sets it for `mindmirror mcp`; it can also
/// move the app's own socket (tests, or a second copy of the app).
pub const SOCKET_ENV: &str = "MINDMIRROR_SOCKET";

/// The socket's file name inside its folder.
pub const SOCKET_FILE: &str = "app.sock";

/// Longest socket path macOS takes (`sun_path` is 104 bytes there, with the trailing nul).
pub const MAX_SOCKET_PATH: usize = 103;

/// A problem with the socket's folder or file.
#[derive(Debug)]
pub enum SocketError {
    /// The path is too long for a Unix socket, or isn't absolute.
    BadPath(PathBuf),
    /// The folder can be read or written by others, or isn't a plain folder.
    UnsafeFolder(PathBuf, String),
    /// Something other than mindmirror's socket is at the path.
    NotASocket(PathBuf),
    /// The socket belongs to another user.
    WrongOwner(PathBuf),
    /// Another copy of the app is already listening there.
    AlreadyRunning(PathBuf),
    /// Unix sockets aren't available on this platform.
    Unsupported,
    Io(PathBuf, io::Error),
}

impl fmt::Display for SocketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SocketError::BadPath(p) => write!(
                f,
                "{} can't hold a socket: it must be absolute and at most {MAX_SOCKET_PATH} bytes",
                p.display()
            ),
            SocketError::UnsafeFolder(p, why) => {
                write!(f, "the socket folder {} isn't private: {why}", p.display())
            }
            SocketError::NotASocket(p) => write!(f, "{} isn't a socket", p.display()),
            SocketError::WrongOwner(p) => {
                write!(f, "{} belongs to another user", p.display())
            }
            SocketError::AlreadyRunning(p) => {
                write!(
                    f,
                    "another mindmirror is already listening at {}",
                    p.display()
                )
            }
            SocketError::Unsupported => {
                write!(f, "local sockets aren't supported on this platform yet")
            }
            SocketError::Io(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

impl std::error::Error for SocketError {}

/// The socket path the app uses when `MINDMIRROR_SOCKET` isn't set:
/// `$XDG_RUNTIME_DIR/mindmirror/app.sock` when that is set (Linux), else
/// `<temp dir>/mindmirror-<user>/app.sock`. On macOS the temp dir is already per user.
pub fn default_socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os(SOCKET_ENV).map(PathBuf::from)
        && !p.as_os_str().is_empty()
    {
        return p;
    }
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        && run.is_absolute()
    {
        return run.join("mindmirror").join(SOCKET_FILE);
    }
    let user = std::env::var("USER")
        .ok()
        .filter(|u| {
            !u.is_empty()
                && u.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        })
        .unwrap_or_else(|| "user".into());
    std::env::temp_dir()
        .join(format!("mindmirror-{user}"))
        .join(SOCKET_FILE)
}

fn check_path(path: &Path) -> Result<&Path, SocketError> {
    let len = path.as_os_str().len();
    if !path.is_absolute() || len > MAX_SOCKET_PATH {
        return Err(SocketError::BadPath(path.to_path_buf()));
    }
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| SocketError::BadPath(path.to_path_buf()))
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{
        DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt,
    };
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// The effective user id of this process, read from a file it creates (std has no safe
    /// `geteuid`, and `unsafe_code` is forbidden). Cached after the first call.
    pub fn current_uid() -> Result<u32, SocketError> {
        static UID: OnceLock<u32> = OnceLock::new();
        // Two threads asking at once can read the same time from a coarse clock, so each file gets
        // a number of its own too.
        static PROBES: AtomicU64 = AtomicU64::new(0);
        if let Some(uid) = UID.get() {
            return Ok(*uid);
        }
        let tmp = std::env::temp_dir();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = PROBES.fetch_add(1, Ordering::Relaxed);
        let probe = tmp.join(format!(
            ".mindmirror-uid-{}-{stamp}-{n}",
            std::process::id()
        ));
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&probe)
            .map_err(|e| SocketError::Io(probe.clone(), e))?;
        let uid = file.metadata().map(|m| m.uid());
        drop(file);
        let _ = fs::remove_file(&probe);
        let uid = uid.map_err(|e| SocketError::Io(probe, e))?;
        Ok(*UID.get_or_init(|| uid))
    }

    /// Checks the socket's folder: a real folder that belongs to `uid` and only its owner can
    /// use.
    pub(crate) fn check_folder_for(dir: &Path, uid: u32) -> Result<fs::Metadata, SocketError> {
        let meta = fs::symlink_metadata(dir).map_err(|e| SocketError::Io(dir.to_path_buf(), e))?;
        if meta.file_type().is_symlink() {
            return Err(SocketError::UnsafeFolder(
                dir.to_path_buf(),
                "it is a symbolic link".into(),
            ));
        }
        if !meta.is_dir() {
            return Err(SocketError::UnsafeFolder(
                dir.to_path_buf(),
                "it isn't a folder".into(),
            ));
        }
        if meta.uid() != uid {
            return Err(SocketError::UnsafeFolder(
                dir.to_path_buf(),
                format!(
                    "it belongs to user {}, not to this user ({uid}); remove it or set {SOCKET_ENV}",
                    meta.uid()
                ),
            ));
        }
        let mode = meta.mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(SocketError::UnsafeFolder(
                dir.to_path_buf(),
                format!("its mode is {mode:o}; it must be 700"),
            ));
        }
        Ok(meta)
    }

    fn check_folder(dir: &Path) -> Result<fs::Metadata, SocketError> {
        check_folder_for(dir, current_uid()?)
    }

    /// Makes the folder (mode 0700) if it's missing, then checks it.
    pub fn prepare_folder(path: &Path) -> Result<(), SocketError> {
        let dir = check_path(path)?;
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(SocketError::Io(dir.to_path_buf(), e)),
        }
        check_folder(dir).map(|_| ())
    }

    /// Checks a socket the app made, before a client connects or after the app binds it.
    pub fn check_socket(path: &Path) -> Result<(), SocketError> {
        let dir = check_path(path)?;
        let dir_meta = check_folder(dir)?;
        let meta =
            fs::symlink_metadata(path).map_err(|e| SocketError::Io(path.to_path_buf(), e))?;
        if !meta.file_type().is_socket() {
            return Err(SocketError::NotASocket(path.to_path_buf()));
        }
        if meta.uid() != dir_meta.uid() {
            return Err(SocketError::WrongOwner(path.to_path_buf()));
        }
        Ok(())
    }

    /// True if something is at `path` and it's a socket.
    pub fn is_socket(path: &Path) -> Result<bool, SocketError> {
        match fs::symlink_metadata(path) {
            Ok(m) => Ok(m.file_type().is_socket()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(SocketError::Io(path.to_path_buf(), e)),
        }
    }

    pub fn exists(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok()
    }

    pub fn lock_down(path: &Path) -> Result<(), SocketError> {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|e| SocketError::Io(path.to_path_buf(), e))
    }
}

#[cfg(unix)]
pub(crate) use imp::*;

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn short_tmp() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("mm")
            .tempdir_in("/tmp")
            .unwrap()
    }

    #[test]
    fn the_folder_is_made_private() {
        let t = short_tmp();
        let sock = t.path().join("s").join(SOCKET_FILE);
        prepare_folder(&sock).unwrap();
        let mode = fs::metadata(t.path().join("s"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn a_folder_others_can_open_is_refused() {
        let t = short_tmp();
        let dir = t.path().join("s");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let err = prepare_folder(&dir.join(SOCKET_FILE)).unwrap_err();
        assert!(matches!(err, SocketError::UnsafeFolder(..)), "{err}");
        assert!(err.to_string().contains("755"), "{err}");
    }

    #[test]
    fn a_folder_owned_by_someone_else_is_refused() {
        let t = short_tmp();
        let dir = t.path().join("s");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let me = current_uid().unwrap();
        assert!(check_folder_for(&dir, me).is_ok());
        // Seen as another user would see it: the folder isn't theirs.
        let err = check_folder_for(&dir, me.wrapping_add(1)).unwrap_err();
        assert!(matches!(err, SocketError::UnsafeFolder(..)), "{err}");
        assert!(err.to_string().contains("belongs to user"), "{err}");
    }

    #[test]
    fn the_current_uid_owns_new_files() {
        use std::os::unix::fs::MetadataExt;
        let t = short_tmp();
        assert_eq!(
            current_uid().unwrap(),
            fs::metadata(t.path()).unwrap().uid()
        );
    }

    #[test]
    fn a_linked_folder_is_refused() {
        let t = short_tmp();
        let real = t.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = prepare_folder(&link.join(SOCKET_FILE)).unwrap_err();
        assert!(err.to_string().contains("symbolic link"), "{err}");
    }

    #[test]
    fn a_plain_file_is_not_a_socket() {
        let t = short_tmp();
        let sock = t.path().join("s").join(SOCKET_FILE);
        prepare_folder(&sock).unwrap();
        fs::write(&sock, "x").unwrap();
        assert!(matches!(
            check_socket(&sock).unwrap_err(),
            SocketError::NotASocket(_)
        ));
    }

    #[test]
    fn relative_and_long_paths_are_refused() {
        assert!(matches!(
            check_socket(Path::new("rel/app.sock")).unwrap_err(),
            SocketError::BadPath(_)
        ));
        let long = PathBuf::from(format!("/tmp/{}/app.sock", "x".repeat(120)));
        assert!(matches!(
            prepare_folder(&long).unwrap_err(),
            SocketError::BadPath(_)
        ));
    }
}
