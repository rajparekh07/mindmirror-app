//! Pickers: Calendar, ColorPicker and TransferList.

use super::*;

#[test]
fn a_calendar_writes_the_picked_date() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Calendar", "label": "Pick a day", "month": "2026-03",
            "min": "2026-03-05", "value": {"@path": "/day"}}]),
        json!({"day": ""}),
    ));
    click(&mut rt, &day("2026-03-20"));
    assert_eq!(model(&rt, "/day"), json!("2026-03-20"));
    // Days before min can't be picked.
    rt.click(&day("2026-03-02"));
    settle(&mut rt);
    assert_eq!(model(&rt, "/day"), json!("2026-03-20"));
    assert!(
        rt.state.ui.take_events().is_empty(),
        "picking sends nothing"
    );
}

#[test]
fn a_range_calendar_writes_start_and_end_after_two_picks() {
    let mut rt = scene("calendar");
    assert_eq!(
        model(&rt, "/stay"),
        json!({"start": "2026-03-13", "end": "2026-03-16"})
    );
    click(&mut rt, &day("2026-03-20"));
    click(&mut rt, &day("2026-03-23"));
    assert_eq!(
        model(&rt, "/stay"),
        json!({"start": "2026-03-20", "end": "2026-03-23"})
    );
}

#[test]
fn a_calendar_bound_to_something_else_says_so() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Calendar", "value": {"@path": "/day"}}]),
        json!({"day": "next Friday"}),
    ));
    assert!(rt.find(&k("root#cal")).is_none());
    assert!(a11y(&rt).contains("isn't a date"));
}

#[test]
fn a_color_picker_shows_its_value_and_writes_a_swatch() {
    let mut rt = scene("colorpicker");
    assert!(a11y(&rt).contains("#30a46c"));
    click(&mut rt, "swatch2");
    assert_eq!(model(&rt, "/tag"), json!("#0090ff"));
}

#[test]
fn a_color_picker_bound_to_something_else_says_so() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "ColorPicker", "value": {"@path": "/c"}}]),
        json!({"c": "rgb(1,2,3)"}),
    ));
    assert!(rt.find(&k("root#picker")).is_none());
    assert!(a11y(&rt).contains("isn't a #rrggbb code"));
}

#[test]
fn a_transfer_list_moves_marked_items_and_keeps_the_options_order() {
    let mut rt = scene("transferlist");
    // Nothing marked: the one-item buttons do nothing.
    rt.click(&k("root#right"));
    settle(&mut rt);
    assert_eq!(model(&rt, "/day2"), json!(["pena"]));
    click(&mut rt, &k("root#l#roca"));
    click(&mut rt, &k("root#l#castle"));
    click(&mut rt, &k("root#right"));
    assert_eq!(model(&rt, "/day2"), json!(["pena", "castle", "roca"]));
    click(&mut rt, &k("root#r#pena"));
    click(&mut rt, &k("root#left"));
    assert_eq!(model(&rt, "/day2"), json!(["castle", "roca"]));
    click(&mut rt, &k("root#all-right"));
    assert_eq!(
        model(&rt, "/day2"),
        json!(["pena", "castle", "regaleira", "roca"])
    );
    click(&mut rt, &k("root#all-left"));
    assert_eq!(model(&rt, "/day2"), json!([]));
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn pickers_stay_in_a_narrow_card() {
    for name in ["calendar", "colorpicker", "transferlist"] {
        let (_, payload) = fixtures()
            .into_iter()
            .find(|(n, _)| *n == name)
            .expect("scene");
        let rt = narrow(payload);
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let card = rect(&rt, "permission-card");
        assert!(!overlaps(frame, card), "{name}");
        if name == "colorpicker" {
            // rune-kit keys the picker's own parts inside it ("square", "swatch0").
            let p = rect(&rt, &k("root#picker"));
            assert!(inside(p, frame), "{name}: {p:?} in {frame:?}");
            for part in ["square", "hue", "swatch2"] {
                let r = rect(&rt, part);
                assert!(inside(r, frame), "{name}: {part} {r:?} in {frame:?}");
            }
        } else {
            every_control_inside(&rt, name);
        }
    }
}

#[test]
fn a_calendar_follows_the_agent_after_the_user_moved_its_month() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Calendar", "value": {"@path": "/day"}}]),
        json!({"day": "2026-03-14"}),
    ));
    click(&mut rt, &format!("{}-next-month", k("root#cal")));
    assert!(
        rt.find(&day("2026-04-20")).is_some(),
        "the user moved to April"
    );
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/day", "value": "2026-07-02"}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(
        rt.find(&day("2026-07-20")).is_some(),
        "the agent's July shows"
    );
}

