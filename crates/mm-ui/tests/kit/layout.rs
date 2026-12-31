//! Layout: Accordion, Collapsible, Tabs, Grid, Container, AspectRatio, ScrollArea, Resizable,
//! AppBar and Empty.

use super::*;

#[test]
fn tabs_is_in_mindmirrors_catalog_now() {
    let v = one(json!({"component": "Tabs", "tabs": [{"title": "A", "child": "a"}]}));
    assert!(parse_ui_show(&v, &Limits::default()).is_ok());
}

#[test]
fn an_accordion_opens_one_section_at_a_time() {
    let mut rt = scene("accordion");
    assert!(rt.find(&k("a")).is_some(), "section 0 open at first");
    assert!(rt.find(&k("b")).is_none());
    click(&mut rt, &k("root#1"));
    assert!(rt.find(&k("b")).is_some(), "section 1 opens");
    assert!(rt.find(&k("a")).is_none(), "and section 0 closes");
    click(&mut rt, &k("root#1"));
    assert!(rt.find(&k("b")).is_none(), "pressing again closes it");
    assert!(rt.state.ui.events().is_empty(), "opening sends nothing");
}

#[test]
fn a_multiple_accordion_keeps_sections_open() {
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Accordion", "multiple": true, "items": [
                {"title": "One", "child": "a"}, {"title": "Two", "child": "b"}]},
            {"id": "a", "component": "Text", "text": "A"},
            {"id": "b", "component": "Text", "text": "B"}
        ]),
        json!({}),
    ));
    click(&mut rt, &k("root#0"));
    click(&mut rt, &k("root#1"));
    assert!(rt.find(&k("a")).is_some() && rt.find(&k("b")).is_some());
}

#[test]
fn a_collapsible_shows_and_hides() {
    let mut rt = scene("collapsible");
    assert!(rt.find(&k("t")).is_none());
    click(&mut rt, &k("root#toggle"));
    assert!(rt.find(&k("t")).is_some());
    click(&mut rt, &k("root#toggle"));
    assert!(rt.find(&k("t")).is_none());
}

#[test]
fn tabs_show_one_panel_at_a_time() {
    let mut rt = scene("tabs");
    assert!(rt.find(&k("it")).is_some());
    assert!(rt.find(&k("bu")).is_none());
    click(&mut rt, &k("root#1"));
    assert!(rt.find(&k("bu")).is_some());
    assert!(rt.find(&k("it")).is_none());
    let t = a11y(&rt);
    assert!(t.contains("tab-list") && t.contains("tab-panel"), "{t}");
}

#[test]
fn a_grid_puts_children_in_equal_columns() {
    let rt = scene("grid");
    let a = rt.presented(&k("a")).expect("a").0;
    let b = rt.presented(&k("b")).expect("b").0;
    let d = rt.presented(&k("d")).expect("d").0;
    assert!((a[1] - b[1]).abs() < 1.0, "a and b share a row");
    assert!(d[1] > a[1] + a[3] - 1.0, "d wraps to the next row");
    assert!((a[2] - b[2]).abs() < 1.0, "equal widths");
    assert!(
        (a[2] - d[2]).abs() < 1.0,
        "the last row keeps the column width"
    );
}

#[test]
fn a_grid_template_draws_one_cell_per_item() {
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Grid", "columns": 2, "children": {"componentId": "cell", "path": "/items"}},
            {"id": "cell", "component": "Text", "text": {"@path": "name"}}
        ]),
        json!({"items": [{"name": "a"}, {"name": "b"}, {"name": "c"}]}),
    ));
    for i in 0..3 {
        assert!(rt.find(&k(&format!("cell@{i}"))).is_some(), "cell {i}");
    }
}

#[test]
fn a_container_keeps_its_width() {
    let rt = scene("container");
    let t = rt.presented(&k("t")).expect("t").0;
    assert!(t[2] <= 420.0 + 0.5, "width {}", t[2]);
}

#[test]
fn an_aspect_ratio_keeps_its_shape() {
    let rt = scene("aspectratio");
    let r = rt.presented(&k("root")).expect("drawn").0;
    let ratio = r[2] / r[3];
    assert!((ratio - 1.78).abs() < 0.05, "ratio {ratio} from {r:?}");
}

#[test]
fn a_scroll_area_has_its_height_and_scrolls() {
    let rt = scene("scrollarea");
    let r = rt.presented(&k("root")).expect("drawn").0;
    assert!((r[3] - 120.0).abs() < 1.0, "height {}", r[3]);
    assert!(
        rt.find(&k("row@6")).is_some(),
        "every row is there to scroll to"
    );
}

#[test]
fn a_resizable_draws_both_panes_and_its_handle() {
    let rt = scene("resizable");
    let l = rt.presented(&k("l")).expect("start").0;
    let r = rt.presented(&k("r")).expect("end").0;
    assert!(l[0] < r[0], "side by side");
    assert!(rt.find(&k("root#handle")).is_some());
}

