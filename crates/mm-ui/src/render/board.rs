//! Drawing the whole-note Board: the note's columns side by side, cards you can drag between
//! them, and quiet places to add a card or a column.
//!
//! Everything the user does becomes a [`BoardEdit`] queued on [`UiState`]; nothing here
//! changes the note. Each card can be moved from the keyboard too: ⌥← and ⌥→ move it to the
//! next column, ⌥↑ and ⌥↓ within its column, Return edits it and Space ticks a task.

use rune::color::oklch;
use rune::{Color, DragPayload, El, Key, KeyEvent, PointerEvent, TextEdit, TextStyle, Tx};
use rune::{col, row, text};
use rune_kit::TextInput;

use super::edit_lens;
use super::look::Look;
use super::state::{BoardSpot, UiState};
use crate::board::{BoardEdit, BoardView, CardAt, MAX_CARDS, MAX_COLUMNS, ViewCard};

/// The board's element key.
pub const BOARD_KEY: &str = "board";
/// Width of one column at actual size. It grows with the text, so a line holds as many words.
const COLUMN_W: f32 = 248.0;

const TITLE: TextStyle = TextStyle::new(13.0, 650.0).lh(18.0);
const CARD: TextStyle = TextStyle::new(14.0, 400.0).lh(20.0);
const SMALL: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

/// Key of column `i`.
pub fn board_column_key(i: usize) -> String {
    format!("col-{i}")
}

/// Key of card `j` in column `i`.
pub fn board_card_key(i: usize, j: usize) -> String {
    format!("card-{i}-{j}")
}

/// What a dragged card carries: which card it is, as drawn when the drag began.
#[derive(Debug, Clone)]
struct Dragged(CardAt);

struct Colors {
    column: Color,
    card: Color,
    border: Color,
    accent: Color,
    text: Color,
    secondary: Color,
}

impl Colors {
    fn new(look: &Look) -> Colors {
        let k = &look.kit;
        Colors {
            column: if look.dark {
                oklch(1.0, 0.0, 0.0).alpha(0.045)
            } else {
                oklch(0.2, 0.01, 265.0).alpha(0.035)
            },
            card: if look.dark {
                oklch(0.29, 0.0, 0.0)
            } else {
                oklch(1.0, 0.0, 0.0)
            },
            border: k.c.border_muted,
            accent: k.c.bg_contrast,
            text: look.text,
            secondary: look.secondary,
        }
    }
}

/// Draws `view` as board `surface_id`, keyed [`BOARD_KEY`]. `lens` gives the handlers the app's
/// [`UiState`], where they queue what the user does.
pub fn board<S: 'static>(
    view: &BoardView,
    ui: &UiState,
    surface_id: &str,
    look: &Look,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    let c = Colors::new(look);
    let sid = surface_id.to_owned();
    let mut columns = row()
        .key("columns")
        .gap(14.0)
        .items_start()
        .px(24.0)
        .pb(24.0);
    let shown = &view.columns[..view.columns.len().min(MAX_COLUMNS)];
    for (i, column) in shown.iter().enumerate() {
        columns = columns.child(draw_column(i, column, view, ui, &sid, look, &c, lens));
    }
    columns = columns.child(new_column(ui, &sid, look, &c, lens));
    let mut out = col()
        .key(BOARD_KEY)
        .role("group")
        .label("Board")
        .w_full()
        .gap(12.0);
    if let Some(who) = &view.arranged_by {
        let s = sid.clone();
        out = out.child(
            row()
                .key("arranged")
                .px(24.0)
                .gap(10.0)
                .items_center()
                .child(
                    text(format!("{who} arranged this note as a board."))
                        .font(look.font(SMALL))
                        .color(c.secondary)
                        .wrap()
                        .shrink(),
                )
                .child(quiet_button(
                    "undo-arrange",
                    "Undo",
                    look,
                    &c,
                    move |st: &mut S| lens(st).board_edit(&s, BoardEdit::UndoArrange),
                )),
        );
    }
    if let Some(who) = &view.suggested_by
        && !view.suggested_columns.is_empty()
    {
        let s = sid.clone();
        out = out.child(
            row()
                .key("suggested")
                .px(24.0)
                .gap(10.0)
                .items_center()
                .child(
                    text(format!(
                        "{who} suggests {}: {}.",
                        if view.suggested_columns.len() == 1 {
                            "a column"
                        } else {
                            "columns"
                        },
                        view.suggested_columns.join(", ")
                    ))
                    .font(look.font(SMALL))
                    .color(c.secondary)
                    .wrap()
                    .shrink(),
                )
                .child(quiet_button(
                    "use-layout",
                    if view.suggested_columns.len() == 1 {
                        "Add it"
                    } else {
                        "Add them"
                    },
                    look,
                    &c,
                    move |st: &mut S| lens(st).board_edit(&s, BoardEdit::UseLayout),
                )),
        );
    }
    if view.columns.is_empty() {
        out = out.child(
            text("This note has no headings yet. Add a column to start the board.")
                .key("empty")
                .font(look.font(SMALL))
                .color(c.secondary)
                .wrap()
                .px(24.0),
        );
    }
    out.child(col().w_full().child(columns).scroll_x())
}

