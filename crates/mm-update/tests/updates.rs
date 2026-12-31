//! Whole updates on a pretend Mac, from a pretend release: the good one, and everything that must
//! not be installed. After each failure the app is as it was and nothing is left behind.

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mm_update::testing::{
    FakeApp, FakeMac, NEWEST, RUNNING, Reply, Server, facts, image_path, version_of,
};
use mm_update::{Blocked, Error, Look, Offer, TEAM, Updater, Version, check_release_for_tests};

static NEVER: AtomicBool = AtomicBool::new(false);
const NEW: Version = Version([0, 0, 3]);

fn mac() -> (tempfile::TempDir, FakeMac) {
    let dir = tempfile::tempdir().unwrap();
    let mac = FakeMac::new(dir.path());
    (dir, mac)
}

fn offer(up: &Updater) -> Offer {
    match up.look() {
        Ok(Look::New(offer)) => offer,
        other => panic!("no new version: {other:?}"),
    }
}

/// Looks, downloads and installs.
fn update(mac: &FakeMac, server: &Server) -> Result<(), Error> {
    let up = mac.updater(&server.address);
    let ready = up.get(&offer(&up), &NEVER, &|_| ())?;
    up.install(ready)
}

/// The app is version 0.0.2 still, whole, and the update left nothing.
fn unchanged(mac: &FakeMac) {
    assert_eq!(version_of(&mac.app()), "0.0.2");
    let left = |dir: &Path| fs::read_dir(dir).unwrap().count();
    assert_eq!(left(&mac.caches()), 0, "something is left in Caches");
    assert_eq!(left(mac.app().parent().unwrap()), 1, "or in Applications");
}

/// How often the pretend `hdiutil` mounted or let go of an image.
fn times(mac: &FakeMac, what: &str) -> usize {
    let log = fs::read_to_string(mac.tool(what)).unwrap_or_default();
    log.lines().count()
}

