//! Parsing the A2UI message envelope.

use crate::common::*;
use mm_ui::{ErrorCode, Limits, Message, Slot, parse_text, parse_ui_remove, parse_ui_show};
use serde_json::json;

#[test]
fn create_surface_with_components_and_data() {
    let p = parse(json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "packing",
            "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
            "sendDataModel": true,
            "components": [
                {"id": "root", "component": "Column", "children": ["title", "items"]},
                {"id": "title", "component": "Text", "text": {"@path": "/title"}},
                {"id": "items", "component": "List", "children": {"componentId": "item", "path": "/items"}},
                {"id": "item", "component": "CheckBox", "label": {"@path": "name"}, "value": {"@path": "done"}}
            ],
            "dataModel": {"title": "Packing", "items": [{"name": "Socks", "done": false}]}
        }
    }));
    assert_eq!(p.messages.len(), 1);
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!("not createSurface");
    };
    assert_eq!(m.surface_id, "packing");
    assert!(m.send_data_model);
    assert_eq!(m.components.len(), 4);
    assert_eq!(m.data_model.as_ref().unwrap()["title"], "Packing");
    assert_eq!(m.slot, None);
}

#[test]
fn all_four_message_kinds_in_one_array() {
    let p = parse(json!([
        create("s", json!([text("root")])),
        update("s", json!([text("root")])),
        {"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/a/b", "value": 1}},
        {"version": "1.0", "deleteSurface": {"surfaceId": "s"}}
    ]));
    let keys: Vec<&str> = p.messages.iter().map(Message::key).collect();
    assert_eq!(
        keys,
        [
            "createSurface",
            "updateComponents",
            "updateDataModel",
            "deleteSurface"
        ]
    );
    assert_eq!(p.pointer(2), "/2");
    let Message::UpdateDataModel(m) = &p.messages[2] else {
        panic!()
    };
    assert_eq!(m.tokens, ["a", "b"]);
}

#[test]
fn ui_show_messages_wrapper_with_slot() {
    let p = parse(json!({"slot": "margin", "messages": [create("s", json!([text("root")]))]}));
    assert_eq!(p.slot, Some(Slot::Margin));
    assert_eq!(p.pointer(0), "/messages/0");
}

#[test]
fn ui_show_rejects_unknown_slot_and_extra_keys() {
    let e = parse_err(
        json!({"slot": "sidebar", "messages": [create("s", json!([text("root")]))], "x": 1}),
    );
    assert_has(&e, ErrorCode::PermissionDenied, "\"sidebar\"");
    assert_at(&e, ErrorCode::ValidationFailed, "/x");
}

#[test]
fn ui_show_messages_must_be_array() {
    let e = parse_err(json!({"messages": {"version": "1.0"}}));
    assert_at(&e, ErrorCode::Parse, "/messages");
}

#[test]
fn slot_from_metadata() {
    let p = parse(create_in("s", "wholeNote", json!([text("root")])));
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!()
    };
    assert_eq!(m.slot, Some(Slot::WholeNote));
}

#[test]
fn slot_outside_the_three_is_refused() {
    for bad in ["sidebar", "menu", "settings", "Inline"] {
        let e = parse_err(create_in("s", bad, json!([text("root")])));
        assert_has(&e, ErrorCode::PermissionDenied, "inline");
    }
}

#[test]
fn missing_or_wrong_version() {
    let e = parse_err(json!({"createSurface": {"surfaceId": "s"}}));
    assert_has(&e, ErrorCode::ValidationFailed, "\"version\": \"1.0\"");
    let e = parse_err(json!({"version": "0.9", "createSurface": {"surfaceId": "s"}}));
    assert_at(&e, ErrorCode::ValidationFailed, "/version");
    let e = parse_err(json!({"version": 1.0, "createSurface": {"surfaceId": "s"}}));
    assert_at(&e, ErrorCode::ValidationFailed, "/version");
}

#[test]
fn errors_name_the_surface() {
    let e = parse_err(json!({"version": "2", "createSurface": {"surfaceId": "todo"}}));
    assert_eq!(e.first().unwrap().surface_id.as_deref(), Some("todo"));
    let a2ui = e.to_a2ui();
    assert_eq!(a2ui[0]["error"]["code"], "VALIDATION_FAILED");
    assert_eq!(a2ui[0]["error"]["surfaceId"], "todo");
    assert_eq!(a2ui[0]["error"]["path"], "/version");
}

