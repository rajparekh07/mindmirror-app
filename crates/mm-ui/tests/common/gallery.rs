//! One surface per catalog component, shared by the render tests and the snapshot gallery
//! (`cargo run -p mm-ui --example gallery`).

#![allow(dead_code)]

use serde_json::{Value, json};

/// The surface every fixture creates.
pub const SURFACE: &str = "demo";

/// Scene names for the kit's components ([`mm_ui::kit::KIT`]), in catalog order: each is the
/// component's name in lower case, and draws its spec's example.
pub const KIT_SCENES: &[&str] = &[
    "switch",
    "select",
    "combobox",
    "radiogroup",
    "togglegroup",
    "toggle",
    "buttongroup",
    "rangeslider",
    "numberfield",
    "rating",
    "typography",
    "badge",
    "chip",
    "avatar",
    "kbd",
    "alert",
    "progress",
    "spinner",
    "skeleton",
    "tooltip",
    "link",
    "codeblock",
    "accordion",
    "collapsible",
    "tabs",
    "grid",
    "box",
    "container",
    "aspectratio",
    "scrollarea",
    "resizable",
    "appbar",
    "empty",
    "breadcrumbs",
    "pagination",
    "stepper",
    "bottomnavigation",
    "navigationmenu",
    "sidebar",
    "menu",
    "contextmenu",
    "menubar",
    "command",
    "speeddial",
    "fab",
    "dialog",
    "alertdialog",
    "popover",
    "hovercard",
    "sheet",
    "toast",
    "backdrop",
    "chart",
    "gauge",
    "sparkline",
    "descriptionlist",
    "timeline",
    "carousel",
    "treeview",
    "calendar",
    "colorpicker",
    "transferlist",
    "message",
    "marker",
    "trace",
    "attachment",
    "questionnaire",
    "item",
    "field",
    "inputgroup",
];

/// `(scene name, ui_show payload)` for each catalog component: the 13 basic ones and
/// mindmirror's own, then the kit's from their specs.
pub fn fixtures() -> Vec<(&'static str, Value)> {
    let mut all = basic_fixtures();
    for scene in KIT_SCENES {
        if let Some(spec) = mm_ui::kit::KIT
            .iter()
            .find(|s| s.name.to_lowercase() == *scene)
        {
            all.push((scene, spec.example_message(SURFACE)));
        }
    }
    all
}

fn basic_fixtures() -> Vec<(&'static str, Value)> {
    vec![
        ("text", text()),
        ("row", row()),
        ("column", column()),
        ("card", card()),
        ("divider", divider()),
        ("icon", icon()),
        ("button", button()),
        ("checkbox", checkbox()),
        ("choicepicker", choice_picker()),
        ("textfield", text_field()),
        ("slider", slider()),
        ("datetimeinput", date_time()),
        ("list", list()),
        ("image", image()),
        ("table", table()),
        ("canvas", canvas()),
        ("areachart", chart_kind("area", &["rain", "snow"])),
        ("piechart", chart_kind("pie", &["rain"])),
        ("donutchart", chart_kind("donut", &["rain"])),
        ("radialchart", chart_kind("radial", &["rain"])),
    ]
}

fn table() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["spend", "plain"]},
            {"id": "spend", "component": "Table",
             "columns": [
                {"key": "date", "title": "Date"},
                {"key": "what", "title": "Description"},
                {"key": "amount", "title": "Amount"}
             ],
             "rows": {"@path": "/expenses"},
             "caption": "December"},
            {"id": "plain", "component": "Table",
             "columns": [{"key": "a", "title": "City"}, {"key": "b", "title": "Flight", "align": "center"}],
             "rows": [["Lisbon", "3h 40m"], ["Osaka", null]]}
        ]),
        json!({"expenses": [
            {"date": "Dec 21", "what": "Groceries", "amount": 42.1},
            {"date": "Dec 22", "what": "Train to Tartu, return", "amount": 18},
            {"date": "Dec 23", "what": "Lunch", "amount": 12.5}
        ]}),
    )
}