/// Publishes `app` as `version` in an image `team` signed, expects the update to be refused as
/// not genuine, and says why it was.
fn refused(mac: &FakeMac, app: &FakeApp, team: Option<&str>, version: &str) -> String {
    let server = Server::start();
    server.publish(version, "13.0", mac.image(app, team));
    let failed = update(mac, &server);
    unchanged(mac);
    match failed {
        Err(Error::NotGenuine(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_good_update_takes_the_apps_place() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    let up = mac.updater(&server.address);
    assert_eq!(up.can_replace(), Ok(()));
    let offer = offer(&up);
    assert_eq!(offer.version, NEW);

    let seen = RefCell::new(Vec::new());
    let ready = up
        .get(&offer, &NEVER, &|n| seen.borrow_mut().push(n))
        .unwrap();
    assert_eq!(ready.version(), NEW);
    assert_eq!(seen.borrow().last(), Some(&offer.size));
    assert_eq!(version_of(&mac.app()), "0.0.2", "not before it's installed");
    assert_eq!(times(&mac, "attached"), 1);
    assert_eq!(times(&mac, "detached"), 1);

    up.install(ready).unwrap();
    assert_eq!(version_of(&mac.app()), "0.0.3");
    // The old app is aside until the next launch.
    assert_eq!(fs::read_dir(mac.caches()).unwrap().count(), 1);
    up.tidy();
    assert_eq!(fs::read_dir(mac.caches()).unwrap().count(), 0);
    assert_eq!(version_of(&mac.app()), "0.0.3");
}

#[test]
fn a_request_says_nothing_about_anyone() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    update(&mac, &server).unwrap();
    let asked = server.asked();
    assert_eq!(asked.len(), 3, "the facts, where they moved to, the image");
    for request in asked {
        let mut said: Vec<&str> = request.lines().skip(1).collect();
        said.sort_unstable();
        let host = format!("Host: {}", server.address.trim_start_matches("http://"));
        assert_eq!(said, ["Accept: */*", &host, "User-Agent: mindmirror"]);
    }
}

#[test]
fn the_newest_version_has_nothing_to_install() {
    let (_dir, mac) = mac();
    for version in ["0.0.2", "0.0.1"] {
        let server = mac.release(&FakeApp::new(version));
        assert_eq!(mac.updater(&server.address).look(), Ok(Look::Newest));
    }
}

#[test]
fn a_version_for_a_newer_macos_is_said_and_not_offered() {
    let (_dir, mac) = mac();
    let app = FakeApp {
        min_macos: "26.0",
        ..FakeApp::new("0.0.3")
    };
    let server = mac.release(&app);
    let look = mac.updater(&server.address).look();
    let macos = "26.0".into();
    assert_eq!(
        look,
        Ok(Look::NeedsMacos {
            version: NEW,
            macos
        })
    );
    // A release that hides it is found out before the swap.
    server.publish("0.0.3", "13.0", mac.image(&app, Some(TEAM)));
    assert!(matches!(update(&mac, &server), Err(Error::WontRun(_))));
    unchanged(&mac);
}

#[test]
fn another_teams_download_is_never_opened() {
    let (_dir, mac) = mac();
    let app = FakeApp {
        team: Some("EVILTEAM99"),
        ..FakeApp::new("0.0.3")
    };
    refused(&mac, &app, Some("EVILTEAM99"), "0.0.3");
    refused(&mac, &app, None, "0.0.3");
    assert_eq!(times(&mac, "attached"), 0, "an unknown image was mounted");
}

#[test]
fn an_app_that_isnt_the_teams_is_refused_in_a_genuine_image_too() {
    let (_dir, mac) = mac();
    for team in [Some("EVILTEAM99"), None] {
        let app = FakeApp {
            team,
            ..FakeApp::new("0.0.3")
        };
        refused(&mac, &app, Some(TEAM), "0.0.3");
    }
}

#[test]
fn a_changed_download_is_refused() {
    let (_dir, mac) = mac();
    let server = Server::start();
    let mut image = mac.image(&FakeApp::new("0.0.3"), Some(TEAM));
    let at = image.windows(5).position(|w| w == b"0.0.3").unwrap();
    image[at] = b'9';
    server.publish("0.0.3", "13.0", image);
    assert!(matches!(update(&mac, &server), Err(Error::NotGenuine(_))));
    unchanged(&mac);
    assert_eq!(times(&mac, "attached"), 0);

    // The same for an app inside a genuine image.
    let fill = |folder: &Path| {
        let app = FakeApp::new("0.0.3").write(folder, &mac.tool(""));
        fs::write(app.join("Contents/MacOS/extra"), "added").unwrap();
    };
    server.publish("0.0.3", "13.0", mac.image_of(&fill, Some(TEAM)));
    let failed = update(&mac, &server);
    assert!(matches!(&failed, Err(Error::NotGenuine(why)) if why.contains("sealed resource")));
    unchanged(&mac);
}

#[test]
fn an_app_apple_didnt_notarize_is_refused() {
    let (_dir, mac) = mac();
    let app = FakeApp {
        notarized: false,
        ..FakeApp::new("0.0.3")
    };
    let why = refused(&mac, &app, Some(TEAM), "0.0.3");
    assert!(why.contains("not notarized"), "{why}");
}

#[test]
fn an_older_release_is_refused_under_any_name() {
    let (_dir, mac) = mac();
    let old = FakeApp::new("0.0.1");
    // Genuine, but old: what somebody who can only publish could try.
    let why = refused(&mac, &old, Some(TEAM), "0.0.9");
    assert_eq!(why, "it's 0.0.1, not 0.0.9");
    // Even asked for by its own name.
    let server = mac.release(&old);
    let asked = Offer {
        version: Version([0, 0, 1]),
        size: mac.image(&old, Some(TEAM)).len() as u64,
    };
    let failed = mac.updater(&server.address).get(&asked, &NEVER, &|_| ());
    assert!(matches!(&failed, Err(Error::NotGenuine(why)) if why.contains("isn't newer")));
    unchanged(&mac);
}

#[test]
fn the_teams_other_apps_are_refused() {
    let (_dir, mac) = mac();
    let app = FakeApp {
        id: "co.example.other",
        ..FakeApp::new("0.0.3")
    };
    refused(&mac, &app, Some(TEAM), "0.0.3");
}

#[test]
fn an_app_for_another_processor_is_refused() {
    let (_dir, mac) = mac();
    let app = FakeApp {
        program: [0xcf, 0xfa, 0xed, 0xfe, 0x07, 0, 0, 1],
        ..FakeApp::new("0.0.3")
    };
    let failed = update(&mac, &mac.release(&app));
    assert!(matches!(failed, Err(Error::WontRun(_))), "{failed:?}");
    unchanged(&mac);
}

#[test]
fn a_link_or_nothing_in_place_of_the_app_is_refused() {
    let (_dir, mac) = mac();
    let installed = mac.app();
    let link = |folder: &Path| symlink(&installed, folder.join("mindmirror.app")).unwrap();
    let nothing = |_: &Path| ();
    let fills: [&dyn Fn(&Path); 2] = [&link, &nothing];
    for fill in fills {
        let server = Server::start();
        server.publish("0.0.3", "13.0", mac.image_of(fill, Some(TEAM)));
        assert!(matches!(update(&mac, &server), Err(Error::NotGenuine(_))));
        unchanged(&mac);
    }
}

#[test]
fn a_download_cut_short_is_thrown_away() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    let image = mac.image(&FakeApp::new("0.0.3"), Some(TEAM));
    let half = image[..image.len() / 2].to_vec();
    let more = [image, vec![0; 100_000]].concat();
    // Broken off, whole but short, and longer than was said.
    for reply in [
        Reply::Cut(half.clone()),
        Reply::Bytes(half),
        Reply::Bytes(more),
    ] {
        server.page(&image_path("0.0.3"), reply);
        assert_eq!(update(&mac, &server), Err(Error::Cut));
        unchanged(&mac);
    }
    assert_eq!(times(&mac, "attached"), 0);
}

#[test]
fn a_full_disk_changes_nothing() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    fs::write(mac.tool("disk-full"), "").unwrap();
    assert_eq!(update(&mac, &server), Err(Error::NoRoom));
    unchanged(&mac);
    assert_eq!(times(&mac, "attached"), times(&mac, "detached"));
}

