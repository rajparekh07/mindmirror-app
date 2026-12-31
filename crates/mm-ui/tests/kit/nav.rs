//! Navigation and menus: Breadcrumbs, Pagination, Stepper, BottomNavigation, Sidebar, Menu,
//! ContextMenu, Menubar, NavigationMenu, Command, SpeedDial and Fab.

use super::*;

#[test]
fn breadcrumbs_send_earlier_items_and_the_last_is_plain_text() {
    let mut rt = scene("breadcrumbs");
    click(&mut rt, &k("root#pt"));
    assert_eq!(picks(&mut rt), vec!["goTo:pt"]);
    assert!(
        rt.find(&k("root#lis")).is_none(),
        "the current item isn't a link"
    );
}

#[test]
fn pagination_moves_writes_the_page_and_sends_it() {
    let mut rt = scene("pagination");
    click(&mut rt, &k("root#next"));
    assert_eq!(model(&rt, "/page"), json!(5));
    click(&mut rt, &k("root#12"));
    assert_eq!(model(&rt, "/page"), json!(12));
    assert!(rt.find(&k("root#next")).is_some());
    click(&mut rt, &k("root#next"));
    assert_eq!(
        model(&rt, "/page"),
        json!(12),
        "next is off on the last page"
    );
    assert_eq!(picks(&mut rt), vec!["showPage:5", "showPage:12"]);
}

#[test]
fn a_stepper_says_where_the_user_is() {
    let rt = scene("stepper");
    let t = a11y(&rt);
    assert!(t.contains("Step 1 of 3: Dates, done"), "{t}");
    assert!(t.contains("Step 2 of 3: Rooms, current"), "{t}");
    assert!(t.contains("Step 3 of 3: Pay, to do"), "{t}");
}

#[test]
fn bottom_navigation_and_sidebar_move_the_current_item() {
    let mut rt = scene("bottomnavigation");
    click(&mut rt, &k("root#saved"));
    assert_eq!(model(&rt, "/view"), json!("saved"));
    let mut rt = scene("sidebar");
    assert!(
        a11y(&rt).contains("plan"),
        "the page shows the current item"
    );
    click(&mut rt, &k("root#people"));
    assert_eq!(model(&rt, "/at"), json!("people"));
    assert!(a11y(&rt).contains("people"));
}

#[test]
fn a_menu_opens_inside_the_surface_picks_and_closes() {
    let mut rt = scene("menu");
    assert!(rt.find(&k("root#panel")).is_none(), "closed at first");
    click(&mut rt, &k("root#trigger"));
    assert!(rt.find(&k("root#panel")).is_some(), "open");
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    let panel = rt.presented(&k("root#panel")).expect("panel").0;
    assert!(
        panel[0] >= frame[0] - 0.5 && panel[0] + panel[2] <= frame[0] + frame[2] + 0.5,
        "panel {panel:?} inside frame {frame:?}"
    );
    click(&mut rt, &k("root#share"));
    assert_eq!(picks(&mut rt), vec!["tripMenu:share"]);
    assert!(rt.find(&k("root#panel")).is_none(), "closes after a pick");
}

#[test]
fn a_menu_closes_on_escape_and_disabled_items_do_nothing() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Menu", "label": "M", "action": {"event": {"name": "m"}}, "items": [
            {"label": "A", "value": "a", "disabled": true}, {"label": "B", "value": "b"}]}]),
        json!({}),
    ));
    click(&mut rt, &k("root#trigger"));
    click(&mut rt, &k("root#a"));
    assert!(picks(&mut rt).is_empty(), "disabled sends nothing");
    // Escape reaches the menu once focus is in it, as it is after the trigger's press.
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
    assert!(rt.find(&k("root#panel")).is_none(), "Escape closes it");
}

#[test]
fn a_context_menu_opens_on_right_click() {
    let mut rt = scene("contextmenu");
    assert!(rt.popup_menu().is_none());
    let r = rt.presented(&k("card")).expect("card").0;
    rt.secondary_down(r[0] + 20.0, r[1] + 10.0);
    rt.secondary_up(r[0] + 20.0, r[1] + 10.0);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("opens").clone();
    assert!(
        menu.entries()
            .iter()
            .any(|e| matches!(e, PopupEntry::Item(i) if i.id() == "item:remove")),
        "{:?}",
        menu.entries()
    );
    rt.resolve_popup(Some("item:remove")).expect("picked");
    settle(&mut rt);
    assert_eq!(picks(&mut rt), vec!["cardMenu:remove"]);
}

