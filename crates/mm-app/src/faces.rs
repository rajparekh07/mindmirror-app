//! How an agent shows wherever it appears: one people know by its logo, any other by an emoji,
//! which the user can also pick over a logo, and one that's gone from settings by the agents' ✦.
//! In a note the face stands in for the name, which is its tooltip and what a screen reader says.

use std::cell::RefCell;
use std::collections::HashMap;

use rune::text::TextSystem;
use rune::text::fonts::fallback::is_emoji;
use rune::{Color, El, InlineImage, Pixels, TextStyle, el, row, text};

use crate::editor::Look;
use crate::logos;

/// The emoji of an agent with no known logo that the user picked none for.
pub(crate) const DEFAULT_EMOJI: &str = "🤖";

/// The emoji the settings page offers. An agent being added starts with the first one no other
/// agent has.
pub(crate) const EMOJI: [&str; 10] = [
    DEFAULT_EMOJI,
    "🦊",
    "🐙",
    "🦉",
    "🐝",
    "🌵",
    "🍄",
    "🚀",
    "🔮",
    "🧭",
];

const NAME: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0);

/// The side an emoji is drawn at once, in pixels, and then scaled from.
const EMOJI_PIXELS: f32 = 96.0;

/// The last emoji in `typed`, so typing another one replaces the first. `None` when there is
/// none, as in a word.
pub(crate) fn emoji_in(typed: &str) -> Option<&str> {
    rune_unicode::graphemes(typed)
        .filter(|g| is_emoji(g))
        .last()
}

/// How one agent shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Face {
    /// Its logo, by the key [`logos`] knows it by.
    pub logo: Option<&'static str>,
    /// Its emoji, when it has no logo or the user picked one over it.
    pub emoji: Option<String>,
    /// What settings call it.
    pub name: String,
}

thread_local! {
    /// Each emoji's picture, drawn once. `None`: no font here has it.
    static DRAWN: RefCell<HashMap<String, Option<Pixels>>> = RefCell::default();
}

/// `emoji` as a square picture, drawn with the system's emoji font: a pill in a note's text can
/// show a picture and nothing else.
fn emoji_pixels(emoji: &str) -> Option<Pixels> {
    DRAWN.with_borrow_mut(|drawn| {
        drawn
            .entry(emoji.to_owned())
            .or_insert_with(|| draw(emoji))
            .clone()
    })
}

fn draw(emoji: &str) -> Option<Pixels> {
    let mut system = TextSystem::for_child_surface();
    let mut quads = Vec::new();
    let style = TextStyle::new(EMOJI_PIXELS, 400.0);
    system.glyphs(emoji, style, 1.0, [0.0, 0.0], &mut quads);
    let glyph = quads.iter().find(|q| q.color != 0)?;
    let (w, h, rgba) = system.color_glyph_opt(glyph.color)?.to_rgba()?;
    let (w, h, rgba) = squared(w as usize, h as usize, &rgba)?;
    Some(Pixels::from_rgba(w, h, rgba))
}

/// The drawn part of a picture, in the middle of a clear square that just holds it.
fn squared(w: usize, h: usize, rgba: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let inked = |x: usize, y: usize| rgba.get((y * w + x) * 4 + 3).is_some_and(|a| *a > 0);
    let left = (0..w).find(|&x| (0..h).any(|y| inked(x, y)))?;
    let right = (0..w).rfind(|&x| (0..h).any(|y| inked(x, y)))? + 1;
    let top = (0..h).find(|&y| (0..w).any(|x| inked(x, y)))?;
    let bottom = (0..h).rfind(|&y| (0..w).any(|x| inked(x, y)))? + 1;
    let side = (right - left).max(bottom - top);
    let (dx, dy) = ((side - (right - left)) / 2, (side - (bottom - top)) / 2);
    let mut out = vec![0; side * side * 4];
    for y in top..bottom {
        let from = (y * w + left) * 4;
        let to = ((y - top + dy) * side + dx) * 4;
        let n = (right - left) * 4;
        out[to..to + n].copy_from_slice(&rgba[from..from + n]);
    }
    let side = u32::try_from(side).ok()?;
    Some((side, side, out))
}

impl Face {
    /// Whether it has a picture of its own, a logo or an emoji.
    pub fn known(&self) -> bool {
        self.logo.is_some() || self.emoji.is_some()
    }

