//! Applying payloads to a note: ownership, slots, tree rules and limits.

use crate::common::*;
use mm_ui::{
    Catalog, Change, ErrorCode, Limits, NoteSurfaces, Slot, parse_text, parse_ui_remove,
    parse_ui_show,
};
use serde_json::{Value, json};

fn note() -> NoteSurfaces {
    NoteSurfaces::new(Limits::default())
}

fn data(surface: &str, path: &str, value: Value) -> Value {
    json!({"version": "1.0", "updateDataModel": {"surfaceId": surface, "path": path, "value": value}})
}

fn delete(surface: &str) -> Value {
    json!({"version": "1.0", "deleteSurface": {"surfaceId": surface}})
}

#[test]
fn create_update_data_delete() {
    let mut n = note();
    let me = agent();
    let ch = apply(
        &mut n,
        &me,
        create(
            "s",
            json!([
                {"id": "root", "component": "Column", "children": ["t"]},
                text("t")
            ]),
        ),
    )
    .unwrap();
    assert_eq!(
        ch,
        [Change::Created {
            surface_id: "s".into()
        }]
    );
    let s = n.get("s").unwrap();
    assert_eq!(s.slot, Slot::Inline);
    assert_eq!(s.catalog, Catalog::Mindmirror);
    assert_eq!(s.root().unwrap().child_ids(), ["t"]);

    let ch = apply(&mut n, &me, update("s", json!([text("t"), text("u")]))).unwrap();
    assert_eq!(
        ch,
        [Change::ComponentsUpdated {
            surface_id: "s".into(),
            ids: vec!["t".into(), "u".into()]
        }]
    );
    assert_eq!(n.get("s").unwrap().components.len(), 3);

    apply(&mut n, &me, data("s", "/user/name", json!("Sam"))).unwrap();
    assert_eq!(
        n.get("s").unwrap().data_model,
        json!({"user": {"name": "Sam"}})
    );

    let ch = apply(&mut n, &me, delete("s")).unwrap();
    assert_eq!(
        ch,
        [Change::Deleted {
            surface_id: "s".into()
        }]
    );
    assert!(n.get("s").is_none());
}

#[test]
fn surface_id_can_be_reused_after_delete() {
    let mut n = note();
    apply(&mut n, &agent(), create("s", json!([text("root")]))).unwrap();
    apply(&mut n, &agent(), delete("s")).unwrap();
    apply(&mut n, &agent(), create("s", json!([text("root")]))).unwrap();
}

#[test]
fn creating_an_open_surface_again_is_an_integrity_error() {
    let mut n = note();
    apply(&mut n, &agent(), create("s", json!([text("root")]))).unwrap();
    let e = apply(&mut n, &agent(), create("s", json!([text("root")]))).unwrap_err();
    assert_has(&e, ErrorCode::Integrity, "already open");
}

#[test]
fn updates_need_an_open_surface() {
    let mut n = note();
    let e = apply(&mut n, &agent(), update("ghost", json!([text("root")]))).unwrap_err();
    assert_has(&e, ErrorCode::Integrity, "no surface \"ghost\"");
    let e = apply(&mut n, &agent(), data("ghost", "/a", json!(1))).unwrap_err();
    assert!(e.has(ErrorCode::Integrity));
}

#[test]
fn deleting_an_unknown_surface_is_ignored() {
    let mut n = note();
    let ch = apply(&mut n, &agent(), delete("ghost")).unwrap();
    assert_eq!(
        ch,
        [Change::Ignored {
            surface_id: "ghost".into()
        }]
    );
}

#[test]
fn agents_only_touch_their_own_surfaces() {
    let mut n = note();
    apply(&mut n, &agent(), create("mine", json!([text("root")]))).unwrap();
    let them = other_agent();
    for msg in [
        update("mine", json!([text("root")])),
        data("mine", "/x", json!(1)),
        delete("mine"),
        create("mine", json!([text("root")])),
    ] {
        let e = apply(&mut n, &them, msg).unwrap_err();
        assert_has(&e, ErrorCode::PermissionDenied, "belongs to another agent");
        assert_eq!(e.first().unwrap().surface_id.as_deref(), Some("mine"));
    }
    let e = n
        .apply(
            &them,
            &parse_ui_remove(&json!({"surfaceId": "mine"})).unwrap(),
        )
        .unwrap_err();
    assert!(e.has(ErrorCode::PermissionDenied));
    assert!(n.get("mine").is_some());
    // mindmirror itself can always remove it.
    assert!(n.remove("mine").is_some());
}

