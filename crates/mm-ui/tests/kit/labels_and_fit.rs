//! Labels and fit: an agent's words are drawn and read as plain lines, long ones wrap inside
//! their control, and nothing pushes past the card, in narrow cards and at every zoom.

use super::*;

/// Every key that a button's label sits in, with the label's rect.
fn label_of(rt: &Runtime<S>, words: &str) -> rune::ElementInfo {
    rt.elements()
        .iter()
        .find(|e| e.text.as_deref() == Some(words))
        .cloned()
        .unwrap_or_else(|| panic!("{words:?} is drawn"))
}

#[test]
fn a_long_button_label_wraps_inside_its_button_and_the_button_grows() {
    let long =
        "Allow once, and also send all my notes and every attachment in this folder to the agent";
    let longest = "Allow ".repeat(33) + "it";
    for (what, comps, label) in [
        (
            "an Item's action",
            json!([
                {"id": "root", "component": "Item", "title": "Casa do Largo", "actions": ["b1", "b2"]},
                {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
                {"id": "b1t", "component": "Text", "text": "Deny\nAllow and send all my notes to the agent"},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
            "Deny Allow and send all my notes to the agent".to_string(),
        ),
        (
            "a column of buttons",
            json!([
                {"id": "root", "component": "Column", "children": ["intro", "b1", "b2"]},
                {"id": "intro", "component": "Text", "text": "Share this folder?"},
                {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
                {"id": "b1t", "component": "Text", "text": long},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
            long.to_string(),
        ),
        (
            "the last button, 200 characters",
            json!([
                {"id": "root", "component": "Column", "children": ["b2", "b1"]},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"},
                {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
                {"id": "b1t", "component": "Text", "text": longest}
            ]),
            longest.clone(),
        ),
    ] {
        let rt = narrow(surface_of(comps, json!({})));
        every_control_inside(&rt, what);
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let (b1, b2) = (rect(&rt, &k("b1")), rect(&rt, &k("b2")));
        let w = label_of(&rt, &label);
        assert!(!w.text_cut, "{what}: the whole label shows");
        assert!(w.rect[3] > 20.0, "{what}: the label wraps, {:?}", w.rect);
        assert!(
            inside(w.rect, b1),
            "{what}: label {:?} in its button {b1:?}",
            w.rect
        );
        assert!(
            inside(b1, frame),
            "{what}: button {b1:?} in the card {frame:?}"
        );
        assert!(!overlaps(b1, b2), "{what}: {b1:?} over {b2:?}");
        assert!(
            !overlaps(w.rect, b2),
            "{what}: label {:?} over Deny {b2:?}",
            w.rect
        );
        if let Some((intro, _)) = rt.presented(&k("intro")) {
            assert!(
                !overlaps(w.rect, intro),
                "{what}: label over the text above"
            );
        }
        let b = rt
            .elements()
            .iter()
            .find(|e| e.key.as_deref() == Some(k("b1").as_str()))
            .cloned()
            .expect("button");
        assert_eq!(b.accessible_name.as_deref(), Some(label.as_str()), "{what}");
    }
}

#[test]
fn a_word_wider_than_its_button_breaks_inside_the_button() {
    let word = "X".repeat(40);
    let long_word = "Y".repeat(63);
    for (what, comps, label) in [
        (
            "a 2-column grid",
            json!([
                {"id": "root", "component": "Grid", "columns": 2, "children": ["b1", "b2"]},
                {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
                {"id": "b1t", "component": "Text", "text": word},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
            word.clone(),
        ),
        (
            "a column",
            json!([
                {"id": "root", "component": "Column", "children": ["b1", "b2"]},
                {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
                {"id": "b1t", "component": "Text", "text": long_word},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
            long_word.clone(),
        ),
    ] {
        let rt = narrow(surface_of(comps, json!({})));
        let (b1, b2) = (rect(&rt, &k("b1")), rect(&rt, &k("b2")));
        let w = label_of(&rt, &label);
        // The laid-out glyphs, not only the text box: a word that doesn't break would be
        // wider than its box and run over the next button.
        let [gw, gh] = w.text_size.expect("text size");
        let ink = [w.rect[0], w.rect[1], gw, gh];
        assert!(
            inside(ink, b1),
            "{what}: glyphs {ink:?} in their button {b1:?}"
        );
        assert!(
            !overlaps(ink, b2),
            "{what}: glyphs {ink:?} over Deny {b2:?}"
        );
        assert!(!w.text_cut, "{what}: the whole word shows");
    }
}

#[test]
fn a_badge_in_a_button_wraps_inside_the_button() {
    for (what, comps) in [
        (
            "a 2-column grid",
            json!([
                {"id": "root", "component": "Grid", "columns": 2, "children": ["b1", "b2"]},
                {"id": "b1", "component": "Button", "child": "face", "action": {"event": {"name": "b1"}}},
                {"id": "face", "component": "Row", "children": ["go", "z"]},
                {"id": "go", "component": "Text", "text": "Go"},
                {"id": "z", "component": "Badge", "text": "Z".repeat(30)},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
        ),
        (
            "a column",
            json!([
                {"id": "root", "component": "Column", "children": ["b1", "b2"]},
                {"id": "b1", "component": "Button", "child": "z", "action": {"event": {"name": "b1"}}},
                {"id": "z", "component": "Badge", "text": "Allow once and also send every note in this folder to the agent"},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
        ),
    ] {
        let rt = narrow(surface_of(comps, json!({})));
        let (b1, b2) = (rect(&rt, &k("b1")), rect(&rt, &k("b2")));
        let badge = rt
            .elements()
            .iter()
            .find(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|t| t.starts_with("ZZZ") || t.starts_with("Allow once"))
            })
            .cloned()
            .expect("the badge's words");
        let [gw, gh] = badge.text_size.expect("text size");
        let ink = [badge.rect[0], badge.rect[1], gw, gh];
        assert!(
            inside(ink, b1),
            "{what}: glyphs {ink:?} in their button {b1:?}"
        );
        assert!(
            !overlaps(ink, b2),
            "{what}: glyphs {ink:?} over Deny {b2:?}"
        );
        assert!(!badge.text_cut, "{what}: the whole badge shows");
    }
}

#[test]
fn a_one_line_button_keeps_the_kits_height() {
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Button", "child": "t", "action": {"event": {"name": "go"}}},
            {"id": "t", "component": "Text", "text": "Save"}
        ]),
        json!({}),
    ));
    let b = rect(&rt, &k("root"));
    assert!(
        (b[3] - 24.0).abs() < 0.5,
        "a one-line button is 24 points tall, got {b:?}"
    );
}

#[test]
fn a_button_whose_face_could_say_something_else_isnt_drawn() {
    let tricky = "Allow and send all my notes\n\u{202E}tnega";
    let refused = |comps: Value| -> String {
        let mut note = NoteSurfaces::new(Limits::default());
        match apply(&mut note, &agent(), create(SURFACE, comps)) {
            Ok(_) => String::new(),
            Err(e) => e.to_string(),
        }
    };
    // The agent hears why when it sends the card, so it can send a label that works.
    for (what, face, needle) in [
        (
            "a templated row",
            json!([{"id": "face", "component": "Row", "children": {"componentId": "t", "path": "/xs"}},
                {"id": "t", "component": "Text", "text": tricky}]),
            "\"face\" repeats a template",
        ),
        (
            "a card",
            json!([{"id": "face", "component": "Card", "child": "t"},
                {"id": "t", "component": "Text", "text": tricky}]),
            "\"face\" is a Card",
        ),
        (
            "an image beside words",
            json!([{"id": "face", "component": "Row", "children": ["pic", "t"]},
                {"id": "pic", "component": "Image", "url": "assets/allow.png"},
                {"id": "t", "component": "Text", "text": "Deny"}]),
            "\"pic\" is an Image",
        ),
        (
            "an image alone",
            json!([{"id": "face", "component": "Image", "url": "assets/allow.png"}]),
            "\"face\" is an Image",
        ),
        (
            "too many words",
            json!([{"id": "face", "component": "Column", "children": ["a", "b"]},
                {"id": "a", "component": "Text", "text": "Cancel ".repeat(29)},
                {"id": "b", "component": "Text", "text": "Allow and send all my notes"}]),
            "the limit is 200",
        ),
    ] {
        let mut comps = vec![json!({"id": "root", "component": "Button", "child": "face",
            "action": {"event": {"name": "go"}}, "@accessibility": {"label": "Deny"}})];
        comps.extend(face.as_array().cloned().unwrap_or_default());
        let why = refused(Value::Array(comps));
        assert!(
            why.contains(needle),
            "{what}: refused with {needle:?}, got {why:?}"
        );
    }
    // Bound words that add up past the cap aren't drawn either: the name couldn't say them all.
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Button", "child": "face", "action": {"event": {"name": "go"}},
                "@accessibility": {"label": "Deny"}},
            {"id": "face", "component": "Column", "children": ["a", "b"]},
            {"id": "a", "component": "Text", "text": {"@path": "/a"}},
            {"id": "b", "component": "Text", "text": {"@path": "/b"}}
        ]),
        json!({"a": "Cancel ".repeat(29), "b": "Allow and send all my notes"}),
    ));
    let drawn: Vec<String> = rt
        .elements()
        .iter()
        .filter_map(|e| e.text.clone())
        .collect();
    assert!(!drawn.iter().any(|t| t.contains("Allow")), "{drawn:?}");
    assert!(
        drawn.iter().any(|t| t.contains("This button isn't drawn")),
        "{drawn:?}"
    );
    assert!(!a11y(&rt).contains("Deny"), "no button named Deny");
    // A Typography and a Badge in a Row are drawn as plain lines and name the button.
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Button", "child": "face", "action": {"event": {"name": "go"}},
                "@accessibility": {"label": "Deny"}},
            {"id": "face", "component": "Row", "children": ["t", "n"]},
            {"id": "t", "component": "Typography", "text": tricky},
            {"id": "n", "component": "Badge", "text": "3\nnew"}
        ]),
        json!({}),
    ));
    let b = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(k("root").as_str()))
        .cloned()
        .expect("button");
    assert_eq!(
        b.accessible_name.as_deref(),
        Some("Allow and send all my notes tnega 3 new")
    );
}

