//! A note's surfaces and what the user has done in them.

use std::collections::{HashMap, HashSet};

use rune::TextEdit;
use rune_kit::{DateFieldState, DatePickerState, DateTimeFieldState, Hsv, TimeFieldState};
use serde_json::{Map, Value};

use super::canvas::Drawn;
use crate::board::{BoardEdit, CardAt};
use crate::eval::{as_text, lookup};
use crate::{
    AgentId, Canvas, Change, Kind, Limits, Message, NoteSurfaces, Payload, Surface, UiErrors,
    pointer_tokens,
};

/// Something the user did that goes back to the agent. Only a user's press makes one.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    /// A Button with an `event` action was pressed. Send it to the agent that owns the surface
    /// as a new prompt in the same session.
    Action {
        surface_id: String,
        agent: AgentId,
        /// The pressed Button's component id.
        component_id: String,
        /// The action's `name`.
        name: String,
        /// The action's `userMessage`, worked out at the press.
        user_message: Option<String>,
        /// The action's `context`, each value worked out from the data model at the press.
        context: Map<String, Value>,
        /// The whole data model, when the surface was created with `sendDataModel`.
        data_model: Option<Value>,
    },
    /// A Button with `openUrl` was pressed. `url` is http, https or mailto, checked at the
    /// press. The app shows the address and opens it only once the user confirms.
    OpenUrl {
        surface_id: String,
        component_id: String,
        url: String,
    },
    /// The user picked "Ask {agent}…" from a ContextMenu on the agent's card: mindmirror's own
    /// follow-up, which the ContextMenu's right-click would otherwise take away. The app opens
    /// its follow-up window at `at`, the right-click's point in window points.
    FollowUp { surface_id: String, at: (f32, f32) },
    /// The user changed the whole-note Board. The app writes `edit` into the note, and sends it
    /// to the agent that owns the surface when the Board has an `action`.
    Board {
        surface_id: String,
        agent: AgentId,
        edit: BoardEdit,
    },
}

impl UiEvent {
    /// The event `name` from the component `component_id` of `surface`, for the agent that owns
    /// the surface. The data model goes with it when the surface was created with
    /// `sendDataModel`.
    pub(crate) fn action(
        surface: &Surface,
        component_id: &str,
        name: String,
        user_message: Option<String>,
        context: Map<String, Value>,
    ) -> UiEvent {
        UiEvent::Action {
            surface_id: surface.id.clone(),
            agent: surface.owner.clone(),
            component_id: component_id.to_owned(),
            name,
            user_message,
            context,
            data_model: surface.send_data_model.then(|| surface.data_model.clone()),
        }
    }
}

/// What the user is doing on a board between frames: typing a card or column name, or
/// dragging a card over a place it could land.
#[derive(Clone, Debug, Default)]
pub struct BoardDraft {
    /// The text being typed, and where it goes.
    pub editing: Option<(BoardSpot, TextEdit)>,
    /// Where a dragged card would land now: column and index.
    pub drop: Option<(usize, usize)>,
}

/// Where typed text goes on a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoardSpot {
    /// A new card at the end of this column, with the column's title when typing began.
    NewCard(usize, String),
    /// A card's new text.
    Card(CardAt),
    /// A new column at the end.
    NewColumn,
    /// A column's new title; the old one is kept to check against.
    Column(usize, String),
    /// Nowhere: the field closed while a keystroke was on its way.
    Closed,
}

/// One drawn copy of an input: its surface and its instance path (component id plus list
/// indices, like `qty@2`).
pub(crate) type InstanceKey = (String, String);

#[derive(Clone, Debug)]
pub(crate) struct Draft<T> {
    pub state: T,
    /// The data model value it writes to, when bound.
    pub target: Option<Vec<String>>,
}

/// A note's surfaces plus the user's side of them: text being typed, date fields mid-edit, values
/// of inputs that aren't bound to the data model, and events waiting to go to the agent.
#[derive(Clone, Debug, Default)]
pub struct UiState {
    pub surfaces: NoteSurfaces,
    pub(crate) events: Vec<UiEvent>,
    /// The names the app shows for card owners, like "Claude Code" for `thread:3`.
    pub(crate) agent_names: HashMap<AgentId, String>,
    /// Surfaces whose cards the user can follow up on with their agent: the app's say.
    pub(crate) follow_ups: HashSet<String>,
    pub(crate) texts: HashMap<InstanceKey, Draft<TextEdit>>,
    pub(crate) dates: HashMap<InstanceKey, Draft<DateFieldState>>,
    pub(crate) times: HashMap<InstanceKey, Draft<TimeFieldState>>,
    pub(crate) date_times: HashMap<InstanceKey, Draft<DateTimeFieldState>>,
    /// Calendars' shown month, keyboard focus and a range's first pick.
    pub(crate) calendars: HashMap<InstanceKey, Draft<DatePickerState>>,
    /// Each Questionnaire's answers as the user gave them, by question name. What it shows and
    /// what Submit sends come from here, never from the data model, which only mirrors them.
    pub(crate) answers: HashMap<InstanceKey, Map<String, Value>>,
    /// For each answer, what its question said when the user gave it (a fingerprint of the
    /// prompt, hint and choices as drawn). An answer to a question the agent has since changed doesn't count.
    pub(crate) asked: HashMap<InstanceKey, HashMap<String, String>>,
    /// Colour pickers' colour mid-drag, as hue, saturation and brightness, so a grey keeps the
    /// hue the user dragged it from. Used only while it still matches the picker's value.
    pub(crate) colors: HashMap<InstanceKey, Hsv>,
    /// Values of inputs whose value is a literal, so they still respond.
    pub(crate) locals: HashMap<InstanceKey, Value>,
    /// Inputs the user has changed; only these show their check messages.
    pub(crate) touched: HashSet<InstanceKey>,
    /// Kit components that are open right now (a Select's list, a Combobox's matches). The
    /// user's view only: never sent to the agent or saved.
    pub(crate) open: HashSet<InstanceKey>,
    /// Kit components' view-only positions (the tab shown, where a split's handle sits). Like
    /// `open`, never sent to the agent or saved.
    pub(crate) picks: HashMap<InstanceKey, f64>,
    /// The table column edge being dragged.
    pub(crate) column_drag: Option<super::widths::ColumnDrag>,
    /// The whole-note board's typing and drag state.
    pub board: BoardDraft,
    /// Each drawn Canvas: its script and last drawing.
    pub(crate) canvases: super::canvas::CanvasRuns,
    /// Goes up with every change the user or an agent makes, so callers can skip work when
    /// nothing changed ([`UiState::revision`]).
    rev: u64,
    /// The surface the user typed into last, while their latest change was typing in a text
    /// field ([`UiState::typing_in`]).
    typing: Option<String>,
}