    fn pixels(&self, size: f32, dark: bool) -> Option<Pixels> {
        match (&self.emoji, self.logo) {
            (Some(emoji), _) => emoji_pixels(emoji),
            (None, Some(logo)) => logos::pixels(logo, size, dark),
            (None, None) => None,
        }
    }

    /// The face, `size` points square, beside a name or words that say who it is.
    pub fn picture(&self, size: f32, dark: bool) -> El {
        let emoji = self.emoji.as_deref();
        let own = match self.pixels(size, dark) {
            Some(px) => Some(el().w(size).h(size).pixels_fit(&px, rune::SurfaceFit::Fit)),
            None => emoji.map(|e| glyph(e, size, Color::BLACK)),
        };
        own.unwrap_or_else(|| glyph(crate::ask::MARK, size, crate::ask::block::accent(dark)))
            .a11y_hidden()
    }

    /// The face standing in for the name on the page, `size` points square at `look`'s zoom: the
    /// name is its label and its tooltip. One with no picture of its own shows the name too.
    pub fn badge(&self, size: f32, look: &Look) -> El {
        let mut badge = row()
            .gap(look.z(5.0))
            .center_y()
            .role("img")
            .label(self.name.clone())
            .child(self.picture(look.z(size), look.dark));
        if self.known() {
            badge = badge.help(self.name.clone());
        } else {
            badge = badge.child(
                text(self.name.clone())
                    .font(look.font(NAME))
                    .color(look.secondary)
                    .a11y_hidden(),
            );
        }
        badge
    }

    /// The face in place of a pill in a note's text set at `font` points, with `label` for a
    /// screen reader. `None` when it has no picture, and the pill shows its own text.
    pub fn inline(&self, font: f32, dark: bool, label: &str) -> Option<InlineImage> {
        let size = (font * 1.12).round();
        let px = self.pixels(size, dark)?;
        // Sits on the text as a capital does, reaching as far above it as below.
        let descent = ((size - font * 0.72) / 2.0).max(0.0);
        Some(
            InlineImage::new(px, size, size - descent, descent)
                .label(label)
                .help(self.name.clone()),
        )
    }
}

fn glyph(s: &str, size: f32, color: Color) -> El {
    row().w(size).h(size).min_w(size).center().child(
        text(s.to_owned())
            .font(TextStyle::new((size * 0.85).round(), 400.0).lh(size))
            .color(color),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_emoji_typed_is_the_one_kept() {
        assert_eq!(emoji_in("🤖🦊"), Some("🦊"));
        assert_eq!(emoji_in("  🦊 "), Some("🦊"));
        // One picture made of several characters stays whole.
        assert_eq!(emoji_in("👩🏽‍🚀"), Some("👩🏽‍🚀"));
        assert_eq!(emoji_in("❤️"), Some("❤️"));
        assert_eq!(emoji_in("fox 1 ©"), None);
        assert_eq!(emoji_in(""), None);
    }

    #[test]
    fn every_offered_emoji_is_one_emoji() {
        for e in EMOJI {
            assert_eq!(emoji_in(e), Some(e));
        }
    }

    #[test]
    fn a_picture_is_cut_to_what_is_drawn_and_centred() {
        // Two pixels high and one wide, in the corner of a 3 by 4 picture.
        let mut rgba = vec![0; 3 * 4 * 4];
        for y in 0..2 {
            rgba[y * 3 * 4..][..4].copy_from_slice(&[9, 9, 9, 255]);
        }
        let (w, h, out) = squared(3, 4, &rgba).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(out.iter().filter(|b| **b == 255).count(), 2);
        assert!(squared(3, 4, &[0; 48]).is_none());
    }

    #[test]
    fn an_agent_with_neither_logo_nor_emoji_keeps_the_pills_text() {
        let gone = Face {
            logo: None,
            emoji: None,
            name: "Gone".into(),
        };
        assert!(!gone.known());
        assert!(gone.inline(16.0, false, "Gone").is_none());
        let codex = Face {
            logo: Some(mm_settings::presets::CODEX_ID),
            ..gone
        };
        assert!(codex.known());
        assert!(codex.inline(16.0, true, "Codex").is_some());
    }
}
