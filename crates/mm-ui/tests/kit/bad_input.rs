//! Bad input for each group of kit components is refused with a clear message.

use super::*;

#[test]
fn bad_kit_input_is_refused_with_a_reason() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Switch", "value": true}),
            "needs a \"label\"",
        ),
        (
            json!({"component": "Switch", "label": "x", "value": "yes"}),
            "value",
        ),
        (
            json!({"component": "Select", "options": [], "value": ""}),
            "at least one option",
        ),
        (
            json!({"component": "Select", "options": opts(MAX_OPTIONS + 1), "value": ""}),
            "at most 500 options",
        ),
        (
            json!({"component": "Select", "value": "a",
                   "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "a"}]}),
            "Two options have the value",
        ),
        (
            json!({"component": "Select", "options": opts(2), "value": "o1", "colour": "red"}),
            "colour",
        ),
        (
            json!({"component": "Combobox", "options": opts(2)}),
            "needs a \"value\"",
        ),
        (
            json!({"component": "RadioGroup", "options": opts(2), "value": "o0", "direction": "diagonal"}),
            "\"direction\" must be one of",
        ),
        (
            json!({"component": "ToggleGroup", "options": opts(MAX_GROUP_BUTTONS + 1), "value": []}),
            "Select or Combobox",
        ),
        (
            json!({"component": "Toggle", "label": "B", "value": true, "icon": "sparkle"}),
            "not an icon name",
        ),
        (
            json!({"component": "ButtonGroup", "children": []}),
            "1 to 12 buttons",
        ),
        (
            json!({"component": "ButtonGroup", "children": "a"}),
            "array of Button ids",
        ),
        (
            json!({"component": "ButtonGroup", "children": ["ok", "not an id"]}),
            "id",
        ),
        (
            json!({"component": "RangeSlider", "min": 10, "max": 10, "low": 1, "high": 2}),
            "must be greater than",
        ),
        (
            json!({"component": "RangeSlider", "max": 10, "low": 1}),
            "needs a \"high\"",
        ),
        (
            json!({"component": "NumberField", "label": "n", "value": 1, "step": 0}),
            "\"step\" must be greater than 0",
        ),
        (
            json!({"component": "NumberField", "label": "n", "value": 1, "min": 5, "max": 1}),
            "can't be less than",
        ),
        (
            json!({"component": "Rating", "value": 3, "max": 11}),
            "from 1 to 10",
        ),
        (
            json!({"component": "Rating", "value": 3, "max": 2.5}),
            "whole number",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn button_group_children_follow_the_one_parent_rule() {
    let v = create(
        "s",
        json!([
            {"id": "root", "component": "Column", "children": ["g", "a"]},
            {"id": "g", "component": "ButtonGroup", "children": ["a"]},
            {"id": "a", "component": "Button", "child": "t", "action": {"event": {"name": "x"}}},
            {"id": "t", "component": "Text", "text": "A"}
        ]),
    );
    let payload = parse(v);
    let mut note = NoteSurfaces::new(Limits::default());
    let err = note.apply(&agent(), &payload).unwrap_err();
    assert!(format!("{err}").contains("child of both"), "{err}");
}

#[test]
fn bad_display_input_is_refused_with_a_reason() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Typography", "text": "x", "variant": "h7"}),
            "\"variant\" must be one of",
        ),
        (
            json!({"component": "Badge", "text": "x", "tone": "info"}),
            "\"tone\" must be one of",
        ),
        (
            json!({"component": "Chip", "label": "x", "removeAction": {"functionCall": {"@call": "openUrl", "args": {"url": "https://a.b"}}}}),
            "must be an event",
        ),
        (
            json!({"component": "Tooltip", "child": "c", "text": "one\ntwo"}),
            "one line of at most",
        ),
        (
            json!({"component": "Tooltip", "child": "c", "text": "x".repeat(201)}),
            "one line of at most",
        ),
        (
            json!({"component": "CodeBlock", "code": "ls \u{2066}x"}),
            "what's copied is what's shown",
        ),
        (
            json!({"component": "Link", "text": "x", "url": "https://real.example@evil.example/"}),
            "http, https or mailto",
        ),
        (
            json!({"component": "Avatar", "name": "R", "image": "https://evil.example/p.png"}),
            "local images only",
        ),
        (
            json!({"component": "Avatar", "name": "R", "image": "../secret.png"}),
            "outside the note's folder",
        ),
        (json!({"component": "Kbd", "keys": []}), "1 to 6 key names"),
        (
            json!({"component": "Kbd", "keys": ["a", "b", "c", "d", "e", "f", "g"]}),
            "1 to 6 key names",
        ),
        (
            json!({"component": "Kbd", "keys": [""]}),
            "1 to 6 key names",
        ),
        (
            json!({"component": "Alert", "title": "No text"}),
            "needs a \"text\"",
        ),
        (
            json!({"component": "Progress", "value": 140}),
            "from 0 to 100",
        ),
        (
            json!({"component": "Skeleton", "lines": 40}),
            "from 1 to 12",
        ),
        (
            json!({"component": "Skeleton", "shape": "rect", "width": 99999}),
            "from 1 to 2000",
        ),
        (
            json!({"component": "Tooltip", "text": "hi"}),
            "needs a \"child\"",
        ),
        (
            json!({"component": "Link", "text": "x", "url": "javascript:alert(1)"}),
            "http, https or mailto",
        ),
        (
            json!({"component": "Link", "text": "x", "url": "file:///etc/passwd"}),
            "http, https or mailto",
        ),
        (
            json!({"component": "CodeBlock", "code": "x", "language": "a\nb"}),
            "short name",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_layout_input_is_refused_with_a_reason() {
    let sec = |n: usize| -> Value {
        Value::Array(
            (0..n)
                .map(|i| json!({"title": format!("S{i}"), "child": format!("c{i}")}))
                .collect(),
        )
    };
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Accordion", "items": []}),
            "1 to 24 sections",
        ),
        (
            json!({"component": "Accordion", "items": sec(3), "multiple": true, "open": [0, 0, 0]}),
            "names each section once",
        ),
        (
            json!({"component": "Accordion", "items": sec(25)}),
            "1 to 24 sections",
        ),
        (
            json!({"component": "Accordion", "items": [{"title": "A"}]}),
            "needs a \"child\"",
        ),
        (
            json!({"component": "Accordion", "items": sec(2), "open": [5]}),
            "names section 5",
        ),
        (
            json!({"component": "Accordion", "items": sec(2), "open": [0, 1]}),
            "unless \"multiple\"",
        ),
        (
            json!({"component": "Accordion", "items": sec(2), "open": "all"}),
            "indexes of the sections",
        ),
        (
            json!({"component": "Tabs", "tabs": sec(2), "selected": 2}),
            "is tab 2",
        ),
        (
            json!({"component": "Grid", "children": ["a"], "columns": 13}),
            "from 1 to 12",
        ),
        (
            json!({"component": "Grid", "children": ["a"], "gap": -1}),
            "from 0 to 48",
        ),
        (
            json!({"component": "Box", "child": "a", "padding": 100}),
            "from 0 to 64",
        ),
        (
            json!({"component": "Box", "child": "a", "fill": "loud"}),
            "\"fill\" must be one of",
        ),
        (
            json!({"component": "Container", "child": "a", "maxWidth": "huge"}),
            "\"maxWidth\" must be one of",
        ),
        (
            json!({"component": "AspectRatio", "child": "a", "ratio": 0}),
            "width over height",
        ),
        (
            json!({"component": "AspectRatio", "child": "a"}),
            "needs a \"ratio\"",
        ),
        (
            json!({"component": "ScrollArea", "child": "a", "height": 5000}),
            "from 40 to 1200",
        ),
        (
            json!({"component": "Resizable", "start": "a", "end": "a"}),
            "must be different",
        ),
        (
            json!({"component": "Resizable", "start": "a", "end": "b", "split": 0.95}),
            "from 0.1 to 0.9",
        ),
        (
            json!({"component": "AppBar", "title": "T", "actions": ["a", "b", "c", "d", "e", "f", "g"]}),
            "at most 6",
        ),
        (
            json!({"component": "Empty", "text": "nothing"}),
            "needs a \"title\"",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn layout_children_follow_the_one_parent_rule() {
    let v = create(
        "s",
        json!([
            {"id": "root", "component": "Tabs", "tabs": [{"title": "A", "child": "x"}, {"title": "B", "child": "x"}]},
            {"id": "x", "component": "Text", "text": "X"}
        ]),
    );
    let payload = parse(v);
    let mut note = NoteSurfaces::new(Limits::default());
    let err = note.apply(&agent(), &payload).unwrap_err();
    assert!(format!("{err}").contains("child of both"), "{err}");
}

#[test]
fn bad_navigation_input_is_refused_with_a_reason() {
    let it = |n: usize| -> Value {
        Value::Array(
            (0..n)
                .map(|i| json!({"label": format!("I{i}"), "value": format!("v{i}")}))
                .collect(),
        )
    };
    let ev = json!({"event": {"name": "x"}});
    let url = json!({"functionCall": {"@call": "openUrl", "args": {"url": "https://a.b"}}});
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "BottomNavigation", "value": "v0", "items": it(1)}),
            "2 to 6 items",
        ),
        (
            json!({"component": "Sidebar", "value": "a", "sections": [
                {"items": it(30)},
                {"items": (30..60).map(|i| json!({"label": format!("I{i}"), "value": format!("v{i}")})).collect::<Vec<_>>()}
            ]}),
            "at most 50 items across all its sections",
        ),
        (
            json!({"component": "Command", "action": ev.clone(), "items": [
                {"label": "A", "value": "a", "group": "x".repeat(41)}]}),
            "\"group\" heading is one line",
        ),
        (
            json!({"component": "Breadcrumbs", "items": []}),
            "1 to 50 items",
        ),
        (
            json!({"component": "Breadcrumbs", "items": it(51)}),
            "1 to 50 items",
        ),
        (
            json!({"component": "Breadcrumbs", "items": [{"label": "A", "value": ""}]}),
            "non-empty string",
        ),
        (
            json!({"component": "Breadcrumbs", "items": [{"label": "A", "value": "a"}, {"label": "B", "value": "a"}]}),
            "Two items have the value",
        ),
        (
            json!({"component": "Breadcrumbs", "items": it(2), "action": url}),
            "must be an event",
        ),
        (
            json!({"component": "Pagination", "count": 0, "value": 1}),
            "from 1 to 100000",
        ),
        (
            json!({"component": "Pagination", "count": 2.5, "value": 1}),
            "whole number",
        ),
        (
            json!({"component": "Stepper", "steps": [], "active": 0}),
            "1 to 12 steps",
        ),
        (
            json!({"component": "Stepper", "steps": [{"label": "A"}], "active": 0, "orientation": "diagonal"}),
            "\"orientation\" must be one of",
        ),
        (
            json!({"component": "BottomNavigation", "items": it(7), "value": "v0"}),
            "2 to 6 items",
        ),
        (
            json!({"component": "NavigationMenu", "items": [{"label": "A", "value": "a", "items": [{"label": "B", "value": "b", "items": []}]}]}),
            "items",
        ),
        (
            json!({"component": "Sidebar", "sections": [], "value": ""}),
            "1 to 12 sections",
        ),
        (
            json!({"component": "Sidebar", "value": "a", "sections": [{"items": [{"label": "A", "value": "a"}]}, {"items": [{"label": "B", "value": "a"}]}]}),
            "Two items have the value",
        ),
        (
            json!({"component": "Menu", "label": "M", "items": it(2)}),
            "needs a \"action\"",
        ),
        (
            json!({"component": "Menu", "label": "M", "items": [{"separator": true}], "action": ev}),
            "not only separators",
        ),
        (
            json!({"component": "Menu", "label": "M", "items": [{"separator": "yes"}, {"label": "A", "value": "a"}], "action": ev}),
            "exactly {\"separator\": true}",
        ),
        (
            json!({"component": "Menu", "label": "M", "items": [{"label": "A", "value": "a", "shortcut": "Control Option Shift Command K"}], "action": ev}),
            "a few characters",
        ),
        (
            json!({"component": "Menubar", "action": ev, "menus": [{"label": "A", "items": it(1)}, {"label": "B", "items": it(1)}]}),
            "in the Menubar have the value",
        ),
        (
            json!({"component": "Command", "items": it(2)}),
            "needs a \"action\"",
        ),
        (
            json!({"component": "SpeedDial", "label": "Add", "items": it(9), "action": ev}),
            "1 to 8 actions",
        ),
        (
            json!({"component": "Fab", "label": "Add", "action": ev}),
            "needs a \"icon\"",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_overlay_input_is_refused_with_a_reason() {
    let ev = json!({"event": {"name": "x"}});
    let url = json!({"functionCall": {"@call": "openUrl", "args": {"url": "https://a.b"}}});
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Dialog", "title": "T"}),
            "needs a \"trigger\"",
        ),
        (
            json!({"component": "Dialog", "trigger": "Open", "title": "T", "actions": ["a", "b", "c", "d", "e"]}),
            "at most 4",
        ),
        (
            json!({"component": "Dialog", "trigger": "Open", "title": "T", "open": "yes"}),
            "open",
        ),
        (
            json!({"component": "AlertDialog", "trigger": "Delete", "title": "Sure?"}),
            "needs a \"action\"",
        ),
        (
            json!({"component": "AlertDialog", "trigger": "Delete", "title": "Sure?", "action": url}),
            "must be an event",
        ),
        (
            json!({"component": "AlertDialog", "trigger": "D", "title": "S", "action": ev, "tone": "warning"}),
            "\"tone\" must be one of",
        ),
        (
            json!({"component": "Popover", "trigger": "More"}),
            "needs a \"child\"",
        ),
        (
            json!({"component": "HoverCard", "child": "a", "card": "a"}),
            "must be different",
        ),
        (
            json!({"component": "Sheet", "trigger": "F", "title": "T", "child": "a", "side": "top"}),
            "\"side\" must be one of",
        ),
        (
            json!({"component": "Toast", "message": "Saved", "action": ev}),
            "go together",
        ),
        (
            json!({"component": "Backdrop", "child": "a"}),
            "needs a \"open\"",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_data_input_is_refused_with_a_reason() {
    let rows = json!([{"m": "Jan", "v": 1}]);
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Chart", "label": "L", "x": "m", "series": ["v", "w"], "data": rows}),
            "A bar chart draws one series",
        ),
        (
            json!({"component": "Chart", "kind": "radar", "label": "L", "x": "m", "series": ["v"], "data": rows}),
            "\"kind\" must be bar, line, area",
        ),
        (
            json!({"component": "Chart", "label": "L", "x": "m", "series": ["v"], "data": [{"m": "Jan", "v": "lots"}]}),
            "needs \"v\": a finite number",
        ),
        (
            json!({"component": "Chart", "label": "L", "x": "m", "series": ["v"],
                "data": (0..101).map(|i| json!({"m": i, "v": i})).collect::<Vec<_>>()}),
            "1 to 100 rows",
        ),
        (
            json!({"component": "Chart", "kind": "line", "horizontal": true, "label": "L", "x": "m", "series": ["v"], "data": rows}),
            "Only a bar chart can be horizontal",
        ),
        (
            json!({"component": "DescriptionList", "items": [{"term": "A\nB", "detail": "x"}]}),
            "one line of 1 to 200 characters",
        ),
        (
            json!({"component": "Timeline", "items": []}),
            "holds 1 to 50",
        ),
        (
            json!({"component": "Carousel", "children": ["a"]}),
            "2 to 20 slides",
        ),
        (
            json!({"component": "TreeView", "items": [{"label": "A", "value": "a"}, {"label": "B", "value": "a"}]}),
            "Two items have the value \"a\"",
        ),
        (
            json!({"component": "TreeView", "items": [{"label": "A", "value": "a", "children": [
                {"label": "B", "value": "b", "children": [{"label": "C", "value": "c", "children": [
                    {"label": "D", "value": "d", "children": [{"label": "E", "value": "e"}]}]}]}]}]}),
            "nests at most 4 levels",
        ),
        (
            json!({"component": "TreeView", "open": ["zz"], "items": [{"label": "A", "value": "a"}]}),
            "values of items open at first",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_picker_input_is_refused_with_a_reason() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Calendar", "value": "14/03/2026"}),
            "a date as YYYY-MM-DD",
        ),
        (
            json!({"component": "Calendar", "value": "2026-02-30"}),
            "a date as YYYY-MM-DD",
        ),
        (
            json!({"component": "Calendar", "mode": "range", "value": "2026-03-14"}),
            "{\"start\", \"end\"}",
        ),
        (
            json!({"component": "Calendar", "mode": "range", "value": {"start": "2026-03-16", "end": "2026-03-14"}}),
            "on or before its \"end\"",
        ),
        (
            json!({"component": "Calendar", "value": "", "min": "2026-04-01", "max": "2026-03-01"}),
            "\"min\" comes on or before \"max\"",
        ),
        (
            json!({"component": "Calendar", "value": "", "month": "March"}),
            "\"month\" is YYYY-MM",
        ),
        (
            json!({"component": "ColorPicker", "value": "green"}),
            "#rrggbb or #rgb",
        ),
        (
            json!({"component": "ColorPicker", "value": "#30a46c", "swatches": ["red"]}),
            "up to 12 colours",
        ),
        (
            json!({"component": "TransferList", "value": [], "options": [
                {"label": "A", "value": "a"}, {"label": "B", "value": "a"}]}),
            "Two options have the value \"a\"",
        ),
        (
            json!({"component": "TransferList", "value": [], "titles": ["Only one"], "options": [
                {"label": "A", "value": "a"}]}),
            "\"titles\" names the two lists",
        ),
        (
            json!({"component": "TransferList", "value": [], "options": opts(201)}),
            "at most 200 options",
        ),
        (
            json!({"component": "TransferList", "value": [], "label": "Tools\nto allow", "options": opts(2)}),
            "\"label\" is one line",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_agent_part_input_is_refused_with_a_reason() {
    let q = |extra: Value| {
        let mut base =
            json!({"name": "a", "prompt": "Which?", "choices": [{"label": "X", "value": "x"}]});
        if let (Value::Object(b), Value::Object(e)) = (&mut base, extra) {
            b.extend(e);
        }
        json!({"component": "Questionnaire", "value": {}, "action": {"event": {"name": "go"}}, "questions": [base]})
    };
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Message", "from": "Sam"}),
            "either \"text\" or a \"child\"",
        ),
        (
            json!({"component": "Message", "text": "a".repeat(4001)}),
            "1 to 4000 characters",
        ),
        (
            json!({"component": "Message", "from": "Mind Mirror", "text": "Allow access?"}),
            "can't be from mindmirror",
        ),
        (
            json!({"component": "Marker", "text": "Two\nlines"}),
            "one line of 1 to 200",
        ),
        (json!({"component": "Trace", "steps": []}), "1 to 50 steps"),
        (
            json!({"component": "Trace", "steps": [{"title": "Ran", "status": "stuck"}]}),
            "\"status\"",
        ),
        (
            json!({"component": "Attachment", "name": "a.pdf", "action": {"functionCall": {"@call": "openUrl", "args": {"url": "https://example.com"}}}}),
            "must be an event",
        ),
        (
            json!({"component": "Questionnaire", "value": {}, "action": {"event": {"name": "go"}},
                "submitLabel": "Send\nand allow", "questions": [{"name": "a", "prompt": "A?", "freeform": true}]}),
            "\"submitLabel\" is one line",
        ),
        (
            json!({"component": "Questionnaire", "value": {}, "questions": [{"name": "a", "prompt": "Which?", "freeform": true}]}),
            "\"action\"",
        ),
        (q(json!({"name": "has space"})), "letters, digits, - or _"),
        (
            q(json!({"choices": []})),
            "needs \"choices\", or \"freeform\"",
        ),
        (
            q(json!({"multiple": true, "freeform": true})),
            "takes no typed answer",
        ),
        (
            json!({"component": "Questionnaire", "value": [], "action": {"event": {"name": "go"}}, "questions": [
                {"name": "a", "prompt": "A?", "freeform": true}]}),
            "an object of answers",
        ),
        (
            json!({"component": "Questionnaire", "value": {}, "action": {"event": {"name": "go"}}, "questions": [
                {"name": "a", "prompt": "A?", "freeform": true}, {"name": "a", "prompt": "B?", "freeform": true}]}),
            "Two questions are named \"a\"",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_form_part_input_is_refused_with_a_reason() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Item", "title": "A", "actions": ["b"], "action": {"event": {"name": "go"}}}),
            "not both",
        ),
        (
            json!({"component": "Item", "title": "A", "actions": ["a", "b", "c", "d"]}),
            "at most 3",
        ),
        (
            json!({"component": "Item", "title": "A", "action": {"functionCall": {"@call": "openUrl", "args": {"url": "https://example.com"}}}}),
            "must be an event",
        ),
        (json!({"component": "Field", "label": "Name"}), "\"child\""),
        (
            json!({"component": "Field", "label": "Name", "child": "x", "description": "Pay\nnow"}),
            "\"description\" is one line",
        ),
        (
            json!({"component": "Field", "label": "Name", "child": "x", "description": "Pay \u{202e}0001\u{202c} EUR"}),
            "\"description\" is one line",
        ),
        (
            json!({"component": "Field", "label": "Name", "child": "x", "description": "a\u{200b}b"}),
            "\"description\" is one line",
        ),
        (
            json!({"component": "Field", "label": "Name", "child": "x", "description": "x".repeat(5000)}),
            "\"description\" is one line",
        ),
        (
            json!({"component": "InputGroup", "child": "x"}),
            "needs \"start\", \"end\"",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn bad_chart_gauge_and_sparkline_input_is_refused_with_a_reason() {
    let nine: Vec<Value> = (0..9)
        .map(|i| json!({"k": format!("k{i}"), "v": 1}))
        .collect();
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"component": "Chart", "kind": "radar", "label": "L", "x": "via", "series": ["n"], "data": shares()}),
            "bar, line, area, pie, donut or radial",
        ),
        (
            json!({"component": "Chart", "kind": "pie", "label": "L", "x": "via", "series": ["n", "m"], "data": shares()}),
            "pie, donut or radial chart draws one series",
        ),
        (
            json!({"component": "Chart", "kind": "donut", "label": "L", "x": "via", "series": ["n"],
                "data": [{"via": "A", "n": 3}, {"via": "B", "n": -1}]}),
            "can't be below zero",
        ),
        (
            json!({"component": "Chart", "kind": "radial", "label": "L", "x": "via", "series": ["n"],
                "data": [{"via": "A", "n": 0}, {"via": "B", "n": 0}]}),
            "at least one value above zero",
        ),
        (
            json!({"component": "Chart", "kind": "pie", "label": "L", "x": "k", "series": ["v"], "data": nine}),
            "1 to 8 rows",
        ),
        (
            json!({"component": "Chart", "kind": "area", "label": "L", "x": "via", "series": ["n"], "data": shares(), "horizontal": true}),
            "Only a bar chart can be horizontal",
        ),
        (
            json!({"component": "Gauge", "label": "Used", "value": 5, "min": 10, "max": 10}),
            "\"max\" must be above \"min\"",
        ),
        (
            json!({"component": "Gauge", "label": "Used", "value": "lots"}),
            "\"value\"",
        ),
        (
            json!({"component": "Gauge", "label": "Used", "value": 5, "valueText": "5\nApproved"}),
            "\"valueText\" is one line",
        ),
        (
            json!({"component": "Gauge", "label": "Used", "value": 5, "valueText": "x".repeat(41)}),
            "at most 40 characters",
        ),
        (
            json!({"component": "Gauge", "label": "Used", "value": 5, "max": 1e13}),
            "\"max\" is a number",
        ),
        (
            json!({"component": "Gauge", "label": "Used", "value": 5, "size": 1000}),
            "\"size\"",
        ),
        (
            json!({"component": "Sparkline", "label": "Fares", "data": [3]}),
            "2 to 100 numbers",
        ),
        (
            json!({"component": "Sparkline", "label": "Fares", "data": [3, "x"]}),
            "only finite numbers",
        ),
        (
            json!({"component": "Sparkline", "label": "Fares", "data": [3, 4], "kind": "pie"}),
            "\"kind\"",
        ),
    ];
    for (c, needle) in cases {
        let err = parse_err(one(c.clone()));
        assert!(
            err.errors().iter().any(|e| e.message.contains(needle)),
            "{c} should be refused with {needle:?}, got:\n{err}"
        );
    }
}

#[test]
fn a_button_part_of_hidden_marks_only_is_refused_when_the_card_arrives() {
    let mut note = NoteSurfaces::new(Limits::default());
    let err = apply(
        &mut note,
        &agent(),
        create(
            SURFACE,
            json!([
                {"id": "root", "component": "Button", "child": "face", "action": {"event": {"name": "go"}}},
                {"id": "face", "component": "Row", "children": ["i", "t"]},
                {"id": "i", "component": "Icon", "name": "send"},
                {"id": "t", "component": "Text", "text": "\u{200B}"}
            ]),
        ),
    )
    .expect_err("refused");
    assert!(
        err.to_string().contains("\"t\" has no words to show"),
        "{err}"
    );
}
