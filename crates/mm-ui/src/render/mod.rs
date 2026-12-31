//! Drawing surfaces with rune-kit, and turning what the user does into [`UiEvent`]s.
//!
//! [`UiState`] holds a note's surfaces plus what the user has typed, ticked or picked in them.
//! [`surface`] draws one surface; its handlers reach `UiState` through a lens, the same way the
//! editor reaches its `TextEdit`. The app drains [`UiState::take_events`] and sends each one to
//! the agent; that wiring, and placing surfaces in the inline, margin and whole-note slots, is
//! the app's job.
//!
//! Rules this module keeps, whatever the agent sends:
//! - A component that names a child, a data value or an image that hasn't arrived draws nothing
//!   in its place. Nothing here panics on agent data.
//! - Links: only `openUrl` on a Button, only http, https or mailto, checked again at the moment
//!   of the press, and only as a [`UiEvent::OpenUrl`] for the app to show and confirm. Nothing
//!   is opened from here.
//! - Images: only files inside the note's folder, checked through symlinks when drawn
//!   ([`resolve_image`]).
//! - Canvases: SVG through Rune's sandboxed renderer (`data:` images only), clipped to the
//!   canvas; scripts in mm-sandbox, reaching the agent only on the user's click or key.
//! - A list template draws at most [`MAX_TEMPLATE_ITEMS`] items and a surface at most
//!   [`MAX_DRAWN`] components, so a large data model can't stall a frame.

mod board;
mod canvas;
mod components;
pub mod icons;
mod images;
mod look;
mod state;
pub mod table;
pub mod widths;

pub use board::{BOARD_KEY, board, board_card_key, board_column_key};
pub use canvas::{
    CANVAS_FIRST_WIDTH, FRAME_GAP, MAX_SAVED_SVG_BYTES, MAX_SCRIPTED_CANVASES, MIN_SEND_GAP,
};
pub use images::{ImageRefusal, MAX_IMAGE_BYTES, resolve_image};
pub use look::{FileImages, ImageLoader, Look, SvgRaster};
pub use state::{BoardDraft, BoardSpot, UiEvent, UiState};

use rune::El;

/// Most items one list template draws.
pub const MAX_TEMPLATE_ITEMS: usize = 500;
/// Most components drawn for one surface, counting each template item.
pub const MAX_DRAWN: usize = 2000;

/// Draws surface `surface_id`, keyed `ui/<surface id>`. Nothing (an empty element) when the
/// surface isn't open or its `root` hasn't arrived.
///
/// `lens` gives the handlers the app's [`UiState`].
pub fn surface<S: 'static>(
    ui: &UiState,
    surface_id: &str,
    look: &Look,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    components::draw_surface(ui, surface_id, look, lens)
}

/// The element key a surface is drawn under.
pub fn surface_key(surface_id: &str) -> String {
    format!("ui/{}", key_safe(surface_id))
}

/// Keys can't hold `/`, which Rune reads as a path separator.
pub(crate) fn key_safe(s: &str) -> String {
    s.replace('/', "_")
}

/// Pins a closure to the higher-ranked shape the editors' `on_edit` lenses take.
fn edit_lens<S, T, F: for<'b> Fn(&'b mut S) -> &'b mut T>(f: F) -> F {
    f
}
