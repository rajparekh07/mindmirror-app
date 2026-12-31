//! The whole-note Board: the layout an agent asks for, and drawing a board headless with what
//! the user does turned into edits.

use crate::common::page::{Page, settle, typ, ui_of};
use crate::common::*;
use mm_ui::render::{self, BoardSpot, Look, UiEvent, UiState};
use mm_ui::{BoardEdit, BoardView, CardAt, Limits, ViewCard, ViewColumn};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, col};
use serde_json::{Value, json};

fn board(extra: Value) -> Value {
    let mut root = json!({"id": "root", "component": "Board"});
    if let (Some(r), Value::Object(e)) = (root.as_object_mut(), extra) {
        r.extend(e);
    }
    create_in("b", "wholeNote", json!([root]))
}

fn surfaces(payload: Value) -> UiState {
    let mut ui = UiState::new(Limits::default());
    ui.apply(&agent(), &parse(payload)).expect("applies");
    ui
}

#[test]
fn literal_columns_are_the_layout_asked_for() {
    let ui = surfaces(board(json!({"columns": [
        {"key": "a", "title": " To do ", "cards": [{"key": "x", "text": "Milk\nand eggs"}, {"key": "y", "text": "  "}]},
        {"key": "b", "title": "", "cards": []}
    ]})));
    let s = ui.surfaces.get("b").unwrap();
    let cols = mm_ui::board::requested_columns(s).unwrap();
    assert_eq!(cols.len(), 1, "a column with no title is left out");
    assert_eq!(cols[0].title, "To do");
    assert_eq!(cols[0].cards.len(), 1, "an empty card is left out");
    assert_eq!(cols[0].cards[0].text, "Milk and eggs", "one line");
}

#[test]
fn bound_columns_follow_the_data_model() {
    let mut p = board(json!({"columns": {"@path": "/cols"}}));
    p["createSurface"]["dataModel"] = json!({"cols": [
        {"key": "a", "title": "A", "cards": [{"key": "x", "text": "x"}, {"text": "no key"}]},
        {"title": "no key"},
        "junk"
    ]});
    let ui = surfaces(p);
    let s = ui.surfaces.get("b").unwrap();
    let cols = mm_ui::board::requested_columns(s).unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0].cards.len(), 1);

    let mut p = board(json!({"columns": {"@path": "/missing"}}));
    p["createSurface"]["dataModel"] = json!({});
    let ui = surfaces(p);
    assert_eq!(
        mm_ui::board::requested_columns(ui.surfaces.get("b").unwrap()),
        Some(Vec::new()),
        "data that isn't there asks for nothing"
    );
}

#[test]
fn no_columns_shows_the_note_as_it_is() {
    let ui = surfaces(board(json!({})));
    assert_eq!(
        mm_ui::board::requested_columns(ui.surfaces.get("b").unwrap()),
        None
    );
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

struct S {
    ui: UiState,
    view: BoardView,
}

impl Page for S {
    const SETTLE_FRAMES: usize = 8;

    fn ui(&self) -> &UiState {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut UiState {
        &mut self.ui
    }
}

fn view(s: &S, _: &mut Cx<S>) -> El {
    col().key("page").w_full().h_full().child(render::board(
        &s.view,
        &s.ui,
        "b",
        &Look::new(false),
        ui_of::<S>,
    ))
}

fn card(text: &str, done: Option<bool>) -> ViewCard {
    ViewCard {
        text: text.into(),
        done,
        more: 0,
        editable: true,
    }
}

fn sample() -> BoardView {
    BoardView {
        columns: vec![
            ViewColumn {
                title: "To do".into(),
                cards: vec![card("Milk", Some(false)), card("Eggs", None)],
                suggested: vec![],
            },
            ViewColumn {
                title: "Done".into(),
                cards: vec![card("Bread", Some(true))],
                suggested: vec![],
            },
        ],
        arranged_by: Some("Claude".into()),
        suggested_by: None,
        suggested_columns: vec![],
    }
}

fn runtime() -> Runtime<S> {
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let mut rt = Runtime::new(
        S {
            ui: surfaces(board(json!({}))),
            view: sample(),
        },
        view,
        (1000.0, 700.0),
        env,
    );
    settle(&mut rt);
    rt
}

fn edits(rt: &mut Runtime<S>) -> Vec<BoardEdit> {
    rt.state
        .ui
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            UiEvent::Board {
                surface_id, edit, ..
            } => {
                assert_eq!(surface_id, "b");
                Some(edit)
            }
            _ => None,
        })
        .collect()
}

fn key(rt: &mut Runtime<S>, k: Key, alt: bool) {
    rt.key(KeyEvent {
        key: k,
        mods: Mods {
            alt,
            ..Mods::default()
        },
    });
    settle(rt);
}

fn at(column: usize, card: usize, text: &str) -> CardAt {
    CardAt {
        column,
        card,
        text: text.into(),
    }
}

