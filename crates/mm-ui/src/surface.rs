//! The surfaces open in one note, and the rules for changing them: ownership, slots, catalogs,
//! tree shape and limits.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Map, Value};

use crate::catalog::Catalog;
use crate::component::{Component, Kind, MAX_FACE_CHARS, MAX_FACE_DEPTH, MAX_FACE_PARTS};
use crate::error::{ErrorCode, UiError, UiErrors, ptr};
use crate::input::Payload;
use crate::kit::KitKind;
use crate::limits::Limits;
use crate::message::{Message, Slot};
use crate::value::{ChildList, DynString};

/// Who made a surface: the agent behind one ACP connection, as mindmirror names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentId(pub String);

impl AgentId {
    pub fn new(id: impl Into<String>) -> Self {
        AgentId(id.into())
    }
}

/// One surface and everything the agent has sent to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    pub id: String,
    pub owner: AgentId,
    pub slot: Slot,
    pub catalog: Catalog,
    pub send_data_model: bool,
    /// Every component sent so far, by id. Ones not reachable from `root` are kept for later
    /// updates but not drawn.
    pub components: BTreeMap<String, Component>,
    /// The data model, always an object at the top.
    pub data_model: Value,
    /// Values the surface was created with for unbound inputs inside list templates, by
    /// instance (`item@0`), from a kept card ([`crate::CreateSurface::values`]).
    pub saved_values: Map<String, Value>,
}

impl Surface {
    pub fn root(&self) -> Option<&Component> {
        self.components.get("root")
    }

    pub fn component(&self, id: &str) -> Option<&Component> {
        self.components.get(id)
    }

    /// The surface as it is now, as one A2UI `createSurface` message: its components as they
    /// were sent, its current data model (with what the user has typed into bound inputs), its
    /// catalog and its slot. Parsing it with [`crate::parse_text`] and applying it to an empty
    /// note gives the same surface back. mindmirror writes this into a note when the user keeps
    /// a surface.
    pub fn snapshot(&self) -> Value {
        let components: Vec<Value> = self.components.values().map(|c| c.raw.clone()).collect();
        let mut create = Map::new();
        create.insert("surfaceId".into(), Value::String(self.id.clone()));
        create.insert("catalogId".into(), Value::String(self.catalog.id().into()));
        if self.send_data_model {
            create.insert("sendDataModel".into(), Value::Bool(true));
        }
        create.insert("components".into(), Value::Array(components));
        create.insert("dataModel".into(), self.data_model.clone());
        create.insert(
            "metadata".into(),
            serde_json::json!({"extensions": {"mindmirror": {"slot": self.slot.as_str()}}}),
        );
        let mut msg = Map::new();
        msg.insert("version".into(), Value::String("1.0".into()));
        msg.insert("createSurface".into(), Value::Object(create));
        Value::Object(msg)
    }
}

/// What a message changed, for the renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Created {
        surface_id: String,
    },
    ComponentsUpdated {
        surface_id: String,
        ids: Vec<String>,
    },
    DataModelUpdated {
        surface_id: String,
        path: String,
    },
    Deleted {
        surface_id: String,
    },
    /// `deleteSurface` for a surface that isn't open, which A2UI says to ignore.
    Ignored {
        surface_id: String,
    },
}

/// The surfaces open in one note.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoteSurfaces {
    limits: Limits,
    surfaces: Vec<Surface>,
}

