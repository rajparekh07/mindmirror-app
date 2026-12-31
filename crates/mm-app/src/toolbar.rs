//! The note's toolbar, in the page's bar, as Apple Notes on macOS 26: rounded glass capsules that
//! hold the formatting buttons (Aa, checklist, table, attach) and, at the far end, the note's
//! other buttons.
//!
//! The glass is drawn by Rune inside the window: a blur of what's under the capsule
//! (`El::backdrop_blur`, the same on every platform and in headless renders), a translucent tint,
//! a top-lit rim and a soft shadow. It is not AppKit's Liquid Glass: Rune's
//! `SystemMaterial::Glass` (`NSGlassEffectView`) blurs what is behind the *window*, not the note
//! under the bar, so it can't make an in-window toolbar. There is no refraction either; Rune has no
//! lens effect for UI.
//!
//! Other buttons join through [`shell::Bar`](crate::shell::Bar)'s slots: `share` goes in the
//! trailing capsule beside History, and `search` gets a round capsule of its own at the end, as in
//! Notes. [`button`] and [`capsule`] draw them the same way.

use rune::color::oklch;
use rune::{BackdropBlur, Color, El, Icon, Shadow, TextStyle, Tx, el, icon, row, text};

use crate::shell::Chrome;

/// The capsules' height, and their buttons'.
pub const CAPSULE_H: f32 = 36.0;
pub const BUTTON_W: f32 = 34.0;
pub const BUTTON_H: f32 = 30.0;
/// The space between two capsules.
pub const CAPSULE_GAP: f32 = 10.0;

const AA: TextStyle = TextStyle::new(16.0, 400.0).lh(20.0);

/// Checklist: a ticked circle over an open one, each with its line.
static CHECKLIST_ICON: Icon = Icon {
    name: "mm-checklist",
    view: 16.0,
    body: r#"<circle cx="3.75" cy="4.5" r="2.25" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M2.75 4.5L3.55 5.3L4.95 3.75" stroke="currentColor" stroke-width="1.1" stroke-linecap="round" stroke-linejoin="round" fill="none"/><circle cx="3.75" cy="11.5" r="2.25" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 4.5H14M8 11.5H14" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};
/// Table: a grid with a heavier header row.
static TABLE_ICON: Icon = Icon {
    name: "mm-table",
    view: 16.0,
    body: r#"<rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M1.75 6.25H14.25M1.75 9.75H14.25M8 6.25V13.25" stroke="currentColor" stroke-width="1.2"/>"#,
};
/// Attach: a paper clip.
static ATTACH_ICON: Icon = Icon {
    name: "mm-attach",
    view: 16.0,
    body: r#"<path d="M13 7.6L8.1 12.5A3.1 3.1 0 0 1 3.7 8.1L8.9 2.9A2.05 2.05 0 0 1 11.8 5.8L6.7 10.9A1 1 0 0 1 5.3 9.5L9.9 4.9" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// What the formatting buttons do. `main` passes them in, as with [`crate::shell::Actions`].
pub struct Tools<S> {
    /// Aa: the text styles menu, hanging from the button (key [`FORMAT_KEY`]).
    pub format: fn(&mut S, &mut Tx),
    /// Checklist (⇧⌘L).
    pub checklist: fn(&mut S, &mut Tx),
    /// Insert a table ([`crate::desktop::table_keys`]).
    pub table: fn(&mut S, &mut Tx),
    /// Attach a file or an image, from a file dialog.
    pub attach: fn(&mut S, &mut Tx),
}

/// The Aa button's key, where its menu hangs.
pub const FORMAT_KEY: &str = "format-text";

/// The glass's colours for one appearance.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub tint: Color,
    pub rim_top: Color,
    pub rim_bottom: Color,
    pub shine: Color,
    pub shadow: Color,
    pub icon: Color,
    /// The dark appearance's glass.
    pub dark: bool,
    /// Reduce Transparency or Increase Contrast is on: the capsules are solid, with no blur.
    pub solid: bool,
    /// Increase Contrast is on: the solid capsules get a stronger edge.
    pub contrast: bool,
}

impl Glass {
    /// The glass for this appearance and the system's display settings: solid with Reduce
    /// Transparency or Increase Contrast on.
    pub fn with_system(dark: bool, reduced_transparency: bool, increased_contrast: bool) -> Glass {
        Glass {
            solid: reduced_transparency || increased_contrast,
            contrast: increased_contrast,
            ..Glass::new(dark)
        }
    }

    pub fn new(dark: bool) -> Glass {
        if dark {
            Glass {
                tint: oklch(0.33, 0.003, 265.0).alpha(0.62),
                rim_top: oklch(1.0, 0.0, 0.0).alpha(0.24),
                rim_bottom: oklch(1.0, 0.0, 0.0).alpha(0.06),
                shine: oklch(1.0, 0.0, 0.0).alpha(0.08),
                shadow: oklch(0.0, 0.0, 0.0).alpha(0.45),
                icon: oklch(0.9, 0.0, 0.0),
                dark: true,
                solid: false,
                contrast: false,
            }
        } else {
            Glass {
                tint: oklch(1.0, 0.0, 0.0).alpha(0.62),
                rim_top: oklch(1.0, 0.0, 0.0).alpha(0.95),
                rim_bottom: oklch(0.0, 0.0, 0.0).alpha(0.07),
                shine: oklch(1.0, 0.0, 0.0).alpha(0.8),
                shadow: oklch(0.0, 0.0, 0.0).alpha(0.12),
                icon: oklch(0.35, 0.0, 0.0),
                dark: false,
                solid: false,
                contrast: false,
            }
        }
    }
}

/// A glass capsule holding `buttons` side by side. With [`Glass::solid`], a solid capsule with
/// a plain edge instead, since Rune draws no blur under Reduce Transparency and the page would
/// show through the tint.
pub fn capsule(g: &Glass, key: &'static str, label: &'static str, buttons: Vec<El>) -> El {
    let out = row()
        .key(key)
        .role("toolbar")
        .label(label)
        .h(CAPSULE_H)
        .px(3.0)
        .gap(1.0)
        .center_y()
        .radius(CAPSULE_H / 2.0);
    let out = if g.solid {
        let edge = match (g.contrast, g.dark) {
            (true, true) => g.icon.alpha(0.75),
            (true, false) => g.icon.alpha(0.6),
            (false, true) => g.icon.alpha(0.22),
            (false, false) => g.icon.alpha(0.16),
        };
        out.fill(g.tint.alpha(1.0))
            .border(if g.contrast { 1.5 } else { 1.0 }, edge)
    } else {
        out.backdrop_blur(BackdropBlur::new(14.0).saturate(1.8))
            .fill(g.tint)
            .border_gradient(1.0, g.rim_top, g.rim_bottom)
    };
    out
        // A soft shadow under the capsule, and a thin shine under its top edge.
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 10.0,
            spread: 0.0,
            color: g.shadow,
            inset: false,
        })
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: g.shine,
            inset: true,
        })
        .children(buttons)
}