impl UiState {
    pub fn new(limits: Limits) -> UiState {
        UiState {
            surfaces: NoteSurfaces::new(limits),
            ..UiState::default()
        }
    }

    /// The name to show for `agent`'s cards, like "Claude Code", where a card names the agent
    /// it came from. A name that's empty, over 40 characters or not one plain line is ignored.
    pub fn name_agent(&mut self, agent: &AgentId, name: &str) {
        let name = name.trim();
        if !name.is_empty()
            && name.chars().count() <= 40
            && !name.chars().any(crate::value::hides_text)
        {
            self.agent_names.insert(agent.clone(), name.to_owned());
        }
    }

    /// Whether the user can follow up on `surface_id`'s card with its agent, as the app said with
    /// [`UiState::set_follow_up`]. A ContextMenu offers mindmirror's own "Ask …" only then.
    pub fn follows_up(&self, surface_id: &str) -> bool {
        self.follow_ups.contains(surface_id)
    }

    /// Says whether `surface_id`'s card can be followed up on: yes while its answer is there,
    /// no once it's kept in the note with no agent listening.
    pub fn set_follow_up(&mut self, surface_id: &str, on: bool) {
        if on {
            self.follow_ups.insert(surface_id.to_owned());
        } else {
            self.follow_ups.remove(surface_id);
        }
    }

    /// The name shown for `agent`'s cards, if the app gave one.
    pub fn agent_name(&self, agent: &AgentId) -> Option<&str> {
        self.agent_names.get(agent).map(String::as_str)
    }

    /// Applies an agent's payload ([`NoteSurfaces::apply`]) and drops the user's half-typed
    /// values that the agent has just replaced.
    pub fn apply(&mut self, agent: &AgentId, payload: &Payload) -> Result<Vec<Change>, UiErrors> {
        let changes = self.surfaces.apply(agent, payload)?;
        self.rev += 1;
        self.typing = None;
        for ch in &changes {
            match ch {
                Change::Created { surface_id } => {
                    self.forget(surface_id);
                    self.restore_values(surface_id);
                }
                Change::Deleted { surface_id } => self.forget(surface_id),
                Change::ComponentsUpdated { surface_id, .. } => {
                    self.locals.retain(|(s, _), _| s != surface_id);
                }
                Change::DataModelUpdated { surface_id, path } => {
                    let changed = pointer_tokens(path).unwrap_or_default();
                    self.drop_stale(surface_id, &changed);
                }
                Change::Ignored { .. } => {}
            }
        }
        Ok(changes)
    }

    /// Applies a change the user asked an agent to make to `surface_id`, whoever made that
    /// surface ([`NoteSurfaces::edit`]). What the user typed or ticked in the parts the agent
    /// didn't send stays.
    ///
    /// A change never starts a script the user hasn't: in a kept card, a script the agent wrote
    /// or altered waits for Run under the last drawing, and so does one that waited before. Only
    /// a script that was running and comes back word for word goes on, with the state sent.
    pub fn edit(&mut self, surface_id: &str, payload: &Payload) -> Result<Vec<Change>, UiErrors> {
        let follows_up = self.follows_up(surface_id);
        // Its canvases: the script, whether it runs, and what shows.
        let before: Vec<(InstanceKey, Option<String>, bool, Drawn)> = self
            .surfaces
            .get(surface_id)
            .into_iter()
            .flat_map(|s| &s.components)
            .filter_map(|(id, c)| {
                let Kind::Canvas(cv) = &c.kind else {
                    return None;
                };
                let key = (surface_id.to_owned(), id.clone());
                let mut drawn = self.canvases.drawn(&key);
                if drawn.svg.is_none() {
                    // Not run since it was read from the note: its saved picture.
                    drawn.svg = c.raw.get("svg").and_then(Value::as_str).map(str::to_owned);
                }
                let runs = !self.canvas_waits_for_run(surface_id, id);
                Some((key, cv.script.clone(), runs, drawn))
            })
            .collect();
        let changes = self.surfaces.edit(surface_id, payload)?;
        let sent: HashSet<&str> = payload
            .messages
            .iter()
            .flat_map(|m| match m {
                Message::CreateSurface(m) => m.components.as_slice(),
                Message::UpdateComponents(m) => m.components.as_slice(),
                _ => &[],
            })
            .map(|c| c.id.as_str())
            .collect();
        self.rev += 1;
        self.typing = None;
        for ch in &changes {
            match ch {
                Change::Created { .. } => {
                    self.forget(surface_id);
                    self.set_follow_up(surface_id, follows_up);
                    self.restore_values(surface_id);
                }
                Change::ComponentsUpdated { .. } => {
                    let stays = |(s, inst): &InstanceKey| {
                        let id = inst.split('@').next().unwrap_or(inst);
                        s != surface_id || !sent.contains(id)
                    };
                    self.locals.retain(|k, _| stays(k));
                    self.texts.retain(|k, d| d.target.is_some() || stays(k));
                }
                Change::DataModelUpdated { path, .. } => {
                    let changed = pointer_tokens(path).unwrap_or_default();
                    self.drop_stale(surface_id, &changed);
                }
                Change::Deleted { .. } | Change::Ignored { .. } => {}
            }
        }
        for (key, script, ran, mut drawn) in before {
            if !sent.contains(key.1.as_str()) {
                continue;
            }
            let Some((now, state, picture)) = self
                .canvas(surface_id, &key.1)
                .and_then(|cv| Some((cv.script.clone()?, cv.state.clone(), cv.svg.is_some())))
            else {
                drawn.svg = None;
                self.canvases.stop(&key, drawn);
                continue;
            };
            if picture {
                // The agent sent one of its own.
                drawn.svg = None;
            }
            let stalled = drawn.stalled.take();
            self.canvases.stop(&key, drawn);
            if ran && script.as_ref() == Some(&now) && !self.canvases.tripped() {
                self.canvases.go_on(&key, &now, state.as_ref(), stalled);
            }
        }
        Ok(changes)
    }

