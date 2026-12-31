//! mindmirror's `Table`: what it accepts, and how it draws.

use crate::common::page::{Page, a11y, settle, ui_of};
use crate::common::*;
use mm_ui::render::{self, Look, UiState};
use mm_ui::table::{MAX_CELL_CHARS, MAX_DRAWN_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_ROWS};
use mm_ui::{BASIC_CATALOG_ID, CellAlign, ErrorCode, Kind, Limits, Message, TableRows};
use rune::{Cx, El, Env, Runtime, col};
use serde_json::{Value, json};

const AT: &str = "/createSurface/components/0";

fn table(props: Value) -> Value {
    let mut c = json!({"id": "root", "component": "Table"});
    for (k, v) in props.as_object().unwrap() {
        c[k] = v.clone();
    }
    c
}

fn parsed(props: Value) -> mm_ui::Table {
    let p = parse(one(table(props)));
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!()
    };
    match &m.components[0].kind {
        Kind::Table(t) => t.clone(),
        k => panic!("{k:?}"),
    }
}

fn err(props: Value) -> mm_ui::UiErrors {
    parse_err(one(table(props)))
}

fn cols(n: usize) -> Value {
    Value::Array(
        (0..n)
            .map(|i| json!({"key": format!("c{i}"), "title": format!("C{i}")}))
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------
// What it accepts
// ---------------------------------------------------------------------------------------------

#[test]
fn literal_rows_as_objects_or_arrays() {
    let t = parsed(json!({
        "columns": [{"key": "d", "title": "Date"}, {"key": "a", "title": "Amount", "align": "end"}],
        "rows": [{"d": "Dec 23", "a": 12.5}, ["Dec 24", null], {"d": "Dec 25"}],
        "caption": "December"
    }));
    assert_eq!(t.columns.len(), 2);
    assert_eq!(t.columns[0].align, None);
    assert_eq!(t.columns[1].align, Some(CellAlign::End));
    let TableRows::Literal(rows) = &t.rows else {
        panic!()
    };
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| t.cells(r).unwrap().into_iter().map(|c| c.text).collect())
        .collect();
    assert_eq!(
        cells,
        [
            vec!["Dec 23", "12.5"],
            vec!["Dec 24", ""],
            vec!["Dec 25", ""]
        ]
    );
    assert!(t.cells(&rows[0]).unwrap()[1].number);
}

#[test]
fn rows_can_be_bound_to_the_data_model() {
    let t = parsed(
        json!({"columns": [{"key": "d", "title": {"@path": "/title"}}], "rows": {"@path": "/rows"}}),
    );
    assert!(matches!(t.rows, TableRows::Path(_)));
}

#[test]
fn cells_are_one_line_and_cut_when_huge() {
    let t = parsed(json!({"columns": [{"key": "d", "title": "D"}], "rows": []}));
    let long = "x".repeat(MAX_CELL_CHARS + 50);
    let c = &t.cells(&json!({"d": format!("a\nb{long}")})).unwrap()[0];
    assert!(c.text.starts_with("a b"));
    assert!(c.text.ends_with('…'));
    assert_eq!(c.text.chars().count(), MAX_CELL_CHARS + 1);
    // A bound row of the wrong shape, or a cell that's an object, draws empty.
    assert_eq!(t.cells(&json!("text")), None);
    assert_eq!(t.cells(&json!({"d": {"x": 1}})).unwrap()[0].text, "");
}

#[test]
fn bad_tables_are_refused_with_where_and_why() {
    assert_has(
        &err(json!({"rows": []})),
        ErrorCode::ValidationFailed,
        "\"columns\"",
    );
    assert_has(
        &err(json!({"columns": []})),
        ErrorCode::ValidationFailed,
        "\"rows\"",
    );
    assert_has(
        &err(json!({"columns": [], "rows": []})),
        ErrorCode::ValidationFailed,
        "at least one column",
    );
    assert_has(
        &err(json!({"columns": "Date, Amount", "rows": []})),
        ErrorCode::ValidationFailed,
        "must be an array",
    );
    let e = err(json!({"columns": [{"key": "", "title": "A"}], "rows": []}));
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/columns/0/key"),
    );
    let e = err(
        json!({"columns": [{"key": "a", "title": "A"}, {"key": "a", "title": "B"}], "rows": []}),
    );
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "Two columns have the key \"a\"",
    );
    let e = err(json!({"columns": [{"key": "a", "title": "A", "align": "right"}], "rows": []}));
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/columns/0/align"),
    );
    let e = err(json!({"columns": [{"key": "a", "title": "A", "width": 3}], "rows": []}));
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/columns/0/width"),
    );
    // Rows.
    let e = err(json!({"columns": [{"key": "a", "title": "A"}], "rows": "| a |"}));
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "array of rows or a binding",
    );
    let e = err(json!({"columns": [{"key": "a", "title": "A"}], "rows": [{"b": 1}]}));
    assert_at(&e, ErrorCode::ValidationFailed, &format!("{AT}/rows/0/b"));
    let e = err(json!({"columns": [{"key": "a", "title": "A"}], "rows": [{"a": [1, 2]}]}));
    assert_has(&e, ErrorCode::ValidationFailed, "A cell must be");
    let e = err(json!({"columns": [{"key": "a", "title": "A"}], "rows": [["x", "y"]]}));
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "has 2 cells and the table has 1 columns",
    );
    let e = err(json!({"columns": [{"key": "a", "title": "A"}], "rows": [7]}));
    assert_at(&e, ErrorCode::ValidationFailed, &format!("{AT}/rows/0"));
}