#[allow(clippy::too_many_arguments)]
fn draw_column<S: 'static>(
    i: usize,
    column: &crate::board::ViewColumn,
    view: &BoardView,
    ui: &UiState,
    sid: &str,
    look: &Look,
    c: &Colors,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    let editing = ui.board.editing.as_ref();
    let header = if let Some((BoardSpot::Column(n, _), edit)) = editing
        && *n == i
    {
        input(edit, "Column name", sid, look, lens)
    } else if column.title.is_empty() {
        // Items before the note's first heading: not a heading, so nothing to rename.
        row()
            .key("title")
            .w_full()
            .px(4.0)
            .gap(6.0)
            .items_center()
            .child(
                text("Not in a column")
                    .key("name")
                    .font(look.font(TITLE))
                    .color(c.secondary)
                    .wrap()
                    .shrink(),
            )
            .child(
                text(column.cards.len().to_string())
                    .font(look.font(SMALL))
                    .color(c.secondary),
            )
    } else {
        let old = column.title.clone();
        row()
            .key("title")
            .w_full()
            .px(4.0)
            .gap(6.0)
            .items_center()
            .child(
                text(column.title.clone())
                    .key("name")
                    .role("button")
                    .label(format!("{}, rename", column.title))
                    .focusable(true)
                    .press_on_return()
                    .font(look.font(TITLE))
                    .color(c.text)
                    .wrap()
                    .shrink()
                    .on_press(move |st: &mut S, _: &mut Tx| {
                        start_typing(lens(st), BoardSpot::Column(i, old.clone()), &old)
                    }),
            )
            .child(
                text(column.cards.len().to_string())
                    .font(look.font(SMALL))
                    .color(c.secondary),
            )
    };
    let drop = ui.board.drop;
    let cards = &column.cards[..column.cards.len().min(MAX_CARDS)];
    let mut list = col().key("cards").w_full().gap(8.0).role("list");
    for (j, card) in cards.iter().enumerate() {
        if drop == Some((i, j)) {
            list = list.child(indicator(c));
        }
        let at = CardAt {
            column: i,
            card: j,
            text: card.text.clone(),
        };
        let el = if let Some((BoardSpot::Card(a), edit)) = editing
            && *a == at
        {
            input(edit, "Card", sid, look, lens)
        } else {
            draw_card(at, card, view, sid, look, c, lens)
        };
        list = list.child(el);
    }
    if drop == Some((i, cards.len())) {
        list = list.child(indicator(c));
    }
    // Cards the agent suggests here that the note doesn't have: added only with a press.
    for (k, text_s) in column.suggested.iter().take(MAX_CARDS).enumerate() {
        let s = sid.to_owned();
        let t = text_s.clone();
        let col_title_s = column.title.clone();
        list = list.child(
            row()
                .key(format!("suggested-{k}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .items_center()
                .radius(9.0)
                .border(1.0, c.border.alpha(0.8))
                .child(
                    text(text_s.clone())
                        .font(look.font(CARD))
                        .color(c.secondary)
                        .wrap()
                        .shrink()
                        .grow(1.0),
                )
                .child(quiet_button("add", "Add", look, c, move |st: &mut S| {
                    lens(st).board_edit(
                        &s,
                        BoardEdit::Add {
                            column: i,
                            title: col_title_s.clone(),
                            text: t.clone(),
                        },
                    )
                })),
        );
    }
    let add = if let Some((BoardSpot::NewCard(n, _), edit)) = editing
        && *n == i
    {
        input(edit, "New card", sid, look, lens)
    } else {
        let title = column.title.clone();
        quiet_button("add", "+ New card", look, c, move |st: &mut S| {
            start_typing(lens(st), BoardSpot::NewCard(i, title.clone()), "")
        })
    };
    let s1 = sid.to_owned();
    let s2 = sid.to_owned();
    let n = cards.len();
    let col_title = column.title.clone();
    col()
        .key(board_column_key(i))
        .role("group")
        .label(column.title.clone())
        .w(COLUMN_W * look.zoom)
        .padding(10.0)
        .gap(10.0)
        .radius(12.0)
        .fill(c.column)
        .child(header)
        .child(list)
        .child(add)
        // A card dropped on the column, below its cards, goes to the end.
        .accepts_payload(|_: &S, p: &DragPayload| p.is::<Dragged>())
        .on_payload_hover(move |st: &mut S, h: &rune::PayloadHover, _: &mut Tx| {
            let ui = lens(st);
            if h.over() {
                if ui.board.drop.map(|(col, _)| col) != Some(i) {
                    ui.board.drop = Some((i, n));
                }
            } else if h.left() && ui.board.drop.map(|(col, _)| col) == Some(i) {
                ui.board.drop = None;
            }
            let _ = &s1;
        })
        .on_payload_drop(
            move |st: &mut S, p: &DragPayload, _: PointerEvent, _: &mut Tx| {
                let ui = lens(st);
                let index = match ui.board.drop.take() {
                    Some((col, index)) if col == i => index,
                    _ => n,
                };
                if let Some(Dragged(card)) = p.downcast_ref::<Dragged>() {
                    ui.board_edit(
                        &s2,
                        BoardEdit::Move {
                            card: card.clone(),
                            column: i,
                            title: col_title.clone(),
                            index,
                        },
                    );
                }
            },
        )
}

#[allow(clippy::too_many_arguments)]
fn draw_card<S: 'static>(
    at: CardAt,
    card: &ViewCard,
    view: &BoardView,
    sid: &str,
    look: &Look,
    c: &Colors,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    let (i, j) = (at.column, at.card);
    let titles: Vec<String> = view.columns.iter().map(|c| c.title.clone()).collect();
    let own_title = titles.get(i).cloned().unwrap_or_default();
    let in_column = view.columns.get(i).map_or(0, |col| col.cards.len());
    let mut body = row().w_full().gap(8.0).items_start();
    if let Some(done) = card.done {
        let s = sid.to_owned();
        let a = at.clone();
        // Round, as the note's own checkboxes are.
        let mut tick = col()
            .key("check")
            .role("checkbox")
            .label(if done { "Done" } else { "Not done" })
            .checked(done)
            .w(18.0 * look.zoom)
            .h(18.0 * look.zoom)
            .mt(look.zoom)
            .radius(9.0 * look.zoom)
            .items_center()
            .justify_center()
            .on_press(move |st: &mut S, _: &mut Tx| {
                lens(st).board_edit(&s, BoardEdit::Check { card: a.clone() })
            });
        tick = if done {
            tick.fill(c.accent).child(
                text("\u{2713}")
                    .font(look.font(TextStyle::new(11.0, 700.0).lh(12.0)))
                    .color(look.kit.c.text_contrast),
            )
        } else {
            tick.border(1.5, c.secondary.alpha(0.7))
        };
        body = body.child(tick);
    }
    let shown = if card.text.is_empty() {
        "Untitled".to_string()
    } else {
        card.text.clone()
    };
    let mut words = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(shown.clone())
            .font(look.font(CARD))
            .color(if card.done == Some(true) {
                c.secondary
            } else {
                c.text
            })
            .wrap()
            .shrink(),
    );
    if card.more > 0 {
        words = words.child(
            text(if card.more == 1 {
                "1 more line".to_string()
            } else {
                format!("{} more lines", card.more)
            })
            .font(look.font(SMALL))
            .color(c.secondary),
        );
    }
    body = body.child(words);
    let (s_key, s_drop) = (sid.to_owned(), sid.to_owned());
    let (a_press, a_key) = (at.clone(), at.clone());
    let editable = card.editable;
    let text_now = card.text.clone();
    let task = card.done.is_some();
    col()
        .key(board_card_key(i, j))
        .role("listitem")
        .label(shown)
        .focusable(true)
        .w_full()
        .padding(10.0)
        .radius(9.0)
        .fill(c.card)
        .border(1.0, c.border)
        .child(body)
        .on_press(move |st: &mut S, _: &mut Tx| {
            if editable {
                start_typing(lens(st), BoardSpot::Card(a_press.clone()), &text_now);
            }
        })
        .on_key(move |st: &mut S, ev: &KeyEvent, tx: &mut Tx| {
            let Some(edit) = card_key(ev, &a_key, &titles, in_column, editable, task) else {
                return false;
            };
            let ui = lens(st);
            match edit {
                Keyed::Edit => {
                    let t = a_key.text.clone();
                    start_typing(ui, BoardSpot::Card(a_key.clone()), &t)
                }
                Keyed::Do(e) => {
                    if let BoardEdit::Move { column, index, .. } = &e {
                        // Keep the moved card under the keyboard.
                        let at = if *column == a_key.column && *index > a_key.card {
                            index - 1
                        } else {
                            *index
                        };
                        tx.focus(board_card_key(*column, at), true);
                    }
                    ui.board_edit(&s_key, e)
                }
            }
            true
        })
        .drag_payload(Dragged(at.clone()))
        .accepts_payload(|_: &S, p: &DragPayload| p.is::<Dragged>())
        .on_payload_hover(move |st: &mut S, h: &rune::PayloadHover, _: &mut Tx| {
            let ui = lens(st);
            match h.point() {
                Some(p) if h.over() => {
                    // The top half lands before this card, the bottom half after it.
                    let index = if p.y < p.h / 2.0 { j } else { j + 1 };
                    ui.board.drop = Some((i, index));
                }
                _ => {}
            }
        })
        .on_payload_drop(
            move |st: &mut S, p: &DragPayload, pt: PointerEvent, _: &mut Tx| {
                let ui = lens(st);
                ui.board.drop = None;
                let index = if pt.y < pt.h / 2.0 { j } else { j + 1 };
                if let Some(Dragged(card)) = p.downcast_ref::<Dragged>() {
                    ui.board_edit(
                        &s_drop,
                        BoardEdit::Move {
                            card: card.clone(),
                            column: i,
                            title: own_title.clone(),
                            index,
                        },
                    );
                }
            },
        )
        .on_payload_drag_end(move |st: &mut S, _, _: &mut Tx| lens(st).board.drop = None)
}

