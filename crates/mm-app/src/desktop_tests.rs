use rune::{
    App, AppSpec, ChromeInsets, Env, Key, KeyEvent, KeyPlatform, Mods, PopupEntry, Runtime,
};

use super::*;
use crate::notes::Notes;
use crate::scenes;
use crate::test_support::{app_window, has, settle};

/// The window as `App` runs it on a Linux desktop, showing `s`.
fn linux(s: State) -> Runtime<State> {
    linux_at(s, 1000.0)
}

/// The same, `w` wide.
fn linux_at(s: State, w: f32) -> Runtime<State> {
    show_linux();
    let spec = AppSpec {
        on_key: Some(crate::keys::on_key),
        ..AppSpec::new("mindmirror", (w, 680.0), State::default, crate::page::view)
    };
    let env = Env {
        system_dark: false,
        scale: 1.0,
    };
    let mut rt = App::new(spec)
        .on_popup_menu(popup)
        .headless_runtime((w, 680.0), env);
    rt.state = s;
    rt.set_key_platform(KeyPlatform::Linux);
    settle(&mut rt, 3);
    rt
}

fn a_note() -> State {
    State {
        notes: Notes::from_markdown(&["Groceries\n\nmilk and eggs\n"]),
        ..State::default()
    }
}

/// Picks `id` in the open menu, as a click on its row does.
fn pick(rt: &mut Runtime<State>, id: &str) {
    rt.click(&format!("popup-item-{id}"));
    settle(rt, 20);
}

#[test]
fn a_mac_keeps_its_words() {
    for text in ["Settings (⌘,)", "Run claude in Terminal once, on this Mac."] {
        assert_eq!(words(text), text);
    }
}

#[test]
fn keys_and_places_have_their_linux_names() {
    show_linux();
    for (mac, here) in [
        ("⌘Return", "Ctrl+Enter"),
        ("Settings (⌘,)", "Settings (Ctrl+,)"),
        ("⇧⌘L", "Ctrl+Shift+L"),
        ("⇧⌘D", "Ctrl+Shift+D"),
        // `keys::on_key` takes Ctrl+Alt+S for it off a Mac.
        ("⌃⌘S", "Ctrl+Alt+S"),
        ("press ⌘⌫ or ⌘Z.", "press Ctrl+Backspace or Ctrl+Z."),
        (
            "Run claude in Terminal once.",
            "Run claude in a terminal once.",
        ),
        ("a file on this Mac.", "a file on this computer."),
        ("no keys here", "no keys here"),
        ("", ""),
    ] {
        assert_eq!(words(mac), here);
    }
}

/// Ctrl+Alt+T opens a terminal on many Linux desktops, so a table has a key of its own there.
#[test]
fn a_table_has_another_key_than_the_terminals() {
    let press = |c: char, alt: bool| {
        let mut ed = crate::editor::Editor::from_markdown("Shopping");
        ed.doc.focused = true;
        let ev = KeyEvent {
            key: Key::Command(c),
            mods: Mods {
                cmd: true,
                ctrl: !mac(),
                alt,
                shift: !alt,
                ..Mods::default()
            },
        };
        ed.key(&ev);
        ed.tables().len()
    };
    assert_eq!((press('t', true), press('d', false)), (1, 0), "on a Mac");
    show_linux();
    assert_eq!((press('t', true), press('d', false)), (0, 1), "on Linux");
    assert_eq!(words(table_tip()), "Ctrl+Shift+D");
    assert!(table_keys().parse::<rune::Shortcut>().is_ok());
}

/// The guide, its prompt, every ready-made agent's advice and the window name nothing that a
/// Linux desktop doesn't have.
#[test]
fn nothing_the_window_says_on_linux_is_only_true_on_a_mac() {
    show_linux();
    let mut said: Vec<String> = mm_settings::PRESETS
        .iter()
        .flat_map(|p| [p.install, p.sign_in])
        .map(|t| words(t).into_owned())
        .collect();
    said.push(crate::guide::text().into_owned());
    said.push(crate::guide::prompt(
        "/home/me/.config/mindmirror/settings.json",
    ));
    let names = scenes::ALL.iter().map(|(name, _)| *name).filter(|name| {
        name.starts_with("settings") && !name.starts_with("settings-icloud")
            || matches!(
                *name,
                "linux" | "history-empty" | "ask-sign-in" | "agent-window" | "notes"
            )
    });
    for name in names {
        let mut s = State::default();
        let scene = scenes::ALL.iter().find(|(n, _)| *n == name);
        scene.unwrap_or_else(|| panic!("no scene {name}")).1(&mut s);
        let rt = linux(s);
        for e in rt.elements() {
            said.extend(e.text.clone());
            said.extend(e.label.clone());
        }
    }
    for text in said {
        for only_mac in ["⌘", "⌥", "⌃", "⇧", "Mac", "Homebrew", "Terminal", "Finder"] {
            assert!(!text.contains(only_mac), "{only_mac}: {text}");
        }
    }
}

