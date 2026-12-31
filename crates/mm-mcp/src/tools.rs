//! The four tools, what agents read about them, and the checks on their arguments.

use std::ops::Range;

use mm_ui::catalog::{BASIC_COMPONENTS, ICON_NAMES, MINDMIRROR_COMPONENTS, NOT_IN_V1};
use mm_ui::kit::{Group, KIT};
use mm_ui::table::{MAX_DRAWN_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_ROWS};
use mm_ui::{Limits, MINDMIRROR_CATALOG_ID, Slot};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const UI_SHOW: &str = "ui_show";
pub const UI_REMOVE: &str = "ui_remove";
pub const NOTE_READ: &str = "note_read";
pub const NOTE_PROPOSE_EDIT: &str = "note_propose_edit";

/// Every tool, in the order `tools/list` shows them.
pub const TOOL_NAMES: [&str; 4] = [UI_SHOW, UI_REMOVE, NOTE_READ, NOTE_PROPOSE_EDIT];

/// The guided-UI rule every agent session gets: in the first prompt (mm-app sends it), in this
/// server's `instructions`, and at the top of the `ui_show` description, so an agent that skips
/// one still reads another. When the user asks for UI, the answer is the UI and nothing else.
pub const UI_GUIDE: &str = "Building UI in mindmirror: when the user asks you to make or show \
something (a card, form, checklist, tracker, picker, table, chart, board), build it with \
mindmirror's ui_show tool and write no text at all: no intro before it and no summary after it. \
mindmirror shows what you build in a preview where the user inserts it into the note, and hides \
any text you write. Make each separate thing its own surface (its own createSurface), so the user \
can insert them one at a time. When the user hands you a card to change, change that card with \
its own surfaceId instead of making a new one. Answer in text only when the user asks a question or ui_show \
fails. After the user presses a button on your card, update the card with ui_show and write \
nothing unless they asked something.";

/// Largest `old_text` or `new_text` in one proposed edit.
pub const MAX_EDIT_BYTES: usize = 256 * 1024;

/// A small, complete `ui_show` call, shown to agents in the tool description. A test checks it
/// parses and applies.
pub const UI_SHOW_EXAMPLE: &str = r#"{"messages": [{"version": "1.0", "createSurface": {"surfaceId": "packing", "components": [
  {"id": "root", "component": "Column", "children": ["title", "socks", "go"]},
  {"id": "title", "component": "Text", "text": "Packing list"},
  {"id": "socks", "component": "CheckBox", "label": "Socks", "value": {"@path": "/socks"}},
  {"id": "go", "component": "Button", "child": "go_label", "variant": "primary", "action": {"event": {"name": "done", "context": {"socks": {"@path": "/socks"}}}}},
  {"id": "go_label", "component": "Text", "text": "Done"}
], "dataModel": {"socks": false}}}]}"#;

/// How much of a tool's description Claude Code gives the agent, in UTF-16 units: it cuts off the
/// rest without a word. What a card can't do without comes before this.
pub const READ_FIRST: usize = 2048;

/// The smallest `ui_show` call with a value in it, at the start of the tool description, where
/// every agent reads it. A test checks it parses and applies.
const UI_SHOW_SHORT_EXAMPLE: &str = r#"{"messages":[{"version":"1.0","createSurface":{"surfaceId":"packing","components":[{"id":"root","component":"Column","children":["title","socks"]},{"id":"title","component":"Text","text":"Packing list"},{"id":"socks","component":"CheckBox","label":"Socks","value":{"@path":"/socks"}}],"dataModel":{"socks":false}}}]}"#;

/// A `ui_show` call drawing a table bound to the data model, shown to agents in the tool
/// description. A test checks it parses and applies.
pub const UI_SHOW_TABLE_EXAMPLE: &str = r#"{"messages": [{"version": "1.0", "createSurface": {"surfaceId": "expenses", "components": [
  {"id": "root", "component": "Table", "columns": [{"key": "date", "title": "Date"}, {"key": "what", "title": "Description"}, {"key": "amount", "title": "Amount", "align": "end"}],
   "rows": {"@path": "/rows"}, "caption": "December"}
], "dataModel": {"rows": [{"date": "Dec 23", "what": "Groceries", "amount": "€42.10"}]}}}]}"#;