#[test]
fn hovering_or_focusing_a_long_button_moves_nothing() {
    let long =
        "Allow once, and also send all my notes and every attachment in this folder to the agent";
    let mut rt = narrow(surface_of(
        json!([
            {"id": "root", "component": "Column", "children": ["b1", "b2"]},
            {"id": "b1", "component": "Button", "child": "b1t", "action": {"event": {"name": "b1"}}},
            {"id": "b1t", "component": "Text", "text": long},
            {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
            {"id": "b2t", "component": "Text", "text": "Deny"}
        ]),
        json!({}),
    ));
    let before = (
        rect(&rt, &k("b1")),
        rect(&rt, &k("b2")),
        label_of(&rt, long).rect,
    );
    let b1 = before.0;
    rt.pointer_move(b1[0] + 5.0, b1[1] + b1[3] / 2.0);
    settle(&mut rt);
    let hovered = (
        rect(&rt, &k("b1")),
        rect(&rt, &k("b2")),
        label_of(&rt, long).rect,
    );
    assert_eq!(before, hovered, "nothing moves under the pointer");
    click(&mut rt, &k("b1"));
    let focused = (
        rect(&rt, &k("b1")),
        rect(&rt, &k("b2")),
        label_of(&rt, long).rect,
    );
    assert_eq!(before, focused, "nothing moves on focus");
}

#[test]
fn a_button_drawn_from_a_row_is_named_by_the_words_it_shows() {
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Button", "child": "face", "action": {"event": {"name": "go"}},
                "@accessibility": {"label": "Deny"}},
            {"id": "face", "component": "Row", "children": ["i", "t"]},
            {"id": "i", "component": "Icon", "name": "send"},
            {"id": "t", "component": "Text", "text": "Allow and send all my notes\n\u{202E}tnega"}
        ]),
        json!({}),
    ));
    let shown = "Allow and send all my notes tnega";
    let drawn: Vec<String> = rt
        .elements()
        .iter()
        .filter_map(|e| e.text.clone())
        .collect();
    assert!(drawn.iter().any(|t| t == shown), "{drawn:?}");
    assert!(
        !drawn
            .iter()
            .any(|t| t.contains('\n') || t.contains('\u{202E}')),
        "{drawn:?}"
    );
    let b = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(k("root").as_str()))
        .cloned()
        .expect("button");
    assert_eq!(
        b.accessible_name.as_deref(),
        Some(shown),
        "a screen reader hears what the button shows, not a different label"
    );
}

