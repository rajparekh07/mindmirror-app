//! Components, values and functions against the v1 catalog.

use crate::common::*;
use mm_ui::{
    Action, ChildList, DynBool, DynString, ErrorCode, FnArg, IconName, ImageSource, Kind, Message,
    check_local_image_path, is_component_id, is_web_url,
};
use serde_json::{Value, json};

fn kind(component: Value) -> Kind {
    let p = parse(one(component));
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!()
    };
    m.components[0].kind.clone()
}

fn comp_err(component: Value) -> mm_ui::UiErrors {
    parse_err(one(component))
}

const AT: &str = "/createSurface/components/0";

fn at(key: &str) -> String {
    format!("{AT}/{key}")
}

#[test]
fn every_v1_component_parses() {
    let samples = [
        json!({"id": "a", "component": "Text", "text": "Hi", "variant": "caption"}),
        json!({"id": "a", "component": "Row", "children": ["b"], "justify": "spaceBetween", "align": "center"}),
        json!({"id": "a", "component": "Column", "children": [], "justify": "end"}),
        json!({"id": "a", "component": "Card", "child": "b"}),
        json!({"id": "a", "component": "Divider", "axis": "vertical"}),
        json!({"id": "a", "component": "Icon", "name": "check"}),
        json!({"id": "a", "component": "Button", "child": "b", "variant": "primary", "action": {"event": {"name": "go"}}}),
        json!({"id": "a", "component": "CheckBox", "label": "Done", "value": false}),
        json!({"id": "a", "component": "ChoicePicker", "options": [{"label": "A", "value": "a"}], "value": ["a"], "displayStyle": "chips", "filterable": true}),
        json!({"id": "a", "component": "TextField", "label": "Name", "value": {"@path": "/name"}, "placeholder": "you", "variant": "longText"}),
        json!({"id": "a", "component": "Slider", "label": "Size", "min": 1, "max": 10, "value": 3, "steps": 9}),
        json!({"id": "a", "component": "DateTimeInput", "value": {"@path": "/when"}, "enableDate": true, "min": "2026-01-01", "max": "2026-12-31T23:59:00Z"}),
        json!({"id": "a", "component": "List", "children": {"componentId": "row", "path": "/items"}, "direction": "horizontal"}),
        json!({"id": "a", "component": "Image", "url": "assets/chart.png", "fit": "cover", "variant": "header"}),
        json!({"id": "root", "component": "Board", "columns": [{"key": "todo", "title": "To do", "cards": [{"key": "c1", "text": "Milk"}]}]}),
        json!({"id": "a", "component": "Table", "columns": [{"key": "d", "title": "Date"}], "rows": [{"d": "Dec 23"}]}),
    ];
    let names: Vec<&str> = samples
        .iter()
        .map(|s| kind(s.clone()).type_name())
        .collect();
    assert_eq!(
        names,
        [
            "Text",
            "Row",
            "Column",
            "Card",
            "Divider",
            "Icon",
            "Button",
            "CheckBox",
            "ChoicePicker",
            "TextField",
            "Slider",
            "DateTimeInput",
            "List",
            "Image",
            "Board",
            "Table"
        ]
    );
}

#[test]
fn defaults_are_filled_in() {
    let Kind::Text(t) = kind(json!({"id": "a", "component": "Text", "text": "x"})) else {
        panic!()
    };
    assert_eq!(t.variant, mm_ui::TextVariant::Body);
    let Kind::Slider(s) = kind(json!({"id": "a", "component": "Slider", "max": 5, "value": 1}))
    else {
        panic!()
    };
    assert_eq!(s.min, 0.0);
    let Kind::Column(c) = kind(json!({"id": "a", "component": "Column", "children": ["x", "y"]}))
    else {
        panic!()
    };
    assert_eq!(c.align, mm_ui::Align::Stretch);
    assert_eq!(c.children, ChildList::Static(vec!["x".into(), "y".into()]));
}