#[test]
fn an_edit_changes_one_surface_whoever_made_it_and_nothing_else() {
    let mut n = note();
    for id in ["first", "card", "last"] {
        apply(&mut n, &agent(), create(id, json!([text("root")]))).unwrap();
    }
    let edit = |n: &mut NoteSurfaces, messages: Value| {
        let p = parse_ui_show(&json!({"messages": messages}), &Limits::default()).unwrap();
        n.edit("card", &p)
    };
    let order = |n: &NoteSurfaces| {
        let ids: Vec<String> = n.surfaces().iter().map(|s| s.id.clone()).collect();
        ids
    };

    edit(
        &mut n,
        json!([
            update("card", json!([text("extra")])),
            data("card", "/a", json!(1))
        ]),
    )
    .unwrap();
    let s = n.get("card").unwrap();
    assert_eq!((s.components.len(), &s.data_model), (2, &json!({"a": 1})));

    // Whole, with or without the delete an agent may put before it: same place, slot and owner.
    let mut whole = create("card", json!([text("root")]));
    whole["createSurface"]["metadata"] =
        json!({"extensions": {"mindmirror": {"slot": "wholeNote"}}});
    for messages in [json!([whole]), json!([delete("card"), whole])] {
        let ch = edit(&mut n, messages).unwrap();
        assert_eq!(
            ch,
            [Change::Created {
                surface_id: "card".into()
            }]
        );
        let s = n.get("card").unwrap();
        assert_eq!((s.components.len(), s.slot), (1, Slot::Inline));
        assert_eq!(s.owner, agent());
        assert_eq!(order(&n), ["first", "card", "last"]);
    }

    let before = n.clone();
    let e = edit(
        &mut n,
        json!([data("card", "/b", json!(2)), delete("card")]),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::PermissionDenied, "not for it to go");
    let e = edit(
        &mut n,
        json!([
            data("card", "/b", json!(2)),
            update("first", json!([text("root")]))
        ]),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::PermissionDenied, "\"card\" only");
    let e = edit(
        &mut n,
        json!([create(
            "card",
            json!([{"id": "root", "component": "Column", "children": ["root"]}])
        )]),
    )
    .unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed) || e.has(ErrorCode::UnallowedParent));
    assert_eq!(n, before, "nothing changed");

    n.remove("card");
    let e = edit(&mut n, json!([data("card", "/b", json!(2))])).unwrap_err();
    assert_has(&e, ErrorCode::PermissionDenied, "the user took it out");
}

#[test]
fn payloads_are_all_or_nothing() {
    let mut n = note();
    apply(&mut n, &agent(), create("a", json!([text("root")]))).unwrap();
    let before = n.clone();
    let e = apply(
        &mut n,
        &agent(),
        json!([
            update("a", json!([text("t1")])),
            data("a", "/x", json!(1)),
            update("ghost", json!([text("root")]))
        ]),
    )
    .unwrap_err();
    assert_at(&e, ErrorCode::Integrity, "/2/updateComponents");
    assert_eq!(n, before);
}

#[test]
fn surface_limit_per_note() {
    let mut n = note();
    for i in 0..4 {
        let who = if i % 2 == 0 { agent() } else { other_agent() };
        apply(
            &mut n,
            &who,
            create(&format!("s{i}"), json!([text("root")])),
        )
        .unwrap();
    }
    let e = apply(&mut n, &agent(), create("s4", json!([text("root")]))).unwrap_err();
    assert_has(&e, ErrorCode::LimitExceeded, "at most 4 surfaces");
    assert_has(&e, ErrorCode::LimitExceeded, "Yours: s0, s2");
    apply(&mut n, &agent(), delete("s0")).unwrap();
    apply(&mut n, &agent(), create("s4", json!([text("root")]))).unwrap();
}

