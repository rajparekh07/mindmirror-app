//! How an answer block looks: a faint tinted card under the ask line with the agent's name,
//! the answer in the note's own formats, and a few quiet actions. A permission request shows as a
//! small card inside the block: what the agent wants to do, the file or command, and Allow once,
//! Always allow and Deny.
//!
//! The block's own actions are icons, as Notes' toolbar is: a ✓ to keep the answer, with a small
//! ⌄ beside it (or a right-click on the ✓) for the auto-allow menu, a ✕ to discard it, and the
//! fold icon at the row's far end. Each has a tooltip and an accessible name. The menu holds Keep,
//! Always Keep Answers from {agent}, Let {agent} Edit Notes Without Asking (only for a notes
//! folder an Always rule may cover; mindmirror's own files still ask), and Agent Settings…, where
//! both rules are listed with Forget. Stop, Try again and sign-in keep their words: they are rare
//! and an icon wouldn't say enough.

use rune::color::oklch;
use rune::{
    Color, El, Icon, PillStyle, PopupAnchor, PopupItem, PopupMenu, RichStyle, TextStyle, Tx, col,
    el, icon, row, text, text_input,
};

use super::permit::{DETAIL_LINES, DETAIL_MAX, card_text, is_long, kind_action, kind_plural};
use super::{Answer, Asks, Choice, PermissionAsk, Status};
use crate::editor::{BODY, Editor, Look, checkbox, heading_spans, table_view, task_state};
use crate::faces::Face;

/// The agent's name and the small labels: 12 pt, a little bold.
/// The side of the logo or emoji on an answer and in the history, in points.
pub(crate) const FACE: f32 = 16.0;
const SMALL: TextStyle = TextStyle::new(12.0, 600.0);
/// Notes and error details: 12 pt regular.
const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(17.0);

/// Lets a block's buttons reach the answers and the note in the app's state.
pub type Access<S> = fn(&mut S) -> (&mut Asks, &mut Editor);

/// Right-click anywhere on answer `id`'s block (its text and inline cards too): opens the agent
/// window for that answer at the point.
pub type Menu<S> = fn(&mut S, &str, rune::PointerPress, &mut rune::Tx);

/// Opens the settings page at answer `id`'s agent (the ✓ menu's Agent Settings…).
pub type OpenSettings<S> = fn(&mut S, &str, &mut Tx);

