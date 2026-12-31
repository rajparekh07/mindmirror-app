//! Settings as elements: the panel over the note, with its bar and the page that's open, the first
//! page, and what every page is made of (cards, buttons, headings).

use rune::color::oklch;
use rune::{
    Color, El, FileDialogOptions, ScrollSpec, Shadow, TextStyle, Transition, Tx, col, el, row, text,
};

use super::actions::{back, keys};
use super::wording::{shown_name, shown_path, tilde};
use super::{icloud, icons, pages};
use crate::State;
use crate::shell::{BAR_H, Chrome};
use crate::updates;

pub(super) const TITLE: TextStyle = TextStyle::new(13.0, 700.0).lh(17.0);
pub(super) const HEADING: TextStyle = TextStyle::new(15.0, 700.0).lh(20.0);
pub(crate) const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
pub(super) const SMALL: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
pub(super) const LABEL: TextStyle = TextStyle::new(13.0, 400.0).lh(17.0);
pub(super) const BUTTON: TextStyle = TextStyle::new(13.0, 500.0).lh(17.0);
/// The labels' column in the agent's fields.
pub(super) const LABEL_W: f32 = 104.0;

pub(crate) fn danger(dark: bool) -> Color {
    if dark {
        oklch(0.72, 0.16, 25.0)
    } else {
        oklch(0.55, 0.19, 25.0)
    }
}

pub(crate) fn group(c: &Chrome) -> El {
    // White cards on the window's grey, as macOS Settings groups its rows.
    col()
        .w_full()
        .radius(10.0)
        .fill(c.page)
        .border(1.0, c.separator)
}

pub(crate) fn button(
    c: &Chrome,
    key: impl Into<String>,
    label: &str,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button_in(c, key, label, c.text, f)
}

/// A button whose label is in `color`.
pub(super) fn button_in(
    c: &Chrome,
    key: impl Into<String>,
    label: &str,
    color: Color,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .px(12.0)
        .py(4.0)
        .radius(6.0)
        .fill(c.page)
        .border(1.0, c.separator)
        .hover(c.hover)
        .press(c.press)
        .on_press(move |s: &mut State, tx: &mut Tx| f(s, tx))
        .child(text(label.to_owned()).font(BUTTON).color(color))
}

pub(crate) fn section(title: &str, caption: &str, c: &Chrome) -> El {
    col()
        .gap(2.0)
        .px(4.0)
        .child(
            text(title.to_owned())
                .font(HEADING)
                .color(c.text)
                .role("heading"),
        )
        .child(
            text(caption.to_owned())
                .font(SMALL)
                .color(c.secondary)
                .wrap(),
        )
}

pub(crate) fn hairline(c: &Chrome) -> El {
    el().w_full().h(1.0).fill(c.separator)
}

