//! Charts: Chart in every kind, Gauge and Sparkline.

use super::*;

#[test]
fn a_chart_draws_its_data_and_follows_the_data_model() {
    let mut rt = scene("chart");
    assert!(rt.find(&k("root#chart")).is_some());
    assert!(a11y(&rt).contains("Rain by month"));
    // Data that turns into the wrong shape draws a note, not a broken chart.
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/rain", "value": "lots"}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&k("root#chart")).is_none());
    assert!(a11y(&rt).contains("isn't in the shape it needs"));
    // A line chart with two series.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "line", "label": "Prices", "x": "day",
            "series": ["hotel", "flat"], "data": [{"day": "Fri", "hotel": 140, "flat": 90}, {"day": "Sat", "hotel": 180, "flat": 95}]}]),
        json!({}),
    ));
    assert!(rt.find(&k("root#chart")).is_some());
}

#[test]
fn round_charts_read_every_share_and_show_a_legend() {
    for kind in ["pie", "donut"] {
        let rt = runtime(surface_of(
            json!([{"id": "root", "component": "Chart", "kind": kind, "label": "How people found us",
                "x": "via", "series": ["n"], "data": shares()}]),
            json!({}),
        ));
        let t = a11y(&rt);
        assert!(
            t.contains("How people found us. Email: 40 (40%); Ads: 35 (35%); Friends: 25 (25%)"),
            "{kind}: {t}"
        );
        assert!(rt.find(&k("root#chart")).is_some(), "{kind} is drawn");
    }
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "radial", "label": "Steps by day",
            "x": "via", "series": ["n"], "data": shares()}]),
        json!({}),
    ));
    assert!(a11y(&rt).contains("Steps by day. Email: 40; Ads: 35; Friends: 25"));
}

#[test]
fn an_area_chart_reads_every_value() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "area", "label": "Rain and snow (mm)",
            "x": "m", "series": ["rain", "snow"],
            "data": [{"m": "Jan", "rain": 70, "snow": 12.5}, {"m": "Feb", "rain": 50, "snow": 0}]}]),
        json!({}),
    ));
    let t = a11y(&rt);
    assert!(
        t.contains("Rain and snow (mm). Jan: rain 70, snow 12.5; Feb: rain 50, snow 0"),
        "{t}"
    );
}

#[test]
fn bound_chart_data_that_breaks_the_rules_shows_a_fixed_note() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "pie", "label": "Split", "x": "via",
            "series": ["n"], "data": {"@path": "/d"}}]),
        json!({"d": [{"via": "Me\u{202E}", "n": 5}, {"via": "You", "n": -5}]}),
    ));
    let t = a11y(&rt);
    assert!(t.contains("isn't in the shape it needs"), "{t}");
    assert!(!t.contains('\u{202E}'), "{t}");
    assert!(rt.find(&k("root#chart")).is_none());
}

#[test]
fn a_gauge_reads_its_value_and_its_ends() {
    let rt = scene("gauge");
    let t = a11y(&rt);
    assert!(
        t.contains("Trip budget used: 72%, on a scale from 0 to 100"),
        "{t}"
    );
    // A value past the ends is drawn at the end, and the number is read as it is.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Gauge", "label": "Speed", "value": {"@path": "/v"}, "min": 0, "max": 120}]),
        json!({"v": 150.256}),
    ));
    assert!(a11y(&rt).contains("Speed: 150.26, on a scale from 0 to 120"));
    // No number yet: a note, never a made-up value.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Gauge", "label": "Speed", "value": {"@path": "/v"}}]),
        json!({}),
    ));
    assert!(a11y(&rt).contains("has no number to show yet"));
}

#[test]
fn a_sparkline_reads_where_the_trend_starts_ends_and_peaks() {
    let rt = scene("sparkline");
    let t = a11y(&rt);
    assert!(
        t.contains(
            "Lowest fare each day (EUR): 7 values, from 212 to 169, lowest 169, highest 212"
        ),
        "{t}"
    );
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Sparkline", "label": "Fares", "data": {"@path": "/f"}, "kind": "bar"}]),
        json!({"f": "not numbers"}),
    ));
    assert!(a11y(&rt).contains("needs 2 to 100 numbers"));
}