/// The Chart scene's data drawn as another kind, so each kind has its own snapshot.
fn chart_kind(kind: &str, series: &[&str]) -> Value {
    surface(
        json!([{"id": "root", "component": "Chart", "kind": kind, "label": "Rain and snow by month (mm)",
            "x": "month", "series": series, "data": {"@path": "/rain"}, "height": 180}]),
        json!({"rain": [{"month": "Mar", "rain": 70, "snow": 20}, {"month": "Apr", "rain": 50, "snow": 35},
            {"month": "May", "rain": 30, "snow": 5}, {"month": "Jun", "rain": 10, "snow": 0}]}),
    )
}

fn surface(components: Value, data: Value) -> Value {
    json!({"version": "1.0", "createSurface": {
        "surfaceId": SURFACE,
        "components": components,
        "dataModel": data
    }})
}

fn text() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["title", "sub", "left"]},
            {"id": "title", "component": "Text", "text": "Packing for Lisbon"},
            {"id": "sub", "component": "Text", "variant": "caption", "text": "Three days, carry-on only"},
            {"id": "left", "component": "Text",
             "text": {"@call": "formatString", "args": {"value": "${/left} things left to pack, ${/name}."}}}
        ]),
        json!({"left": 4, "name": "Sam"}),
    )
}

fn row() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["r1", "r2"]},
            {"id": "r1", "component": "Row", "justify": "spaceBetween", "children": ["what", "when"]},
            {"id": "what", "component": "Text", "text": "Train to Porto"},
            {"id": "when", "component": "Text", "variant": "caption", "text": "Saturday 08:45"},
            {"id": "r2", "component": "Row", "children": ["a", "b"]},
            {"id": "a", "component": "Text", "weight": 2, "text": "Two thirds of the line for the longer text."},
            {"id": "b", "component": "Text", "weight": 1, "variant": "caption", "text": "One third."}
        ]),
        json!({}),
    )
}

fn column() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "align": "center", "children": ["big", "small", "more"]},
            {"id": "big", "component": "Text", "text": "Centred column"},
            {"id": "small", "component": "Text", "variant": "caption", "text": "Items stack top to bottom"},
            {"id": "more", "component": "Text", "text": "with an 8 pt gap"}
        ]),
        json!({}),
    )
}

fn card() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Card", "child": "body"},
            {"id": "body", "component": "Column", "children": ["h", "p"]},
            {"id": "h", "component": "Text", "text": "Hotel Lisboa Plaza"},
            {"id": "p", "component": "Text", "variant": "caption", "text": "Check-in from 15:00 · Praça da Alegria"}
        ]),
        json!({}),
    )
}

fn divider() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["t1", "d1", "t2", "r"]},
            {"id": "t1", "component": "Text", "text": "Above the line"},
            {"id": "d1", "component": "Divider"},
            {"id": "t2", "component": "Text", "text": "Below the line"},
            {"id": "r", "component": "Row", "children": ["l", "d2", "rr"]},
            {"id": "l", "component": "Text", "text": "Left"},
            {"id": "d2", "component": "Divider", "axis": "vertical"},
            {"id": "rr", "component": "Text", "text": "Right"}
        ]),
        json!({}),
    )
}

fn icon() -> Value {
    let names = [
        "check",
        "calendarToday",
        "locationOn",
        "mail",
        "search",
        "star",
        "warning",
        "settings",
    ];
    let mut comps =
        vec![json!({"id": "root", "component": "Column", "children": ["named", "own"]})];
    let ids: Vec<String> = names.iter().map(|n| format!("i_{n}")).collect();
    comps.push(json!({"id": "named", "component": "Row", "children": ids}));
    for n in names {
        comps.push(json!({"id": format!("i_{n}"), "component": "Icon", "name": n}));
    }
    comps.push(json!({"id": "own", "component": "Row", "children": ["svg", "svg_label"]}));
    comps.push(json!({"id": "svg", "component": "Icon",
        "name": {"svgPath": "M12 3l2.5 6.5L21 12l-6.5 2.5L12 21l-2.5-6.5L3 12l6.5-2.5z"}}));
    comps.push(
        json!({"id": "svg_label", "component": "Text", "variant": "caption",
        "text": "An agent's own SVG path"}),
    );
    surface(Value::Array(comps), json!({}))
}

