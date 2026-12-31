//! The typed component model the renderer maps to rune-kit.

mod basic;
pub(crate) mod board;
pub(crate) mod canvas;
mod dates;
pub mod kit;

use serde_json::Value;

use self::basic::kind;
use self::board::Board;
use self::canvas::Canvas;
use crate::catalog::{self, Catalog};
use crate::error::{Cx, ErrorCode, ptr, type_name};
use crate::read::{Obj, component_id, list};
use crate::value::{
    Accessibility, Action, CheckRule, ChildList, DataPath, DynBool, DynNumber, DynString,
    DynStringList, FunctionCall, accessibility, action, checks, child_list, dyn_string,
};

/// One component of a surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub id: String,
    /// `@catalogId`, when the component names its own catalog.
    pub catalog_id: Option<String>,
    pub accessibility: Option<Accessibility>,
    /// Flex weight inside a Row or Column.
    pub weight: Option<f64>,
    /// `@checks`, on inputs and buttons only.
    pub checks: Vec<CheckRule>,
    /// `@metadata`, kept as sent.
    pub metadata: Option<Value>,
    pub kind: Kind,
    /// The component's JSON exactly as it was sent and checked, so a surface can be written back
    /// out ([`crate::Surface::snapshot`]).
    pub raw: Value,
}

impl Component {
    /// The catalog component name, like `"Text"`.
    pub fn type_name(&self) -> &'static str {
        self.kind.type_name()
    }

    /// Ids of the components this one contains, in order. For a template, the template's id.
    pub fn child_ids(&self) -> Vec<&str> {
        match &self.kind {
            Kind::Row(c) | Kind::Column(c) => c.children.ids(),
            Kind::List(l) => l.children.ids(),
            Kind::Card { child } | Kind::Button(Button { child, .. }) => vec![child.as_str()],
            Kind::Kit(k) => k.child_ids(),
            _ => Vec::new(),
        }
    }
}

/// How deep, and how many parts wide, a Button's label may be: Text, Typography, Badge, Icon
/// and Divider, in Rows and Columns of those.
pub const MAX_FACE_DEPTH: usize = 4;
pub const MAX_FACE_PARTS: usize = 8;
/// The most characters a Button's label shows, all its words together.
pub const MAX_FACE_CHARS: usize = 200;

/// The component itself, by catalog type.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "a surface holds at most a few hundred components, so the room a small one leaves \
              unused is little, and a Box would cost every kit component an allocation"
)]
pub enum Kind {
    Text(Text),
    Row(Flex),
    Column(Flex),
    Card {
        child: String,
    },
    Divider {
        axis: Axis,
    },
    Icon(IconName),
    Button(Button),
    CheckBox(CheckBox),
    ChoicePicker(ChoicePicker),
    TextField(TextField),
    Slider(Slider),
    DateTimeInput(DateTimeInput),
    List(ListView),
    Image(Image),
    Board(Board),
    Table(crate::table::Table),
    Canvas(Canvas),
    /// A component from mindmirror's kit ([`kit::KIT`]).
    Kit(kit::KitKind),
}