#[test]
fn the_aa_menu_opens_in_the_window_and_formats_the_text() {
    let mut rt = linux(a_note());
    rt.click("note");
    settle(&mut rt, 3);
    rt.click(crate::toolbar::FORMAT_KEY);
    settle(&mut rt, 20);
    let menu = rt.state.popup.clone().expect("the menu is up").into_menu();
    assert!(menu.entries().len() > 3);
    let first = menu.entries().iter().find_map(|e| match e {
        PopupEntry::Item(i) => Some(i.id().to_owned()),
        _ => None,
    });
    let first = first.expect("a text style");
    let before = rt.state.notes.open().editor.to_markdown();
    pick(&mut rt, &first);
    assert!(rt.state.popup.is_none(), "a pick closes it");
    assert_ne!(rt.state.notes.open().editor.to_markdown(), before);
}

#[test]
fn esc_and_a_click_elsewhere_close_a_menu_and_change_nothing() {
    let mut rt = linux(a_note());
    let before = rt.state.notes.open().editor.to_markdown();
    for close in ["esc", "click"] {
        rt.click(crate::share::KEY);
        settle(&mut rt, 20);
        assert!(rt.state.popup.is_some(), "{close}: the menu is up");
        if close == "esc" {
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            });
        } else {
            rt.pointer_down(500.0, 600.0);
            rt.pointer_up(500.0, 600.0);
        }
        settle(&mut rt, 20);
        assert!(rt.state.popup.is_none(), "{close}: it's gone");
    }
    assert_eq!(rt.state.notes.open().editor.to_markdown(), before);
}

#[test]
fn a_right_click_on_a_notes_row_opens_its_menu() {
    let mut rt = linux(a_note());
    let id = rt.state.notes.open_id();
    let at = rt.presented(&id.key()).expect("the row").0;
    rt.secondary_down(at[0] + 20.0, at[1] + 10.0);
    rt.secondary_up(at[0] + 20.0, at[1] + 10.0);
    settle(&mut rt, 20);
    let menu = rt.state.popup.clone().expect("the row's menu").into_menu();
    assert!(!menu.entries().is_empty());
}

#[test]
fn the_menu_button_has_what_a_mac_keeps_in_its_menu_bar() {
    let mut rt = linux(a_note());
    rt.click(APP_MENU);
    settle(&mut rt, 20);
    pick(&mut rt, "zoom-in");
    assert!(rt.state.zoom.level() > 1.0);
    rt.click(APP_MENU);
    settle(&mut rt, 20);
    pick(&mut rt, "settings");
    assert!(rt.state.prefs.open);
    // The keys beside the items work too.
    rt.key(KeyEvent {
        key: Key::Command(','),
        mods: Mods {
            cmd: true,
            ctrl: true,
            ..Mods::default()
        },
    });
    settle(&mut rt, 3);
    assert!(!rt.state.prefs.open);
}

/// A headless window can't quit, so this checks the item is there and the key is taken.
#[test]
fn quit_is_in_the_menu_and_on_ctrl_q() {
    let mut rt = linux(a_note());
    rt.click(APP_MENU);
    settle(&mut rt, 20);
    let menu = rt.state.popup.clone().expect("the menu is up").into_menu();
    assert!(
        menu.entries()
            .iter()
            .any(|e| matches!(e, PopupEntry::Item(i) if i.id() == "quit"))
    );
    pick(&mut rt, "quit");

    let ctrl_q = KeyEvent {
        key: Key::Command('q'),
        mods: Mods {
            cmd: true,
            ctrl: true,
            ..Mods::default()
        },
    };
    let mut taken = false;
    rt.update_if(|s, tx| {
        taken = crate::keys::on_key(s, &ctrl_q, tx);
        taken
    });
    assert!(taken, "Ctrl+Q");
}

#[test]
fn a_mac_has_no_menu_button() {
    let mut rt = app_window(a_note(), (1000.0, 680.0), 1.0);
    settle(&mut rt, 3);
    assert!(!has(&rt, APP_MENU));
}

/// GNOME draws the window's close button over the bar's end. In a small window Settings fill it.
#[test]
fn the_bars_leave_room_for_a_close_button_at_their_end() {
    for prefs in [false, true] {
        let mut s = a_note();
        s.prefs.open = prefs;
        let w = if prefs { 560.0 } else { 1000.0 };
        let mut rt = linux_at(s, w);
        rt.set_chrome_insets(ChromeInsets::new(0.0, 44.0, crate::shell::BAR_H));
        settle(&mut rt, 5);
        let last = if prefs { "settings-done" } else { APP_MENU };
        let at = rt.presented(last).expect("drawn").0;
        assert!(at[0] + at[2] <= w - 44.0, "{last} at {at:?}");
    }
}

#[test]
fn the_display_password_file_is_named_only_when_the_desktop_did_not() {
    let file = |display: Option<&str>, set: Option<&str>, home: Option<&str>| {
        display_password_file(
            display.map(Into::into),
            set.map(Into::into),
            home.map(Into::into),
        )
    };
    let home = Some("/home/sam");
    assert_eq!(
        file(Some(":0"), None, home),
        Some("/home/sam/.Xauthority".into())
    );
    assert_eq!(
        file(Some(":0"), Some("/run/user/1000/gdm/Xauthority"), home),
        None
    );
    assert_eq!(
        file(Some(":0"), Some(""), home),
        None,
        "libXau goes by it when it's empty too"
    );
    assert_eq!(file(None, None, home), None, "no X11 display");
    assert_eq!(file(Some(""), None, home), None);
    assert_eq!(file(Some(":0"), None, None), None);
}
