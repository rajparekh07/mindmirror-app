//! Keys outside the note's text: the ones for asking an agent, the History view's, and the
//! window-wide ones.

use rune::{Key, KeyEvent, KeyPlatform, Tx};

use crate::ask::Asks;
use crate::mention_app::mention_keys;
use crate::state::State;
use crate::{ACTIONS, FIND_ACTS, open_find};
use crate::{board, commands, folders, settings, zoom};

/// ⌘Y, the History view's key, with no other modifier.
fn is_history_key(ev: &KeyEvent) -> bool {
    let m = ev.mods;
    ev.is_command('y') && !m.shift && !m.alt
}

/// ⇧⌘Return opens or closes the agent window ([`crate::agent_window::KEYS`]). The whole window
/// hears it before what has the focus: a one-line field would take it for Return and send.
pub(super) fn agent_window_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = ev.mods;
    let mac = tx.key_platform() == KeyPlatform::Mac;
    let ours = ev.key == Key::Enter && m.cmd && m.shift && !m.alt && (!mac || !m.ctrl);
    ours && s.toggle_agent_window(tx)
}

/// ⌘Return asks from the caret's line; Esc stops the newest answer still coming in; ⌘Y shows
/// the note's history (before the editor can take it as Redo). While the @mention picker or the
/// slash commands' menu is open, it takes Up, Down, Return, Tab and Esc first.
pub(super) fn ask_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let ed = &mut s.notes.open_mut().editor;
    if ed.doc.focused && Asks::delete_beside_hidden(&s.asks.hidden_drawn.borrow(), ed, ev) {
        return true;
    }
    if mention_keys(s, ev, tx) || commands::keys(s, ev, tx) {
        return true;
    }
    let m = ev.mods;
    if is_history_key(ev) {
        s.toggle_history();
        return true;
    }
    match ev.key {
        Key::Enter if m.cmd && !m.shift && !m.alt => {
            if !s.notes.open().editor.doc.focused {
                return false;
            }
            if !commands::run_line(s, tx) {
                s.ask();
            }
            // Taken either way: ⌘Return never submits or adds a line to the note.
            true
        }
        Key::Escape if !m.cmd && !m.shift && !m.alt => {
            let ui = &mut s.notes.open_mut().ui;
            if board::showing(ui).is_some() {
                // Esc in a card's field closes the field, not the board.
                if ui.ui.board.editing.is_some() {
                    return false;
                }
                ui.whole.showing = false;
                return true;
            }
            s.asks.stop_newest()
        }
        _ => false,
    }
}

/// In the History view: Esc or ⌘Y goes back to the note.
pub(super) fn history_keys(s: &mut State, ev: &KeyEvent, _: &mut Tx) -> bool {
    let m = ev.mods;
    let esc = ev.key == Key::Escape && !m.cmd && !m.shift && !m.alt;
    if esc || is_history_key(ev) {
        s.toggle_history();
        return true;
    }
    false
}

/// Window-wide keys, heard when the note and the list leave a key alone:
/// - ⌘N (Ctrl+N off macOS): New Note.
/// - ⌃⌘S on macOS, the system's Show/Hide Sidebar. Off macOS Ctrl is the primary key, so ⌃⌘S
///   would be plain Ctrl+S (Save); Ctrl+Alt+S there instead.
/// - Ctrl+Q off macOS: Quit.
/// - ⇧⌘Return (Ctrl+Shift+Enter off macOS): the agent window, also from the list, the History
///   view and Recently Deleted.
pub(super) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = ev.mods;
    // Esc leaves a whole-note view wherever focus is, unless a field on it is being typed in.
    if ev.key == Key::Escape && m == rune::Mods::default() {
        let ui = &mut s.notes.open_mut().ui;
        if board::showing(ui).is_some() && ui.ui.board.editing.is_none() {
            ui.whole.showing = false;
            return true;
        }
    }
    let mac = tx.key_platform() == KeyPlatform::Mac;
    // On a Mac, Control is a key of its own; elsewhere it comes with the primary modifier.
    let only_primary = !m.shift && !m.alt && (!mac || !m.ctrl);
    if ev.is_command(',') && only_primary {
        settings::toggle(s, tx);
        return true;
    }
    // A Mac's menu bar has Quit on ⌘Q. Elsewhere there's no menu bar to take the key.
    if !mac && ev.is_command('q') && only_primary {
        tx.request_quit();
        return true;
    }
    if s.prefs.open {
        // The note is behind settings: its keys wait until they close.
        return false;
    }
    if agent_window_key(s, ev, tx) {
        return true;
    }
    if ev.is_command('n') && only_primary {
        (ACTIONS.new_note)(s, tx);
        return true;
    }
    // ⇧⌘N: New Folder, as in Notes.
    if ev.is_command('n') && m.shift && !m.alt && (!mac || !m.ctrl) {
        folders::new_folder(s, tx);
        return true;
    }
    // ⌘F: Find in Note, while the note's page is showing. ⌘G and ⇧⌘G: next and previous match.
    if ev.is_command('f') && only_primary && s.can_find() {
        open_find(s, tx);
        return true;
    }
    if ev.is_command('g') && s.find.open && s.can_find() && !m.alt && (!mac || !m.ctrl) {
        (FIND_ACTS.step)(s, !m.shift, tx);
        return true;
    }
    if let Some(cmd) = zoom::command(ev, mac) {
        s.zoom_command(cmd);
        return true;
    }
    let sidebar = if mac {
        m.ctrl && !m.shift && !m.alt
    } else {
        m.alt && !m.shift
    };
    if ev.is_command('s') && sidebar {
        s.toggle_sidebar();
        return true;
    }
    if is_history_key(ev) && only_primary {
        (ACTIONS.history)(s, tx);
        return true;
    }
    if ev.key == Key::Escape && m == rune::Mods::default() && s.history_view.is_some() {
        (ACTIONS.history)(s, tx);
        return true;
    }
    false
}