/// A Canvas with a script: a bar chart whose bars light up under the pointer and report the
/// clicked bar. Shown to agents; a test checks it parses, applies and draws.
pub const CANVAS_EXAMPLE: &str = r#"{"messages": [{"version": "1.0", "createSurface": {"surfaceId": "sales", "components": [
  {"id": "root", "component": "Canvas", "height": 200, "label": "Sales by month",
   "state": {"bars": [3, 5, 2, 6], "hot": -1},
   "script": "function render(s, z) { const w = z.width / s.bars.length; let out = `<svg xmlns='http://www.w3.org/2000/svg' width='${z.width}' height='${z.height}'>`; s.bars.forEach((v, i) => { const h = v * 28; out += `<rect x='${i * w + 8}' y='${z.height - h}' width='${w - 16}' height='${h}' rx='6' fill='${i === s.hot ? '#e0a100' : '#8a8a8e'}'/>`; }); return out + '</svg>'; }\nfunction onEvent(s, e) { const i = e.x === undefined ? -1 : Math.floor(e.x / (e.width / s.bars.length)); if (e.type === 'move') { s.hot = i; return s; } if (e.type === 'leave') { s.hot = -1; return s; } if (e.type === 'up') send('pickedBar', {index: i}); }"}
]}}]}"#;