#[test]
fn size_limits() {
    let e = err(json!({"columns": cols(MAX_TABLE_COLUMNS + 1), "rows": []}));
    assert_has(
        &e,
        ErrorCode::LimitExceeded,
        &format!("at most {MAX_TABLE_COLUMNS} columns"),
    );
    parsed(json!({"columns": cols(MAX_TABLE_COLUMNS), "rows": []}));
    let rows: Vec<Value> = (0..=MAX_TABLE_ROWS).map(|i| json!([i])).collect();
    let e = err(json!({"columns": cols(1), "rows": rows}));
    assert_has(&e, ErrorCode::LimitExceeded, "bind \"rows\"");
}

#[test]
fn table_is_mindmirrors_own_and_not_in_the_basic_catalog() {
    let v = json!({"version": "1.0", "createSurface": {
        "surfaceId": "s", "catalogId": BASIC_CATALOG_ID,
        "components": [table(json!({"columns": cols(1), "rows": []}))]
    }});
    let mut note = mm_ui::NoteSurfaces::new(Limits::V1);
    let e = apply(&mut note, &agent(), v).unwrap_err();
    assert_has(&e, ErrorCode::Catalog, "mindmirror's catalog");
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

struct S {
    ui: UiState,
}

impl Page for S {
    const SETTLE_FRAMES: usize = 6;

    fn ui(&self) -> &UiState {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut UiState {
        &mut self.ui
    }
}

fn view(s: &S, _: &mut Cx<S>) -> El {
    col()
        .key("page")
        .w_full()
        .h_full()
        .padding(16.0)
        .child(render::surface(&s.ui, "t", &Look::new(false), ui_of::<S>))
}

fn draw(components: Value, data: Value) -> Runtime<S> {
    let mut ui = UiState::new(Limits::default());
    let p = parse(json!({"version": "1.0", "createSurface": {
        "surfaceId": "t", "components": components, "dataModel": data
    }}));
    ui.apply(&agent(), &p).expect("applies");
    let mut rt = Runtime::new(
        S { ui },
        view,
        (720.0, 900.0),
        Env {
            system_dark: false,
            scale: 2.0,
        },
    );
    settle(&mut rt);
    rt
}

const GRID: &str = "ui/t/root/grid";

fn expenses(rows: Value) -> Runtime<S> {
    draw(
        json!([table(json!({
            "columns": [{"key": "d", "title": "Date"}, {"key": "w", "title": "Description"}, {"key": "a", "title": "Amount"}],
            "rows": {"@path": "/rows"}, "caption": "December"
        }))]),
        json!({"rows": rows}),
    )
}

#[test]
fn a_table_draws_a_header_and_a_row_per_item() {
    let rt = expenses(json!([
        {"d": "Dec 21", "w": "Groceries", "a": 42.1},
        {"d": "Dec 23", "w": "Lunch", "a": 12.5}
    ]));
    assert!(rt.find(GRID).is_some(), "the grid is drawn");
    assert!(rt.find(&format!("{GRID}/r0")).is_some(), "the header");
    assert!(rt.find(&format!("{GRID}/r2")).is_some(), "the second row");
    assert!(rt.find(&format!("{GRID}/r3")).is_none());
    let t = a11y(&rt);
    for s in [
        "Date",
        "Description",
        "Amount",
        "Groceries",
        "42.1",
        "Lunch",
        "December",
    ] {
        assert!(t.contains(s), "{s} is drawn");
    }
    // The table is a table to screen readers.
    assert!(t.contains("table"), "{t}");
}

#[test]
fn columns_line_up_across_rows_and_numbers_sit_at_the_end() {
    let rt = expenses(json!([
        {"d": "Dec 21", "w": "A much longer description than the rest", "a": 42.1},
        {"d": "Dec 23", "w": "Lunch", "a": 2}
    ]));
    let row1 = rt.presented(&format!("{GRID}/r1")).unwrap().0;
    let row2 = rt.presented(&format!("{GRID}/r2")).unwrap().0;
    assert_eq!(row1[0], row2[0]);
    assert_eq!(row1[2], row2[2]);
    let frame = rt.presented(GRID).unwrap().0;
    assert!((row1[2] - frame[2]).abs() < 2.0, "rows fill the frame");
}

#[test]
fn rows_added_to_the_data_model_appear() {
    let mut rt = expenses(json!([{"d": "Dec 21", "w": "Groceries", "a": 42.1}]));
    assert!(rt.find(&format!("{GRID}/r2")).is_none());
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "t", "path": "/rows/1", "value": {"d": "Dec 24", "w": "Tree", "a": 30}}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&format!("{GRID}/r2")).is_some());
    assert!(a11y(&rt).contains("Tree"));
}

