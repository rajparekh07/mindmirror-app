use std::fmt;

use crate::NoteId;

/// Everything that can go wrong in mm-store.
#[derive(Debug)]
pub enum Error {
    /// A file system call failed.
    Io(std::io::Error),
    /// A JSON file (the id registry or a history line) could not be read or written.
    Json(serde_json::Error),
    /// No note has this id.
    NotFound(NoteId),
    /// The note's file is no longer where the store expects it: it was deleted or renamed outside
    /// mindmirror. Nothing was written.
    Missing(NoteId),
    /// The note's file changed outside mindmirror since it was read. Nothing was written.
    Conflict(NoteId),
    /// [`crate::Autosave::edit`] was called for a note that wasn't passed to
    /// [`crate::Autosave::loaded`] first.
    NotLoaded(NoteId),
    /// A title or file name that can't be used, even after cleaning it up.
    InvalidName(String),
    /// A note or asset with this name already exists.
    AlreadyExists(String),
    /// The file is in iCloud Drive but not downloaded to this Mac yet (macOS left a
    /// `.<name>.icloud` placeholder). Nothing was written; try again once it's downloaded.
    NotDownloaded(String),
    /// Nothing in the trash has this key (it was put back or deleted for good), or what's there
    /// isn't one note.
    NotInTrash(String),
    /// No folder of notes has this name.
    NotFolder(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "file error: {e}"),
            Error::Json(e) => write!(f, "json error: {e}"),
            Error::NotFound(id) => write!(f, "no note with id {id}"),
            Error::Missing(id) => write!(f, "note {id} was moved or deleted outside mindmirror"),
            Error::Conflict(id) => write!(f, "note {id} changed outside mindmirror"),
            Error::NotLoaded(id) => write!(f, "note {id} wasn't loaded into autosave"),
            Error::InvalidName(n) => write!(f, "invalid name: {n:?}"),
            Error::AlreadyExists(n) => write!(f, "already exists: {n:?}"),
            Error::NotInTrash(k) => write!(f, "not in the trash: {k}"),
            Error::NotDownloaded(n) => {
                write!(f, "{n} is in iCloud and not downloaded to this Mac yet")
            }
            Error::NotFolder(n) => write!(f, "no folder called {n:?}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