impl NoteSurfaces {
    pub fn new(limits: Limits) -> Self {
        NoteSurfaces {
            limits,
            surfaces: Vec::new(),
        }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Open surfaces, oldest first.
    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    pub fn get(&self, surface_id: &str) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.id == surface_id)
    }

    /// Removes a surface for mindmirror itself (for example when its answer block is
    /// discarded). Ownership isn't checked; agents go through [`NoteSurfaces::apply`].
    pub fn remove(&mut self, surface_id: &str) -> Option<Surface> {
        let i = self.surfaces.iter().position(|s| s.id == surface_id)?;
        Some(self.surfaces.remove(i))
    }

    /// Writes a value the user entered into a surface's data model at `tokens` (an input bound
    /// to that path). `Null` isn't written; agents delete with `updateDataModel`.
    pub fn set_value(
        &mut self,
        surface_id: &str,
        tokens: &[String],
        value: Value,
    ) -> Result<(), String> {
        if value.is_null() {
            return Err("A user's value can't be null.".into());
        }
        if tokens.is_empty() {
            return Err("An input can't replace the whole data model.".into());
        }
        let surface = self
            .surfaces
            .iter_mut()
            .find(|s| s.id == surface_id)
            .ok_or_else(|| format!("No surface \"{surface_id}\"."))?;
        set_pointer(&mut surface.data_model, tokens, value)
    }

    /// Writes the widths the user dragged a table's columns to, one per column in percent, into
    /// the Table `component_id` of `surface_id`, or with `None` takes its widths out. `false`,
    /// changing nothing, when that isn't a Table with as many columns, or already has them.
    pub(crate) fn set_column_widths(
        &mut self,
        surface_id: &str,
        component_id: &str,
        widths: Option<&[f64]>,
    ) -> bool {
        let Some(c) = self
            .surfaces
            .iter_mut()
            .find(|s| s.id == surface_id)
            .and_then(|s| s.components.get_mut(component_id))
        else {
            return false;
        };
        let Kind::Table(t) = &mut c.kind else {
            return false;
        };
        let Some(raw) = c.raw.get_mut("columns").and_then(Value::as_array_mut) else {
            return false;
        };
        if raw.len() != t.columns.len() || widths.is_some_and(|w| w.len() != raw.len()) {
            return false;
        }
        let mut changed = false;
        for (i, (column, raw)) in t.columns.iter_mut().zip(raw).enumerate() {
            let width = widths.map(|w| w[i]);
            changed |= column.width != width;
            column.width = width;
            if let Some(raw) = raw.as_object_mut() {
                match width {
                    Some(w) => raw.insert("width".into(), Value::from(w)),
                    None => raw.remove("width"),
                };
            }
        }
        changed
    }

    /// Applies a payload from `agent`, all or nothing. On error nothing changes, and the
    /// errors are ready to send back to the agent.
    pub fn apply(&mut self, agent: &AgentId, payload: &Payload) -> Result<Vec<Change>, UiErrors> {
        let mut next = self.clone();
        let mut changes = Vec::with_capacity(payload.messages.len());
        for (i, msg) in payload.messages.iter().enumerate() {
            let at = payload.pointer(i);
            changes.push(next.apply_one(agent, payload.slot, msg, &at)?);
        }
        *self = next;
        Ok(changes)
    }

    /// Applies a payload to `surface_id` alone, in its owner's name, all or nothing: a change the
    /// user asked an agent to make to that surface, whoever made it. The app decides which agent
    /// may; ownership isn't checked here.
    ///
    /// Besides `updateComponents` and `updateDataModel`, a `createSurface` with the same id
    /// replaces the whole surface where it is, in the slot it has (a `deleteSurface` before it is
    /// taken as part of that). The surface can't be left deleted, and no other surface can be
    /// named.
    pub fn edit(&mut self, surface_id: &str, payload: &Payload) -> Result<Vec<Change>, UiErrors> {
        let mut next = self.clone();
        let mut changes = Vec::with_capacity(payload.messages.len());
        for (i, msg) in payload.messages.iter().enumerate() {
            let at = payload.pointer(i);
            let refuse = |why: String| {
                err(
                    ErrorCode::PermissionDenied,
                    msg.surface_id(),
                    ptr(&at, msg.key()),
                    why,
                )
            };
            if msg.surface_id() != surface_id {
                return Err(refuse(format!(
                    "This change is for surface \"{surface_id}\" only. Send messages for \"{}\" in a call of their own.",
                    msg.surface_id()
                ))
                .into());
            }
            let Some(place) = next.index_of(surface_id) else {
                return Err(refuse(format!(
                    "Surface \"{surface_id}\" isn't in the note any more: the user took it out."
                ))
                .into());
            };
            let owner = next.surfaces[place].owner.clone();
            match msg {
                Message::CreateSurface(m) => {
                    let old = next.surfaces.remove(place);
                    let mut m = m.clone();
                    m.slot = Some(old.slot);
                    changes.push(next.apply_one(&owner, None, &Message::CreateSurface(m), &at)?);
                    if let Some(new) = next.surfaces.pop() {
                        next.surfaces.insert(place, new);
                    }
                }
                Message::DeleteSurface(_) => {
                    let replaced = payload.messages[i + 1..]
                        .iter()
                        .any(|m| matches!(m, Message::CreateSurface(_)));
                    if !replaced {
                        return Err(refuse(format!(
                            "The user asked for a change to surface \"{surface_id}\", not for it to go. Change it with updateComponents or updateDataModel."
                        ))
                        .into());
                    }
                }
                _ => changes.push(next.apply_one(&owner, None, msg, &at)?),
            }
        }
        *self = next;
        Ok(changes)
    }

    fn index_of(&self, surface_id: &str) -> Option<usize> {
        self.surfaces.iter().position(|s| s.id == surface_id)
    }

    /// Finds a surface the agent may change.
    fn owned(&mut self, agent: &AgentId, msg: &Message, at: &str) -> Result<usize, UiErrors> {
        let id = msg.surface_id();
        let Some(i) = self.index_of(id) else {
            return Err(err(
                ErrorCode::Integrity,
                id,
                ptr(at, msg.key()),
                format!(
                    "There is no surface \"{id}\" in this note. Send createSurface first (it may have been removed when the user discarded its answer)."
                ),
            )
            .into());
        };
        if &self.surfaces[i].owner != agent {
            return Err(not_yours(id, &ptr(at, msg.key())).into());
        }
        Ok(i)
    }

    fn apply_one(
        &mut self,
        agent: &AgentId,
        slot_hint: Option<Slot>,
        msg: &Message,
        at: &str,
    ) -> Result<Change, UiErrors> {
        let id = msg.surface_id().to_string();
        let at_body = ptr(at, msg.key());
        match msg {
            Message::CreateSurface(m) => {
                if let Some(existing) = self.get(&id) {
                    if &existing.owner != agent {
                        return Err(not_yours(&id, &at_body).into());
                    }
                    return Err(err(
                        ErrorCode::Integrity,
                        &id,
                        ptr(&at_body, "surfaceId"),
                        format!(
                            "Surface \"{id}\" is already open. Change it with updateComponents or updateDataModel, or send deleteSurface before creating it again."
                        ),
                    )
                    .into());
                }
                if self.surfaces.len() >= self.limits.max_surfaces_per_note {
                    let mine: Vec<&str> = self
                        .surfaces
                        .iter()
                        .filter(|s| &s.owner == agent)
                        .map(|s| s.id.as_str())
                        .collect();
                    let hint = if mine.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " Yours: {}. Reuse one or remove it with deleteSurface.",
                            mine.join(", ")
                        )
                    };
                    return Err(err(
                        ErrorCode::LimitExceeded,
                        &id,
                        at_body,
                        format!(
                            "A note can show at most {} surfaces at once, and {} are open.{hint}",
                            self.limits.max_surfaces_per_note,
                            self.surfaces.len()
                        ),
                    )
                    .into());
                }
                let slot = m.slot.or(slot_hint).unwrap_or(Slot::Inline);
                if slot == Slot::WholeNote
                    && let Some(other) = self.surfaces.iter().find(|s| s.slot == Slot::WholeNote)
                {
                    let message = if &other.owner == agent {
                        format!(
                            "The note already shows your whole-note view \"{}\". Update that one, or delete it first.",
                            other.id
                        )
                    } else {
                        "The note already shows another whole-note view. Only one can replace the page at a time.".to_string()
                    };
                    return Err(err(ErrorCode::Integrity, &id, at_body, message).into());
                }
                let mut surface = Surface {
                    id: id.clone(),
                    owner: agent.clone(),
                    slot,
                    catalog: m.catalog(),
                    send_data_model: m.send_data_model,
                    components: BTreeMap::new(),
                    data_model: Value::Object(m.data_model.clone().unwrap_or_default()),
                    saved_values: m.values.clone(),
                };
                check_data_size(
                    &id,
                    &surface.data_model,
                    0,
                    &ptr(&at_body, "dataModel"),
                    &self.limits,
                )?;
                merge(
                    &mut surface,
                    &m.components,
                    &ptr(&at_body, "components"),
                    &self.limits,
                )?;
                self.surfaces.push(surface);
                Ok(Change::Created { surface_id: id })
            }
            Message::UpdateComponents(m) => {
                let i = self.owned(agent, msg, at)?;
                let limits = self.limits;
                merge(
                    &mut self.surfaces[i],
                    &m.components,
                    &ptr(&at_body, "components"),
                    &limits,
                )?;
                Ok(Change::ComponentsUpdated {
                    surface_id: id,
                    ids: m.components.iter().map(|c| c.id.clone()).collect(),
                })
            }
            Message::UpdateDataModel(m) => {
                let i = self.owned(agent, msg, at)?;
                let before = json_len(&self.surfaces[i].data_model);
                set_pointer(&mut self.surfaces[i].data_model, &m.tokens, m.value.clone()).map_err(
                    |why| err(ErrorCode::ValidationFailed, &id, ptr(&at_body, "path"), why),
                )?;
                check_data_size(
                    &id,
                    &self.surfaces[i].data_model,
                    before,
                    &ptr(&at_body, "value"),
                    &self.limits,
                )?;
                Ok(Change::DataModelUpdated {
                    surface_id: id,
                    path: m.path.clone(),
                })
            }
            Message::DeleteSurface(_) => {
                let Some(i) = self.index_of(&id) else {
                    return Ok(Change::Ignored { surface_id: id });
                };
                if &self.surfaces[i].owner != agent {
                    return Err(not_yours(&id, &at_body).into());
                }
                self.surfaces.remove(i);
                Ok(Change::Deleted { surface_id: id })
            }
        }
    }
}

