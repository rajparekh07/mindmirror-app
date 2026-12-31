//! The component catalog mindmirror v1 accepts: a subset of the A2UI v1.0 basic catalog plus
//! mindmirror's own `Board`, `Table` and `Canvas`, and its component kit ([`crate::kit`]).

/// The A2UI v1.0 basic catalog. Surfaces using it get the basic subset below, without
/// mindmirror's own components.
pub const BASIC_CATALOG_ID: &str =
    "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";

/// mindmirror's catalog: the basic subset plus [`MINDMIRROR_COMPONENTS`] and the kit. Surfaces
/// that name no catalog use it.
pub const MINDMIRROR_CATALOG_ID: &str = "mindmirror:catalog/v1";

/// A catalog mindmirror knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Catalog {
    Basic,
    Mindmirror,
}

impl Catalog {
    pub fn resolve(id: &str) -> Option<Catalog> {
        match id {
            BASIC_CATALOG_ID => Some(Catalog::Basic),
            MINDMIRROR_CATALOG_ID => Some(Catalog::Mindmirror),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Catalog::Basic => BASIC_CATALOG_ID,
            Catalog::Mindmirror => MINDMIRROR_CATALOG_ID,
        }
    }

    pub fn has_component(self, name: &str) -> bool {
        BASIC_COMPONENTS.contains(&name)
            || (self == Catalog::Mindmirror
                && (MINDMIRROR_COMPONENTS.contains(&name)
                    || crate::component::kit::spec(name).is_some()))
    }
}

pub(crate) fn known_catalogs() -> String {
    format!("\"{MINDMIRROR_CATALOG_ID}\" or \"{BASIC_CATALOG_ID}\"")
}

/// mindmirror's own components: `Board` (the note as columns of cards), `Table` (rows of values
/// under column headings) and `Canvas` (an SVG drawing, optionally driven by a sandboxed script,
/// for anything the other components can't build).
pub const MINDMIRROR_COMPONENTS: &[&str] = &["Board", "Table", "Canvas"];

/// Basic-catalog components mindmirror v1 draws.
pub const BASIC_COMPONENTS: &[&str] = &[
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
];

/// Basic-catalog components that wait for a later version. (Tabs is in mindmirror's kit.)
pub const NOT_IN_V1: &[&str] = &["AudioPlayer", "Video", "Modal"];

/// Components that may carry `@checks`.
pub(crate) const CHECKABLE: &[&str] = &[
    "Button",
    "CheckBox",
    "ChoicePicker",
    "TextField",
    "Slider",
    "DateTimeInput",
];

/// Icon names from the basic catalog.
pub const ICON_NAMES: &[&str] = &[
    "accountCircle",
    "add",
    "arrowBack",
    "arrowForward",
    "attachFile",
    "calendarToday",
    "call",
    "camera",
    "check",
    "close",
    "delete",
    "download",
    "edit",
    "event",
    "error",
    "fastForward",
    "favorite",
    "favoriteOff",
    "folder",
    "help",
    "home",
    "info",
    "locationOn",
    "lock",
    "lockOpen",
    "mail",
    "menu",
    "moreVert",
    "moreHoriz",
    "notificationsOff",
    "notifications",
    "pause",
    "payment",
    "person",
    "phone",
    "photo",
    "play",
    "print",
    "refresh",
    "rewind",
    "search",
    "send",
    "settings",
    "share",
    "shoppingCart",
    "skipNext",
    "skipPrevious",
    "star",
    "starHalf",
    "starOff",
    "stop",
    "upload",
    "visibility",
    "visibilityOff",
    "volumeDown",
    "volumeMute",
    "volumeOff",
    "volumeUp",
    "warning",
];

/// What a function returns, as the catalog declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnType {
    String,
    Number,
    Boolean,
    /// A validation result, which counts as a boolean where one is expected.
    Validation,
    Void,
}

impl ReturnType {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            ReturnType::String => "a string",
            ReturnType::Number => "a number",
            ReturnType::Boolean => "a boolean",
            ReturnType::Validation => "a validation result",
            ReturnType::Void => "nothing",
        }
    }
}

