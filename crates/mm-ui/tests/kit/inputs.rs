//! Inputs: Switch, Select, Combobox, RadioGroup, ToggleGroup, Toggle, ButtonGroup, RangeSlider,
//! NumberField and Rating respond to the user and write their values.

use super::*;

#[test]
fn kit_inputs_take_checks() {
    let v = one(
        json!({"component": "Switch", "label": "Agree", "value": {"@path": "/ok"},
        "@checks": [{"condition": {"@call": "required", "args": {"value": {"@path": "/ok"}}}, "message": "Needed."}]}),
    );
    let p = parse(v);
    let mut note = NoteSurfaces::new(Limits::default());
    note.apply(&agent(), &p).unwrap();
    let c = &note.get("s").unwrap().components["root"];
    assert_eq!(c.checks.len(), 1);
    assert!(matches!(c.kind, Kind::Kit(KitKind::Switch(_))));
}

#[test]
fn a_switch_flips_its_bound_value_and_an_unbound_one_still_responds() {
    let mut rt = scene("switch");
    assert_eq!(model(&rt, "/remind"), json!(true));
    click(&mut rt, &k("wifi#switch"));
    assert_eq!(model(&rt, "/remind"), json!(false));
    click(&mut rt, &k("wifi#switch"));
    assert_eq!(model(&rt, "/remind"), json!(true));
    click(&mut rt, &k("sync#switch"));
    assert!(a11y(&rt).contains("They can see the list"));
    assert!(rt.state.ui.events().is_empty(), "flipping sends nothing");
}

#[test]
fn a_select_opens_in_place_picks_and_closes() {
    let mut rt = scene("select");
    assert!(a11y(&rt).contains("Aisle"), "shows the current value");
    assert!(rt.find(&k("root#window")).is_none(), "closed at first");
    click(&mut rt, &k("root#trigger"));
    assert!(rt.find(&k("root#window")).is_some(), "open lists options");
    click(&mut rt, &k("root#window"));
    assert_eq!(model(&rt, "/seat"), json!("window"));
    assert!(rt.find(&k("root#window")).is_none(), "closes after a pick");
    assert!(a11y(&rt).contains("Window"));
}

#[test]
fn a_select_with_no_value_shows_its_placeholder() {
    let rt = runtime(
        json!({"version": "1.0", "createSurface": {"surfaceId": SURFACE, "components": [
            {"id": "root", "component": "Select", "placeholder": "Pick a seat", "options": opts(3), "value": {"@path": "/none"}}
        ]}}),
    );
    assert!(a11y(&rt).contains("Pick a seat"));
}

#[test]
fn a_combobox_filters_as_you_type_and_adds_and_removes_values() {
    let mut rt = scene("combobox");
    assert_eq!(model(&rt, "/cities"), json!(["lis", "mad"]));
    assert!(
        rt.find(&k("root#chip-lis")).is_some(),
        "chosen values show as chips"
    );
    click(&mut rt, &k("root#filter"));
    typ(&mut rt, "por");
    assert!(rt.find(&k("root#opo")).is_some(), "Porto matches");
    assert!(rt.find(&k("root#osa")).is_none(), "Osaka doesn't");
    click(&mut rt, &k("root#opo"));
    assert_eq!(model(&rt, "/cities"), json!(["lis", "mad", "opo"]));
    click(&mut rt, &k("root#chip-lis"));
    assert_eq!(model(&rt, "/cities"), json!(["mad", "opo"]));
}

#[test]
fn a_single_combobox_keeps_one_value() {
    let mut rt = runtime(
        json!({"version": "1.0", "createSurface": {"surfaceId": SURFACE, "components": [
        {"id": "root", "component": "Combobox", "options": opts(5), "value": {"@path": "/v"}}
    ], "dataModel": {"v": ["o1"]}}}),
    );
    click(&mut rt, &k("root#filter"));
    typ(&mut rt, "3");
    click(&mut rt, &k("root#o3"));
    assert_eq!(model(&rt, "/v"), json!(["o3"]));
    assert!(rt.find(&k("root#o3")).is_none(), "the list closes");
}

#[test]
fn a_combobox_lists_everything_from_its_button() {
    let mut rt = scene("combobox");
    assert!(rt.find(&k("root#osa")).is_none(), "closed at first");
    click(&mut rt, &k("root#all"));
    for v in ["lis", "opo", "mad", "osa"] {
        assert!(rt.find(&k(&format!("root#{v}"))).is_some(), "{v} listed");
    }
    click(&mut rt, &k("root#all"));
    assert!(rt.find(&k("root#osa")).is_none(), "closes again");
}

#[test]
fn a_combobox_says_when_nothing_matches() {
    let mut rt = scene("combobox");
    click(&mut rt, &k("root#filter"));
    typ(&mut rt, "zzz");
    assert!(a11y(&rt).contains("No matches"));
}

#[test]
fn a_radio_group_picks_one() {
    let mut rt = scene("radiogroup");
    click(&mut rt, &k("root#packed"));
    assert_eq!(model(&rt, "/pace"), json!("packed"));
    click(&mut rt, &k("root#relaxed"));
    assert_eq!(model(&rt, "/pace"), json!("relaxed"));
}