enum Keyed {
    Edit,
    Do(BoardEdit),
}

/// What a key on a focused card does: ⌥← ⌥→ to the column before or after (at the end),
/// ⌥↑ ⌥↓ one place up or down, Return to edit, Space to tick a task.
fn card_key(
    ev: &KeyEvent,
    at: &CardAt,
    titles: &[String],
    in_column: usize,
    editable: bool,
    task: bool,
) -> Option<Keyed> {
    let m = ev.mods;
    let plain = !m.cmd && !m.ctrl && !m.shift;
    if !plain {
        return None;
    }
    let columns = titles.len();
    let mv = |column: usize, index: usize| {
        Some(Keyed::Do(BoardEdit::Move {
            card: at.clone(),
            column,
            title: titles.get(column).cloned().unwrap_or_default(),
            index,
        }))
    };
    match &ev.key {
        Key::Left if m.alt && at.column > 0 => mv(at.column - 1, usize::MAX),
        Key::Right if m.alt && at.column + 1 < columns => mv(at.column + 1, usize::MAX),
        Key::Up if m.alt && at.card > 0 => mv(at.column, at.card - 1),
        Key::Down if m.alt && at.card + 1 < in_column => mv(at.column, at.card + 2),
        Key::Enter if !m.alt && editable => Some(Keyed::Edit),
        Key::Text(t) if t == " " && !m.alt && task => {
            Some(Keyed::Do(BoardEdit::Check { card: at.clone() }))
        }
        _ => None,
    }
}

