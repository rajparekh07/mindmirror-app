//! A kept card as readable Markdown ([`mm_ui::card_markdown`]), for sharing a note.

use serde_json::{Value, json};

use crate::common::gallery;

fn card(components: Value, data: Value) -> String {
    let body = json!({"version": "1.0", "createSurface": {
        "surfaceId": "s",
        "components": components,
        "dataModel": data
    }});
    let text = body.to_string();
    mm_ui::card_markdown(&text).unwrap_or_else(|| {
        let why = mm_ui::parse_text(&text, &mm_ui::Limits::V1).and_then(|p| {
            mm_ui::NoteSurfaces::new(mm_ui::Limits::V1).apply(&crate::common::agent(), &p)
        });
        panic!("the card doesn't read: {why:?}")
    })
}

#[test]
fn text_checkboxes_and_list_templates_read_as_lines_and_tasks() {
    let md = card(
        json!([
            {"id": "root", "component": "Column", "children": ["title", "items"]},
            {"id": "title", "component": "Text", "text": {"@path": "/title"}},
            {"id": "items", "component": "List", "children": {"componentId": "item", "path": "/items"}},
            {"id": "item", "component": "CheckBox", "label": {"@path": "name"}, "value": {"@path": "done"}}
        ]),
        json!({"title": "Packing", "items": [{"name": "Socks", "done": false}, {"name": "Charger", "done": true}]}),
    );
    assert_eq!(md, "Packing\n- [ ] Socks\n- [x] Charger");
}

#[test]
fn a_table_is_a_markdown_table_with_its_pipes_escaped() {
    let md = card(
        json!([
            {"id": "root", "component": "Table",
             "columns": [{"key": "d", "title": "Date"}, {"key": "w", "title": "What"}, {"key": "a", "title": "Amount"}],
             "rows": [{"d": "Dec 23", "w": "Tram | metro", "a": 3.5}],
             "caption": "Spent so far"}
        ]),
        json!({}),
    );
    assert_eq!(
        md,
        "| Date | What | Amount |\n| --- | --- | --- |\n| Dec 23 | Tram \\| metro | 3.5 |\n\nSpent so far"
    );
}

#[test]
fn inputs_export_what_was_typed_and_picked() {
    let md = card(
        json!([
            {"id": "root", "component": "Column", "children": ["name", "pace", "drawing", "go"]},
            {"id": "name", "component": "TextField", "label": "Name", "value": {"@path": "/name"}},
            {"id": "pace", "component": "ChoicePicker", "label": "Pace",
             "options": [{"label": "Slow", "value": "slow"}, {"label": "Fast", "value": "fast"}],
             "value": {"@path": "/pace"}},
            {"id": "drawing", "component": "Canvas", "height": 120, "label": "Steps this week",
             "svg": "<svg xmlns='http://www.w3.org/2000/svg'/>"},
            {"id": "go", "component": "Button", "child": "go_label", "action": {"event": {"name": "go"}}},
            {"id": "go_label", "component": "Text", "text": "Book it"}
        ]),
        json!({"name": "Sam", "pace": ["slow"]}),
    );
    assert_eq!(
        md,
        "Name: Sam\nPace\n- [x] Slow\n- [ ] Fast\n\\[Drawing: Steps this week\\]"
    );
    // Buttons do nothing outside the app, so they're left out.
    assert!(!md.contains("Book it"));
}

#[test]
fn a_row_of_short_things_shares_one_line() {
    let md = card(
        json!([
            {"id": "root", "component": "Row", "children": ["a", "b"]},
            {"id": "a", "component": "Text", "text": "Lisbon"},
            {"id": "b", "component": "Text", "text": "3 days"}
        ]),
        json!({}),
    );
    assert_eq!(md, "Lisbon · 3 days");
}

#[test]
fn card_text_never_turns_into_markdown() {
    let md = card(
        json!([
            {"id": "root", "component": "Column", "children": ["a", "b", "c"]},
            {"id": "a", "component": "Text", "text": "# not a heading"},
            {"id": "b", "component": "Text", "text": "**not bold** and [not](a-link.md)"},
            {"id": "c", "component": "Text", "text": "1. not a list"}
        ]),
        json!({}),
    );
    assert_eq!(
        md,
        "\\# not a heading\n\\*\\*not bold\\*\\* and \\[not\\](a-link.md)\n\\1. not a list"
    );
}

#[test]
fn kit_components_export_their_text() {
    let md = card(
        json!([
            {"id": "root", "component": "Alert", "tone": "warning", "title": "Strike on Thursday",
             "text": "Lisbon metro runs a reduced service until 11:00."}
        ]),
        json!({}),
    );
    assert_eq!(
        md,
        "Strike on Thursday\nLisbon metro runs a reduced service until 11:00."
    );
}

#[test]
fn hidden_components_are_left_out() {
    let md = card(
        json!([
            {"id": "root", "component": "Column", "children": ["a", "b"]},
            {"id": "a", "component": "Text", "text": "shown"},
            {"id": "b", "component": "Text", "text": "hidden", "@accessibility": {"hidden": true}}
        ]),
        json!({}),
    );
    assert_eq!(md, "shown");
}

#[test]
fn a_block_that_isnt_a_card_reads_as_none() {
    assert_eq!(mm_ui::card_markdown(""), None);
    assert_eq!(mm_ui::card_markdown("{\"nope\": 1}"), None);
    assert_eq!(mm_ui::card_markdown("not json"), None);
}

#[test]
fn every_gallery_card_exports_without_its_json() {
    for (name, msg) in gallery::fixtures() {
        let md = mm_ui::card_markdown(&msg.to_string())
            .unwrap_or_else(|| panic!("{name}: the card didn't read"));
        assert!(
            !md.contains("\"component\"") && !md.contains("createSurface"),
            "{name}: {md}"
        );
    }
}

#[test]
fn an_image_path_is_written_as_mindmirror_writes_its_links() {
    let md = card(
        json!([
            {"id": "root", "component": "Image", "url": "assets/my map (1).png",
             "@accessibility": {"label": "Map"}}
        ]),
        json!({}),
    );
    assert_eq!(md, "![Map](assets/my%20map%20%281%29.png)");
}
