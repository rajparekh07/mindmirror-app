//! mindmirror's component kit: the components agents can use beyond the A2UI basic catalog,
//! covering what MUI and shadcn/ui offer.
//!
//! Each component has a [`KitSpec`] in [`KIT`]: its name, what it's for in one line, its
//! properties and a small working example. The MCP tool description and the agent skill are
//! built from these specs, so a component is only described in one place. A test checks every
//! example parses, applies and draws.
//!
//! Kit components are part of mindmirror's catalog ([`crate::MINDMIRROR_CATALOG_ID`]) only; a
//! surface on the plain A2UI basic catalog can't use them.

mod agent;
mod data;
mod display;
mod forms;
mod inputs;
mod layout;
mod nav;
mod overlay;
mod pickers;
mod spec;

pub use display::{
    Alert, Avatar, Badge, Chip, CodeBlock, Kbd, Link, MAX_CODE_CHARS, MAX_CODE_LINES, MAX_KEYS,
    MAX_TIP_CHARS, Progress, ProgressVariant, Size, Skeleton, SkeletonShape, Spinner, Tone,
    Tooltip, Typography, TypographyVariant, code_ok, tip_ok,
};

pub use layout::{
    Accordion, AppBar, AspectRatio, BoxEl, BoxFill, Collapsible, Container, ContainerWidth, Empty,
    Grid, MAX_GRID_COLUMNS, MAX_SECTIONS, Resizable, ScrollArea, Section, SplitDirection, Tabs,
};

pub use nav::{
    BottomNavigation, Breadcrumbs, Command, ContextMenu, Fab, MAX_NAV_ITEMS, MAX_PAGES, Menu,
    MenuEntry, Menubar, MenubarMenu, NavItem, NavigationMenu, Orientation, Pagination, Sidebar,
    SidebarSection, SpeedDial, Step, Stepper,
};

pub use agent::{
    Attachment, FileKind, MAX_CHOICES, MAX_LONG_TEXT, MAX_QUESTIONS, MAX_TRACE_STEPS, Marker,
    MarkerVariant, Message, Question, Questionnaire, Side, StepStatus, Trace, TraceStep, long_ok,
    names_mindmirror,
};
pub use data::{
    Carousel, Chart, ChartKind, ChartRows, DescriptionItem, DescriptionList, Gauge,
    MAX_CHART_POINTS, MAX_CHART_SERIES, MAX_SLICES, MAX_SLIDES, MAX_TREE_DEPTH, MAX_TREE_ITEMS,
    MAX_VALUE_TEXT, SPARK_POINTS, SparkKind, Sparkline, Timeline, TimelineItem, TreeItem, TreeView,
    chart_rows, round_rows, spark_values,
};
pub use forms::{Field, InputGroup, Item, MAX_ITEM_ACTIONS};
pub use inputs::{
    ButtonGroup, Combobox, MAX_GROUP_BUTTONS, MAX_STARS, NumberField, RadioGroup, RangeSlider,
    Rating, Select, Switch, Toggle, ToggleGroup,
};
pub use pickers::{
    Calendar, CalendarMode, ColorPicker, MAX_SWATCHES, MAX_TRANSFER_ITEMS, Picked, TransferList,
    WeekStart, Ymd, hex_code, picked, ymd,
};

pub use overlay::{
    AlertDialog, Backdrop, Dialog, HoverCard, MAX_DIALOG_ACTIONS, Popover, Sheet, SheetSide, Toast,
};

pub use spec::{Group, KIT, KitSpec, names, spec};

use super::basic::{choice_options, icon_name};
use super::{ChoiceOption, IconName};
use crate::error::Cx;
use crate::read::{Obj, short};
use crate::value::{DynBool, DynNumber, dyn_bool, dyn_number};