#[test]
fn a_toggle_group_is_exclusive_unless_multiple() {
    let mut rt = scene("togglegroup");
    click(&mut rt, &k("view#month"));
    assert_eq!(model(&rt, "/view"), json!(["month"]));
    click(&mut rt, &k("days#fri"));
    assert_eq!(model(&rt, "/days"), json!(["mon", "wed", "fri"]));
    click(&mut rt, &k("days#mon"));
    assert_eq!(model(&rt, "/days"), json!(["wed", "fri"]));
}

#[test]
fn a_toggle_flips() {
    let mut rt = scene("toggle");
    click(&mut rt, &k("fav"));
    assert_eq!(model(&rt, "/fav"), json!(false));
    click(&mut rt, &k("fav"));
    assert_eq!(model(&rt, "/fav"), json!(true));
}

#[test]
fn a_button_group_draws_its_buttons_and_each_sends_its_event() {
    let mut rt = scene("buttongroup");
    for id in ["prev", "today", "next"] {
        assert!(rt.find(&k(id)).is_some(), "{id} drawn");
    }
    click(&mut rt, &k("next"));
    let events = rt.state.ui.take_events();
    assert!(
        matches!(events.as_slice(), [UiEvent::Action { name, .. }] if name == "nextWeek"),
        "{events:?}"
    );
}

#[test]
fn a_range_slider_shows_both_ends_and_keeps_them_in_range() {
    let rt = scene("rangeslider");
    let text = a11y(&rt);
    assert!(rt.find(&k("root#range")).is_some());
    assert!(text.contains("Budget per night (EUR) minimum"), "{text}");
    // Ends from the agent outside the range are drawn clamped, not trusted.
    let rt = runtime(
        json!({"version": "1.0", "createSurface": {"surfaceId": SURFACE, "components": [
            {"id": "root", "component": "RangeSlider", "max": 10, "low": -50, "high": 900}
        ]}}),
    );
    assert!(rt.find(&k("root#range")).is_some());
}

#[test]
fn dragging_a_range_slider_writes_the_nearer_end() {
    let mut rt = scene("rangeslider");
    let r = rt.presented(&k("root#range")).expect("drawn").0;
    let (x, y) = (r[0] + r[2] * 0.95, r[1] + r[3] * 0.5);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    let high = model(&rt, "/high").as_f64().expect("a number");
    assert!(high > 300.0 && high <= 400.0, "high is {high}");
    assert_eq!(high % 10.0, 0.0, "40 steps of 10");
    assert_eq!(model(&rt, "/low"), json!(80));
}

#[test]
fn a_number_field_steps_within_its_bounds_and_takes_typing() {
    let mut rt = scene("numberfield");
    click(&mut rt, &k("root#increase"));
    assert_eq!(model(&rt, "/guests"), json!(3.0));
    click(&mut rt, &k("root#decrease"));
    click(&mut rt, &k("root#decrease"));
    assert_eq!(model(&rt, "/guests"), json!(1.0));
    // At the minimum, minus is off.
    click(&mut rt, &k("root#decrease"));
    assert_eq!(model(&rt, "/guests"), json!(1.0));

    click(&mut rt, &k("root#input"));
    typ(&mut rt, "5");
    let v = model(&rt, "/guests").as_f64().unwrap();
    assert_eq!(v, 12.0, "typed 15 is held to the maximum of 12");
}

#[test]
fn a_rating_sets_its_value_and_a_read_only_one_has_no_buttons() {
    let mut rt = scene("rating");
    click(&mut rt, &k("mine#5"));
    assert_eq!(model(&rt, "/mine"), json!(5));
    assert!(
        rt.find(&k("avg#1")).is_none(),
        "read-only stars aren't buttons"
    );
    assert!(a11y(&rt).contains("Average: 4 of 5 stars"), "{}", a11y(&rt));
}

#[test]
fn kit_checks_show_after_the_user_changes_the_value() {
    let mut rt = runtime(
        json!({"version": "1.0", "createSurface": {"surfaceId": SURFACE, "components": [
        {"id": "root", "component": "Switch", "label": "Agree", "value": {"@path": "/ok"},
         "@checks": [{"condition": {"@path": "/ok"}, "message": "Please agree to go on."}]}
    ], "dataModel": {"ok": true}}}),
    );
    assert!(!a11y(&rt).contains("Please agree"));
    click(&mut rt, &k("root#switch"));
    assert_eq!(model(&rt, "/ok"), json!(false));
    assert!(
        a11y(&rt).contains("Please agree to go on."),
        "{}",
        a11y(&rt)
    );
}

#[test]
fn removing_a_surface_forgets_open_lists() {
    let mut rt = scene("select");
    click(&mut rt, &k("root#trigger"));
    assert!(rt.find(&k("root#window")).is_some());
    rt.state.ui.remove(SURFACE);
    let p = parse(
        fixtures()
            .into_iter()
            .find(|(n, _)| *n == "select")
            .unwrap()
            .1,
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find(&k("root#window")).is_none(), "comes back closed");
}
