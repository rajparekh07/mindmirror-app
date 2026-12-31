//! File access for agents, limited to one working folder.

use std::io;
use std::path::{Component, Path, PathBuf};

/// Files larger than this are refused, so one read can't flood memory or the
/// agent's context.
pub const MAX_READ_BYTES: u64 = 10 * 1024 * 1024;

/// The folder an agent may read and write through the client.
#[derive(Debug, Clone)]
pub struct FsScope {
    root: PathBuf,
}

fn outside(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} is outside the working folder", path.display()),
    )
}

impl FsScope {
    /// The folder must exist. It is resolved once, so later symlink tricks on
    /// the root itself have no effect.
    pub fn new(root: &Path) -> io::Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Joins relative paths to the root and refuses any `..` component, so the
    /// check below works on the path as written.
    fn lexical(&self, path: &Path) -> io::Result<PathBuf> {
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        if joined
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(outside(path));
        }
        Ok(joined)
    }

    /// Resolves a path for reading. Symlinks are followed, and the target must
    /// still be inside the root.
    pub fn resolve_read(&self, path: &Path) -> io::Result<PathBuf> {
        let joined = self.lexical(path)?;
        let real = joined.canonicalize()?;
        if !real.starts_with(&self.root) {
            return Err(outside(path));
        }
        Ok(real)
    }

    /// Resolves a path for writing. The file may not exist yet; its nearest
    /// existing ancestor must be inside the root, and an existing file (or
    /// symlink) must resolve inside the root too.
    pub fn resolve_write(&self, path: &Path) -> io::Result<PathBuf> {
        let joined = self.lexical(path)?;
        if joined.symlink_metadata().is_ok() {
            let real = joined.canonicalize()?;
            if !real.starts_with(&self.root) {
                return Err(outside(path));
            }
            return Ok(real);
        }
        let mut ancestor = joined.parent();
        while let Some(dir) = ancestor {
            if dir.symlink_metadata().is_ok() {
                let real = dir.canonicalize()?;
                if !real.starts_with(&self.root) {
                    return Err(outside(path));
                }
                let rest = joined.strip_prefix(dir).map_err(|_| outside(path))?;
                return Ok(real.join(rest));
            }
            ancestor = dir.parent();
        }
        Err(outside(path))
    }

    /// Reads a text file. `line` is 1-based; `limit` caps the number of lines.
    pub fn read_text(
        &self,
        path: &Path,
        line: Option<u32>,
        limit: Option<u32>,
    ) -> io::Result<String> {
        let real = self.resolve_read(path)?;
        let size = std::fs::metadata(&real)?.len();
        if size > MAX_READ_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} is {size} bytes, over the {MAX_READ_BYTES} byte limit",
                    path.display()
                ),
            ));
        }
        let text = std::fs::read_to_string(real)?;
        if line.is_none() && limit.is_none() {
            return Ok(text);
        }
        let skip = line.map_or(0, |l| l.saturating_sub(1) as usize);
        let take = limit.map_or(usize::MAX, |l| l as usize);
        Ok(text.split_inclusive('\n').skip(skip).take(take).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> (tempfile::TempDir, FsScope) {
        let dir = tempfile::tempdir().unwrap();
        let scope = FsScope::new(dir.path()).unwrap();
        (dir, scope)
    }

    #[test]
    fn reads_inside_and_slices_lines() {
        let (_d, s) = scope();
        std::fs::write(s.root().join("a.md"), "one\ntwo\nthree\n").unwrap();
        let p = s.root().join("a.md");
        assert_eq!(s.read_text(&p, None, None).unwrap(), "one\ntwo\nthree\n");
        assert_eq!(s.read_text(&p, Some(2), Some(1)).unwrap(), "two\n");
        assert_eq!(
            s.read_text(Path::new("a.md"), Some(3), None).unwrap(),
            "three\n"
        );
    }

    #[test]
    fn refuses_outside_paths() {
        let (_d, s) = scope();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("secret"), "x").unwrap();
        assert!(
            s.read_text(&other.path().join("secret"), None, None)
                .is_err()
        );
        let sneaky = s
            .root()
            .join("..")
            .join(other.path().file_name().unwrap())
            .join("secret");
        assert_eq!(
            s.read_text(&sneaky, None, None).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(s.resolve_write(&other.path().join("new")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_escapes() {
        let (_d, s) = scope();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(other.path().join("secret"), s.root().join("link")).unwrap();
        std::os::unix::fs::symlink(other.path(), s.root().join("dirlink")).unwrap();
        assert!(s.read_text(&s.root().join("link"), None, None).is_err());
        assert!(s.resolve_write(&s.root().join("link")).is_err());
        assert!(s.resolve_write(&s.root().join("dirlink/new.md")).is_err());
    }

    #[test]
    fn refuses_files_over_the_size_limit() {
        let (_d, s) = scope();
        let big = s.root().join("big.md");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_READ_BYTES + 1).unwrap();
        let err = s.read_text(&big, None, None).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        std::fs::File::create(&big).unwrap().set_len(10).unwrap();
        assert!(s.read_text(&big, None, None).is_ok());
    }

    #[test]
    fn resolves_a_new_file_in_new_folders() {
        let (_d, s) = scope();
        assert_eq!(
            s.resolve_write(&s.root().join("sub/dir/n.md")).unwrap(),
            s.root().join("sub/dir/n.md")
        );
        assert_eq!(
            s.resolve_write(Path::new("sub/dir/n.md")).unwrap(),
            s.root().join("sub/dir/n.md")
        );
    }
}