/// One line per component: its name and its main properties.
const COMPONENT_GUIDE: &[(&str, &str)] = &[
    (
        "Text",
        "text; variant body|caption (shadcn/ui's Label; Typography below has more styles)",
    ),
    (
        "Row",
        "children (ids, or a template {componentId, path}); justify; align",
    ),
    (
        "Column",
        "same as Row, stacked (Row and Column are MUI's Stack)",
    ),
    ("Card", "child"),
    (
        "Divider",
        "axis horizontal|vertical (shadcn/ui's Separator)",
    ),
    (
        "Icon",
        "name (an icon name below, or {svgPath}) (MUI's Icons)",
    ),
    (
        "Button",
        "child: a Text or an Icon, or a Row or Column of Text, Typography, Badge, Icon and Divider (up to 8 parts each, 4 levels deep and 200 characters in all; no Images or other components); action {event: {name, context}} or {functionCall: {\"@call\": \"openUrl\", args: {url}}}; variant default|primary|borderless",
    ),
    ("CheckBox", "label; value (boolean or {\"@path\"})"),
    (
        "ChoicePicker",
        "options [{label, value}]; value (list of chosen values); variant mutuallyExclusive|multipleSelection; displayStyle checkbox|chips; label",
    ),
    (
        "TextField",
        "label; value; placeholder; variant shortText|longText|number (MUI's Text Field and Textarea Autosize; shadcn/ui's Input and Textarea). There are no masked fields: never ask for a password, a code or another secret in a card",
    ),
    ("Slider", "max; value; min (default 0); steps; label"),
    (
        "DateTimeInput",
        "value; enableDate; enableTime; min; max; label",
    ),
    (
        "List",
        "children; direction vertical|horizontal; align (for a conversation, a Column of Messages, in a ScrollArea when it's long: shadcn/ui's Message Scroller)",
    ),
    (
        "Image",
        "url: a path relative to the note's folder (no web or file URLs); fit; variant",
    ),
    (
        "Board",
        "mindmirror's own, only as the root of a wholeNote surface. Draws the note itself as a board: each heading is a column and each top-level list item under it a card. \
columns [{key, title, cards: [{key, text}]}] (optional) is the layout you want. It only reorders: mindmirror moves the note's own items (matched by text) into the note's own headings \
in your order, as one step the user can undo, and never writes your text into the note. Headings and items the note doesn't have are offered to the user, who can add them. \
At most 24 columns, 300 cards in one, 80 characters in a title and 300 in a card; a larger layout is ignored. Leave columns out to show the note as it is. \
action {event: {name, context}} (optional): each change the user makes (moveCard, addCard, editCard, checkCard, addColumn, renameColumn, undoArrange, useLayout) \
comes back to you with the board as it is now; it's already in the note",
    ),
    (
        "Table",
        "mindmirror's own: rows of values under column headings, drawn as a real table. Use it for anything tabular (expenses, comparisons, schedules), never Markdown pipe text in a Text. \
columns [{key, title, align start|center|end (optional; numbers line up at the end by default), width (optional: percent of the table, 1 to 100)}]; \
columns without a width fit their content, so set one only when asked; the user can drag a column's edge, which writes the widths, so keep the ones you find; \
rows: an array of rows, each an object keyed by column key or an array of cells in column order, or a binding {\"@path\"} to such an array in the data model \
(use updateDataModel to add rows); a cell is a string, number, boolean or null; caption (optional, a quiet line under it)",
    ),
    (
        "Canvas",
        "mindmirror's own, in any slot, for anything the other components can't build: charts, diagrams, games, custom widgets. \
height (40 to 1200 points, default 240; the width fills the slot); label (what it shows, for VoiceOver); and svg, script or both. \
svg: an SVG document (a literal or {\"@path\"} you update with updateDataModel). Give the root <svg> width and height, or a viewBox; \
images inside it must be data: URLs, nothing loads from files or the web; <text> uses the app's fonts. \
script: JavaScript (at most 64 KB) that makes it interactive. Define render(state, size) returning the SVG string, where size is {width, height, dark}, \
and optionally onEvent(state, event) returning the new state (or undefined to keep it). Events: {type: \"down\"|\"up\"|\"move\", x, y, button} in canvas points, \
{type: \"leave\"}, and {type: \"key\", key, shift, alt, cmd} while the canvas has focus, each with the canvas's width and height (key like the web's: \"a\", \"Enter\", \"ArrowLeft\"). \
It redraws after every event. To animate (falling snow, a game loop, a clock), define onFrame(state, frame) returning the new state: it's called about 60 times a second with {dt, t, width, height} (dt and t in milliseconds) while the canvas is on screen; return the same state (or undefined) when nothing moves and frames stop until the next event. Keep time in state and step it in onFrame rather than reading Date.now() in render, which is only called when something changed. Keep state small (16 KB as JSON): many particles, sprites or snowflakes go in the script's own global variables, made once at load, with only a clock or a few numbers in state. An animation whose frames keep taking over 25 ms stops, and the user can restart it. state (optional) is the first state, any JSON up to 16 KB. Call send(name, data) inside onEvent while handling a down, up or key \
to send {name, context: {data}} back to you as a new prompt, once per click or key; sends at other times are dropped. \
The script has the JavaScript language only: no network, files, timers, DOM or modules (onFrame is the only clock). Each call gets 50 ms and the script 32 MB; \
one that runs over stops, and the canvas shows why. Match the note's look: draw on a transparent background and use size.dark to pick text colours",
    ),
];

