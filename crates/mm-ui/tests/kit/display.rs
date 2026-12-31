//! Display and feedback: Typography, Badge, Chip, Avatar, Progress, Spinner, Kbd, Alert,
//! Skeleton, Tooltip, Link and CodeBlock.

use super::*;

#[test]
fn typography_draws_headings_as_headings() {
    let rt = scene("typography");
    let t = a11y(&rt);
    assert!(t.contains("Sintra and the coast"), "{t}");
    assert!(t.contains("heading"), "h2 is a heading:\n{t}");
    assert!(t.contains("DAY 2"), "overline is upper case");
}

#[test]
fn badges_chips_and_avatars_show_their_text() {
    let rt = scene("badge");
    let t = a11y(&rt);
    assert!(t.contains("Booked") && t.contains("12 stops"), "{t}");
    let rt = scene("avatar");
    let t = a11y(&rt);
    assert!(t.contains("Ada Moreno"), "the avatar is named:\n{t}");
}

#[test]
fn a_chip_sends_its_action_and_its_remove_action() {
    let mut rt = scene("chip");
    click(&mut rt, &k("a#press"));
    click(&mut rt, &k("b#remove"));
    let names: Vec<String> = rt
        .state
        .ui
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            UiEvent::Action { name, context, .. } => Some(format!(
                "{name}{}",
                context
                    .get("city")
                    .map(|c| format!(":{c}"))
                    .unwrap_or_default()
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        vec!["toggleDiet".to_string(), "removeCity:\"lis\"".to_string()]
    );
}

#[test]
fn an_avatar_with_a_picture_outside_the_note_falls_back_to_initials() {
    // A bound path that leaves the note's folder draws the initials, never the file.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Avatar", "name": "Sam Lee", "image": {"@path": "/pic"}}]),
        json!({"pic": "../../etc/hosts"}),
    ));
    assert!(rt.find(&k("root")).is_some());
    assert!(a11y(&rt).contains("Sam Lee"));
}

#[test]
fn progress_follows_the_data_model_and_clamps_bound_values() {
    let mut rt = scene("progress");
    assert!(a11y(&rt).contains("40%"), "{}", a11y(&rt));
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/packed", "value": 250}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(a11y(&rt).contains("100%"), "held at 100");
    // No value: a moving bar, still drawn.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Progress", "label": "Searching"}]),
        json!({}),
    ));
    assert!(rt.find(&k("root")).is_some());
}

#[test]
fn spinner_kbd_alert_and_skeleton_draw() {
    for (name, needle) in [
        ("spinner", Some("Checking trains")),
        ("kbd", None),
        ("alert", Some("Strike on Thursday")),
        ("skeleton", None),
    ] {
        let rt = scene(name);
        assert!(rt.find(&k("root")).is_some(), "{name}");
        if let Some(n) = needle {
            assert!(a11y(&rt).contains(n), "{name}: {}", a11y(&rt));
        }
    }
}

#[test]
fn a_tooltip_shows_on_hover_inside_the_surface_and_hides_after() {
    let mut rt = scene("tooltip");
    assert!(rt.find(&k("tip#tip")).is_none(), "hidden at first");
    let r = rt.presented(&k("b")).expect("child drawn").0;
    rt.pointer_move(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    settle(&mut rt);
    assert!(rt.find(&k("tip#tip")).is_some(), "shown on hover");
    assert!(a11y(&rt).contains("Free cancellation"));
    // It stays inside the surface's frame.
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    let tip = rt.presented(&k("tip#tip")).expect("tip").0;
    assert!(
        tip[0] >= frame[0] - 0.5 && tip[0] + tip[2] <= frame[0] + frame[2] + 0.5,
        "tip {tip:?} inside frame {frame:?} across"
    );
    assert!(
        tip[1] >= frame[1] - 0.5 && tip[1] + tip[3] <= frame[1] + frame[3] + 0.5,
        "tip {tip:?} inside frame {frame:?} up and down"
    );
    rt.pointer_move(700.0, 880.0);
    settle(&mut rt);
    assert!(rt.find(&k("tip#tip")).is_none(), "hidden after");
}

#[test]
fn a_tooltip_kept_open_by_focus_stays_in_the_surface_and_takes_room_in_it() {
    // The longest hint allowed, on a Link that keeps focus after its press.
    let tip = "x ".repeat(mm_ui::kit::MAX_TIP_CHARS / 2);
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Column", "children": ["tip", "after"]},
            {"id": "tip", "component": "Tooltip", "child": "go", "text": tip.trim_end()},
            {"id": "go", "component": "Link", "text": "Tickets", "url": "https://example.com/t"},
            {"id": "after", "component": "Text", "text": "Below"}
        ]),
        json!({}),
    ));
    let below = rt.presented(&k("after")).expect("drawn").0;
    click(&mut rt, &k("go"));
    rt.state.ui.take_events();
    assert!(rt.find(&k("tip#tip")).is_some(), "focus keeps it open");
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    let r = rt.presented(&k("tip#tip")).expect("tip").0;
    assert!(inside(r, frame), "tip {r:?} inside the surface {frame:?}");
    // It's in the flow: what came after moves down rather than being covered.
    let moved = rt.presented(&k("after")).expect("drawn").0;
    assert!(moved[1] >= r[1] + r[3] - 0.5, "{moved:?} is under {r:?}");
    assert!(moved[1] > below[1]);
}

