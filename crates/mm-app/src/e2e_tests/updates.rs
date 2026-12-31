//! Updating the app from its own window, from a pretend release on a pretend Mac (`mm_update` has
//! the tests of what's checked): what the window says, what a press does, and that nothing typed
//! is lost.

use std::fs;
use std::time::Duration;

use mm_update::testing::{FakeApp, FakeMac, NEWEST, Reply, Server, facts, image_path, version_of};
use rune::{Key, Mods, Shell};
use serde_json::json;

use super::harness::{App, World};
use crate::updates::Stage;
use crate::*;

/// A pretend Mac with mindmirror 0.0.2 on it, in the world's folder.
fn mac(w: &World) -> FakeMac {
    let dir = w.path("mac");
    fs::create_dir(&dir).unwrap();
    FakeMac::new(&dir)
}

/// The window, updating from `server`.
fn start(w: &mut World, mac: &FakeMac, server: &Server) -> App {
    let mut app = w.start();
    app.rt.state.updates.come_from(mac.updater(&server.address));
    app.frames();
    app
}

fn check(app: &mut App) {
    app.rt.update(|s, _| s.check_for_updates());
    app.until("a look", |s| s.updates.stage != Stage::Looking);
}

/// What the line says.
fn says(app: &App) -> String {
    app.rt.state.updates.says()
}

/// An image without its end. The server promises the whole of it.
fn short(image: &[u8]) -> Vec<u8> {
    image[..image.len() - 1000].to_vec()
}

/// Opens Settings, scrolled down to Updates.
fn open_updates(app: &mut App) {
    app.rt.update(|s, _| s.open_settings());
    app.frames();
    app.rt.wheel(550.0, 400.0, -5000.0);
    app.frames();
}

/// The line's button.
const GO: &str = "update-go";

fn until_ready(app: &mut App) {
    app.until("the download, checked", |s| {
        matches!(s.updates.stage, Stage::Waiting(_))
    });
}

/// Runs frames until the window asks to start again.
fn until_restart(app: &mut App) {
    app.until("the update installed", |s| s.updates.stage == Stage::Quiet);
    assert_eq!(app.rt.take_shell_request(), Some(Shell::Relaunch));
}

fn world() -> World {
    let w = World::new(json!({}), json!({}));
    w.write("Older.md", "Older\n\nFirst line\nSecond line\n");
    w.write("Trip.md", "Trip\n\nFly on Friday\n");
    w
}

#[test]
fn one_press_updates_the_app_and_opens_the_same_note() {
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    app.open("Older");
    app.caret_after("First line");
    app.typ(" typed");
    let caret = app.rt.state.notes.open().editor.doc.focus;

    check(&mut app);
    assert_eq!(says(&app), "mindmirror 0.0.3 is out.");
    // Saying so doesn't take the keys: what's typed next goes to the note.
    app.typ("!");
    assert!(app.md().contains("First line typed!"));
    app.click(GO);
    until_restart(&mut app);
    assert_eq!(version_of(&mac.app()), "0.0.3");
    app.quit();
    assert!(w.read("Older.md").contains("First line typed!"));

    let app = w.start();
    let open = app.rt.state.notes.open();
    assert_eq!(open.title(), "Older");
    assert_eq!(open.editor.doc.focus, caret + 1);
    assert!(open.editor.doc.focused, "ready to type in");
    app.quit();
    // Only once: the next start opens the newest note, as always.
    assert!(!w.path("config/reopen.json").exists());
}

#[test]
fn a_remembered_note_that_is_gone_or_shorter_does_no_harm() {
    let mut w = world();
    for kept in [
        json!({"note": "Gone.md", "caret": 3}).to_string(),
        json!({"note": "Older.md", "caret": 90000}).to_string(),
        json!({"note": "../config/settings.json", "caret": 0}).to_string(),
        "not json".into(),
    ] {
        fs::write(w.path("config/reopen.json"), &kept).unwrap();
        let app = w.start();
        assert_eq!(app.rt.state.notes.iter().count(), 2, "{kept}");
        app.quit();
        assert!(!w.path("config/reopen.json").exists(), "{kept}");
    }
}