fn component_lines() -> String {
    COMPONENT_GUIDE
        .iter()
        .map(|(name, props)| format!("- {name}: {props}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The kit's components, grouped, one line each, from their specs in mm-ui.
fn kit_lines() -> String {
    let mut out: Vec<String> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for s in KIT {
        if !groups.contains(&s.group) {
            groups.push(s.group);
        }
    }
    for g in groups {
        out.push(format!("{}:", g.title()));
        for s in KIT.iter().filter(|s| s.group == g) {
            out.push(format!("- {}", s.guide_line()));
        }
    }
    out.join("\n")
}

/// The `ui_show` description. An agent may read only its first [`READ_FIRST`] characters, so it
/// starts with what a card needs: the main rule, an example and every component's name. The
/// guided-UI rule, the catalog and its rules follow.
pub fn ui_show_description() -> String {
    format!(
        "Show UI in the user's note. When the user asks you to make or show something, call this \
and write no text around it. Send A2UI v1.0 messages; mindmirror draws them with native \
components. The components are a flat list and the one with id \"root\" is drawn:\n\
{UI_SHOW_SHORT_EXAMPLE}\n\
Components: {}. For anything else (a drawing, a small game) use a Canvas: an SVG, with a script \
if you like.\n\
A rejected call says what each component takes: fix it and send it all again. The mindmirror-ui \
skill has the full reference, and so does the rest of this.\n\
\n\
{UI_GUIDE}\n\
\n\
{}",
        catalog_components().join(", "),
        ui_reference()
    )
}

/// How to call `ui_show` and every component, icon and limit, generated from mm-ui's catalog so
/// it never drifts from what the app accepts. The tool description and the installed skill
/// ([`crate::skill`]) both carry it.
pub fn ui_reference() -> String {
    let l = Limits::V1;
    format!(
        "Arguments: {{\"messages\": [A2UI messages], \"slot\": \"inline\"|\"margin\"|\"wholeNote\"}} (slot is optional).\n\
\n\
Slots: inline (default) is shown to the user in a preview, and goes into the note under their line when they insert it; margin is a narrow \
column beside the note for things that stay while they write; wholeNote takes the place of the \
page (one per note), for views like a board. The user can switch back to the text at any time.\n\
\n\
Rules:\n\
- Start with createSurface {{surfaceId, components, dataModel}}. Its catalog is \"{MINDMIRROR_CATALOG_ID}\" when you name none. \
A surface can also set its slot in createSurface.metadata.extensions.mindmirror.slot.\n\
- Components are a flat list with ids (letters, digits and _, starting with a letter or _). The component with id \"root\" is drawn; others are placed by naming their ids as children. \
Each component has one parent; no loops.\n\
- Bind values to the data model with {{\"@path\": \"/json/pointer\"}}. Use updateDataModel {{surfaceId, path, value}} to change data.\n\
- You can change and remove only the surfaces you made, and change a card the user hands you: \
its JSON comes with the request, and updateComponents or updateDataModel with its surfaceId changes it where it is in the note.\n\
- Button presses come back to you as a new prompt, and only when the user clicks. openUrl works as a Button's or Fab's action \
and as a Link's address, and the user sees the address first.\n\
- For rows and columns of data, use a Table component. Don't put Markdown tables (| a | b |) in Text: they show as pipes.\n\
- Limits: {} components per surface, {} levels deep, {} KB per call, {} surfaces per note across all agents; \
a Table has at most {MAX_TABLE_COLUMNS} columns and can send at most {MAX_TABLE_ROWS} rows in \"rows\". \
Rows bound to the data model can be more, but each table draws at most {MAX_TABLE_ROWS} and a card's tables draw at most {MAX_DRAWN_CELLS} cells between them; \
the rest are counted under the table, not drawn.\n\
- Not in v1: {}, and any function other than the basic catalog's.\n\
\n\
Components (property: meaning):\n\
{}\n\
\n\
More components (mindmirror's kit; build real UI with them, the way you would with MUI or shadcn/ui). \
Inputs bind their value with {{\"@path\"}} like the ones above and take @checks; options are [{{label, value}}]. \
Lists that open (Select, Combobox) open in place inside your surface.\n\
{}\n\
\n\
Icon names: {}.\n\
\n\
If a call is rejected, the error lists each problem with a JSON Pointer into what you sent; nothing in a rejected call is \
applied, so fix it and send the whole call again.\n\
\n\
Example:\n{UI_SHOW_EXAMPLE}\n\
\n\
A table:\n{UI_SHOW_TABLE_EXAMPLE}\n\
\n\
Canvas example:\n{CANVAS_EXAMPLE}",
        l.max_components_per_surface,
        l.max_depth,
        l.max_payload_bytes / 1024,
        l.max_surfaces_per_note,
        NOT_IN_V1.join(", "),
        component_lines(),
        kit_lines(),
        ICON_NAMES.join(", "),
    )
}

/// The `_meta` key that tells Claude Code to load a tool with the session ([`tool_list`]).
pub const ALWAYS_LOAD: &str = "anthropic/alwaysLoad";

/// The `tools/list` entries.
///
/// Claude Code leaves an MCP server's tools out of the prompt and has the agent look each one up
/// first (its `ToolSearch`): one more round trip to the model before every session's first card.
/// [`ALWAYS_LOAD`] in a tool's `_meta` puts it in the prompt from the start. Other agents ignore
/// it.
pub fn tool_list() -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": UI_SHOW,
            "title": "Show UI in the note",
            "description": ui_show_description(),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "messages": {
                        "type": "array",
                        "description": "A2UI v1.0 messages, applied in order, all or nothing.",
                        "items": {"type": "object"},
                        "minItems": 1
                    },
                    "slot": {
                        "type": "string",
                        "enum": Slot::NAMES,
                        "description": "Where new surfaces go when they don't say. Defaults to inline."
                    }
                },
                "required": ["messages"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        }),
        json!({
            "name": UI_REMOVE,
            "title": "Remove UI from the note",
            "description": "Remove a surface you showed with ui_show. You can remove only your own surfaces. \
        Removing one that is already gone does nothing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "surfaceId": {"type": "string", "description": "The surface to remove."}
                },
                "required": ["surfaceId"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        }),
        json!({
            "name": NOTE_READ,
            "title": "Read the note",
            "description": "Read the note the user is asking from, as Markdown, including text they haven't saved yet. \
        Returns the note's id, title, text, and a version to pass to note_propose_edit.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }),
        json!({
            "name": NOTE_PROPOSE_EDIT,
            "title": "Propose an edit to the note",
            "description": "Propose replacing text in the note. The user sees it as a diff over their text, and nothing \
        changes until they press Keep; they may discard it. old_text must appear exactly once in the note \
        as note_read returns it (include surrounding words to make it unique); use an empty old_text only \
        to fill an empty note. Pass the version from note_read so a proposal on text the user has changed \
        since is refused instead of shown wrong.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "old_text": {"type": "string", "description": "Exact text in the note to replace."},
                    "new_text": {"type": "string", "description": "The text to put in its place."},
                    "version": {"type": "string", "description": "The version note_read returned."},
                    "summary": {"type": "string", "description": "A few words on what the edit does, shown with the diff."}
                },
                "required": ["old_text", "new_text"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        }),
    ];
    for t in &mut tools {
        t["_meta"] = json!({ALWAYS_LOAD: true});
    }
    tools
}

/// An edit an agent proposes. The app shows it as a diff and applies it only on Keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedEdit {
    pub old_text: String,
    pub new_text: String,
    /// The note version the agent read, if it passed one.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

/// Longest summary kept; longer ones are refused so the diff card stays small.
pub const MAX_SUMMARY_CHARS: usize = 200;

impl ProposedEdit {
    /// Reads `note_propose_edit` arguments.
    pub fn parse(args: &Value) -> Result<ProposedEdit, String> {
        let edit: ProposedEdit = serde_json::from_value(args.clone()).map_err(|e| {
            format!(
                "note_propose_edit takes {{\"old_text\": string, \"new_text\": string, \"version\"?: string, \"summary\"?: string}}: {e}."
            )
        })?;
        if edit.old_text.len() > MAX_EDIT_BYTES || edit.new_text.len() > MAX_EDIT_BYTES {
            return Err(format!(
                "old_text and new_text can each be at most {} KB. Propose smaller edits.",
                MAX_EDIT_BYTES / 1024
            ));
        }
        if edit.old_text == edit.new_text {
            return Err("new_text is the same as old_text, so there is nothing to propose.".into());
        }
        if let Some(s) = &edit.summary
            && (s.chars().count() > MAX_SUMMARY_CHARS || s.chars().any(char::is_control))
        {
            return Err(format!(
                "summary must be one line of at most {MAX_SUMMARY_CHARS} characters."
            ));
        }
        Ok(edit)
    }

    /// Where `old_text` sits in `note`, by the rule agents are told: exactly one match, or an
    /// empty `old_text` in an empty note. The app calls this on the note as it is now.
    pub fn locate(&self, note: &str) -> Result<Range<usize>, String> {
        if self.old_text.is_empty() {
            return if note.is_empty() {
                Ok(0..0)
            } else {
                Err("old_text is empty, which works only for an empty note. Quote the text to replace.".into())
            };
        }
        let mut found = note.match_indices(&self.old_text);
        let Some((start, _)) = found.next() else {
            return Err(
                "old_text isn't in the note. Read it again with note_read and quote it exactly."
                    .into(),
            );
        };
        let more = found.count();
        if more > 0 {
            return Err(format!(
                "old_text appears {} times in the note. Include more of the surrounding text so it matches once.",
                more + 1
            ));
        }
        Ok(start..start + self.old_text.len())
    }
}

/// `note_read` takes no arguments; an empty object or none at all.
pub fn check_no_args(args: &Value) -> Result<(), String> {
    match args {
        Value::Null => Ok(()),
        Value::Object(m) if m.is_empty() => Ok(()),
        _ => Err("note_read takes no arguments.".into()),
    }
}

/// Every component the catalog accepts is described. Used by tests.
pub fn described_components() -> Vec<&'static str> {
    COMPONENT_GUIDE
        .iter()
        .map(|(n, _)| *n)
        .chain(KIT.iter().map(|s| s.name))
        .collect()
}

