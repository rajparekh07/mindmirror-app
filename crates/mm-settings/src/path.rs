//! The `PATH` an agent starts with, and finding its program on it: an app opened from the
//! Finder gets only the system folders, so the folders tools are usually installed in are added.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The folders added to an agent's `PATH`, after the one mindmirror was started with. An app
/// opened from the Finder gets only the system folders, so `npx`, `node` and agent CLIs
/// installed with Homebrew or npm wouldn't be found without these.
pub fn extra_path_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(h) = home.filter(|h| !h.as_os_str().is_empty()) {
        dirs.push(h.join(".local/bin"));
        dirs.push(h.join(".npm-global/bin"));
        dirs.push(h.join(".volta/bin"));
        dirs.push(h.join(".bun/bin"));
        dirs.extend(nvm_dirs(h));
    }
    dirs.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    dirs
}

/// nvm's Node versions (`~/.nvm/versions/node/v*/bin`), newest first, so `npx` from an nvm
/// install is found without nvm's shell setup.
pub fn nvm_dirs(home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) else {
        return Vec::new();
    };
    let mut versions: Vec<(Vec<u64>, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let nums = name
                .strip_prefix('v')?
                .split('.')
                .map(|n| n.parse::<u64>().ok())
                .collect::<Option<Vec<u64>>>()?;
            Some((nums, e.path().join("bin")))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, p)| p).collect()
}

/// Where `program` would run from with `path` as the `PATH`: the program itself when it names
/// a file (has a `/`), else the first folder on `path` holding an executable of that name.
/// `None` when there is none, so the app can say so before trying to start it.
pub fn find_program(program: &str, path: &OsStr) -> Option<PathBuf> {
    let program = program.trim();
    if program.is_empty() {
        return None;
    }
    if program.contains('/') || program.contains(std::path::MAIN_SEPARATOR) {
        // A relative path would depend on where mindmirror happened to start.
        let p = PathBuf::from(program);
        return (p.is_absolute() && is_executable(&p)).then_some(p);
    }
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(program))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Joins `PATH` lists: every folder of `first`, then those of `rest` not seen yet.
pub fn merge_paths(lists: &[&OsStr]) -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for list in lists {
        for d in std::env::split_paths(list) {
            if d.is_absolute() && !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// The `PATH` an agent starts with: `current` (mindmirror's own), then each of
/// [`extra_path_dirs`] it doesn't already have. Unix only; elsewhere `current` is returned as it
/// is.
pub fn agent_path(current: Option<&OsStr>, home: Option<&Path>) -> OsString {
    let current = current.map(OsString::from).unwrap_or_default();
    if !cfg!(unix) {
        return current;
    }
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&current)
        .filter(|p| p.is_absolute())
        .collect();
    for d in extra_path_dirs(home) {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    std::env::join_paths(dirs).unwrap_or(current)
}

/// `word` with a leading `~/` as the home folder, as a person who types a start command expects
/// (`node ~/agents/mine.js`). Anything else, `~name/` included, is left as it is.
pub fn from_home(word: &str, home: Option<&Path>) -> String {
    match (word.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) if h.is_absolute() => h.join(rest).to_string_lossy().into_owned(),
        _ => word.to_owned(),
    }
}

/// Pulls the `PATH` out of what a login shell printed for
/// `printf '<MARK>%s<MARK>' "$PATH"`, ignoring anything its startup files printed around it.
pub fn path_between_marks(output: &str, mark: &str) -> Option<String> {
    let start = output.find(mark)? + mark.len();
    let end = start + output[start..].find(mark)?;
    let path = output[start..end].trim();
    (!path.is_empty()).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn programs_are_found_on_the_path_only_when_they_can_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let exe = b.join("npx");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A file that isn't executable earlier on the PATH is skipped, as a shell would.
        std::fs::write(a.join("npx"), "").unwrap();
        let path = std::env::join_paths([&a, &b]).unwrap();
        assert_eq!(find_program("npx", &path), Some(exe.clone()));
        assert_eq!(find_program("gemini", &path), None);
        assert_eq!(find_program("", &path), None);
        assert_eq!(
            find_program(&exe.to_string_lossy(), OsStr::new("")),
            Some(exe)
        );
        assert_eq!(find_program(&a.join("npx").to_string_lossy(), &path), None);
        assert_eq!(
            find_program(&b.to_string_lossy(), &path),
            None,
            "a folder isn't a program"
        );
        assert_eq!(
            find_program("./npx", &path),
            None,
            "relative paths aren't used"
        );
        assert_eq!(find_program("npx", OsStr::new("relative/bin")), None);
    }

    #[test]
    fn nvm_versions_come_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        for v in ["v18.20.4", "v22.11.0", "v9.0.0", "system", "v22.2.0"] {
            std::fs::create_dir_all(dir.path().join(".nvm/versions/node").join(v)).unwrap();
        }
        let dirs = nvm_dirs(dir.path());
        let names: Vec<String> = dirs
            .iter()
            .map(|d| {
                d.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["v22.11.0", "v22.2.0", "v18.20.4", "v9.0.0"]);
        assert!(dirs[0].ends_with("bin"));
        assert!(nvm_dirs(&dir.path().join("nowhere")).is_empty());
        assert!(extra_path_dirs(Some(dir.path())).contains(&dirs[0]));
    }

    #[test]
    fn the_login_shell_path_is_read_between_marks() {
        let out = "Welcome!\n__MM__/opt/homebrew/bin:/usr/bin__MM__\nbye";
        assert_eq!(
            path_between_marks(out, "__MM__").as_deref(),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(path_between_marks("no marks", "__MM__"), None);
        assert_eq!(path_between_marks("__MM____MM__", "__MM__"), None);
        assert_eq!(path_between_marks("__MM__/bin", "__MM__"), None);
    }

    #[cfg(unix)]
    #[test]
    fn merged_paths_keep_the_first_of_each_folder() {
        let m = merge_paths(&[OsStr::new("/a:/b:rel"), OsStr::new("/b:/c::/a:./x")]);
        assert_eq!(m, OsString::from("/a:/b:/c"));
    }

    #[cfg(unix)]
    #[test]
    fn the_agent_path_adds_common_tool_folders_once() {
        let home = Path::new("/Users/me");
        let p = agent_path(
            Some(OsStr::new("/usr/bin:/bin:/opt/homebrew/bin")),
            Some(home),
        );
        let dirs: Vec<PathBuf> = std::env::split_paths(&p).collect();
        assert_eq!(
            dirs[0],
            Path::new("/usr/bin"),
            "mindmirror's own PATH comes first"
        );
        assert_eq!(
            dirs.iter()
                .filter(|d| *d == Path::new("/opt/homebrew/bin"))
                .count(),
            1
        );
        assert!(dirs.contains(&home.join(".local/bin")));
        assert!(dirs.contains(&PathBuf::from("/usr/local/bin")));
        let empty = agent_path(None, None);
        assert!(std::env::split_paths(&empty).any(|d| d == Path::new("/usr/local/bin")));
    }
}