/// How one function argument is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArgKind {
    /// Any dynamic value.
    Any,
    /// A dynamic string.
    Str,
    /// A dynamic number.
    Num,
    /// A dynamic boolean.
    Bool,
    /// An array of two or more dynamic booleans.
    BoolList,
    /// A literal string.
    StrLit,
    /// A literal whole number, zero or more.
    IntLit,
    /// A literal number.
    NumLit,
    /// A web or mail address, or a binding or call that gives one.
    Url,
    /// A string, an array, a binding or a call.
    StrOrArray,
}

pub(crate) struct FunctionSpec {
    pub name: &'static str,
    pub returns: ReturnType,
    pub args: &'static [(&'static str, ArgKind)],
    pub required: &'static [&'static str],
    /// At least one of these must be given (empty: no such rule).
    pub one_of: &'static [&'static str],
    /// Runs only from a user's click.
    pub user_activation: bool,
}

const fn f(
    name: &'static str,
    returns: ReturnType,
    args: &'static [(&'static str, ArgKind)],
    required: &'static [&'static str],
    one_of: &'static [&'static str],
) -> FunctionSpec {
    FunctionSpec {
        name,
        returns,
        args,
        required,
        one_of,
        user_activation: false,
    }
}

use ArgKind as A;
use ReturnType as R;

/// The basic catalog's functions.
pub(crate) const FUNCTIONS: &[FunctionSpec] = &[
    f(
        "required",
        R::Validation,
        &[("value", A::Any)],
        &["value"],
        &[],
    ),
    f(
        "regex",
        R::Validation,
        &[("value", A::Str), ("pattern", A::StrLit)],
        &["value", "pattern"],
        &[],
    ),
    f(
        "length",
        R::Validation,
        &[
            ("value", A::StrOrArray),
            ("min", A::IntLit),
            ("max", A::IntLit),
        ],
        &["value"],
        &["min", "max"],
    ),
    f(
        "numeric",
        R::Validation,
        &[("value", A::Num), ("min", A::NumLit), ("max", A::NumLit)],
        &["value"],
        &["min", "max"],
    ),
    f(
        "email",
        R::Validation,
        &[("value", A::Str)],
        &["value"],
        &[],
    ),
    f(
        "formatString",
        R::String,
        &[("value", A::Str)],
        &["value"],
        &[],
    ),
    f(
        "formatNumber",
        R::String,
        &[
            ("value", A::Num),
            ("decimals", A::Num),
            ("grouping", A::Bool),
        ],
        &["value"],
        &[],
    ),
    f(
        "formatCurrency",
        R::String,
        &[
            ("value", A::Num),
            ("currency", A::Str),
            ("decimals", A::Num),
            ("grouping", A::Bool),
        ],
        &["value", "currency"],
        &[],
    ),
    f(
        "formatDate",
        R::String,
        &[("value", A::Any), ("format", A::Str)],
        &["value", "format"],
        &[],
    ),
    f(
        "pluralize",
        R::String,
        &[
            ("value", A::Num),
            ("zero", A::Str),
            ("one", A::Str),
            ("two", A::Str),
            ("few", A::Str),
            ("many", A::Str),
            ("other", A::Str),
        ],
        &["value", "other"],
        &[],
    ),
    FunctionSpec {
        name: "openUrl",
        returns: R::Void,
        args: &[("url", A::Url)],
        required: &["url"],
        one_of: &[],
        user_activation: true,
    },
    f(
        "and",
        R::Boolean,
        &[("values", A::BoolList)],
        &["values"],
        &[],
    ),
    f(
        "or",
        R::Boolean,
        &[("values", A::BoolList)],
        &["values"],
        &[],
    ),
    f("not", R::Boolean, &[("value", A::Bool)], &["value"], &[]),
];

/// The `@index` system function, valid inside list templates.
pub(crate) const INDEX_FUNCTION: FunctionSpec =
    f("@index", R::Number, &[("offset", A::Num)], &[], &[]);

pub(crate) fn function(name: &str) -> Option<&'static FunctionSpec> {
    if name == "@index" {
        return Some(&INDEX_FUNCTION);
    }
    FUNCTIONS.iter().find(|s| s.name == name)
}

pub(crate) fn function_names() -> String {
    FUNCTIONS
        .iter()
        .map(|s| s.name)
        .collect::<Vec<_>>()
        .join(", ")
}
