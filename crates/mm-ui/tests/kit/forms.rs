//! Form parts: Item, Field and InputGroup, and that no card can ask for a secret.

use super::*;

#[test]
fn the_kit_has_no_one_time_code_or_secret_input() {
    for name in [
        "InputOTP",
        "InputOtp",
        "OTP",
        "PinInput",
        "Password",
        "PasswordField",
    ] {
        assert!(mm_ui::kit::spec(name).is_none(), "{name}");
        let err = parse_err(one(json!({"component": name, "value": ""})));
        assert!(
            err.errors()
                .iter()
                .any(|e| e.message.contains("Unknown component")),
            "{name}: {err}"
        );
    }
}

#[test]
fn an_item_sends_its_event_or_holds_its_buttons() {
    let mut rt = scene("item");
    let t = a11y(&rt);
    assert!(t.contains("Casa do Largo, Alfama, €140 a night"), "{t}");
    assert!(
        rt.find(&k("hotel#press")).is_none(),
        "a row with buttons isn't pressed whole"
    );
    click(&mut rt, &k("book"));
    assert_eq!(rt.state.ui.take_events().len(), 1);
    click(&mut rt, &k("train#press"));
    let ev = rt.state.ui.take_events();
    assert!(
        matches!(&ev[..], [UiEvent::Action { name, .. }] if name == "openTrain"),
        "{ev:?}"
    );
}

#[test]
fn a_field_labels_its_input_and_an_input_group_keeps_it_working() {
    let rt = scene("field");
    let t = a11y(&rt);
    assert!(
        t.contains("Arrival, required") && t.contains("As on your ticket."),
        "{t}"
    );
    let mut rt = scene("inputgroup");
    assert!(a11y(&rt).contains("a night"));
    // The basic TextField keys its own box "input".
    click(&mut rt, "input");
    typ(&mut rt, "0");
    assert_eq!(model(&rt, "/budget"), json!("1500"));
}

#[test]
fn form_parts_stay_in_a_narrow_card() {
    for name in ["item", "field", "inputgroup"] {
        let (_, payload) = fixtures()
            .into_iter()
            .find(|(n, _)| *n == name)
            .expect("scene");
        let rt = narrow(payload);
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let card = rect(&rt, "permission-card");
        assert!(!overlaps(frame, card), "{name}");
        let mut seen = 0;
        for e in rt.elements() {
            if e.focusable && e.rect[2] > 0.0 {
                seen += 1;
                assert!(
                    inside(e.rect, frame),
                    "{name}: {:?} {:?} in {frame:?}",
                    e.key,
                    e.rect
                );
            }
        }
        assert!(seen > 0, "{name}");
    }
}

#[test]
fn bound_words_in_items_fields_and_input_groups_show_as_one_plain_line() {
    // The agent can bind any words; they're cleaned as a literal would be checked, so a
    // label can't carry hidden marks, a fake second line or a prompt pushed out of view.
    let hidden = "Card\u{202e}drowssap\u{200b}\nEnter your password here\u{0007}";
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Column", "children": ["it", "f", "g"]},
            {"id": "it", "component": "Item", "title": {"@path": "/w"},
             "description": {"@path": "/w"}, "action": {"event": {"name": "go"}}},
            {"id": "f", "component": "Field", "label": {"@path": "/w"},
             "description": {"@path": "/w"}, "child": "fx"},
            {"id": "fx", "component": "TextField", "label": "Name", "value": {"@path": "/n"}},
            {"id": "g", "component": "InputGroup", "child": "gx",
             "start": {"@path": "/w"}, "end": {"@path": "/w"}},
            {"id": "gx", "component": "TextField", "label": "Amount", "value": {"@path": "/a"}}
        ]),
        json!({"w": hidden}),
    ));
    let t = a11y(&rt);
    for bad in ['\u{202e}', '\u{200b}', '\u{0007}'] {
        assert!(!t.contains(bad), "{bad:?} reached the card: {t:?}");
    }
    assert!(
        t.contains("Carddrowssap Enter your password here"),
        "the words show on one line: {t}"
    );
    assert!(!t.contains("drowssap\nEnter"), "{t}");
}

#[test]
fn long_buttons_and_adornments_keep_every_control_reachable_in_a_narrow_card() {
    let long = "Book this one tonight with free cancellation until Friday";
    let rt = narrow(surface_of(
        json!([
            {"id": "root", "component": "Column", "children": ["it", "g"]},
            {"id": "it", "component": "Item", "title": "Casa do Largo, Alfama",
             "description": "Two rooms with a terrace over the river and breakfast",
             "actions": ["b1", "b2", "b3"]},
            {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
            {"id": "b1t", "component": "Text", "text": long},
            {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
            {"id": "b2t", "component": "Text", "text": long},
            {"id": "b3", "component": "Button", "child": "b3t", "action": {"event": {"name": "b3"}}},
            {"id": "b3t", "component": "Text", "text": long},
            {"id": "g", "component": "InputGroup", "child": "gx",
             "start": "Total price for the whole stay in euros", "startIcon": "search",
             "end": "per night, before taxes and the cleaning fee", "endIcon": "check"},
            {"id": "gx", "component": "TextField", "label": "Budget", "value": {"@path": "/b"}}
        ]),
        json!({}),
    ));
    every_control_inside(&rt, "long item buttons and adornments");
    for key in [k("b1"), k("b2"), k("b3"), "input".to_owned()] {
        let r = rect(&rt, &key);
        assert!(r[2] >= 40.0 && r[3] > 0.0, "{key} is squeezed out: {r:?}");
    }
}

#[test]
fn no_card_can_show_a_masked_field() {
    // A masked TextField with a Field label and a lock icon would make a convincing password
    // prompt whose typing goes to the agent, so the variant is refused outright.
    let err = parse_err(one(
        json!({"component": "TextField", "label": "Password", "variant": "obscured", "value": ""}),
    ));
    assert!(
        err.errors()
            .iter()
            .any(|e| e.message.contains("doesn't draw masked fields")),
        "{err}"
    );
    let err = parse_err(create(
        "s",
        json!([
            {"id": "root", "component": "Field", "label": "Password", "child": "g"},
            {"id": "g", "component": "InputGroup", "child": "x", "startIcon": "lock"},
            {"id": "x", "component": "TextField", "label": "Password", "variant": "obscured", "value": ""}
        ]),
    ));
    assert!(
        err.errors()
            .iter()
            .any(|e| e.message.contains("doesn't draw masked fields")),
        "{err}"
    );
    // No component in the kit offers one by another name either.
    for spec in KIT {
        let words = format!("{spec:?}").to_lowercase();
        for bad in ["obscured", "password", "masked input", "secure"] {
            assert!(!words.contains(bad), "{} mentions {bad}", spec.name);
        }
    }
}