#[test]
fn a_menubar_opens_one_menu_at_a_time() {
    let mut rt = scene("menubar");
    click(&mut rt, &k("root#menu0"));
    assert!(rt.find(&k("root#menu0#panel")).is_some());
    click(&mut rt, &k("root#menu0#export"));
    assert_eq!(picks(&mut rt), vec!["menu:export"]);
    assert!(rt.find(&k("root#menu0#panel")).is_none());
}

#[test]
fn a_navigation_menu_opens_its_sub_items() {
    let mut rt = scene("navigationmenu");
    click(&mut rt, &k("root#overview"));
    click(&mut rt, &k("root#days"));
    assert!(rt.find(&k("root#days#panel")).is_some());
    click(&mut rt, &k("root#days#d2"));
    assert_eq!(picks(&mut rt), vec!["open:overview", "open:d2"]);
}

#[test]
fn a_command_filters_and_runs() {
    let mut rt = scene("command");
    assert!(rt.find(&k("root#export")).is_some());
    click(&mut rt, &k("root#filter"));
    typ(&mut rt, "rest");
    assert!(rt.find(&k("root#export")).is_none(), "filtered out");
    click(&mut rt, &k("root#food"));
    assert_eq!(picks(&mut rt), vec!["run:food"]);
    typ(&mut rt, "zzz");
    let mut rt2 = scene("command");
    click(&mut rt2, &k("root#filter"));
    typ(&mut rt2, "zzz");
    assert!(a11y(&rt2).contains("No results"));
}

#[test]
fn a_speed_dial_fans_out_and_a_fab_presses() {
    let mut rt = scene("speeddial");
    assert!(rt.find(&k("root#note")).is_none());
    click(&mut rt, &k("root#main"));
    click(&mut rt, &k("root#note"));
    assert_eq!(picks(&mut rt), vec!["add:note"]);
    assert!(rt.find(&k("root#note")).is_none(), "closes after a pick");
    let mut rt = scene("fab");
    click(&mut rt, &k("root#press"));
    assert_eq!(picks(&mut rt), vec!["newTrip:"]);
}

#[test]
fn a_long_menu_in_a_narrow_card_stays_inside_it_both_ways() {
    let items: Vec<Value> = (0..20)
        .map(|i| json!({"label": format!("Item number {i} with a long label"), "value": format!("v{i}")}))
        .collect();
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Column", "children": ["m", "after"]},
            {"id": "m", "component": "Menu", "label": "More", "action": {"event": {"name": "m"}}, "items": items},
            {"id": "after", "component": "Button", "child": "after_t", "action": {"event": {"name": "after"}}},
            {"id": "after_t", "component": "Text", "text": "After"}
        ]),
        json!({}),
    ));
    rt.state.narrow = true;
    rt.invalidate();
    settle(&mut rt);
    click(&mut rt, &k("m#trigger"));
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    assert!(frame[2] <= 236.5, "the card is narrow: {frame:?}");
    for key in ["m#panel", "m#v0", "m#v19"] {
        let r = rt.presented(&k(key)).expect("drawn").0;
        assert!(inside(r, frame), "{key} {r:?} inside {frame:?}");
    }
    // What came after the menu moved down, so the menu covers nothing and every item is
    // pressed where it's drawn.
    let panel = rt.presented(&k("m#panel")).expect("panel").0;
    let after = rt.presented(&k("after")).expect("after").0;
    assert!(after[1] >= panel[1] + panel[3] - 0.5);
    let last = rt.presented(&k("m#v19")).expect("last").0;
    click_at(&mut rt, last[0] + 8.0, last[1] + last[3] / 2.0);
    assert_eq!(picks(&mut rt), vec!["m:v19"]);
}