#[test]
fn a_tooltip_from_the_data_model_with_line_breaks_isnt_shown() {
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Tooltip", "child": "go", "text": {"@path": "/t"}},
            {"id": "go", "component": "Button", "child": "l", "action": {"event": {"name": "x"}}},
            {"id": "l", "component": "Text", "text": "Go"}
        ]),
        json!({"t": "\n\n\n\nOpen https://real-looking.example/tickets?"}),
    ));
    let r = rt.presented(&k("root")).expect("drawn").0;
    rt.pointer_move(r[0] + 4.0, r[1] + 4.0);
    settle(&mut rt);
    assert!(rt.find(&k("root#tip")).is_none());
    assert!(!a11y(&rt).contains("real-looking"));
}

#[test]
fn code_with_hidden_characters_is_neither_shown_nor_copied() {
    // From the data model: the block says why and offers no Copy.
    for bad in [
        "ls \u{202E}txt.exe",
        "echo a\u{200B}b",
        "printf '\u{1b}[2J'",
        "rm\r -rf",
        "a\0b",
    ] {
        let rt = runtime(surface_of(
            json!([{"id": "root", "component": "CodeBlock", "code": {"@path": "/c"}}]),
            json!({ "c": bad }),
        ));
        assert!(rt.find(&k("root#copy")).is_none(), "{bad:?}");
        assert!(a11y(&rt).contains("isn't shown or copied"), "{bad:?}");
    }
    // Over the character cap, even on one line.
    let long = "y".repeat(mm_ui::kit::MAX_CODE_CHARS + 1);
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "CodeBlock", "code": {"@path": "/c"}}]),
        json!({ "c": long }),
    ));
    assert!(rt.find(&k("root#copy")).is_none());
    // More characters that draw nothing.
    for bad in [
        "a\u{E0041}b",
        "a\u{FE00}b",
        "a\u{3164}b",
        "a\u{034F}b",
        "a\u{2800}b",
    ] {
        let rt = runtime(surface_of(
            json!([{"id": "root", "component": "CodeBlock", "code": {"@path": "/c"}}]),
            json!({ "c": bad }),
        ));
        assert!(rt.find(&k("root#copy")).is_none(), "{bad:?}");
    }
    // Windows line endings are plain line feeds.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "CodeBlock", "code": "a\r\nb"}]),
        json!({}),
    ));
    assert!(rt.find(&k("root#copy")).is_some());
    // Tabs and line feeds are fine.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "CodeBlock", "code": "a\tb\nc"}]),
        json!({}),
    ));
    assert!(rt.find(&k("root#copy")).is_some());
}

#[test]
fn a_link_asks_to_open_its_address_and_never_a_bad_one() {
    let mut rt = scene("link");
    click(&mut rt, &k("root"));
    let events = rt.state.ui.take_events();
    assert!(
        matches!(events.as_slice(), [UiEvent::OpenUrl { url, .. }] if url == "https://www.parquesdesintra.pt"),
        "{events:?}"
    );
    // A bound address that turns into something else draws no link at all.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Link", "text": "Go", "url": {"@path": "/u"}}]),
        json!({"u": "javascript:alert(1)"}),
    ));
    assert!(rt.find(&k("root")).is_none());
}

#[test]
fn a_link_to_a_mail_address_works_from_the_data_model() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Link", "text": "Write to the host", "url": {"@path": "/u"}}]),
        json!({"u": "mailto:host@example.com"}),
    ));
    click(&mut rt, &k("root"));
    let events = rt.state.ui.take_events();
    assert!(
        matches!(events.as_slice(), [UiEvent::OpenUrl { url, .. }] if url == "mailto:host@example.com"),
        "{events:?}"
    );
}

#[test]
fn a_long_code_block_is_cut_with_a_note() {
    let code: String = (0..mm_ui::kit::MAX_CODE_LINES + 25)
        .map(|i| format!("line {i}\n"))
        .collect();
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "CodeBlock", "code": {"@path": "/c"}}]),
        json!({ "c": code }),
    ));
    let t = a11y(&rt);
    assert!(t.contains("25 more lines not shown"), "{t}");
    assert!(rt.find(&k("root#copy")).is_some());
}

#[test]
fn a_tooltips_text_contrasts_with_its_box() {
    // The hint sits on rune-kit's float surface, which is the inverse of the page, so its text
    // takes the inverse text colour, in light and dark.
    for dark in [false, true] {
        let look = Look::new(dark);
        let c = &look.kit.c;
        assert_ne!(c.text_inverse, c.surface_float, "dark: {dark}");
        assert_ne!(look.text, c.text_inverse, "dark: {dark}");
    }
}

#[test]
fn a_long_unbroken_hint_wraps_inside_the_surface() {
    let tip = "x".repeat(mm_ui::kit::MAX_TIP_CHARS);
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Tooltip", "child": "b", "text": tip},
            {"id": "b", "component": "Button", "child": "l", "action": {"event": {"name": "x"}}},
            {"id": "l", "component": "Text", "text": "Go"}
        ]),
        json!({}),
    ));
    let r = rt.presented(&k("root")).expect("drawn").0;
    rt.pointer_move(r[0] + 4.0, r[1] + 4.0);
    settle(&mut rt);
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    let t = rt.presented(&k("root#tip")).expect("open").0;
    assert!(
        t[0] + t[2] <= frame[0] + frame[2] + 0.5,
        "{t:?} inside {frame:?}"
    );
    assert!(t[2] <= 260.5, "{t:?}");
}
