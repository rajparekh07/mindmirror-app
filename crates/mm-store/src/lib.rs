//! mm-store: notes as Markdown files in a folder, an assets folder beside each note, and the
//! ask/answer history as JSONL beside the notes.
//!
//! Layout of a notes folder (default `~/mindmirror`, see [`default_root`]):
//!
//! ```text
//! ~/mindmirror/
//!   Packing list.md              one note, plain Markdown
//!   Packing list.assets/         images and attachments for that note, linked from its Markdown
//!   Work/                        a folder of notes (one level down), see [`Store::folders`]
//!     Plan.md                    a note in it, with its assets folder beside it as above
//!   .mindmirror/
//!     notes.json                 stable note ids -> file names
//!     history/<note-id>.jsonl    append-only event log per note
//!     trash/<note-id>-<ms>/      deleted notes (file, assets and history), see [`Store::trashed`]
//!     renaming-folder.json       a folder rename in progress, finished at the next open
//!     follow-links.json          folder renames whose links in other notes aren't rewritten yet
//!     copying/<note-id>-<ms>-<n>/  a duplicate's assets while they copy, see [`Store::duplicate`]
//! ```
//!
//! The pieces:
//! - [`Store`]: open a folder, list, create, read, write, rename and delete notes, add assets,
//!   and list, restore or purge deleted notes in the trash ([`Trashed`]).
//!   Writes check the file still holds what was read, so edits made in other editors are kept.
//!   The store never rewrites a note's text on its own: a rename returns [`TextEdit`]s for the
//!   app to apply as an undoable edit.
//! - [`History`]: the append-only event log for one note.
//! - [`Autosave`]: debounced saving, driven by the app's clock so it needs no threads.
//! - [`SearchIndex`]: a small in-memory index over note titles and text.
//! - [`Unsaved`]: notes typed while no notes folder could be opened, kept in a folder of their
//!   own until one opens, so quitting never loses them.
//! - [`Store::copy_in`]: copies every note of one folder into another without overwriting
//!   anything ([`Copied`]), for moving the notes into iCloud Drive.
//!
//! The folder may be in iCloud Drive and shared by several Macs. A note still in iCloud and not
//! downloaded yet (macOS leaves `.<name>.icloud` in its place) keeps its id and is listed once it
//! arrives ([`Store::not_downloaded`]), and a note another Mac made keeps the id that Mac gave it
//! when its registry has synced first.
//!
//! No UI code lives here.

mod autosave;
mod copy;
mod error;
mod fsutil;
mod history;
mod id;
mod links;
mod search;
mod store;
mod sync;
mod trash;
mod unsaved;

#[cfg(test)]
mod testutil;

pub use autosave::{Autosave, Conflicted, SaveReport};
pub use copy::Copied;
pub use error::{Error, Result};
pub use fsutil::same_name;
pub use history::{History, HistoryEvent, HistoryRead};
pub use id::NoteId;
pub use links::{TextEdit, apply_edits, asset_link_edits, link_from, resolve_link};
pub use search::{Hit, SearchIndex};
pub use store::{
    ASSETS_SUFFIX, AssetCopy, AssetRef, DuplicatePlan, Moved, NoteMeta, Renamed, Store, Version,
    default_root,
};
pub use trash::{TrashKey, Trashed};
pub use unsaved::{Kept, KeptOf, Unsaved};
