//! A2UI v1.0 agent-to-renderer messages, as mindmirror accepts them.

use serde_json::{Map, Value};

use crate::catalog::{self, Catalog};
use crate::component::{Component, component, extensions};
use crate::error::{Cx, ErrorCode, ptr, type_name};
use crate::read::{Obj, list, short};
use crate::value::pointer_tokens;

/// Where a surface sits in the note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// Inside the answer block under the ask. The default.
    Inline,
    /// The narrow column beside the note.
    Margin,
    /// A view that takes the place of the page, like a board.
    WholeNote,
}

impl Slot {
    pub const NAMES: &'static [&'static str] = &["inline", "margin", "wholeNote"];

    pub fn parse(s: &str) -> Option<Slot> {
        match s {
            "inline" => Some(Slot::Inline),
            "margin" => Some(Slot::Margin),
            "wholeNote" => Some(Slot::WholeNote),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Slot::Inline => "inline",
            Slot::Margin => "margin",
            Slot::WholeNote => "wholeNote",
        }
    }
}

/// One message from an agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    CreateSurface(CreateSurface),
    UpdateComponents(UpdateComponents),
    UpdateDataModel(UpdateDataModel),
    DeleteSurface(DeleteSurface),
}

impl Message {
    pub fn surface_id(&self) -> &str {
        match self {
            Message::CreateSurface(m) => &m.surface_id,
            Message::UpdateComponents(m) => &m.surface_id,
            Message::UpdateDataModel(m) => &m.surface_id,
            Message::DeleteSurface(m) => &m.surface_id,
        }
    }

