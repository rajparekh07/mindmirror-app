//! mm-ui: agent-built UI for mindmirror.
//!
//! Agents describe UI as data in A2UI v1.0 (<https://github.com/a2ui-project/a2ui>), either
//! through mindmirror's MCP tools (`ui_show`, `ui_remove`) or in a fenced ```` ```a2ui ````
//! block in their answer. This crate turns that into a typed, checked model:
//!
//! 1. **Parse** with [`parse_ui_show`], [`parse_ui_remove`] or [`parse_text`] (find fenced
//!    blocks first with [`find_a2ui_blocks`]). This checks each message against the A2UI
//!    schema and mindmirror's v1 catalog ([`catalog`]), and the payload size limit.
//! 2. **Apply** the [`Payload`] to the note's [`NoteSurfaces`] with [`NoteSurfaces::apply`].
//!    This checks ownership, slots, catalogs per surface, tree shape (one parent each, no
//!    loops, depth) and the component and surface limits ([`Limits`]). A payload applies all
//!    or nothing.
//! 3. **Draw** a surface with [`render::surface`], which maps each [`Kind`] to rune-kit. Keep
//!    the note's surfaces in a [`UiState`], which also holds what the user has typed or picked
//!    and queues their presses as [`UiEvent`]s for the agent.
//!
//! Any failure is a [`UiErrors`]: send [`UiErrors::to_tool_error`] back to the agent as the
//! tool error, so it can fix the message and try again.
//!
//! Choices that go beyond the A2UI spec, all deliberate:
//! - Surfaces that name no `catalogId` use mindmirror's catalog ([`MINDMIRROR_CATALOG_ID`]).
//! - `callRendererFunction` and `agentFunctionResponse` are refused as unsupported in v1.
//! - A surface's slot comes from `createSurface.metadata.extensions.mindmirror.slot`
//!   (`"inline"`, `"margin"` or `"wholeNote"`), else the `slot` given with `ui_show`, else
//!   inline. Only one whole-note view can be open per note.
//! - Each component may appear under one parent only, which also rules out loops and keeps
//!   the drawn tree no bigger than the component count.
//! - Images load from paths relative to the note's folder only ([`check_local_image_path`]).
//! - `openUrl` works only as a Button's action, so only a user's click can run it.
//! - Replacing the whole data model needs an object.
//! - mindmirror's `Canvas` takes an SVG drawing and an optional script, run by mm-sandbox, for
//!   UI the other components can't build. Its script reaches the agent only on a user's click
//!   or key ([`render`] has the rules).

pub mod board;
pub mod catalog;
mod component;
mod error;
mod eval;
pub mod export;
mod input;
mod limits;
mod message;
mod read;
pub mod render;
mod surface;
pub mod table;
mod value;

pub use board::{BoardEdit, BoardView, CardAt, ColumnSpec, ViewCard, ViewColumn};
pub use catalog::{BASIC_CATALOG_ID, Catalog, MINDMIRROR_CATALOG_ID, ReturnType};
pub use component::board::{Board, BoardCard, BoardColumn, BoardColumns};
pub use component::canvas::{CANVAS_MAX_HEIGHT, CANVAS_MIN_HEIGHT, Canvas};
/// mindmirror's component kit: every component beyond the A2UI basic catalog, with the specs
/// agents are taught from.
pub use component::kit;
pub use component::{
    Align, Axis, Button, ButtonVariant, CheckBox, ChoiceOption, ChoicePicker, ChoiceStyle,
    ChoiceVariant, Component, DateTimeInput, Direction, Flex, IconName, Image, ImageFit,
    ImageSource, ImageVariant, Justify, Kind, ListView, Slider, Text, TextField, TextFieldVariant,
    TextVariant, check_local_image_path,
};
pub use error::{ErrorCode, MAX_REPORTED, UiError, UiErrors};
pub use eval::{DateTime, Scope, format_currency, format_date, format_number, parse_iso};
pub use export::{card_markdown, card_markdown_with_widths, table_widths};
pub use input::{
    FencedBlock, Payload, find_a2ui_blocks, parse_text, parse_ui_remove, parse_ui_show,
};
pub use limits::Limits;
pub use message::{
    CreateSurface, DeleteSurface, MAX_SAVED_VALUES, MAX_SURFACE_ID_LEN, Message, Slot,
    UpdateComponents, UpdateDataModel,
};
pub use read::is_component_id;
pub use render::{Look, UiEvent, UiState};
pub use surface::{AgentId, Change, NoteSurfaces, Surface};
pub use table::{CellAlign, Table, TableColumn, TableRows};
pub use value::{
    Accessibility, Action, CheckRule, ChildList, DataPath, DynBool, DynNumber, DynString,
    DynStringList, DynValue, FnArg, FunctionCall, Live, hides_text, is_web_url, pointer_tokens,
};
