//! `assets/Licences.txt` is written here, from what `Cargo.lock` puts in the Mac app and the
//! licence files that come with each part. After a dependency, a logo set or the toolchain changes:
//!
//! ```sh
//! MM_WRITE_LICENCES=1 cargo test -p mm-app licences
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::{FILE, app_menu, file};
use crate::State;
use crate::test_support::{app_window, settle};

/// What the download is built for.
const TARGET: &str = "aarch64-apple-darwin";

/// Crates published without a licence file, and where the text of theirs is: a file in this crate
/// or, after `crate:`, one in another crate the app is built from.
const TEXT_ELSEWHERE: &[(&str, &str)] = &[
    ("agent-client-protocol", APACHE),
    ("agent-client-protocol-derive", APACHE),
    ("agent-client-protocol-schema", APACHE),
    ("rquickjs-core", "crate:rquickjs/LICENSE"),
    ("rquickjs-sys", "crate:rquickjs/LICENSE"),
];

/// The Apache License 2.0, as the ACP registry has it.
const APACHE: &str = "assets/logos/LICENSE-acp-registry";

/// The logo sets: name, licence, home and the licence's file in `assets/logos`.
const LOGOS: [(&str, &str, &str, &str); 3] = [
    (
        "ACP registry",
        "Apache-2.0",
        "https://github.com/agentclientprotocol/registry",
        "LICENSE-acp-registry",
    ),
    (
        "LobeHub Icons",
        "MIT",
        "https://github.com/lobehub/lobe-icons",
        "LICENSE-lobe-icons",
    ),
    (
        "T3 Code",
        "MIT",
        "https://github.com/pingdotgg/t3code",
        "LICENSE-t3code",
    ),
];

const INTRO: &str = "\
Licences

mindmirror is free software under the MIT licence. It's built with the work of many other people.
This file lists that work and holds its licences: first what mindmirror is made of, then the text
of each licence with the parts it covers.

The logos of Claude Code, Codex, Gemini CLI and the other agents are trademarks of their owners.
No licence below covers them as marks. They're shown so the agents can be told apart, and
mindmirror isn't made or endorsed by any of these companies.
";

/// One crate the app is built from.
struct Crate {
    name: String,
    version: String,
    licence: String,
    home: String,
    folder: PathBuf,
    rune: bool,
    features: HashSet<String>,
}

impl Crate {
    fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

/// The licence texts, each kept once with everything it covers.
#[derive(Default)]
struct Texts {
    list: Vec<(String, Vec<String>)>,
    /// Where each text is in `list`, by its words: copies differ in how their lines are broken.
    at: HashMap<String, usize>,
}

impl Texts {
    fn add(&mut self, covers: &str, text: &str) {
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.len() > 100, "{covers} has an empty licence file");
        let at = *self.at.entry(words).or_insert_with(|| {
            let lines: Vec<&str> = text.trim_matches('\n').lines().map(str::trim_end).collect();
            self.list.push((lines.join("\n"), Vec::new()));
            self.list.len() - 1
        });
        let covered = &mut self.list[at].1;
        if !covered.iter().any(|c| c == covers) {
            covered.push(covers.to_owned());
        }
    }

    fn add_file(&mut self, covers: &str, path: &Path) {
        self.add(covers, &read(path));
    }
}

fn here(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn read(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Every crate the Mac app is built from, by name: what `mm-app` needs to run, with the macros
/// that wrote some of its code, and without what only tests and build scripts use.
fn crates() -> Vec<Crate> {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version=1", "--locked"])
        .args(["--filter-platform", TARGET])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "cargo metadata: {said}");
    let all: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata is JSON");

    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let packages: HashMap<String, Value> = list(&all["packages"])
        .into_iter()
        .map(|p| (text(&p["id"]), p))
        .collect();
    let nodes: HashMap<String, Value> = list(&all["resolve"]["nodes"])
        .into_iter()
        .map(|n| (text(&n["id"]), n))
        .collect();

    let app = packages.iter().find(|(_, p)| p["name"] == "mm-app");
    let mut next = vec![app.expect("mm-app is in the workspace").0.clone()];
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        for dep in list(&nodes[&id]["deps"]) {
            // No kind means a normal dependency; the others are "dev" and "build".
            if list(&dep["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                next.push(text(&dep["pkg"]));
            }
        }
        let p = &packages[&id];
        let source = text(&p["source"]);
        if source.is_empty() {
            continue; // one of mindmirror's own
        }
        let manifest = PathBuf::from(text(&p["manifest_path"]));
        found.push(Crate {
            name: text(&p["name"]),
            version: text(&p["version"]),
            licence: text(&p["license"]),
            home: text(&p["repository"]),
            folder: manifest.parent().expect("a crate's folder").to_owned(),
            rune: source.contains("github.com/anomalyco/rune"),
            features: list(&nodes[&id]["features"]).iter().map(text).collect(),
        });
    }
    found.sort_by_key(Crate::title);
    found
}

/// Whether a file's name says it holds a licence or a notice.
fn is_licence(name: &str) -> bool {
    let name = name.to_uppercase();
    [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "NOTICE",
        "UNLICENSE",
        "OFL",
    ]
    .iter()
    .any(|n| name.contains(n))
        && !name.ends_with(".RS")
}

/// The licence files in a crate's own folder. Where one of several may be picked, that's MIT.
fn licence_files(folder: &Path) -> Vec<PathBuf> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .filter_map(|f| f.ok()?.file_name().into_string().ok())
        .filter(|n| is_licence(n) && folder.join(n).is_file())
        .collect();
    names.sort();
    if names.iter().any(|n| n.contains("MIT")) {
        let also = ["MIT", "UNICODE", "THIRD", "NOTICE"];
        names.retain(|n| also.iter().any(|a| n.contains(a)));
    }
    names.iter().map(|n| folder.join(n)).collect()
}

