//! What differs on a Linux desktop: the names of keys and of the computer in what the window
//! says, the menus Rune has no system ones for there, and the button for what a Mac keeps in its
//! menu bar.
//!
//! The rest of the app writes its words the way a Mac reads ("Settings (⌘,)") and passes them
//! through [`words`]. On a Mac that changes nothing.

use std::borrow::Cow;
#[cfg(any(target_os = "linux", test))]
use std::ffi::OsString;

use rune::{El, Icon, PopupItem, PopupMenu, PopupMenuRequest, Tx};
use rune_kit::Menu;

use crate::shell::Chrome;
use crate::state::State;
use crate::{folders, licences, toolbar, zoom};

/// The id the window goes by on a Linux desktop. It matches the installed `.desktop` file, which
/// is how the desktop finds the window's name and icon.
pub const APP_ID: &str = "co.parekhs.mindmirror";

#[cfg(not(test))]
static LINUX_SCENE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static LINUX_SCENE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Draws this run (a `linux*` scene, or a test's thread) as on a Linux desktop.
pub fn show_linux() {
    #[cfg(not(test))]
    LINUX_SCENE.store(true, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    LINUX_SCENE.set(true);
}

/// Whether the window reads and works as on a Mac: on one, and in headless renders and tests on
/// any computer unless [`show_linux`] was called, so the reference pictures show the Mac's window.
pub fn mac() -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    #[cfg(test)]
    return !LINUX_SCENE.get();
    #[cfg(not(test))]
    return rune::is_headless() && !LINUX_SCENE.load(std::sync::atomic::Ordering::Relaxed);
}

// ---------------------------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------------------------

/// On an X11 desktop that doesn't set `XAUTHORITY`, starts the app again with it set to the
/// default. Call it before anything makes a thread or a window.
///
/// Without it, libXau writes the path of the display's password file into one buffer that all
/// threads share. The window and the graphics drivers' loader both connect to the display as the
/// app starts, each on a thread of its own, and when they met there the app could crash: once in
/// about 600 starts on GitHub's computers. With it, libXau only reads the variable.
#[cfg(target_os = "linux")]
pub fn settle_display_password_file() {
    use std::env::var_os;
    use std::os::unix::process::CommandExt;

    let (display, set) = (var_os("DISPLAY"), var_os("XAUTHORITY"));
    let Some(file) = display_password_file(display, set, var_os("HOME")) else {
        return;
    };
    let Ok(app) = std::env::current_exe() else {
        return;
    };
    // The same process goes on as the new start. It only comes back here if that failed.
    let failed = std::process::Command::new(app)
        .args(std::env::args_os().skip(1))
        .env("XAUTHORITY", file)
        .exec();
    eprintln!("mindmirror: couldn't start again with XAUTHORITY set: {failed}");
}

#[cfg(not(target_os = "linux"))]
pub fn settle_display_password_file() {}

/// The path to set `XAUTHORITY` to: the one libXau would come to. `None` when it's set, even to
/// nothing, or when there's no X11 display or home folder.
#[cfg(any(target_os = "linux", test))]
fn display_password_file(
    display: Option<OsString>,
    set: Option<OsString>,
    home: Option<OsString>,
) -> Option<OsString> {
    if set.is_some() || display.is_none_or(|d| d.is_empty()) {
        return None;
    }
    let mut path = home?;
    path.push("/.Xauthority");
    Some(path)
}

// ---------------------------------------------------------------------------------------------
// Words
// ---------------------------------------------------------------------------------------------

/// The keys that make a table, as Rune writes them: ⌥⌘T on a Mac, as in Notes. On Linux that would
/// be Ctrl+Alt+T, which opens a terminal on many desktops, so it's Ctrl+Shift+D there.
pub fn table_keys() -> &'static str {
    if mac() { "mod+alt+t" } else { "mod+shift+d" }
}

/// [`table_keys`] as a button's tip writes them, for [`words`].
pub fn table_tip() -> &'static str {
    if mac() { "⌥⌘T" } else { "⇧⌘D" }
}

/// Whether `ev` is [`table_keys`].
pub fn is_table_key(ev: &rune::KeyEvent) -> bool {
    let m = ev.mods;
    match &ev.key {
        // Option+T types † on a Mac.
        rune::Key::Command('t' | 'T' | '†') => mac() && m.alt && !m.shift,
        rune::Key::Command('d' | 'D') => !mac() && m.shift && !m.alt,
        _ => false,
    }
}

/// The Mac words that name something else on Linux.
const PHRASES: &[(&str, &str)] = &[
    (
        "in your shell's PATH, Homebrew, nvm",
        "in your shell's PATH, nvm",
    ),
    (
        "on your shell's PATH and in Homebrew, nvm",
        "on your shell's PATH and in nvm",
    ),
    (
        "from nodejs.org or with Homebrew",
        "from nodejs.org or with your package manager",
    ),
    (
        "(nodejs.org or Homebrew)",
        "(nodejs.org or your package manager)",
    ),
    ("in Terminal", "in a terminal"),
    ("this Mac", "this computer"),
];