/// The ghost column at the end: press to name a new column.
fn new_column<S: 'static>(
    ui: &UiState,
    sid: &str,
    look: &Look,
    c: &Colors,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    let inner = match &ui.board.editing {
        Some((BoardSpot::NewColumn, edit)) => input(edit, "Column name", sid, look, lens),
        _ => quiet_button("add", "+ New column", look, c, move |st: &mut S| {
            start_typing(lens(st), BoardSpot::NewColumn, "")
        }),
    };
    col()
        .key("new-column")
        .w(COLUMN_W * look.zoom)
        .padding(10.0)
        .child(inner)
}

/// A line where a dragged card would land.
fn indicator(c: &Colors) -> El {
    col().key("drop").w_full().h(3.0).radius(2.0).fill(c.accent)
}

fn quiet_button<S: 'static>(
    key: &str,
    label: &str,
    look: &Look,
    c: &Colors,
    f: impl Fn(&mut S) + 'static,
) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.trim_start_matches("+ ").to_owned())
        .focusable(true)
        .press_on_return()
        .px(8.0)
        .py(5.0)
        .radius(7.0)
        .child(
            text(label.to_owned())
                .font(look.font(SMALL))
                .color(c.secondary),
        )
        .on_press(move |st: &mut S, _: &mut Tx| f(st))
}

