//! Overlays: Dialog, AlertDialog, Popover, HoverCard, Sheet, Toast and Backdrop open inside
//! the agent's surface and stay in it.

use super::*;

/// `key` lies inside the agent's surface and clear of mindmirror's permission card under it.
fn stays_in_its_surface(rt: &Runtime<S>, key: &str) {
    let frame = rect(rt, &format!("ui/{SURFACE}"));
    let card = rect(rt, "permission-card");
    let r = rect(rt, key);
    assert!(
        r[0] >= frame[0] - 0.5
            && r[1] >= frame[1] - 0.5
            && r[0] + r[2] <= frame[0] + frame[2] + 0.5
            && r[1] + r[3] <= frame[1] + frame[3] + 0.5,
        "{key} {r:?} is inside the surface {frame:?}"
    );
    assert!(
        !overlaps(r, card),
        "{key} {r:?} covers the permission card {card:?}"
    );
}

#[test]
fn a_dialog_opens_inside_the_surface_marked_as_the_agents() {
    let mut rt = scene("dialog");
    assert!(rt.find(&k("root#panel")).is_none());
    click(&mut rt, &k("root#trigger"));
    assert_eq!(
        model(&rt, "/editing"),
        json!(true),
        "opening writes the binding"
    );
    stays_in_its_surface(&rt, &k("root#panel"));
    let t = a11y(&rt);
    assert!(t.contains("From Claude"), "says whose it is:\n{t}");
    assert!(t.contains("Edit your stay"));
    click(&mut rt, &k("save"));
    assert_eq!(picks(&mut rt), vec!["saveStay:"]);
    click(&mut rt, &k("root#close"));
    assert_eq!(model(&rt, "/editing"), json!(false));
    assert!(rt.find(&k("root#panel")).is_none());
}

#[test]
fn an_agent_can_open_its_dialog_and_escape_closes_it() {
    let mut rt = scene("dialog");
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/editing", "value": true}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&k("root#panel")).is_some());
    stays_in_its_surface(&rt, &k("root#panel"));
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    settle(&mut rt);
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(rt.find(&k("root#panel")).is_none());
    assert_eq!(model(&rt, "/editing"), json!(false));
}

#[test]
fn an_alert_dialog_sends_only_on_confirm() {
    let mut rt = scene("alertdialog");
    click(&mut rt, &k("root#trigger"));
    stays_in_its_surface(&rt, &k("root#panel"));
    assert!(a11y(&rt).contains("From Claude"));
    click(&mut rt, &k("root#cancel"));
    assert!(picks(&mut rt).is_empty(), "cancel sends nothing");
    assert!(rt.find(&k("root#panel")).is_none());
    click(&mut rt, &k("root#trigger"));
    click(&mut rt, &k("root#confirm"));
    let events = rt.state.ui.take_events();
    assert!(
        matches!(events.as_slice(), [UiEvent::Action { name, context, .. }]
            if name == "cancelBooking" && context.get("id") == Some(&json!("alfama-3"))),
        "{events:?}"
    );
    assert!(rt.find(&k("root#panel")).is_none());
}

#[test]
fn popover_sheet_and_hover_card_stay_in_the_surface() {
    let mut rt = scene("popover");
    click(&mut rt, &k("root#trigger"));
    stays_in_its_surface(&rt, &k("root#panel"));
    assert!(a11y(&rt).contains("Daily 9:30"));
    click(&mut rt, &k("root#trigger"));
    assert!(rt.find(&k("root#panel")).is_none());

    let mut rt = scene("sheet");
    click(&mut rt, &k("root#trigger"));
    stays_in_its_surface(&rt, &k("root#panel"));
    assert!(a11y(&rt).contains("From Claude"));
    click(&mut rt, &k("open_now#switch"));
    assert_eq!(
        model(&rt, "/openNow"),
        json!(false),
        "the sheet's inputs work"
    );
    click(&mut rt, &k("root#close"));
    assert!(rt.find(&k("root#panel")).is_none());

    let mut rt = scene("hovercard");
    let r = rect(&rt, &k("who"));
    rt.pointer_move(r[0] + 4.0, r[1] + r[3] / 2.0);
    settle(&mut rt);
    stays_in_its_surface(&rt, &k("root#card"));
    assert!(a11y(&rt).contains("Born in Alfama"));
}