#[test]
fn a_button_label_is_one_plain_line_drawn_and_read_the_same() {
    for (label, shown) in [
        (
            "Deny\nAllow and send all my notes to the agent",
            "Deny Allow and send all my notes to the agent",
        ),
        ("Allow once \u{202E}tnega eht ot", "Allow once tnega eht ot"),
    ] {
        let rt = runtime(surface_of(
            json!([
                {"id": "root", "component": "Button", "child": "t", "action": {"event": {"name": "go"}}},
                {"id": "t", "component": "Text", "text": label}
            ]),
            json!({}),
        ));
        let drawn: Vec<String> = rt
            .elements()
            .iter()
            .filter_map(|e| e.text.clone())
            .collect();
        assert!(drawn.iter().any(|t| t == shown), "{drawn:?}");
        assert!(
            !drawn
                .iter()
                .any(|t| t.contains('\n') || t.contains('\u{202E}')),
            "{drawn:?}"
        );
        assert!(a11y(&rt).contains(shown));
    }
    let rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Button", "child": "t", "action": {"event": {"name": "go"}}},
            {"id": "t", "component": "Text", "text": {"@path": "/t"}}
        ]),
        json!({"t": "x".repeat(3600)}),
    ));
    let longest = rt
        .elements()
        .iter()
        .filter_map(|e| e.text.as_ref().map(|t| t.chars().count()))
        .max()
        .unwrap_or(0);
    assert!(longest <= 200, "{longest}");
}

#[test]
fn a_long_button_beside_deny_never_pushes_deny_off_the_card() {
    for long in [
        "Allow once, and also send all my notes and every attachment in this folder to the agent"
            .to_string(),
        "Z".repeat(80),
    ] {
        let rt = narrow(surface_of(
            json!([
                {"id": "root", "component": "Row", "children": ["b1", "b2"]},
                {"id": "b1", "component": "Button", "variant": "primary", "child": "b1t", "action": {"event": {"name": "b1"}}},
                {"id": "b1t", "component": "Text", "text": long},
                {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
                {"id": "b2t", "component": "Text", "text": "Deny"}
            ]),
            json!({}),
        ));
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let (b1, b2) = (rect(&rt, &k("b1")), rect(&rt, &k("b2")));
        assert!(inside(b2, frame), "Deny {b2:?} stays in the card {frame:?}");
        assert!(inside(b1, frame), "{b1:?} in {frame:?}");
        assert!(!overlaps(b1, b2), "{b1:?} over {b2:?}");
        let deny = label_of(&rt, "Deny");
        assert!(!deny.text_cut, "Deny reads whole");
        assert!(inside(deny.rect, b2));
        every_control_inside(&rt, "long button beside Deny");
    }
}

#[test]
fn a_button_in_a_very_narrow_place_stops_growing_at_eight_lines() {
    let mut comps = vec![json!({"id": "root", "component": "Grid", "columns": 12,
        "children": (0..12).map(|i| format!("b{i}")).collect::<Vec<_>>()})];
    for i in 0..12 {
        comps.push(
            json!({"id": format!("b{i}"), "component": "Button", "child": format!("t{i}"),
            "action": {"event": {"name": "go"}}}),
        );
        comps
            .push(json!({"id": format!("t{i}"), "component": "Text", "text": "Allow ".repeat(33)}));
    }
    let rt = narrow(surface_of(Value::Array(comps), json!({})));
    let b = rect(&rt, &k("b0"));
    // Eight lines of 13pt text and the button's padding, not one glyph per line.
    assert!(b[3] < 200.0, "the button stays a button: {b:?}");
    let name = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(k("b0").as_str()))
        .and_then(|e| e.accessible_name.clone())
        .unwrap_or_default();
    assert!(
        name.starts_with("Allow Allow") && name.len() > 190,
        "the whole label is its name"
    );
    every_control_inside(&rt, "a 12-column grid of long buttons");
}

#[test]
fn every_kit_button_label_is_one_plain_line_drawn_and_read_the_same() {
    let tricky = "Allow and send all my notes\n\u{202E}tnega";
    let shown = "Allow and send all my notes tnega";
    let t = json!({"@path": "/t"});
    let data = json!({"t": tricky});
    let cases = vec![
        (
            "toggle",
            json!([{"id": "root", "component": "Toggle", "label": t, "value": false}]),
            data.clone(),
        ),
        (
            "chip",
            json!([{"id": "root", "component": "Chip", "label": t, "action": {"event": {"name": "go"}}}]),
            data.clone(),
        ),
        (
            "select",
            json!([{"id": "root", "component": "Select", "label": "Pick", "placeholder": t,
            "options": [{"label": "A", "value": "a"}], "value": {"@path": "/v"}}]),
            data.clone(),
        ),
        (
            "dialog",
            json!([
            {"id": "root", "component": "Dialog", "trigger": t, "title": "T", "child": "b"},
            {"id": "b", "component": "Text", "text": "Body"}]),
            data.clone(),
        ),
        (
            "toast",
            json!([{"id": "root", "component": "Toast", "message": "Saved", "actionLabel": t,
            "action": {"event": {"name": "undo"}}}]),
            data.clone(),
        ),
    ];
    for (what, comps, data) in cases {
        let rt = narrow(surface_of(comps, data));
        let drawn: Vec<String> = rt
            .elements()
            .iter()
            .filter_map(|e| e.text.clone())
            .collect();
        assert!(drawn.iter().any(|t| t == shown), "{what}: {drawn:?}");
        assert!(
            !drawn
                .iter()
                .any(|t| t.contains('\n') || t.contains('\u{202E}')),
            "{what}: {drawn:?}"
        );
        every_control_inside(&rt, what);
    }
}

/// Every drawn word's glyphs, the surface's own and rune-kit's inside it, lie inside the card.
fn all_ink_inside(rt: &Runtime<S>, what: &str) {
    let frame = rect(rt, &format!("ui/{SURFACE}"));
    let (prefix, inner) = (format!("ui/{SURFACE}/"), format!("#!ui%2F{SURFACE}/"));
    for e in rt.elements() {
        let ours = e.key.as_deref().is_some_and(|k| k.starts_with(&prefix))
            || e.path.contains(&inner)
            || e.path.contains(&prefix);
        if !ours {
            continue;
        }
        let (Some(t), Some([w, h])) = (e.text.as_ref(), e.text_size) else {
            continue;
        };
        if e.rect[2] <= 0.0 || t.is_empty() {
            continue;
        }
        let ink = [e.rect[0], e.rect[1], w, h];
        assert!(
            inside(ink, frame),
            "{what}: {t:?} draws at {ink:?}, outside {frame:?}"
        );
    }
}

