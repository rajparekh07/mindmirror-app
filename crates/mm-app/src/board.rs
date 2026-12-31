//! The note as a board, for the whole-note Board view.
//!
//! The board is the note's own text, read the same way every time:
//! - The note's first line with text is its title, and is never a column.
//! - Each heading at the shallowest heading level after the title starts a column, named by the
//!   heading. The column runs to the next heading at that level.
//! - In a column, each top-level list item (bullet, numbered or task) starts a card. A card is
//!   its item's line plus the lines under it up to the next card: nested items, notes, a code
//!   block. Lines between the heading and the first card stay at the top of the column, and
//!   blank lines at the end of the column stay there, so moving cards keeps the spacing.
//! - Text before the first column stays where it is and isn't drawn.
//!
//! So a board saves as ordinary Markdown (headings and lists) that reads the same anywhere, and
//! switching back to the text shows exactly what the board shows. Every change the user makes
//! on the board, and every layout an agent asks for ([`arrange::arrange`]), rewrites lines of
//! the note as one undoable edit, and never deletes a line: moving a card moves its lines.
//!
//! [`lines`] takes the note apart into lines and puts it back, [`note`] reads the lines as
//! columns and cards and makes the user's changes, [`mod@arrange`] makes an agent's layout, and
//! [`whole_note`] ties these to the open note and its agent.

mod arrange;
mod lines;
mod note;
#[cfg(test)]
mod tests;
mod whole_note;

pub use lines::{Line, doc_of, lines_of};
pub use whole_note::{WholeNote, edit, kept_snapshot, live, prompt, showing, shown, view_of};