fn folder(s: &State, c: &Chrome) -> El {
    let p = &s.prefs;
    let shown = p
        .env_folder
        .clone()
        .or_else(|| p.settings().notes_folder.clone())
        .or_else(mm_store::default_root);
    let path = shown
        .as_deref()
        .map(|f| shown_path(f, p.home.as_deref()))
        .unwrap_or_else(|| "No home folder".into());
    let mut line = row()
        .key("folder-row")
        .w_full()
        .px(14.0)
        .py(11.0)
        .gap(8.0)
        .center_y()
        .child(
            text(path)
                .key("folder-path")
                .font(BODY)
                .color(c.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if p.env_folder.is_none() {
        line = line.child(button(c, "choose-folder", "Choose…", |_, tx| {
            let options = FileDialogOptions {
                title: "Choose the notes folder".into(),
                ..Default::default()
            };
            tx.open_folder(options, |s: &mut State, result, _| match result {
                Ok(Some(path)) => s.set_notes_folder(Some(path)),
                Ok(None) => {}
                Err(e) => s.prefs.problem = Some(format!("Couldn't show the folder picker: {e}.")),
            });
        }));
        if p.settings().notes_folder.is_some() {
            line = line.child(button(c, "default-folder", "Use Default", |s, _| {
                s.set_notes_folder(None)
            }));
        }
    }
    let mut out = col()
        .key("folder-section")
        .w_full()
        .gap(10.0)
        .child(section(
            "Notes Folder",
            "Each note is a Markdown file in this folder. Agents work in it too.",
            c,
        ))
        .child(group(c).child(line));
    if p.env_folder.is_some() {
        out = out.child(
            text("MINDMIRROR_NOTES is set, so this launch uses that folder.")
                .key("folder-env")
                .font(SMALL)
                .color(c.secondary)
                .wrap()
                .px(4.0),
        );
    }
    out
}

/// The window the panel opens in.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub w: f32,
    pub h: f32,
    /// What the window's own buttons take of its top left corner.
    pub leading: f32,
    /// What they take of its top right corner, as GNOME's close button does; 0 on a Mac.
    pub trailing: f32,
    /// Increase Contrast is on.
    pub contrast: bool,
}

const PANEL_W: f32 = 680.0;
const PANEL_H: f32 = 720.0;
/// What shows of the note around the panel, at least. In a window with less room than
/// [`SMALL_W`] or [`SMALL_H`] the panel fills it.
const MARGIN: f32 = 28.0;
const SMALL_W: f32 = 600.0;
const SMALL_H: f32 = 420.0;

/// Where the panel goes in `room`: x, y, width and height. It's the same for every page, so
/// nothing jumps from one to the next.
pub(super) fn panel_rect(room: Room) -> [f32; 4] {
    if room.w < SMALL_W || room.h < SMALL_H {
        return [0.0, 0.0, room.w, room.h];
    }
    let (w, h) = (
        PANEL_W.min(room.w - 2.0 * MARGIN),
        PANEL_H.min(room.h - 2.0 * MARGIN),
    );
    let mid = |all: f32, part: f32| ((all - part) / 2.0).round();
    [mid(room.w, w), mid(room.h, h), w, h]
}

/// Settings over the note: the dimmed window, which closes it when it's pressed, and the panel in
/// the middle.
pub fn view(s: &State, c: &Chrome, dark: bool, room: Room) -> Vec<El> {
    let dim = el()
        .key("settings-dim")
        .absolute(0.0, 0.0)
        .w(room.w)
        .h(room.h)
        .a11y_hidden()
        .fill(Color::BLACK.alpha(if dark { 0.42 } else { 0.28 }))
        .transition(Transition::opacity());
    // Dragging the top of the window still moves it. A click there closes, as anywhere else.
    let strip = el()
        .key("settings-strip")
        .absolute(0.0, 0.0)
        .w(room.w)
        .h(BAR_H)
        .a11y_hidden()
        .window_drag_thresholded()
        .on_press(|s: &mut State, _: &mut Tx| s.close_settings())
        .modal_exempt(true);
    vec![dim, strip, panel(s, c, dark, room)]
}

/// The panel: the lists, or one agent's page.
fn panel(s: &State, c: &Chrome, dark: bool, room: Room) -> El {
    let [x, y, w, h] = panel_rect(room);
    let fills = x == 0.0;
    let p = &s.prefs;
    let agent = p.selected.as_deref().and_then(|id| p.settings().agent(id));
    let (title, scroll, body) = match agent {
        _ if p.adding => (
            "Custom Agent".to_owned(),
            "custom-scroll",
            page_body().child(pages::custom_page(s, c, dark)),
        ),
        Some(a) => (
            shown_name(a.display_name()),
            "agent-scroll",
            page_body().child(pages::agent_page(s, c, dark, a)),
        ),
        None => ("Settings".to_owned(), "settings-scroll", first(s, c, dark)),
    };
    let mut start = row()
        .key("settings-nav")
        .grow(1.0)
        .min_w(0.0)
        .flex_basis(0.0);
    if scroll != "settings-scroll" {
        start = start.child(
            row()
                .key("settings-back")
                .role("button")
                .label("Back to Settings")
                .focusable(true)
                .press_on_return()
                .pl(4.0)
                .pr(8.0)
                .py(4.0)
                .gap(3.0)
                .radius(6.0)
                .center_y()
                .hover(c.hover)
                .press(c.press)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    back(s, tx);
                })
                .child(rune::icon(&icons::BACK, 14.0).color(c.text).a11y_hidden())
                .child(text("Settings").font(BUTTON).color(c.text)),
        );
    }
    let bar = row()
        .key("settings-bar")
        .h(BAR_H)
        .w_full()
        .pl(match fills {
            true => crate::shell::bar_start(room.leading, 16.0),
            false => 16.0,
        })
        .pr(match fills {
            true => crate::shell::bar_end(room.trailing, 16.0),
            false => 16.0,
        })
        .gap(12.0)
        .center_y()
        .window_drag()
        .child(start)
        .child(
            text(title)
                .key("settings-title")
                .font(TITLE)
                .color(c.text)
                .role("heading")
                .truncate(),
        )
        .child(
            row()
                .key("settings-actions")
                .grow(1.0)
                .flex_basis(0.0)
                .justify_end()
                .child(button(c, "settings-done", "Done", |s, _| {
                    s.close_settings()
                })),
        );
    let mut panel = col()
        .key("settings")
        .role("dialog")
        .label("Settings")
        .absolute(x, y)
        .w(w)
        .h(h)
        .fill(c.sidebar)
        .modal(true, State::close_settings)
        .on_key_preview(keys)
        .transition(Transition::opacity());
    if !fills {
        panel = panel
            .radius(14.0)
            .border(1.0, c.text.alpha(if room.contrast { 0.6 } else { 0.14 }))
            .box_shadow(Shadow {
                x: 0.0,
                y: 12.0,
                blur: 40.0,
                spread: 0.0,
                color: Color::BLACK.alpha(if dark { 0.5 } else { 0.22 }),
                inset: false,
            });
    }
    panel
        .child(bar.border_sides([0.0, 0.0, 1.0, 0.0], c.separator))
        .child(
            col()
                .key(scroll)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .items_center()
                .child(body)
                .scroll(ScrollSpec::default()),
        )
        .children(updates::line(&s.updates, c, updates::Place::Panel))
}

