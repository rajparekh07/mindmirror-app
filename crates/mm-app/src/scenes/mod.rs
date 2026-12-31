//! Named states for headless renders (`--scene <name>`): [`ALL`] lists them, and a file per kind
//! of scene builds them.
//!
//! - [`notes`]: the empty window's neighbours: the setup guide (`guide*`), the sample note, a
//!   note with every toolbar format (`formats*`), a table (`table*`), the page zoomed
//!   (`zoomed*`), a list of notes dated, pinned and in folders, Find in Note, the sidebar hidden,
//!   a search, a failed save.
//! - [`asks`]: a line ready to ask with its icon (`answer-style*`), an answer block in each of its
//!   states (`ask-*`) and the History view of a note with three asks (`history*`).
//! - [`cards`]: an agent's cards, inline in the answer, in the margin and kept in the note
//!   (`cards*`), an interactive Canvas drawn by its script (`canvas*`), and a kept card changed
//!   where it is (`card-edit*`).
//! - [`mentions`]: the @mention picker under the caret, and an ask that mentions an agent and a
//!   note (`mention*`).
//! - [`commands`]: the slash commands' menu (`commands*`) and the window for the user's own
//!   (`custom*`).
//! - [`agent_window`]: the agent window a right-click opens, on a line and on an answer, the one
//!   picking an agent with @ opens under the caret, and the one a command opens
//!   (`agent-window*`).
//! - [`settings`]: the settings page (`settings*`).
//! - [`updates`]: the line about a newer version (`update*`) and Settings' Updates section
//!   (`settings-updates*`).
//! - [`board`]: a note an agent turned into a board (`board*`), or laid out as a page
//!   (`whole-note*`).
//! - [`media`]: a note with images and attachments (`media*`).
//!
//! Recently Deleted's scenes (`deleted`, `trash*`) are built by [`crate::trash_view`].
//!
//! Every scene but the folders, media, whole-note and trash ones keeps its notes in memory and never touches
//! the notes folder; those write a notes folder of their own under the system temp folder. No
//! scene runs an agent: the ask scenes feed the answer in as the agent would, and the card scenes
//! add an agent's cards the same way.

use crate::State;
use crate::answer_style::AnswerStyle;
use crate::notes::Notes;
use crate::trash_view;

mod agent_window;
mod asks;
mod board;
mod cards;
mod commands;
pub(crate) mod media;
mod mentions;
mod notes;
mod settings;
mod updates;

#[cfg(test)]
pub(crate) use cards::snowed;
#[cfg(test)]
pub(crate) use settings::settings_open;

