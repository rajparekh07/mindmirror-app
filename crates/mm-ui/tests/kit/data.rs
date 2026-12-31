//! Data: DescriptionList, Timeline, Carousel and TreeView.

use super::*;

#[test]
fn a_description_list_and_a_timeline_show_their_items() {
    let rt = scene("descriptionlist");
    let t = a11y(&rt);
    assert!(
        t.contains("Check-in") && t.contains("Double, garden view"),
        "{t}"
    );
    assert!(t.contains('3'), "the bound detail: {t}");
    let rt = scene("timeline");
    let t = a11y(&rt);
    assert!(
        t.contains("Booked the flight")
            && t.contains("Fri 07:40")
            && t.contains("They said by noon."),
        "{t}"
    );
}

#[test]
fn a_carousel_shows_one_slide_and_moves_without_sending() {
    let mut rt = scene("carousel");
    assert!(rt.find(&k("h1")).is_some());
    assert!(rt.find(&k("h2")).is_none());
    click(&mut rt, &k("root#next"));
    assert!(rt.find(&k("h2")).is_some() && rt.find(&k("h1")).is_none());
    click(&mut rt, &k("root#dot2"));
    assert!(rt.find(&k("h3")).is_some());
    assert!(a11y(&rt).contains("slide 3 of 3"));
    click(&mut rt, &k("root#prev"));
    assert!(rt.find(&k("h2")).is_some());
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn a_tree_opens_and_closes_branches_and_sends_the_picked_value() {
    let mut rt = scene("treeview");
    // Lisbon is open at first.
    assert!(rt.find(&k("root#alfama")).is_some());
    click(&mut rt, &k("root#alfama"));
    assert_eq!(picks(&mut rt), vec!["openPlace:alfama"]);
    click(&mut rt, &k("root#lisbon#toggle"));
    assert!(rt.find(&k("root#alfama")).is_none(), "closed");
    click(&mut rt, &k("root#lisbon#toggle"));
    assert!(rt.find(&k("root#alfama")).is_some(), "open again");
    // With no action, picking only selects.
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "TreeView", "items": [{"label": "A", "value": "a"}]}]),
        json!({}),
    ));
    click(&mut rt, &k("root#a"));
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn data_components_stay_in_a_narrow_card() {
    for name in [
        "chart",
        "descriptionlist",
        "timeline",
        "carousel",
        "treeview",
    ] {
        let (_, payload) = fixtures()
            .into_iter()
            .find(|(n, _)| *n == name)
            .expect("scene");
        let rt = narrow(payload);
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let card = rect(&rt, "permission-card");
        assert!(!overlaps(frame, card), "{name}");
        if name == "chart" {
            let c = rect(&rt, &k("root#chart"));
            assert!(inside(c, frame), "{name}: {c:?} in {frame:?}");
        } else if name != "descriptionlist" && name != "timeline" {
            every_control_inside(&rt, name);
        }
    }
}

#[test]
fn charts_and_description_lists_count_toward_the_drawing_limit() {
    let rows: Vec<Value> = (0..100).map(|i| json!({"m": i, "v": i})).collect();
    let mut comps = vec![json!({"id": "root", "component": "Column",
        "children": (0..30).map(|i| format!("c{i}")).collect::<Vec<_>>()})];
    for i in 0..30 {
        comps.push(
            json!({"id": format!("c{i}"), "component": "Chart", "label": format!("Chart {i}"),
            "x": "m", "series": ["v"], "data": rows}),
        );
    }
    let rt = runtime(surface_of(Value::Array(comps), json!({})));
    let drawn = (0..30)
        .filter(|i| rt.find(&k(&format!("c{i}#chart"))).is_some())
        .count();
    assert!(drawn > 0 && drawn <= 10, "{drawn} charts of 200 marks each");
    assert!(a11y(&rt).contains("This chart isn't drawn"));

    let items: Vec<Value> = (0..50)
        .map(|i| json!({"term": format!("T{i}"), "detail": "d"}))
        .collect();
    let mut comps = vec![json!({"id": "root", "component": "Column",
        "children": (0..60).map(|i| format!("l{i}")).collect::<Vec<_>>()})];
    for i in 0..60 {
        comps.push(json!({"id": format!("l{i}"), "component": "DescriptionList", "items": items}));
    }
    let rt = runtime(surface_of(Value::Array(comps), json!({})));
    let shown = a11y(&rt).matches("\"T49\"").count();
    assert!(shown < 60, "{shown} of 60 lists drew their last item");
}

#[test]
fn a_trees_open_list_is_short_and_each_value_counts_once() {
    let item = json!([{"label": "A", "value": "a", "children": [{"label": "B", "value": "b"}]}]);
    let err = parse_err(one(
        json!({"component": "TreeView", "items": item, "open": vec!["a"; 201]}),
    ));
    assert!(
        err.errors()
            .iter()
            .any(|e| e.message.contains("values of items open at first")),
        "{err}"
    );
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "TreeView", "items": item, "open": vec!["a"; 200]}]),
        json!({}),
    ));
    assert!(rt.find(&k("root#b")).is_some(), "open, once");
}

#[test]
fn tree_values_that_look_alike_keep_their_own_rows() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "TreeView", "action": {"event": {"name": "p"}}, "items": [
            {"label": "Slash", "value": "a/b"}, {"label": "Under", "value": "a_b"},
            {"label": "C", "value": "c", "children": [{"label": "D", "value": "d"}]},
            {"label": "Fake toggle", "value": "c#toggle"}]}]),
        json!({}),
    ));
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|key| key.starts_with(&k("root#")))
        .collect();
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "{keys:?}");
    click(&mut rt, &k("root#c#toggle"));
    assert!(rt.find(&k("root#d")).is_some(), "the real toggle opens C");
    assert!(rt.state.ui.take_events().is_empty(), "and sends nothing");
}
