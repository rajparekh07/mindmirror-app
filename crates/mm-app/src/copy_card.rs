//! The menu a right-click on an agent's card opens: ask an agent to change the card, or copy it
//! as a picture.
//!
//! Copy Image draws the card by itself, all of it, also the part scrolled out of the window, on
//! the page's own colour and with a little room around it, at twice its size on screen. So a
//! chart pastes into another app as it looks here, and light text on a dark page stays readable.

use rune::{ClipboardContent, ClipboardImage, Color, PointerPress, PopupItem, PopupMenu, Tx};

use crate::agent_window::{self, Target};
use crate::editor::copy_image::encode_png;
use crate::shell::Chrome;
use crate::state::State;

/// The menu's Copy Image.
const COPY: &str = "copy-card";
/// Pixels to a point in the copied picture, whatever screen the window is on.
const SCALE: f32 = 2.0;
/// The room around the card, in points.
const ROOM: f32 = 16.0;

/// Right-click on card `surface`, drawn in the light or the `dark` look.
pub fn menu(s: &mut State, surface: &str, dark: bool, at: PointerPress, tx: &mut Tx) {
    if s.card_place(surface).is_none() {
        return;
    }
    let target = Target::Card(surface.to_owned());
    let agent = s.window_agent(&target);
    let agent = agent.as_deref().unwrap_or("an Agent");
    let menu = PopupMenu::new()
        .item(PopupItem::new(agent_window::ITEM, format!("Ask {agent}…")))
        .separator()
        .item(PopupItem::new(COPY, "Copy Image"));
    let surface = surface.to_owned();
    tx.popup_menu(menu, at, move |s: &mut State, picked, tx| match picked {
        Some(agent_window::ITEM) => agent_window::card_menu(s, &surface, at, tx),
        Some(COPY) => copy(&surface, dark, tx),
        _ => {}
    });
}

fn copy(surface: &str, dark: bool, tx: &mut Tx) {
    let options = rune::SubtreeCaptureOptions::new().scale(SCALE);
    let key = mm_ui::render::surface_key(surface);
    tx.capture_subtree_with(key, options, move |s: &mut State, drawn, tx| {
        let page = Chrome::new(dark).page;
        let png = drawn
            .ok()
            .and_then(|px| px.with_rgba(|w, h, rgba| on_page(w, h, rgba, page)))
            .flatten()
            .and_then(|(w, h, rgba)| ClipboardImage::from_png(encode_png(w, h, &rgba)?));
        match png {
            Some(png) => tx.copy_rich(ClipboardContent::default().with_image(png)),
            None => s.attachments.notice = Some("Couldn't copy the card as a picture.".into()),
        }
    });
}

/// `rgba` (`w` × `h`) over the colour `page`, with [`ROOM`] around it.
fn on_page(w: u32, h: u32, rgba: &[u8], page: Color) -> Option<(u32, u32, Vec<u8>)> {
    let room = (ROOM * SCALE) as usize;
    let (from_w, from_h) = (w as usize, h as usize);
    if from_w == 0 || rgba.len() != from_w.checked_mul(from_h)?.checked_mul(4)? {
        return None;
    }
    let (to_w, to_h) = (from_w + 2 * room, from_h + 2 * room);
    let [r, g, b] = [page.r, page.g, page.b].map(srgb);
    let mut out = [r, g, b, 255].repeat(to_w.checked_mul(to_h)?);
    let rows = rgba.chunks_exact(from_w * 4);
    for (row, to) in rows.zip(out.chunks_exact_mut(to_w * 4).skip(room)) {
        let to = to[room * 4..].as_chunks_mut::<4>().0;
        for (p, q) in row.as_chunks::<4>().0.iter().zip(to) {
            let a = u32::from(p[3]);
            for c in 0..3 {
                let mixed = u32::from(p[c]) * a + u32::from(q[c]) * (255 - a);
                q[c] = ((mixed + 127) / 255) as u8;
            }
        }
    }
    Some((to_w as u32, to_h as u32, out))
}

/// A linear channel, as Rune keeps colours, as an sRGB byte.
fn srgb(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let c = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

#[cfg(test)]
#[path = "copy_card_tests.rs"]
mod tests;