/// A scene: its name and how it changes the starting state.
type Scene = (&'static str, fn(&mut State));

/// A light scene with its notes in memory: `rest` sets up everything but the look.
fn light<R>(s: &mut State, rest: impl FnOnce(&mut State) -> R) {
    crate::in_memory(s);
    rest(s);
    s.dark = Some(false);
}

/// The same scene in dark.
fn dark<R>(s: &mut State, rest: impl FnOnce(&mut State) -> R) {
    crate::in_memory(s);
    rest(s);
    s.dark = Some(true);
}

/// One note, `markdown`, open.
fn note(s: &mut State, markdown: &str) {
    s.notes = Notes::from_markdown(&[markdown]);
}

/// Every scene, in the order `--list-scenes` prints them. `scripts/snapshot.sh` and the
/// reference pictures in `snapshots/` go by these names.
pub(crate) const ALL: &[Scene] = &[
    ("light", |s| light(s, |_| ())),
    ("dark", |s| dark(s, |_| ())),
    // What a new install opens on: the setup guide, the caret on the line that's ready to ask.
    ("guide", |s| light(s, notes::guide)),
    ("guide-dark", |s| dark(s, notes::guide)),
    // The same on a Linux desktop: its keys, and a menu button for what a Mac has in its menu bar.
    ("linux", |s| {
        crate::desktop::show_linux();
        light(s, notes::guide)
    }),
    ("linux-dark", |s| {
        crate::desktop::show_linux();
        dark(s, notes::guide)
    }),
    ("linux-settings-missing", |s| {
        crate::desktop::show_linux();
        light(s, settings::missing)
    }),
    ("sample", |s| light(s, |s| note(s, crate::SAMPLE))),
    ("sample-dark", |s| dark(s, |s| note(s, crate::SAMPLE))),
    ("formats", |s| light(s, |s| note(s, notes::FORMATS))),
    ("formats-dark", |s| dark(s, |s| note(s, notes::FORMATS))),
    ("notes", |s| light(s, crate::with_notes)),
    ("notes-dark", |s| dark(s, crate::with_notes)),
    // Notes on disk show when they were edited: the list grouped by day, the date over the
    // page. The notes stay in memory here, dated by hand against the scene clock.
    ("dated", |s| light(s, notes::dated)),
    ("dated-dark", |s| dark(s, notes::dated)),
    // A pinned note at the top of the list, over the dated ones.
    ("pinned", |s| light(s, notes::pinned)),
    ("pinned-dark", |s| dark(s, notes::pinned)),
    // Folders: the folder list over the notes, showing Travel, with one of its notes open.
    ("folders", |s| {
        s.dark = Some(false);
        notes::with_folders(s);
    }),
    ("folders-dark", |s| {
        s.dark = Some(true);
        notes::with_folders(s);
    }),
    // Delete Folder… asking first, under the folder's row.
    ("folders-delete", |s| {
        s.dark = Some(false);
        notes::with_folders(s);
        s.folders.confirm_delete = Some("Travel".into());
    }),
    // Rename Folder…: the field in place of the folder's row.
    ("folders-rename-dark", |s| {
        s.dark = Some(true);
        notes::with_folders(s);
        s.folders.renaming = Some(("Work".into(), rune::TextEdit::new("Work projects")));
    }),
    // Find in Note: the bar over the page, every "tram" marked, the second one current.
    ("find", |s| light(s, notes::finding)),
    ("find-dark", |s| dark(s, notes::finding)),
    ("hidden", |s| light(s, notes::hidden)),
    ("hidden-dark", |s| dark(s, notes::hidden)),
    ("search", |s| light(s, notes::search)),
    ("save-error", |s| light(s, notes::save_error)),
    // Before asking: the icon beside the line that says how the agent answers.
    ("answer-style", |s| {
        light(s, |s| asks::styled(s, AnswerStyle::Auto))
    }),
    ("answer-style-dark", |s| {
        dark(s, |s| asks::styled(s, AnswerStyle::Auto))
    }),
    ("answer-style-text", |s| {
        light(s, |s| asks::styled(s, AnswerStyle::Text))
    }),
    ("answer-style-rich-dark", |s| {
        dark(s, |s| asks::styled(s, AnswerStyle::Rich))
    }),
    ("ask-waiting", |s| light(s, asks::asked)),
    ("ask-streaming", |s| light(s, asks::streaming)),
    ("ask-done", |s| light(s, asks::answered)),
    ("ask-done-dark", |s| dark(s, asks::answered)),
    ("ask-folded", |s| light(s, asks::folded)),
    // An answer that holds a Markdown table: drawn as a table, and kept as one.
    ("ask-table", |s| {
        light(s, |s| asks::answered_with(s, asks::TABLE_ANSWER))
    }),
    ("ask-table-kept", |s| light(s, asks::table_kept)),
    ("ask-kept", |s| light(s, asks::kept)),
    ("ask-stopped", |s| light(s, asks::stopped)),
    ("ask-error", |s| light(s, asks::sign_in_hint)),
    // Codex's adapter offers sign-ins it runs itself: one button each.
    ("ask-sign-in", |s| light(s, asks::needs_sign_in)),
    ("ask-signing-in", |s| light(s, asks::signing_in)),
    ("ask-crashed", |s| light(s, asks::crashed)),
    ("cards", |s| light(s, |s| cards::carded(s, false))),
    ("cards-dark", |s| dark(s, |s| cards::carded(s, false))),
    ("cards-margin", |s| light(s, |s| cards::carded(s, true))),
    ("cards-margin-dark", |s| dark(s, |s| cards::carded(s, true))),
    ("cards-preview", |s| light(s, cards::expenses)),
    ("cards-preview-dark", |s| dark(s, cards::expenses)),
    ("cards-inserted", |s| light(s, cards::inserted)),
    ("cards-preview-closed", |s| light(s, cards::preview_closed)),
    ("canvas", |s| light(s, cards::canvased)),
    ("canvas-dark", |s| dark(s, cards::canvased)),
    // A kept coin with the agent window on it, then changed where it is, and a preview's card.
    ("card-edit", |s| cards::coin(s, false, false)),
    ("card-edit-dark", |s| cards::coin(s, true, false)),
    ("card-edited", |s| cards::coin(s, false, true)),
    ("card-edited-dark", |s| cards::coin(s, true, true)),
    // An animating Canvas: snow falls and a sleigh crosses with no input.
    ("canvas-snow", |s| light(s, cards::snowed)),
    // The sample note zoomed in to 150 % (a pinch or ⌘+ three times), and out to 75 %.
    ("zoomed", |s| light(s, |s| notes::zoomed(s, 1.5))),
    ("zoomed-dark", |s| dark(s, |s| notes::zoomed(s, 1.5))),
    ("zoomed-out", |s| light(s, |s| notes::zoomed(s, 0.75))),
    ("zoomed-cards", |s| light(s, cards::zoomed)),
    // A note with a table, as an agent wrote it into the file (a stray pipe and all).
    ("table", |s| light(s, |s| note(s, notes::TABLE_NOTE))),
    ("table-dark", |s| dark(s, |s| note(s, notes::TABLE_NOTE))),
    ("table-editing", |s| light(s, notes::table_editing)),
    // An agent's answer with a Table card: the expenses the user asked for.
    ("cards-table", |s| light(s, cards::tabled)),
    ("cards-table-dark", |s| dark(s, cards::tabled)),
    ("cards-kept", |s| light(s, cards::kept)),
    ("ask-follow-up", |s| light(s, asks::follow_up)),
    ("mention", |s| {
        light(s, |s| mentions::mention_picker(s, "Compare flights with @"))
    }),
    ("mention-dark", |s| {
        dark(s, |s| mentions::mention_picker(s, "Compare flights with @"))
    }),
    ("mention-search", |s| {
        light(s, |s| {
            mentions::mention_picker(s, "What's still open on @gro")
        })
    }),
    // The slash commands' menu: all of them, a search on a line, words after a name, and the
    // user's own first.
    ("commands", |s| commands::commands_menu(s, "/", false)),
    ("commands-dark", |s| commands::commands_menu(s, "/", true)),
    ("commands-search", |s| {
        commands::commands_menu(s, "Flights are 89, 120 and 64 euros /ch", false)
    }),
    ("commands-words", |s| {
        commands::commands_menu(s, "/canvas a map of the three days, hill by hill", false)
    }),
    ("commands-own", |s| {
        commands::own_commands(s);
        commands::commands_menu(s, "/", false);
    }),
    // `/shorten` on the whole note: its change on a card, before the note has it.
    ("commands-whole-note", |s| {
        commands::whole_note_change(s, false)
    }),
    ("commands-whole-note-dark", |s| {
        commands::whole_note_change(s, true)
    }),
    // The agent window a command opens for words when its line has none.
    ("agent-window-command", |s| {
        agent_window::command_window(s, false)
    }),
    ("agent-window-command-dark", |s| {
        agent_window::command_window(s, true)
    }),
    // `/custom`: a new command, one being changed beside the others, and a name that's taken.
    ("custom", |s| commands::custom_window(s, false, None)),
    ("custom-dark", |s| commands::custom_window(s, true, None)),
    ("custom-change", |s| {
        commands::own_commands(s);
        commands::custom_window(s, false, Some("recipe"));
    }),
    ("custom-change-dark", |s| {
        commands::own_commands(s);
        commands::custom_window(s, true, Some("recipe"));
    }),
    ("mention-ask", |s| light(s, mentions::ask)),
    ("note-agents", |s| light(s, mentions::four_agents)),
    ("note-agents-dark", |s| dark(s, mentions::four_agents)),
    ("history", |s| light(s, asks::with_history)),
    ("history-dark", |s| dark(s, asks::with_history)),
    ("history-expanded", |s| light(s, asks::history_expanded)),
    ("history-empty", |s| light(s, asks::history_empty)),
    ("ask-permission", |s| {
        light(s, |s| asks::permission(s, asks::edit_card()))
    }),
    ("ask-permission-dark", |s| {
        dark(s, |s| asks::permission(s, asks::edit_card()))
    }),
    ("ask-permission-command", |s| {
        light(s, |s| asks::permission(s, asks::command_card()))
    }),
    ("ask-permission-long", |s| light(s, asks::permission_long)),
    ("ask-permission-edit", |s| light(s, asks::permission_edit)),
    ("ask-permission-allowed", |s| {
        light(s, asks::permission_allowed)
    }),
    ("board", |s| board::boarded(s, false, true, true)),
    ("board-offer", |s| board::boarded(s, false, true, false)),
    ("board-offer-dark", |s| board::boarded(s, true, true, false)),
    ("board-dark", |s| board::boarded(s, true, true, true)),
    ("board-text", |s| board::boarded(s, false, false, true)),
    ("board-adding", |s| board::adding(s, false)),
    ("board-adding-dark", |s| board::adding(s, true)),
    ("board-zoomed", |s| board::zoomed(s, false)),
    ("board-zoomed-dark", |s| board::zoomed(s, true)),
    // Another whole-note view: a page an agent laid out around a picture in the notes folder.
    ("whole-note", |s| board::photos(s, false, 1.0)),
    ("whole-note-zoomed", |s| board::photos(s, false, 1.5)),
    ("whole-note-zoomed-dark", |s| board::photos(s, true, 1.5)),
    ("media", |s| {
        s.dark = Some(false);
        media::load(s);
    }),
    ("media-dark", |s| {
        s.dark = Some(true);
        media::load(s);
    }),
    ("settings", |s| light(s, settings::settings_checked)),
    ("settings-dark", |s| dark(s, settings::settings_checked)),
    ("settings-empty", |s| light(s, settings::no_agents)),
    ("settings-agent", |s| light(s, settings::ready)),
    ("settings-agent-dark", |s| dark(s, settings::ready)),
    ("settings-agent-own", |s| light(s, settings::own_agent)),
    ("settings-agent-edit", |s| light(s, settings::editing)),
    ("settings-sign-in", |s| light(s, settings::sign_in)),
    ("settings-missing", |s| light(s, settings::missing)),
    ("settings-no-usage", |s| light(s, settings::out_of_usage)),
    ("settings-no-usage-dark", |s| {
        dark(s, settings::out_of_usage)
    }),
    ("settings-failed-dark", |s| dark(s, settings::failed)),
    ("settings-unfinished", |s| light(s, settings::unfinished)),
    ("settings-unfinished-dark", |s| {
        dark(s, settings::unfinished)
    }),
    ("settings-custom-known", |s| {
        light(s, settings::custom_known)
    }),
    ("settings-custom", |s| light(s, settings::custom)),
    ("settings-custom-testing", |s| {
        light(s, settings::custom_testing)
    }),
    ("settings-custom-ready", |s| {
        light(s, settings::custom_ready)
    }),
    ("settings-custom-ready-dark", |s| {
        dark(s, settings::custom_ready)
    }),
    ("settings-custom-failed", |s| {
        light(s, settings::custom_failed)
    }),
    ("settings-custom-failed-dark", |s| {
        dark(s, settings::custom_failed)
    }),
    ("settings-icloud", |s| {
        settings::icloud(s, false, settings::Icloud::Ready)
    }),
    ("settings-icloud-dark", |s| {
        settings::icloud(s, true, settings::Icloud::Ready)
    }),
    ("settings-icloud-synced", |s| {
        settings::icloud(s, false, settings::Icloud::Synced)
    }),
    ("settings-icloud-signed-out", |s| {
        settings::icloud(s, false, settings::Icloud::SignedOut)
    }),
    ("settings-updates", |s| light(s, updates::in_settings)),
    ("settings-updates-dark", |s| dark(s, updates::in_settings)),
    // A newer version of the app: under the notes list, and under the page while that's hidden.
    ("update", |s| light(s, updates::found)),
    ("update-dark", |s| dark(s, updates::found)),
    ("update-hidden", |s| light(s, updates::found_hidden)),
    ("update-hidden-dark", |s| dark(s, updates::found_hidden)),
    ("update-getting", |s| light(s, updates::getting)),
    ("update-waiting", |s| light(s, updates::waiting)),
    ("agent-window", |s| {
        agent_window::agent_window(s, false, false)
    }),
    ("agent-window-dark", |s| {
        agent_window::agent_window(s, true, false)
    }),
    ("agent-window-follow-up", |s| {
        agent_window::agent_window(s, false, true)
    }),
    ("agent-window-mention", |s| {
        agent_window::agent_window_mention(s, false)
    }),
    ("agent-window-mention-dark", |s| {
        agent_window::agent_window_mention(s, true)
    }),
    ("agent-window-models", |s| {
        agent_window::agent_window(s, false, false);
        settings::with_models(s);
    }),
    ("agent-window-models-dark", |s| {
        agent_window::agent_window(s, true, false);
        settings::with_models(s);
    }),
    // The picker row as it opens before any choice (Default, Default, Full access), and with the
    // longest values: a long model name, Extra high and Supervised. Either way it stays inside
    // the window, wrapping onto a second line and cutting a too-long value short.
    ("agent-window-picks", |s| {
        agent_window::agent_window(s, false, false);
        settings::with_default_picks(s);
    }),
    ("agent-window-picks-dark", |s| {
        agent_window::agent_window(s, true, false);
        settings::with_default_picks(s);
    }),
    ("agent-window-picks-long", |s| {
        agent_window::agent_window(s, false, false);
        settings::with_long_picks(s);
    }),
    ("agent-window-picks-long-dark", |s| {
        agent_window::agent_window(s, true, false);
        settings::with_long_picks(s);
    }),
    // The window over busy content (a code block and a list): glass, and with Reduce
    // Transparency or Increase Contrast on (RUNE_REDUCE_TRANSPARENCY=1, RUNE_INCREASE_CONTRAST=1
    // in scripts/snapshot.sh), a solid card the note's text can't show through.
    ("agent-window-busy", |s| {
        agent_window::agent_window_busy(s, false)
    }),
    ("agent-window-busy-dark", |s| {
        agent_window::agent_window_busy(s, true)
    }),
    // A model name with no space, too long for a whole line: cut short with "…".
    ("agent-window-picks-cut", |s| {
        agent_window::agent_window(s, false, false);
        settings::with_long_picks(s);
        settings::with_unbroken_model(s);
    }),
    ("deleted", |s| {
        trash_view::scene(s, false, trash_view::Scene::Notes)
    }),
    ("trash", |s| {
        trash_view::scene(s, false, trash_view::Scene::Trash)
    }),
    ("trash-dark", |s| {
        trash_view::scene(s, true, trash_view::Scene::Trash)
    }),
    ("trash-confirm", |s| {
        trash_view::scene(s, false, trash_view::Scene::Confirm)
    }),
];

/// Zooms the page to `level` with ⌘+ or ⌘−, as the keys would.
fn zoom_to(s: &mut State, level: f32) {
    for _ in 0..crate::zoom::STEPS.len() {
        let now = s.zoom.level();
        if (now - level).abs() < 1e-3 {
            return;
        }
        if now < level {
            s.zoom.zoom_in();
        } else {
            s.zoom.zoom_out();
        }
    }
}