/// The column a settings page's content goes in.
fn page_body() -> El {
    col()
        .key("settings-body")
        .w_full()
        .max_w(620.0)
        .px(32.0)
        .pt(20.0)
        .pb(32.0)
        .gap(28.0)
}

/// The first page: the agents, the notes folder, iCloud and updates.
fn first(s: &State, c: &Chrome, dark: bool) -> El {
    let mut body = page_body()
        .child(pages::lists(s, c, dark))
        .child(folder(s, c));
    if let Some(sync) = icloud::view(s, c, dark) {
        body = body.child(sync);
    }
    if let Some(updates) = updates::section(s, c, dark) {
        body = body.child(updates);
    }
    let mut foot = col().key("settings-foot").gap(4.0).px(4.0);
    if let Some(problem) = &s.prefs.problem {
        foot = foot.child(
            text(problem.clone())
                .key("settings-problem")
                .role("status")
                .font(SMALL)
                .color(danger(dark))
                .wrap(),
        );
    }
    if let Some(problem) = &s.asks.rules.problem {
        foot = foot.child(
            text(format!(
                "The Always allow rules can't be used right now: {problem}."
            ))
            .key("rules-problem")
            .role("status")
            .font(SMALL)
            .color(danger(dark))
            .wrap(),
        );
    }
    let saved_in = match s.prefs.file.path() {
        Some(p) => format!("Saved in {}", tilde(p)),
        None => "Not saved: this window keeps settings in memory.".into(),
    };
    foot = foot.child(
        text(saved_in)
            .key("settings-file")
            .font(SMALL)
            .color(c.secondary)
            .wrap(),
    );
    body.child(foot)
}