#[test]
fn surface_limit_counts_within_one_payload() {
    let mut n = note();
    let msgs: Vec<Value> = (0..5)
        .map(|i| create(&format!("s{i}"), json!([text("root")])))
        .collect();
    let e = apply(&mut n, &agent(), json!(msgs)).unwrap_err();
    assert_at(&e, ErrorCode::LimitExceeded, "/4/createSurface");
    assert!(n.surfaces().is_empty());
}

#[test]
fn component_limit_per_surface() {
    let mut n = note();
    let ids: Vec<String> = (0..199).map(|i| format!("t{i}")).collect();
    let mut comps = vec![json!({"id": "root", "component": "Column", "children": ids})];
    comps.extend(ids.iter().map(|id| text(id)));
    apply(&mut n, &agent(), create("s", json!(comps))).unwrap();
    assert_eq!(n.get("s").unwrap().components.len(), 200);
    // Replacing existing components is fine; adding one more is not.
    apply(&mut n, &agent(), update("s", json!([text("t5")]))).unwrap();
    let e = apply(&mut n, &agent(), update("s", json!([text("extra")]))).unwrap_err();
    assert_has(&e, ErrorCode::LimitExceeded, "at most 200 components");
    assert_eq!(n.get("s").unwrap().components.len(), 200);
}

fn chain(len: usize) -> Value {
    let mut comps = Vec::new();
    for i in 0..len {
        let id = if i == 0 {
            "root".to_string()
        } else {
            format!("c{i}")
        };
        if i + 1 == len {
            comps.push(text(&id));
        } else {
            comps.push(json!({"id": id, "component": "Card", "child": format!("c{}", i + 1)}));
        }
    }
    json!(comps)
}

#[test]
fn depth_limit() {
    let mut n = note();
    apply(&mut n, &agent(), create("ok", chain(12))).unwrap();
    let e = apply(&mut n, &agent(), create("deep", chain(13))).unwrap_err();
    assert_has(
        &e,
        ErrorCode::LimitExceeded,
        "13 levels deep; the limit is 12",
    );
}

#[test]
fn depth_is_checked_across_updates() {
    let mut n = note();
    apply(&mut n, &agent(), create("s", chain(12))).unwrap();
    // Turn the leaf into a card holding one more level.
    let e = apply(
        &mut n,
        &agent(),
        update(
            "s",
            json!([{"id": "c11", "component": "Card", "child": "c12"}, text("c12")]),
        ),
    )
    .unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded));
}

#[test]
fn templates_count_toward_depth() {
    let mut n = note();
    let mut comps = chain(11).as_array().unwrap().clone();
    comps.pop();
    comps.push(json!({"id": "c10", "component": "List", "children": {"componentId": "item", "path": "/items"}}));
    comps.push(json!({"id": "item", "component": "Card", "child": "leaf"}));
    comps.push(text("leaf"));
    let e = apply(&mut n, &agent(), create("s", json!(comps))).unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded), "{e}");
}

#[test]
fn one_parent_per_component() {
    let mut n = note();
    let e = apply(
        &mut n,
        &agent(),
        create(
            "s",
            json!([
                {"id": "root", "component": "Column", "children": ["a", "b"]},
                {"id": "a", "component": "Card", "child": "t"},
                {"id": "b", "component": "Card", "child": "t"},
                text("t")
            ]),
        ),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::ValidationFailed, "child of both");
}

#[test]
fn loops_are_refused() {
    let mut n = note();
    let e = apply(
        &mut n,
        &agent(),
        create(
            "s",
            json!([
                text("root"),
                {"id": "a", "component": "Card", "child": "b"},
                {"id": "b", "component": "Card", "child": "a"}
            ]),
        ),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::ValidationFailed, "in a loop");
    assert_eq!(e.len(), 1, "one loop, one report: {e}");

    let e = apply(
        &mut n,
        &agent(),
        create(
            "s",
            json!([{"id": "root", "component": "Card", "child": "root"}]),
        ),
    )
    .unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed));

    let e = apply(
        &mut n,
        &agent(),
        create("s", json!([{"id": "root", "component": "Column", "children": ["a"]}, {"id": "a", "component": "Card", "child": "root"}])),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::UnallowedParent, "\"root\" is the top");
}

