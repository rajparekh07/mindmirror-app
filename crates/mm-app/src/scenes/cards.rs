//! The `cards*`, `canvas*` and `card-edit*` scenes: an agent's cards added as `ui_show` would
//! add them. A packing card inline in the answer, one in the margin, both kept in the note; an
//! expenses table; two cards waiting in the preview; a Canvas drawn by its script (a forecast
//! chart, falling snow); and a kept coin changed where it is. The scripts are in `canvas/`.

use mm_acp::StopReason;

use super::asks::{ask_here, asked, text};
use crate::State;
use crate::ask::{Asks, FromAgent, NullLink};
use crate::notes::Notes;

const CARD_TEXT: &str = "Here's a list you can tick off as you pack.";

/// An inline packing card, as an agent would show it with `ui_show`.
const PACKING: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "packing", "components": [
  {"id": "root", "component": "Card", "child": "col"},
  {"id": "col", "component": "Column", "children": ["title", "jacket", "umbrella", "shoes", "layer", "row"]},
  {"id": "title", "component": "Text", "text": "Packing for Lisbon"},
  {"id": "jacket", "component": "CheckBox", "label": "Light rain jacket", "value": {"@path": "/jacket"}},
  {"id": "umbrella", "component": "CheckBox", "label": "Small umbrella", "value": {"@path": "/umbrella"}},
  {"id": "shoes", "component": "CheckBox", "label": "Shoes with grip", "value": {"@path": "/shoes"}},
  {"id": "layer", "component": "CheckBox", "label": "Warm layer for the evenings", "value": {"@path": "/layer"}},
  {"id": "row", "component": "Row", "children": ["done", "count"], "align": "center"},
  {"id": "done", "component": "Button", "child": "done_label", "variant": "primary",
   "action": {"event": {"name": "packed", "context": {"jacket": {"@path": "/jacket"}}}}},
  {"id": "done_label", "component": "Text", "text": "Done packing"},
  {"id": "count", "component": "Text", "variant": "caption", "text": "Fits in a cabin bag"}
], "dataModel": {"jacket": true, "umbrella": false, "shoes": true, "layer": false}}}"#;

/// A margin card that stays beside the note.
const OPEN_POINTS: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "open-points",
  "metadata": {"extensions": {"mindmirror": {"slot": "margin"}}}, "components": [
  {"id": "root", "component": "Column", "children": ["title", "transfer", "museum", "days"]},
  {"id": "title", "component": "Text", "text": "Open points"},
  {"id": "transfer", "component": "CheckBox", "label": "Book the airport transfer", "value": false},
  {"id": "museum", "component": "CheckBox", "label": "Check the tile museum's hours", "value": true},
  {"id": "days", "component": "Text", "variant": "caption", "text": "3 days in Lisbon"}
]}}"#;

/// The trip note answered with text and an expenses table.
pub(super) fn tabled(s: &mut State) -> String {
    show_cards(s, "Here are this week's expenses.", &[EXPENSES])
}

/// The trip note answered with text and a packing card, and with `margin` a margin card too.
pub(super) fn carded(s: &mut State, margin: bool) -> String {
    let mut cards = vec![PACKING];
    if margin {
        cards.push(OPEN_POINTS);
    }
    show_cards(s, CARD_TEXT, &cards)
}

/// The trip note answered with `answer` and `cards`.
fn show_cards(s: &mut State, answer: &str, cards: &[&str]) -> String {
    let id = asked(s);
    text(s, &id, answer);
    let thread = s
        .asks
        .answers
        .get(&id)
        .map(|a| a.thread)
        .unwrap_or_default();
    let owner = crate::agent_ui::agent_of(thread);
    for card in cards {
        let shown = mm_ui::parse_text(card, &mm_ui::Limits::V1)
            .map_err(|e| e.to_string())
            .and_then(|p| {
                s.notes
                    .open_mut()
                    .ui
                    .show(&owner, &id, &p)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = shown {
            eprintln!("scene card: {e}");
        }
    }
    s.asks.mark_ui(&id);
    s.asks.receive(FromAgent::Done {
        ask: id.clone(),
        stop: StopReason::EndTurn,
    });
    id
}

/// An expenses table card, as an agent would show it with `ui_show`.
const EXPENSES: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "expenses", "components": [
  {"id": "root", "component": "Table",
   "columns": [{"key": "date", "title": "Date"}, {"key": "what", "title": "Description"}, {"key": "amount", "title": "Amount (€)"}],
   "rows": {"@path": "/rows"}, "caption": "3 expenses in December"}
], "dataModel": {"rows": [
  {"date": "Dec 21", "what": "Groceries for the week", "amount": 42.1},
  {"date": "Dec 22", "what": "Train to Tartu and back", "amount": 18},
  {"date": "Dec 23", "what": "Lunch", "amount": 12.5}
]}}}"#;