/// Opens a field for typing at `spot`, starting from `now`.
fn start_typing(ui: &mut UiState, spot: BoardSpot, now: &str) {
    let mut edit = TextEdit::new(now);
    edit.focused = true;
    edit.set_selection(0, now.len());
    ui.board.editing = Some((spot, edit));
}

/// The field being typed in: Return keeps it, Esc (or an empty field) drops it.
fn input<S: 'static>(
    edit: &TextEdit,
    label: &str,
    sid: &str,
    look: &Look,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    let s = sid.to_owned();
    TextInput::new(edit)
        .label(label.to_owned())
        .width(None)
        .on_edit(edit_lens(move |st: &mut S| {
            // The field shows only while something is being typed; if that ended between the
            // frame and this keystroke, the typing goes to a scratch field nobody reads.
            let draft = &mut lens(st).board;
            &mut draft
                .editing
                .get_or_insert_with(|| (BoardSpot::Closed, TextEdit::new("")))
                .1
        }))
        .on_key_preview(move |st: &mut S, ev: &KeyEvent, _: &mut Tx| match ev.key {
            Key::Escape => {
                lens(st).board.editing = None;
                true
            }
            Key::Enter => {
                let ui = lens(st);
                if let Some((spot, edit)) = ui.board.editing.take()
                    && let Some(edit) = commit(spot, &edit.text)
                {
                    ui.board_edit(&s, edit);
                }
                true
            }
            _ => false,
        })
        .build(&look.kit)
        .key("field")
}