/// A check mark: Keep.
pub static CHECK_ICON: Icon = Icon {
    name: "mm-check",
    view: 16.0,
    body: r#"<path d="M3.25 8.5L6.5 11.75L12.75 4.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
/// A cross: Discard.
pub static CROSS_ICON: Icon = Icon {
    name: "mm-cross",
    view: 16.0,
    body: r#"<path d="M4.25 4.25L11.75 11.75M11.75 4.25L4.25 11.75" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/>"#,
};
/// A small chevron: the ✓'s menu.
pub static MENU_ICON: Icon = Icon {
    name: "mm-chevron-small",
    view: 16.0,
    body: r#"<path d="M5 6.75L8 9.75L11 6.75" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
/// Two chevrons closing on a line: Fold.
pub static FOLD_ICON: Icon = Icon {
    name: "mm-fold",
    view: 16.0,
    body: r#"<path d="M5 2.75L8 5.5L11 2.75M5 13.25L8 10.5L11 13.25" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M3 8H13" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};
/// Two chevrons opening from a line: Unfold.
pub static UNFOLD_ICON: Icon = Icon {
    name: "mm-unfold",
    view: 16.0,
    body: r#"<path d="M5 5.25L8 2.5L11 5.25M5 10.75L8 13.5L11 10.75" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M3 8H13" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

/// A pencil: change this card with an agent.
pub static EDIT_ICON: Icon = Icon {
    name: "mm-pencil",
    view: 16.0,
    body: r#"<path d="M3.25 12.75L3.9 9.95L10.6 3.25A1.35 1.35 0 0 1 12.5 3.25L12.75 3.5A1.35 1.35 0 0 1 12.75 5.4L6.05 12.1L3.25 12.75ZM9.4 4.45L11.55 6.6" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

/// The ✓ menu's items.
pub const MENU_KEEP: &str = "keep";
pub const MENU_ALWAYS_KEEP: &str = "always-keep";
pub const MENU_EDIT_NOTES: &str = "edit-notes";
pub const MENU_SETTINGS: &str = "agent-settings";

/// The agent's colour: a quiet blue for the ✦ mark and the block's tint.
pub fn accent(dark: bool) -> Color {
    if dark {
        oklch(0.72, 0.12, 265.0)
    } else {
        oklch(0.55, 0.16, 265.0)
    }
}

/// The ✦ anchor: the agent's colour, no chip behind it.
pub fn mark_style(dark: bool) -> PillStyle {
    PillStyle::new().fg(accent(dark)).bg(Color::TRANSPARENT)
}

/// A small bordered text button, as on an answer block and in the History view. Its label is
/// set at `look`'s zoom.
pub(crate) fn button<S: 'static>(
    key: String,
    label: impl Into<String>,
    look: &Look,
    f: impl Fn(&mut S) + 'static,
) -> El {
    let label: String = label.into();
    let (fill, edge) = if look.dark {
        (
            oklch(1.0, 0.0, 0.0).alpha(0.08),
            oklch(1.0, 0.0, 0.0).alpha(0.12),
        )
    } else {
        (
            oklch(1.0, 0.0, 0.0).alpha(0.85),
            oklch(0.0, 0.0, 0.0).alpha(0.10),
        )
    };
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .px(10.0)
        .py(4.0)
        .radius(6.0)
        .fill(fill)
        .border(1.0, edge)
        .child(text(label).font(look.font(SMALL)).color(look.text))
        .on_press(f)
}

/// The hover and press fills of a quiet icon button.
fn icon_fills(look: &Look) -> (Color, Color) {
    if look.dark {
        (
            oklch(1.0, 0.0, 0.0).alpha(0.10),
            oklch(1.0, 0.0, 0.0).alpha(0.16),
        )
    } else {
        (
            oklch(0.0, 0.0, 0.0).alpha(0.06),
            oklch(0.0, 0.0, 0.0).alpha(0.11),
        )
    }
}

/// A quiet icon button: no fill until hovered, a tooltip and an accessible name. `tip` is the
/// tooltip; `label` what VoiceOver reads.
pub(crate) fn icon_button<S: 'static>(
    key: String,
    label: impl Into<String>,
    tip: impl Into<String>,
    glyph: &'static Icon,
    look: &Look,
    f: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    icon_button_in(look.secondary, key, label, tip, glyph, look, f)
}

/// [`icon_button`] with its icon in `color`.
pub(crate) fn icon_button_in<S: 'static>(
    color: Color,
    key: String,
    label: impl Into<String>,
    tip: impl Into<String>,
    glyph: &'static Icon,
    look: &Look,
    f: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let (hover, press) = icon_fills(look);
    el().key(key)
        .role("button")
        .label(label.into())
        .help(tip.into())
        .focusable(true)
        .press_on_return()
        .size(28.0, 24.0)
        .center()
        .radius(6.0)
        .hover(hover)
        .press(press)
        .on_press(f)
        .child(icon(glyph, 15.0).color(color).a11y_hidden())
}

/// The ✓ menu for answer `id`, read from the rules as they are now.
pub fn keep_menu(asks: &Asks, id: &str) -> PopupMenu {
    // Settings' name for the agent: these items grant it rules.
    let agent = asks.settings_name_of(id);
    let state = asks.keep_menu(id);
    let can_keep = asks.answers.get(id).is_some_and(Answer::can_keep);
    let mut menu = PopupMenu::new()
        .item(PopupItem::new(MENU_KEEP, "Keep").enabled(can_keep))
        .separator()
        .item(
            PopupItem::new(
                MENU_ALWAYS_KEEP,
                format!("Always Keep Answers from {agent}"),
            )
            .checked(state.keep_answers),
        );
    if let Some(on) = state.edit_notes {
        menu = menu.item(
            PopupItem::new(
                MENU_EDIT_NOTES,
                format!("Let {agent} Edit Notes Without Asking"),
            )
            .checked(on),
        );
    }
    menu.separator()
        .item(PopupItem::new(MENU_SETTINGS, "Agent Settings…"))
}

/// What the ✓ menu does with the item picked. Always Keep turned on keeps this answer too, as
/// the ✓ it hangs off would.
pub fn pick_keep_menu<S: 'static>(
    s: &mut S,
    id: &str,
    picked: Option<&str>,
    tx: &mut Tx,
    access: Access<S>,
    keep: fn(&mut S, &str),
    settings: OpenSettings<S>,
) {
    match picked {
        Some(MENU_KEEP) => keep(s, id),
        Some(MENU_ALWAYS_KEEP) => {
            let asks = access(s).0;
            let on = !asks.keep_menu(id).keep_answers;
            asks.set_keep_answers(id, on);
            if on && asks.answers.get(id).is_some_and(Answer::can_keep) {
                keep(s, id);
            }
        }
        Some(MENU_EDIT_NOTES) => {
            let asks = access(s).0;
            if let Some(on) = asks.keep_menu(id).edit_notes {
                asks.set_edit_notes(id, !on);
            }
        }
        Some(MENU_SETTINGS) => settings(s, id, tx),
        _ => {}
    }
}

fn open_keep_menu<S: 'static>(
    s: &mut S,
    id: &str,
    at: PopupAnchor,
    tx: &mut Tx,
    access: Access<S>,
    keep: fn(&mut S, &str),
    settings: OpenSettings<S>,
) {
    let menu = keep_menu(access(s).0, id);
    let id = id.to_owned();
    tx.popup_menu(menu, at, move |s: &mut S, picked, tx| {
        pick_keep_menu(s, &id, picked, tx, access, keep, settings)
    });
}

