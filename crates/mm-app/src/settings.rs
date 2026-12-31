//! Settings (⌘,): the agents mindmirror can start, the one ⌘Return asks, what each is always
//! allowed to do (the permission cards' rules, kept in their own store, `ask::permissions`), and
//! the notes folder.
//!
//! The settings live in one JSON file kept by `mm_settings` (format in
//! `crates/mm-settings/README.md`). This module shows them in the window, in the spirit of macOS
//! System Settings: a first page with the agents there are and how each is doing, the ones to add,
//! and the notes folder; and a page of its own for each agent ([`pages`]). [`check`] starts an
//! agent to see that it works. Discrete changes (a new default, adding or removing an agent, a
//! folder) save and take effect at once; typing in a field saves when its page closes.
//!
//! The ask flow starts the default agent through [`crate::ask::chosen_link`]: [`launch::launch`]
//! builds what it starts from the settings, and [`crate::State::apply_settings`] swaps it in when
//! it changes.
//!
//! [`prefs`] holds the settings with the pages' fields. [`actions`] opens, closes, saves and applies
//! them, and [`agents`] is what the pages do with agents. [`mod@view`] draws the first page,
//! [`pages`] and [`fields`] the ones about agents, and [`icloud`] the iCloud section. [`wording`]
//! is how names, permissions and folders are written out.

mod actions;
mod agents;
mod answer;
mod check;
#[cfg(test)]
mod check_tests;
mod fields;
mod icloud;
mod icons;
mod known_start;
mod launch;
mod pages;
mod prefs;
#[cfg(test)]
mod tests;
mod view;
mod wording;

pub(crate) use actions::{app_menu, toggle};
pub(crate) use agents::{checked, draft_checked};
pub use check::{Found, SignIn, Step};
pub use launch::{agent_connector, named_link, preset};
pub use prefs::Prefs;
pub(crate) use view::{BODY, button, danger, group, hairline, section};
pub use view::{Room, view};
#[cfg(test)]
pub use wording::describe;
pub use wording::{one_line, shown_name};