#[test]
fn an_update_waits_for_an_agent_and_for_its_answer_to_be_kept() {
    let mut w = World::new(
        json!({"scenarios": [{"when": "Friday", "steps": [
            {"say": "Pack "}, {"wait_for_file": "go"}, {"say": "layers."}
        ]}]}),
        json!({}),
    );
    w.write("Trip.md", "Trip\n\nFly on Friday\n");
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    app.open("Trip");
    app.caret_after("Friday");
    app.ask();
    check(&mut app);
    app.click(GO);
    until_ready(&mut app);
    app.idle(Duration::from_millis(1200));
    assert_eq!(
        says(&app),
        "mindmirror 0.0.3 is ready. It restarts when the agent is done."
    );
    fs::write(w.path("go"), "").unwrap();
    app.wait_done("answer:1");
    app.idle(Duration::from_millis(1200));
    assert_eq!(
        says(&app),
        "Keep or discard the answer in “Trip”, and mindmirror restarts to update."
    );
    assert_eq!(version_of(&mac.app()), "0.0.2", "nothing is swapped yet");
    app.click("answer:1/keep");
    until_restart(&mut app);
    app.quit();
    assert!(w.read("Trip.md").contains("Pack layers."));
}

#[test]
fn an_update_waits_for_whatever_is_half_typed() {
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    app.rt.update(|s, _| {
        s.open_settings();
        s.prefs.adding = true;
        s.prefs.draft.command = rune::TextEdit::new("my-agent --acp");
    });
    check(&mut app);
    app.click(GO);
    until_ready(&mut app);
    app.idle(Duration::from_millis(1200));
    assert!(says(&app).ends_with("It restarts when you're done with what you're typing."));
    app.rt.update(|s, _| s.prefs.open = false);
    until_restart(&mut app);
    app.quit();
}

#[test]
fn an_update_waits_until_the_notes_are_saved() {
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    app.open("Trip");
    app.caret_after("Friday");
    check(&mut app);
    // A folder that can't be written to stands in for a full or missing disk.
    let away = w.path("away");
    fs::rename(w.notes(), &away).unwrap();
    fs::write(w.notes(), "").unwrap();
    app.typ(" evening");
    app.click(GO);
    until_ready(&mut app);
    app.idle(Duration::from_millis(4500));
    assert!(says(&app).ends_with("It restarts when your notes are saved."));
    assert_eq!(app.rt.take_shell_request(), None);
    assert_eq!(version_of(&mac.app()), "0.0.2");

    fs::remove_file(w.notes()).unwrap();
    fs::rename(&away, w.notes()).unwrap();
    until_restart(&mut app);
    app.quit();
    assert!(w.read("Trip.md").contains("Friday evening"));
}

#[test]
fn a_look_nobody_asked_for_only_speaks_of_a_new_version() {
    let mut w = world();
    let mac = mac(&w);
    let server = Server::start();
    let mut app = start(&mut w, &mac, &server);
    // Not there, unreadable, the same version, an older one: not a word.
    for page in [
        None,
        Some("<html>".to_owned()),
        Some(facts("0.0.2", "13.0", 9)),
        Some(facts("0.0.1", "13.0", 9)),
        Some(facts("0.0.3", "99.0", 9)),
    ] {
        if let Some(page) = page {
            server.page(NEWEST, Reply::Bytes(page.into_bytes()));
        }
        let before = server.asked().len();
        app.rt.state.updates.look_now();
        while server.asked().len() == before {
            app.frames();
        }
        app.idle(Duration::from_millis(300));
        assert_eq!(app.rt.state.updates.stage, Stage::Quiet);
        assert!(!app.has("update-text"));
    }
    server.publish("0.0.3", "13.0", vec![0; 9]);
    app.rt.state.updates.look_now();
    app.until("the offer", |s| matches!(s.updates.stage, Stage::Found(_)));
    // Put off, it isn't offered again by itself, but Check for Updates… still finds it.
    app.click("update-dismiss");
    assert!(!app.has("update-text"));
    app.rt.state.updates.look_now();
    app.idle(Duration::from_millis(500));
    assert!(!app.has("update-text"));
    check(&mut app);
    assert_eq!(says(&app), "mindmirror 0.0.3 is out.");
    app.quit();
}

#[test]
fn the_first_look_comes_by_itself_unless_settings_say_not_to() {
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    open_updates(&mut app);
    app.click("update-switch");
    app.idle(Duration::from_millis(6000));
    assert!(server.asked().is_empty(), "{:?}", server.asked());
    let saved = fs::read_to_string(w.path("config/settings.json")).unwrap();
    assert!(saved.contains("\"look_for_updates\": false"), "{saved}");

    // On again, the look comes a few seconds later.
    app.click("update-switch");
    app.until("the offer", |s| matches!(s.updates.stage, Stage::Found(_)));
    let saved = fs::read_to_string(w.path("config/settings.json")).unwrap();
    assert!(!saved.contains("look_for_updates"), "{saved}");
    app.quit();
}