/// What Keep does for an answer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keeps {
    /// Writes its text into the note.
    Text,
    /// Puts its waiting cards into the note.
    Cards,
    /// Leaves the card it changed as it is.
    Change,
}

/// Keep: a ✓ and, joined to it, a ⌄ that opens the auto-allow menu. A right-click on the ✓
/// opens the same menu at the pointer.
#[allow(clippy::too_many_arguments)]
fn keep_control<S: 'static>(
    id: &str,
    keeps: Keeps,
    look: &Look,
    access: Access<S>,
    keep: fn(&mut S, &str),
    settings: OpenSettings<S>,
) -> El {
    let (hover, press) = icon_fills(look);
    let check = {
        let (pid, mid) = (id.to_owned(), id.to_owned());
        // An answer with cards puts in its cards and nothing else.
        let (label, help) = match keeps {
            Keeps::Cards => (
                "Insert all",
                "Insert all: put the answer's cards in the note",
            ),
            Keeps::Change => ("Keep", "Keep: leave the card as it is now"),
            Keeps::Text => ("Keep", "Keep: put the answer in the note"),
        };
        icon_button(
            format!("{id}/keep"),
            label,
            help,
            &CHECK_ICON,
            look,
            move |s: &mut S, _: &mut Tx| keep(s, &pid),
        )
        .on_secondary_press(move |s: &mut S, at, tx: &mut Tx| {
            open_keep_menu(s, &mid, at.into(), tx, access, keep, settings)
        })
    };
    let chevron = {
        let mid = id.to_owned();
        let key = format!("{id}/keep-menu");
        let anchor = key.clone();
        el().key(key)
            .role("button")
            .label("Keep options")
            .help("Keep options: always keep this agent's answers, and more")
            .focusable(true)
            .press_on_return()
            .size(16.0, 24.0)
            .center()
            .radius(6.0)
            .hover(hover)
            .press(press)
            .on_press(move |s: &mut S, tx: &mut Tx| {
                open_keep_menu(s, &mid, anchor.as_str().into(), tx, access, keep, settings)
            })
            .child(icon(&MENU_ICON, 12.0).color(look.secondary).a11y_hidden())
    };
    row()
        .key(format!("{id}/keep-control"))
        .role("group")
        .label("Keep")
        .items_center()
        .child(check)
        .child(chevron)
}