    /// The message's key, like `"createSurface"`.
    pub fn key(&self) -> &'static str {
        match self {
            Message::CreateSurface(_) => "createSurface",
            Message::UpdateComponents(_) => "updateComponents",
            Message::UpdateDataModel(_) => "updateDataModel",
            Message::DeleteSurface(_) => "deleteSurface",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CreateSurface {
    pub surface_id: String,
    /// The catalog the agent named, if any. Surfaces without one use mindmirror's catalog.
    pub catalog_id: Option<String>,
    pub send_data_model: bool,
    /// Components sent with the surface (may be empty).
    pub components: Vec<Component>,
    /// The initial data model, if sent.
    pub data_model: Option<Map<String, Value>>,
    /// The slot named in `metadata.extensions.mindmirror.slot`, if any.
    pub slot: Option<Slot>,
    /// `metadata`, kept as sent.
    pub metadata: Option<Value>,
    /// `metadata.extensions.mindmirror.values`: what the user left in unbound inputs drawn
    /// inside list templates, by instance (`item@0`), as mindmirror writes it into a kept card.
    pub values: Map<String, Value>,
}

/// The most saved input values one surface may carry.
pub const MAX_SAVED_VALUES: usize = 1000;

impl CreateSurface {
    /// The catalog this surface resolves against.
    pub fn catalog(&self) -> Catalog {
        self.catalog_id
            .as_deref()
            .and_then(Catalog::resolve)
            .unwrap_or(Catalog::Mindmirror)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateComponents {
    pub surface_id: String,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateDataModel {
    pub surface_id: String,
    /// The pointer as sent (`"/"` when omitted).
    pub path: String,
    /// The pointer split into unescaped tokens. Empty means the whole data model.
    pub tokens: Vec<String>,
    /// The new value. `Null` deletes the key at `path`.
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeleteSurface {
    pub surface_id: String,
}

const SUPPORTED: &[&str] = &[
    "createSurface",
    "updateComponents",
    "updateDataModel",
    "deleteSurface",
];
const UNSUPPORTED: &[&str] = &["callRendererFunction", "agentFunctionResponse"];

/// Longest surface id accepted.
pub const MAX_SURFACE_ID_LEN: usize = 128;

/// Reads one message. `path` is its pointer in the payload (`""` for a lone message).
pub(crate) fn message(cx: &mut Cx, path: &str, v: &Value) -> Option<Message> {
    cx.surface = None;
    let Value::Object(map) = v else {
        cx.push(
            ErrorCode::Parse,
            path,
            format!(
                "Each A2UI message must be a JSON object like {{\"version\": \"1.0\", \"createSurface\": {{...}}}}, not {}.",
                type_name(v)
            ),
        );
        return None;
    };

    let keys: Vec<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|k| *k != "version")
        .collect();
    let kinds: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|k| SUPPORTED.contains(k) || UNSUPPORTED.contains(k))
        .collect();

    // Read the surface id early so every later problem names it.
    if let [kind] = kinds.as_slice()
        && let Some(Value::String(id)) = map.get(*kind).and_then(|b| b.get("surfaceId"))
    {
        cx.surface = Some(id.clone());
    }

    match map.get("version") {
        Some(Value::String(s)) if s == "1.0" => {}
        Some(other) => cx.invalid(
            ptr(path, "version"),
            format!("\"version\" must be \"1.0\"; got {}.", short(other)),
        ),
        None => cx.invalid(path, "Add \"version\": \"1.0\" to every message."),
    }

    let kind = match kinds.as_slice() {
        [one] => *one,
        [] => {
            cx.push(
                ErrorCode::Parse,
                path,
                format!("A message needs exactly one of {}.", list(SUPPORTED)),
            );
            return None;
        }
        many => {
            cx.push(
                ErrorCode::Parse,
                path,
                format!(
                    "A message holds exactly one of {}; this one has {}. Send them as separate messages in an array.",
                    list(SUPPORTED),
                    list(many)
                ),
            );
            return None;
        }
    };
    for k in &keys {
        if *k != kind {
            cx.invalid(
                ptr(path, k),
                format!("A message has only \"version\" and \"{kind}\"; remove \"{k}\"."),
            );
        }
    }
    if UNSUPPORTED.contains(&kind) {
        cx.push(
            ErrorCode::Unsupported,
            ptr(path, kind),
            format!(
                "mindmirror doesn't support \"{kind}\" yet. Use {}.",
                list(SUPPORTED)
            ),
        );
        return None;
    }

    let body = map.get(kind)?;
    let at = ptr(path, kind);
    match kind {
        "createSurface" => create_surface(cx, &at, body).map(Message::CreateSurface),
        "updateComponents" => update_components(cx, &at, body).map(Message::UpdateComponents),
        "updateDataModel" => update_data_model(cx, &at, body).map(Message::UpdateDataModel),
        "deleteSurface" => delete_surface(cx, &at, body).map(Message::DeleteSurface),
        _ => None,
    }
}

fn surface_id(cx: &mut Cx, o: &mut Obj) -> Option<String> {
    let v = o.require(cx, "surfaceId")?;
    match v {
        Value::String(s)
            if !s.trim().is_empty()
                && s.chars().count() <= MAX_SURFACE_ID_LEN
                && !s.chars().any(char::is_control) =>
        {
            Some(s.clone())
        }
        Value::String(_) => {
            cx.invalid(
                o.at("surfaceId"),
                format!(
                    "\"surfaceId\" must be 1 to {MAX_SURFACE_ID_LEN} characters with no control characters."
                ),
            );
            None
        }
        other => {
            cx.invalid(
                o.at("surfaceId"),
                format!("\"surfaceId\" must be a string, not {}.", type_name(other)),
            );
            None
        }
    }
}

fn components(cx: &mut Cx, path: &str, v: &Value) -> Option<Vec<Component>> {
    let Value::Array(items) = v else {
        cx.invalid(
            path,
            format!(
                "\"components\" must be an array of components, not {}.",
                type_name(v)
            ),
        );
        return None;
    };
    if items.is_empty() {
        cx.invalid(path, "\"components\" can't be empty.");
        return None;
    }
    let before = cx.errors.len();
    let mut out: Vec<Component> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let at = ptr(path, i);
        if let Some(c) = component(cx, &at, item) {
            if out.iter().any(|x| x.id == c.id) {
                cx.invalid(
                    ptr(&at, "id"),
                    format!(
                        "The id \"{}\" is used twice in this list. Ids must be unique on a surface.",
                        c.id
                    ),
                );
                continue;
            }
            out.push(c);
        }
    }
    (cx.errors.len() == before).then_some(out)
}

fn create_surface(cx: &mut Cx, path: &str, v: &Value) -> Option<CreateSurface> {
    let mut o = Obj::new(cx, path, v, "createSurface")?;
    let surface_id = surface_id(cx, &mut o);
    let catalog_id = o.string(cx, "catalogId");
    if let Some(id) = &catalog_id
        && Catalog::resolve(id).is_none()
    {
        cx.push(
            ErrorCode::Catalog,
            o.at("catalogId"),
            format!(
                "Unknown catalog \"{id}\". Use {}, or leave it out.",
                catalog::known_catalogs()
            ),
        );
    }
    let send_data_model = o.boolean(cx, "sendDataModel").unwrap_or(false);
    let comps = match o.get("components") {
        Some(c) => components(cx, &o.at("components"), c),
        None => Some(Vec::new()),
    };
    let data_model = match o.get("dataModel") {
        None => Some(None),
        Some(Value::Object(m)) => Some(Some(m.clone())),
        Some(other) => {
            cx.invalid(
                o.at("dataModel"),
                format!("\"dataModel\" must be an object, not {}.", type_name(other)),
            );
            None
        }
    };
    let (metadata, slot, values) = match o.get("metadata") {
        None => (None, Some(None), Map::new()),
        Some(m) => {
            let at = o.at("metadata");
            match surface_metadata(cx, &at, m) {
                Some((slot, values)) => (Some(m.clone()), Some(slot), values),
                None => (None, None, Map::new()),
            }
        }
    };
    o.finish(cx);
    Some(CreateSurface {
        surface_id: surface_id?,
        catalog_id,
        send_data_model,
        components: comps?,
        data_model: data_model?,
        slot: slot?,
        metadata,
        values,
    })
}

/// Checks `metadata` and returns the slot from `extensions.mindmirror.slot` and the saved
/// input values from `extensions.mindmirror.values`.
fn surface_metadata(
    cx: &mut Cx,
    path: &str,
    v: &Value,
) -> Option<(Option<Slot>, Map<String, Value>)> {
    let mut o = Obj::new(cx, path, v, "\"metadata\"")?;
    let ext = o.get("extensions");
    let ext_at = o.at("extensions");
    o.finish(cx);
    let Some(ext) = ext else {
        return Some((None, Map::new()));
    };
    extensions(cx, &ext_at, ext)?;
    let Some(mm) = ext.get("mindmirror") else {
        return Some((None, Map::new()));
    };
    let mm_at = ptr(&ext_at, "mindmirror");
    let mut mo = Obj::new(cx, &mm_at, mm, "The mindmirror extension")?;
    let slot = mo.get("slot");
    let slot_at = mo.at("slot");
    let values = mo.get("values");
    let values_at = mo.at("values");
    mo.finish(cx);
    let values = match values {
        None => Some(Map::new()),
        Some(v) => saved_values(cx, &values_at, v),
    };
    let slot = match slot {
        None => Some(None),
        Some(Value::String(s)) => match Slot::parse(s) {
            Some(slot) => Some(Some(slot)),
            None => {
                cx.push(
                    ErrorCode::PermissionDenied,
                    slot_at,
                    format!(
                        "Surfaces can go only in the {} slot; \"{s}\" isn't one.",
                        list(Slot::NAMES)
                    ),
                );
                None
            }
        },
        Some(other) => {
            cx.invalid(
                slot_at,
                format!("\"slot\" must be a string, not {}.", type_name(other)),
            );
            None
        }
    };
    Some((slot?, values?))
}

/// Reads `values`: input instance (`item@0`, a component id and its list indices) to value.
fn saved_values(cx: &mut Cx, path: &str, v: &Value) -> Option<Map<String, Value>> {
    let Value::Object(m) = v else {
        cx.invalid(
            path.to_owned(),
            format!("\"values\" must be an object, not {}.", type_name(v)),
        );
        return None;
    };
    if m.len() > MAX_SAVED_VALUES {
        cx.invalid(
            path.to_owned(),
            format!(
                "\"values\" has {} entries; the most is {MAX_SAVED_VALUES}.",
                m.len()
            ),
        );
        return None;
    }
    let mut ok = true;
    for key in m.keys() {
        if !is_instance_key(key) {
            ok = false;
            cx.invalid(
                ptr(path, key),
                format!(
                    "\"{}\" isn't an input instance. Use a component id followed by its list indices, like \"qty@0\".",
                    key.chars().take(40).collect::<String>()
                ),
            );
        }
    }
    ok.then(|| m.clone())
}

/// `id@0@2`: a component id, then one `@index` for each list template it is drawn inside.
pub(crate) fn is_instance_key(s: &str) -> bool {
    let mut parts = s.split('@');
    let id_ok = parts.next().is_some_and(crate::read::is_component_id);
    let mut any = false;
    for p in parts {
        any = true;
        if p.is_empty()
            || !p.bytes().all(|b| b.is_ascii_digit())
            || (p.len() > 1 && p.starts_with('0'))
        {
            return false;
        }
    }
    id_ok && any
}

fn update_components(cx: &mut Cx, path: &str, v: &Value) -> Option<UpdateComponents> {
    let mut o = Obj::new(cx, path, v, "updateComponents")?;
    let surface_id = surface_id(cx, &mut o);
    let comps = o
        .require(cx, "components")
        .and_then(|c| components(cx, &o.at("components"), c));
    o.finish(cx);
    Some(UpdateComponents {
        surface_id: surface_id?,
        components: comps?,
    })
}

fn update_data_model(cx: &mut Cx, path: &str, v: &Value) -> Option<UpdateDataModel> {
    let mut o = Obj::new(cx, path, v, "updateDataModel")?;
    let surface_id = surface_id(cx, &mut o);
    let p = o.string(cx, "path").unwrap_or_else(|| "/".to_string());
    let tokens = match pointer_tokens(&p) {
        Ok(t) => Some(t),
        Err(why) => {
            cx.invalid(o.at("path"), why);
            None
        }
    };
    let value = o.require(cx, "value").cloned();
    o.finish(cx);
    let tokens = tokens?;
    let value = value?;
    if tokens.is_empty() && !value.is_object() {
        cx.invalid(
            ptr(path, "value"),
            format!(
                "Replacing the whole data model needs an object; got {}. To change one value, set \"path\".",
                type_name(&value)
            ),
        );
        return None;
    }
    Some(UpdateDataModel {
        surface_id: surface_id?,
        path: p,
        tokens,
        value,
    })
}

fn delete_surface(cx: &mut Cx, path: &str, v: &Value) -> Option<DeleteSurface> {
    let mut o = Obj::new(cx, path, v, "deleteSurface")?;
    let surface_id = surface_id(cx, &mut o);
    o.finish(cx);
    Some(DeleteSurface {
        surface_id: surface_id?,
    })
}