#[test]
fn no_message_key_or_two_keys() {
    let e = parse_err(json!({"version": "1.0"}));
    assert_has(&e, ErrorCode::Parse, "exactly one of");
    let e = parse_err(
        json!({"version": "1.0", "createSurface": {"surfaceId": "a"}, "deleteSurface": {"surfaceId": "a"}}),
    );
    assert_has(&e, ErrorCode::Parse, "separate messages");
}

#[test]
fn unknown_top_level_key() {
    let e =
        parse_err(json!({"version": "1.0", "deleteSurface": {"surfaceId": "a"}, "extra": true}));
    assert_at(&e, ErrorCode::ValidationFailed, "/extra");
}

#[test]
fn renderer_functions_are_unsupported() {
    let e = parse_err(
        json!({"version": "1.0", "callRendererFunction": {"functionCallId": "1", "callFunction": {"@call": "openUrl"}}}),
    );
    assert_has(&e, ErrorCode::Unsupported, "callRendererFunction");
    let e = parse_err(
        json!({"version": "1.0", "agentFunctionResponse": {"functionCallId": "1", "value": 1}}),
    );
    assert!(e.has(ErrorCode::Unsupported));
}

#[test]
fn message_must_be_object() {
    let e = parse_err(json!([1, "two"]));
    assert_eq!(e.len(), 2);
    assert_at(&e, ErrorCode::Parse, "/0");
    assert_at(&e, ErrorCode::Parse, "/1");
}

#[test]
fn empty_array_is_an_error() {
    let e = parse_err(json!([]));
    assert_has(&e, ErrorCode::Parse, "empty");
}

#[test]
fn surface_id_rules() {
    let e = parse_err(json!({"version": "1.0", "deleteSurface": {}}));
    assert_has(&e, ErrorCode::ValidationFailed, "\"surfaceId\"");
    let e = parse_err(json!({"version": "1.0", "deleteSurface": {"surfaceId": 7}}));
    assert_at(&e, ErrorCode::ValidationFailed, "/deleteSurface/surfaceId");
    let e = parse_err(json!({"version": "1.0", "deleteSurface": {"surfaceId": "  "}}));
    assert!(e.has(ErrorCode::ValidationFailed));
    let long = "x".repeat(129);
    let e = parse_err(json!({"version": "1.0", "deleteSurface": {"surfaceId": long}}));
    assert_has(&e, ErrorCode::ValidationFailed, "1 to 128");
    let e = parse_err(json!({"version": "1.0", "deleteSurface": {"surfaceId": "a\nb"}}));
    assert!(e.has(ErrorCode::ValidationFailed));
}

#[test]
fn create_surface_field_checks() {
    let e = parse_err(json!({"version": "1.0", "createSurface": {
        "surfaceId": "s", "catalogId": "https://example.com/other", "sendDataModel": "yes",
        "dataModel": [1], "components": [], "colour": "red"
    }}));
    assert_at(&e, ErrorCode::Catalog, "/createSurface/catalogId");
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        "/createSurface/sendDataModel",
    );
    assert_at(&e, ErrorCode::ValidationFailed, "/createSurface/dataModel");
    assert_at(&e, ErrorCode::ValidationFailed, "/createSurface/components");
    assert_at(&e, ErrorCode::ValidationFailed, "/createSurface/colour");
}

#[test]
fn create_surface_without_components_is_fine() {
    let p = parse(json!({"version": "1.0", "createSurface": {"surfaceId": "s"}}));
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!()
    };
    assert!(m.components.is_empty());
    assert_eq!(m.catalog(), mm_ui::Catalog::Mindmirror);
}

#[test]
fn metadata_extension_keys_must_be_identifiers() {
    let e = parse_err(json!({"version": "1.0", "createSurface": {"surfaceId": "s",
        "metadata": {"extensions": {"bad-key": 1}}}}));
    assert_has(&e, ErrorCode::ValidationFailed, "bad-key");
    let e = parse_err(json!({"version": "1.0", "createSurface": {"surfaceId": "s",
        "metadata": {"extensions": {"mindmirror": {"slot": "margin", "width": 3}}}}}));
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        "/createSurface/metadata/extensions/mindmirror/width",
    );
}