#[test]
fn menu_and_sidebar_rows_count_toward_the_drawing_limit() {
    let rows: Vec<Value> = (0..50)
        .map(|i| json!({"label": format!("Row {i}"), "value": format!("r{i}")}))
        .collect();
    let items: Vec<Value> = (0..60).map(|i| json!({ "n": i })).collect();
    let parts = [
        json!({"id": "part", "component": "Command", "action": {"event": {"name": "c"}}, "items": rows}),
        json!({"id": "part", "component": "Sidebar", "value": "r0", "sections": [{"items": rows}]}),
        json!({"id": "part", "component": "Breadcrumbs", "action": {"event": {"name": "b"}}, "items": rows}),
    ];
    for part in parts {
        let rt = runtime(surface_of(
            json!([
                {"id": "root", "component": "List", "children": {"componentId": "part", "path": "/items"}},
                part
            ]),
            json!({ "items": items }),
        ));
        let drawn = (0..60)
            .flat_map(|i| (0..50).map(move |j| (i, j)))
            .filter(|(i, j)| rt.find(&k(&format!("part@{i}#r{j}"))).is_some())
            .count();
        assert!(
            drawn <= mm_ui::render::MAX_DRAWN,
            "{}: {drawn} rows drawn",
            part["component"]
        );
        assert!(drawn > 0, "{}: none drawn", part["component"]);
    }
}