/// A kit component, by name.
#[derive(Debug, Clone, PartialEq)]
pub enum KitKind {
    Switch(Switch),
    Select(Select),
    Combobox(Combobox),
    RadioGroup(RadioGroup),
    ToggleGroup(ToggleGroup),
    Toggle(Toggle),
    ButtonGroup(ButtonGroup),
    RangeSlider(RangeSlider),
    NumberField(NumberField),
    Rating(Rating),
    Typography(Typography),
    Badge(Badge),
    Chip(Chip),
    Avatar(Avatar),
    Kbd(Kbd),
    Alert(Alert),
    Progress(Progress),
    Spinner(Spinner),
    Skeleton(Skeleton),
    Tooltip(Tooltip),
    Link(Link),
    CodeBlock(CodeBlock),
    Accordion(Accordion),
    Collapsible(Collapsible),
    Tabs(Tabs),
    Grid(Grid),
    Box(BoxEl),
    Container(Container),
    AspectRatio(AspectRatio),
    ScrollArea(ScrollArea),
    Resizable(Resizable),
    AppBar(AppBar),
    Empty(Empty),
    Breadcrumbs(Breadcrumbs),
    Pagination(Pagination),
    Stepper(Stepper),
    BottomNavigation(BottomNavigation),
    NavigationMenu(NavigationMenu),
    Sidebar(Sidebar),
    Menu(Menu),
    ContextMenu(ContextMenu),
    Menubar(Menubar),
    Command(Command),
    SpeedDial(SpeedDial),
    Fab(Fab),
    Dialog(Dialog),
    AlertDialog(AlertDialog),
    Popover(Popover),
    HoverCard(HoverCard),
    Sheet(Sheet),
    Toast(Toast),
    Backdrop(Backdrop),
    Chart(Chart),
    Gauge(Gauge),
    Sparkline(Sparkline),
    DescriptionList(DescriptionList),
    Timeline(Timeline),
    Carousel(Carousel),
    TreeView(TreeView),
    Calendar(Calendar),
    ColorPicker(ColorPicker),
    TransferList(TransferList),
    Message(Message),
    Marker(Marker),
    Trace(Trace),
    Attachment(Attachment),
    Questionnaire(Questionnaire),
    Item(Item),
    Field(Field),
    InputGroup(InputGroup),
}