/// Today's expense card, as Codex might build it when asked for one.
const EXPENSE: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "expense", "components": [
  {"id": "root", "component": "Card", "child": "col"},
  {"id": "col", "component": "Column", "children": ["title", "date", "what", "amount"]},
  {"id": "title", "component": "Text", "text": "Today's expense"},
  {"id": "date", "component": "Text", "text": "December 23, 2026", "variant": "caption"},
  {"id": "what", "component": "TextField", "label": "What was it for?", "value": {"@path": "/what"}},
  {"id": "amount", "component": "TextField", "label": "Amount in euros", "variant": "number", "value": {"@path": "/amount"}}
], "dataModel": {"what": "", "amount": ""}}}"#;

/// A second card from the same answer: where the expense goes.
const CATEGORY: &str = r#"{"version": "1.0", "createSurface": {"surfaceId": "category", "components": [
  {"id": "root", "component": "Card", "child": "pick"},
  {"id": "pick", "component": "ChoicePicker", "label": "Category", "displayStyle": "chips",
   "variant": "mutuallyExclusive", "value": {"@path": "/pick"},
   "options": [{"label": "Food", "value": "food"}, {"label": "Transport", "value": "transport"}, {"label": "Home", "value": "home"}]}
], "dataModel": {"pick": ["food"]}}}"#;