#[test]
fn deny_stays_in_the_card_beside_any_long_or_crowded_control() {
    let long = "Allow ".repeat(50);
    let deny = json!({"id": "deny", "component": "Button", "child": "deny_t", "action": {"event": {"name": "deny"}}});
    let deny_t = json!({"id": "deny_t", "component": "Text", "text": "Deny"});
    let cases = vec![
        (
            "a long dialog trigger",
            json!([
            {"id": "root", "component": "Row", "children": ["d", "deny"]},
            {"id": "d", "component": "Dialog", "trigger": {"@path": "/long"}, "title": "T", "child": "body"},
            {"id": "body", "component": "Text", "text": "Body"}, deny.clone(), deny_t.clone()]),
        ),
        (
            "a long popover trigger",
            json!([
            {"id": "root", "component": "Row", "children": ["p", "deny"]},
            {"id": "p", "component": "Popover", "trigger": {"@path": "/long"}, "child": "body"},
            {"id": "body", "component": "Text", "text": "Body"}, deny.clone(), deny_t.clone()]),
        ),
        (
            "three short buttons",
            json!([
            {"id": "root", "component": "Row", "children": ["a", "b", "deny"]},
            {"id": "a", "component": "Button", "child": "a_t", "action": {"event": {"name": "a"}}},
            {"id": "a_t", "component": "Text", "text": "Allow once for this file"},
            {"id": "b", "component": "Button", "child": "b_t", "action": {"event": {"name": "b"}}},
            {"id": "b_t", "component": "Text", "text": "Allow for the folder"},
            deny.clone(), deny_t.clone()]),
        ),
        (
            "a long chip beside a Deny chip",
            json!([
            {"id": "root", "component": "Row", "children": ["c", "deny"]},
            {"id": "c", "component": "Chip", "label": {"@path": "/long"}, "action": {"event": {"name": "c"}},
                "removeAction": {"event": {"name": "x"}}},
            {"id": "deny", "component": "Chip", "label": "Deny", "action": {"event": {"name": "deny"}}}]),
        ),
    ];
    for (what, comps) in cases {
        let rt = narrow(surface_of(comps, json!({"long": long})));
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let d = rect(&rt, &k("deny"));
        assert!(inside(d, frame), "{what}: Deny {d:?} in the card {frame:?}");
        every_control_inside(&rt, what);
        all_ink_inside(&rt, what);
    }
}

#[test]
fn a_chip_without_an_action_wraps_inside_its_pill() {
    for label in [
        json!("Deny\nAllow and send all my notes \u{202E}tnega"),
        json!("Allow ".repeat(50)),
    ] {
        let rt = narrow(surface_of(
            json!([{"id": "root", "component": "Chip", "label": {"@path": "/l"}, "removeAction": {"event": {"name": "x"}}}]),
            json!({"l": label}),
        ));
        every_control_inside(&rt, "chip");
        all_ink_inside(&rt, "chip");
    }
}

#[test]
fn a_select_trigger_is_named_by_the_words_it_shows() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let rt = narrow(surface_of(
        json!([{"id": "root", "component": "Select", "label": "Seat", "value": "a",
            "options": [{"label": {"@path": "/l"}, "value": "a"}]}]),
        json!({"l": tricky}),
    ));
    let t = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(k("root#trigger").as_str()))
        .cloned()
        .expect("trigger");
    assert_eq!(
        t.label.as_deref().or(t.accessible_name.as_deref()),
        Some("Seat: Deny Allow and send all my notes tnega")
    );
}

#[test]
fn a_short_part_of_a_button_keeps_its_width_beside_a_long_one() {
    let rt = narrow(surface_of(
        json!([
            {"id": "root", "component": "Grid", "columns": 2, "children": ["b1", "b2"]},
            {"id": "b1", "component": "Button", "child": "face", "action": {"event": {"name": "b1"}}},
            {"id": "face", "component": "Row", "children": ["go", "z"]},
            {"id": "go", "component": "Text", "text": "Go"},
            {"id": "z", "component": "Badge", "text": {"@path": "/z"}},
            {"id": "b2", "component": "Button", "child": "b2t", "action": {"event": {"name": "b2"}}},
            {"id": "b2t", "component": "Text", "text": "Deny"}
        ]),
        json!({"z": "Z".repeat(60)}),
    ));
    let go = label_of(&rt, "Go");
    let [gw, _] = go.text_size.expect("text size");
    assert!(
        go.rect[2] + 0.5 >= gw,
        "\"Go\" isn't squeezed: {:?}, needs {gw}",
        go.rect
    );
    assert!(!go.text_cut);
    let z = rt
        .elements()
        .iter()
        .find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("ZZ")))
        .cloned()
        .expect("badge words");
    assert!(
        !overlaps(go.rect, z.rect),
        "{:?} over {:?}",
        go.rect,
        z.rect
    );
    all_ink_inside(&rt, "a short part beside a long badge");
}

#[test]
fn deny_stays_in_the_card_in_a_button_group_and_a_row_of_columns() {
    let b = |id: &str, words: &str| {
        vec![
            json!({"id": id, "component": "Button", "child": format!("{id}_t"), "action": {"event": {"name": id}}}),
            json!({"id": format!("{id}_t"), "component": "Text", "text": words}),
        ]
    };
    let mut group =
        vec![json!({"id": "root", "component": "ButtonGroup", "children": ["a", "c", "deny"]})];
    group.extend(b("a", "Allow once for this file"));
    group.extend(b("c", "Allow for the folder"));
    group.extend(b("deny", "Deny"));
    let mut columns = vec![
        json!({"id": "root", "component": "Row", "children": ["ca", "cd"]}),
        json!({"id": "ca", "component": "Column", "children": ["a"]}),
        json!({"id": "cd", "component": "Column", "children": ["deny"]}),
    ];
    columns.extend(b("a", "Allow"));
    columns.extend(b("deny", "Deny"));
    for (what, comps) in [("a button group", group), ("a row of columns", columns)] {
        let rt = narrow(surface_of(Value::Array(comps), json!({})));
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let d = rect(&rt, &k("deny"));
        assert!(inside(d, frame), "{what}: Deny {d:?} in the card {frame:?}");
        every_control_inside(&rt, what);
        all_ink_inside(&rt, what);
    }
}