/// Refuses a data model over [`Limits::max_data_model_bytes`], unless the change made it
/// smaller than it was (`before`), so an agent can always clear data out of a surface that went
/// over, for example after the user typed a lot into its fields.
fn check_data_size(
    surface_id: &str,
    model: &Value,
    before: usize,
    at: &str,
    limits: &Limits,
) -> Result<(), UiError> {
    let max = limits.max_data_model_bytes;
    let len = json_len(model);
    if len <= max || len < before {
        return Ok(());
    }
    Err(err(
        ErrorCode::LimitExceeded,
        surface_id,
        at,
        format!(
            "Surface \"{surface_id}\"'s data model would be {} after this change; a surface's data model can hold at most {}. Remove values the surface no longer shows (updateDataModel with that path and \"value\": null), or send less data.",
            size(len),
            size(max)
        ),
    ))
}

/// Length of `v` as compact JSON, without building the string.
pub(crate) fn json_len(v: &Value) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    // Writing a `Value` into a counter can't fail; if it ever did, count what was written.
    let _ = serde_json::to_writer(&mut c, v);
    c.0
}

/// A byte count for an error message: bytes when small, else KB rounded up.
fn size(bytes: usize) -> String {
    if bytes < 10 * 1024 {
        format!("{bytes} bytes")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn err(code: ErrorCode, surface: &str, path: impl Into<String>, msg: impl Into<String>) -> UiError {
    UiError::new(code, path, msg).with_surface(surface)
}

fn not_yours(id: &str, at: &str) -> UiError {
    err(
        ErrorCode::PermissionDenied,
        id,
        at,
        format!(
            "Surface \"{id}\" belongs to another agent. You can only change surfaces you created; pick another surfaceId."
        ),
    )
}

/// Adds or replaces components, then checks catalogs, slot rules, tree shape and limits.
fn merge(
    surface: &mut Surface,
    components: &[Component],
    at: &str,
    limits: &Limits,
) -> Result<(), UiErrors> {
    let mut errors = Vec::new();
    let e = |code, path: String, msg: String| err(code, &surface.id, path, msg);

    for (i, c) in components.iter().enumerate() {
        let cat = c
            .catalog_id
            .as_deref()
            .and_then(Catalog::resolve)
            .unwrap_or(surface.catalog);
        let name = c.type_name();
        if !cat.has_component(name) {
            errors.push(e(
                ErrorCode::Catalog,
                ptr(&ptr(at, i), "component"),
                format!(
                    "{name} is in mindmirror's catalog, not \"{}\". Create the surface with \"catalogId\": \"{}\" or set \"@catalogId\" on this component.",
                    cat.id(),
                    Catalog::Mindmirror.id()
                ),
            ));
        }
        if matches!(c.kind, Kind::Board(_)) && surface.slot != Slot::WholeNote {
            errors.push(e(
                ErrorCode::UnallowedParent,
                ptr(&ptr(at, i), "component"),
                format!(
                    "A Board can only fill a whole-note view, and this surface is in the {} slot. Create a surface with metadata {{\"extensions\": {{\"mindmirror\": {{\"slot\": \"wholeNote\"}}}}}}.",
                    surface.slot.as_str()
                ),
            ));
        }
    }
    if !errors.is_empty() {
        return Err(UiErrors::new(errors));
    }

    let mut next = surface.components.clone();
    for c in components {
        next.insert(c.id.clone(), c.clone());
    }
    let errors = check_tree(&surface.id, &next, at, limits);
    if !errors.is_empty() {
        return Err(UiErrors::new(errors));
    }
    surface.components = next;
    Ok(())
}

/// Checks the whole component map of a surface: count, single parents, no cycles, depth,
/// Board placement and weights.
pub(crate) fn check_tree(
    surface_id: &str,
    comps: &BTreeMap<String, Component>,
    at: &str,
    limits: &Limits,
) -> Vec<UiError> {
    let e = |code, msg: String| err(code, surface_id, at, msg);
    let mut errors = Vec::new();

    if comps.len() > limits.max_components_per_surface {
        errors.push(e(
            ErrorCode::LimitExceeded,
            format!(
                "A surface can hold at most {} components; this would make {}. Use a List template over the data model for long lists.",
                limits.max_components_per_surface,
                comps.len()
            ),
        ));
        return errors;
    }

    let mut parent: HashMap<&str, &str> = HashMap::new();
    for (id, c) in comps {
        for child in c.child_ids() {
            if child == id {
                errors.push(e(
                    ErrorCode::ValidationFailed,
                    format!("Component \"{id}\" lists itself as its own child."),
                ));
                continue;
            }
            if child == "root" {
                errors.push(e(
                    ErrorCode::UnallowedParent,
                    format!("\"root\" is the top of the surface and can't be a child of \"{id}\"."),
                ));
                continue;
            }
            if let Some(first) = parent.get(child) {
                errors.push(e(
                    ErrorCode::ValidationFailed,
                    format!(
                        "Component \"{child}\" is a child of both \"{first}\" and \"{id}\". Each component can appear in one place; give the copy its own id."
                    ),
                ));
                continue;
            }
            parent.insert(child, id);
        }
    }

    for (id, c) in comps {
        if matches!(c.kind, Kind::Board(_)) && id != "root" {
            errors.push(e(
                ErrorCode::UnallowedParent,
                format!(
                    "Board \"{id}\" must be the surface's top component, with the id \"root\"."
                ),
            ));
        }
        if let Kind::Button(b) = &c.kind {
            let mut chars = 0;
            if let Some(why) = face_problem(comps, &b.child, 0, &mut chars) {
                errors.push(e(
                    ErrorCode::ValidationFailed,
                    format!(
                        "Button \"{id}\"'s label can only be Text, Typography, Badge, Icon and Divider, \
in Rows and Columns of those ({MAX_FACE_PARTS} parts each, {MAX_FACE_DEPTH} levels deep, \
{MAX_FACE_CHARS} characters in all): {why}."
                    ),
                ));
            } else if chars > MAX_FACE_CHARS {
                errors.push(e(
                    ErrorCode::ValidationFailed,
                    format!(
                        "Button \"{id}\"'s label is {chars} characters; the limit is {MAX_FACE_CHARS}."
                    ),
                ));
            }
        }
        if c.weight.is_some() {
            let ok = match parent.get(id.as_str()).and_then(|p| comps.get(*p)) {
                Some(p) => matches!(p.kind, Kind::Row(_) | Kind::Column(_)),
                None => id != "root",
            };
            if !ok {
                errors.push(e(
                    ErrorCode::ValidationFailed,
                    format!(
                        "\"weight\" on \"{id}\" only works when its parent is a Row or Column."
                    ),
                ));
            }
        }
    }

    // Each node has at most one parent, so walking up from any node either ends or loops.
    let mut deepest: Option<(&str, usize)> = None;
    let mut cycle_reported: HashSet<&str> = HashSet::new();
    for id in comps.keys() {
        let mut depth = 1;
        let mut cur = id.as_str();
        let mut seen: HashSet<&str> = HashSet::new();
        seen.insert(cur);
        let mut looped = false;
        while let Some(p) = parent.get(cur) {
            if !seen.insert(p) {
                looped = true;
                break;
            }
            depth += 1;
            cur = p;
        }
        if looped {
            if seen.iter().all(|s| !cycle_reported.contains(s)) {
                let mut members: Vec<&str> = seen.iter().copied().collect();
                members.sort_unstable();
                errors.push(e(
                    ErrorCode::ValidationFailed,
                    format!(
                        "Components {} contain each other in a loop. A component can't be inside itself.",
                        members.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", ")
                    ),
                ));
            }
            cycle_reported.extend(seen);
            continue;
        }
        if deepest.is_none_or(|(_, d)| depth > d) {
            deepest = Some((id.as_str(), depth));
        }
    }
    if let Some((id, depth)) = deepest
        && depth > limits.max_depth
    {
        errors.push(e(
            ErrorCode::LimitExceeded,
            format!(
                "\"{id}\" is nested {depth} levels deep; the limit is {}. Flatten the layout.",
                limits.max_depth
            ),
        ));
    }
    errors
}

/// Sets, creates or (with `Null`) deletes the value at `tokens` in `root`.
pub(crate) fn set_pointer(root: &mut Value, tokens: &[String], value: Value) -> Result<(), String> {
    let Some((last, parents)) = tokens.split_last() else {
        // Whole data model; the message parser has made sure it's an object.
        *root = if value.is_null() {
            Value::Object(Map::new())
        } else {
            value
        };
        return Ok(());
    };
    let mut cur = root;
    let mut walked = String::new();
    for t in parents {
        walked = ptr(&walked, t);
        let next = match cur {
            Value::Object(map) => {
                if value.is_null() && !map.contains_key(t) {
                    return Ok(());
                }
                map.entry(t.clone())
                    .or_insert_with(|| Value::Object(Map::new()))
            }
            Value::Array(items) => {
                let len = items.len();
                let idx = index(t, &walked)?;
                match items.get_mut(idx) {
                    Some(v) => v,
                    None if value.is_null() => return Ok(()),
                    None => {
                        return Err(format!(
                            "\"{walked}\" is past the end of the array ({len} items)."
                        ));
                    }
                }
            }
            other => {
                return Err(format!(
                    "Can't go into \"{walked}\": the value before it is {}, not an object or array.",
                    crate::error::type_name(other)
                ));
            }
        };
        cur = next;
    }
    walked = ptr(&walked, last);
    match cur {
        Value::Object(map) => {
            if value.is_null() {
                map.remove(last);
            } else {
                map.insert(last.clone(), value);
            }
            Ok(())
        }
        Value::Array(items) => {
            if last == "-" {
                if !value.is_null() {
                    items.push(value);
                }
                return Ok(());
            }
            let idx = index(last, &walked)?;
            if value.is_null() {
                if idx < items.len() {
                    items.remove(idx);
                }
            } else if idx < items.len() {
                items[idx] = value;
            } else if idx == items.len() {
                items.push(value);
            } else {
                return Err(format!(
                    "\"{walked}\" is past the end of the array ({} items). Use \"-\" to append.",
                    items.len()
                ));
            }
            Ok(())
        }
        other => Err(format!(
            "Can't set \"{walked}\": the value above it is {}, not an object or array.",
            crate::error::type_name(other)
        )),
    }
}

fn index(t: &str, walked: &str) -> Result<usize, String> {
    if t == "0" || (!t.starts_with('0') && !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())) {
        t.parse()
            .map_err(|_| format!("\"{walked}\" has an array index that's too large."))
    } else {
        Err(format!(
            "\"{walked}\" goes into an array, so \"{t}\" must be an index like 0 or 3."
        ))
    }
}