    /// The canvas `id` of `surface_id`, when that component is one.
    fn canvas(&self, surface_id: &str, id: &str) -> Option<&Canvas> {
        match &self.surfaces.get(surface_id)?.components.get(id)?.kind {
            Kind::Canvas(cv) => Some(cv),
            _ => None,
        }
    }

    /// Removes a surface (its block was discarded) and everything the user did in it.
    pub fn remove(&mut self, surface_id: &str) {
        self.surfaces.remove(surface_id);
        self.forget(surface_id);
        self.rev += 1;
    }

    /// A number that changes whenever a surface or what the user did in one changes, so a
    /// caller can skip snapshotting when it is the same as last time.
    pub fn revision(&self) -> u64 {
        self.rev
    }

    /// The surface the user is typing in: set when their latest change was text typed into a
    /// field, cleared by any other change. Callers wait for a pause before saving it, so one
    /// run of typing becomes one step.
    pub fn typing_in(&self) -> Option<&str> {
        self.typing.as_deref()
    }

    /// Puts a kept card's saved values for inputs inside list templates back.
    fn restore_values(&mut self, surface_id: &str) {
        let Some(surface) = self.surfaces.get(surface_id) else {
            return;
        };
        let restored: Vec<(InstanceKey, Value)> = surface
            .saved_values
            .iter()
            .filter(|(inst, _)| {
                let id = inst.split('@').next().unwrap_or(inst);
                surface.components.contains_key(id)
            })
            .map(|(inst, v)| ((surface_id.to_owned(), inst.clone()), v.clone()))
            .collect();
        self.locals.extend(restored);
    }

    /// Surface `surface_id` as the note should keep it, as one `createSurface` message
    /// ([`crate::Surface::snapshot`]), plus the user's side:
    ///
    /// - What the user typed, ticked or picked in an input that isn't bound to the data model
    ///   becomes that input's `value`, so the card reloads as they left it. (Bound inputs
    ///   already wrote into the data model.)
    ///
    /// `None` when the surface isn't open.
    pub fn snapshot(&self, surface_id: &str) -> Option<Value> {
        let surface = self.surfaces.get(surface_id)?;
        let mut snap = surface.snapshot();
        let create = snap.get_mut("createSurface")?.as_object_mut()?;

        if let Some(Value::Array(components)) = create.get_mut("components") {
            for raw in components.iter_mut() {
                let Some(id) = raw.get("id").and_then(Value::as_str).map(str::to_owned) else {
                    continue;
                };
                let Some(obj) = raw.as_object_mut() else {
                    continue;
                };
                // A binding is `{"@path": ...}` or a call; only literal values are replaced.
                let literal = !obj.get("value").is_some_and(Value::is_object);
                if literal && let Some(v) = self.locals.get(&(surface_id.to_owned(), id.clone())) {
                    obj.insert("value".into(), v.clone());
                }
                // A canvas with a script is saved paused, with its state and last drawing, so a
                // kept card shows a picture and runs nothing until the user presses Run.
                let canvas = surface
                    .components
                    .get(&id)
                    .is_some_and(|c| matches!(&c.kind, Kind::Canvas(cv) if cv.script.is_some()));
                if canvas {
                    let key = (surface_id.to_owned(), id.clone());
                    obj.insert("paused".into(), Value::Bool(true));
                    if let Some(state) = self.canvases.state(&key) {
                        obj.insert("state".into(), state);
                    }
                    match self.canvases.last_svg(&key) {
                        Some(svg) if svg.len() <= super::canvas::MAX_SAVED_SVG_BYTES => {
                            obj.insert("svg".into(), Value::String(svg));
                        }
                        // Too big to keep in the note: the kept card says to press Run.
                        Some(_) => {
                            obj.remove("svg");
                        }
                        None => {}
                    }
                }
            }
        }

        // Unbound inputs drawn inside list templates have no component of their own to hold
        // a value, so their values go in the mindmirror extension, by instance.
        let values: Map<String, Value> = self
            .locals
            .iter()
            .filter(|((s, inst), _)| s == surface_id && inst.contains('@'))
            .filter(|((_, inst), _)| {
                let id = inst.split('@').next().unwrap_or(inst);
                surface.components.contains_key(id)
            })
            .take(crate::MAX_SAVED_VALUES)
            .map(|((_, inst), v)| (inst.clone(), v.clone()))
            .collect();
        if !values.is_empty()
            && let Some(Value::Object(mm)) = create
                .get_mut("metadata")
                .and_then(|m| m.pointer_mut("/extensions/mindmirror"))
        {
            mm.insert("values".into(), Value::Object(values));
        }
        Some(snap)
    }

