//! For tests: a pretend Mac and a pretend release, so updates run whole on any computer.
//!
//! [`FakeMac`] writes shell scripts that stand in for `codesign`, `spctl`, `hdiutil`, `ditto`,
//! `plutil` and `sw_vers`. They read the same arguments, and a pretend signature: a bundle holds
//! its team and a sum of its files, and a disk image is an archive with the same. So a test can
//! change a byte, sign with another team or skip the notarization, and see what happens. `curl` is
//! the real one, against [`Server`].

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{BUNDLE_ID, TEAM, Tools, Updater, Version};

/// `codesign --verify [--strict] [--deep] -R=<requirement> <path>`.
const CODESIGN: &str = r#"#!/bin/sh
for a in "$@"; do case "$a" in -R=*) want="${a#-R=}" ;; esac; path="$a"; done
no() { echo "$path: $1" >&2; exit 3; }
if [ -d "$path" ]; then
  sig="$path/Contents/_CodeSignature"
  team="$(cat "$sig/team" 2>/dev/null)" || no "code object is not signed at all"
  [ "$(sh "$(dirname "$0")/sum" "$path")" = "$(cat "$sig/sum")" ] || no "a sealed resource is missing or invalid"
  [ -f "$sig/notarized" ] && notarized=yes
else
  team="$(tar -xOf "$path" ./team 2>/dev/null)" || no "code object is not signed at all"
  [ "$(tar -xOf "$path" ./image.tar | cksum)" = "$(tar -xOf "$path" ./sum)" ] || no "invalid signature"
fi
case "$want" in *"anchor apple generic"*"certificate leaf[subject.OU] = \"$team\""*) ;;
  *) no "test-requirement: code failed to satisfy specified code requirement(s)" ;; esac
case "$want" in *"and notarized"*) [ "$notarized" = yes ] || no "not notarized" ;; esac
case "$want" in *"identifier \""*) id="${want#*identifier \"}"; id="${id%%\"*}"
  grep -qx "CFBundleIdentifier=$id" "$path/Contents/Info.plist" || no "another identifier" ;; esac
"#;
/// The sum of a bundle's files, all but its signature.
const SUM: &str = r#"cd "$1" && find . -type f ! -path './Contents/_CodeSignature/*' | LC_ALL=C sort |
while read -r f; do echo "$f"; cat "$f"; done | cksum"#;
/// `spctl --assess --type execute <app>`.
const SPCTL: &str = r#"#!/bin/sh
for path; do :; done
[ -f "$path/Contents/_CodeSignature/notarized" ] || { echo "$path: rejected" >&2; exit 3; }
"#;
/// `hdiutil attach … -mountpoint <folder> <image>` and `hdiutil detach … <folder>`. What it
/// mounted moves out of the folder again.
const HDIUTIL: &str = r#"#!/bin/sh
here="$(dirname "$0")"
if [ "$1" = detach ]; then
  for at; do :; done
  echo "$at" >> "$here/detached"
  [ -e "$at/mindmirror.app" ] || [ -L "$at/mindmirror.app" ] || exit 0
  mv "$at/mindmirror.app" "$(mktemp -d "$here/unmounted.XXXXXX")"
  exit 0