#[test]
fn no_network_and_no_release_are_quiet_failures() {
    let (_dir, mac) = mac();
    // Nothing listens there.
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    assert_eq!(mac.updater(&address).look(), Err(Error::Offline));
    // A server with no release.
    let server = Server::start();
    let up = mac.updater(&server.address);
    assert_eq!(up.look(), Err(Error::Offline));
    // The facts are there and the image isn't.
    server.page(NEWEST, Reply::Bytes(facts("0.0.3", "13.0", 10).into()));
    assert_eq!(
        up.get(&offer(&up), &NEVER, &|_| ()).err(),
        Some(Error::Offline)
    );
    // A page that isn't the facts: a café's sign-in page, say.
    server.page(NEWEST, Reply::Bytes(b"<html>Sign in</html>".to_vec()));
    assert!(matches!(up.look(), Err(Error::Unreadable(_))));
    unchanged(&mac);
}

#[test]
fn an_app_that_cant_be_replaced_is_left_alone() {
    let (dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    // The place macOS runs a fresh download from.
    let hidden = dir.path().join("AppTranslocation/x/mindmirror.app");
    let up = Updater::for_tests(&server.address, mac.tools(), &hidden, &mac.caches());
    assert_eq!(up.can_replace(), Err(Blocked::NotInApplications));
    let blocked = Error::Blocked(Blocked::NotInApplications);
    assert_eq!(up.get(&offer(&up), &NEVER, &|_| ()).err(), Some(blocked));

    // A folder this account can't write to.
    let folder = mac.app().parent().unwrap().to_owned();
    let mode = |m| fs::set_permissions(&folder, fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    // Root can write anywhere, so there's nothing to see when the tests run as root.
    let root = fs::write(folder.join("try"), "").is_ok();
    let failed = (!root).then(|| update(&mac, &server));
    mode(0o755);
    if let Some(failed) = failed {
        assert_eq!(failed, Err(Error::Blocked(Blocked::NoPermission)));
        unchanged(&mac);
    }
}

#[test]
fn a_copy_changed_while_it_waits_is_refused() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    let up = mac.updater(&server.address);
    let ready = up.get(&offer(&up), &NEVER, &|_| ()).unwrap();
    let job = fs::read_dir(mac.caches()).unwrap().next().unwrap().unwrap();
    let program = job.path().join("mindmirror.app/Contents/MacOS/mm-app");
    fs::write(program, "something else").unwrap();
    assert!(matches!(up.install(ready), Err(Error::NotGenuine(_))));
    unchanged(&mac);
}

#[test]
fn a_copy_changed_during_the_swap_is_swapped_back() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    let up = mac.updater(&server.address);
    let ready = up.get(&offer(&up), &NEVER, &|_| ()).unwrap();
    // From here on codesign says no to whatever is in the app's own place, as it would if the copy
    // was changed right after its last check.
    let real = fs::read_to_string(mac.tool("codesign")).unwrap();
    let no = "case \"$path\" in */Applications/*) echo changed >&2; exit 3 ;; esac\nno() {";
    let trap = real.replacen("no() {", no, 1);
    assert_ne!(real, trap);
    fs::write(mac.tool("codesign"), trap).unwrap();
    assert_eq!(up.install(ready), Err(Error::NotGenuine("changed".into())));
    unchanged(&mac);
}