#[test]
fn bound_rows_of_the_wrong_shape_draw_empty_and_nothing_fails() {
    let rt = expenses(json!([7, "x", {"d": {"deep": true}, "a": [1]}, null]));
    assert!(rt.find(&format!("{GRID}/r4")).is_some());
    // Bound to something that isn't an array: nothing is drawn for the table.
    let rt = expenses(json!({"not": "rows"}));
    assert!(rt.find(GRID).is_none());
}

#[test]
fn a_huge_bound_table_draws_the_first_rows_and_counts_the_rest() {
    let rows: Vec<Value> = (0..MAX_TABLE_ROWS + 25)
        .map(|i| json!({"d": format!("day {i}"), "a": i}))
        .collect();
    let rt = expenses(Value::Array(rows));
    assert!(rt.find(&format!("{GRID}/r{MAX_TABLE_ROWS}")).is_some());
    assert!(
        rt.find(&format!("{GRID}/r{}", MAX_TABLE_ROWS + 1))
            .is_none()
    );
    assert!(a11y(&rt).contains("25 more rows not shown"));
}

#[test]
fn many_tables_bound_to_one_array_share_a_cell_budget() {
    // A List whose template is a Table bound to one absolute rows array,
    // repeated over many items. Without a shared budget that's millions of cells from one call.
    let rows: Vec<Value> = (0..MAX_TABLE_ROWS)
        .map(|i| Value::Array((0..12).map(|c| json!(format!("{i}.{c}"))).collect()))
        .collect();
    let items: Vec<Value> = (0..40).map(|i| json!(i)).collect();
    let rt = draw(
        json!([
            {"id": "root", "component": "List", "children": {"componentId": "t", "path": "/items"}},
            table(json!({"columns": cols(12), "rows": {"@path": "/rows"}}))
        ])
        .as_array()
        .map(|a| {
            let mut a = a.clone();
            a[1]["id"] = json!("t");
            Value::Array(a)
        })
        .unwrap(),
        json!({"rows": rows, "items": items}),
    );
    let t = a11y(&rt);
    let cells = t.matches("\"cell\"").count() + t.matches("\"column-header\"").count();
    assert!(cells > 0, "the first table is drawn");
    assert!(
        cells <= MAX_DRAWN_CELLS,
        "{cells} cells drawn, more than {MAX_DRAWN_CELLS}"
    );
    assert!(
        t.contains("1 more row not shown"),
        "the first table counts what it left out"
    );
    assert!(
        t.contains("isn't shown"),
        "later tables say why they're empty"
    );
}

#[test]
fn titles_and_captions_are_cut_like_cells() {
    let long = "x".repeat(MAX_CELL_CHARS * 5);
    let rt = draw(
        json!([table(json!({
            "columns": [{"key": "a", "title": {"@path": "/t"}}],
            "rows": [["1"]],
            "caption": {"@path": "/t"}
        }))]),
        json!({"t": format!("line\n{long}")}),
    );
    let t = a11y(&rt);
    assert!(
        !t.contains(&"x".repeat(MAX_CELL_CHARS + 1)),
        "cut to {MAX_CELL_CHARS}"
    );
    assert!(t.contains("line x"), "on one line");
}

#[test]
fn a_kept_table_saves_and_comes_back_with_its_rows() {
    for rows in [
        json!([{"d": "Dec 23", "a": 12.5}, ["Dec 24", 30]]),
        json!({"@path": "/rows"}),
    ] {
        let mut ui = UiState::new(Limits::V1);
        let p = parse(
            json!({"version": "1.0", "createSurface": {"surfaceId": "t", "components": [
            table(json!({"columns": [{"key": "d", "title": "Date"}, {"key": "a", "title": "Amount"}],
                         "rows": rows, "caption": "Dec"}))
        ], "dataModel": {"rows": [{"d": "Dec 23", "a": 12.5}, {"d": "Dec 24", "a": 30}]}}}),
        );
        ui.apply(&agent(), &p).unwrap();
        // Saved the way a kept card is, and opened again.
        let text = ui.snapshot("t").unwrap().to_string();
        let back = mm_ui::parse_text(&text, &Limits::V1).unwrap();
        let mut again = UiState::new(Limits::V1);
        again.apply(&mm_ui::AgentId::new("note"), &back).unwrap();
        let mut rt = Runtime::new(
            S { ui: again },
            view,
            (720.0, 900.0),
            Env {
                system_dark: false,
                scale: 2.0,
            },
        );
        settle(&mut rt);
        assert!(rt.find(&format!("{GRID}/r2")).is_some(), "{rows}");
        let t = a11y(&rt);
        assert!(t.contains("Dec 24") && t.contains("30") && t.contains("Dec"));
    }
}

#[test]
fn header_cells_are_column_headers_to_screen_readers() {
    let rt = expenses(json!([{"d": "Dec 21", "w": "Groceries", "a": 42.1}]));
    let t = a11y(&rt);
    assert_eq!(t.matches("\"column-header\"").count(), 3, "{t}");
}