fi
while [ $# -gt 1 ]; do [ "$1" = -mountpoint ] && at="$2"; shift; done
echo "$1" >> "$here/attached"
tar -xOf "$1" ./image.tar | tar -xf - -C "$at"
"#;
/// `ditto <from> <to>`. With a file `disk-full` beside it, it writes a part and stops.
const DITTO: &str = r#"#!/bin/sh
if [ -f "$(dirname "$0")/disk-full" ]; then
  mkdir -p "$2/Contents"; echo "ditto: $2: No space left on device" >&2; exit 1
fi
cp -R "$1" "$2"
"#;
/// `plutil -extract <key> raw -o - <plist>`, on lines of `key=value`.
const PLUTIL: &str = r#"#!/bin/sh
for path; do :; done
line="$(grep "^$2=" "$path")" || { echo "no value at $2" >&2; exit 1; }
printf %s "${line#*=}"
"#;
const SW_VERS: &str = r#"#!/bin/sh
cat "$(dirname "$0")/macos"
"#;

/// A pretend app.
#[derive(Clone, Debug)]
pub struct FakeApp {
    pub version: &'static str,
    pub id: &'static str,
    pub min_macos: &'static str,
    /// What its program starts with: a Mach-O file's mark and processor.
    pub program: [u8; 8],
    /// Who signed it. `None`: nobody.
    pub team: Option<&'static str>,
    pub notarized: bool,
}

impl FakeApp {
    /// mindmirror `version`, as its team signs it.
    pub fn new(version: &'static str) -> FakeApp {
        FakeApp {
            version,
            id: BUNDLE_ID,
            min_macos: "13.0",
            program: [0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 1],
            team: Some(TEAM),
            notarized: true,
        }
    }

    /// Writes it as `<folder>/mindmirror.app`, signed with the programs in `tools`.
    pub fn write(&self, folder: &Path, tools: &Path) -> PathBuf {
        let app = folder.join(crate::APP);
        let sig = app.join("Contents/_CodeSignature");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(&sig).unwrap();
        let program = [&self.program[..], self.version.as_bytes()].concat();
        fs::write(app.join("Contents/MacOS/mm-app"), program).unwrap();
        let plist = format!(
            "CFBundleIdentifier={}\nCFBundleShortVersionString={}\nLSMinimumSystemVersion={}\n\
             CFBundleExecutable=mm-app\n",
            self.id, self.version, self.min_macos
        );
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        if let Some(team) = self.team {
            fs::write(sig.join("team"), team).unwrap();
            let sum = sh(&[tools.join("sum").as_os_str(), app.as_os_str()]);
            fs::write(sig.join("sum"), sum).unwrap();
        }
        if self.notarized {
            fs::write(sig.join("notarized"), "").unwrap();
        }
        app
    }
}

fn sh(args: &[&std::ffi::OsStr]) -> Vec<u8> {
    let out = Command::new("/bin/sh").args(args).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

/// The version of the pretend app at `app`, read as its program has it.
pub fn version_of(app: &Path) -> String {
    let program = fs::read(app.join("Contents/MacOS/mm-app")).unwrap();
    String::from_utf8_lossy(&program[8..]).into_owned()
}

/// The version every [`FakeMac`] has installed.
pub const RUNNING: Version = Version([0, 0, 2]);

/// A pretend Mac: its programs, an Applications folder with mindmirror 0.0.2 in it, and caches.
pub struct FakeMac {
    dir: PathBuf,
}

impl FakeMac {
    /// Sets one up in the empty folder `dir`.
    pub fn new(dir: &Path) -> FakeMac {
        // As the app knows its own place: without links.
        let dir = dir.canonicalize().unwrap();
        for folder in ["tools", "Applications", "Caches", "images"] {
            fs::create_dir(dir.join(folder)).unwrap();
        }
        let scripts = [
            ("codesign", CODESIGN),
            ("spctl", SPCTL),
            ("hdiutil", HDIUTIL),
            ("ditto", DITTO),
            ("plutil", PLUTIL),
            ("sw_vers", SW_VERS),
            ("sum", SUM),
        ];
        let mac = FakeMac { dir };
        for (name, script) in scripts {
            let file = mac.tool(name);
            fs::write(&file, script).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(mac.tool("macos"), "15.2\n").unwrap();
        FakeApp::new("0.0.2").write(&mac.dir.join("Applications"), &mac.dir.join("tools"));
        mac
    }

    /// A file beside the programs: one of them, or one they read (`disk-full`, `macos`) or write
    /// (`attached`, `detached`).
    pub fn tool(&self, name: &str) -> PathBuf {
        self.dir.join("tools").join(name)
    }

    pub fn tools(&self) -> Tools {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let curl = std::env::split_paths(&path)
            .map(|p| p.join("curl"))
            .find(|p| p.is_file())
            .expect("curl is installed");
        Tools {
            curl,
            codesign: self.tool("codesign"),
            spctl: self.tool("spctl"),
            hdiutil: self.tool("hdiutil"),
            ditto: self.tool("ditto"),
            plutil: self.tool("plutil"),
            sw_vers: self.tool("sw_vers"),
        }
    }

    /// The installed app.
    pub fn app(&self) -> PathBuf {
        self.dir.join("Applications").join(crate::APP)
    }

    pub fn caches(&self) -> PathBuf {
        self.dir.join("Caches")
    }

    /// The updater of the installed app, looking at `address`.
    pub fn updater(&self, address: &str) -> Updater {
        Updater::for_tests(address, self.tools(), &self.app(), &self.caches())
    }

    /// `app` in a disk image signed by `team`.
    pub fn image(&self, app: &FakeApp, team: Option<&str>) -> Vec<u8> {
        self.image_of(
            &|folder| drop(app.write(folder, &self.dir.join("tools"))),
            team,
        )
    }

    /// A disk image signed by `team`, of what `fill` puts in a folder.
    pub fn image_of(&self, fill: &dyn Fn(&Path), team: Option<&str>) -> Vec<u8> {
        let images = self.dir.join("images");
        let work = tempfile_in(&images);
        let (inside, outside) = (work.join("in"), work.join("out"));
        fs::create_dir(&inside).unwrap();
        fs::create_dir(&outside).unwrap();
        fill(&inside);
        let tar = |from: &Path, to: &Path| {
            let mut tar = Command::new("tar");
            tar.arg("-cf").arg(to).arg("-C").arg(from).arg(".");
            assert!(tar.status().unwrap().success());
        };
        let contents = outside.join("image.tar");
        tar(&inside, &contents);
        if let Some(team) = team {
            fs::write(outside.join("team"), team).unwrap();
            let script = ["-c", "cksum < \"$1\"", "sh"].map(std::ffi::OsStr::new);
            let sum = sh(&[&script[..], &[contents.as_os_str()]].concat());
            fs::write(outside.join("sum"), sum).unwrap();
        }
        let image = work.join("image.dmg");
        tar(&outside, &image);
        fs::read(image).unwrap()
    }

    /// A server with `app` as the newest release, its image signed as `app` is.
    pub fn release(&self, app: &FakeApp) -> Server {
        let server = Server::start();
        server.publish(app.version, app.min_macos, self.image(app, app.team));
        server
    }
}

/// A new empty folder in `dir`, which goes with it.
fn tempfile_in(dir: &Path) -> PathBuf {
    let n = fs::read_dir(dir).unwrap().count();
    let new = dir.join(n.to_string());
    fs::create_dir(&new).unwrap();
    new
}

/// The facts file of a release.
pub fn facts(version: &str, min_macos: &str, size: usize) -> String {
    format!("{{\"version\":\"{version}\",\"min_macos\":\"{min_macos}\",\"size\":{size}}}\n")
}

/// What the pretend server answers.
#[derive(Clone, Debug)]
pub enum Reply {
    Bytes(Vec<u8>),
    /// These bytes, after promising more.
    Cut(Vec<u8>),
    /// These bytes, then nothing, with the connection left open.
    Stall(Vec<u8>),
    /// On to another address.
    To(String),
}

type Pages = Arc<Mutex<Vec<(String, Reply)>>>;

/// A web server on this computer that answers as GitHub's releases do.
pub struct Server {
    pub address: String,
    pages: Pages,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server {
            address: format!("http://{}", listener.local_addr().unwrap()),
            pages: Pages::default(),
            asked: Arc::default(),
        };
        let (pages, asked) = (server.pages.clone(), server.asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (pages, asked) = (pages.clone(), asked.clone());
                std::thread::spawn(move || answer(stream, &pages, &asked));
            }
        });
        server
    }

    /// Answers `path` with `reply` from now on.
    pub fn page(&self, path: &str, reply: Reply) {
        let mut pages = self.pages.lock().unwrap();
        pages.retain(|(p, _)| p != path);
        pages.push((path.to_owned(), reply));
    }

    /// Makes `image` the newest release's download. As at GitHub, the facts are behind another
    /// address.
    pub fn publish(&self, version: &str, min_macos: &str, image: Vec<u8>) {
        let facts = facts(version, min_macos, image.len());
        let at = format!("/download/mindmirror-{version}/mindmirror-update.json");
        self.page(NEWEST, Reply::To(format!("{}{at}", self.address)));
        self.page(&at, Reply::Bytes(facts.into_bytes()));
        self.page(&image_path(version), Reply::Bytes(image));
    }

    /// Every request so far, whole.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// Where the newest release's facts are on the server.
pub const NEWEST: &str = "/latest/download/mindmirror-update.json";

/// Where version `version`'s disk image is on the server.
pub fn image_path(version: &str) -> String {
    format!("/download/mindmirror-{version}/mindmirror.dmg")
}

fn answer(mut stream: TcpStream, pages: &Pages, asked: &Mutex<Vec<String>>) {
    let mut request = String::new();
    let Ok(from) = stream.try_clone() else { return };
    for line in BufReader::new(from).lines().map_while(Result::ok) {
        if line.is_empty() {
            break;
        }
        request.push_str(&line);
        request.push('\n');
    }
    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
    asked.lock().unwrap().push(request);
    let pages = pages.lock().unwrap().clone();
    let reply = pages.into_iter().find(|(p, _)| *p == path).map(|(_, r)| r);
    // A client that hangs up first is part of some tests.
    let _ = match reply {
        None => stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"),
        Some(Reply::To(to)) => stream.write_all(
            format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n").as_bytes(),
        ),
        Some(Reply::Bytes(b)) => send(&mut stream, &b, b.len()),
        Some(Reply::Cut(b)) => send(&mut stream, &b, b.len() + 1000),
        Some(Reply::Stall(b)) => {
            let sent = send(&mut stream, &b, b.len() + 1000);
            std::thread::sleep(Duration::from_secs(60));
            sent
        }
    };
}

fn send(stream: &mut TcpStream, bytes: &[u8], promised: usize) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {promised}\r\n\r\n"
    )?;
    stream.write_all(bytes)?;
    stream.flush()
}