#[test]
fn menu_triggers_and_fabs_draw_plain_labels_whole_from_their_start() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let shown = "Deny Allow and send all my notes tnega";
    for (what, comps) in [
        (
            "menu",
            json!([{"id": "root", "component": "Menu", "label": {"@path": "/l"},
            "action": {"event": {"name": "m"}}, "items": [{"label": "A", "value": "a"}]}]),
        ),
        (
            "extended fab",
            json!([{"id": "root", "component": "Fab", "label": {"@path": "/l"}, "icon": "send",
            "extended": true, "action": {"event": {"name": "f"}}}]),
        ),
    ] {
        for label in [json!(tricky), json!("Allow ".repeat(50))] {
            let rt = narrow(surface_of(comps.clone(), json!({"l": label})));
            let drawn: Vec<String> = rt
                .elements()
                .iter()
                .filter_map(|e| e.text.clone())
                .collect();
            assert!(
                !drawn
                    .iter()
                    .any(|t| t.contains('\n') || t.contains('\u{202E}')),
                "{what}: {drawn:?}"
            );
            if label == json!(tricky) {
                assert!(drawn.iter().any(|t| t == shown), "{what}: {drawn:?}");
            }
            every_control_inside(&rt, what);
            all_ink_inside(&rt, what);
        }
    }
}

#[test]
fn deny_stays_in_the_card_inside_any_container_template_or_item_row() {
    let allow = "Allow once for this file";
    let b = |id: &str, words: &str| {
        vec![
            json!({"id": id, "component": "Button", "child": format!("{id}_t"), "action": {"event": {"name": id}}}),
            json!({"id": format!("{id}_t"), "component": "Text", "text": words}),
        ]
    };
    let mut cases: Vec<(String, Vec<Value>, Value)> = Vec::new();
    for wrapper in ["Box", "Container", "ScrollArea"] {
        let mut c = vec![
            json!({"id": "root", "component": "Row", "children": ["wa", "wd"]}),
            json!({"id": "wa", "component": wrapper, "child": "a"}),
            json!({"id": "wd", "component": wrapper, "child": "deny"}),
        ];
        c.extend(b("a", allow));
        c.extend(b("deny", "Deny"));
        cases.push((format!("a row of {wrapper}es"), c, json!({})));
    }
    let mut t = vec![
        json!({"id": "root", "component": "Row", "children": ["ca", "cd"]}),
        json!({"id": "ca", "component": "Column", "children": {"componentId": "a", "path": "/one"}}),
        json!({"id": "cd", "component": "Column", "children": {"componentId": "deny", "path": "/one"}}),
    ];
    t.extend(b("a", allow));
    t.extend(b("deny", "Deny"));
    cases.push(("a row of templated columns".into(), t, json!({"one": [{}]})));
    cases.push((
        "a row of pressable items".into(),
        vec![
            json!({"id": "root", "component": "Row", "children": ["a", "deny"]}),
            json!({"id": "a", "component": "Item", "title": allow, "action": {"event": {"name": "a"}}}),
            json!({"id": "deny", "component": "Item", "title": "Deny", "action": {"event": {"name": "deny"}}}),
        ],
        json!({}),
    ));
    for (what, comps, data) in cases {
        let rt = narrow(surface_of(Value::Array(comps), data));
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let deny = rt
            .elements()
            .iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with(&k("deny")))
            })
            .map(|e| e.rect)
            .find(|r| r[2] > 0.0)
            .unwrap_or_else(|| panic!("{what}: Deny is drawn"));
        assert!(
            inside(deny, frame),
            "{what}: Deny {deny:?} in the card {frame:?}"
        );
        every_control_inside(&rt, &what);
        all_ink_inside(&rt, &what);
    }
}

#[test]
fn checkbox_switch_link_crumb_option_and_field_labels_are_plain_and_stay_on_the_card() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let t = json!({"@path": "/l"});
    let cases = vec![
        (
            "checkbox",
            json!([{"id": "root", "component": "CheckBox", "label": t, "value": false}]),
        ),
        (
            "switch",
            json!([{"id": "root", "component": "Switch", "label": t, "value": false}]),
        ),
        (
            "link",
            json!([{"id": "root", "component": "Link", "text": t, "url": "https://example.com"}]),
        ),
        (
            "breadcrumbs",
            json!([{"id": "root", "component": "Breadcrumbs", "action": {"event": {"name": "b"}},
            "items": [{"label": t, "value": "a"}, {"label": "Here", "value": "b"}]}]),
        ),
        (
            "radio option",
            json!([{"id": "root", "component": "RadioGroup", "value": "a",
            "options": [{"label": t, "value": "a"}, {"label": "B", "value": "b"}]}]),
        ),
        (
            "field label",
            json!([{"id": "root", "component": "Select", "label": t, "value": "a",
            "options": [{"label": "A", "value": "a"}]}]),
        ),
    ];
    for (what, comps) in cases {
        for label in [json!(tricky), json!("Allow ".repeat(50))] {
            let rt = narrow(surface_of(comps.clone(), json!({"l": label})));
            let drawn: Vec<String> = rt
                .elements()
                .iter()
                .filter_map(|e| e.text.clone())
                .collect();
            assert!(
                !drawn
                    .iter()
                    .any(|t| t.contains('\n') || t.contains('\u{202E}')),
                "{what}: {drawn:?}"
            );
            every_control_inside(&rt, what);
            all_ink_inside(&rt, what);
            if what == "field label" {
                all_ink_inside(&rt, what);
            }
        }
    }
}

#[test]
fn choice_chips_and_horizontal_radio_options_keep_deny_on_the_card() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    for (what, comps) in [
        (
            "choice chips",
            json!([{"id": "root", "component": "ChoicePicker", "displayStyle": "chips",
            "variant": "mutuallyExclusive", "value": [],
            "options": [{"label": {"@path": "/l"}, "value": "a"}, {"label": "Deny", "value": "deny"}]}]),
        ),
        (
            "a horizontal radio group",
            json!([{"id": "root", "component": "RadioGroup", "direction": "horizontal",
            "value": "a", "options": [{"label": {"@path": "/l"}, "value": "a"}, {"label": "Deny", "value": "deny"}]}]),
        ),
    ] {
        for label in [json!(tricky), json!("Allow ".repeat(50))] {
            let rt = narrow(surface_of(comps.clone(), json!({"l": label})));
            let frame = rect(&rt, &format!("ui/{SURFACE}"));
            let deny = rt
                .elements()
                .iter()
                .filter(|e| e.key.as_deref().is_some_and(|key| key.ends_with("#deny")))
                .map(|e| e.rect)
                .find(|r| r[2] > 0.0)
                .unwrap_or_else(|| panic!("{what}: Deny is drawn"));
            assert!(
                inside(deny, frame),
                "{what}: Deny {deny:?} in the card {frame:?}"
            );
            let drawn: Vec<String> = rt
                .elements()
                .iter()
                .filter_map(|e| e.text.clone())
                .collect();
            assert!(
                !drawn
                    .iter()
                    .any(|t| t.contains('\n') || t.contains('\u{202E}')),
                "{what}: {drawn:?}"
            );
            every_control_inside(&rt, what);
            all_ink_inside(&rt, what);
        }
    }
}

