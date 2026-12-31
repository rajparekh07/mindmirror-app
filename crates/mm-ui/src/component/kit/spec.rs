//! The kit's catalog: one [`KitSpec`] per component, in [`KIT`], with the text and example
//! agents are taught from.

use serde_json::Value;

/// Where a component sits in the catalog, for grouping it in descriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Inputs,
    DataDisplay,
    Feedback,
    Layout,
    Navigation,
    Overlays,
    Data,
    Agent,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Inputs => "Inputs",
            Group::DataDisplay => "Data display",
            Group::Feedback => "Feedback",
            Group::Layout => "Layout",
            Group::Navigation => "Navigation",
            Group::Overlays => "Overlays",
            Group::Data => "Data and dates",
            Group::Agent => "Agent and chat",
        }
    }
}

/// One kit component, described for agents.
#[derive(Debug, Clone, Copy)]
pub struct KitSpec {
    /// The `component` name agents send, like `"Switch"`.
    pub name: &'static str,
    pub group: Group,
    /// What it's for, in one line.
    pub purpose: &'static str,
    /// Its properties, `name: meaning` separated by `; `.
    pub props: &'static str,
    /// What MUI and shadcn/ui call it, when that's a different name.
    pub also: &'static [&'static str],
    /// A small working example: a JSON array of components whose top one has the id `"root"`.
    pub example: &'static str,
    /// The data model the example binds to, as a JSON object.
    pub example_data: &'static str,
    /// Whether it takes `@checks`.
    pub checkable: bool,
}

impl KitSpec {
    /// One line for a tool description: name, purpose and properties.
    pub fn guide_line(&self) -> String {
        let also = if self.also.is_empty() {
            String::new()
        } else {
            format!(" (MUI and shadcn/ui call it {}.)", self.also.join(", "))
        };
        format!("{}: {} {}{also}", self.name, self.purpose, self.props)
    }

    /// The example as a `createSurface` message for surface `surface_id`.
    pub fn example_message(&self, surface_id: &str) -> Value {
        let components: Value = serde_json::from_str(self.example).unwrap_or(Value::Null);
        let data: Value = serde_json::from_str(self.example_data).unwrap_or(Value::Null);
        serde_json::json!({"version": "1.0", "createSurface": {
            "surfaceId": surface_id,
            "components": components,
            "dataModel": data
        }})
    }
}