/// The names of every licence in `assets/logos`, so one that's added can't be left out.
fn licence_files_beside_logos() -> Vec<String> {
    let files = licence_files(&here("assets/logos"));
    let name = |f: &PathBuf| {
        f.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    files.iter().map(name).collect()
}

/// Licence files anywhere in `folder`, for Rune's crates, which carry fonts and adapted code.
fn licence_files_inside(folder: &Path, into: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .filter_map(|f| Some(f.ok()?.path()))
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            licence_files_inside(&path, into);
        } else if is_licence(&name) {
            into.push(path);
        }
    }
}

/// The whole of `Licences.txt`.
fn written() -> String {
    let crates = crates();
    let by_name: BTreeMap<&str, &Crate> = crates.iter().map(|c| (c.name.as_str(), c)).collect();
    let (rune, others): (Vec<&Crate>, Vec<&Crate>) = crates.iter().partition(|c| c.rune);
    let mut texts = Texts::default();

    texts.add_file("mindmirror", &here("../../LICENSE"));

    let mut parts = String::from("Logos\n\n");
    for (set, licence, home, _) in LOGOS {
        let _ = writeln!(parts, "  {set}, {licence}, {home}");
    }
    for file in licence_files_beside_logos() {
        let set = LOGOS.iter().find(|(.., f)| *f == file);
        let set = set.unwrap_or_else(|| panic!("add {file} to LOGOS"));
        texts.add_file(set.0, &here("assets/logos").join(file));
    }

    parts.push_str("\nFonts\n\n  Inter, OFL-1.1, https://github.com/rsms/inter\n");
    parts.push_str("  IBM Plex Mono, OFL-1.1, https://github.com/IBM/plex\n");
    texts.add_file("Inter", &here("../mm-ui/assets/fonts/Inter-LICENSE.txt"));

    // Rune's crates have one version and one licence between them, at the root of its repo.
    let root = |c: &Crate| c.folder.ancestors().nth(2).expect("Rune's repo").to_owned();
    let rune_root = root(rune.first().expect("mindmirror is built on Rune"));
    let names: Vec<&str> = rune.iter().map(|c| c.name.as_str()).collect();
    let _ = writeln!(
        parts,
        "\nRune, MIT, https://github.com/anomalyco/rune\n\n  Its crates in mindmirror: {}.",
        names.join(", ")
    );
    texts.add_file("Rune", &rune_root.join("LICENSE"));
    texts.add_file(
        "Rune's own notices, which name some parts mindmirror doesn't use",
        &rune_root.join("THIRD_PARTY_NOTICES.md"),
    );
    for c in &rune {
        let mut files = Vec::new();
        licence_files_inside(&c.folder, &mut files);
        for file in files {
            let path = file.to_string_lossy();
            // Fonts for maths, which the app is built without.
            if path.contains("assets/math") && !c.features.contains("math") {
                continue;
            }
            let covers = match path.as_ref() {
                p if p.contains("IBMPlexMono") => "IBM Plex Mono".to_owned(),
                p if p.contains("Inter-") => "Inter".to_owned(),
                _ => format!("Parts of Rune's {}", c.name),
            };
            texts.add_file(&covers, &file);
        }
    }

    let std = read(&here("assets/licences/rust-std.txt"));
    let (version, std) = std.split_once('\n').expect("a version line first");
    let _ = writeln!(
        parts,
        "\n{version}'s standard library, MIT OR Apache-2.0, https://github.com/rust-lang/rust"
    );
    texts.add("Rust's standard library and the crates inside it", std);

    parts.push_str("\nRust crates\n\n");
    for c in &others {
        let title = c.title();
        assert!(!c.licence.is_empty(), "{title} names no licence");
        let _ = writeln!(parts, "  {title}, {}, {}", c.licence, c.home);
        let mut files = licence_files(&c.folder);
        if files.is_empty() {
            let (_, elsewhere) = TEXT_ELSEWHERE
                .iter()
                .find(|(name, _)| *name == c.name)
                .unwrap_or_else(|| panic!("{title} has no licence file: add it to TEXT_ELSEWHERE"));
            files.push(match elsewhere.strip_prefix("crate:") {
                Some(path) => {
                    let (name, path) = path.split_once('/').expect("crate:<name>/<file>");
                    by_name[name].folder.join(path)
                }
                None => here(elsewhere),
            });
        }
        for file in files {
            texts.add_file(&title, &file);
        }
        // The JavaScript engine it's built around, and the Unicode tables in that.
        if c.name == "rquickjs-sys" {
            texts.add_file(
                "QuickJS, in rquickjs-sys",
                &c.folder.join("quickjs/LICENSE"),
            );
            let tables = read(&c.folder.join("quickjs/libunicode-table.h"));
            let notice = tables
                .split_once("UNICODE LICENSE V3")
                .expect("its notice")
                .1;
            let notice = notice.split_once("*/").expect("the notice's end").0;
            texts.add(
                "QuickJS's Unicode tables",
                &format!("UNICODE LICENSE V3{notice}"),
            );
        }
    }

    // The mark tells TextEdit that the file is UTF-8, so © and names with accents read right.
    let mut out = format!("\u{feff}{INTRO}\n\nWhat mindmirror is made of\n\n{parts}\n");
    let line = "=".repeat(80);
    for (text, covers) in &texts.list {
        let _ = write!(out, "\n{line}\n{}\n{line}\n\n{text}\n", covers.join(", "));
    }
    out
}