#[test]
fn an_app_bar_and_empty_state_draw_their_actions() {
    let mut rt = scene("appbar");
    assert!(a11y(&rt).contains("Lisbon trip"));
    click(&mut rt, &k("share"));
    assert!(
        matches!(rt.state.ui.take_events().as_slice(), [UiEvent::Action { name, .. }] if name == "share")
    );
    let mut rt = scene("empty");
    assert!(a11y(&rt).contains("No trains match"));
    click(&mut rt, &k("again"));
    assert!(
        matches!(rt.state.ui.take_events().as_slice(), [UiEvent::Action { name, .. }] if name == "searchAgain")
    );
}

#[test]
fn a_resizable_and_an_aspect_ratio_cut_off_what_doesnt_fit() {
    let mut resizable = vec![
        json!({"id": "root", "component": "Resizable", "height": 80, "start": "tall", "end": "other"}),
        json!({"id": "other", "component": "Text", "text": "Other"}),
    ];
    resizable.extend(tall_column());
    let mut aspect =
        vec![json!({"id": "root", "component": "AspectRatio", "ratio": 10, "child": "tall"})];
    aspect.extend(tall_column());
    for comps in [resizable, aspect] {
        let mut rt = runtime(surface_of(Value::Array(comps), json!({})));
        let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
        let box_ = rt.presented(&k("root")).expect("box").0;
        assert!(box_[1] + box_[3] <= frame[1] + frame[3] + 0.5);
        // The last button lies past the box, so a press there, outside the agent's card,
        // reaches none of the agent's buttons.
        let last = rt.presented(&k("b39")).expect("laid out").0;
        assert!(last[1] > box_[1] + box_[3], "{last:?} is below {box_:?}");
        click_at(&mut rt, last[0] + 4.0, last[1] + last[3] / 2.0);
        assert!(rt.state.ui.take_events().is_empty());
        // Inside the box, buttons still work.
        let first = rt.presented(&k("b0")).expect("drawn").0;
        click_at(&mut rt, first[0] + 4.0, first[1] + first[3] / 2.0);
        assert!(
            matches!(rt.state.ui.take_events().as_slice(), [UiEvent::Action { name, .. }] if name == "press0")
        );
    }
}

#[test]
fn tab_and_section_headers_count_toward_the_drawing_limit() {
    // 100 accordions of 24 sections and 100 tab sets of 24 tabs, from one List each: more
    // headers than the limit allows.
    let sections: Vec<Value> = (0..24)
        .map(|i| json!({"title": format!("S{i}"), "child": format!("body{i}")}))
        .collect();
    let items: Vec<Value> = (0..100).map(|i| json!({ "n": i })).collect();
    for kind in ["Accordion", "Tabs"] {
        let part = if kind == "Accordion" {
            json!({"id": "part", "component": "Accordion", "items": sections})
        } else {
            json!({"id": "part", "component": "Tabs", "tabs": sections})
        };
        let mut comps = vec![
            json!({"id": "root", "component": "List", "children": {"componentId": "part", "path": "/items"}}),
            part,
        ];
        comps.extend(
            (0..24).map(|i| json!({"id": format!("body{i}"), "component": "Text", "text": "B"})),
        );
        let rt = runtime(surface_of(Value::Array(comps), json!({ "items": items })));
        let drawn: usize = (0..100)
            .flat_map(|i| (0..24).map(move |j| (i, j)))
            .filter(|(i, j)| rt.find(&k(&format!("part@{i}#{j}"))).is_some())
            .count();
        assert!(
            drawn <= mm_ui::render::MAX_DRAWN,
            "{kind}: {drawn} headers drawn"
        );
        assert!(drawn > 0, "{kind}: some are drawn");
    }
}

#[test]
fn tabs_and_dragging_a_split_send_nothing_and_forget_their_state_with_the_surface() {
    let mut rt = scene("tabs");
    click(&mut rt, &k("root#1"));
    assert!(rt.state.ui.take_events().is_empty(), "switching tabs");
    let mut rt = scene("resizable");
    let h = rt.presented(&k("root#handle")).expect("handle").0;
    let (x, y) = (h[0] + h[2] / 2.0, h[1] + h[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 60.0, y);
    rt.pointer_up(x + 60.0, y);
    settle(&mut rt);
    assert!(rt.state.ui.take_events().is_empty(), "dragging the split");
    let moved = rt.presented(&k("root#handle")).expect("handle").0;
    assert!(
        moved[0] > h[0] + 20.0,
        "the split moved: {h:?} to {moved:?}"
    );
    // Removing the surface forgets where the split was: made again, it starts where the agent
    // put it.
    let gone = parse(json!({"version": "1.0", "deleteSurface": {"surfaceId": SURFACE}}));
    rt.state.ui.apply(&agent(), &gone).unwrap();
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "resizable")
        .expect("scene");
    rt.state.ui.apply(&agent(), &parse(payload)).unwrap();
    rt.invalidate();
    settle(&mut rt);
    let again = rt.presented(&k("root#handle")).expect("handle").0;
    assert!((again[0] - h[0]).abs() < 1.0, "{again:?} is back at {h:?}");
}