impl KitKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            KitKind::Switch(_) => "Switch",
            KitKind::Select(_) => "Select",
            KitKind::Combobox(_) => "Combobox",
            KitKind::RadioGroup(_) => "RadioGroup",
            KitKind::ToggleGroup(_) => "ToggleGroup",
            KitKind::Toggle(_) => "Toggle",
            KitKind::ButtonGroup(_) => "ButtonGroup",
            KitKind::RangeSlider(_) => "RangeSlider",
            KitKind::NumberField(_) => "NumberField",
            KitKind::Rating(_) => "Rating",
            KitKind::Typography(_) => "Typography",
            KitKind::Badge(_) => "Badge",
            KitKind::Chip(_) => "Chip",
            KitKind::Avatar(_) => "Avatar",
            KitKind::Kbd(_) => "Kbd",
            KitKind::Alert(_) => "Alert",
            KitKind::Progress(_) => "Progress",
            KitKind::Spinner(_) => "Spinner",
            KitKind::Skeleton(_) => "Skeleton",
            KitKind::Tooltip(_) => "Tooltip",
            KitKind::Link(_) => "Link",
            KitKind::CodeBlock(_) => "CodeBlock",
            KitKind::Accordion(_) => "Accordion",
            KitKind::Collapsible(_) => "Collapsible",
            KitKind::Tabs(_) => "Tabs",
            KitKind::Grid(_) => "Grid",
            KitKind::Box(_) => "Box",
            KitKind::Container(_) => "Container",
            KitKind::AspectRatio(_) => "AspectRatio",
            KitKind::ScrollArea(_) => "ScrollArea",
            KitKind::Resizable(_) => "Resizable",
            KitKind::AppBar(_) => "AppBar",
            KitKind::Empty(_) => "Empty",
            KitKind::Breadcrumbs(_) => "Breadcrumbs",
            KitKind::Pagination(_) => "Pagination",
            KitKind::Stepper(_) => "Stepper",
            KitKind::BottomNavigation(_) => "BottomNavigation",
            KitKind::NavigationMenu(_) => "NavigationMenu",
            KitKind::Sidebar(_) => "Sidebar",
            KitKind::Menu(_) => "Menu",
            KitKind::ContextMenu(_) => "ContextMenu",
            KitKind::Menubar(_) => "Menubar",
            KitKind::Command(_) => "Command",
            KitKind::SpeedDial(_) => "SpeedDial",
            KitKind::Fab(_) => "Fab",
            KitKind::Dialog(_) => "Dialog",
            KitKind::AlertDialog(_) => "AlertDialog",
            KitKind::Popover(_) => "Popover",
            KitKind::HoverCard(_) => "HoverCard",
            KitKind::Sheet(_) => "Sheet",
            KitKind::Toast(_) => "Toast",
            KitKind::Backdrop(_) => "Backdrop",
            KitKind::Chart(_) => "Chart",
            KitKind::DescriptionList(_) => "DescriptionList",
            KitKind::Timeline(_) => "Timeline",
            KitKind::Carousel(_) => "Carousel",
            KitKind::TreeView(_) => "TreeView",
            KitKind::Gauge(_) => "Gauge",
            KitKind::Sparkline(_) => "Sparkline",
            KitKind::Calendar(_) => "Calendar",
            KitKind::ColorPicker(_) => "ColorPicker",
            KitKind::TransferList(_) => "TransferList",
            KitKind::Message(_) => "Message",
            KitKind::Marker(_) => "Marker",
            KitKind::Trace(_) => "Trace",
            KitKind::Attachment(_) => "Attachment",
            KitKind::Questionnaire(_) => "Questionnaire",
            KitKind::Item(_) => "Item",
            KitKind::Field(_) => "Field",
            KitKind::InputGroup(_) => "InputGroup",
        }
    }

    /// Ids of the components this one contains, in order.
    pub fn child_ids(&self) -> Vec<&str> {
        match self {
            KitKind::ButtonGroup(g) => g.children.iter().map(String::as_str).collect(),
            KitKind::Tooltip(t) => vec![t.child.as_str()],
            KitKind::Accordion(a) => a.items.iter().map(|s| s.child.as_str()).collect(),
            KitKind::Tabs(t) => t.tabs.iter().map(|s| s.child.as_str()).collect(),
            KitKind::Collapsible(c) => vec![c.child.as_str()],
            KitKind::Grid(g) => g.children.ids(),
            KitKind::Box(b) => vec![b.child.as_str()],
            KitKind::Container(c) => vec![c.child.as_str()],
            KitKind::AspectRatio(a) => vec![a.child.as_str()],
            KitKind::ScrollArea(s) => vec![s.child.as_str()],
            KitKind::Resizable(r) => vec![r.start.as_str(), r.end.as_str()],
            KitKind::AppBar(a) => a.actions.iter().map(String::as_str).collect(),
            KitKind::Empty(e) => e.action.iter().map(String::as_str).collect(),
            KitKind::Sidebar(sb) => sb.child.iter().map(String::as_str).collect(),
            KitKind::ContextMenu(c) => vec![c.child.as_str()],
            KitKind::Dialog(d) => d
                .child
                .iter()
                .chain(d.actions.iter())
                .map(String::as_str)
                .collect(),
            KitKind::Popover(p) => vec![p.child.as_str()],
            KitKind::HoverCard(h) => vec![h.child.as_str(), h.card.as_str()],
            KitKind::Sheet(sh) => vec![sh.child.as_str()],
            KitKind::Backdrop(b) => vec![b.child.as_str()],
            KitKind::Carousel(c) => c.children.iter().map(String::as_str).collect(),
            KitKind::Message(m) => m.child.iter().map(String::as_str).collect(),
            KitKind::Item(i) => i.actions.iter().map(String::as_str).collect(),
            KitKind::Field(f) => vec![f.child.as_str()],
            KitKind::InputGroup(g) => vec![g.child.as_str()],
            _ => Vec::new(),
        }
    }
}