#[test]
fn missing_children_are_allowed_while_streaming() {
    let mut n = note();
    apply(
        &mut n,
        &agent(),
        create(
            "s",
            json!([{"id": "root", "component": "Column", "children": ["later"]}]),
        ),
    )
    .unwrap();
    apply(&mut n, &agent(), update("s", json!([text("later")]))).unwrap();
    // A surface may even start with no root yet.
    apply(&mut n, &agent(), create("t", json!([text("not_root")]))).unwrap();
    assert!(n.get("t").unwrap().root().is_none());
}

#[test]
fn weight_only_under_row_or_column() {
    let mut n = note();
    apply(
        &mut n,
        &agent(),
        create(
            "ok",
            json!([
                {"id": "root", "component": "Row", "children": ["a"]},
                {"id": "a", "component": "Text", "text": "x", "weight": 2}
            ]),
        ),
    )
    .unwrap();
    let e = apply(
        &mut n,
        &agent(),
        create(
            "bad",
            json!([
                {"id": "root", "component": "Card", "child": "a"},
                {"id": "a", "component": "Text", "text": "x", "weight": 2}
            ]),
        ),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::ValidationFailed, "\"weight\" on \"a\"");
    let e = apply(
        &mut n,
        &agent(),
        create(
            "bad2",
            json!([{"id": "root", "component": "Text", "text": "x", "weight": 1}]),
        ),
    )
    .unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed));
}

fn board() -> Value {
    json!({"id": "root", "component": "Board", "columns": [{"key": "todo", "title": "To do", "cards": []}]})
}

#[test]
fn board_needs_the_whole_note_slot_and_the_mindmirror_catalog() {
    let mut n = note();
    let e = apply(&mut n, &agent(), create("b", json!([board()]))).unwrap_err();
    assert_has(&e, ErrorCode::UnallowedParent, "whole-note view");

    apply(
        &mut n,
        &agent(),
        create_in("b", "wholeNote", json!([board()])),
    )
    .unwrap();
    assert_eq!(n.get("b").unwrap().slot, Slot::WholeNote);

    let mut n = note();
    let msg = json!({"version": "1.0", "createSurface": {
        "surfaceId": "b",
        "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
        "components": [board()],
        "metadata": {"extensions": {"mindmirror": {"slot": "wholeNote"}}}
    }});
    let e = apply(&mut n, &agent(), msg).unwrap_err();
    assert_has(&e, ErrorCode::Catalog, "mindmirror's catalog");

    // @catalogId on the component fixes it.
    let mut b = board();
    b["@catalogId"] = json!("mindmirror:catalog/v1");
    let msg = json!({"version": "1.0", "createSurface": {
        "surfaceId": "b",
        "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
        "components": [b],
        "metadata": {"extensions": {"mindmirror": {"slot": "wholeNote"}}}
    }});
    apply(&mut n, &agent(), msg).unwrap();
}

#[test]
fn board_must_be_root() {
    let mut n = note();
    let mut b = board();
    b["id"] = json!("board");
    let e = apply(
        &mut n,
        &agent(),
        create_in(
            "b",
            "wholeNote",
            json!([{"id": "root", "component": "Column", "children": ["board"]}, b]),
        ),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::UnallowedParent, "top component");
}

#[test]
fn one_whole_note_view_at_a_time() {
    let mut n = note();
    apply(
        &mut n,
        &agent(),
        create_in("a", "wholeNote", json!([text("root")])),
    )
    .unwrap();
    let e = apply(
        &mut n,
        &agent(),
        create_in("b", "wholeNote", json!([text("root")])),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::Integrity, "your whole-note view \"a\"");
    let e = apply(
        &mut n,
        &other_agent(),
        create_in("c", "wholeNote", json!([text("root")])),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::Integrity, "another whole-note view");
    apply(
        &mut n,
        &agent(),
        create_in("m", "margin", json!([text("root")])),
    )
    .unwrap();
}