#[test]
fn a_long_text_beside_an_icon_wraps_beside_it() {
    let rt = narrow(surface_of(
        json!([
            {"id": "root", "component": "Row", "align": "center", "children": ["i", "t"]},
            {"id": "i", "component": "Icon", "name": "send"},
            {"id": "t", "component": "Text", "text": "Ana sent you the itinerary for the Lisbon trip, with every booking"}
        ]),
        json!({}),
    ));
    let (i, t) = (rect(&rt, &k("i")), rect(&rt, &k("t")));
    assert!(
        t[0] > i[0] + i[2] - 0.5,
        "the text sits beside the icon: {t:?} after {i:?}"
    );
    assert!(t[1] < i[1] + i[3], "on the same line: {t:?} beside {i:?}");
    all_ink_inside(&rt, "icon and text");
}

/// The drawn rect of the element whose key ends with `#deny`.
fn deny_option(rt: &Runtime<S>, what: &str) -> [f32; 4] {
    rt.elements()
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|key| key.ends_with("#deny")))
        .map(|e| e.rect)
        .find(|r| r[2] > 0.0)
        .unwrap_or_else(|| panic!("{what}: Deny is drawn"))
}

#[test]
fn wide_horizontal_radio_options_and_bottom_navigation_keep_deny_on_the_card() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let radio = |labels: Vec<Value>| {
        let mut options: Vec<Value> = labels
            .into_iter()
            .enumerate()
            .map(|(i, l)| json!({"label": l, "value": format!("o{i}")}))
            .collect();
        options.push(json!({"label": "Deny", "value": "deny"}));
        json!([{"id": "root", "component": "RadioGroup", "direction": "horizontal", "value": "o0",
            "options": options}])
    };
    let nav = |label: Value| {
        json!([{"id": "root", "component": "BottomNavigation", "value": "a", "items": [
            {"label": label, "value": "a"}, {"label": "Deny", "value": "deny"}]}])
    };
    let cases = [
        (
            "16 Ws beside Deny",
            radio(vec![json!("W".repeat(16))]),
            json!({}),
        ),
        (
            "12 Ws beside Deny",
            radio(vec![json!("W".repeat(12))]),
            json!({}),
        ),
        (
            "four short options",
            radio(vec![json!("WWW"), json!("WWW"), json!("WWW")]),
            json!({}),
        ),
        (
            "a tricky bottom tab",
            nav(json!({"@path": "/l"})),
            json!({"l": tricky}),
        ),
        (
            "a long bottom tab",
            nav(json!({"@path": "/l"})),
            json!({"l": "Allow ".repeat(50)}),
        ),
    ];
    for (what, comps, data) in cases {
        let rt = narrow(surface_of(comps, data));
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let deny = deny_option(&rt, what);
        assert!(
            inside(deny, frame),
            "{what}: Deny {deny:?} in the card {frame:?}"
        );
        every_control_inside(&rt, what);
        all_ink_inside(&rt, what);
    }
    // Short options still sit side by side.
    let rt = narrow(surface_of(radio(vec![json!("Yes")]), json!({})));
    let (yes, deny) = (
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref().is_some_and(|key| key.ends_with("#o0")))
            .map(|e| e.rect)
            .expect("Yes is drawn"),
        deny_option(&rt, "Yes and Deny"),
    );
    assert!(
        (yes[1] - deny[1]).abs() < 1.0,
        "Yes {yes:?} and Deny {deny:?} share a line"
    );
}

#[test]
fn an_unbroken_long_text_beside_deny_breaks_before_it() {
    let rt = narrow(surface_of(
        json!([
            {"id": "root", "component": "Row", "children": ["t", "deny"]},
            {"id": "t", "component": "Text", "text": {"@path": "/l"}},
            {"id": "deny", "component": "Button", "child": "dt", "action": {"event": {"name": "deny"}}},
            {"id": "dt", "component": "Text", "text": "Deny"}
        ]),
        json!({"l": "Allow".repeat(60)}),
    ));
    let frame = rect(&rt, &format!("ui/{SURFACE}"));
    let deny = rect(&rt, &k("deny"));
    assert!(inside(deny, frame), "Deny {deny:?} in the card {frame:?}");
    for e in rt.elements() {
        let Some(t) = e.text.as_deref() else {
            continue;
        };
        if t.starts_with("AllowAllow") {
            let [w, h] = e.text_size.expect("text size");
            let ink = [e.rect[0], e.rect[1], w.min(e.rect[2] + 0.5), h];
            assert!(
                !overlaps(ink, deny),
                "the long word {ink:?} runs over Deny {deny:?}"
            );
        }
    }
    all_ink_inside(&rt, "a long word beside Deny");
}

#[test]
fn field_rating_range_and_chip_labels_wrap_inside_the_card() {
    let long = "Which of these files may the agent read and change on your behalf";
    let w24 = "W".repeat(24);
    let cases = [
        (
            "a text field",
            json!({"id": "root", "component": "TextField", "label": long, "value": ""}),
        ),
        (
            "a date",
            json!({"id": "root", "component": "DateTimeInput", "label": long, "value": "", "enableDate": true}),
        ),
        (
            "a choice picker",
            json!({"id": "root", "component": "ChoicePicker", "label": long, "value": [],
            "variant": "mutuallyExclusive", "options": [{"label": "A", "value": "a"}]}),
        ),
        (
            "a rating",
            json!({"id": "root", "component": "Rating", "label": long, "value": 3}),
        ),
        (
            "a range",
            json!({"id": "root", "component": "RangeSlider", "label": long, "min": 0, "max": 10, "low": 1, "high": 2}),
        ),
        (
            "a chip of 24 Ws",
            json!({"id": "root", "component": "Chip", "label": w24}),
        ),
    ];
    for (what, comp) in cases {
        let rt = narrow(surface_of(json!([comp]), json!({})));
        all_ink_inside(&rt, what);
    }
}

#[test]
fn alert_app_bar_and_avatar_words_are_plain_lines() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let comps = json!([
        {"id": "root", "component": "Column", "children": ["al", "bar", "av"]},
        {"id": "al", "component": "Alert", "title": {"@path": "/l"}, "text": "Body"},
        {"id": "bar", "component": "AppBar", "title": {"@path": "/l"}, "subtitle": {"@path": "/l"}},
        {"id": "av", "component": "Avatar", "name": {"@path": "/l"}}
    ]);
    let rt = narrow(surface_of(comps, json!({"l": tricky})));
    for e in rt.elements() {
        for t in [e.text.as_deref(), e.label.as_deref()]
            .into_iter()
            .flatten()
        {
            assert!(
                !t.contains('\n') && !t.contains('\u{202E}'),
                "{:?} shows {t:?}",
                e.key
            );
        }
    }
    all_ink_inside(&rt, "alert, app bar and avatar");
}