/// `text` as this computer's user knows it: on Linux, ⌘ and the other Mac keys by their names on
/// a PC keyboard, and no Mac, Terminal or Homebrew. Only for mindmirror's own words, never for
/// what the user or an agent wrote.
pub fn words(text: impl Into<Cow<'static, str>>) -> Cow<'static, str> {
    let text = text.into();
    if mac() { text } else { for_linux(&text).into() }
}

fn for_linux(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(at) = rest.find(is_modifier) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(|c| !is_modifier(c)).unwrap_or(rest.len());
        let mods = &rest[..end];
        rest = &rest[end..];
        // ⌃⌘ is Ctrl+Alt here: Ctrl alone already stands for ⌘ (see `keys::on_key`).
        if mods.contains(['⌘', '⌃']) {
            out.push_str("Ctrl+");
        }
        if mods.contains('⌥') || (mods.contains('⌘') && mods.contains('⌃')) {
            out.push_str("Alt+");
        }
        if mods.contains('⇧') {
            out.push_str("Shift+");
        }
        for (mac, pc) in [("Return", "Enter"), ("⌫", "Backspace")] {
            if let Some(after) = rest.strip_prefix(mac) {
                out.push_str(pc);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    for (mac, here) in PHRASES {
        if out.contains(mac) {
            out = out.replace(mac, here);
        }
    }
    out
}

fn is_modifier(c: char) -> bool {
    matches!(c, '⌘' | '⌃' | '⌥' | '⇧')
}

// ---------------------------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------------------------

/// A pop-up menu to draw in the window. Rune asks for this only where the system has no pop-up
/// menus of its own: on Linux, never on a Mac.
pub fn popup(s: &mut State, menu: PopupMenuRequest, _: &mut Tx) {
    s.popup = Some(menu);
}

/// The pop-up menu that's open, over everything else in the window.
pub fn popup_layer(menu: &PopupMenuRequest, dark: bool) -> Vec<El> {
    let mut layer = Vec::new();
    let mut menu = Menu::from_popup_menu("popup", menu, |s: &mut State, picked, tx: &mut Tx| {
        s.popup = None;
        tx.resolve_popup_menu(picked);
    });
    if !dark {
        // The page's white. The kit's own grey reads as switched off over it.
        menu = menu.surface_fill(Chrome::new(false).page);
    }
    menu.build_overlay(&mm_ui::Look::new(dark).kit, &mut layer);
    layer
}

/// The key of the menu button at the bar's end, where its menu hangs.
const APP_MENU: &str = "app-menu";

static MENU_ICON: Icon = Icon {
    name: "mm-menu",
    view: 16.0,
    body: r#"<path d="M2.75 4.5H13.25M2.75 8H13.25M2.75 11.5H13.25" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};

/// The menu button, for what a Mac has in its menu bar.
pub fn menu_button(c: &Chrome, g: &toolbar::Glass) -> El {
    toolbar::button(
        c,
        g,
        APP_MENU,
        "Menu",
        None,
        toolbar::glyph(&MENU_ICON),
        open_menu,
    )
    .press_on_return()
}

fn open_menu(_: &mut State, tx: &mut Tx) {
    let item = |id: &str, title: &str, keys: &str| {
        let item = PopupItem::new(id, title);
        match keys.parse::<rune::Shortcut>() {
            Ok(keys) => item.key_equivalent(keys),
            Err(_) => item,
        }
    };
    let menu = PopupMenu::new()
        .item(item("new-folder", "New Folder", "mod+shift+n"))
        .separator()
        .item(item("zoom-in", "Zoom In", "mod+plus"))
        .item(item("zoom-out", "Zoom Out", "mod+minus"))
        .item(item("zoom-actual", "Actual Size", "mod+0"))
        .separator()
        .item(item("settings", "Settings…", "mod+comma"))
        .item(item("licences", "Licences", ""))
        .separator()
        .item(item("quit", "Quit", "mod+q"));
    tx.popup_menu(menu, APP_MENU, |s: &mut State, picked, tx| match picked {
        Some("new-folder") => folders::new_folder(s, tx),
        Some("zoom-in") => s.zoom_command(zoom::Command::In),
        Some("zoom-out") => s.zoom_command(zoom::Command::Out),
        Some("zoom-actual") => s.zoom_command(zoom::Command::Actual),
        Some("settings") => crate::settings::toggle(s, tx),
        Some("licences") => licences::open(s, tx),
        Some("quit") => tx.request_quit(),
        _ => {}
    });
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