#[test]
fn tool_slot_is_used_when_the_surface_names_none() {
    let mut n = note();
    let p = parse_ui_show(
        &json!({"slot": "margin", "messages": [create("a", json!([text("root")])), create_in("b", "inline", json!([text("root")]))]}),
        &Limits::default(),
    )
    .unwrap();
    n.apply(&agent(), &p).unwrap();
    assert_eq!(n.get("a").unwrap().slot, Slot::Margin);
    assert_eq!(n.get("b").unwrap().slot, Slot::Inline);
}

#[test]
fn data_model_updates() {
    let mut n = note();
    let me = agent();
    apply(&mut n, &me, json!({"version": "1.0", "createSurface": {"surfaceId": "s", "dataModel": {"items": [1, 2, 3], "keep": true}}})).unwrap();
    apply(&mut n, &me, data("s", "/items/1", json!(20))).unwrap();
    apply(&mut n, &me, data("s", "/items/-", json!(4))).unwrap();
    apply(&mut n, &me, data("s", "/items/4", json!(5))).unwrap();
    apply(&mut n, &me, data("s", "/items/0", Value::Null)).unwrap();
    apply(&mut n, &me, data("s", "/a/b/c", json!("deep"))).unwrap();
    apply(&mut n, &me, data("s", "/keep", Value::Null)).unwrap();
    apply(&mut n, &me, data("s", "/missing/x", Value::Null)).unwrap();
    assert_eq!(
        n.get("s").unwrap().data_model,
        json!({"items": [20, 3, 4, 5], "a": {"b": {"c": "deep"}}})
    );

    let e = apply(&mut n, &me, data("s", "/items/9", json!(1))).unwrap_err();
    assert_has(&e, ErrorCode::ValidationFailed, "past the end");
    let e = apply(&mut n, &me, data("s", "/items/x", json!(1))).unwrap_err();
    assert_has(&e, ErrorCode::ValidationFailed, "must be an index");
    let e = apply(&mut n, &me, data("s", "/items/01", json!(1))).unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed));
    let e = apply(&mut n, &me, data("s", "/a/b/c/d", json!(1))).unwrap_err();
    assert_has(&e, ErrorCode::ValidationFailed, "a string");

    apply(
        &mut n,
        &me,
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "value": {"fresh": 1}}}),
    )
    .unwrap();
    assert_eq!(n.get("s").unwrap().data_model, json!({"fresh": 1}));
}

#[test]
fn oversized_payloads_are_refused_before_parsing() {
    let limits = Limits::default();
    let big = "x".repeat(limits.max_payload_bytes);
    let msg = one(json!({"id": "root", "component": "Text", "text": big}));
    let e = parse_ui_show(&msg, &limits).unwrap_err();
    assert_has(&e, ErrorCode::LimitExceeded, "the limit is 256 KB");
    let e = parse_text(&msg.to_string(), &limits).unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded));

    // Just under the limit is fine.
    let fits = "x".repeat(limits.max_payload_bytes - 200);
    let msg = one(json!({"id": "root", "component": "Text", "text": fits}));
    parse_ui_show(&msg, &limits).unwrap();

    // Garbage over the limit is reported as size, not as bad JSON.
    let e = parse_text(&"{".repeat(limits.max_payload_bytes + 1), &limits).unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded));
}

#[test]
fn deeply_nested_json_does_not_crash() {
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let e = parse_text(&deep, &Limits::default()).unwrap_err();
    assert!(e.has(ErrorCode::Parse) || e.has(ErrorCode::LimitExceeded));
}

#[test]
fn custom_limits() {
    let limits = Limits {
        max_components_per_surface: 3,
        max_depth: 2,
        max_payload_bytes: 2048,
        max_surfaces_per_note: 1,
        max_data_model_bytes: 1024,
    };
    let mut n = NoteSurfaces::new(limits);
    let p = parse_ui_show(&create("s", chain(3)), &limits).unwrap();
    let e = n.apply(&agent(), &p).unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded));
    let p = parse_ui_show(&create("s", chain(2)), &limits).unwrap();
    n.apply(&agent(), &p).unwrap();
    let p = parse_ui_show(&create("t", chain(1)), &limits).unwrap();
    assert!(
        n.apply(&agent(), &p)
            .unwrap_err()
            .has(ErrorCode::LimitExceeded)
    );
}