    /// Marks a change the user made in one press, which ends any run of typing.
    pub(crate) fn changed(&mut self) {
        self.rev += 1;
        self.typing = None;
    }

    /// Marks a change the user made that has no other record (a canvas script's new state).
    pub(crate) fn bump(&mut self) {
        self.rev += 1;
    }

    /// The image a canvas shows now, once its first drawing has rastered. The same image for
    /// the canvas's whole life: each new drawing replaces its pixels in place. For tests.
    pub fn canvas_pixels(&self, surface_id: &str, inst: &str) -> Option<rune::Pixels> {
        self.canvases
            .shown_pixels(&(surface_id.to_string(), inst.to_string()))
    }

    /// Why the canvas's animation was stopped for being too slow, if it was. Its drawing stays,
    /// with that line and a Restart button under it.
    pub fn canvas_stalled(&self, surface_id: &str, inst: &str) -> Option<String> {
        self.canvases
            .stalled(&(surface_id.to_string(), inst.to_string()))
    }

    /// When the next frame of an animating canvas is due, if one wants frames: a script with
    /// `onFrame`, on screen, not resting. Ask the window to wake then, while it's visible.
    pub fn canvas_frame_due(&self) -> Option<std::time::Instant> {
        self.canvases.next_frame()
    }

    /// Steps the animating canvases whose frame is due. True when a drawing changed, so the
    /// view draws again. Call only while the window is visible.
    pub fn tick_canvases(&mut self, now: std::time::Instant) -> bool {
        self.canvases.tick(now)
    }

    /// Makes `surface_id`'s scripted canvases wait for the user's Run, whatever its JSON says.
    /// For cards kept in the note: a note file can be written by anyone, so opening it must not
    /// run a script by itself.
    pub fn pause_scripts(&mut self, surface_id: &str) {
        self.canvases.pause_surface(surface_id);
    }

    /// The user pressed Run on every scripted canvas of `surface_id`: what its Run buttons do,
    /// for scenes and tests.
    #[doc(hidden)]
    pub fn run_scripts(&mut self, surface_id: &str) {
        let Some(surface) = self.surfaces.get(surface_id) else {
            return;
        };
        for (id, c) in &surface.components {
            if let Kind::Canvas(cv) = &c.kind
                && let Some(script) = &cv.script
            {
                let key = (surface_id.to_owned(), id.clone());
                self.canvases.start(&key, script, cv.state.as_ref());
            }
        }
        self.rev += 1;
    }

    /// Whether the scripted canvas `inst` of `surface_id` waits for the user's Run.
    pub fn canvas_waits_for_run(&self, surface_id: &str, inst: &str) -> bool {
        let id = inst.split('@').next().unwrap_or(inst);
        let Some(cv) = self.canvas(surface_id, id) else {
            return false;
        };
        cv.script.as_ref().is_some_and(|sc| {
            self.canvases.needs_run(
                &(surface_id.to_string(), inst.to_string()),
                sc,
                cv.state.as_ref(),
                cv.paused,
            )
        })
    }

    /// The error a canvas shows instead of its drawing, if any. `inst` is the canvas's
    /// component id (plus `@n` per list it sits in).
    pub fn canvas_error(&self, surface_id: &str, inst: &str) -> Option<String> {
        self.canvases
            .error(&(surface_id.to_string(), inst.to_string()))
    }

    /// A canvas script's state now.
    pub fn canvas_state(&self, surface_id: &str, inst: &str) -> Option<Value> {
        self.canvases
            .state(&(surface_id.to_string(), inst.to_string()))
    }

    /// The events waiting to go to the agent, oldest first.
    pub fn take_events(&mut self) -> Vec<UiEvent> {
        std::mem::take(&mut self.events)
    }

    /// Queues a change the user made on board `surface_id`.
    pub fn board_edit(&mut self, surface_id: &str, edit: BoardEdit) {
        let Some(surface) = self.surfaces.get(surface_id) else {
            return;
        };
        self.events.push(UiEvent::Board {
            surface_id: surface_id.to_owned(),
            agent: surface.owner.clone(),
            edit,
        });
    }

    /// Events waiting, without taking them.
    pub fn events(&self) -> &[UiEvent] {
        &self.events
    }

    fn forget(&mut self, surface_id: &str) {
        self.canvases.forget(surface_id);
        let keep = |(s, _): &InstanceKey| s != surface_id;
        self.texts.retain(|k, _| keep(k));
        self.dates.retain(|k, _| keep(k));
        self.times.retain(|k, _| keep(k));
        self.date_times.retain(|k, _| keep(k));
        self.calendars.retain(|k, _| keep(k));
        self.colors.retain(|k, _| keep(k));
        self.answers.retain(|k, _| keep(k));
        self.asked.retain(|k, _| keep(k));
        self.locals.retain(|k, _| keep(k));
        self.touched.retain(keep);
        self.open.retain(keep);
        self.picks.retain(|k, _| keep(k));
        self.follow_ups.remove(surface_id);
        if self
            .column_drag
            .as_ref()
            .is_some_and(|d| d.table.0 == surface_id)
        {
            self.column_drag = None;
        }
    }