#[test]
fn unknown_and_later_components() {
    let e = comp_err(json!({"id": "a", "component": "Video", "url": "x"}));
    assert_has(&e, ErrorCode::Catalog, "isn't available in mindmirror yet");
    for later in ["AudioPlayer", "Modal"] {
        let e = comp_err(json!({"id": "a", "component": later}));
        assert!(e.has(ErrorCode::Catalog), "{later}");
    }
    let e = comp_err(json!({"id": "a", "component": "Speedometer"}));
    assert_has(&e, ErrorCode::Catalog, "Unknown component \"Speedometer\"");
    let e = comp_err(json!({"id": "a", "component": "Surface", "child": "root"}));
    assert_has(&e, ErrorCode::ValidationFailed, "made for you");
    let e = comp_err(json!({"id": "a", "component": 3}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("component"));
    let e = comp_err(json!({"id": "a"}));
    assert_has(&e, ErrorCode::ValidationFailed, "needs \"component\"");
}

#[test]
fn ids_follow_uax31() {
    assert!(is_component_id("root"));
    assert!(is_component_id("user_card"));
    assert!(is_component_id("_x1"));
    assert!(is_component_id("café"));
    assert!(!is_component_id("user-card"));
    assert!(!is_component_id("1st"));
    assert!(!is_component_id(""));
    assert!(!is_component_id("a b"));

    let e = comp_err(json!({"id": "my-text", "component": "Text", "text": "x"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("id"));
    let e = comp_err(json!({"component": "Text", "text": "x"}));
    assert_has(&e, ErrorCode::ValidationFailed, "needs an \"id\"");
    let e = comp_err(json!({"id": "a", "component": "Row", "children": ["ok", "not-ok"]}));
    assert_at(&e, ErrorCode::ValidationFailed, &format!("{AT}/children/1"));
}

#[test]
fn unknown_properties_list_the_allowed_ones() {
    let e = comp_err(json!({"id": "a", "component": "Text", "txt": "x", "text": "y"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("txt"));
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "Allowed: @accessibility, @catalogId, @metadata, component, id, text, variant, weight",
    );
}

#[test]
fn required_properties() {
    let cases = [
        (json!({"id": "a", "component": "Text"}), "\"text\""),
        (json!({"id": "a", "component": "Row"}), "\"children\""),
        (json!({"id": "a", "component": "Card"}), "\"child\""),
        (json!({"id": "a", "component": "Icon"}), "\"name\""),
        (
            json!({"id": "a", "component": "Button", "child": "b"}),
            "\"action\"",
        ),
        (
            json!({"id": "a", "component": "CheckBox", "label": "x"}),
            "\"value\"",
        ),
        (
            json!({"id": "a", "component": "ChoicePicker", "value": []}),
            "\"options\"",
        ),
        (
            json!({"id": "a", "component": "TextField", "value": ""}),
            "\"label\"",
        ),
        (
            json!({"id": "a", "component": "Slider", "value": 1}),
            "\"max\"",
        ),
        (
            json!({"id": "a", "component": "DateTimeInput"}),
            "\"value\"",
        ),
        (json!({"id": "a", "component": "List"}), "\"children\""),
        (json!({"id": "a", "component": "Image"}), "\"url\""),
    ];
    for (c, needle) in cases {
        let e = comp_err(c.clone());
        assert_has(&e, ErrorCode::ValidationFailed, needle);
    }
}

#[test]
fn enum_values_are_checked() {
    let e = comp_err(json!({"id": "a", "component": "Text", "text": "x", "variant": "h1"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("variant"));
    assert_has(&e, ErrorCode::ValidationFailed, "\"caption\" or \"body\"");
    let e = comp_err(json!({"id": "a", "component": "Divider", "axis": "diagonal"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("axis"));
    let e = comp_err(json!({"id": "a", "component": "Row", "children": [], "justify": "around"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("justify"));
}

#[test]
fn wrong_types() {
    let e = comp_err(json!({"id": "a", "component": "Text", "text": 5}));
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "must be a string, a binding",
    );
    let e = comp_err(json!({"id": "a", "component": "CheckBox", "label": "x", "value": "yes"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("value"));
    let e = comp_err(json!({"id": "a", "component": "Slider", "max": "10", "value": 1}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("max"));
    let e = comp_err(json!({"id": "a", "component": "Slider", "max": 10, "value": [1]}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("value"));
    let e = comp_err(json!({"id": "a", "component": "ChoicePicker", "options": [], "value": [1]}));
    assert_at(&e, ErrorCode::ValidationFailed, &format!("{AT}/value/0"));
    let e = comp_err(json!({"id": "a", "component": "Text", "text": "x", "weight": "2"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("weight"));
    let e = comp_err(json!({"id": "a", "component": "Text", "text": "x", "weight": -1}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("weight"));
    let e = parse_err(create("s", json!(["root"])));
    assert_has(&e, ErrorCode::ValidationFailed, "must be a JSON object");
}

#[test]
fn slider_and_choice_rules() {
    let e = comp_err(json!({"id": "a", "component": "Slider", "min": 5, "max": 5, "value": 5}));
    assert_has(&e, ErrorCode::ValidationFailed, "greater than");
    let e = comp_err(json!({"id": "a", "component": "Slider", "max": 5, "value": 1, "steps": 0}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("steps"));
    let e = comp_err(json!({"id": "a", "component": "ChoicePicker", "value": [],
        "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "a"}]}));
    assert_has(&e, ErrorCode::ValidationFailed, "Two options");
    let e = comp_err(json!({"id": "a", "component": "ChoicePicker", "value": [],
        "options": [{"label": "A", "value": 1, "icon": "x"}]}));
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/options/0/value"),
    );
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/options/0/icon"),
    );
}

#[test]
fn date_bounds() {
    for good in [
        "2026-12-22",
        "14:30",
        "14:30:05",
        "14:30:05.123+05:30",
        "2026-12-22T14:30:00Z",
        "2026-12-22T14:30",
    ] {
        kind(json!({"id": "a", "component": "DateTimeInput", "value": "", "min": good}));
    }
    for bad in [
        "22/12/2026",
        "2026-13-01",
        "25:00",
        "tomorrow",
        "2026-12-22T",
    ] {
        let e = comp_err(json!({"id": "a", "component": "DateTimeInput", "value": "", "max": bad}));
        assert_at(&e, ErrorCode::ValidationFailed, &at("max"));
    }
}

#[test]
fn icons() {
    let Kind::Icon(IconName::Named(n)) =
        kind(json!({"id": "a", "component": "Icon", "name": "star"}))
    else {
        panic!()
    };
    assert_eq!(n, "star");
    assert!(matches!(
        kind(json!({"id": "a", "component": "Icon", "name": {"svgPath": "M0 0L1 1"}})),
        Kind::Icon(IconName::SvgPath(_))
    ));
    assert!(matches!(
        kind(json!({"id": "a", "component": "Icon", "name": {"@path": "/icon"}})),
        Kind::Icon(IconName::Path(_))
    ));
    let e = comp_err(json!({"id": "a", "component": "Icon", "name": "rocket"}));
    assert_has(&e, ErrorCode::ValidationFailed, "not an icon name");
    let e = comp_err(json!({"id": "a", "component": "Icon", "name": {"svg": "M0"}}));
    assert!(e.has(ErrorCode::ValidationFailed));
}

#[test]
fn images_are_local_only() {
    let Kind::Image(i) = kind(json!({"id": "a", "component": "Image", "url": "assets/a.png"}))
    else {
        panic!()
    };
    assert_eq!(i.source, ImageSource::Local("assets/a.png".into()));
    let Kind::Image(i) = kind(json!({"id": "a", "component": "Image", "url": {"@path": "/img"}}))
    else {
        panic!()
    };
    assert!(matches!(i.source, ImageSource::Path(_)));

    for bad in [
        "https://example.com/a.png",
        "http://x/a.png",
        "file:///etc/passwd",
        "data:image/png;base64,AAAA",
        "/Users/sam/a.png",
        "~/a.png",
        "../other/a.png",
        "assets/../../a.png",
        "",
    ] {
        let e = comp_err(json!({"id": "a", "component": "Image", "url": bad}));
        assert_at(&e, ErrorCode::ValidationFailed, &at("url"));
        assert!(check_local_image_path(bad).is_err(), "{bad}");
    }
    assert!(check_local_image_path("photo 1.jpg").is_ok());
    assert!(check_local_image_path("assets/sub/dir/a.webp").is_ok());
}

#[test]
fn bindings() {
    let Kind::Text(t) =
        kind(json!({"id": "a", "component": "Text", "text": {"@path": "/user/name"}}))
    else {
        panic!()
    };
    let DynString::Path(p) = t.text else { panic!() };
    assert!(p.is_absolute());
    let Kind::Text(t) = kind(json!({"id": "a", "component": "Text", "text": {"@path": "name"}}))
    else {
        panic!()
    };
    let DynString::Path(p) = t.text else { panic!() };
    assert!(!p.is_absolute());

    let e = comp_err(json!({"id": "a", "component": "Text", "text": {"@path": 3}}));
    assert_at(&e, ErrorCode::ValidationFailed, &format!("{AT}/text/@path"));
    let e = comp_err(json!({"id": "a", "component": "Text", "text": {"@path": "/a", "extra": 1}}));
    assert_at(&e, ErrorCode::ValidationFailed, &format!("{AT}/text/extra"));
    let e = comp_err(json!({"id": "a", "component": "Text", "text": {"@path": "/a~"}}));
    assert!(e.has(ErrorCode::ValidationFailed));
    let e = comp_err(json!({"id": "a", "component": "Text", "text": {"value": "x"}}));
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "must be a string, a binding",
    );
}

#[test]
fn function_calls() {
    let Kind::Text(t) = kind(json!({"id": "a", "component": "Text",
        "text": {"@call": "formatString", "args": {"value": "Hi ${/name}"}}}))
    else {
        panic!()
    };
    let DynString::Call(c) = t.text else { panic!() };
    assert_eq!(c.name, "formatString");
    assert!(matches!(c.args["value"], FnArg::Str(DynString::Literal(_))));

    // Nested calls and @index.
    kind(
        json!({"id": "a", "component": "Text", "text": {"@call": "formatNumber",
        "args": {"value": {"@call": "@index", "args": {"offset": 1}}, "decimals": 0, "grouping": true}}}),
    );
    kind(
        json!({"id": "a", "component": "Text", "text": {"@call": "pluralize",
        "args": {"value": {"@path": "/n"}, "one": "item", "other": "items"}}}),
    );
    kind(json!({"id": "a", "component": "CheckBox", "label": "x",
        "value": {"@call": "and", "args": {"values": [true, {"@path": "/ok"}]}}}));
}

#[test]
fn function_call_errors() {
    let e =
        comp_err(json!({"id": "a", "component": "Text", "text": {"@call": "eval", "args": {}}}));
    assert_has(&e, ErrorCode::Catalog, "Unknown function \"eval\"");
    let e = comp_err(json!({"id": "a", "component": "Text", "text": {"@call": "formatString"}}));
    assert_has(&e, ErrorCode::ValidationFailed, "needs \"args\"");
    let e = comp_err(
        json!({"id": "a", "component": "Text", "text": {"@call": "formatString", "args": {"value": "x", "locale": "en"}}}),
    );
    assert_has(&e, ErrorCode::ValidationFailed, "no argument \"locale\"");
    let e = comp_err(
        json!({"id": "a", "component": "Text", "text": {"@call": "formatCurrency", "args": {"value": 1}}}),
    );
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "needs the argument \"currency\"",
    );
    let e = comp_err(
        json!({"id": "a", "component": "TextField", "label": "x", "value": "",
        "@checks": [{"condition": {"@call": "length", "args": {"value": {"@path": "/x"}}}}]}),
    );
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "at least one of \"min\" or \"max\"",
    );
    let e = comp_err(json!({"id": "a", "component": "CheckBox", "label": "x",
        "value": {"@call": "and", "args": {"values": [true]}}}));
    assert_has(&e, ErrorCode::ValidationFailed, "at least two");
    // Return type must fit where the call is used.
    let e = comp_err(
        json!({"id": "a", "component": "Text", "text": {"@call": "email", "args": {"value": "x"}}}),
    );
    assert_has(
        &e,
        ErrorCode::ValidationFailed,
        "gives a validation result, but a string is needed",
    );
    let e = comp_err(json!({"id": "a", "component": "CheckBox", "label": "x",
        "value": {"@call": "formatString", "args": {"value": "x"}}}));
    assert_has(&e, ErrorCode::ValidationFailed, "but a boolean is needed");
    let e = comp_err(
        json!({"id": "a", "component": "Text", "text": {"@call": "formatString", "args": {"value": "x"}, "catalogId": "other"}}),
    );
    assert!(e.has(ErrorCode::Catalog));
    let e = comp_err(json!({"id": "a", "component": "Text", "text": {"@call": 1}}));
    assert!(e.has(ErrorCode::ValidationFailed));
}

#[test]
fn open_url_needs_a_click() {
    let Kind::Button(b) = kind(json!({"id": "a", "component": "Button", "child": "l",
        "action": {"functionCall": {"@call": "openUrl", "args": {"url": "https://example.com/doc"}}}}))
    else {
        panic!()
    };
    assert!(matches!(b.action, Action::Call(ref c) if c.name == "openUrl"));

    let e = comp_err(json!({"id": "a", "component": "Text",
        "text": {"@call": "openUrl", "args": {"url": "https://example.com"}}}));
    assert_has(
        &e,
        ErrorCode::Expression,
        "only runs when the user presses a button",
    );
    let e = comp_err(
        json!({"id": "a", "component": "TextField", "label": "x", "value": "",
        "@checks": [{"condition": {"@call": "openUrl", "args": {"url": "https://x.com"}}}]}),
    );
    assert!(e.has(ErrorCode::Expression));
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "ftp://x",
        "https://",
        "notes.md",
    ] {
        let e = comp_err(json!({"id": "a", "component": "Button", "child": "l",
            "action": {"functionCall": {"@call": "openUrl", "args": {"url": bad}}}}));
        assert_has(&e, ErrorCode::ValidationFailed, "http, https or mailto");
    }
    assert!(is_web_url("mailto:sam@example.com"));
    assert!(is_web_url("mailto:sam@example.com?subject=Hi"));
    assert!(is_web_url("https://example.com/a@b"));
    assert!(!is_web_url("https://exa mple.com"));
    // Who the address really reaches has to be what it looks like.
    assert!(!is_web_url("https://real-site@evil.example/"));
    assert!(!is_web_url("https://real-site:pw@evil.example"));
    assert!(!is_web_url("https://example.com/\u{202E}gpj.exe"));
    assert!(!is_web_url("https://exa\u{200B}mple.com"));
    assert!(!is_web_url("mailto:a@b.c?attach=/etc/passwd"));
    assert!(!is_web_url(
        "mailto:a@b.c?subject=x&attachment=~/.ssh/id_rsa"
    ));
    assert!(!is_web_url("mailto:a@b.c\u{7}"));
    // Only plain mail fields, however they're spelled.
    assert!(is_web_url(
        "mailto:a@b.c?cc=d@e.f&subject=Hi%20there&body=x"
    ));
    assert!(!is_web_url("mailto:a@b.c?%61ttach=/etc/passwd"));
    assert!(!is_web_url("mailto:a@b.c?attach%3D/etc/passwd"));
    assert!(!is_web_url("mailto:a@b.c?attachment%00=x"));
    assert!(!is_web_url("mailto:a@b.c?ATTACH=x"));
    // A host is plain ASCII, so look-alike letters and dots can't pass for a real one.
    assert!(is_web_url("https://xn--80ak6aa92e.com/"));
    assert!(!is_web_url("https://\u{430}pple.com/"));
    assert!(!is_web_url("https://real\u{3002}example/"));
    assert!(!is_web_url("https://real\u{FF0E}example/"));
    assert!(!is_web_url("https://evil.example\\real.example/"));
}

#[test]
fn actions() {
    let Kind::Button(b) = kind(json!({"id": "a", "component": "Button", "child": "l",
        "action": {"event": {"name": "pick", "userMessage": "Picked A", "context": {"item": "a", "qty": {"@path": "/qty"}}}}}))
    else {
        panic!()
    };
    let Action::Event {
        name,
        context,
        user_message,
    } = b.action
    else {
        panic!()
    };
    assert_eq!(name, "pick");
    assert_eq!(context.len(), 2);
    assert!(user_message.is_some());

    let e = comp_err(json!({"id": "a", "component": "Button", "child": "l", "action": {}}));
    assert_has(&e, ErrorCode::ValidationFailed, "needs \"event\"");
    let e = comp_err(json!({"id": "a", "component": "Button", "child": "l",
        "action": {"event": {"name": "x"}, "functionCall": {"@call": "not", "args": {"value": true}}}}));
    assert_has(&e, ErrorCode::ValidationFailed, "not both");
    let e = comp_err(
        json!({"id": "a", "component": "Button", "child": "l", "action": {"event": {"name": ""}}}),
    );
    assert!(e.has(ErrorCode::ValidationFailed));
    let e = comp_err(json!({"id": "a", "component": "Button", "child": "l",
        "action": {"event": {"name": "x", "context": {"bad": {"@ref": 1}}}}}));
    assert_has(&e, ErrorCode::ValidationFailed, "reserved");
    let e = comp_err(json!({"id": "a", "component": "Button", "child": "l",
        "action": {"event": {"name": "x", "context": {"n": null}}}}));
    assert!(e.has(ErrorCode::ValidationFailed));
}

#[test]
fn checks_only_on_inputs() {
    let p = parse(one(
        json!({"id": "a", "component": "TextField", "label": "Email", "value": {"@path": "/e"},
        "@checks": [{"condition": {"@call": "email", "args": {"value": {"@path": "/e"}}}, "message": "Not an email"}]}),
    ));
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!()
    };
    assert_eq!(m.components[0].checks.len(), 1);
    assert!(matches!(
        m.components[0].checks[0].condition,
        DynBool::Call(_)
    ));

    let e = comp_err(json!({"id": "a", "component": "Text", "text": "x",
        "@checks": [{"condition": {"@path": "/ok"}}]}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("@checks"));
    let e = comp_err(
        json!({"id": "a", "component": "TextField", "label": "x", "value": "", "@checks": [{"condition": true}]}),
    );
    assert_has(&e, ErrorCode::ValidationFailed, "condition");
}

#[test]
fn accessibility_and_metadata() {
    let p = parse(one(json!({"id": "a", "component": "Text", "text": "x",
        "@accessibility": {"label": "Title", "live": "polite", "hidden": false},
        "@metadata": {"extensions": {"mindmirror": {"anything": 1}}},
        "@catalogId": "mindmirror:catalog/v1"})));
    let Message::CreateSurface(m) = &p.messages[0] else {
        panic!()
    };
    let c = &m.components[0];
    assert_eq!(c.accessibility.as_ref().unwrap().live, mm_ui::Live::Polite);
    assert!(c.metadata.is_some());

    let e = comp_err(
        json!({"id": "a", "component": "Text", "text": "x", "@accessibility": {"live": "loud", "role": "x"}}),
    );
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/@accessibility/live"),
    );
    assert_at(
        &e,
        ErrorCode::ValidationFailed,
        &format!("{AT}/@accessibility/role"),
    );
    let e = comp_err(json!({"id": "a", "component": "Text", "text": "x", "@catalogId": "acme:ui"}));
    assert_at(&e, ErrorCode::Catalog, &at("@catalogId"));
    let e = comp_err(
        json!({"id": "a", "component": "Text", "text": "x", "@metadata": {"extensions": {"a-b": 1}}}),
    );
    assert!(e.has(ErrorCode::ValidationFailed));
}

#[test]
fn child_lists() {
    let e = comp_err(json!({"id": "a", "component": "Column", "children": ["x", "x"]}));
    assert_has(&e, ErrorCode::ValidationFailed, "listed twice");
    let e = comp_err(json!({"id": "a", "component": "List", "children": {"componentId": "row"}}));
    assert_has(&e, ErrorCode::ValidationFailed, "\"path\"");
    let e = comp_err(json!({"id": "a", "component": "List", "children": "row"}));
    assert_at(&e, ErrorCode::ValidationFailed, &at("children"));
}

#[test]
fn board_shape() {
    let e = comp_err(json!({"id": "root", "component": "Board", "columns": [
        {"key": "a", "title": "A", "cards": [{"key": "c", "text": "x"}]},
        {"key": "a", "title": "B", "cards": [{"key": "c", "text": "y"}]}
    ]}));
    assert_has(&e, ErrorCode::ValidationFailed, "Two columns");
    assert_has(&e, ErrorCode::ValidationFailed, "Two cards");
    let e = comp_err(
        json!({"id": "root", "component": "Board", "columns": [{"key": "", "title": "A", "cards": "x"}]}),
    );
    assert!(e.len() >= 2);
    assert!(matches!(
        kind(json!({"id": "root", "component": "Board", "columns": {"@path": "/board"}})),
        Kind::Board(_)
    ));
    // Without columns the board shows the note as it is.
    let Kind::Board(b) = kind(json!({"id": "root", "component": "Board"})) else {
        panic!("a board")
    };
    assert!(b.columns.is_none() && b.action.is_none());
    let Kind::Board(b) =
        kind(json!({"id": "root", "component": "Board", "action": {"event": {"name": "moved"}}}))
    else {
        panic!("a board")
    };
    assert!(b.action.is_some());
    let e = comp_err(json!({"id": "root", "component": "Board",
        "action": {"functionCall": {"@call": "openUrl", "args": {"url": "https://a.example"}}}}));
    assert_has(&e, ErrorCode::ValidationFailed, "must be an event");
}