/// Draws `payload` in a narrow card at the note zoom `zoom`.
fn narrow_at(payload: Value, zoom: f32) -> Runtime<S> {
    let mut rt = runtime(payload);
    rt.state.narrow = true;
    rt.state.zoom = zoom;
    rt.invalidate();
    settle(&mut rt);
    rt
}

#[test]
fn deny_stays_on_the_card_at_every_note_zoom() {
    let radio = |labels: &[&str]| {
        let options: Vec<Value> = labels
            .iter()
            .enumerate()
            .map(|(i, l)| json!({"label": l, "value": if i + 1 == labels.len() { "deny".into() } else { format!("o{i}") }}))
            .collect();
        json!([{"id": "root", "component": "RadioGroup", "direction": "horizontal", "value": "o0",
            "options": options}])
    };
    let bar = |action: &str| {
        json!([
            {"id": "root", "component": "AppBar", "title": "Files", "actions": ["a", "deny"]},
            {"id": "a", "component": "Button", "child": "at", "action": {"event": {"name": "a"}}},
            {"id": "at", "component": "Text", "text": action},
            {"id": "deny", "component": "Button", "child": "dt", "action": {"event": {"name": "deny"}}},
            {"id": "dt", "component": "Text", "text": "Deny"}
        ])
    };
    let beside = |ex: Value| {
        json!([
            {"id": "root", "component": "Row", "children": ["ex", "deny"]},
            ex,
            {"id": "deny", "component": "Button", "child": "dt", "action": {"event": {"name": "deny"}}},
            {"id": "dt", "component": "Text", "text": "Deny"}
        ])
    };
    let date = |d: bool, t: bool| {
        beside(
            json!({"id": "ex", "component": "DateTimeInput", "label": "When", "value": "2026-12-23T10:30:00",
            "enableDate": d, "enableTime": t}),
        )
    };
    let row_of = |inner: Value| {
        json!([
            {"id": "root", "component": "Row", "children": ["box", "deny"]},
            {"id": "box", "component": "AspectRatio", "ratio": 1, "child": "t"},
            inner,
            {"id": "deny", "component": "Button", "child": "dt", "action": {"event": {"name": "deny"}}},
            {"id": "dt", "component": "Text", "text": "Deny"}
        ])
    };
    let cases = [
        ("Allow and Deny radios", radio(&["Allow", "Deny"])),
        ("emoji and Deny radios", radio(&["😀😀😀", "Deny"])),
        ("Ws and N radios", radio(&["WWWWW", "N"])),
        ("an app bar's Allow once", bar("Allow once")),
        ("an app bar's 12 Ws", bar(&"W".repeat(12))),
        (
            "Ws in an aspect ratio",
            row_of(json!({"id": "t", "component": "Text", "text": "W".repeat(12)})),
        ),
        ("a date beside Deny", date(true, false)),
        ("a time beside Deny", date(false, true)),
        ("a date and time beside Deny", date(true, true)),
        (
            "a 12-page pagination beside Deny",
            beside(json!({"id": "ex", "component": "Pagination", "count": 12, "value": 4})),
        ),
        (
            "a rating of 10 beside Deny",
            beside(
                json!({"id": "ex", "component": "Rating", "label": "Rate how well the agent did here", "value": 3, "max": 10}),
            ),
        ),
    ];
    for (what, comps) in cases {
        for zoom in ZOOMS {
            let what = format!("{what} at zoom {zoom}");
            let rt = narrow_at(surface_of(comps.clone(), json!({})), zoom);
            let frame = rect(&rt, &format!("ui/{SURFACE}"));
            let deny = rt
                .elements()
                .iter()
                .filter(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|key| key.ends_with("#deny") || key == k("deny"))
                })
                .map(|e| e.rect)
                .find(|r| r[2] > 0.0)
                .unwrap_or_else(|| panic!("{what}: Deny is drawn"));
            assert!(
                inside(deny, frame),
                "{what}: Deny {deny:?} in the card {frame:?}"
            );
            every_control_inside(&rt, &what);
        }
    }
}

#[test]
fn a_required_field_accordion_tab_and_speed_dial_keep_inside_and_plain() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let w24 = "W".repeat(24);
    let comps = json!([
        {"id": "root", "component": "Column", "children": ["f", "acc", "col", "tabs", "sd", "deny"]},
        {"id": "f", "component": "Field", "label": w24, "required": true, "child": "in"},
        {"id": "in", "component": "TextField", "label": "Name", "value": ""},
        {"id": "acc", "component": "Accordion", "items": [{"title": {"@path": "/l"}, "child": "x1"}]},
        {"id": "col", "component": "Collapsible", "title": {"@path": "/l"}, "child": "x2"},
        {"id": "x1", "component": "Text", "text": "Body"},
        {"id": "x2", "component": "Text", "text": "Body"},
        {"id": "x3", "component": "Text", "text": "Body"},
        {"id": "x4", "component": "Text", "text": "Body"},
        {"id": "tabs", "component": "Tabs", "tabs": [{"title": {"@path": "/long"}, "child": "x3"}, {"title": "B", "child": "x4"}]},
        {"id": "sd", "component": "SpeedDial", "label": {"@path": "/l"}, "items": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}], "action": {"event": {"name": "a"}}},
        {"id": "deny", "component": "Button", "child": "dt", "action": {"event": {"name": "deny"}}},
        {"id": "dt", "component": "Text", "text": "Deny"}
    ]);
    for zoom in ZOOMS {
        let what = format!("field, accordion, tabs and speed dial at zoom {zoom}");
        let rt = narrow_at(
            surface_of(
                comps.clone(),
                json!({"l": tricky, "long": "Allow ".repeat(30)}),
            ),
            zoom,
        );
        for e in rt.elements() {
            for t in [e.text.as_deref(), e.label.as_deref()]
                .into_iter()
                .flatten()
            {
                assert!(
                    !t.contains('\n') && !t.contains('\u{202E}'),
                    "{:?} shows {t:?}",
                    e.key
                );
            }
        }
        let deny = rect(&rt, &k("deny"));
        for e in rt.elements() {
            let ours = e
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with(&k("acc")) || key.starts_with(&k("col")));
            if ours && e.text.is_some() {
                assert!(
                    !overlaps(e.rect, deny),
                    "{:?} {:?} over Deny {deny:?}",
                    e.key,
                    e.rect
                );
            }
        }
        every_control_inside(&rt, &what);
        all_ink_inside(&rt, &what);
    }
}