#[test]
fn update_components_needs_components() {
    let e = parse_err(json!({"version": "1.0", "updateComponents": {"surfaceId": "s"}}));
    assert_has(&e, ErrorCode::ValidationFailed, "\"components\"");
    let e = parse_err(
        json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": "root"}}),
    );
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        "/updateComponents/components",
    );
}

#[test]
fn duplicate_ids_in_one_list() {
    let e = parse_err(update("s", json!([text("a"), text("a")])));
    assert_has(&e, ErrorCode::ValidationFailed, "used twice");
}

#[test]
fn update_data_model_paths() {
    let p =
        parse(json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "value": {"a": 1}}}));
    let Message::UpdateDataModel(m) = &p.messages[0] else {
        panic!()
    };
    assert_eq!(m.path, "/");
    assert!(m.tokens.is_empty());

    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/a~1b/c~0d", "value": null}}),
    );
    let Message::UpdateDataModel(m) = &p.messages[0] else {
        panic!()
    };
    assert_eq!(m.tokens, ["a/b", "c~d"]);
    assert!(m.value.is_null());

    let e = parse_err(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "user/name", "value": 1}}),
    );
    assert_has(&e, ErrorCode::ValidationFailed, "absolute");
    let e = parse_err(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/a~2", "value": 1}}),
    );
    assert_has(&e, ErrorCode::ValidationFailed, "~");
    let e =
        parse_err(json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/a"}}));
    assert_has(&e, ErrorCode::ValidationFailed, "\"value\"");
    let e = parse_err(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "value": [1, 2]}}),
    );
    assert_has(&e, ErrorCode::ValidationFailed, "needs an object");
}

#[test]
fn ui_remove() {
    let p = parse_ui_remove(&json!({"surfaceId": "s"})).unwrap();
    assert!(matches!(&p.messages[0], Message::DeleteSurface(d) if d.surface_id == "s"));
    let e = parse_ui_remove(&json!({})).unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed));
    let e = parse_ui_remove(&json!({"surfaceId": ""})).unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed));
    let e = parse_ui_remove(&json!("s")).unwrap_err();
    assert!(e.has(ErrorCode::ValidationFailed));
}

#[test]
fn text_forms() {
    let limits = Limits::default();
    let one = create("s", json!([text("root")])).to_string();
    assert_eq!(parse_text(&one, &limits).unwrap().messages.len(), 1);

    let arr = json!([
        create("s", json!([text("root")])),
        update("s", json!([text("root")]))
    ])
    .to_string();
    assert_eq!(parse_text(&arr, &limits).unwrap().messages.len(), 2);

    let jsonl = format!(
        "{}\n\n{}\n",
        create("s", json!([text("root")])),
        update("s", json!([text("root")]))
    );
    assert_eq!(parse_text(&jsonl, &limits).unwrap().messages.len(), 2);
}

#[test]
fn bad_json_reports_line_and_column() {
    let e = parse_text(
        "{\"version\": \"1.0\",\n  \"createSurface\": {,}}",
        &Limits::default(),
    )
    .unwrap_err();
    assert_has(&e, ErrorCode::Parse, "line 2");
    let e = parse_text("   ", &Limits::default()).unwrap_err();
    assert_has(&e, ErrorCode::Parse, "empty");
    let e = parse_text("{\"a\": 1}\n{oops}", &Limits::default()).unwrap_err();
    assert_has(&e, ErrorCode::Parse, "JSON Lines");
}

#[test]
fn many_problems_are_all_reported_and_capped_in_text() {
    let comps: Vec<_> = (0..30)
        .map(|i| json!({"id": format!("t{i}"), "component": "Text"}))
        .collect();
    let e = parse_err(create("s", json!(comps)));
    assert_eq!(e.len(), 30);
    let text = e.to_tool_error();
    assert!(text.contains("30 problems"));
    assert!(text.contains("...and 10 more."));
    assert!(text.contains("Nothing in it was applied"));
}

#[test]
fn tool_error_text_is_readable() {
    let e = parse_err(one(json!({"id": "root", "component": "Text"})));
    let text = e.to_tool_error();
    assert!(
        text.contains("VALIDATION_FAILED at /createSurface/components/0 (surface \"s\"): Text \"root\" needs a \"text\" property."),
        "{text}"
    );
}

#[test]
fn parse_ui_show_accepts_single_message() {
    let p = parse_ui_show(&create("s", json!([text("root")])), &Limits::default()).unwrap();
    assert_eq!(p.pointer(0), "");
}