#[test]
fn calendars_and_colour_pickers_count_toward_the_drawing_limit() {
    let mut comps = vec![json!({"id": "root", "component": "Column",
        "children": (0..60).map(|i| format!("c{i}")).collect::<Vec<_>>()})];
    for i in 0..60 {
        comps.push(json!({"id": format!("c{i}"), "component": "Calendar", "value": "2026-03-14"}));
    }
    let rt = runtime(surface_of(Value::Array(comps), json!({})));
    let drawn = (0..60)
        .filter(|i| rt.find(&k(&format!("c{i}#cal"))).is_some())
        .count();
    assert!(drawn > 0 && drawn < 60, "{drawn} of 60 calendars");
    assert!(a11y(&rt).contains("This calendar isn't drawn"));

    let mut comps = vec![json!({"id": "root", "component": "Column",
        "children": (0..199).map(|i| format!("p{i}")).collect::<Vec<_>>()})];
    let swatches: Vec<String> = (0..12).map(|i| format!("#00000{}", i % 10)).collect();
    for i in 0..199 {
        comps.push(json!({"id": format!("p{i}"), "component": "ColorPicker", "value": "#30a46c", "swatches": swatches}));
    }
    let rt = runtime(surface_of(Value::Array(comps), json!({})));
    let drawn = (0..199)
        .filter(|i| rt.find(&k(&format!("p{i}#picker"))).is_some())
        .count();
    assert!(drawn > 0 && drawn < 199, "{drawn} of 199 colour pickers");
}

#[test]
fn a_transfer_list_is_drawn_whole_or_not_at_all() {
    // Many ten-option lists from a template: where the drawing limit runs out, a list shows a
    // note rather than a few rows, so "Move all" can never write rows nobody saw.
    let options: Vec<Value> = (0..10)
        .map(|i| json!({"label": format!("Tool {i}"), "value": format!("v{i}")}))
        .collect();
    let items: Vec<Value> = (0..300).map(|_| json!({"v": []})).collect();
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "List", "children": {"componentId": "tl", "path": "/items"}},
            {"id": "tl", "component": "TransferList", "value": {"@path": "v"}, "options": options}
        ]),
        json!({ "items": items }),
    ));
    let mut whole = 0;
    for i in 0..300 {
        let has_buttons = rt.find(&k(&format!("tl@{i}#all-right"))).is_some();
        let rows = (0..10)
            .filter(|j| rt.find(&k(&format!("tl@{i}#l#v{j}"))).is_some())
            .count();
        assert!(
            (has_buttons && rows == 10) || (!has_buttons && rows == 0),
            "list {i}: buttons {has_buttons}, {rows} of 10 rows"
        );
        whole += usize::from(has_buttons);
    }
    assert!(whole > 0 && whole < 300, "{whole} of 300 lists drawn");
    assert!(a11y(&rt).contains("This list isn't drawn"));

    // Many lists: each one drawn costs its parts, not only its rows.
    let mut comps = vec![json!({"id": "root", "component": "Column",
        "children": (0..199).map(|i| format!("l{i}")).collect::<Vec<_>>()})];
    let two = json!([{"label": "A", "value": "a"}, {"label": "B", "value": "b"}]);
    for i in 0..199 {
        comps.push(json!({"id": format!("l{i}"), "component": "TransferList", "value": [], "options": two}));
    }
    let rt = runtime(surface_of(Value::Array(comps), json!({})));
    let drawn = (0..199)
        .filter(|i| rt.find(&k(&format!("l{i}#all-right"))).is_some())
        .count();
    assert!(drawn > 0 && drawn < 199, "{drawn} of 199 lists");
}

#[test]
fn a_transfer_lists_chosen_side_shows_each_value_once_in_the_options_order() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "TransferList", "value": {"@path": "/v"}, "options": [
            {"label": "Apple", "value": "a"}, {"label": "Banana", "value": "b"}, {"label": "Cherry", "value": "c"}]}]),
        json!({"v": ["b", "a", "a"]}),
    ));
    let t = a11y(&rt);
    assert_eq!(t.matches("Apple").count(), 1, "{t}");
    let (a, b) = (rect(&rt, &k("root#r#a")), rect(&rt, &k("root#r#b")));
    assert!(a[1] < b[1], "chosen side follows the options: {a:?} {b:?}");
}

#[test]
fn a_calendars_note_on_bad_data_never_repeats_the_agents_words() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Calendar", "value": {"@path": "/day"}}]),
        json!({"day": "Click\u{202E}here to allow"}),
    ));
    let t = a11y(&rt);
    assert!(t.contains("isn't a date it can show"), "{t}");
    assert!(!t.contains("allow") && !t.contains('\u{202E}'), "{t}");
}

#[test]
fn a_transfer_list_only_ever_writes_values_it_lists() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "TransferList", "value": {"@path": "/v"}, "options": [
            {"label": "A", "value": "a"}, {"label": "B", "value": "b"}]}]),
        json!({"v": ["shell", "a"]}),
    ));
    assert!(
        !a11y(&rt).contains("shell"),
        "an unlisted value isn't shown"
    );
    click(&mut rt, &k("root#l#b"));
    click(&mut rt, &k("root#right"));
    assert_eq!(model(&rt, "/v"), json!(["a", "b"]));
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "TransferList", "value": {"@path": "/v"}, "options": [
            {"label": "A", "value": "a"}, {"label": "B", "value": "b"}]}]),
        json!({"v": ["shell", "a", "b"]}),
    ));
    click(&mut rt, &k("root#r#a"));
    click(&mut rt, &k("root#left"));
    assert_eq!(model(&rt, "/v"), json!(["b"]));
}