#[test]
fn stopping_ends_a_stalled_download() {
    let (_dir, mac) = mac();
    let server = mac.release(&FakeApp::new("0.0.3"));
    server.page(&image_path("0.0.3"), Reply::Stall(vec![1; 1000]));
    let up = mac.updater(&server.address);
    let offer = offer(&up);
    let stop = Arc::new(AtomicBool::new(false));
    let set = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        set.store(true, Ordering::Relaxed);
    });
    let since = Instant::now();
    assert_eq!(up.get(&offer, &stop, &|_| ()).err(), Some(Error::Stopped));
    assert!(since.elapsed() < Duration::from_secs(20));
    unchanged(&mac);
}

#[test]
fn tidying_leaves_everything_else_alone() {
    let (_dir, mac) = mac();
    let up = mac.updater("http://127.0.0.1:1");
    let caches = mac.caches();
    let made = |name: &str| {
        let dir = caches.join(name);
        fs::create_dir(&dir).unwrap();
        dir
    };
    let finished = made(".mindmirror-update-1-1-0");
    fs::write(finished.join("done"), "").unwrap();
    // Another window's download, still going.
    let going = made(".mindmirror-update-2-2-0");
    let old = made(".mindmirror-update-3-3-0");
    let yesterday = std::time::SystemTime::now() - Duration::from_secs(86_400);
    let folder = fs::File::open(&old).unwrap();
    folder.set_modified(yesterday).unwrap();
    let other = made("something-else");
    fs::write(other.join("done"), "").unwrap();
    let link = caches.join(".mindmirror-update-4-4-0");
    symlink(&other, &link).unwrap();
    up.tidy();
    assert!(!finished.exists() && !old.exists());
    assert!(going.exists() && other.join("done").exists() && link.exists());
}

#[test]
fn a_release_is_checked_before_its_published_as_the_app_will() {
    let (dir, mac) = mac();
    let release = dir.path().join("dist");
    fs::create_dir(&release).unwrap();
    FakeApp::new("0.0.3").write(&release, &mac.tool(""));
    let check = |image: &[u8], facts: String| {
        fs::write(release.join("mindmirror.dmg"), image).unwrap();
        fs::write(release.join("mindmirror-update.json"), facts).unwrap();
        let found = check_release_for_tests(&release, RUNNING, mac.tools());
        assert_eq!(fs::read(release.join("mindmirror.dmg")).unwrap(), image);
        found
    };
    let image = mac.image(&FakeApp::new("0.0.3"), Some(TEAM));
    let size = image.len();
    assert_eq!(check(&image, facts("0.0.3", "13.0", size)), Ok(NEW));
    assert!(check(&image, facts("0.0.3", "13.0", size + 1)).is_err());
    assert!(check(&image, facts("0.0.4", "13.0", size)).is_err());
    assert!(check(&image, "{}".into()).is_err());
    let same = mac.image(&FakeApp::new("0.0.2"), Some(TEAM));
    assert!(check(&same, facts("0.0.2", "13.0", same.len())).is_err());
    let unsigned = mac.image(&FakeApp::new("0.0.3"), None);
    assert!(check(&unsigned, facts("0.0.3", "13.0", unsigned.len())).is_err());
}