/// A button for a capsule: `glyph` (or `face` when given) at Notes' size.
#[allow(clippy::too_many_arguments)]
pub fn button<S: 'static>(
    c: &Chrome,
    g: &Glass,
    key: &'static str,
    label: &'static str,
    keys: Option<&'static str>,
    face: El,
    f: fn(&mut S, &mut Tx),
) -> El {
    let keys = keys.map(crate::desktop::words);
    let help = match &keys {
        Some(k) => format!("{label} ({k})"),
        None => label.to_owned(),
    };
    let mut b = el()
        .key(key)
        .role("button")
        .label(label)
        .help(help)
        .focusable(true)
        .size(BUTTON_W, BUTTON_H)
        .center()
        .radius(BUTTON_H / 2.0)
        .hover(c.hover)
        .press(c.press)
        .on_press(f)
        .child(face.color(g.icon).a11y_hidden());
    if let Some(k) = keys {
        b = b.shortcut_hint(k);
    }
    b
}

/// An icon face for [`button`].
pub fn glyph(i: &'static Icon) -> El {
    icon(i, 18.0)
}

/// The formatting capsule's width with all four buttons.
pub const FULL_W: f32 = 4.0 * BUTTON_W + 3.0 + 6.0;

/// The formatting capsule: Aa, checklist, table and attach. `compact` (a narrow window) keeps
/// Aa alone, and Aa's menu takes the other three.
pub fn format_capsule<S: 'static>(c: &Chrome, g: &Glass, t: &Tools<S>, compact: bool) -> El {
    let mut buttons = vec![
        button(
            c,
            g,
            FORMAT_KEY,
            "Text styles",
            None,
            text("Aa").font(AA),
            t.format,
        ),
        button(
            c,
            g,
            "format-checklist",
            "Checklist",
            Some("⇧⌘L"),
            glyph(&CHECKLIST_ICON),
            t.checklist,
        ),
        button(
            c,
            g,
            "format-table",
            "Table",
            Some(crate::desktop::table_tip()),
            glyph(&TABLE_ICON),
            t.table,
        ),
        button(
            c,
            g,
            "format-attach",
            "Attach file",
            None,
            glyph(&ATTACH_ICON),
            t.attach,
        ),
    ];
    if compact {
        buttons.truncate(1);
    }
    capsule(g, "format-tools", "Format", buttons)
}