/// What typing `text` at `spot` changes, if anything.
fn commit(spot: BoardSpot, typed: &str) -> Option<BoardEdit> {
    let text = crate::board::clean(typed)?;
    Some(match spot {
        BoardSpot::NewCard(column, title) => BoardEdit::Add {
            column,
            title,
            text,
        },
        BoardSpot::Card(card) if card.text != text => BoardEdit::Edit { card, text },
        BoardSpot::NewColumn => BoardEdit::AddColumn { title: text },
        BoardSpot::Column(column, old) if old != text => BoardEdit::Rename {
            column,
            old,
            title: text,
        },
        BoardSpot::Closed | BoardSpot::Card(_) | BoardSpot::Column(..) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn key(k: Key, alt: bool) -> KeyEvent {
        KeyEvent {
            key: k,
            mods: Mods {
                alt,
                ..Mods::default()
            },
        }
    }

    fn at(column: usize, card: usize) -> CardAt {
        CardAt {
            column,
            card,
            text: "x".into(),
        }
    }

    #[test]
    fn option_arrows_move_cards() {
        let titles: Vec<String> = ["A", "B", "C"].map(String::from).to_vec();
        let moved = |k, a: CardAt| match card_key(&key(k, true), &a, &titles, 4, true, false) {
            Some(Keyed::Do(BoardEdit::Move { column, index, .. })) => Some((column, index)),
            _ => None,
        };
        assert_eq!(moved(Key::Right, at(0, 1)), Some((1, usize::MAX)));
        assert_eq!(
            moved(Key::Left, at(0, 1)),
            None,
            "no column before the first"
        );
        assert_eq!(
            moved(Key::Right, at(2, 0)),
            None,
            "no column after the last"
        );
        assert_eq!(moved(Key::Up, at(1, 2)), Some((1, 1)));
        assert_eq!(moved(Key::Up, at(1, 0)), None);
        assert_eq!(moved(Key::Down, at(1, 2)), Some((1, 4)));
        assert_eq!(moved(Key::Down, at(1, 3)), None, "already last");
    }

    #[test]
    fn return_edits_and_space_ticks_tasks_only() {
        let a = at(0, 0);
        let one = vec!["A".to_string()];
        assert!(matches!(
            card_key(&key(Key::Enter, false), &a, &one, 1, true, false),
            Some(Keyed::Edit)
        ));
        assert!(card_key(&key(Key::Enter, false), &a, &one, 1, false, false).is_none());
        let space = key(Key::Text(" ".into()), false);
        assert!(card_key(&space, &a, &one, 1, true, false).is_none());
        assert!(matches!(
            card_key(&space, &a, &one, 1, true, true),
            Some(Keyed::Do(BoardEdit::Check { .. }))
        ));
    }

    #[test]
    fn typing_commits_only_real_changes() {
        assert_eq!(commit(BoardSpot::NewCard(1, "B".into()), "  "), None);
        assert_eq!(
            commit(BoardSpot::NewCard(1, "B".into()), " Milk \n"),
            Some(BoardEdit::Add {
                column: 1,
                title: "B".into(),
                text: "Milk".into()
            })
        );
        let card = CardAt {
            column: 0,
            card: 0,
            text: "Milk".into(),
        };
        assert_eq!(commit(BoardSpot::Card(card.clone()), "Milk"), None);
        assert!(matches!(
            commit(BoardSpot::Card(card), "Oat milk"),
            Some(BoardEdit::Edit { .. })
        ));
        assert_eq!(commit(BoardSpot::Column(0, "A".into()), "A"), None);
        assert!(matches!(
            commit(BoardSpot::NewColumn, "Later"),
            Some(BoardEdit::AddColumn { .. })
        ));
    }
}
