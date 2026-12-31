//! The toolbar's text styles menu, and the File, Edit and View menus in the menu bar.

use rune::{PopupEntry, PopupItem, PopupMenu, Tx};

use crate::state::{State, editor_of};
use crate::{TOOLS, back_to_note};
use crate::{agent_window, desktop, folders, toolbar, zoom};

/// Aa: the text styles menu, hanging from its button. The pick applies to the note's selection.
pub(super) fn open_format_menu(s: &mut State, tx: &mut Tx) {
    let mut menu = editor_of(s).format_menu();
    // A narrow window shows Aa alone: its menu takes the capsule's other buttons.
    if s.format_compact.get() {
        menu = menu
            .separator()
            .item(with_keys(
                rune::PopupItem::new("checklist", "Checklist"),
                "mod+shift+l",
            ))
            .item(with_keys(
                rune::PopupItem::new("table", "Table"),
                desktop::table_keys(),
            ))
            .item(rune::PopupItem::new("attach", "Attach File…"));
    }
    tx.popup_menu(
        menu,
        toolbar::FORMAT_KEY,
        |s: &mut State, picked, tx| match picked {
            Some("checklist") => (TOOLS.checklist)(s, tx),
            Some("table") => (TOOLS.table)(s, tx),
            Some("attach") => (TOOLS.attach)(s, tx),
            Some(id) => {
                editor_of(s).pick_format(id);
                back_to_note(s, tx);
            }
            None => back_to_note(s, tx),
        },
    );
}

/// `out` with `menu`'s entries under its own, each item followed by the one `extra` gives for its
/// id. What else `menu` says (its selected item, its style) holds for the whole.
pub(super) fn append(
    mut out: PopupMenu,
    menu: &PopupMenu,
    extra: impl Fn(&str) -> Option<PopupItem>,
) -> PopupMenu {
    for entry in menu.entries() {
        out = match entry {
            PopupEntry::Item(item) => {
                let out = out.item(item.clone());
                match extra(item.id()) {
                    Some(more) => out.item(more),
                    None => out,
                }
            }
            PopupEntry::Separator => out.separator(),
            PopupEntry::Submenu {
                title,
                menu,
                enabled,
            } => out.submenu_enabled(title.clone(), menu.clone(), *enabled),
            _ => out,
        };
    }
    out.selected = menu.selected.clone();
    out.access_key = menu.access_key;
    match menu.menu_style() {
        Some(style) => out.style(style.clone()),
        None => out,
    }
}

/// `item` showing its keys, as the editor takes them.
pub(super) fn with_keys(item: rune::PopupItem, keys: &str) -> rune::PopupItem {
    match keys.parse::<rune::Shortcut>() {
        Ok(k) => item.key_equivalent(k),
        Err(_) => item,
    }
}

/// File › New Folder (⇧⌘N), as in Notes. The key goes to the window first, as the zoom keys do.
pub(super) fn file_menu() -> Vec<rune::MenuItem<State>> {
    let mut item = rune::MenuItem::new("New Folder", folders::new_folder)
        .id("new-folder")
        .menu("File")
        .keys_first();
    if let Ok(shortcut) = "mod+shift+n".parse::<rune::Shortcut>() {
        item = item.key_equivalent(shortcut);
    }
    vec![item]
}

/// Edit › Ask Agent… (⇧⌘Return): the agent window for the caret's line. The key goes to the window
/// first, as New Folder's does.
pub(super) fn edit_menu() -> Vec<rune::MenuItem<State>> {
    let mut item = rune::MenuItem::new("Ask Agent…", |s: &mut State, tx: &mut Tx| {
        s.toggle_agent_window(tx);
    })
    .id("ask-agent")
    .menu("Edit")
    .keys_first();
    if let Ok(shortcut) = agent_window::KEYS.parse::<rune::Shortcut>() {
        item = item.key_equivalent(shortcut);
    }
    vec![item]
}

/// View › Actual Size (⌘0), Zoom In (⌘+) and Zoom Out (⌘−), as in Notes. The keys go to the
/// window first (`keys_first`), so `on_key` handles them on every platform and the menu runs
/// them only when it's picked.
pub(super) fn zoom_menu() -> Vec<rune::MenuItem<State>> {
    let item = |title: &str, id: &str, keys: &str, f: fn(&mut State, &mut Tx)| {
        let mut item = rune::MenuItem::new(title, f)
            .id(id)
            .menu("View")
            .keys_first();
        if let Ok(shortcut) = keys.parse::<rune::Shortcut>() {
            item = item.key_equivalent(shortcut);
        }
        item
    };
    vec![
        item("Actual Size", "zoom-actual", "mod+0", |s, _| {
            s.zoom_command(zoom::Command::Actual)
        }),
        item("Zoom In", "zoom-in", "mod+plus", |s, _| {
            s.zoom_command(zoom::Command::In)
        }),
        item("Zoom Out", "zoom-out", "mod+minus", |s, _| {
            s.zoom_command(zoom::Command::Out)
        }),
    ]
}
