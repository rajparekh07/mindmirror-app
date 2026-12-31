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
    for width in [
        json!(0),
        json!(-5),
        json!(101),
        json!("40%"),
        json!(null),
        json!({"@path": "/w"}),
    ] {
        let e = err(json!({"columns": [{"key": "a", "title": "A", "width": width}], "rows": []}));
        assert_at(
            &e,
            ErrorCode::ValidationFailed,
            &format!("{AT}/columns/0/width"),
        );
        assert_has(&e, ErrorCode::ValidationFailed, "percent");
    }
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
    const SETTLE_FRAMES: usize = 40;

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
    draw_at(720.0, components, data)
}

/// [`draw`] in a window this wide.
fn draw_at(width: f32, components: Value, data: Value) -> Runtime<S> {
    let mut ui = UiState::new(Limits::default());
    let p = parse(json!({"version": "1.0", "createSurface": {
        "surfaceId": "t", "components": components, "dataModel": data
    }}));
    ui.apply(&agent(), &p).expect("applies");
    let mut rt = Runtime::new(
        S { ui },
        view,
        (width, 900.0),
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

// ---------------------------------------------------------------------------------------------
// Column widths
// ---------------------------------------------------------------------------------------------

/// The columns of a table with these widths, `None` for a column without one.
fn wide(widths: &[Option<f64>]) -> Value {
    Value::Array(
        widths
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let mut c = json!({"key": format!("c{i}"), "title": format!("C{i}")});
                if let Some(w) = w {
                    c["width"] = json!(w);
                }
                c
            })
            .collect(),
    )
}

/// Where every cell is, as `[left, right]`, a row at a time: the boxes the text sits in.
fn drawn_cells(rt: &Runtime<S>) -> Vec<Vec<[f32; 2]>> {
    fn rows(v: &Value, out: &mut Vec<Vec<[f32; 2]>>) {
        let role = |v: &Value| v["role"].as_str().unwrap_or("").to_owned();
        let children = v["children"].as_array().map_or(&[][..], Vec::as_slice);
        let cells: Vec<[f32; 2]> = children
            .iter()
            .filter(|c| matches!(role(c).as_str(), "cell" | "column-header"))
            .map(|c| {
                let at = |i: usize| c["bounds"][i].as_f64().expect("a cell has bounds") as f32;
                [at(0), at(0) + at(2)]
            })
            .collect();
        if !cells.is_empty() {
            out.push(cells);
        }
        for c in children {
            rows(c, out);
        }
    }
    let mut out = Vec::new();
    let tree = serde_json::from_str(&rt.accessibility_json().to_string()).unwrap();
    rows(&tree, &mut out);
    assert!(!out.is_empty(), "{tree}");
    out
}

/// Every row's cells sit side by side, fill the table to its end and no further, and end where
/// the edges to drag are.
fn holds_together(rt: &Runtime<S>) {
    let frame = rt.presented(GRID).unwrap().0;
    let edges = cells_of(rt, 0);
    for row in drawn_cells(rt) {
        assert_eq!(row.len(), edges.len());
        for (cell, edge) in row.iter().zip(&edges) {
            assert!(
                (cell[0] - edge[0]).abs() < 1.1 && (cell[1] - edge[0] - edge[2]).abs() < 1.1,
                "{row:?} and {edges:?}"
            );
        }
        let end = row.last().unwrap()[1];
        assert!(
            (end - frame[0] - frame[2]).abs() < 2.1,
            "{end} in {frame:?}"
        );
    }
}

/// Where each column is, by the strip of its edges, over row `r`.
fn cells_of<P: 'static>(rt: &Runtime<P>, r: usize) -> Vec<[f32; 4]> {
    (0..)
        .map_while(|c| rt.presented(&format!("{GRID}/edges/c{c}")))
        .map(|(e, _)| {
            let row = rt.presented(&format!("{GRID}/r{r}")).unwrap().0;
            [e[0], row[1], e[2], row[3]]
        })
        .collect()
}

/// Each column's share of the table, in percent.
fn shares(rt: &Runtime<S>) -> Vec<f32> {
    let cells = cells_of(rt, 0);
    let total: f32 = cells.iter().map(|c| c[2]).sum();
    cells.iter().map(|c| c[2] / total * 100.0).collect()
}

/// The widths the card holds, as the note would keep them.
fn saved(rt: &Runtime<S>) -> Vec<Option<f64>> {
    let snap = rt.state.ui.snapshot("t").unwrap();
    snap.pointer("/createSurface/components/0/columns")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|c| c.get("width").and_then(Value::as_f64))
        .collect()
}

fn near(got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 0.6, "{got:?}, not {want:?}");
    }
}