fn button() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["row", "off_row"]},
            {"id": "row", "component": "Row", "children": ["save", "add", "clear", "link"]},
            {"id": "save", "component": "Button", "variant": "primary", "child": "save_t",
             "action": {"event": {"name": "save", "context": {"items": {"@path": "/items"}}}}},
            {"id": "save_t", "component": "Text", "text": "Save list"},
            {"id": "add", "component": "Button", "child": "add_t",
             "action": {"event": {"name": "add"}}},
            {"id": "add_t", "component": "Text", "text": "Add item"},
            {"id": "clear", "component": "Button", "variant": "borderless", "child": "clear_t",
             "action": {"event": {"name": "clear"}}},
            {"id": "clear_t", "component": "Text", "text": "Clear"},
            {"id": "link", "component": "Button", "variant": "borderless", "child": "link_i",
             "@accessibility": {"label": "Open the hotel's site"},
             "action": {"functionCall": {"@call": "openUrl", "args": {"url": "https://example.com/hotel"}}}},
            {"id": "link_i", "component": "Icon", "name": "share"},
            {"id": "off_row", "component": "Row", "children": ["send", "why"]},
            {"id": "send", "component": "Button", "variant": "primary", "child": "send_t",
             "@checks": [{"condition": {"@call": "required", "args": {"value": {"@path": "/email"}}},
                          "message": "Add an email first."}],
             "action": {"event": {"name": "send"}}},
            {"id": "send_t", "component": "Text", "text": "Send"},
            {"id": "why", "component": "Text", "variant": "caption", "text": "Off until an email is filled in"}
        ]),
        json!({"items": ["passport", "charger"], "email": ""}),
    )
}

fn checkbox() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["c0", "c1", "c2"]},
            {"id": "c0", "component": "CheckBox", "label": "Passport", "value": {"@path": "/packed/passport"}},
            {"id": "c1", "component": "CheckBox", "label": "Phone charger", "value": {"@path": "/packed/charger"}},
            {"id": "c2", "component": "CheckBox", "label": "Rain jacket (it's March)", "value": false}
        ]),
        json!({"packed": {"passport": true, "charger": false}}),
    )
}

fn choice_picker() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["pace", "likes"]},
            {"id": "pace", "component": "ChoicePicker", "label": "Pace",
             "options": [
                {"label": "Slow mornings", "value": "slow"},
                {"label": "A bit of everything", "value": "mixed"},
                {"label": "See it all", "value": "fast"}],
             "value": {"@path": "/pace"}},
            {"id": "likes", "component": "ChoicePicker", "label": "Interests",
             "variant": "multipleSelection", "displayStyle": "chips",
             "options": [
                {"label": "Food", "value": "food"},
                {"label": "Tiles", "value": "tiles"},
                {"label": "Fado", "value": "fado"},
                {"label": "Beaches", "value": "beach"}],
             "value": {"@path": "/likes"}}
        ]),
        json!({"pace": ["mixed"], "likes": ["food", "fado"]}),
    )
}

fn text_field() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["name", "notes", "people"]},
            {"id": "name", "component": "TextField", "label": "Trip name", "value": {"@path": "/name"}},
            {"id": "notes", "component": "TextField", "label": "Notes", "variant": "longText",
             "placeholder": "Anything to remember", "value": {"@path": "/notes"}},
            {"id": "people", "component": "TextField", "label": "People", "variant": "number",
             "value": {"@path": "/people"},
             "@checks": [{"condition": {"@call": "numeric", "args": {"value": {"@path": "/people"}, "min": 1, "max": 12}},
                          "message": "Between 1 and 12."}]}
        ]),
        json!({"name": "Lisbon in March", "notes": "", "pin": "4821", "people": "2"}),
    )
}

fn slider() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["budget", "days"]},
            {"id": "budget", "component": "Slider", "label": "Budget (EUR)", "min": 0, "max": 2000,
             "steps": 40, "value": {"@path": "/budget"}},
            {"id": "days", "component": "Slider", "label": "Days", "min": 1, "max": 14,
             "steps": 13, "value": {"@path": "/days"}}
        ]),
        json!({"budget": 650, "days": 3}),
    )
}