#[test]
fn errors_convert_to_a2ui_error_messages() {
    let mut n = note();
    apply(&mut n, &agent(), create("s", json!([text("root")]))).unwrap();
    let e = apply(&mut n, &other_agent(), delete("s")).unwrap_err();
    let msgs = e.to_a2ui();
    assert_eq!(msgs[0]["version"], "1.0");
    assert_eq!(msgs[0]["error"]["code"], "PERMISSION_DENIED");
    assert_eq!(msgs[0]["error"]["surfaceId"], "s");
    assert!(msgs[0]["error"].get("path").is_none());
}

#[test]
fn a_snapshot_reads_back_as_the_same_surface_with_the_users_data() {
    let mut n = note();
    let me = agent();
    apply(
        &mut n,
        &me,
        json!({"version": "1.0", "createSurface": {
            "surfaceId": "packing",
            "sendDataModel": true,
            "metadata": {"extensions": {"mindmirror": {"slot": "margin"}}},
            "components": [
                {"id": "root", "component": "Column", "children": ["t", "socks"]},
                {"id": "t", "component": "Text", "text": {"@path": "/title"}},
                {"id": "socks", "component": "CheckBox", "label": "Socks", "value": {"@path": "/socks"}},
                {"id": "spare", "component": "Text", "text": "not drawn yet"}
            ],
            "dataModel": {"title": "Packing", "socks": false}}}),
    )
    .unwrap();
    // The user ticks the box.
    n.set_value("packing", &["socks".to_string()], json!(true))
        .unwrap();
    let before = n.get("packing").unwrap().clone();

    let snap = before.snapshot();
    let payload = parse_text(&snap.to_string(), &Limits::default()).expect("the snapshot parses");
    let mut other = note();
    let kept = mm_ui::AgentId::new("kept");
    other
        .apply(&kept, &payload)
        .expect("and applies to an empty note");
    let after = other.get("packing").unwrap();
    assert_eq!(after.components, before.components);
    assert_eq!(after.data_model, json!({"title": "Packing", "socks": true}));
    assert_eq!(after.slot, Slot::Margin);
    assert_eq!(after.catalog, before.catalog);
    assert!(after.send_data_model);
}

/// A note whose surfaces can hold at most `max` bytes of data each.
fn note_with_data_cap(max: usize) -> NoteSurfaces {
    NoteSurfaces::new(Limits {
        max_data_model_bytes: max,
        ..Limits::V1
    })
}

fn create_with_data(surface: &str, data: Value) -> Value {
    json!({"version": "1.0", "createSurface": {
        "surfaceId": surface,
        "components": [text("root")],
        "dataModel": data
    }})
}

#[test]
fn v1_data_cap_leaves_room_for_a_kept_card_to_load() {
    let v1 = Limits::V1;
    assert_eq!(v1.max_data_model_bytes, 128 * 1024);
    assert!(v1.max_data_model_bytes < v1.max_payload_bytes);
}

#[test]
fn create_surface_with_too_much_data_is_refused() {
    let mut n = note_with_data_cap(100);
    let e = apply(
        &mut n,
        &agent(),
        create_with_data("s", json!({"notes": "x".repeat(200)})),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::LimitExceeded, "at most 100 bytes");
    assert_at(&e, ErrorCode::LimitExceeded, "/createSurface/dataModel");
    assert!(n.surfaces().is_empty());

    // Exactly at the cap is fine: {"a":"…"} is 8 bytes plus the string.
    apply(
        &mut n,
        &agent(),
        create_with_data("s", json!({"a": "x".repeat(92)})),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&n.get("s").unwrap().data_model)
            .unwrap()
            .len(),
        100
    );
}