/// Every kit component.
pub const KIT: &[KitSpec] = &[
    KitSpec {
        name: "Switch",
        group: Group::Inputs,
        purpose: "An on/off switch for a setting that takes effect at once.",
        props: "label; value (boolean or {\"@path\"}); description (optional, a line under the label)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["wifi", "sync"]},
  {"id": "wifi", "component": "Switch", "label": "Remind me the night before", "value": {"@path": "/remind"}},
  {"id": "sync", "component": "Switch", "label": "Share with Sam", "description": "They can see the list but not change it.", "value": false}
]"#,
        example_data: r#"{"remind": true}"#,
        checkable: true,
    },
    KitSpec {
        name: "Select",
        group: Group::Inputs,
        purpose: "Pick one option from a list that opens under a button.",
        props: "options [{label, value}]; value (the chosen value, a string or {\"@path\"}); label; placeholder (shown before a pick)",
        also: &["Native Select"],
        example: r#"[
  {"id": "root", "component": "Select", "label": "Seat", "placeholder": "Choose a seat",
   "options": [{"label": "Window", "value": "window"}, {"label": "Aisle", "value": "aisle"}, {"label": "Middle", "value": "middle"}],
   "value": {"@path": "/seat"}}
]"#,
        example_data: r#"{"seat": "aisle"}"#,
        checkable: true,
    },
    KitSpec {
        name: "Combobox",
        group: Group::Inputs,
        purpose: "Type to search a list and pick one option, or several with multiple.",
        props: "options [{label, value}]; value (list of chosen values or {\"@path\"}); multiple (default false); label; placeholder",
        also: &["Autocomplete"],
        example: r#"[
  {"id": "root", "component": "Combobox", "label": "Cities", "placeholder": "Search cities", "multiple": true,
   "options": [{"label": "Lisbon", "value": "lis"}, {"label": "Porto", "value": "opo"}, {"label": "Madrid", "value": "mad"}, {"label": "Osaka", "value": "osa"}],
   "value": {"@path": "/cities"}}
]"#,
        example_data: r#"{"cities": ["lis", "mad"]}"#,
        checkable: true,
    },
    KitSpec {
        name: "RadioGroup",
        group: Group::Inputs,
        purpose: "Pick one of a few options, all shown at once.",
        props: "options [{label, value}]; value (a string or {\"@path\"}); label; direction vertical|horizontal (default vertical)",
        also: &["Radio Group"],
        example: r#"[
  {"id": "root", "component": "RadioGroup", "label": "Pace",
   "options": [{"label": "Relaxed", "value": "relaxed"}, {"label": "Balanced", "value": "balanced"}, {"label": "Packed", "value": "packed"}],
   "value": {"@path": "/pace"}}
]"#,
        example_data: r#"{"pace": "balanced"}"#,
        checkable: true,
    },
    KitSpec {
        name: "ToggleGroup",
        group: Group::Inputs,
        purpose: "A row of joined buttons that stay pressed: one at a time, or several with multiple.",
        props: "options [{label, value}]; value (list of pressed values or {\"@path\"}); multiple (default false); label",
        also: &["Toggle Button Group", "Toggle Group", "Segmented control"],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["view", "days"]},
  {"id": "view", "component": "ToggleGroup", "label": "View",
   "options": [{"label": "Day", "value": "day"}, {"label": "Week", "value": "week"}, {"label": "Month", "value": "month"}],
   "value": {"@path": "/view"}},
  {"id": "days", "component": "ToggleGroup", "label": "Days", "multiple": true,
   "options": [{"label": "Mon", "value": "mon"}, {"label": "Tue", "value": "tue"}, {"label": "Wed", "value": "wed"}, {"label": "Thu", "value": "thu"}, {"label": "Fri", "value": "fri"}],
   "value": {"@path": "/days"}}
]"#,
        example_data: r#"{"view": ["week"], "days": ["mon", "wed"]}"#,
        checkable: true,
    },
    KitSpec {
        name: "Toggle",
        group: Group::Inputs,
        purpose: "One button that stays pressed or not, like Bold.",
        props: "label; value (boolean or {\"@path\"}); icon (optional icon name, drawn before the label)",
        also: &["Toggle Button"],
        example: r#"[
  {"id": "root", "component": "Row", "children": ["fav", "pin"]},
  {"id": "fav", "component": "Toggle", "label": "Favourite", "icon": "star", "value": {"@path": "/fav"}},
  {"id": "pin", "component": "Toggle", "label": "Pinned", "value": false}
]"#,
        example_data: r#"{"fav": true}"#,
        checkable: true,
    },
    KitSpec {
        name: "ButtonGroup",
        group: Group::Inputs,
        purpose: "Buttons drawn joined in one row, for related actions.",
        props: "children (ids of Buttons, in order)",
        also: &["Button Group"],
        example: r#"[
  {"id": "root", "component": "ButtonGroup", "children": ["prev", "today", "next"]},
  {"id": "prev", "component": "Button", "child": "prev_t", "action": {"event": {"name": "previousWeek"}}},
  {"id": "prev_t", "component": "Text", "text": "Previous"},
  {"id": "today", "component": "Button", "child": "today_t", "action": {"event": {"name": "thisWeek"}}},
  {"id": "today_t", "component": "Text", "text": "Today"},
  {"id": "next", "component": "Button", "child": "next_t", "action": {"event": {"name": "nextWeek"}}},
  {"id": "next_t", "component": "Text", "text": "Next"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "RangeSlider",
        group: Group::Inputs,
        purpose: "Pick a range between two handles, like a price band.",
        props: "max; low and high (numbers or {\"@path\"}); min (default 0); steps; label",
        also: &["Range Slider"],
        example: r#"[
  {"id": "root", "component": "RangeSlider", "label": "Budget per night (EUR)", "min": 0, "max": 400, "steps": 40,
   "low": {"@path": "/low"}, "high": {"@path": "/high"}}
]"#,
        example_data: r#"{"low": 80, "high": 180}"#,
        checkable: true,
    },
    KitSpec {
        name: "NumberField",
        group: Group::Inputs,
        purpose: "A number the user types or steps with minus and plus buttons.",
        props: "label; value (number or {\"@path\"}); min; max; step (default 1)",
        also: &["Number Input"],
        example: r#"[
  {"id": "root", "component": "NumberField", "label": "Guests", "min": 1, "max": 12, "value": {"@path": "/guests"}}
]"#,
        example_data: r#"{"guests": 2}"#,
        checkable: true,
    },
    KitSpec {
        name: "Rating",
        group: Group::Inputs,
        purpose: "A row of stars to give or show a score.",
        props: "value (number or {\"@path\"}); max (stars, default 5, at most 10); label; readOnly (default false)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["mine", "avg"]},
  {"id": "mine", "component": "Rating", "label": "Your rating", "value": {"@path": "/mine"}},
  {"id": "avg", "component": "Rating", "label": "Average", "readOnly": true, "value": 4}
]"#,
        example_data: r#"{"mine": 3}"#,
        checkable: true,
    },
    KitSpec {
        name: "Typography",
        group: Group::DataDisplay,
        purpose: "Text in a named style: headings h1 to h6, lead, small, muted, overline, quotes and inline code.",
        props: "text; variant h1|h2|h3|h4|h5|h6|subtitle|lead|body|small|muted|caption|overline|blockquote|code (default body)",
        also: &["Heading"],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["over", "h", "lead", "q"]},
  {"id": "over", "component": "Typography", "variant": "overline", "text": "Day 2"},
  {"id": "h", "component": "Typography", "variant": "h2", "text": "Sintra and the coast"},
  {"id": "lead", "component": "Typography", "variant": "lead", "text": "An early train, two palaces and sunset at Cabo da Roca."},
  {"id": "q", "component": "Typography", "variant": "blockquote", "text": "Book Pena Palace for 9:30; it fills by ten."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Badge",
        group: Group::DataDisplay,
        purpose: "A small label for a status or count.",
        props: "text; tone neutral|accent|subtle|success|warning|danger (default neutral)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Row", "children": ["a", "b", "c"]},
  {"id": "a", "component": "Badge", "text": "Booked", "tone": "success"},
  {"id": "b", "component": "Badge", "text": "2 left", "tone": "warning"},
  {"id": "c", "component": "Badge", "text": {"@path": "/count"}}
]"#,
        example_data: r#"{"count": "12 stops"}"#,
        checkable: false,
    },
    KitSpec {
        name: "Chip",
        group: Group::DataDisplay,
        purpose: "A compact tag that can be pressed or removed.",
        props: "label; icon (optional icon name); tone (as Badge); action (optional, like a Button's: sent when pressed); removeAction (optional event: shows a remove button)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Row", "children": ["a", "b"]},
  {"id": "a", "component": "Chip", "label": "Vegetarian", "icon": "check", "tone": "accent", "action": {"event": {"name": "toggleDiet"}}},
  {"id": "b", "component": "Chip", "label": "Lisbon", "removeAction": {"event": {"name": "removeCity", "context": {"city": "lis"}}}}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Avatar",
        group: Group::DataDisplay,
        purpose: "A round picture of a person, or their initials when there's no picture.",
        props: "name (initials come from it, and it names the picture); image (optional path relative to the note's folder); size small|medium|large",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Row", "align": "center", "children": ["a", "b", "who"]},
  {"id": "a", "component": "Avatar", "name": "Ada Moreno"},
  {"id": "b", "component": "Avatar", "name": "Sam Lee", "size": "small"},
  {"id": "who", "component": "Text", "text": "Ada and Sam are going"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Kbd",
        group: Group::DataDisplay,
        purpose: "A keyboard shortcut, drawn as keys.",
        props: "keys (1 to 6 key names, like [\"⌘\", \"K\"])",
        also: &["Keyboard key"],
        example: r#"[
  {"id": "root", "component": "Row", "align": "center", "children": ["t", "k"]},
  {"id": "t", "component": "Text", "text": "Ask from the line with"},
  {"id": "k", "component": "Kbd", "keys": ["⌘", "Return"]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Alert",
        group: Group::Feedback,
        purpose: "A coloured box that calls out something important.",
        props: "text; title (optional); tone info|success|warning|danger|neutral (default info)",
        also: &["Callout"],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["a", "b"]},
  {"id": "a", "component": "Alert", "tone": "warning", "title": "Strike on Thursday", "text": "Lisbon metro runs a reduced service until 11:00."},
  {"id": "b", "component": "Alert", "tone": "success", "text": "All three nights are booked."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Progress",
        group: Group::Feedback,
        purpose: "How far along something is, as a bar or a ring.",
        props: "value (0 to 100, or {\"@path\"}; leave it out for a bar that moves while the end is unknown); label; variant linear|circular",
        also: &["Linear Progress", "Circular Progress"],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["bar", "ring"]},
  {"id": "bar", "component": "Progress", "label": "Packed", "value": {"@path": "/packed"}},
  {"id": "ring", "component": "Progress", "label": "Budget used", "variant": "circular", "value": 64}
]"#,
        example_data: r#"{"packed": 40}"#,
        checkable: false,
    },
    KitSpec {
        name: "Spinner",
        group: Group::Feedback,
        purpose: "A small turning wheel while something loads.",
        props: "label (read to screen readers and shown beside it); size small|medium|large",
        also: &["Loader"],
        example: r#"[
  {"id": "root", "component": "Spinner", "label": "Checking trains"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Skeleton",
        group: Group::Feedback,
        purpose: "Grey placeholder shapes where content is still coming.",
        props: "shape text|rect|circle (default text); lines (text only, 1 to 12, default 3); width and height in points (optional)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Row", "children": ["pic", "lines"]},
  {"id": "pic", "component": "Skeleton", "shape": "circle", "width": 40},
  {"id": "lines", "component": "Skeleton", "lines": 2, "weight": 1}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Tooltip",
        group: Group::Overlays,
        purpose: "A short hint under its child while the pointer is over it or focus is on it.",
        props: "child (the component it explains); text (one line of at most 200 characters)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Row", "children": ["tip"]},
  {"id": "tip", "component": "Tooltip", "text": "Free cancellation until 48 hours before", "child": "b"},
  {"id": "b", "component": "Badge", "text": "Flexible", "tone": "success"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Link",
        group: Group::Navigation,
        purpose: "Underlined text that opens a web or mail address. The user sees the address first.",
        props: "text; url (http, https or mailto, or {\"@path\"}; a host with non-ASCII letters goes in its xn-- form)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Link", "text": "Pena Palace tickets", "url": "https://www.parquesdesintra.pt"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "CodeBlock",
        group: Group::DataDisplay,
        purpose: "Code or other fixed-width text in a box, with a Copy button.",
        props: "code (or {\"@path\"}; at most 20000 characters, no control characters but tab and line feed, no hidden characters); language (optional short name shown in the corner)",
        also: &["Code Block"],
        example: r#"[
  {"id": "root", "component": "CodeBlock", "language": "sh", "code": "brew install --cask mindmirror\nmindmirror --version"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Accordion",
        group: Group::Layout,
        purpose: "Titled sections that open and close, one at a time or several.",
        props: "items [{title, child}] (1 to 24); multiple (default false); open (indexes open at first, like [0])",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Accordion", "open": [0], "items": [
    {"title": "Getting there", "child": "a"},
    {"title": "Where to stay", "child": "b"},
    {"title": "What to pack", "child": "c"}
  ]},
  {"id": "a", "component": "Text", "text": "Train from Santa Apolónia, 40 minutes."},
  {"id": "b", "component": "Text", "text": "Two guesthouses near the old town."},
  {"id": "c", "component": "Text", "text": "Comfortable shoes and a light jacket."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Collapsible",
        group: Group::Layout,
        purpose: "One section the user can show or hide.",
        props: "title; child; open (default false)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Collapsible", "title": "Show the full timetable", "child": "t"},
  {"id": "t", "component": "Text", "text": "08:11, 08:41, 09:11, then every 20 minutes until 23:01."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Tabs",
        group: Group::Layout,
        purpose: "Several views in one place, one shown at a time under a row of tabs.",
        props: "tabs [{title, child}] (1 to 24); selected (index shown first, default 0)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Tabs", "tabs": [
    {"title": "Itinerary", "child": "it"},
    {"title": "Budget", "child": "bu"}
  ]},
  {"id": "it", "component": "Text", "text": "Day 1: Alfama. Day 2: Sintra. Day 3: Belém."},
  {"id": "bu", "component": "Text", "text": "About 420 EUR each, rooms included."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Grid",
        group: Group::Layout,
        purpose: "Children laid out in equal columns that wrap into rows.",
        props: "children (ids, or a template {componentId, path}); columns (1 to 12, default 2); gap (points, default 12)",
        also: &["Image List", "Masonry"],
        example: r#"[
  {"id": "root", "component": "Grid", "columns": 3, "children": ["a", "b", "c", "d"]},
  {"id": "a", "component": "Card", "child": "at"}, {"id": "at", "component": "Text", "text": "Alfama"},
  {"id": "b", "component": "Card", "child": "bt"}, {"id": "bt", "component": "Text", "text": "Belém"},
  {"id": "c", "component": "Card", "child": "ct"}, {"id": "ct", "component": "Text", "text": "Sintra"},
  {"id": "d", "component": "Card", "child": "dt"}, {"id": "dt", "component": "Text", "text": "Cascais"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Box",
        group: Group::Layout,
        purpose: "A plain container with padding, an optional fill, border and corner radius.",
        props: "child; padding (0 to 64, default 12); fill none|subtle|raised; border (default false); radius (0 to 32, default 10)",
        also: &["Paper", "Surface"],
        example: r#"[
  {"id": "root", "component": "Box", "fill": "subtle", "border": true, "child": "t"},
  {"id": "t", "component": "Text", "text": "Checked in: room 204, breakfast 7 to 10."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Container",
        group: Group::Layout,
        purpose: "Keeps its child to a comfortable reading width.",
        props: "child; maxWidth small|medium|large (420, 560 or 720 points; default medium); center (default true)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Container", "maxWidth": "small", "child": "t"},
  {"id": "t", "component": "Text", "text": "A short note that reads better in a narrower column, the way a letter would."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "AspectRatio",
        group: Group::Layout,
        purpose: "Gives its child a fixed shape, like 16:9 for a picture.",
        props: "child; ratio (width over height, 0.1 to 10: 1.78 for 16:9, 1 for square)",
        also: &["Aspect Ratio"],
        example: r#"[
  {"id": "root", "component": "AspectRatio", "ratio": 1.78, "child": "b"},
  {"id": "b", "component": "Box", "fill": "subtle", "child": "t"},
  {"id": "t", "component": "Text", "text": "16:9"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "ScrollArea",
        group: Group::Layout,
        purpose: "A box of fixed height whose content scrolls.",
        props: "child; height (points, 40 to 1200, default 240)",
        also: &["Scroll Area"],
        example: r#"[
  {"id": "root", "component": "ScrollArea", "height": 120, "child": "l"},
  {"id": "l", "component": "List", "children": {"componentId": "row", "path": "/stops"}},
  {"id": "row", "component": "Text", "text": {"@path": "name"}}
]"#,
        example_data: r#"{"stops": [{"name": "Rossio"}, {"name": "Chiado"}, {"name": "Bairro Alto"}, {"name": "Príncipe Real"}, {"name": "Estrela"}, {"name": "Campo de Ourique"}, {"name": "Belém"}]}"#,
        checkable: false,
    },
    KitSpec {
        name: "Resizable",
        group: Group::Layout,
        purpose: "Two panes side by side, or one above the other, with a handle the user drags to resize them.",
        props: "start and end (the two panes' ids); direction horizontal|vertical; split (start's share at first, 0.1 to 0.9, default 0.5); height (points, default 240)",
        also: &["Split pane"],
        example: r#"[
  {"id": "root", "component": "Resizable", "split": 0.4, "height": 140, "start": "l", "end": "r"},
  {"id": "l", "component": "Text", "text": "Places"},
  {"id": "r", "component": "Text", "text": "Details for the place you pick"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "AppBar",
        group: Group::Layout,
        purpose: "A title bar across the top of your surface, with actions on the right.",
        props: "title; subtitle (optional); actions (up to 6 ids, usually Buttons)",
        also: &["Toolbar", "App Bar"],
        example: r#"[
  {"id": "root", "component": "AppBar", "title": "Lisbon trip", "subtitle": "14 to 17 December", "actions": ["share"]},
  {"id": "share", "component": "Button", "child": "share_t", "action": {"event": {"name": "share"}}},
  {"id": "share_t", "component": "Text", "text": "Share"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Empty",
        group: Group::Layout,
        purpose: "A friendly placeholder for when there's nothing to show yet.",
        props: "title; text (optional); icon (optional icon name); action (optional id, usually a Button)",
        also: &["Empty state"],
        example: r#"[
  {"id": "root", "component": "Empty", "icon": "search", "title": "No trains match", "text": "Try a later time or another day.", "action": "again"},
  {"id": "again", "component": "Button", "child": "again_t", "action": {"event": {"name": "searchAgain"}}},
  {"id": "again_t", "component": "Text", "text": "Search again"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Breadcrumbs",
        group: Group::Navigation,
        purpose: "The trail of places above where the user is; the last item is the current one.",
        props: "items [{label, value}] (outermost first); action (optional event, sent when the user picks an earlier item, with its value)",
        also: &["Breadcrumb"],
        example: r#"[
  {"id": "root", "component": "Breadcrumbs", "action": {"event": {"name": "goTo"}}, "items": [
    {"label": "Trips", "value": "trips"}, {"label": "Portugal", "value": "pt"}, {"label": "Lisbon", "value": "lis"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Pagination",
        group: Group::Navigation,
        purpose: "Page numbers with previous and next, for long results split into pages.",
        props: "count (pages, or {\"@path\"}); value (current page from 1, usually {\"@path\"}: mindmirror updates it); action (optional event sent with the new page as value)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Pagination", "count": 12, "value": {"@path": "/page"}, "action": {"event": {"name": "showPage"}}}
]"#,
        example_data: r#"{"page": 4}"#,
        checkable: false,
    },
    KitSpec {
        name: "Stepper",
        group: Group::Navigation,
        purpose: "Numbered steps of a process, showing which are done and which is current.",
        props: "steps [{label, description}] (1 to 12); active (index of the current step, from 0, or {\"@path\"}); orientation horizontal|vertical",
        also: &["Steps"],
        example: r#"[
  {"id": "root", "component": "Stepper", "active": {"@path": "/step"}, "steps": [
    {"label": "Dates"}, {"label": "Rooms", "description": "Pick two"}, {"label": "Pay"}]}
]"#,
        example_data: r#"{"step": 1}"#,
        checkable: false,
    },
    KitSpec {
        name: "BottomNavigation",
        group: Group::Navigation,
        purpose: "A bar of 2 to 6 icon buttons for switching between top-level views.",
        props: "items [{label, value, icon}]; value (the current item's value, usually {\"@path\"}: mindmirror updates it); action (optional event, with the value)",
        also: &["Bottom Navigation", "Tab bar"],
        example: r#"[
  {"id": "root", "component": "BottomNavigation", "value": {"@path": "/view"}, "items": [
    {"label": "Today", "value": "today", "icon": "event"},
    {"label": "Places", "value": "places", "icon": "locationOn"},
    {"label": "Saved", "value": "saved", "icon": "favorite"}]}
]"#,
        example_data: r#"{"view": "today"}"#,
        checkable: false,
    },
    KitSpec {
        name: "NavigationMenu",
        group: Group::Navigation,
        purpose: "A row of links, where an item with items of its own opens a small panel of them.",
        props: "items [{label, value, items?: [{label, value}]}]; action (optional event, with the picked value)",
        also: &["Navigation Menu"],
        example: r#"[
  {"id": "root", "component": "NavigationMenu", "action": {"event": {"name": "open"}}, "items": [
    {"label": "Overview", "value": "overview"},
    {"label": "Days", "value": "days", "items": [{"label": "Day 1", "value": "d1"}, {"label": "Day 2", "value": "d2"}]},
    {"label": "Bookings", "value": "bookings"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Sidebar",
        group: Group::Navigation,
        purpose: "A list of places down the left, in titled sections, beside a page.",
        props: "sections [{title?, items: [{label, value, icon?}]}]; value (current item, usually {\"@path\"}: mindmirror updates it); action (optional event, with the value); child (optional id of the page beside it)",
        also: &["Drawer (permanent)"],
        example: r#"[
  {"id": "root", "component": "Sidebar", "value": {"@path": "/at"}, "child": "page", "sections": [
    {"title": "Trip", "items": [{"label": "Plan", "value": "plan", "icon": "event"}, {"label": "Bookings", "value": "bookings", "icon": "payment"}]},
    {"title": "People", "items": [{"label": "Travellers", "value": "people", "icon": "person"}]}]},
  {"id": "page", "component": "Text", "text": {"@path": "/at"}}
]"#,
        example_data: r#"{"at": "plan"}"#,
        checkable: false,
    },
    KitSpec {
        name: "Menu",
        group: Group::Overlays,
        purpose: "A button that opens a list of actions inside your surface; picking one sends your action.",
        props: "label; icon (optional); items [{label, value, icon?, shortcut?, danger?, disabled?} or {\"separator\": true}]; action (event, required)",
        also: &["Dropdown Menu"],
        example: r#"[
  {"id": "root", "component": "Menu", "label": "Trip", "icon": "moreHoriz", "action": {"event": {"name": "tripMenu"}}, "items": [
    {"label": "Duplicate", "value": "duplicate", "icon": "add"},
    {"label": "Share", "value": "share", "icon": "share", "shortcut": "⌘S"},
    {"separator": true},
    {"label": "Delete trip", "value": "delete", "icon": "delete", "danger": true}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "ContextMenu",
        group: Group::Overlays,
        purpose: "Actions that open inside your surface on a right-click (or Control-click) on its child.",
        props: "child; items (as Menu); action (event, required)",
        also: &["Context Menu"],
        example: r#"[
  {"id": "root", "component": "ContextMenu", "child": "card", "action": {"event": {"name": "cardMenu"}}, "items": [
    {"label": "Move to day 2", "value": "move"}, {"label": "Remove", "value": "remove", "danger": true}]},
  {"id": "card", "component": "Card", "child": "t"},
  {"id": "t", "component": "Text", "text": "Pena Palace, 9:30 (right-click for options)"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Menubar",
        group: Group::Overlays,
        purpose: "A row of menus, like an app's File and Edit menus, inside your surface.",
        props: "menus [{label, items (as Menu)}] (1 to 8); action (event, required; item values must differ across menus)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Menubar", "action": {"event": {"name": "menu"}}, "menus": [
    {"label": "Trip", "items": [{"label": "New day", "value": "newDay", "shortcut": "⌘N"}, {"label": "Export", "value": "export"}]},
    {"label": "View", "items": [{"label": "Map", "value": "map"}, {"label": "List", "value": "list"}]}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Command",
        group: Group::Navigation,
        purpose: "A search box over a list of commands, filtered as the user types, grouped under headings.",
        props: "items [{label, value, group?, icon?, shortcut?}]; placeholder; action (event, required, with the picked value)",
        also: &["Command palette", "Combobox (command)"],
        example: r#"[
  {"id": "root", "component": "Command", "placeholder": "Type a command", "action": {"event": {"name": "run"}}, "items": [
    {"label": "Add a day", "value": "addDay", "group": "Trip", "icon": "add"},
    {"label": "Find a restaurant", "value": "food", "group": "Trip", "icon": "search"},
    {"label": "Export as PDF", "value": "export", "group": "Trip", "icon": "download", "shortcut": "⌘E"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "SpeedDial",
        group: Group::Navigation,
        purpose: "A round button that fans out a few related actions when pressed.",
        props: "label; icon (optional, default add); items [{label, value, icon}] (1 to 8); action (event, required, with the value)",
        also: &["Speed Dial"],
        example: r#"[
  {"id": "root", "component": "SpeedDial", "label": "Add", "action": {"event": {"name": "add"}}, "items": [
    {"label": "Place", "value": "place", "icon": "locationOn"},
    {"label": "Note", "value": "note", "icon": "edit"},
    {"label": "Photo", "value": "photo", "icon": "photo"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Fab",
        group: Group::Navigation,
        purpose: "A round, raised button for the one main action, set at the end of its row.",
        props: "label (read to screen readers, and shown when extended); icon; action (like a Button's); extended (default false)",
        also: &["Floating Action Button"],
        example: r#"[
  {"id": "root", "component": "Fab", "label": "New trip", "icon": "add", "extended": true, "action": {"event": {"name": "newTrip"}}}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Dialog",
        group: Group::Overlays,
        purpose: "A button that opens a titled panel with content and buttons, inside your surface and marked as yours.",
        props: "trigger (the button's label); title; description (optional); child (optional content); actions (up to 4 ids, usually Buttons); open (optional boolean or {\"@path\"}: bind it to open the dialog yourself; mindmirror writes false when the user closes it)",
        also: &["Modal"],
        example: r#"[
  {"id": "root", "component": "Dialog", "trigger": "Edit stay", "title": "Edit your stay", "description": "Changes go to the hotel when you save.",
   "child": "nights", "actions": ["save"], "open": {"@path": "/editing"}},
  {"id": "nights", "component": "NumberField", "label": "Nights", "min": 1, "max": 14, "value": {"@path": "/nights"}},
  {"id": "save", "component": "Button", "variant": "primary", "child": "save_t", "action": {"event": {"name": "saveStay", "context": {"nights": {"@path": "/nights"}}}}},
  {"id": "save_t", "component": "Text", "text": "Save"}
]"#,
        example_data: r#"{"editing": false, "nights": 3}"#,
        checkable: false,
    },
    KitSpec {
        name: "AlertDialog",
        group: Group::Overlays,
        purpose: "A button that asks the user to confirm before your action is sent, inside your surface.",
        props: "trigger; title; description; confirm (button label, default Continue); cancel (default Cancel); tone neutral|danger; action (event, sent only if the user confirms); open (optional boolean or {\"@path\"})",
        also: &["Alert Dialog", "Confirm dialog"],
        example: r#"[
  {"id": "root", "component": "AlertDialog", "trigger": "Cancel booking", "title": "Cancel the Alfama guesthouse?",
   "description": "The host keeps the first night's payment.", "confirm": "Cancel booking", "cancel": "Keep it", "tone": "danger",
   "action": {"event": {"name": "cancelBooking", "context": {"id": "alfama-3"}}}}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Popover",
        group: Group::Overlays,
        purpose: "A button that opens a small panel of content under it, inside your surface.",
        props: "trigger (the button's label); child (the content)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Popover", "trigger": "Opening hours", "child": "hours"},
  {"id": "hours", "component": "Text", "text": "Daily 9:30 to 18:30, last entry 17:45."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "HoverCard",
        group: Group::Overlays,
        purpose: "A richer preview that shows under its child while the pointer is over it or focus is in it.",
        props: "child (what the user points at); card (what shows)",
        also: &["Hover Card"],
        example: r#"[
  {"id": "root", "component": "HoverCard", "child": "who", "card": "bio"},
  {"id": "who", "component": "Link", "text": "Ana, your guide", "url": "https://example.com/ana"},
  {"id": "bio", "component": "Text", "text": "Born in Alfama, guiding for twelve years."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Sheet",
        group: Group::Overlays,
        purpose: "A button that opens a titled panel for a longer task, inside your surface and marked as yours.",
        props: "trigger; title; description (optional); child; side bottom|right|left (default bottom); open (optional boolean or {\"@path\"})",
        also: &["Drawer"],
        example: r#"[
  {"id": "root", "component": "Sheet", "trigger": "Filters", "title": "Filter places", "side": "right", "child": "f"},
  {"id": "f", "component": "Column", "children": ["open_now", "price"]},
  {"id": "open_now", "component": "Switch", "label": "Open now", "value": {"@path": "/openNow"}},
  {"id": "price", "component": "ToggleGroup", "label": "Price", "multiple": true, "value": {"@path": "/price"},
   "options": [{"label": "€", "value": "1"}, {"label": "€€", "value": "2"}, {"label": "€€€", "value": "3"}]}
]"#,
        example_data: r#"{"openNow": true, "price": ["1", "2"]}"#,
        checkable: false,
    },
    KitSpec {
        name: "Toast",
        group: Group::Feedback,
        purpose: "A short message, marked as yours, with an optional action like Undo; it stays until closed.",
        props: "message; title (optional); tone neutral|info|success|warning|danger; action (optional event) with actionLabel; open (optional boolean or {\"@path\"}: set it true again to show it again)",
        also: &["Snackbar", "Sonner"],
        example: r#"[
  {"id": "root", "component": "Toast", "tone": "success", "message": "Moved Pena Palace to day 2.", "actionLabel": "Undo",
   "action": {"event": {"name": "undoMove"}}, "open": {"@path": "/toast"}}
]"#,
        example_data: r#"{"toast": true}"#,
        checkable: false,
    },
    KitSpec {
        name: "Backdrop",
        group: Group::Feedback,
        purpose: "Dims its child and shows a spinner over it while open is true, so the user waits for you.",
        props: "child; open (boolean or {\"@path\"}); label (optional, said by screen readers and shown under the spinner)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Backdrop", "open": {"@path": "/busy"}, "label": "Finding rooms", "child": "list"},
  {"id": "list", "component": "Text", "text": "Three rooms so far."}
]"#,
        example_data: r#"{"busy": true}"#,
        checkable: false,
    },
    KitSpec {
        name: "Chart",
        group: Group::Data,
        purpose: "A bar, line, area, pie, donut or radial chart of rows of data; bind data to keep it live.",
        props: "kind bar|line|area|pie|donut|radial (default bar); label (what it shows, also its caption); data (array of row objects, or {\"@path\"}; 1 to 100 rows, 1 to 8 for pie, donut and radial, whose values are 0 or more); x (the field naming each row); series (fields to draw: one for bar, pie, donut and radial, up to 4 for line and area); horizontal (bar only); height (80 to 400 points; the circle's size for pie, donut and radial, up to 240)",
        also: &[
            "BarChart",
            "LineChart",
            "AreaChart",
            "PieChart",
            "Donut chart",
            "Radial chart",
            "Charts",
        ],
        example: r#"[
  {"id": "root", "component": "Chart", "kind": "bar", "label": "Rain by month (mm)", "x": "month", "series": ["rain"],
   "data": {"@path": "/rain"}}
]"#,
        example_data: r#"{"rain": [{"month": "Mar", "rain": 70}, {"month": "Apr", "rain": 50}, {"month": "May", "rain": 30}, {"month": "Jun", "rain": 10}]}"#,
        checkable: false,
    },
    KitSpec {
        name: "Gauge",
        group: Group::Data,
        purpose: "A dial showing one value between a low and a high end, like a score or how full something is.",
        props: "label (what it measures); value (a number, or {\"@path\"}); min, max (the ends, from -1e12 to 1e12, default 0 and 100); valueText (up to 40 characters shown in the middle, like \"72%\"); size (80 to 240 points, smaller in a narrow card)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Gauge", "label": "Trip budget used", "value": {"@path": "/used"}, "max": 100,
   "valueText": "72%"}
]"#,
        example_data: r#"{"used": 72}"#,
        checkable: false,
    },
    KitSpec {
        name: "Sparkline",
        group: Group::Data,
        purpose: "A small chart with no axes, for a trend beside other words.",
        props: "label (what it shows, read aloud with its first, last, lowest and highest values); data (2 to 100 numbers, or {\"@path\"}); kind line|bar (default line); height (24 to 80 points)",
        also: &["SparkLineChart"],
        example: r#"[
  {"id": "root", "component": "Row", "align": "center", "children": ["name", "trend"]},
  {"id": "name", "component": "Text", "text": "Lisbon flights, last 7 days"},
  {"id": "trend", "component": "Sparkline", "label": "Lowest fare each day (EUR)", "data": {"@path": "/fares"}, "weight": 1}
]"#,
        example_data: r#"{"fares": [212, 198, 205, 190, 176, 181, 169]}"#,
        checkable: false,
    },
    KitSpec {
        name: "DescriptionList",
        group: Group::Data,
        purpose: "Terms and their details, like the facts of a booking.",
        props: "items [{term, detail}] (1 to 50; each a string or {\"@path\"}); inline (terms beside details, default true)",
        also: &["Descriptions", "Data list"],
        example: r#"[
  {"id": "root", "component": "DescriptionList", "items": [
    {"term": "Check-in", "detail": "Fri 14 Mar, from 15:00"},
    {"term": "Nights", "detail": {"@path": "/nights"}},
    {"term": "Room", "detail": "Double, garden view"}]}
]"#,
        example_data: r#"{"nights": "3"}"#,
        checkable: false,
    },
    KitSpec {
        name: "Timeline",
        group: Group::Data,
        purpose: "Events in order down a line, each with a title, an optional time and a note.",
        props: "items [{title, time (optional), description (optional), tone neutral|info|success|warning|danger}] (1 to 50)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Timeline", "items": [
    {"title": "Booked the flight", "time": "Mon", "tone": "success"},
    {"title": "Hotel confirms the room", "time": "Wed", "description": "They said by noon."},
    {"title": "Leave for Lisbon", "time": "Fri 07:40"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Carousel",
        group: Group::Data,
        purpose: "Slides shown one at a time, with Previous and Next buttons and a dot for each slide.",
        props: "children (2 to 20 component ids, one per slide); label (optional, what the slides are)",
        also: &["Swiper"],
        example: r#"[
  {"id": "root", "component": "Carousel", "label": "Hotels", "children": ["h1", "h2", "h3"]},
  {"id": "h1", "component": "Text", "text": "Casa do Largo, €140 a night"},
  {"id": "h2", "component": "Text", "text": "Hotel Lis, €115 a night"},
  {"id": "h3", "component": "Text", "text": "Quinta Verde, €180 a night"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "TreeView",
        group: Group::Data,
        purpose: "Nested items the user opens and closes, like folders; picking one sends your event with its value.",
        props: "items [{label, value, children (optional, the same shape)}] (up to 200 in all, 4 levels deep, values unique); open (values open at first); action (optional event; picking sends it with the value)",
        also: &["Tree View", "SimpleTreeView"],
        example: r#"[
  {"id": "root", "component": "TreeView", "open": ["lisbon"], "action": {"event": {"name": "openPlace"}}, "items": [
    {"label": "Lisbon", "value": "lisbon", "children": [
      {"label": "Alfama", "value": "alfama"}, {"label": "Belém", "value": "belem"}]},
    {"label": "Sintra", "value": "sintra"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Calendar",
        group: Group::Data,
        purpose: "A month of days to pick one date, or a first and last date, right in the card.",
        props: "value (single: \"YYYY-MM-DD\" or \"\"; range: {\"start\", \"end\"} or null; or {\"@path\"}); mode single|range (default single); min and max (YYYY-MM-DD); month (YYYY-MM shown while nothing is picked); weekStart monday|sunday (default monday); label",
        also: &["DateCalendar", "DateRangeCalendar", "Date Picker"],
        example: r#"[
  {"id": "root", "component": "Calendar", "label": "Your nights in Lisbon", "mode": "range", "min": "2026-03-01", "value": {"@path": "/stay"}}
]"#,
        example_data: r#"{"stay": {"start": "2026-03-13", "end": "2026-03-16"}}"#,
        checkable: true,
    },
    KitSpec {
        name: "ColorPicker",
        group: Group::Inputs,
        purpose: "Pick a colour from a square and a hue strip, a typed hex code or suggested swatches.",
        props: "value (#rrggbb or {\"@path\"}); swatches (up to 12 #rrggbb codes); label",
        also: &["Color Picker"],
        example: r##"[
  {"id": "root", "component": "ColorPicker", "label": "Tag colour", "value": {"@path": "/tag"}, "swatches": ["#e5484d", "#30a46c", "#0090ff"]}
]"##,
        example_data: r##"{"tag": "#30a46c"}"##,
        checkable: true,
    },
    KitSpec {
        name: "TransferList",
        group: Group::Inputs,
        purpose: "Two lists side by side; the user marks items and moves them to the chosen side.",
        props: "options [{label, value}] (up to 200, values unique); value (the chosen values, or {\"@path\"}); titles [left, right] (default Available, Chosen); label",
        also: &["Transfer List"],
        example: r#"[
  {"id": "root", "component": "TransferList", "label": "Sights for day 2", "titles": ["Ideas", "Day 2"], "value": {"@path": "/day2"}, "options": [
    {"label": "Pena Palace", "value": "pena"}, {"label": "Moorish Castle", "value": "castle"},
    {"label": "Quinta da Regaleira", "value": "regaleira"}, {"label": "Cabo da Roca", "value": "roca"}]}
]"#,
        example_data: r#"{"day2": ["pena"]}"#,
        checkable: true,
    },
    KitSpec {
        name: "Message",
        group: Group::Agent,
        purpose: "One message of a conversation you're quoting, in a bubble labelled as shown by you.",
        props: "text (up to 4000 characters, line breaks kept) or child (a component drawn in the bubble); from (not mindmirror); align start|end (default start); time",
        also: &["Bubble", "Message Scroller"],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["q", "a"]},
  {"id": "q", "component": "Message", "from": "Sam", "time": "09:41", "text": "Can we push the Lisbon trip a week?"},
  {"id": "a", "component": "Message", "align": "end", "from": "You", "time": "09:43", "text": "Yes, the 20th works for me."}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Marker",
        group: Group::Agent,
        purpose: "A short note between other parts: what's happening now, something done, or a labelled divider.",
        props: "text (one line); icon; variant plain|border|separator (default plain); busy (default false; shows a spinner and is read out as a status)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["day", "run", "done"]},
  {"id": "day", "component": "Marker", "variant": "separator", "text": "Today"},
  {"id": "run", "component": "Marker", "busy": true, "text": "Checking train times"},
  {"id": "done", "component": "Marker", "variant": "border", "icon": "check", "text": "Compared 4 hotels"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Trace",
        group: Group::Agent,
        purpose: "Your steps, each with a status, labelled as yours; a step with detail opens.",
        props: "steps [{title, description (one line, like a count or time), status done|running|pending|error (default done), icon, detail (up to 4000 characters, shown when opened)}] (1 to 50); label",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Trace", "label": "What I did", "steps": [
    {"title": "Read your notes on Lisbon", "description": "3 notes", "icon": "search"},
    {"title": "Compared hotels near Alfama", "description": "4 hotels", "detail": "Casa do Largo was the only one under €150 with a lift."},
    {"title": "Checking trains to Sintra", "status": "running"}]}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Attachment",
        group: Group::Agent,
        purpose: "A file you mean, shown by name, kind and size; pressing it sends your event.",
        props: "name (one line); kind file|image|pdf|sheet|code|audio|video (default file); size (like \"2.4 MB\"); action (optional event; pressing sends it with the name)",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["a", "b"]},
  {"id": "a", "component": "Attachment", "name": "Lisbon-itinerary.pdf", "kind": "pdf", "size": "180 KB", "action": {"event": {"name": "openFile"}}},
  {"id": "b", "component": "Attachment", "name": "Hotels.csv", "kind": "sheet", "size": "4 KB"}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Questionnaire",
        group: Group::Agent,
        purpose: "A few questions one at a time, with choices or a typed answer, then Submit sends your event with every answer.",
        props: "questions [{name (letters, digits, - or _), prompt, description, choices [{label, value}] (up to 12), multiple, required, freeform (a typed answer; the only kind without choices)}] (1 to 20, names unique); value (an object the user's answers are written into as they go, often {\"@path\"}; it starts empty, and what you put there isn't shown or sent); action (event sent on Submit with the answers); submitLabel",
        also: &[],
        example: r#"[
  {"id": "root", "component": "Questionnaire", "value": {"@path": "/answers"}, "action": {"event": {"name": "planTrip"}}, "questions": [
    {"name": "pace", "prompt": "How full should each day be?", "required": true, "choices": [
      {"label": "Relaxed", "value": "relaxed"}, {"label": "Packed", "value": "packed"}]},
    {"name": "likes", "prompt": "What do you want to see?", "multiple": true, "choices": [
      {"label": "Food", "value": "food"}, {"label": "Museums", "value": "museums"}, {"label": "Views", "value": "views"}]},
    {"name": "other", "prompt": "Anything else?", "freeform": true}]}
]"#,
        example_data: r#"{"answers": {}}"#,
        checkable: false,
    },
    KitSpec {
        name: "Item",
        group: Group::Layout,
        purpose: "A row with an icon, a title and a line under it, and up to three buttons at its end.",
        props: "title (one line); description (one line); icon; actions (up to 3 component ids, usually Buttons) or action (an event sent when the row is pressed), not both; variant plain|outline",
        also: &["List Item"],
        example: r#"[
  {"id": "root", "component": "Column", "children": ["hotel", "train"]},
  {"id": "hotel", "component": "Item", "variant": "outline", "icon": "home", "title": "Casa do Largo", "description": "Alfama, €140 a night", "actions": ["book"]},
  {"id": "book", "component": "Button", "child": "book_label", "action": {"event": {"name": "book", "context": {"hotel": "largo"}}}},
  {"id": "book_label", "component": "Text", "text": "Book"},
  {"id": "train", "component": "Item", "icon": "event", "title": "Train to Sintra", "description": "Fri 09:10 from Rossio", "action": {"event": {"name": "openTrain"}}}
]"#,
        example_data: "{}",
        checkable: false,
    },
    KitSpec {
        name: "Field",
        group: Group::Inputs,
        purpose: "A label and a hint above one input, with a mark when it's required.",
        props: "label (one line); child (the input's id); description (a hint under the label); required (default false)",
        also: &["Form Control", "Label"],
        example: r#"[
  {"id": "root", "component": "Field", "label": "Arrival", "description": "As on your ticket.", "required": true, "child": "when"},
  {"id": "when", "component": "DateTimeInput", "label": "Arrival date", "enableDate": true, "value": {"@path": "/arrive"}}
]"#,
        example_data: r#"{"arrive": "2026-03-13"}"#,
        checkable: false,
    },
    KitSpec {
        name: "InputGroup",
        group: Group::Inputs,
        purpose: "Words or icons fixed at the start or end of one input, like a currency or a unit.",
        props: "child (the input's id); start and end (one line each); startIcon and endIcon (icon names); at least one of them",
        also: &["Input Adornment"],
        example: r#"[
  {"id": "root", "component": "InputGroup", "start": "€", "end": "a night", "child": "budget"},
  {"id": "budget", "component": "TextField", "label": "Budget", "variant": "number", "value": {"@path": "/budget"}}
]"#,
        example_data: r#"{"budget": "150"}"#,
        checkable: false,
    },
];

/// The spec for kit component `name`.
pub fn spec(name: &str) -> Option<&'static KitSpec> {
    KIT.iter().find(|s| s.name == name)
}

/// Names of every kit component, in catalog order.
pub fn names() -> Vec<&'static str> {
    KIT.iter().map(|s| s.name).collect()
}