/// The middle of the edge at the right of column `c`.
fn edge(rt: &Runtime<S>, c: usize) -> (f32, f32) {
    let [x, y, w, h] = rt
        .presented(&format!("{GRID}/edges/c{c}/edge{c}"))
        .unwrap()
        .0;
    (x + w / 2.0, y + h / 2.0)
}

fn drag(rt: &mut Runtime<S>, c: usize, dx: f32) {
    let (x, y) = edge(rt, c);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for step in 1..=4 {
        rt.pointer_move(x + dx * step as f32 / 4.0, y);
        settle(rt);
    }
    rt.pointer_up(x + dx, y);
    settle(rt);
}

#[test]
fn set_widths_are_shares_of_the_table() {
    let rt = draw(
        json!([table(
            json!({"columns": wide(&[Some(20.0), Some(50.0), Some(30.0)]), "rows": [["a", "b", "c"]]})
        )]),
        json!({}),
    );
    near(&shares(&rt), &[20.0, 50.0, 30.0]);
    // Fewer or more than 100 in all: in proportion, still filling the table.
    for scale in [0.5, 1.9] {
        let w = [20.0, 50.0, 30.0].map(|w| Some(w * scale));
        let rt = draw(
            json!([table(
                json!({"columns": wide(&w), "rows": [["a", "b", "c"]]})
            )]),
            json!({}),
        );
        near(&shares(&rt), &[20.0, 50.0, 30.0]);
        holds_together(&rt);
    }
}

#[test]
fn columns_without_a_width_share_the_rest_and_never_disappear() {
    let one = draw(
        json!([table(
            json!({"columns": wide(&[Some(60.0), None, None]), "rows": [["a", "b", "c"]]})
        )]),
        json!({}),
    );
    near(&shares(&one), &[60.0, 20.0, 20.0]);
    holds_together(&one);
    let all = draw(
        json!([table(
            json!({"columns": wide(&[Some(100.0), None, None]), "rows": [["a", "b", "c"]]})
        )]),
        json!({}),
    );
    let s = shares(&all);
    assert!(s[1] > 5.0 && s[2] > 5.0, "{s:?}");
}

#[test]
fn columns_fit_whats_in_them_when_no_width_is_set() {
    let long = "A long description that goes on well past one line of the table, because someone \
                had a lot to say about what they bought that day and where";
    let rt = expenses(json!([
        {"d": "Dec 21", "w": long, "a": "€1,042.10"},
        {"d": "Dec 23", "w": "Lunch", "a": "€12.50"}
    ]));
    let s = cells_of(&rt, 0);
    // The date and the amount stay on one line: the row without the long text is one line high.
    let short = rt.presented(&format!("{GRID}/r2")).unwrap().0[3];
    let tall = rt.presented(&format!("{GRID}/r1")).unwrap().0[3];
    assert!(short < 40.0, "one line, not {short}");
    assert!(tall > short, "the description wraps");
    assert!(s[1][2] > s[0][2] * 3.0 && s[1][2] > s[2][2] * 3.0, "{s:?}");
}

#[test]
fn many_columns_or_long_words_stay_inside_the_table() {
    let row: Vec<Value> = (0..MAX_TABLE_COLUMNS)
        .map(|i| json!(format!("{i}{}", "unbreakable".repeat(9))))
        .collect();
    for widths in [
        vec![None; MAX_TABLE_COLUMNS],
        (0..MAX_TABLE_COLUMNS)
            .map(|i| (i % 2 == 0).then_some(90.0))
            .collect(),
    ] {
        let rt = draw(
            json!([table(json!({"columns": wide(&widths), "rows": [row]}))]),
            json!({}),
        );
        let frame = rt.presented(GRID).unwrap().0;
        let cells = cells_of(&rt, 1);
        let last = cells.last().unwrap();
        assert!(
            last[0] + last[2] <= frame[0] + frame[2] + 0.5,
            "{last:?} in {frame:?}"
        );
        assert!(cells.iter().all(|c| c[2] > 20.0), "{cells:?}");
        holds_together(&rt);
    }
}

fn three() -> Runtime<S> {
    draw(
        json!([table(
            json!({"columns": wide(&[Some(25.0), Some(50.0), Some(25.0)]), "rows": [["a", "b", "c"]]})
        )]),
        json!({}),
    )
}

#[test]
fn a_width_too_small_for_a_cell_gets_room_from_the_wide_ones() {
    for widths in [
        vec![Some(1.0), Some(98.0), Some(1.0)],
        vec![Some(1.0), Some(100.0), None],
        vec![Some(1.0), None],
        vec![Some(1.0); MAX_TABLE_COLUMNS],
    ] {
        let row = vec!["some words"; widths.len()];
        for window in [720.0, 236.0] {
            let rt = draw_at(
                window,
                json!([table(json!({"columns": wide(&widths), "rows": [row]}))]),
                json!({}),
            );
            holds_together(&rt);
            assert!(cells_of(&rt, 0).iter().all(|c| c[2] > 12.0));
        }
    }
}