/// The file matches what the app is built from now.
#[test]
fn the_licences_are_up_to_date() {
    let (path, now) = (here("assets").join(FILE), written());
    if std::env::var_os("MM_WRITE_LICENCES").is_some() {
        std::fs::write(&path, &now).expect("the file can be written");
    }
    let saved = std::fs::read_to_string(&path).unwrap_or_default();
    let changed = saved.lines().zip(now.lines()).find(|(a, b)| a != b);
    assert!(
        saved == now,
        "{FILE} is out of date (first change: {changed:?}). Write it again with \
         `MM_WRITE_LICENCES=1 cargo test -p mm-app licences` and commit it."
    );
}

/// The notices of Rust's own library are for the Rust the app is built with. They're copied from
/// the `rust-src` component: `library/`, its `vendor/` folder and `compiler-builtins`.
#[test]
fn the_standard_librarys_notices_are_for_this_rust() {
    let toolchain = read(&here("../../rust-toolchain.toml"));
    let std = read(&here("assets/licences/rust-std.txt"));
    let version = std.lines().next().and_then(|l| l.strip_prefix("Rust "));
    let version = version.expect("rust-std.txt starts with its version");
    assert!(
        toolchain.contains(&format!("channel = \"{version}\"")),
        "rust-std.txt is for Rust {version}: copy the notices again for the new toolchain"
    );
}

/// Nothing of the computer it was written on is in it.
#[test]
fn the_licences_name_no_folders() {
    let text = read(&here("assets").join(FILE));
    for folder in ["/Users/", "/home/", "/root/", ".cargo/"] {
        assert!(!text.contains(folder), "{FILE} has {folder} in it");
    }
}

/// The app menu has Licences under About, and picking it opens the file.
#[test]
fn the_app_menu_opens_the_licences() {
    let item = app_menu();
    assert_eq!(item.title(), "Licences");
    assert_eq!(*item.location(), rune::MenuLocation::App);

    let pick = item.action().expect("Licences does something");
    let mut rt = app_window(State::default(), (1000.0, 680.0), 1.0);
    rt.update(|s, tx| pick.call(s, tx));
    settle(&mut rt, 5);
    let opened = rt.take_path_requests();
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(format!("{opened:?}").contains(FILE), "{opened:?}");
}

/// In the app bundle, the file is the one in Resources.
#[test]
fn the_bundled_licences_come_first() {
    let dir = tempfile::tempdir().expect("a temp folder");
    let app = dir.path().join("mindmirror.app/Contents");
    let exe = app.join("MacOS/mm-app");
    assert_eq!(file(&exe), None);
    std::fs::create_dir_all(app.join("Resources")).expect("a folder");
    std::fs::write(app.join("Resources").join(FILE), "MIT").expect("a file");
    assert_eq!(file(&exe), Some(app.join("Resources").join(FILE)));
}