#[test]
fn columns_and_cards_are_drawn_side_by_side() {
    let rt = runtime();
    for k in [
        "board",
        "board/arranged",
        "col-0",
        "col-1",
        "card-0-0",
        "card-0-1",
        "card-1-0",
        "new-column",
    ] {
        assert!(rt.find(k).is_some(), "{k} is drawn");
    }
    let a = rt.presented("col-0").unwrap().0;
    let b = rt.presented("col-1").unwrap().0;
    assert!(b[0] >= a[0] + a[2], "columns sit side by side: {a:?} {b:?}");
}

#[test]
fn option_arrows_move_the_focused_card() {
    let mut rt = runtime();
    rt.update(|_, tx| tx.focus("card-0-1", true));
    settle(&mut rt);
    key(&mut rt, Key::Right, true);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Move {
            card: at(0, 1, "Eggs"),
            column: 1,
            title: "Done".into(),
            index: usize::MAX
        }]
    );
    key(&mut rt, Key::Up, true);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Move {
            card: at(0, 1, "Eggs"),
            column: 0,
            title: "To do".into(),
            index: 0
        }]
    );
}

#[test]
fn dragging_a_card_onto_another_column_moves_it_there() {
    let mut rt = runtime();
    let from = rt.presented("card-0-0").unwrap().0;
    let to = rt.presented("card-1-0").unwrap().0;
    let (x0, y0) = (from[0] + from[2] / 2.0, from[1] + from[3] / 2.0);
    // The lower half of the target card: the card lands after it.
    let (x1, y1) = (to[0] + to[2] / 2.0, to[1] + to[3] * 0.8);
    rt.pointer_down(x0, y0);
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Move {
            card: at(0, 0, "Milk"),
            column: 1,
            title: "Done".into(),
            index: 1
        }]
    );
    assert_eq!(rt.state.ui.board.drop, None, "the drop line goes");
}

#[test]
fn new_cards_and_columns_are_typed_in_place() {
    let mut rt = runtime();
    rt.click("col-1/add");
    settle(&mut rt);
    assert!(matches!(
        rt.state.ui.board.editing,
        Some((BoardSpot::NewCard(1, _), _))
    ));
    typ(&mut rt, "Jam");
    key(&mut rt, Key::Enter, false);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Add {
            column: 1,
            title: "Done".into(),
            text: "Jam".into()
        }]
    );
    assert!(rt.state.ui.board.editing.is_none());

    rt.click("new-column/add");
    settle(&mut rt);
    typ(&mut rt, "Later");
    key(&mut rt, Key::Escape, false);
    assert!(edits(&mut rt).is_empty(), "Esc drops what was typed");
    assert!(rt.state.ui.board.editing.is_none());
}

#[test]
fn a_card_and_a_column_are_retyped_where_they_are() {
    let mut rt = runtime();
    rt.click("card-0-1");
    settle(&mut rt);
    // The field opens with the text selected, so typing replaces it.
    typ(&mut rt, "Free-range eggs");
    key(&mut rt, Key::Enter, false);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Edit {
            card: at(0, 1, "Eggs"),
            text: "Free-range eggs".into()
        }]
    );
    rt.click("col-1/title/name");
    settle(&mut rt);
    typ(&mut rt, "Bought");
    key(&mut rt, Key::Enter, false);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Rename {
            column: 1,
            old: "Done".into(),
            title: "Bought".into()
        }]
    );
}

#[test]
fn ticks_and_undo_are_edits_too() {
    let mut rt = runtime();
    rt.click("card-1-0/check");
    settle(&mut rt);
    rt.click("board/arranged/undo-arrange");
    settle(&mut rt);
    assert_eq!(
        edits(&mut rt),
        [
            BoardEdit::Check {
                card: at(1, 0, "Bread")
            },
            BoardEdit::UndoArrange
        ]
    );
}

#[test]
fn an_empty_board_says_how_to_start() {
    let mut rt = runtime();
    rt.update(|s, _| s.view = BoardView::default());
    settle(&mut rt);
    assert!(rt.find("board/empty").is_some());
    assert!(rt.find("new-column").is_some());
}

#[test]
fn an_agents_suggestions_are_added_only_with_a_press() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.view.suggested_by = Some("Claude".into());
        s.view.suggested_columns = vec!["Doing".into()];
        s.view.columns[1].suggested = vec!["Get euros".into()];
    });
    settle(&mut rt);
    assert!(edits(&mut rt).is_empty(), "showing them changes nothing");
    rt.click("col-1/cards/suggested-0/add");
    settle(&mut rt);
    assert_eq!(
        edits(&mut rt),
        [BoardEdit::Add {
            column: 1,
            title: "Done".into(),
            text: "Get euros".into()
        }]
    );
    rt.click("board/suggested/use-layout");
    settle(&mut rt);
    assert_eq!(edits(&mut rt), [BoardEdit::UseLayout]);
}