#[test]
fn charts_gauges_and_sparklines_stay_in_a_narrow_card() {
    for (c, key) in [
        (
            json!({"id": "root", "component": "Chart", "kind": "donut", "label": "Split", "x": "via", "series": ["n"], "data": shares(), "height": 240}),
            "root#chart",
        ),
        (
            json!({"id": "root", "component": "Chart", "kind": "area", "label": "Split", "x": "via", "series": ["n"], "data": shares()}),
            "root#chart",
        ),
        (
            json!({"id": "root", "component": "Gauge", "label": "Used", "value": 30, "size": 240}),
            "root",
        ),
        (
            json!({"id": "root", "component": "Sparkline", "label": "Fares", "data": [1, 5, 2, 8]}),
            "root",
        ),
    ] {
        let rt = narrow(surface_of(json!([c]), json!({})));
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let r = rect(&rt, &k(key));
        assert!(inside(r, frame), "{key}: {r:?} in {frame:?}");
        // The picture itself, not only its outer box: a circle is never cut off.
        let pictures: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.role == "img" && e.rect[2] > 0.0)
            .filter(|e| {
                e.label.as_deref().is_some_and(|l| {
                    l.starts_with("Split") || l.starts_with("Used") || l.starts_with("Fares")
                })
            })
            .collect();
        assert!(!pictures.is_empty(), "{key} draws a picture");
        for e in pictures {
            assert!(
                inside(e.rect, frame),
                "{key} picture {:?} in {frame:?}",
                e.rect
            );
            if c["kind"] == "donut" || c["component"] == "Gauge" {
                let [_, _, w, h] = e.rect;
                assert!(
                    (w - h).abs() < 1.0,
                    "{key}: a circle stays round, got {w} by {h}"
                );
            }
        }
    }
}

#[test]
fn a_small_radial_chart_grows_until_every_ring_fits() {
    let eight: Vec<Value> = (0..8)
        .map(|i| json!({"k": format!("ring {i}"), "v": i + 1}))
        .collect();
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "radial", "label": "Rings",
            "x": "k", "series": ["v"], "data": eight, "height": 80}]),
        json!({}),
    ));
    let plot = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "img" && e.label.as_deref().is_some_and(|l| l.starts_with("Rings")))
        .expect("the radial chart draws");
    // 8 rings of at least 4 points with 3 between them, plus the edge: 120 points across.
    assert!(
        plot.rect[2] >= 119.5,
        "8 rings need room, got {:?}",
        plot.rect
    );
    assert!((plot.rect[2] - plot.rect[3]).abs() < 1.0);
    let read = plot.label.unwrap_or_default();
    for i in 0..8 {
        assert!(read.contains(&format!("ring {i}")), "{read}");
    }
}

#[test]
fn round_charts_gauges_and_sparklines_count_toward_the_drawing_limit() {
    let items: Vec<Value> = (0..500).map(|_| json!({})).collect();
    for part in [
        json!({"id": "part", "component": "Chart", "kind": "pie", "label": "Split", "x": "via", "series": ["n"], "data": shares()}),
        json!({"id": "part", "component": "Gauge", "label": "Used", "value": 30}),
        json!({"id": "part", "component": "Sparkline", "label": "Fares", "data": [1, 5, 2, 8]}),
    ] {
        let mut comps =
            vec![json!({"id": "root", "component": "Column", "children": ["l0", "l1", "l2"]})];
        for i in 0..3 {
            comps.push(json!({"id": format!("l{i}"), "component": "List",
                "children": {"componentId": format!("part{i}"), "path": "/items"}}));
            let mut p = part.clone();
            p["id"] = json!(format!("part{i}"));
            comps.push(p);
        }
        let rt = runtime(surface_of(Value::Array(comps), json!({ "items": items })));
        assert!(
            a11y(&rt).contains("the card already shows as much as it can"),
            "{part}"
        );
    }
}

#[test]
fn charts_with_values_near_the_limit_still_draw_and_add_up() {
    let big = f64::from(f32::MAX);
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "pie", "label": "Huge", "x": "k", "series": ["v"],
            "data": [{"k": "A", "v": big}, {"k": "B", "v": big}, {"k": "C", "v": big}]}]),
        json!({}),
    ));
    let t = a11y(&rt);
    assert!(t.contains("A: 3.4e38 (33.33%)"), "{t}");
    assert!(
        !t.contains("(0%)") && !t.contains("NaN") && !t.contains("inf"),
        "{t}"
    );
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Chart", "kind": "area", "label": "Wide", "x": "k", "series": ["v"],
            "data": [{"k": "A", "v": -big}, {"k": "B", "v": big}]}]),
        json!({}),
    ));
    let t = a11y(&rt);
    assert!(t.contains("A: v -3.4e38; B: v 3.4e38"), "{t}");
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Sparkline", "label": "Wide", "data": [-big, big, 0]}]),
        json!({}),
    ));
    let t = a11y(&rt);
    assert!(t.contains("lowest -3.4e38, highest 3.4e38"), "{t}");
}

#[test]
fn every_chart_kind_has_a_gallery_scene() {
    for (scene, kind) in [
        ("areachart", "area"),
        ("piechart", "pie"),
        ("donutchart", "donut"),
        ("radialchart", "radial"),
    ] {
        let (_, payload) = fixtures()
            .into_iter()
            .find(|(n, _)| *n == scene)
            .expect("scene");
        assert!(
            payload
                .to_string()
                .contains(&format!("\"kind\":\"{kind}\"")),
            "{scene}"
        );
        let rt = runtime(payload);
        assert!(rt.find(&k("root#chart")).is_some(), "{scene} draws");
    }
}