#[test]
fn a_column_an_agent_adds_beside_dragged_ones_gives_way_enough() {
    let mut rt = three();
    drag(&mut rt, 0, 60.0);
    holds_together(&rt);
    let mut columns: Vec<Option<f64>> = saved(&rt);
    columns.push(None);
    for word in ["OK", "Groceries", "Something longer to say"] {
        let p = parse(
            json!({"version": "1.0", "updateComponents": {"surfaceId": "t", "components": [
            table(json!({"columns": wide(&columns), "rows": [["a", "b", "c", word]]}))]}}),
        );
        rt.state.ui.edit("t", &p).unwrap();
        rt.invalidate();
        settle(&mut rt);
        holds_together(&rt);
    }
}

#[test]
fn dragging_an_edge_moves_it_and_is_kept_with_the_card() {
    let mut rt = three();
    let before = cells_of(&rt, 0);
    drag(&mut rt, 0, 60.0);
    let after = cells_of(&rt, 0);
    assert!((after[0][2] - before[0][2] - 60.0).abs() < 1.5, "{after:?}");
    assert!((after[1][2] - before[1][2] + 60.0).abs() < 1.5, "{after:?}");
    assert!(
        (after[2][2] - before[2][2]).abs() < 1.5,
        "the third stays put"
    );

    // Saved, read back and drawn the same.
    let text = rt.state.ui.snapshot("t").unwrap().to_string();
    let back = mm_ui::parse_text(&text, &Limits::V1).unwrap();
    let mut again = UiState::new(Limits::V1);
    again.apply(&mm_ui::AgentId::new("note"), &back).unwrap();
    rt.state.ui = again;
    rt.invalidate();
    settle(&mut rt);
    near(
        &shares(&rt),
        &after
            .iter()
            .map(|c| c[2] / after.iter().map(|c| c[2]).sum::<f32>() * 100.0)
            .collect::<Vec<_>>(),
    );
}

#[test]
fn a_table_nobody_sized_can_be_dragged_and_keeps_every_column() {
    let mut rt = expenses(json!([{"d": "Dec 21", "w": "Groceries for the week", "a": 42.1}]));
    let before = cells_of(&rt, 0);
    assert_eq!(saved(&rt), [None, None, None]);
    drag(&mut rt, 1, -40.0);
    let after = cells_of(&rt, 0);
    assert!((after[0][2] - before[0][2]).abs() < 1.5, "{after:?}");
    assert!((after[1][2] - before[1][2] + 40.0).abs() < 1.5, "{after:?}");
    assert!(saved(&rt).iter().all(Option::is_some));
}

#[test]
fn a_drag_is_one_change_and_stops_at_a_readable_width() {
    let mut rt = three();
    let rev = rt.state.ui.revision();
    let (x, y) = edge(&rt, 0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 30.0, y);
    settle(&mut rt);
    rt.pointer_move(x - 4000.0, y);
    settle(&mut rt);
    assert_eq!(rt.state.ui.revision(), rev, "nothing to save until it ends");
    assert_eq!(saved(&rt), [Some(25.0), Some(50.0), Some(25.0)]);
    rt.pointer_up(x - 4000.0, y);
    settle(&mut rt);
    assert_eq!(rt.state.ui.revision(), rev + 1);
    let w = cells_of(&rt, 0);
    assert!(w[0][2] > 30.0 && w[0][2] < 40.0, "{w:?}");
}

#[test]
fn a_press_on_an_edge_changes_nothing_and_a_double_click_fits_the_content_again() {
    let mut rt = three();
    let rev = rt.state.ui.revision();
    let (x, y) = edge(&rt, 0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ui.revision(), rev);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(saved(&rt), [None, None, None]);
    near(&shares(&rt), &[33.3, 33.3, 33.3]);
}

#[test]
fn an_agent_changes_a_width_and_its_card_going_ends_a_drag() {
    let mut rt = three();
    let (x, y) = edge(&rt, 0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 30.0, y);
    settle(&mut rt);
    let p = parse(json!({"version": "1.0", "deleteSurface": {"surfaceId": "t"}}));
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    rt.pointer_move(x + 60.0, y);
    rt.pointer_up(x + 60.0, y);
    settle(&mut rt);
    assert!(rt.state.ui.snapshot("t").is_none());

    let mut rt = three();
    let p = parse(
        json!({"version": "1.0", "updateComponents": {"surfaceId": "t", "components": [
        table(json!({"columns": wide(&[Some(10.0), Some(80.0), Some(10.0)]), "rows": [["a", "b", "c"]]}))]}}),
    );
    rt.state.ui.edit("t", &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    near(&shares(&rt), &[10.0, 80.0, 10.0]);
}