/// Reads the kit component called `name`, in the module that holds it.
pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    match name {
        "Switch" | "Select" | "Combobox" | "RadioGroup" | "ToggleGroup" | "Toggle"
        | "ButtonGroup" | "RangeSlider" | "NumberField" | "Rating" => inputs::parse(cx, o, name),
        "Typography" | "Badge" | "Chip" | "Avatar" | "Kbd" | "Alert" | "Progress" | "Spinner"
        | "Skeleton" | "Tooltip" | "Link" | "CodeBlock" => display::parse(cx, o, name),
        "Accordion" | "Collapsible" | "Tabs" | "Grid" | "Box" | "Container" | "AspectRatio"
        | "ScrollArea" | "Resizable" | "AppBar" | "Empty" => layout::parse(cx, o, name),
        "Breadcrumbs" | "Pagination" | "Stepper" | "BottomNavigation" | "NavigationMenu"
        | "Sidebar" | "Menu" | "ContextMenu" | "Menubar" | "Command" | "SpeedDial" | "Fab" => {
            nav::parse(cx, o, name)
        }
        "Dialog" | "AlertDialog" | "Popover" | "HoverCard" | "Sheet" | "Toast" | "Backdrop" => {
            overlay::parse(cx, o, name)
        }
        "Chart" | "DescriptionList" | "Timeline" | "Carousel" | "TreeView" | "Gauge"
        | "Sparkline" => data::parse(cx, o, name),
        "Calendar" | "ColorPicker" | "TransferList" => pickers::parse(cx, o, name),
        "Message" | "Marker" | "Trace" | "Attachment" | "Questionnaire" => {
            agent::parse(cx, o, name)
        }
        "Item" | "Field" | "InputGroup" => forms::parse(cx, o, name),
        _ => None,
    }
}

/// Most options a Select, Combobox, RadioGroup or ToggleGroup takes.
pub const MAX_OPTIONS: usize = 500;

/// An optional icon under `key`: `Some(None)` when it's left out, `None` when it's bad.
fn opt_icon(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<Option<IconName>> {
    match o.get(key) {
        Some(v) => {
            let at = o.at(key);
            Some(Some(icon_name(cx, &at, v)?))
        }
        None => Some(None),
    }
}

fn req_bool(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<DynBool> {
    let v = o.require(cx, key)?;
    dyn_bool(cx, &o.at(key), key, v)
}

fn req_number(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<DynNumber> {
    let v = o.require(cx, key)?;
    dyn_number(cx, &o.at(key), key, v)
}

pub(super) fn options(cx: &mut Cx, o: &mut Obj) -> Option<Vec<ChoiceOption>> {
    let v = o.require(cx, "options")?;
    let at = o.at("options");
    let opts = choice_options(cx, &at, v)?;
    if opts.is_empty() {
        cx.invalid(at, "\"options\" needs at least one option.");
        return None;
    }
    if opts.len() > MAX_OPTIONS {
        cx.invalid(
            at,
            format!(
                "\"options\" can hold at most {MAX_OPTIONS} options; this has {}.",
                opts.len()
            ),
        );
        return None;
    }
    Some(opts)
}

fn whole(cx: &mut Cx, o: &mut Obj, key: &'static str, lo: u64, hi: u64) -> Option<Option<u32>> {
    match o.get(key) {
        None => Some(None),
        Some(v) => match v.as_u64() {
            Some(n) if n >= lo && n <= hi => Some(Some(n as u32)),
            _ => {
                cx.invalid(
                    o.at(key),
                    format!(
                        "\"{key}\" must be a whole number from {lo} to {hi}; got {}.",
                        short(v)
                    ),
                );
                None
            }
        },
    }
}