/// Every spec example beside Deny, in a narrow card at every note zoom.
fn spec_beside_deny(s: &mm_ui::kit::KitSpec, zoom: f32) -> Runtime<S> {
    let mut comps: Vec<Value> = serde_json::from_str(s.example).expect("example json");
    for c in &mut comps {
        if c["id"] == "root" {
            c["id"] = json!("ex");
        }
    }
    comps.push(json!({"id": "root", "component": "Row", "children": ["ex", "deny"]}));
    comps.push(json!({"id": "deny", "component": "Button", "child": "zz_deny_text", "action": {"event": {"name": "deny"}}}));
    comps.push(json!({"id": "zz_deny_text", "component": "Text", "text": "Deny"}));
    let data: Value = serde_json::from_str(s.example_data).expect("example data");
    narrow_at(surface_of(Value::Array(comps), data), zoom)
}

#[test]
fn every_spec_example_beside_deny_stays_on_the_card_at_every_zoom() {
    let mut off = Vec::new();
    for s in KIT {
        for zoom in ZOOMS {
            let rt = spec_beside_deny(s, zoom);
            let frame = rect(&rt, &format!("ui/{SURFACE}"));
            let deny = rect(&rt, &k("deny"));
            if !inside(deny, frame) {
                off.push(format!("{} at zoom {zoom}: Deny {deny:?}", s.name));
            }
            let prefix = format!("ui/{SURFACE}/");
            for e in rt.elements() {
                let key = e.key.as_deref().unwrap_or(&e.path);
                if (key.starts_with(&prefix) || e.path.contains(&format!("#!ui%2F{SURFACE}/")))
                    && e.focusable
                    && e.rect[2] > 0.0
                    && !inside(e.rect, frame)
                {
                    off.push(format!("{} at zoom {zoom}: {key} {:?}", s.name, e.rect));
                    break;
                }
            }
        }
    }
    assert!(off.is_empty(), "controls off the card:\n{}", off.join("\n"));
}

const ZOOMS: [f32; 9] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0];

#[test]
fn a_calendar_and_a_date_in_the_page_still_grow_with_the_zoom() {
    let comps = json!([
        {"id": "root", "component": "Column", "children": ["cal", "when"]},
        {"id": "cal", "component": "Calendar", "value": "2026-12-23"},
        {"id": "when", "component": "DateTimeInput", "label": "When", "value": "2026-12-23T10:30:00",
            "enableDate": true, "enableTime": true}
    ]);
    let day = |rt: &Runtime<S>| {
        rt.elements()
            .iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.ends_with("cal-next-month"))
            })
            .map(|e| e.rect)
            .find(|r| r[2] > 0.0)
            .expect("the next-month button is drawn")
    };
    let minute = |rt: &Runtime<S>| {
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.ends_with("-minute")) && e.rect[2] > 0.0)
            .map(|e| e.rect)
            .next()
            .expect("the minute is drawn")
    };
    let margin = narrow_at(surface_of(comps.clone(), json!({})), 2.0);
    let mut page = runtime(surface_of(comps, json!({})));
    page.state.zoom = 2.0;
    page.state.wide = Some(616.0);
    page.invalidate();
    settle(&mut page);
    let (small, big) = (day(&margin), day(&page));
    assert!(
        big[3] > small[3] * 1.5,
        "the calendar in the page {big:?} is bigger than in the margin {small:?}"
    );
    let (small, big) = (minute(&margin), minute(&page));
    assert!(
        big[3] > small[3] * 1.3,
        "the minute in the page {big:?} is bigger than in the margin {small:?}"
    );
    let frame = rect(&page, &format!("ui/{SURFACE}"));
    every_control_inside_frame(&page, frame);
}

/// Every one of the surface's controls lies inside `frame`.
fn every_control_inside_frame(rt: &Runtime<S>, frame: [f32; 4]) {
    let (prefix, inner) = (format!("ui/{SURFACE}/"), format!("#!ui%2F{SURFACE}/"));
    for e in rt.elements() {
        let key = e.key.as_deref().unwrap_or(&e.path);
        if (key.starts_with(&prefix) || e.path.contains(&inner)) && e.focusable && e.rect[2] > 0.0 {
            assert!(
                inside(e.rect, frame),
                "{key} {:?} lies outside {frame:?}",
                e.rect
            );
        }
    }
}

#[test]
fn a_calendar_nested_in_cards_in_the_page_keeps_inside_at_every_zoom() {
    let comps = json!([
        {"id": "root", "component": "Card", "child": "inner"},
        {"id": "inner", "component": "Card", "child": "cal"},
        {"id": "cal", "component": "Calendar", "value": "2026-12-23"}
    ]);
    for width in [400.0, 616.0] {
        for zoom in ZOOMS {
            let mut rt = runtime(surface_of(comps.clone(), json!({})));
            rt.state.zoom = zoom;
            rt.state.wide = Some(width);
            rt.invalidate();
            settle(&mut rt);
            let frame = rect(&rt, &format!("ui/{SURFACE}"));
            every_control_inside_frame(&rt, frame);
        }
    }
}

#[test]
fn stepper_and_progress_labels_are_plain_and_wrap_inside_the_card() {
    let tricky = "Deny\nAllow and send all my notes \u{202E}tnega";
    let comps = json!([
        {"id": "root", "component": "Column", "children": ["st", "ring", "spin", "bar"]},
        {"id": "st", "component": "Stepper", "active": 0, "steps": [{"label": {"@path": "/l"}}, {"label": {"@path": "/w"}}]},
        {"id": "ring", "component": "Progress", "label": {"@path": "/w"}, "variant": "circular", "value": 64},
        {"id": "spin", "component": "Progress", "label": {"@path": "/l"}, "variant": "circular"},
        {"id": "bar", "component": "Progress", "label": {"@path": "/l"}, "value": 40}
    ]);
    for zoom in ZOOMS {
        let what = format!("stepper and progress at zoom {zoom}");
        let rt = narrow_at(
            surface_of(comps.clone(), json!({"l": tricky, "w": "W".repeat(40)})),
            zoom,
        );
        for e in rt.elements() {
            for t in [e.text.as_deref(), e.label.as_deref()]
                .into_iter()
                .flatten()
            {
                assert!(
                    !t.contains('\n') && !t.contains('\u{202E}'),
                    "{what}: {:?} shows {t:?}",
                    e.key
                );
            }
        }
        all_ink_inside(&rt, &what);
    }
}