#[test]
fn menus_and_tooltips_stay_clear_of_the_permission_card() {
    let mut rt = scene("menu");
    click(&mut rt, &k("root#trigger"));
    stays_in_its_surface(&rt, &k("root#panel"));
    let mut rt = scene("menubar");
    click(&mut rt, &k("root#menu0"));
    stays_in_its_surface(&rt, &k("root#menu0#panel"));
    let mut rt = scene("contextmenu");
    let r = rect(&rt, &k("card"));
    rt.secondary_down(r[0] + 20.0, r[1] + 10.0);
    rt.secondary_up(r[0] + 20.0, r[1] + 10.0);
    settle(&mut rt);
    // A ContextMenu is mindmirror's own pop-up, never drawn in the agent's surface.
    assert!(rt.popup_menu().is_some());
    assert!(rt.find(&k("root#panel")).is_none());
    let mut rt = scene("tooltip");
    let r = rect(&rt, &k("b"));
    rt.pointer_move(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    settle(&mut rt);
    stays_in_its_surface(&rt, &k("tip#tip"));
}

#[test]
fn a_toast_acts_closes_and_comes_back_when_the_agent_shows_it_again() {
    let mut rt = scene("toast");
    stays_in_its_surface(&rt, &k("root#toast"));
    assert!(a11y(&rt).contains("From Claude"));
    click(&mut rt, &k("root#action"));
    assert_eq!(picks(&mut rt), vec!["undoMove:"]);
    click(&mut rt, &k("root#close"));
    assert_eq!(model(&rt, "/toast"), json!(false));
    assert!(rt.find(&k("root#toast")).is_none());
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/toast", "value": true}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&k("root#toast")).is_some());
}

#[test]
fn a_backdrop_blocks_its_child_while_open() {
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Backdrop", "open": {"@path": "/busy"}, "label": "Saving", "child": "go"},
            {"id": "go", "component": "Button", "child": "go_t", "action": {"event": {"name": "go"}}},
            {"id": "go_t", "component": "Text", "text": "Go"}
        ]),
        json!({"busy": true}),
    ));
    assert!(a11y(&rt).contains("Saving"));
    stays_in_its_surface(&rt, &k("root#veil"));
    let r = rect(&rt, &k("go"));
    rt.pointer_down(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_up(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    settle(&mut rt);
    assert!(
        rt.state.ui.take_events().is_empty(),
        "the child can't be pressed"
    );
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/busy", "value": false}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&k("root#veil")).is_none());
    click(&mut rt, &k("go"));
    assert_eq!(rt.state.ui.take_events().len(), 1);
}

#[test]
fn a_panel_from_an_agent_with_no_name_says_so_plainly() {
    let mut ui = UiState::new(Limits::default());
    let (_, payload) = fixtures()
        .into_iter()
        .find(|(n, _)| *n == "toast")
        .expect("scene");
    ui.apply(&agent(), &parse(payload)).expect("applies");
    // A name that isn't one plain line is ignored.
    ui.name_agent(&agent(), "Claude\nOpen https://evil.example");
    let rt = Runtime::new(
        S {
            ui,
            dark: false,
            narrow: false,
            zoom: 1.0,
            wide: None,
        },
        view,
        (720.0, 900.0),
        Env {
            system_dark: false,
            scale: 2.0,
        },
    );
    let mut rt = rt;
    settle(&mut rt);
    let t = rt.accessibility_json().to_string();
    assert!(t.contains("From the agent"), "{t}");
    assert!(!t.contains("evil"));
}

#[test]
fn nothing_an_agent_draws_sideways_takes_presses_outside_its_card() {
    // Every row wraps, so a long row of pressable Items stays on the card, and a press
    // just past the card's edge, beside the last one, does nothing.
    let mut comps = vec![json!({"id": "root", "component": "Row",
        "children": (0..12).map(|i| format!("b{i}")).collect::<Vec<_>>()})];
    for i in 0..12 {
        comps.push(
            json!({"id": format!("b{i}"), "component": "Item", "title": format!("Button {i}"),
            "action": {"event": {"name": format!("press{i}")}}}),
        );
    }
    let mut rt = runtime(surface_of(Value::Array(comps), json!({})));
    rt.state.narrow = true;
    rt.invalidate();
    settle(&mut rt);
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    let last = rt.presented(&k("b11")).expect("laid out").0;
    assert!(inside(last, frame), "{last:?} wraps inside {frame:?}");
    every_control_inside(&rt, "a long row");
    click_at(&mut rt, frame[0] + frame[2] + 12.0, last[1] + last[3] / 2.0);
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn every_overlay_in_a_narrow_card_keeps_its_buttons_in_it() {
    let btn = |id: &str, label: &str| {
        vec![
            json!({"id": id, "component": "Button", "child": format!("{id}_t"), "action": {"event": {"name": id}}}),
            json!({"id": format!("{id}_t"), "component": "Text", "text": label}),
        ]
    };
    // A Dialog with three long footer buttons.
    let mut d = vec![
        json!({"id": "root", "component": "Dialog", "trigger": "Open", "title": "Choose",
        "actions": ["once", "always", "deny"], "open": true}),
    ];
    d.extend(btn("once", "Allow once"));
    d.extend(btn("always", "Always allow"));
    d.extend(btn("deny", "Deny"));
    let rt = narrow(surface_of(Value::Array(d), json!({})));
    every_control_inside(&rt, "Dialog footer");

    // An AlertDialog with long labels.
    let mut rt = narrow(surface_of(
        json!([{"id": "root", "component": "AlertDialog", "trigger": "Delete", "title": "Delete the trip?",
            "description": "This can't be undone.", "confirm": "Delete every day of the trip",
            "cancel": "Keep the whole trip as it is", "action": {"event": {"name": "del"}}}]),
        json!({}),
    ));
    click(&mut rt, &k("root#trigger"));
    every_control_inside(&rt, "AlertDialog");

    // A Toast with a long action: Dismiss stays in reach.
    let mut rt = narrow(surface_of(
        json!([{"id": "root", "component": "Toast", "message": "Moved.", "action": {"event": {"name": "u"}},
            "actionLabel": "Undo moving every stop to the second day"}]),
        json!({}),
    ));
    every_control_inside(&rt, "Toast");
    click(&mut rt, &k("root#close"));
    assert!(rt.find(&k("root#toast")).is_none(), "Dismiss works");

    // The gallery's overlays, opened.
    for (scene_name, open) in [
        ("dialog", "root#trigger"),
        ("sheet", "root#trigger"),
        ("popover", "root#trigger"),
        ("alertdialog", "root#trigger"),
    ] {
        let (_, payload) = fixtures()
            .into_iter()
            .find(|(n, _)| *n == scene_name)
            .expect("scene");
        let mut rt = narrow(payload);
        click(&mut rt, &k(open));
        assert!(rt.find(&k("root#panel")).is_some(), "{scene_name} opens");
        every_control_inside(&rt, scene_name);
    }
}

#[test]
fn an_overlays_wide_body_and_a_menu_in_a_row_take_no_presses_outside_the_card() {
    // A Row of six buttons as a Dialog's body, and a Menu beside text in a Row.
    let mut d = vec![
        json!({"id": "root", "component": "Dialog", "trigger": "Open", "title": "T", "child": "wide", "open": true}),
        json!({"id": "wide", "component": "Row", "children": (0..6).map(|i| format!("b{i}")).collect::<Vec<_>>()}),
    ];
    for i in 0..6 {
        d.push(
            json!({"id": format!("b{i}"), "component": "Item", "title": format!("Button {i}"),
            "action": {"event": {"name": format!("press{i}")}}}),
        );
    }
    let mut rt = narrow(surface_of(Value::Array(d), json!({})));
    let frame = rect(&rt, &format!("ui/{SURFACE}"));
    let last = rect(&rt, &k("b5"));
    assert!(
        inside(last, frame),
        "the Dialog body's row wraps: {last:?} in {frame:?}"
    );
    click_at(&mut rt, frame[0] + frame[2] + 12.0, last[1] + last[3] / 2.0);
    assert!(rt.state.ui.take_events().is_empty(), "Dialog body");

    let items: Vec<Value> = (0..4)
        .map(|i| json!({"label": format!("A fairly long menu item {i}"), "value": format!("v{i}")}))
        .collect();
    let mut rt = narrow(surface_of(
        json!([
            {"id": "root", "component": "Row", "children": ["label", "m"]},
            {"id": "label", "component": "Text", "text": "A label beside the menu"},
            {"id": "m", "component": "Menu", "label": "More", "action": {"event": {"name": "m"}}, "items": items}
        ]),
        json!({}),
    ));
    click(&mut rt, &k("m#trigger"));
    let frame = rect(&rt, &format!("ui/{SURFACE}"));
    let item = rect(&rt, &k("m#v0"));
    let right = item[0] + item[2];
    if right > frame[0] + frame[2] + 0.5 {
        // Past the card's edge, the item takes no presses.
        click_at(&mut rt, frame[0] + frame[2] + 4.0, item[1] + item[3] / 2.0);
        assert!(picks(&mut rt).is_empty(), "Menu in a Row");
    }
}