    /// Whether the input drawn as `key` is a text field.
    fn is_text_field(&self, (surface_id, inst): &InstanceKey) -> bool {
        let id = inst.split('@').next().unwrap_or(inst);
        self.surfaces
            .get(surface_id)
            .and_then(|s| s.components.get(id))
            .is_some_and(|c| {
                matches!(
                    c.kind,
                    Kind::TextField(_) | Kind::Kit(crate::kit::KitKind::NumberField(_))
                )
            })
    }

    /// After the agent changed the data at `changed`, drops drafts bound inside or above it,
    /// unless a text draft still holds exactly the new value.
    fn drop_stale(&mut self, surface_id: &str, changed: &[String]) {
        let related = |t: &Option<Vec<String>>| match t {
            Some(t) => t.starts_with(changed) || changed.starts_with(t),
            None => false,
        };
        let model = self.surfaces.get(surface_id).map(|s| &s.data_model);
        self.texts.retain(|(s, _), d| {
            if s != surface_id || !related(&d.target) {
                return true;
            }
            let now = model
                .zip(d.target.as_ref())
                .and_then(|(m, t)| lookup(m, t))
                .and_then(as_text)
                .unwrap_or_default();
            now == d.state.text
        });
        self.dates
            .retain(|(s, _), d| s != surface_id || !related(&d.target));
        self.times
            .retain(|(s, _), d| s != surface_id || !related(&d.target));
        self.date_times
            .retain(|(s, _), d| s != surface_id || !related(&d.target));
        self.calendars
            .retain(|(s, _), d| s != surface_id || !related(&d.target));
    }