/// Why the component `id` can't be (part of) a Button's label, if it can't. Components that
/// haven't arrived yet pass; the renderer skips them until they do. Adds the label's literal
/// characters to `chars`.
fn face_problem(
    comps: &BTreeMap<String, Component>,
    id: &str,
    depth: usize,
    chars: &mut usize,
) -> Option<String> {
    let c = comps.get(id)?;
    if depth > MAX_FACE_DEPTH {
        return Some(format!(
            "\"{id}\" is more than {MAX_FACE_DEPTH} levels deep"
        ));
    }
    // As the renderer counts them: words cleaned of hidden marks, one space between.
    let before = *chars;
    let mut count = |s: &DynString| {
        if let DynString::Literal(t) = s {
            for w in t.split_whitespace() {
                let n = w
                    .chars()
                    .filter(|c| !c.is_control() && !crate::value::hides_text(*c))
                    .count();
                if n > 0 {
                    *chars += n + usize::from(*chars > 0);
                }
            }
        }
    };
    match &c.kind {
        Kind::Text(_) | Kind::Kit(KitKind::Typography(_)) | Kind::Kit(KitKind::Badge(_)) => {
            let text = match &c.kind {
                Kind::Text(t) => &t.text,
                Kind::Kit(KitKind::Typography(t)) => &t.text,
                Kind::Kit(KitKind::Badge(b)) => &b.text,
                _ => return None,
            };
            count(text);
            // Words of hidden marks only would draw nothing, so the button would show its note.
            if matches!(text, DynString::Literal(_)) && *chars == before {
                return Some(format!("\"{id}\" has no words to show"));
            }
        }
        Kind::Icon(_) | Kind::Divider { .. } => {}
        Kind::Row(f) | Kind::Column(f) => match &f.children {
            ChildList::Static(ids) if !ids.is_empty() && ids.len() <= MAX_FACE_PARTS => {
                return ids
                    .iter()
                    .find_map(|i| face_problem(comps, i, depth + 1, chars));
            }
            ChildList::Static(_) => {
                return Some(format!("\"{id}\" holds 1 to {MAX_FACE_PARTS} parts"));
            }
            _ => return Some(format!("\"{id}\" repeats a template")),
        },
        other => {
            let name = other.type_name();
            let a = if name.starts_with(['A', 'E', 'I', 'O', 'U']) {
                "an"
            } else {
                "a"
            };
            return Some(format!("\"{id}\" is {a} {name}"));
        }
    }
    None
}