/// Codex asked for an expense card from a money note: two cards waiting in the preview, and
/// the run-together words it said around them hidden.
pub(super) fn expenses(s: &mut State) -> String {
    s.dark = Some(false);
    s.sidebar = false;
    s.notes = Notes::from_markdown(&["Money\n\nmake a card here for today's expense"]);
    let ed = &mut s.notes.open_mut().editor;
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    super::asks::only_codex(s);
    let id = ask_here(s);
    text(s, &id, "I'll add an expense card to this note.");
    let thread = s
        .asks
        .answers
        .get(&id)
        .map(|a| a.thread)
        .unwrap_or_default();
    let owner = crate::agent_ui::agent_of(thread);
    for card in [EXPENSE, CATEGORY] {
        let shown = mm_ui::parse_text(card, &mm_ui::Limits::V1)
            .map_err(|e| e.to_string())
            .and_then(|p| {
                s.notes
                    .open_mut()
                    .ui
                    .show(&owner, &id, &p)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = shown {
            eprintln!("scene card: {e}");
        }
        s.asks.mark_ui(&id);
    }
    text(s, &id, "Added today's expense card.");
    s.asks.receive(FromAgent::Done {
        ask: id.clone(),
        stop: StopReason::EndTurn,
    });
    id
}

/// A demo agent's forecast: a Canvas with a script, which the fixed components couldn't draw.
const FORECAST_SCRIPT: &str = include_str!("canvas/forecast.js");
/// An animating drawing: snow falling on a night street, stepped by its script's `onFrame`.
const SNOW_SCRIPT: &str = include_str!("canvas/snow.js");

/// The trip note answered with a short line and an interactive forecast chart, Sunday picked.
pub(super) fn canvased(s: &mut State) -> String {
    let day = |name: &str, high: u32, rain: u32, sky: &str, tip: &str| serde_json::json!({"name": name, "high": high, "rain": rain, "sky": sky, "tip": tip});
    let card = serde_json::json!({"version": "1.0", "createSurface": {"surfaceId": "forecast",
    "components": [{"id": "root", "component": "Canvas", "height": 260,
        "label": "Lisbon forecast, Friday to Monday",
        "script": FORECAST_SCRIPT,
        "state": {"hot": 2, "days": [
            day("Fri", 17, 20, "cloud", "A light layer is enough"),
            day("Sat", 15, 80, "rain", "Rain jacket and grippy shoes"),
            day("Sun", 19, 10, "sun", "Sunglasses for the views"),
            day("Mon", 16, 45, "cloud", "Keep the umbrella handy"),
        ]}}]}});
    show_cards(
        s,
        "Here's the weekend at a glance. Saturday looks wet, so pack for rain.",
        &[&card.to_string()],
    )
}

/// The snow scene: an animating Canvas in an answer.
pub(crate) fn snowed(s: &mut State) -> String {
    let card = serde_json::json!({"version": "1.0", "createSurface": {"surfaceId": "snow",
    "components": [{"id": "root", "component": "Canvas", "height": 280,
        "label": "Snow falling on a night street",
        "script": SNOW_SCRIPT, "state": {"t": 0, "wind": 0}}]}});
    show_cards(
        s,
        "Here's a little winter scene for your card.",
        &[&card.to_string()],
    )
}

const COIN: &str = include_str!("canvas/coin.js");
const COIN_COUNTING: &str = include_str!("canvas/coin_counting.js");

/// A note with a coin kept from an earlier answer, showing Heads. With `edited`, Codex was asked
/// from its pencil to count the flips and has changed it where it is; else the agent window is
/// open on it, that request typed.
pub(super) fn coin(s: &mut State, dark: bool, edited: bool) {
    use crate::agent_window::{AgentWindow, Target};
    crate::in_memory(s);
    s.dark = Some(dark);
    s.sidebar = false;
    let canvas = |script: &str, height: u32, state: serde_json::Value| {
        serde_json::json!({"id": "root", "component": "Canvas", "height": height,
            "label": "A coin to flip", "script": script, "state": state})
    };
    let card = serde_json::json!({"version": "1.0", "createSurface": {"surfaceId": "coin",
        "components": [canvas(COIN, 168, serde_json::json!({"side": "Heads"}))]}});
    let body = serde_json::to_string_pretty(&card).unwrap_or_default();
    s.notes = Notes::from_markdown(&[&format!(
        "Who does the dishes\n\nBest of five, no arguing.\n```a2ui\n{body}\n```\nLoser also takes the bins out."
    )]);
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    super::asks::only_codex(s);
    let note = s.notes.open_mut();
    note.ui.sync(&note.editor);
    // The user pressed Run, so the coin draws.
    note.ui.ui.run_scripts("coin");
    if !edited {
        s.agent_window = Some(AgentWindow {
            at: (520.0, 260.0),
            line_h: 0.0,
            target: Target::Card("coin".into()),
            note: s.notes.open_id(),
            command: None,
        });
        s.agent_text = rune::TextEdit::new("Count how many heads and tails");
        s.agent_text.focused = true;
        let end = s.agent_text.text.len();
        s.agent_text.set_caret(end);
        return;
    }
    s.ask_card("coin", "Count how many heads and tails");
    let Some(id) = s.asks.answers.keys().next().cloned() else {
        return;
    };
    let update = serde_json::json!({"version": "1.0", "updateComponents": {"surfaceId": "coin",
        "components": [canvas(COIN_COUNTING, 196, serde_json::json!({"side": "Heads", "heads": 1, "tails": 0}))]}});
    let changed = mm_ui::parse_text(&update.to_string(), &mm_ui::Limits::V1)
        .and_then(|p| s.notes.open_mut().ui.edit(&id, "coin", &p));
    if let Err(e) = changed {
        eprintln!("scene card: {e}");
    }
    // A changed script waits for the user's Run, and here they pressed it.
    s.notes.open_mut().ui.ui.run_scripts("coin");
    s.asks.mark_edited(&id, "coin");
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
}
/// The expense card inserted on its own; the category card still waits in the preview.
pub(super) fn inserted(s: &mut State) {
    let id = expenses(s);
    s.insert_card(&id, "expense");
}

/// The preview closed with its cards not inserted: the answer offers Show cards.
pub(super) fn preview_closed(s: &mut State) {
    let id = expenses(s);
    s.close_preview(&id);
}

/// The answer with both cards kept: they stay in the note and its margin.
pub(super) fn kept(s: &mut State) {
    let id = carded(s, true);
    crate::keep_answer(s, &id);
    let note = s.notes.open_mut();
    note.ui.sync(&note.editor);
}

/// An answer with an agent's cards, zoomed in: the block and the cards grow with the text.
pub(super) fn zoomed(s: &mut State) {
    carded(s, true);
    super::zoom_to(s, 1.5);
}