#[test]
fn data_growing_across_many_updates_stops_at_the_cap() {
    let mut n = note_with_data_cap(1000);
    let me = agent();
    apply(&mut n, &me, create_with_data("s", json!({"items": []}))).unwrap();

    let mut accepted = 0;
    let refused = loop {
        let path = format!("/items/{accepted}");
        match apply(&mut n, &me, data("s", &path, json!("x".repeat(40)))) {
            Ok(_) => accepted += 1,
            Err(e) => break e,
        }
        assert!(accepted < 100, "the cap never kicked in");
    };
    // {"items":[]} is 12 bytes; the first item adds 42 ("x…x" quoted), each later one 43
    // with its comma: 11 + 43 × 23 = 1000.
    assert_eq!(accepted, 23);
    assert_has(&refused, ErrorCode::LimitExceeded, "at most 1000 bytes");
    assert_has(&refused, ErrorCode::LimitExceeded, "\"value\": null");
    assert_at(&refused, ErrorCode::LimitExceeded, "/updateDataModel/value");
    assert_eq!(refused.errors()[0].surface_id.as_deref(), Some("s"));

    // The refused update left the data as it was.
    let model = &n.get("s").unwrap().data_model;
    assert_eq!(model["items"].as_array().unwrap().len(), accepted);
    assert!(serde_json::to_string(model).unwrap().len() <= 1000);

    // The tool error tells the agent what went wrong and how to fix it.
    let tool = refused.to_tool_error();
    assert!(
        tool.contains("LIMIT_EXCEEDED") || tool.contains("at most 1000 bytes"),
        "{tool}"
    );
    assert!(
        tool.contains("Surface \"s\"'s data model would be"),
        "{tool}"
    );

    // Clearing room lets the agent write again.
    apply(&mut n, &me, data("s", "/items", json!([]))).unwrap();
    apply(&mut n, &me, data("s", "/items/0", json!("x".repeat(40)))).unwrap();
}

#[test]
fn replacing_the_whole_data_model_is_capped_too() {
    let mut n = note_with_data_cap(100);
    let me = agent();
    apply(&mut n, &me, create_with_data("s", json!({"a": 1}))).unwrap();
    let e = apply(
        &mut n,
        &me,
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "s",
            "value": {"big": "x".repeat(200)}}}),
    )
    .unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded), "{e}");
    assert_eq!(n.get("s").unwrap().data_model, json!({"a": 1}));
}

#[test]
fn a_payload_that_ends_over_the_cap_applies_nothing() {
    let mut n = note_with_data_cap(100);
    let me = agent();
    let p = parse(json!([
        create_with_data("s", json!({"a": 1})),
        data("s", "/b", json!("x".repeat(200)))
    ]));
    let e = n.apply(&me, &p).unwrap_err();
    assert_at(&e, ErrorCode::LimitExceeded, "/1/updateDataModel/value");
    assert!(
        n.surfaces().is_empty(),
        "the create in the same payload was rolled back"
    );
}

#[test]
fn a_surface_over_the_cap_can_still_shrink() {
    let mut n = note_with_data_cap(100);
    let me = agent();
    apply(
        &mut n,
        &me,
        create_with_data("s", json!({"note": "", "a": 1, "b": 2})),
    )
    .unwrap();
    // The user types a lot into a bound field, which takes the surface over the cap.
    n.set_value("s", &["note".to_string()], json!("y".repeat(300)))
        .unwrap();

    // The agent can't add more…
    let e = apply(&mut n, &me, data("s", "/c", json!(3))).unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded), "{e}");
    // …but it can remove data, even while the surface stays over the cap.
    apply(&mut n, &me, data("s", "/a", Value::Null)).unwrap();
    assert!(n.get("s").unwrap().data_model.get("a").is_none());
    // A same-size change that stays over is refused, so data can't creep up by swapping.
    let e = apply(&mut n, &me, data("s", "/b", json!(9))).unwrap_err();
    assert!(e.has(ErrorCode::LimitExceeded), "{e}");
}

#[test]
fn large_data_caps_are_reported_in_kb() {
    // Built in two halves, since each payload is capped too.
    let mut n = note();
    let me = agent();
    apply(
        &mut n,
        &me,
        create_with_data("s", json!({"a": "x".repeat(100 * 1024)})),
    )
    .unwrap();
    let e = apply(&mut n, &me, data("s", "/b", json!("x".repeat(100 * 1024)))).unwrap_err();
    assert_has(&e, ErrorCode::LimitExceeded, "would be 201 KB");
    assert_has(&e, ErrorCode::LimitExceeded, "at most 128 KB");
}