pub(crate) fn quiet(s: impl Into<String>, look: &Look) -> El {
    text(s.into())
        .font(look.font(NOTE))
        .color(look.secondary)
        .wrap()
}

/// The status beside the agent's logo.
pub(crate) fn status_text(a: &Answer) -> Option<&'static str> {
    if a.status.in_flight() && !a.permissions.is_empty() {
        return Some("Waiting for you");
    }
    match a.status {
        Status::Waiting => None,
        Status::Streaming => Some("Writing…"),
        Status::Stopped => Some("Stopped"),
        Status::Done if a.changed_card() => Some("Changed the card above"),
        Status::Done | Status::Failed { .. } => None,
    }
}

/// The block for answer `id`, placed under its ask line by the caller. `cards` are the agent's
/// inline cards for this answer, drawn under its text. `menu` runs on a right-click anywhere in
/// the block.
#[allow(clippy::too_many_arguments)]
pub fn answer_block<S: 'static>(
    id: &str,
    a: &Answer,
    face: &Face,
    look: &Look,
    access: Access<S>,
    cards: Vec<El>,
    keep: fn(&mut S, &str),
    menu: Menu<S>,
    settings: OpenSettings<S>,
) -> El {
    let tint = accent(look.dark);
    let agent = face.name.as_str();
    // The logo or emoji says whose answer it is, in place of the name.
    let badge = face.badge(FACE, look).key(format!("{id}/agent"));
    let status = status_text(a).map(|s| {
        text(s)
            .key(format!("{id}/status"))
            .font(look.font(NOTE))
            .color(look.secondary)
    });

    let (fold_label, fold_tip, fold_glyph) = if a.folded {
        ("Unfold", "Unfold: show the whole answer", &UNFOLD_ICON)
    } else {
        ("Fold", "Fold: shrink the answer to one line", &FOLD_ICON)
    };
    let fold = {
        let id = id.to_owned();
        icon_button(
            format!("{id}/fold"),
            fold_label,
            fold_tip,
            fold_glyph,
            look,
            move |s: &mut S, _: &mut Tx| access(s).0.toggle_fold(&id),
        )
    };

    let mut block = col()
        .key(format!("{id}/block"))
        .role("group")
        .label(format!("Answer from {agent}"))
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(tint.alpha(if look.dark { 0.12 } else { 0.06 }))
        .border(1.0, tint.alpha(if look.dark { 0.22 } else { 0.13 }));
    {
        let id = id.to_owned();
        block =
            block.on_secondary_press(move |s: &mut S, at, tx: &mut rune::Tx| menu(s, &id, at, tx));
    }

    if a.folded {
        let summary = a.summary();
        let mut line = row().gap(8.0).items_center().child(badge);
        if let Some(status) = status {
            line = line.child(status);
        }
        let line = line
            .child(
                text(summary)
                    .key(format!("{id}/summary"))
                    .font(look.font(NOTE))
                    .color(look.secondary)
                    .grow(1.0)
                    .truncate(),
            )
            .child(fold);
        return col().py(6.0).w_full().child(block.child(line));
    }

    let said = !a.body.trim().is_empty();
    // It stands beside the answer's first line, whichever that is, and what follows lines up
    // under that. One with a name beside it takes a line of its own.
    let failed = matches!(a.status, Status::Failed { .. });
    let small = status.is_some() || !(failed || said && a.text_shown());
    let first = if small { NOTE } else { BODY }.line_height;
    let mut outer = row().w_full().gap(look.z(10.0)).items_start();
    let mut inner = col().grow(1.0).min_w(0.0).gap(8.0);
    let mut head = row().gap(6.0).items_center();
    if face.known() {
        outer = outer.child(badge.pt(look.z((first - FACE) / 2.0).max(0.0)));
    } else {
        head = head.child(badge);
    }
    if status.is_some() || !face.known() {
        inner = inner.child(match status {
            Some(status) => head.child(status),
            None => head,
        });
    }
    if said && a.text_shown() {
        inner = inner.child(body(id, a, look));
    } else if a.status.in_flight() && cards.is_empty() {
        let doing = if a.queued {
            "Waits for the answer above…".to_owned()
        } else {
            a.activity.clone().unwrap_or_else(|| "Thinking…".into())
        };
        inner = inner.child(quiet(doing, look).key(format!("{id}/activity")));
    }
    let keeps = match (a.has_ui, a.changed_card() && cards.is_empty()) {
        (_, true) => Keeps::Change,
        (true, _) => Keeps::Cards,
        _ => Keeps::Text,
    };
    for card in cards {
        inner = inner.child(card);
    }
    if a.status.in_flight() && said && a.text_shown() && a.continued {
        inner = inner.child(quiet("Thinking…", look).key(format!("{id}/activity")));
    }
    if let Status::Failed { message, detail } = &a.status {
        inner = inner.child(
            text(message.clone())
                .key(format!("{id}/error"))
                .font(look.font(BODY))
                .color(look.text)
                .wrap(),
        );
        if let Some(d) = detail.as_ref().filter(|d| !d.trim().is_empty()) {
            inner = inner.child(quiet(d.trim().to_owned(), look).key(format!("{id}/detail")));
        }
        if a.signing_in {
            inner = inner.child(
                quiet(
                    format!("Signing in to {agent}… Finish in your browser if it opened."),
                    look,
                )
                .key(format!("{id}/signing-in")),
            );
        }
    }
    for (i, n) in a.notes.iter().enumerate() {
        inner = inner.child(quiet(n.clone(), look).key(format!("{id}/note{i}")));
    }
    for p in &a.permissions {
        inner = inner.child(permission_card(id, p, a, agent, look, access));
    }

    let mut actions = row().flex_wrap().gap(4.0).items_center();
    if a.signing_in {
        let cancel = id.to_owned();
        actions = actions.child(button(
            format!("{id}/cancel-sign-in"),
            "Cancel",
            look,
            move |s: &mut S| {
                access(s).0.cancel_sign_in(&cancel);
            },
        ));
    } else if a.status.in_flight() {
        let stop = id.to_owned();
        actions = actions.child(button(
            format!("{id}/stop"),
            "Stop",
            look,
            move |s: &mut S| access(s).0.stop(&stop),
        ));
    } else {
        if a.can_keep() {
            actions = actions.child(keep_control(id, keeps, look, access, keep, settings));
        }
        if matches!(a.status, Status::Failed { .. }) && !a.signing_in {
            for (i, m) in a.sign_in.iter().enumerate() {
                let (ask, method) = (id.to_owned(), m.id.clone());
                actions = actions.child(button(
                    format!("{id}/sign-in-{i}"),
                    sign_in_label(&m.name),
                    look,
                    move |s: &mut S| {
                        access(s).0.sign_in(&ask, &method);
                    },
                ));
            }
        }
        if !a.ending
            && !a.signing_in
            && (matches!(a.status, Status::Failed { .. })
                || (a.status == Status::Stopped && a.body.trim().is_empty()))
        {
            let retry = id.to_owned();
            actions = actions.child(button(
                format!("{id}/retry"),
                "Try again",
                look,
                move |s: &mut S| {
                    access(s).0.retry(&retry);
                },
            ));
        }
        if a.setup && matches!(a.status, Status::Failed { .. }) && !a.signing_in {
            let ask = id.to_owned();
            actions = actions.child(
                button(
                    format!("{id}/agent-settings"),
                    "Agent Settings",
                    look,
                    |_: &mut S| {},
                )
                .on_press(move |s: &mut S, tx: &mut Tx| settings(s, &ask, tx)),
            );
        }
    }
    let discard = id.to_owned();
    actions = actions.child(icon_button(
        format!("{id}/discard"),
        "Discard",
        crate::desktop::words(if a.changed_card() {
            "Discard: put the card back as it was (⌘Z undoes this)"
        } else {
            "Discard: remove the answer (⌘Z brings it back)"
        }),
        &CROSS_ICON,
        look,
        move |s: &mut S, _: &mut Tx| {
            let (asks, ed) = access(s);
            asks.discard(&discard, ed);
        },
    ));
    // An answer with cards keeps what the agent said about them out of sight, and out of Keep,
    // but the user can still read it.
    if a.has_ui && said {
        let label = if a.show_text {
            "Hide text"
        } else {
            "Show text"
        };
        let toggle = id.to_owned();
        actions = actions.child(
            button(format!("{id}/text"), label, look, move |s: &mut S| {
                access(s).0.toggle_text(&toggle)
            })
            .label(format!("{label} {agent} wrote")),
        );
    }
    // Fold sits at the row's far end, out of the way of Keep and Discard; in a narrow window the
    // buttons take a second line rather than push it off the block.
    inner = inner.child(
        row()
            .key(format!("{id}/actions"))
            .w_full()
            .items_center()
            .gap(4.0)
            .child(actions.grow(1.0).min_w(0.0))
            .child(fold),
    );
    // Margins of its own so the block doesn't touch the lines around it.
    col()
        .py(6.0)
        .w_full()
        .child(block.child(outer.child(inner)))
}

