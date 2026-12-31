//! The settings page as elements: the window it fills, with its bar and the page that's open, the
//! first page, and what every page is made of (cards, buttons, headings).

use rune::color::oklch;
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, row, text};

use super::actions::{back, keys};
use super::wording::{shown_name, shown_path, tilde};
use super::{icloud, icons, pages};
use crate::State;
use crate::shell::{BAR_H, Chrome};

pub(super) const TITLE: TextStyle = TextStyle::new(13.0, 700.0).lh(17.0);
pub(super) const HEADING: TextStyle = TextStyle::new(15.0, 700.0).lh(20.0);
pub(super) const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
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

pub(super) fn group(c: &Chrome) -> El {
    // White cards on the window's grey, as macOS Settings groups its rows.
    col()
        .w_full()
        .radius(10.0)
        .fill(c.page)
        .border(1.0, c.separator)
}

pub(super) fn button(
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

pub(super) fn section(title: &str, caption: &str, c: &Chrome) -> El {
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

pub(super) fn hairline(c: &Chrome) -> El {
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

/// The settings page, in place of the note list and the page: the lists, or one agent's page.
pub fn view(s: &State, c: &Chrome, dark: bool, leading: f32) -> El {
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
        .pl(crate::shell::bar_start(leading, 16.0))
        .pr(16.0)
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
    col()
        .key("settings")
        .role("dialog")
        .label("Settings")
        .w_full()
        .h_full()
        .fill(c.sidebar)
        .on_key_preview(keys)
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

/// The first page: the agents, the notes folder and iCloud.
fn first(s: &State, c: &Chrome, dark: bool) -> El {
    let mut body = page_body()
        .child(pages::lists(s, c, dark))
        .child(folder(s, c));
    if let Some(sync) = icloud::view(s, c, dark) {
        body = body.child(sync);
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