impl Kind {
    pub fn type_name(&self) -> &'static str {
        match self {
            Kind::Text(_) => "Text",
            Kind::Row(_) => "Row",
            Kind::Column(_) => "Column",
            Kind::Card { .. } => "Card",
            Kind::Divider { .. } => "Divider",
            Kind::Icon(_) => "Icon",
            Kind::Button(_) => "Button",
            Kind::CheckBox(_) => "CheckBox",
            Kind::ChoicePicker(_) => "ChoicePicker",
            Kind::TextField(_) => "TextField",
            Kind::Slider(_) => "Slider",
            Kind::DateTimeInput(_) => "DateTimeInput",
            Kind::List(_) => "List",
            Kind::Image(_) => "Image",
            Kind::Board(_) => "Board",
            Kind::Table(_) => "Table",
            Kind::Canvas(_) => "Canvas",
            Kind::Kit(k) => k.type_name(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: DynString,
    pub variant: TextVariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextVariant {
    Body,
    Caption,
}

/// Row and Column.
#[derive(Debug, Clone, PartialEq)]
pub struct Flex {
    pub children: ChildList,
    pub justify: Justify,
    pub align: Align,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq)]
pub enum IconName {
    /// One of [`catalog::ICON_NAMES`].
    Named(String),
    /// An SVG path string.
    SvgPath(DynString),
    /// A name read from the data model.
    Path(DataPath),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub child: String,
    pub variant: ButtonVariant,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Default,
    Primary,
    Borderless,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckBox {
    pub label: DynString,
    pub value: DynBool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChoicePicker {
    pub label: Option<DynString>,
    pub variant: ChoiceVariant,
    pub options: Vec<ChoiceOption>,
    pub value: DynStringList,
    pub display_style: ChoiceStyle,
    pub filterable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceVariant {
    MutuallyExclusive,
    MultipleSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceStyle {
    Checkbox,
    Chips,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceOption {
    pub label: DynString,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextField {
    pub label: DynString,
    pub value: DynString,
    pub placeholder: Option<DynString>,
    pub variant: TextFieldVariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFieldVariant {
    ShortText,
    LongText,
    Number,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slider {
    pub label: Option<DynString>,
    pub min: f64,
    pub max: f64,
    pub value: DynNumber,
    pub steps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DateTimeInput {
    pub value: DynString,
    pub enable_date: bool,
    pub enable_time: bool,
    pub min: Option<DynString>,
    pub max: Option<DynString>,
    pub label: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListView {
    pub children: ChildList,
    pub direction: Direction,
    pub align: Align,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub source: ImageSource,
    pub fit: ImageFit,
    pub variant: ImageVariant,
}

/// Where an image comes from. mindmirror v1 draws local files only.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageSource {
    /// A path relative to the note's folder, already checked with [`check_local_image_path`].
    Local(String),
    /// A path read from the data model. Check the resolved value with
    /// [`check_local_image_path`] before loading it.
    Path(DataPath),
    /// A string-returning function call. Check the result the same way.
    Call(FunctionCall),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFit {
    Contain,
    Cover,
    Fill,
    None,
    ScaleDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageVariant {
    Icon,
    Avatar,
    SmallFeature,
    MediumFeature,
    LargeFeature,
    Header,
}

/// Checks an image path: relative to the note's folder, no scheme, no `..`.
pub fn check_local_image_path(s: &str) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err("The image path is empty.".into());
    }
    if s.chars().any(char::is_control) {
        return Err("The image path has control characters.".into());
    }
    if let Some(colon) = s.find(':') {
        let scheme = &s[..colon];
        if !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return Err(format!(
                "mindmirror shows local images only, so \"{s}\" can't be used. Save the image beside the note (for example in its assets folder) and give a relative path like \"assets/chart.png\"."
            ));
        }
    }
    if s.starts_with('/') || s.starts_with('\\') || s.starts_with('~') {
        return Err(format!(
            "\"{s}\" is an absolute path. Give a path relative to the note's folder, like \"assets/chart.png\"."
        ));
    }
    if s.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(format!(
            "\"{s}\" goes outside the note's folder with \"..\". Use a path inside it."
        ));
    }
    Ok(())
}

/// Reads one component object. `path` points at it in the payload.
pub(crate) fn component(cx: &mut Cx, path: &str, v: &Value) -> Option<Component> {
    let Value::Object(map) = v else {
        cx.invalid(
            path,
            format!("A component must be a JSON object, not {}.", type_name(v)),
        );
        return None;
    };
    let id = match map.get("id") {
        Some(idv) => component_id(cx, &ptr(path, "id"), idv),
        None => {
            cx.invalid(path, "A component needs an \"id\".");
            None
        }
    };
    let name = match map.get("component") {
        Some(Value::String(s)) => s.as_str(),
        Some(other) => {
            cx.invalid(
                ptr(path, "component"),
                format!(
                    "\"component\" must be a component name like \"Text\", not {}.",
                    type_name(other)
                ),
            );
            return None;
        }
        None => {
            cx.invalid(
                path,
                "A component needs \"component\", its type, like \"Text\" or \"Column\".",
            );
            return None;
        }
    };
    let what = format!("{name} \"{}\"", id.as_deref().unwrap_or("?"));
    if name == "Surface" {
        cx.invalid(
            ptr(path, "component"),
            "\"Surface\" is made for you by createSurface. Give your top component the id \"root\" instead.",
        );
        return None;
    }
    if catalog::NOT_IN_V1.contains(&name) {
        cx.push(
            ErrorCode::Catalog,
            ptr(path, "component"),
            format!(
                "{name} isn't available in mindmirror yet. Use {}.",
                available()
            ),
        );
        return None;
    }
    if !catalog::BASIC_COMPONENTS.contains(&name)
        && !catalog::MINDMIRROR_COMPONENTS.contains(&name)
        && kit::spec(name).is_none()
    {
        cx.push(
            ErrorCode::Catalog,
            ptr(path, "component"),
            format!("Unknown component \"{name}\". Use {}.", available()),
        );
        return None;
    }

    let mut o = Obj::new(cx, path, v, &what)?;
    o.get("id");
    o.get("component");

    let catalog_id = o.string(cx, "@catalogId");
    if let Some(cid) = &catalog_id
        && Catalog::resolve(cid).is_none()
    {
        cx.push(
            ErrorCode::Catalog,
            o.at("@catalogId"),
            format!(
                "Unknown catalog \"{cid}\". Use {}.",
                catalog::known_catalogs()
            ),
        );
    }
    let acc = o
        .get("@accessibility")
        .and_then(|a| accessibility(cx, &ptr(path, "@accessibility"), a));
    let metadata = o
        .get("@metadata")
        .and_then(|m| metadata(cx, &ptr(path, "@metadata"), m));
    let weight = o.number(cx, "weight");
    if let Some(w) = weight
        && w < 0.0
    {
        cx.invalid(o.at("weight"), "\"weight\" can't be negative.");
    }
    let checks =
        if catalog::CHECKABLE.contains(&name) || kit::spec(name).is_some_and(|s| s.checkable) {
            o.get("@checks")
                .and_then(|c| checks(cx, &ptr(path, "@checks"), c))
                .unwrap_or_default()
        } else {
            Vec::new()
        };

    let before = cx.errors.len();
    let kind = kind(cx, &mut o, name);
    o.finish(cx);
    if cx.errors.len() > before {
        return None;
    }
    Some(Component {
        id: id?,
        catalog_id,
        accessibility: acc,
        weight,
        checks,
        metadata,
        kind: kind?,
        raw: v.clone(),
    })
}

fn available() -> String {
    let mut names: Vec<&str> = catalog::BASIC_COMPONENTS.to_vec();
    names.extend_from_slice(catalog::MINDMIRROR_COMPONENTS);
    names.extend(kit::names());
    list(&names)
}

fn metadata(cx: &mut Cx, path: &str, v: &Value) -> Option<Value> {
    let mut o = Obj::new(cx, path, v, "\"@metadata\"")?;
    let ext = o.get("extensions");
    let ext_at = o.at("extensions");
    o.finish(cx);
    if let Some(ext) = ext {
        extensions(cx, &ext_at, ext)?;
    }
    Some(v.clone())
}

pub(crate) fn extensions(cx: &mut Cx, path: &str, v: &Value) -> Option<()> {
    let Value::Object(map) = v else {
        cx.invalid(
            path,
            format!("\"extensions\" must be an object, not {}.", type_name(v)),
        );
        return None;
    };
    for k in map.keys() {
        if !crate::read::is_component_id(k) {
            cx.invalid(
                ptr(path, k),
                format!("Extension keys must be identifiers (letters, digits, _); \"{k}\" is not."),
            );
            return None;
        }
    }
    Some(())
}

fn required_string(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<DynString> {
    let v = o.require(cx, key)?;
    dyn_string(cx, &o.at(key), key, v)
}

fn optional_string(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<DynString> {
    let v = o.get(key)?;
    dyn_string(cx, &o.at(key), key, v)
}

/// An action under `key` that has to be an event: `Some(None)` when it's optional and left
/// out, `None` when it's missing or bad. `sentence` is the error for one that calls a function.
fn event_action(
    cx: &mut Cx,
    o: &mut Obj,
    key: &'static str,
    required: bool,
    sentence: std::fmt::Arguments,
) -> Option<Option<Action>> {
    let v = if required {
        o.require(cx, key)
    } else {
        o.get(key)
    };
    let Some(v) = v else {
        return if required { None } else { Some(None) };
    };
    let at = o.at(key);
    match action(cx, &at, v)? {
        Action::Call(_) => {
            cx.invalid(at, sentence.to_string());
            None
        }
        ev => Some(Some(ev)),
    }
}

fn child(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<String> {
    let v = o.require(cx, key)?;
    component_id(cx, &o.at(key), v)
}

fn children(cx: &mut Cx, o: &mut Obj) -> Option<ChildList> {
    let v = o.require(cx, "children")?;
    child_list(cx, &o.at("children"), v)
}

/// Which way a List or a RadioGroup runs; down the page unless it says otherwise.
fn direction(cx: &mut Cx, o: &mut Obj) -> Direction {
    match o.choice(cx, "direction", &["vertical", "horizontal"], "vertical") {
        "horizontal" => Direction::Horizontal,
        _ => Direction::Vertical,
    }
}

fn align(cx: &mut Cx, o: &mut Obj) -> Align {
    match o.choice(
        cx,
        "align",
        &["start", "center", "end", "stretch"],
        "stretch",
    ) {
        "start" => Align::Start,
        "center" => Align::Center,
        "end" => Align::End,
        _ => Align::Stretch,
    }
}
