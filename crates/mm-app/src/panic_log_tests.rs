//! The crash log: what a line holds and leaves out, where the file goes and how big it gets.

use std::process::{Command, Stdio};

use super::*;

const CHILD: &str = "MINDMIRROR_TEST_CRASH_LOG";

/// Not a test of its own: [`a_panic_is_logged_without_its_message`] runs it in a second process,
/// since the panic hook belongs to the whole process.
#[test]
fn child_that_panics() {
    let Some(path) = std::env::var_os(CHILD) else {
        return;
    };
    install_at(path.into());
    let note = "my secret note";
    panic!("couldn't draw {note}");
}

#[test]
fn a_panic_is_logged_without_its_message() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("logs/crashes.log");
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "panic_log::tests::child_that_panics"])
        .arg("--nocapture")
        .env(CHILD, &path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success(), "the child panicked");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("my secret note"), "stderr still gets it all");

    let log = fs::read_to_string(&path).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
    let words: Vec<&str> = log.split_whitespace().collect();
    assert!(words[0].parse::<jiff::Timestamp>().is_ok(), "{log}");
    assert_eq!(words[1..3], ["mindmirror", env!("CARGO_PKG_VERSION")]);
    let place = words[3];
    assert!(
        place.starts_with("crates/mm-app/src/panic_log_tests.rs:"),
        "{log}"
    );
    assert!(!log.contains("secret") && !log.contains("draw"), "{log}");
}

#[test]
fn a_line_reads_like_this() {
    let at = "2026-12-31T13:50:02.987654Z".parse().unwrap();
    assert_eq!(
        line(&at, "crates/a/src/b.rs:12:5", "main thread"),
        format!(
            "2026-12-31T13:50:02Z mindmirror {} crates/a/src/b.rs:12:5 (main thread)\n",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[test]
fn a_place_names_no_folder_of_the_build_computer() {
    for (file, want) in [
        ("crates/mm-app/src/main.rs", "crates/mm-app/src/main.rs"),
        (
            "/Users/someone/.cargo/git/checkouts/rune-c9b8/a29d16a/crates/rune/src/lib.rs",
            "rune-c9b8/a29d16a/crates/rune/src/lib.rs",
        ),
        (
            "/Users/someone/.cargo/registry/src/index.crates.io-1949/url-2.5.0/src/lib.rs",
            "url-2.5.0/src/lib.rs",
        ),
        (
            "/rustc/abc123/library/core/src/cell.rs",
            "library/core/src/cell.rs",
        ),
        ("/Users/someone/code/other/src/lib.rs", "lib.rs"),
        (r"C:\Users\someone\code\src\lib.rs", "lib.rs"),
    ] {
        assert_eq!(source(file), want);
    }
}

#[test]
fn the_file_goes_where_each_system_keeps_logs() {
    let path = |home: Option<&str>, xdg: Option<&str>, macos| {
        path_from(home.map(Into::into), xdg.map(Into::into), macos)
    };
    let at = |p: &str| Some(PathBuf::from(p));
    assert_eq!(
        path(Some("/h"), Some("/x"), true),
        at("/h/Library/Logs/mindmirror/crashes.log")
    );
    assert_eq!(
        path(Some("/h"), Some("/x"), false),
        at("/x/mindmirror/crashes.log")
    );
    for xdg in [None, Some(""), Some("relative")] {
        assert_eq!(
            path(Some("/h"), xdg, false),
            at("/h/.local/state/mindmirror/crashes.log")
        );
    }
    assert_eq!(path(None, None, true), None);
    assert_eq!(path(Some(""), None, false), None);
}

#[test]
fn it_stays_small_and_keeps_the_newest_whole_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("crashes.log");
    for i in 0..2000 {
        append(&path, &format!("crash number {i}\n")).unwrap();
        assert!(fs::metadata(&path).unwrap().len() <= MAX);
    }
    let log = fs::read_to_string(&path).unwrap();
    let numbers: Vec<usize> = log
        .lines()
        .map(|l| l.strip_prefix("crash number ").unwrap().parse().unwrap())
        .collect();
    assert_eq!(numbers.last(), Some(&1999));
    assert!(numbers.windows(2).all(|w| w[1] == w[0] + 1), "no gaps");

    // A file that something else filled, with no line end in it.
    fs::write(&path, vec![0xff; 3 * MAX as usize]).unwrap();
    append(&path, "after\n").unwrap();
    assert!(fs::metadata(&path).unwrap().len() <= MAX);
    assert!(fs::read(&path).unwrap().ends_with(b"after\n"));
}

#[test]
fn a_log_that_cant_be_written_is_only_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    // A file where the folder should be, and a folder where the file should be.
    let file = tmp.path().join("file");
    fs::write(&file, "").unwrap();
    assert!(append(&file.join("crashes.log"), "x\n").is_err());
    assert!(append(tmp.path(), "x\n").is_err());
}