fn date_time() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["leave", "train", "checkin"]},
            {"id": "leave", "component": "DateTimeInput", "label": "Leave on",
             "enableDate": true, "value": {"@path": "/leave"}},
            {"id": "train", "component": "DateTimeInput", "label": "Train at",
             "enableTime": true, "value": {"@path": "/train"}},
            {"id": "checkin", "component": "DateTimeInput", "label": "Check-in",
             "enableDate": true, "enableTime": true, "value": {"@path": "/checkin"}}
        ]),
        json!({"leave": "2027-03-14", "train": "08:45:00", "checkin": "2027-03-14T15:00:00"}),
    )
}

fn list() -> Value {
    surface(
        json!([
            {"id": "root", "component": "List",
             "children": {"componentId": "stop", "path": "/stops"}},
            {"id": "stop", "component": "Row", "children": ["pin", "name", "when"]},
            {"id": "pin", "component": "Icon", "name": "locationOn"},
            {"id": "name", "component": "Text", "weight": 1, "text": {"@path": "name"}},
            {"id": "when", "component": "Text", "variant": "caption", "text": {"@path": "time"}}
        ]),
        json!({"stops": [
            {"name": "Time Out Market", "time": "12:30"},
            {"name": "Tram 28", "time": "14:00"},
            {"name": "Miradouro da Graça", "time": "17:45"}
        ]}),
    )
}

/// An agent's interactive chart: a Canvas whose script draws a line chart and answers hover,
/// arrow keys and clicks. Something the fixed components can't build.
pub const CHART_SCRIPT: &str = include_str!("chart.js");

/// The chart's first state: a week of words written, Saturday picked.
pub fn chart_state() -> Value {
    json!({
        "v": [420, 610, 380, 920, 760, 1180, 540],
        "d": ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        "hot": 5
    })
}

fn canvas() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["chart", "note"]},
            {"id": "chart", "component": "Canvas", "height": 240, "label": "Words written this week",
             "script": CHART_SCRIPT, "state": chart_state()},
            {"id": "note", "component": "Canvas", "height": 64, "label": "A static drawing",
             "svg": "<svg xmlns='http://www.w3.org/2000/svg' width='320' height='64'><circle cx='32' cy='32' r='24' fill='#d69e00'/><rect x='72' y='16' width='232' height='32' rx='8' fill='#8e8e93' opacity='0.4'/></svg>"}
        ]),
        json!({}),
    )
}

fn image() -> Value {
    surface(
        json!([
            {"id": "root", "component": "Column", "children": ["hero", "row"]},
            {"id": "hero", "component": "Image", "url": "assets/harbour.png", "variant": "mediumFeature"},
            {"id": "row", "component": "Row", "children": ["face", "cap"]},
            {"id": "face", "component": "Image", "url": "assets/harbour.png", "variant": "avatar", "fit": "cover"},
            {"id": "cap", "component": "Text", "variant": "caption", "text": "Images load from the note's own folder only"}
        ]),
        json!({}),
    )
}

/// A soft sky-to-sea gradient, as RGBA bytes, for the image fixture.
pub fn harbour_rgba() -> (u32, u32, Vec<u8>) {
    let (w, h) = (320u32, 180u32);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let fy = y as f32 / h as f32;
            let fx = x as f32 / w as f32;
            let (r, g, b) = if fy > 0.62 {
                (40.0 + 30.0 * fx, 96.0 + 20.0 * fx, 150.0 - 20.0 * fy)
            } else {
                (
                    250.0 - 60.0 * fy,
                    196.0 - 40.0 * fy + 20.0 * fx,
                    150.0 + 80.0 * fy,
                )
            };
            let i = ((y * w + x) * 4) as usize;
            data[i] = r as u8;
            data[i + 1] = g as u8;
            data[i + 2] = b as u8;
            data[i + 3] = 255;
        }
    }
    (w, h, data)
}