/// A sign-in button's label: the agent's name for the method, kept to one short line.
pub(crate) fn sign_in_label(name: &str) -> String {
    const MAX: usize = 32;
    let one_line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= MAX {
        return one_line;
    }
    let mut cut: String = one_line.chars().take(MAX - 1).collect();
    cut.push('…');
    cut
}

/// The part of a card's text shown before Show all, and how many characters are left.
/// At most [`DETAIL_MAX`] characters and [`DETAIL_LINES`] lines, so the card's buttons stay
/// close.
pub(crate) fn card_detail(text: &str, full: bool) -> (String, usize) {
    let total = text.chars().count();
    if full || !super::permit::too_long(text) {
        return (text.to_owned(), 0);
    }
    let mut cut = String::new();
    let mut lines = 1;
    for c in text.chars().take(DETAIL_MAX) {
        if c == '\n' {
            lines += 1;
            if lines > DETAIL_LINES {
                break;
            }
        }
        cut.push(c);
    }
    let shown = cut.chars().count();
    cut.push('…');
    (cut, total - shown)
}

/// One permission request: a calm card inside the answer block.
fn permission_card<S: 'static>(
    id: &str,
    p: &PermissionAsk,
    a: &Answer,
    agent: &str,
    look: &Look,
    access: Access<S>,
) -> El {
    let key = format!("{id}/permission-{}", p.id);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let (fill, edge) = if look.dark {
        (
            oklch(1.0, 0.0, 0.0).alpha(0.05),
            oklch(1.0, 0.0, 0.0).alpha(0.14),
        )
    } else {
        (
            oklch(1.0, 0.0, 0.0).alpha(0.7),
            oklch(0.0, 0.0, 0.0).alpha(0.10),
        )
    };
    // A request for more access gets a header of its own, whatever kind the agent gave it, and
    // its title on one line: the grant below says what it asks, and the agent's words can't add
    // lines that look like the card's.
    let grants = p.grants;
    let header = if grants {
        format!("{agent} asks for more access")
    } else {
        format!("{agent} wants to {}", kind_action(p.kind.as_deref()))
    };
    let title = if grants {
        super::grants::one_line(&p.title)
    } else {
        p.title.clone()
    };
    let mut card = col()
        .key(key.clone())
        .role("group")
        .label(header.clone())
        .w_full()
        .padding(10.0)
        .gap(6.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, edge)
        .child(
            text(header)
                .key(format!("{key}/what"))
                .font(look.font(SMALL))
                .color(look.text)
                .wrap(),
        );
    let detail = card_text(p, home.as_deref());
    // The title says more when there's no command or path to show, or when it isn't just the
    // command again.
    if detail
        .as_deref()
        .is_none_or(|d| !p.title.contains(d.trim()))
    {
        card = card.child(quiet(title, look).key(format!("{key}/title")));
    }
    let full = a.shown_in_full.contains(&p.id);
    // Long text must be read in full before it can be allowed.
    let long = is_long(p);
    let hidden = long && !full;
    let pid = p.id;
    let answer = id.to_owned();
    let press = move |choice: Choice| {
        let answer = answer.clone();
        move |s: &mut S| {
            access(s).0.permit(&answer, pid, choice);
        }
    };
    // Shown in full, a long card's own buttons can sit far below: Deny is above the text too.
    if long && full {
        card = card.child(row().key(format!("{key}/actions-top")).child(button(
            format!("{key}/deny-top"),
            "Deny",
            look,
            press(Choice::Deny),
        )));
    }
    if let Some(d) = detail {
        let (shown, more) = card_detail(&d, full);
        let mono = TextStyle::new(12.0, 400.0)
            .lh(17.0)
            .family(rune::Family::Mono);
        card = card.child(
            col()
                .key(format!("{key}/detail"))
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(6.0)
                .fill(look.code_block_bg)
                .child(text(shown).font(look.font(mono)).color(look.text).wrap()),
        );
        if more > 0 {
            card = card.child(
                quiet(
                    format!(
                        "{more} more characters. Show all to read the rest before allowing it."
                    ),
                    look,
                )
                .key(format!("{key}/more")),
            );
        }
    }
    let mut buttons = row().key(format!("{key}/actions")).gap(8.0);
    if hidden {
        let answer = id.to_owned();
        buttons = buttons.child(button(
            format!("{key}/show-all"),
            "Show all",
            look,
            move |s: &mut S| access(s).0.show_in_full(&answer, pid),
        ));
    } else {
        buttons = buttons.child(button(
            format!("{key}/allow"),
            "Allow once",
            look,
            press(Choice::Once),
        ));
        if a.always.contains_key(&p.id) {
            let what = match p.kind.as_deref() {
                Some("edit") => "edit files in the notes folder",
                k => kind_plural(k),
            };
            buttons = buttons.child(
                button(
                    format!("{key}/always"),
                    "Always allow",
                    look,
                    press(Choice::Always),
                )
                .label(format!("Always allow {agent} to {what}")),
            );
        }
    }
    buttons = buttons.child(button(
        format!("{key}/deny"),
        "Deny",
        look,
        press(Choice::Deny),
    ));
    card.child(buttons)
}

/// The answer, read-only, in the note's own formats: what Keep will write.
fn body(id: &str, a: &Answer, look: &Look) -> El {
    let dark = look.dark;
    let zoom = look.zoom;
    let field = text_input(&a.view, look.font(BODY))
        .key(format!("{id}/body"))
        .label("Answer")
        .w_full()
        .color(look.text)
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: look.code_bg,
            code_block_bg: look.code_block_bg,
            link: look.text,
            quote_bar: look.secondary,
            marker: Some(look.secondary),
        })
        .code_padding(look.z(10.0), look.z(6.0))
        .code_spacing(look.z(4.0))
        .spans(heading_spans(&a.view, zoom))
        .pill_inline_image(move |id| task_state(id).map(|done| checkbox(dark, done, zoom)))
        .selectable(true);
    // Tables in the answer, drawn as they'll be once kept.
    let field = table_view::add_tables::<()>(field, &a.view, None, look, None, "answer-");
    field.conceal(table_view::marks(&a.view))
}