    /// Writes a user's value: into the data model when the input is bound, else into the
    /// input's local value. Marks the input touched.
    pub(crate) fn write(&mut self, key: &InstanceKey, target: Option<&[String]>, value: Value) {
        self.rev += 1;
        self.typing = self.is_text_field(key).then(|| key.0.clone());
        match target {
            Some(t) => {
                // A failed write (the agent reshaped the model) leaves the model as it is.
                let _ = self.surfaces.set_value(&key.0, t, value);
            }
            None => {
                self.locals.insert(key.clone(), value);
            }
        }
        self.touched.insert(key.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_ui_show;
    use serde_json::json;

    fn apply(ui: &mut UiState, v: Value) {
        let p = parse_ui_show(&v, &Limits::default()).unwrap();
        ui.apply(&AgentId::new("claude"), &p).unwrap();
    }

    fn draft(text: &str, target: &[&str]) -> Draft<TextEdit> {
        Draft {
            state: TextEdit::new(text),
            target: Some(target.iter().map(|s| s.to_string()).collect()),
        }
    }

    #[test]
    fn pickers_view_state_goes_with_its_surface_and_follows_the_agent() {
        let mut ui = UiState::new(Limits::default());
        let key = ("s".to_string(), "root".to_string());
        let other = ("t".to_string(), "root".to_string());
        let cal = |t: &[&str]| Draft {
            state: DatePickerState::default(),
            target: Some(t.iter().map(|s| s.to_string()).collect()),
        };
        ui.calendars.insert(key.clone(), cal(&["day"]));
        ui.calendars.insert(other.clone(), cal(&["day"]));
        ui.colors.insert(key.clone(), Hsv::default());
        ui.drop_stale("s", &["night".to_string()]);
        assert!(ui.calendars.contains_key(&key), "another path changed");
        ui.drop_stale("s", &["day".to_string()]);
        assert!(!ui.calendars.contains_key(&key), "its own path changed");
        assert!(ui.calendars.contains_key(&other), "another surface");
        ui.calendars.insert(key.clone(), cal(&["day"]));
        ui.forget("s");
        assert!(!ui.calendars.contains_key(&key) && !ui.colors.contains_key(&key));
        assert!(ui.calendars.contains_key(&other));
    }

    #[test]
    fn agent_changes_replace_what_the_user_was_typing_only_where_they_touch() {
        let mut ui = UiState::new(Limits::default());
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Text", "text": "x"}],
                "dataModel": {"a": "typed", "b": {"c": "old"}}}}),
        );
        let key = |i: &str| ("s".to_string(), i.to_string());
        ui.texts.insert(key("a"), draft("typed", &["a"]));
        ui.texts.insert(key("c"), draft("mine", &["b", "c"]));
        ui.texts.insert(
            key("free"),
            Draft {
                state: TextEdit::new("x"),
                target: None,
            },
        );
        ui.locals.insert(key("free"), json!("x"));

        apply(
            &mut ui,
            json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/b", "value": {"c": "new"}}}),
        );
        assert!(
            ui.texts.contains_key(&key("a")),
            "an untouched path keeps its draft"
        );
        assert!(
            !ui.texts.contains_key(&key("c")),
            "the agent's new value wins"
        );
        assert!(ui.texts.contains_key(&key("free")));

        apply(
            &mut ui,
            json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/a", "value": "typed"}}),
        );
        assert!(
            ui.texts.contains_key(&key("a")),
            "same text: nothing to replace"
        );

        apply(
            &mut ui,
            json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [
            {"id": "root", "component": "Text", "text": "y"}]}}),
        );
        assert!(ui.locals.is_empty(), "new components reset unbound inputs");

        ui.events.push(UiEvent::OpenUrl {
            surface_id: "s".into(),
            component_id: "root".into(),
            url: "https://a.example".into(),
        });
        ui.remove("s");
        assert!(ui.texts.is_empty());
        assert!(ui.surfaces.get("s").is_none());
        assert_eq!(ui.take_events().len(), 1, "queued events still go out");
    }

    #[test]
    fn user_writes_never_replace_the_whole_model() {
        let mut ui = UiState::new(Limits::default());
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Text", "text": "x"}], "dataModel": {"n": [1]}}}),
        );
        let k = ("s".to_string(), "root".to_string());
        ui.write(&k, Some(&[]), json!("oops"));
        assert!(ui.surfaces.get("s").unwrap().data_model.is_object());
        ui.write(&k, Some(&["n".into(), "5".into()]), json!(2));
        assert_eq!(ui.surfaces.get("s").unwrap().data_model, json!({"n": [1]}));
        ui.write(&k, Some(&["new".into(), "deep".into()]), json!(true));
        assert_eq!(
            ui.surfaces.get("s").unwrap().data_model,
            json!({"n": [1], "new": {"deep": true}})
        );
        ui.write(&("gone".into(), "x".into()), Some(&["a".into()]), json!(1));
    }

    #[test]
    fn an_edit_changes_someone_elses_surface_and_keeps_what_the_user_did_elsewhere_in_it() {
        let mut ui = UiState::new(Limits::default());
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Column", "children": ["note", "done"]},
                {"id": "note", "component": "TextField", "label": "Note", "value": ""},
                {"id": "done", "component": "CheckBox", "label": "Done", "value": false}]}}),
        );
        let key = |i: &str| ("s".to_string(), i.to_string());
        ui.write(&key("note"), None, json!("mine"));
        ui.write(&key("done"), None, json!(true));
        let rev = ui.revision();
        let edit = parse_ui_show(
            &json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [
                {"id": "done", "component": "CheckBox", "label": "All done", "value": false}]}}),
            &Limits::default(),
        )
        .unwrap();
        assert!(
            ui.apply(&AgentId::new("other"), &edit).is_err(),
            "not through apply"
        );
        ui.edit("s", &edit).unwrap();
        assert!(ui.revision() > rev);
        assert_eq!(ui.surfaces.get("s").unwrap().owner, AgentId::new("claude"));
        assert_eq!(ui.locals.get(&key("note")), Some(&json!("mine")));
        assert_eq!(ui.locals.get(&key("done")), None, "the agent's value wins");
    }

    #[test]
    fn an_edit_never_starts_a_script_the_user_hasnt() {
        let plain = "function render(){ return ''; }";
        let changed = "function render(){ return '<svg/>'; }";
        let canvas = |id: &str, script: &str, height: u32| {
            json!({"id": id, "component": "Canvas", "script": script, "height": height,
                "state": {"height": height}})
        };
        let kept = || {
            let mut ui = UiState::new(Limits::default());
            let mut b = canvas("b", plain, 100);
            b["svg"] = json!("<svg id='saved'/>");
            apply(
                &mut ui,
                json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                    {"id": "root", "component": "Column", "children": ["a", "b"]},
                    canvas("a", plain, 100), b]}}),
            );
            ui.pause_scripts("s");
            // The user pressed Run on the first one only.
            ui.canvases.start(
                &("s".into(), "a".into()),
                plain,
                Some(&json!({"height": 100})),
            );
            assert!(!ui.canvas_waits_for_run("s", "a") && ui.canvas_waits_for_run("s", "b"));
            ui.canvases.set_visible(&("s".into(), "a".into()), true);
            ui
        };
        let edit = |ui: &mut UiState, whole: bool, a: Value, b: Value| {
            let kind = if whole {
                "createSurface"
            } else {
                "updateComponents"
            };
            let root = json!({"id": "root", "component": "Column", "children": ["a", "b"]});
            let msg =
                json!({"version": "1.0", kind: {"surfaceId": "s", "components": [root, a, b]}});
            ui.edit("s", &parse_ui_show(&msg, &Limits::default()).unwrap())
                .unwrap();
        };
        let part = |ui: &UiState, id: &str| {
            let snap = ui.snapshot("s").unwrap();
            let parts = snap["createSurface"]["components"].as_array().unwrap();
            parts.iter().find(|c| c["id"] == id).cloned().unwrap()
        };
        // The view says so once, when it comes on screen, so a change must not lose it.
        let on_screen = |ui: &UiState| ui.canvases.drawn(&("s".into(), "a".into())).visible;
        for whole in [false, true] {
            // Sent back taller, word for word: each goes on as it was.
            let mut ui = kept();
            edit(
                &mut ui,
                whole,
                canvas("a", plain, 200),
                canvas("b", plain, 200),
            );
            assert!(!ui.canvas_waits_for_run("s", "a"), "it was running");
            assert!(on_screen(&ui), "so an animation goes on");
            assert!(ui.canvas_waits_for_run("s", "b"), "nobody ran it");
            let b = part(&ui, "b");
            assert_eq!(b["svg"], "<svg id='saved'/>", "its picture stays: {b}");

            // Altered: each waits, even the one that was running.
            let mut ui = kept();
            edit(
                &mut ui,
                whole,
                canvas("a", changed, 200),
                canvas("b", changed, 200),
            );
            assert!(ui.canvas_waits_for_run("s", "a") && ui.canvas_waits_for_run("s", "b"));
            let a = part(&ui, "a");
            assert_eq!(a["state"], json!({"height": 200}), "the agent's state: {a}");
            assert!(on_screen(&ui), "for its frames after Run");

            // Once a script in the note misbehaved, not even an unchanged one goes on by itself.
            let mut ui = kept();
            ui.canvases.trip();
            edit(
                &mut ui,
                whole,
                canvas("a", plain, 200),
                canvas("b", plain, 200),
            );
            assert!(ui.canvas_waits_for_run("s", "a") && ui.canvas_waits_for_run("s", "b"));
        }
    }

    #[test]
    fn an_animation_stopped_for_slow_frames_stays_stopped_through_an_edit() {
        let snow = "function onFrame(s, f){ s.t += f.dt; return s; } function render(){ return '<svg xmlns=\"http://www.w3.org/2000/svg\"/>'; }";
        let key: InstanceKey = ("s".into(), "root".into());
        let state = |t: u32| json!({"t": t});
        for whole in [false, true] {
            for changed in [false, true] {
                let msg = |kind: &str, script: &str, t: u32| {
                    json!({"version": "1.0", kind: {"surfaceId": "s", "components": [
                        {"id": "root", "component": "Canvas", "script": script, "state": state(t)}]}})
                };
                let mut ui = UiState::new(Limits::default());
                apply(&mut ui, msg("createSurface", snow, 0));
                ui.pause_scripts("s");
                let draw = |ui: &UiState, script: &str, t: u32| {
                    ui.canvases
                        .render(&key, script, Some(&state(t)), 100.0, false, true)
                        .unwrap();
                    ui.canvases.set_visible(&key, true);
                };
                ui.canvases.start(&key, snow, Some(&state(0)));
                draw(&ui, snow, 0);
                assert!(ui.canvas_frame_due().is_some(), "it animates");
                ui.canvases.stall(&key);
                assert!(ui.canvas_frame_due().is_none(), "until it's stopped");

                let script = if changed {
                    format!("{snow} // lighter")
                } else {
                    snow.to_owned()
                };
                let kind = if whole {
                    "createSurface"
                } else {
                    "updateComponents"
                };
                let edit = parse_ui_show(&msg(kind, &script, 5), &Limits::default()).unwrap();
                ui.edit("s", &edit).unwrap();
                if changed {
                    // Another script: the user's Run starts it, with a clean slate.
                    assert!(ui.canvas_waits_for_run("s", "root"));
                    assert_eq!(ui.canvas_stalled("s", "root"), None);
                    ui.canvases.start(&key, &script, Some(&state(5)));
                    draw(&ui, &script, 5);
                } else {
                    assert!(!ui.canvas_waits_for_run("s", "root"));
                    draw(&ui, &script, 5);
                    assert!(
                        ui.canvas_stalled("s", "root").is_some(),
                        "Restart still shows"
                    );
                    assert!(ui.canvas_frame_due().is_none(), "and it gets no frames");
                    ui.canvases.restart_animation(&key);
                }
                assert!(ui.canvas_frame_due().is_some(), "the user started it");
            }
        }
    }

    #[test]
    fn a_snapshot_keeps_what_the_user_did() {
        let mut ui = UiState::new(Limits::default());
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Column", "children": ["note", "done", "room"]},
                {"id": "note", "component": "TextField", "label": "Note", "value": ""},
                {"id": "done", "component": "CheckBox", "label": "Done", "value": false},
                {"id": "room", "component": "TextField", "label": "Room", "value": {"@path": "/room"}}
            ], "dataModel": {"room": "12"}}}),
        );
        let k = |i: &str| ("s".to_string(), i.to_string());
        ui.write(&k("note"), None, json!("bring snacks"));
        ui.write(&k("done"), None, json!(true));
        ui.write(&k("room"), Some(&["room".to_string()]), json!("14"));

        let snap = ui.snapshot("s").unwrap();
        let comps = snap["createSurface"]["components"].as_array().unwrap();
        let value = |id: &str| {
            comps
                .iter()
                .find(|c| c["id"] == id)
                .map(|c| c["value"].clone())
                .unwrap()
        };
        assert_eq!(value("note"), json!("bring snacks"));
        assert_eq!(value("done"), json!(true));
        assert_eq!(value("room"), json!({"@path": "/room"}), "bindings stay");
        assert_eq!(snap["createSurface"]["dataModel"]["room"], json!("14"));

        // And it reads back as the card the user left.
        let p = crate::parse_text(&snap.to_string(), &Limits::default()).unwrap();
        let mut back = UiState::new(Limits::default());
        back.apply(&AgentId::new("note"), &p).unwrap();
        assert!(back.surfaces.get("s").is_some());
        assert!(ui.snapshot("gone").is_none());
    }

    #[test]
    fn a_masked_field_is_refused_so_no_card_can_ask_for_a_secret() {
        let v = json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
            {"id": "root", "component": "TextField", "label": "PIN", "variant": "obscured", "value": ""}]}});
        let err = crate::parse_text(&v.to_string(), &Limits::V1).unwrap_err();
        assert!(
            err.errors()
                .iter()
                .any(|e| e.message.contains("doesn't draw masked fields")),
            "{err}"
        );
    }

    fn reload(ui: &UiState, s: &str) -> UiState {
        let text = ui.snapshot(s).unwrap().to_string();
        let p = crate::parse_text(&text, &Limits::V1).unwrap();
        let mut back = UiState::new(Limits::V1);
        back.apply(&AgentId::new("note"), &p).unwrap();
        back
    }

    #[test]
    fn pickers_sliders_and_dates_save_and_reload_as_the_user_left_them() {
        let mut ui = UiState::new(Limits::V1);
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Column",
                 "children": ["size", "colour", "day", "when", "bound_pick", "bound_size"]},
                {"id": "size", "component": "Slider", "label": "Size", "min": 1, "max": 10, "value": 3},
                {"id": "colour", "component": "ChoicePicker", "label": "Colour",
                 "options": [{"label": "Red", "value": "red"}, {"label": "Blue", "value": "blue"}],
                 "value": ["red"]},
                {"id": "day", "component": "DateTimeInput", "enableDate": true, "value": "2026-03-01"},
                {"id": "when", "component": "DateTimeInput", "enableDate": true, "enableTime": true,
                 "value": {"@path": "/when"}},
                {"id": "bound_pick", "component": "ChoicePicker", "label": "Seat",
                 "options": [{"label": "Aisle", "value": "aisle"}, {"label": "Window", "value": "window"}],
                 "value": {"@path": "/seat"}},
                {"id": "bound_size", "component": "Slider", "label": "Bags", "max": 3,
                 "value": {"@path": "/bags"}}
            ], "dataModel": {"when": "2026-03-01T09:00:00", "seat": ["aisle"], "bags": 0}}}),
        );
        let k = |i: &str| ("s".to_string(), i.to_string());
        let t = |p: &str| vec![p.to_string()];
        ui.write(&k("size"), None, json!(7));
        ui.write(&k("colour"), None, json!(["blue"]));
        ui.write(&k("day"), None, json!("2026-03-14"));
        ui.write(&k("when"), Some(&t("when")), json!("2026-03-14T18:30:00"));
        ui.write(&k("bound_pick"), Some(&t("seat")), json!(["window"]));
        ui.write(&k("bound_size"), Some(&t("bags")), json!(2));

        let back = reload(&ui, "s");
        let snap = back.snapshot("s").unwrap();
        let comps = snap["createSurface"]["components"].as_array().unwrap();
        let value = |id: &str| comps.iter().find(|c| c["id"] == id).unwrap()["value"].clone();
        assert_eq!(value("size"), json!(7));
        assert_eq!(value("colour"), json!(["blue"]));
        assert_eq!(value("day"), json!("2026-03-14"));
        assert_eq!(
            snap["createSurface"]["dataModel"],
            json!({"when": "2026-03-14T18:30:00", "seat": ["window"], "bags": 2})
        );
        assert_eq!(
            back.snapshot("s"),
            ui.snapshot("s"),
            "saving again changes nothing"
        );
    }

    #[test]
    fn unbound_inputs_in_list_rows_save_and_reload_by_row() {
        let mut ui = UiState::new(Limits::V1);
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "List", "children": {"componentId": "row", "path": "/items"}},
                {"id": "row", "component": "Row", "children": ["tick", "qty"]},
                {"id": "tick", "component": "CheckBox", "label": {"@path": "name"}, "value": false},
                {"id": "qty", "component": "Slider", "label": "Qty", "max": 9, "value": 1}
            ], "dataModel": {"items": [{"name": "Milk"}, {"name": "Eggs"}]}}}),
        );
        let k = |i: &str| ("s".to_string(), i.to_string());
        ui.write(&k("tick@1"), None, json!(true));
        ui.write(&k("qty@0"), None, json!(4));

        let snap = ui.snapshot("s").unwrap();
        assert_eq!(
            snap["createSurface"]["metadata"]["extensions"]["mindmirror"]["values"],
            json!({"tick@1": true, "qty@0": 4})
        );
        let back = reload(&ui, "s");
        assert_eq!(back.locals.get(&k("tick@1")), Some(&json!(true)));
        assert_eq!(back.locals.get(&k("qty@0")), Some(&json!(4)));
        assert_eq!(back.locals.get(&k("tick@0")), None);
        assert_eq!(back.snapshot("s"), ui.snapshot("s"));
    }

    #[test]
    fn saved_values_must_name_input_instances() {
        for (key, ok) in [
            ("tick@0", true),
            ("tick@1@12", true),
            ("tick", false),
            ("tick@", false),
            ("tick@01", false),
            ("@0", false),
            ("tick@x", false),
        ] {
            let v = json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Text", "text": "x"}],
                "metadata": {"extensions": {"mindmirror": {"values": {key: true}}}}}});
            assert_eq!(
                crate::parse_text(&v.to_string(), &Limits::V1).is_ok(),
                ok,
                "{key}"
            );
        }
        let v = json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
            {"id": "root", "component": "Text", "text": "x"}],
            "metadata": {"extensions": {"mindmirror": {"values": []}}}}});
        assert!(crate::parse_text(&v.to_string(), &Limits::V1).is_err());
    }

    #[test]
    fn the_revision_moves_on_every_change_and_typing_is_marked() {
        let mut ui = UiState::new(Limits::V1);
        apply(
            &mut ui,
            json!({"version": "1.0", "createSurface": {"surfaceId": "s", "components": [
                {"id": "root", "component": "Column", "children": ["t", "c"]},
                {"id": "t", "component": "TextField", "label": "Note", "value": ""},
                {"id": "c", "component": "CheckBox", "label": "Done", "value": false}]}}),
        );
        let r0 = ui.revision();
        let k = |i: &str| ("s".to_string(), i.to_string());
        ui.write(&k("t"), None, json!("h"));
        assert!(ui.revision() > r0);
        assert_eq!(ui.typing_in(), Some("s"));
        ui.write(&k("c"), None, json!(true));
        assert_eq!(ui.typing_in(), None, "a tick ends the run of typing");
        let r1 = ui.revision();
        ui.remove("s");
        assert!(ui.revision() > r1);
    }
}