#[test]
fn asking_with_nothing_new_or_no_network_says_so() {
    let mut w = world();
    let mac = mac(&w);
    let server = Server::start();
    server.publish("0.0.2", "13.0", vec![0; 9]);
    let mut app = start(&mut w, &mac, &server);
    open_updates(&mut app);
    app.click("update-check");
    app.until("the look", |s| s.updates.stage == Stage::Newest);
    assert!(says(&app).ends_with("is the newest version."));
    app.click("update-dismiss");

    server.page(NEWEST, Reply::Bytes(b"no".to_vec()));
    app.click("update-check");
    app.until("the look", |s| s.updates.stage == Stage::CantLook);
    server.publish("0.0.3", "13.0", vec![0; 9]);
    app.click(GO);
    app.until("the offer", |s| matches!(s.updates.stage, Stage::Found(_)));
    app.quit();
}

#[test]
fn a_download_can_be_given_up_and_a_bad_one_changes_nothing() {
    let mut w = world();
    let mac = mac(&w);
    let server = Server::start();
    let good = mac.image(&FakeApp::new("0.0.3"), Some(mm_update::TEAM));
    server.publish("0.0.3", "13.0", good.clone());
    server.page(&image_path("0.0.3"), Reply::Stall(short(&good)));
    let mut app = start(&mut w, &mac, &server);
    check(&mut app);
    app.click(GO);
    assert!(says(&app).starts_with("Getting mindmirror 0.0.3"));
    assert!(!app.has("update-dismiss"));
    // Nothing else starts a second download.
    app.rt.update(|s, _| s.check_for_updates());
    assert!(says(&app).starts_with("Getting mindmirror 0.0.3"));
    app.click(GO);
    assert_eq!(says(&app), "mindmirror 0.0.3 is out.", "Cancel gave it up");

    // Signed by nobody.
    let bad = mac.image(&FakeApp::new("0.0.3"), None);
    server.publish("0.0.3", "13.0", bad);
    check(&mut app);
    app.click(GO);
    app.until("the refusal", |s| {
        matches!(s.updates.stage, Stage::Failed(..))
    });
    assert_eq!(
        says(&app),
        "The download didn't pass mindmirror's checks, so it wasn't installed."
    );
    assert!(!app.has(GO), "nothing to press");
    app.click("update-dismiss");
    assert!(!app.has("update-text"));

    // A cut one can be tried again.
    server.publish("0.0.3", "13.0", good.clone());
    server.page(&image_path("0.0.3"), Reply::Cut(short(&good)));
    check(&mut app);
    app.click(GO);
    app.until("the failure", |s| {
        matches!(s.updates.stage, Stage::Failed(..))
    });
    assert_eq!(says(&app), "The update didn't download. Nothing changed.");
    assert_eq!(version_of(&mac.app()), "0.0.2");
    server.page(&image_path("0.0.3"), Reply::Bytes(good));
    app.click(GO);
    until_restart(&mut app);
    assert_eq!(version_of(&mac.app()), "0.0.3");
    app.quit();
}

#[test]
fn quitting_while_it_downloads_leaves_nothing_behind() {
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let image = mac.image(&FakeApp::new("0.0.3"), Some(mm_update::TEAM));
    server.page(&image_path("0.0.3"), Reply::Stall(short(&image)));
    let mut app = start(&mut w, &mac, &server);
    check(&mut app);
    app.click(GO);
    app.idle(Duration::from_millis(300));
    app.quit();
    assert_eq!(version_of(&mac.app()), "0.0.2");
    assert_eq!(fs::read_dir(mac.caches()).unwrap().count(), 0);
}

#[test]
fn the_line_moves_to_the_bottom_while_the_list_is_hidden() {
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    check(&mut app);
    let beside = app.rt.find("update").expect("the line under the list");
    app.rt.update(|s, _| s.sidebar = false);
    app.frames();
    let below = app.rt.find("update").expect("the line under the page");
    assert_ne!(format!("{beside:?}"), format!("{below:?}"));
    // Return on its button works too, as on every other.
    app.key(Key::Text("x".into()), Mods::default());
    assert!(app.has(GO));
    app.quit();
}

#[test]
fn the_app_menu_looks_for_updates() {
    let item = updates::app_menu();
    assert_eq!(item.title(), "Check for Updates…");
    assert_eq!(*item.location(), rune::MenuLocation::App);
    let pick = item.action().expect("it does something");
    let mut w = world();
    let mac = mac(&w);
    let server = mac.release(&FakeApp::new("0.0.3"));
    let mut app = start(&mut w, &mac, &server);
    app.rt.update(|s, tx| pick.call(s, tx));
    assert_eq!(app.rt.state.updates.stage, Stage::Looking);
    app.until("the offer", |s| matches!(s.updates.stage, Stage::Found(_)));
    app.quit();
}