#[test]
fn a_navigation_menu_with_no_action_sends_nothing() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "NavigationMenu", "items": [
            {"label": "Overview", "value": "overview"},
            {"label": "Days", "value": "days", "items": [{"label": "Day 1", "value": "d1"}]}]}]),
        json!({}),
    ));
    click(&mut rt, &k("root#overview"));
    click(&mut rt, &k("root#days"));
    assert!(rt.find(&k("root#days#panel")).is_some());
    click(&mut rt, &k("root#days#d1"));
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn a_context_menu_keeps_mindmirrors_follow_up_first() {
    let mut rt = scene("contextmenu");
    rt.state.ui.name_agent(&agent(), "Claude Code");
    rt.state.ui.set_follow_up(SURFACE, true);
    rt.invalidate();
    settle(&mut rt);
    let r = rt.presented(&k("card")).expect("card").0;
    let (x, y) = (r[0] + 20.0, r[1] + 10.0);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    // The menu is mindmirror's own pop-up, outside the agent's surface, with its follow-up
    // first.
    let menu = rt.popup_menu().expect("opens").clone();
    let entries = menu.entries();
    assert!(
        matches!(&entries[0], PopupEntry::Item(i) if i.id() == "mindmirror:ask" && i.title() == "Ask Claude Code\u{2026}"),
        "{entries:?}"
    );
    assert!(matches!(entries[1], PopupEntry::Separator));
    rt.resolve_popup(Some("mindmirror:ask")).expect("picked");
    settle(&mut rt);
    match rt.state.ui.take_events().as_slice() {
        [UiEvent::FollowUp { surface_id, at }] => {
            assert_eq!(surface_id, SURFACE);
            assert!((at.0 - x).abs() < 0.5 && (at.1 - y).abs() < 0.5, "{at:?}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_context_menu_on_a_card_with_nothing_to_follow_up_has_only_the_agents_items() {
    // A kept card, or one whose answer is gone: no follow-up to offer.
    let mut rt = scene("contextmenu");
    let r = rt.presented(&k("card")).expect("card").0;
    rt.secondary_down(r[0] + 20.0, r[1] + 10.0);
    rt.secondary_up(r[0] + 20.0, r[1] + 10.0);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("opens").clone();
    assert!(
        menu.entries()
            .iter()
            .all(|e| !matches!(e, PopupEntry::Item(i) if i.id() == "mindmirror:ask")),
        "{:?}",
        menu.entries()
    );
    // An id the menu didn't offer sends nothing.
    rt.resolve_popup(Some("mindmirror:ask")).ok();
    settle(&mut rt);
    assert!(rt.state.ui.take_events().is_empty());
}

#[test]
fn a_context_menu_deep_in_a_clipped_box_still_opens_at_the_pointer() {
    let mut comps = vec![
        json!({"id": "root", "component": "AspectRatio", "ratio": 4, "child": "cm"}),
        json!({"id": "cm", "component": "ContextMenu", "child": "tall", "action": {"event": {"name": "m"}},
            "items": [{"label": "Remove", "value": "remove"}]}),
    ];
    comps.extend(tall_column());
    let mut rt = runtime(surface_of(Value::Array(comps), json!({})));
    rt.state.ui.set_follow_up(SURFACE, true);
    rt.invalidate();
    settle(&mut rt);
    let b = rt.presented(&k("root")).expect("box").0;
    let (x, y) = (b[0] + 20.0, b[1] + 10.0);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("opens").clone();
    assert!(matches!(&menu.entries()[0], PopupEntry::Item(i) if i.id() == "mindmirror:ask"));
}

#[test]
fn bottom_navigation_tabs_and_menubar_triggers_count_toward_the_drawing_limit() {
    let tabs: Vec<Value> = (0..6)
        .map(|i| json!({"label": format!("T{i}"), "value": format!("r{i}")}))
        .collect();
    let menus: Vec<Value> = (0..8)
        .map(|i| json!({"label": format!("M{i}"), "items": [{"label": "A", "value": format!("a{i}")}]}))
        .collect();
    let cases = [
        (
            json!({"id": "part", "component": "BottomNavigation", "value": "r0", "items": tabs}),
            400,
            6,
            "r",
        ),
        (
            json!({"id": "part", "component": "Menubar", "action": {"event": {"name": "m"}}, "menus": menus}),
            300,
            8,
            "menu",
        ),
    ];
    for (part, n, per, prefix) in cases {
        let items: Vec<Value> = (0..n).map(|i| json!({ "n": i })).collect();
        let rt = runtime(surface_of(
            json!([
                {"id": "root", "component": "List", "children": {"componentId": "part", "path": "/items"}},
                part
            ]),
            json!({ "items": items }),
        ));
        let drawn = (0..n)
            .flat_map(|i| (0..per).map(move |j| (i, j)))
            .filter(|(i, j)| rt.find(&k(&format!("part@{i}#{prefix}{j}"))).is_some())
            .count();
        assert!(
            drawn <= mm_ui::render::MAX_DRAWN,
            "{}: {drawn} drawn",
            part["component"]
        );
        assert!(drawn > 0, "{}: none drawn", part["component"]);
    }
}

#[test]
fn a_context_menus_words_reach_the_native_pop_up_as_one_short_plain_line() {
    let long = "x".repeat(5000);
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "ContextMenu", "child": "t", "action": {"event": {"name": "m"}},
            "items": [{"label": "Two\nlines", "value": "a"}, {"label": "evil\u{202E}txt", "value": "b"},
                {"label": long, "value": "c"}]},
            {"id": "t", "component": "Text", "text": "Card"}]),
        json!({}),
    ));
    let r = rt.presented(&k("t")).expect("text").0;
    rt.secondary_down(r[0] + 5.0, r[1] + 5.0);
    rt.secondary_up(r[0] + 5.0, r[1] + 5.0);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("opens").clone();
    let titles: Vec<String> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            PopupEntry::Item(i) => Some(i.title().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(titles[0], "Two lines");
    assert_eq!(titles[1], "eviltxt");
    assert_eq!(titles[2].chars().count(), 80);
    assert!(titles[2].ends_with('\u{2026}'));
}

#[test]
fn a_menubar_wraps_so_every_menu_can_be_reached_in_a_narrow_card() {
    let menus: Vec<Value> = (0..8)
        .map(|i| json!({"label": format!("Menu {i}"), "items": [{"label": "Open", "value": format!("open{i}")}]}))
        .collect();
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Menubar", "action": {"event": {"name": "menu"}}, "menus": menus}]),
        json!({}),
    ));
    rt.state.narrow = true;
    rt.invalidate();
    settle(&mut rt);
    let frame = rt.presented(&format!("ui/{SURFACE}")).expect("frame").0;
    assert!(frame[2] <= 236.5, "the card is narrow: {frame:?}");
    for i in 0..8 {
        let t = rt
            .presented(&k(&format!("root#menu{i}")))
            .expect("trigger")
            .0;
        assert!(inside(t, frame), "menu {i}: {t:?} in {frame:?}");
    }
}