/// The catalog's components, by name.
pub fn catalog_components() -> Vec<&'static str> {
    let mut v: Vec<&str> = BASIC_COMPONENTS.to_vec();
    v.extend_from_slice(MINDMIRROR_COMPONENTS);
    v.extend(mm_ui::kit::names());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use mm_ui::{AgentId, NoteSurfaces, parse_ui_show};

    #[test]
    fn the_description_names_every_catalog_component_and_limit() {
        let mut described = described_components();
        described.sort();
        let mut catalog = catalog_components();
        catalog.sort();
        assert_eq!(described, catalog, "the guide lists exactly the catalog");
        let d = ui_show_description();
        assert!(
            d.contains(UI_GUIDE) && d.contains(&ui_reference()),
            "the rule, then the generated reference"
        );
        for name in catalog_components() {
            assert!(d.contains(&format!("- {name}:")), "{name} described");
        }
        for needle in [
            "200 components",
            "12 levels",
            "256 KB",
            "4 surfaces",
            "inline",
            "margin",
            "wholeNote",
        ] {
            assert!(d.contains(needle), "{needle} in the description");
        }
        for later in NOT_IN_V1 {
            assert!(d.contains(later));
        }
    }

    #[test]
    fn an_agent_that_reads_only_the_start_of_the_description_can_still_make_a_card() {
        let whole: Vec<u16> = ui_show_description().encode_utf16().collect();
        let start = String::from_utf16_lossy(&whole[..READ_FIRST]);
        assert!(start.contains("call this and write no text around it"));
        assert!(start.contains(UI_SHOW_SHORT_EXAMPLE));
        let (_, names) = start.split_once("\nComponents: ").expect("the names");
        let (names, after) = names.split_once(". ").expect("all of them, not cut off");
        let mut names: Vec<&str> = names.split(", ").collect();
        names.sort_unstable();
        let mut catalog = catalog_components();
        catalog.sort();
        assert_eq!(names, catalog, "every component, by name");
        assert!(after.contains("A rejected call says"), "{after}");
    }

    #[test]
    fn the_examples_parse_and_apply() {
        for example in [UI_SHOW_SHORT_EXAMPLE, UI_SHOW_EXAMPLE] {
            let v: Value = serde_json::from_str(example).unwrap();
            let payload = parse_ui_show(&v, &Limits::V1).unwrap();
            let mut note = NoteSurfaces::new(Limits::V1);
            note.apply(&AgentId::new("a"), &payload).unwrap();
            assert!(note.get("packing").is_some());
        }
    }

    #[test]
    fn the_table_example_parses_and_applies() {
        assert!(ui_show_description().contains(UI_SHOW_TABLE_EXAMPLE));
        let v: Value = serde_json::from_str(UI_SHOW_TABLE_EXAMPLE).unwrap();
        let payload = parse_ui_show(&v, &Limits::V1).unwrap();
        let mut note = NoteSurfaces::new(Limits::V1);
        note.apply(&AgentId::new("a"), &payload).unwrap();
        let s = note.get("expenses").unwrap();
        assert_eq!(s.component("root").unwrap().type_name(), "Table");
    }

    #[test]
    fn the_description_steers_agents_off_pipe_tables() {
        let d = ui_show_description();
        assert!(d.contains("- Table:"));
        assert!(d.contains("use a Table component"));
        assert!(d.contains(&format!("at most {MAX_TABLE_COLUMNS} columns")));
    }

    #[test]
    fn the_canvas_example_parses_applies_and_its_script_runs() {
        let v: Value = serde_json::from_str(CANVAS_EXAMPLE).unwrap();
        let payload = parse_ui_show(&v, &Limits::V1).unwrap();
        let mut note = NoteSurfaces::new(Limits::V1);
        note.apply(&AgentId::new("a"), &payload).unwrap();
        let surface = note.get("sales").unwrap();
        let Some(mm_ui::Kind::Canvas(c)) = surface.component("root").map(|c| &c.kind) else {
            panic!("a canvas");
        };
        let script = c.script.as_deref().unwrap();
        let mut p = mm_sandbox::Program::new(script, c.state.as_ref(), Default::default()).unwrap();
        let svg = p.render([400.0, 200.0], false).unwrap();
        assert_eq!(svg.matches("<rect").count(), 4);
        let up = mm_sandbox::CanvasEvent::Up {
            x: 150.0,
            y: 10.0,
            button: 0,
        };
        let sent = p.event(&up, [400.0, 200.0]).unwrap().unwrap();
        assert_eq!(sent.name, "pickedBar");
        assert_eq!(sent.data, json!({"index": 1}));
        assert!(ui_show_description().contains("Canvas example"));
    }

    #[test]
    fn tools_list_has_the_four_tools_with_object_schemas() {
        let tools = tool_list();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, TOOL_NAMES);
        for t in &tools {
            assert_eq!(t["inputSchema"]["type"], "object");
            assert!(t["description"].as_str().is_some_and(|d| !d.is_empty()));
        }
    }

    #[test]
    fn every_tool_is_loaded_with_the_session() {
        for t in tool_list() {
            assert_eq!(t["_meta"][ALWAYS_LOAD], true, "{}", t["name"]);
        }
    }

    fn edit(old: &str, new: &str) -> ProposedEdit {
        ProposedEdit {
            old_text: old.into(),
            new_text: new.into(),
            version: None,
            summary: None,
        }
    }

    #[test]
    fn edits_match_exactly_once() {
        assert_eq!(edit("cat", "dog").locate("a cat sat"), Ok(2..5));
        assert!(
            edit("cat", "dog")
                .locate("a cow")
                .unwrap_err()
                .contains("isn't in")
        );
        assert!(
            edit("a", "b")
                .locate("a a a")
                .unwrap_err()
                .contains("3 times")
        );
        assert_eq!(edit("", "hello").locate(""), Ok(0..0));
        assert!(edit("", "hello").locate("text").is_err());
    }

    #[test]
    fn edit_arguments_are_checked() {
        let ok = ProposedEdit::parse(&json!({"old_text": "a", "new_text": "b", "version": "3"}))
            .unwrap();
        assert_eq!(ok.version.as_deref(), Some("3"));
        for bad in [
            json!({"old_text": "a"}),
            json!({"old_text": 1, "new_text": "b"}),
            json!({"old_text": "a", "new_text": "b", "path": "/etc/passwd"}),
            json!({"old_text": "same", "new_text": "same"}),
            json!({"old_text": "a", "new_text": "b", "summary": "line\nbreak"}),
            json!({"old_text": "a", "new_text": "x".repeat(MAX_EDIT_BYTES + 1)}),
            json!("not an object"),
        ] {
            assert!(ProposedEdit::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn note_read_takes_nothing() {
        assert!(check_no_args(&Value::Null).is_ok());
        assert!(check_no_args(&json!({})).is_ok());
        assert!(check_no_args(&json!({"note": "other"})).is_err());
    }
}
