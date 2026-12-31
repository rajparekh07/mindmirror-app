//! One function per catalog component, mapping the typed model to rune-kit.

mod canvas;
mod kit;
mod shared;

use std::cell::Cell;
use std::collections::BTreeMap;

use rune::{El, TextEdit, col, el, icon, row, text};
use rune_kit::{
    Button as KitButton, ButtonVariant as KitVariant, Checkbox, DateField, DateFieldState,
    DateTimeField, DateTimeFieldState, DateTimeValue, DateValue, Divider as KitDivider, IconButton,
    IconButtonVariant, Kit, RadioGroup, RadioItem, Slider as KitSlider, TextArea, TextInput,
    TimeField, TimeFieldState, TimeValue,
};
use serde_json::{Map, Number, Value};

use self::shared::{failing_check, plain_line, wrapping_label};
use super::images::resolve_image;
use super::look::{BODY, CAPTION, Look};
use super::state::{Draft, InstanceKey, UiEvent, UiState};
use super::table::{self, GridLook};
use super::widths::Resize;
use super::{MAX_DRAWN, MAX_TEMPLATE_ITEMS, edit_lens, icons, key_safe, surface_key};
use crate::component::{MAX_FACE_DEPTH, MAX_FACE_PARTS};
use crate::eval::{DateTime, Scope, as_text, lookup, parse_iso, write_iso};
use crate::kit::KitKind;
use crate::{
    Action, Align, Axis, Button, ButtonVariant, CheckBox, CheckRule, ChildList, ChoicePicker,
    ChoiceStyle, ChoiceVariant, Component, DateTimeInput, DynString, DynStringList, DynValue, Flex,
    IconName, Image, ImageFit, ImageSource, ImageVariant, Justify, Kind, ListView, Slider, Surface,
    Text, TextField, TextFieldVariant, TextVariant,
};

/// Nesting past this draws nothing. Limits already cap a surface at 12 levels; this is a second
/// guard for templates inside templates.
const MAX_DRAWN_DEPTH: usize = 32;
/// Longest single line of an agent's words drawn, in characters: a label, a caption, a hint or
/// a description. A literal one may be no longer (`MAX_TEXT` where the kit is read).
pub(in crate::render) const MAX_LINE: usize = 200;
/// A label longer than this many characters wraps to make room for the buttons beside it.
const SHORT_LABEL: usize = 12;
/// A Text in a Row longer than this takes the room left on its line rather than drop below.
const LONG_TEXT: usize = 24;
/// About the width, in points at actual size, that a date field's or a time field's segments
/// take on their one line, with room to spare.
const DATE_WIDTH: f32 = 118.0;
/// The same for a field with both date and time segments.
const DATE_TIME_WIDTH: f32 = 189.0;
/// How wide a card is when the page doesn't say: a margin card.
const NARROW_CARD_W: f32 = 236.0;
/// The share of a card's known width that a control nested in cards and other padded
/// containers can still count on.
const ROOM_INSIDE_PADDING: f32 = 0.8;
/// The most lines a button's label wraps to.
const MAX_LABEL_LINES: usize = 8;

/// A Button's face, drawn once the button gives its font and ink.
enum Face {
    Words(String),
    Glyph(El),
    /// Parts side by side (`true`) or stacked.
    Line(Vec<Face>, bool),
}

impl Face {
    /// The whole face of a button.
    fn draw(self, font: rune::TextStyle, ink: rune::Color) -> El {
        self.draw_part(font, ink, true)
    }

    /// `alone` when these words are the button's whole face, so they give way with it.
    fn draw_part(self, font: rune::TextStyle, ink: rune::Color, alone: bool) -> El {
        match self {
            // Breaks inside a word too, so a long word can't run past its button.
            // At most MAX_LABEL_LINES lines, so a button stays a button however narrow its
            // place; the rest is cut at the end and the whole label is still its name.
            // Words that are the whole face give way with the button. Inside a line of parts,
            // a short part keeps its width so it isn't squeezed beside a long one, and a long
            // part gives way and wraps.
            Face::Words(w) => {
                let long = alone || w.chars().count() > SHORT_LABEL;
                let t = text(w)
                    .font(font)
                    .color(ink)
                    .wrap_anywhere()
                    .max_lines(MAX_LABEL_LINES);
                if long { t.shrink().min_w(0.0) } else { t }
            }
            Face::Glyph(g) => g,
            Face::Line(parts, across) => {
                let mut line = if across {
                    row().gap(6.0).items_center()
                } else {
                    col().gap(2.0).items_center()
                }
                .shrink()
                .min_w(0.0);
                for p in parts {
                    line = line.child(p.draw_part(font, ink, false));
                }
                line
            }
        }
    }
}

/// What a handler needs to find its component's data again at the press.
#[derive(Clone)]
struct Place {
    surface_id: String,
    component_id: String,
    key: InstanceKey,
    base: Vec<String>,
    index: Option<usize>,
}

impl Place {
    fn scope<'a>(&self, surface: &'a Surface) -> Scope<'a> {
        Scope {
            model: &surface.data_model,
            base: self.base.clone(),
            index: self.index,
        }
    }
}

struct Ctx<'a, S> {
    ui: &'a UiState,
    surface: &'a Surface,
    look: &'a Look,
    lens: fn(&mut S) -> &mut UiState,
    drawn: Cell<usize>,
    /// Table cells the surface's tables may still draw (see [`table::MAX_DRAWN_CELLS`]).
    cells: Cell<usize>,
}

pub(super) fn draw_surface<S: 'static>(
    ui: &UiState,
    surface_id: &str,
    look: &Look,
    lens: fn(&mut S) -> &mut UiState,
) -> El {
    // Nothing an agent draws, in either direction, paints or takes presses outside its frame.
    let frame = col()
        .key(surface_key(surface_id))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .clip_rounded(0.0);
    let Some(surface) = ui.surfaces.get(surface_id) else {
        return frame;
    };
    let cx = Ctx {
        ui,
        surface,
        look,
        lens,
        drawn: Cell::new(0),
        cells: Cell::new(crate::table::MAX_DRAWN_CELLS),
    };
    let scope = Scope::root(&surface.data_model);
    match cx.node("root", &scope, "", 0) {
        Some(root) => frame.role("group").child(root),
        None => frame,
    }
}

impl<'a, S: 'static> Ctx<'a, S> {
    fn kit(&self) -> &Kit {
        &self.look.kit
    }

    fn place(&self, comp: &Component, scope: &Scope, inst: &str) -> Place {
        Place {
            surface_id: self.surface.id.clone(),
            component_id: comp.id.clone(),
            key: self.ikey(inst),
            base: scope.base.clone(),
            index: scope.index,
        }
    }

    fn el_key(&self, inst: &str) -> String {
        format!("{}/{}", surface_key(&self.surface.id), key_safe(inst))
    }

    /// Takes one more drawn element from the surface's budget, for the parts a component draws
    /// itself (a tab, a section header, a menu row). `false` once the budget is spent: draw no
    /// more parts.
    fn charge(&self) -> bool {
        if self.drawn.get() >= MAX_DRAWN {
            return false;
        }
        self.drawn.set(self.drawn.get() + 1);
        true
    }

    /// Takes `n` drawn elements at once, for a part that draws many (a chart's marks). `false`,
    /// taking none, when the budget can't cover all of them.
    fn charge_many(&self, n: usize) -> bool {
        if self.drawn.get().saturating_add(n) > MAX_DRAWN {
            return false;
        }
        self.drawn.set(self.drawn.get() + n);
        true
    }

    /// Draws component `id`. `suffix` names the list items it sits in (like `@2`), so each
    /// drawn copy of an input keeps its own state.
    fn node(&self, id: &str, scope: &Scope, suffix: &str, depth: usize) -> Option<El> {
        if depth > MAX_DRAWN_DEPTH || self.drawn.get() >= MAX_DRAWN {
            return None;
        }
        self.drawn.set(self.drawn.get() + 1);
        let comp = self.surface.component(id)?;
        let inst = format!("{id}{suffix}");
        let el = match &comp.kind {
            Kind::Text(t) => self.text(t, scope)?,
            Kind::Row(f) => self.flex(f, true, scope, suffix, depth)?,
            Kind::Column(f) => self.flex(f, false, scope, suffix, depth)?,
            Kind::Card { child } => {
                let inner = self.node(child, scope, suffix, depth + 1)?;
                // A quiet rounded panel, as Notes draws attachments; rune-kit's Card has an
                // accent bar that reads louder than the page.
                col()
                    .role("group")
                    .w_full()
                    .padding(14.0)
                    .radius(12.0)
                    .fill(self.kit().c.layer_01)
                    .border(1.0, self.kit().c.border_muted)
                    .child(inner)
            }
            Kind::Divider { axis } => match axis {
                Axis::Horizontal => KitDivider::horizontal().build(self.kit()),
                Axis::Vertical => KitDivider::vertical().build(self.kit()),
            },
            Kind::Icon(name) => self.icon(name, scope, 20.0)?,
            Kind::Button(b) => self.button(comp, b, scope, &inst)?,
            Kind::CheckBox(c) => self.checkbox(comp, c, scope, &inst)?,
            Kind::ChoicePicker(c) => self.choice_picker(comp, c, scope, &inst)?,
            Kind::TextField(t) => self.text_field(comp, t, scope, &inst)?,
            Kind::Slider(sl) => self.slider(comp, sl, scope, &inst)?,
            Kind::DateTimeInput(d) => self.date_time(comp, d, scope, &inst)?,
            Kind::List(l) => self.list(l, scope, suffix, depth)?,
            Kind::Image(img) => self.image(img, scope)?,
            Kind::Canvas(cv) => self.canvas(comp, cv, scope, &inst),
            Kind::Kit(k) => self.kit_node(comp, k, scope, &inst, suffix, depth)?,
            // Board is drawn by the whole-note view (`render::board`).
            Kind::Board(_) => return None,
            Kind::Table(t) => {
                let grid = GridLook::page(
                    self.look.dark,
                    self.look.text,
                    self.look.secondary,
                    self.look.zoom,
                );
                let key = self.ikey(&inst);
                let resize = Resize {
                    ui: self.ui,
                    lens: self.lens,
                    key,
                    grid: format!("{}/{}", self.el_key(&inst), table::GRID),
                };
                // How wide the table is; until it's drawn, about as wide as its card.
                let width = resize
                    .drawn_width()
                    .or(self.look.width)
                    .unwrap_or(NARROW_CARD_W);
                table::table(t, scope, &grid, width / grid.zoom, &self.cells, &resize)?
            }
        };
        let mut el = el.key(self.el_key(&inst));
        if let Some(w) = comp.weight.filter(|w| w.is_finite() && *w > 0.0) {
            el = el.grow(w as f32);
        }
        if let Some(acc) = &comp.accessibility {
            // A Button names itself from what it shows (see `button`), so an agent's label
            // can't make it read as something else. Any other label is one plain line.
            if !matches!(comp.kind, Kind::Button(_))
                && let Some(label) = acc
                    .label
                    .as_ref()
                    .and_then(|l| scope.string(l))
                    .and_then(|l| plain_line(&l, MAX_LINE))
            {
                el = el.label(label);
            }
            if acc.hidden.as_ref().and_then(|h| scope.boolean(h)) == Some(true) {
                el = el.a11y_hidden();
            }
        }
        Some(el)
    }

    /// A container's children, skipping any that haven't arrived.
    fn children(&self, list: &ChildList, scope: &Scope, suffix: &str, depth: usize) -> Vec<El> {
        match list {
            ChildList::Static(ids) => ids
                .iter()
                .filter_map(|id| self.node(id, scope, suffix, depth + 1))
                .collect(),
            ChildList::Template { component_id, path } => {
                let Some(tokens) = scope.tokens(path) else {
                    return Vec::new();
                };
                let items: Vec<String> = match lookup(scope.model, &tokens) {
                    Some(Value::Array(a)) => (0..a.len()).map(|i| i.to_string()).collect(),
                    Some(Value::Object(o)) => o.keys().cloned().collect(),
                    _ => return Vec::new(),
                };
                items
                    .into_iter()
                    .take(MAX_TEMPLATE_ITEMS)
                    .enumerate()
                    .filter_map(|(i, token)| {
                        let mut item = tokens.clone();
                        item.push(token);
                        let item_scope = scope.item(item, i);
                        let sfx = format!("{suffix}@{i}");
                        self.node(component_id, &item_scope, &sfx, depth + 1)
                    })
                    .collect()
            }
        }
    }

    fn text(&self, t: &Text, scope: &Scope) -> Option<El> {
        let s = scope.string(&t.text)?;
        let (style, color) = match t.variant {
            TextVariant::Body => (BODY, self.look.text),
            TextVariant::Caption => (CAPTION, self.look.secondary),
        };
        Some(
            // Breaks inside a word only when the word alone is wider than its line, so one long
            // word or path can't run past the card or over a button beside it.
            text(s)
                .font(self.look.font(style))
                .color(color)
                .wrap_anywhere()
                .shrink(),
        )
    }

    fn flex(
        &self,
        f: &Flex,
        is_row: bool,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let mut c = if is_row {
            row().gap(8.0)
        } else {
            col().gap(8.0)
        };
        c = justify(c, f.justify);
        c = align(c, f.align, is_row);
        // Every row wraps rather than push a child past the card's edge, so Deny beside a long
        // or crowded row, inside any container or template, is always on the card.
        if is_row {
            c = c.flex_wrap();
        }
        match (&f.children, is_row) {
            // A long Text beside fixed-size parts (an icon, an avatar) takes the room left on
            // its line and wraps there, rather than dropping to a line of its own.
            (ChildList::Static(ids), true) => {
                for id in ids {
                    let Some(child) = self.node(id, scope, suffix, depth + 1) else {
                        continue;
                    };
                    let long = self.surface.component(id).is_some_and(|comp| {
                        let words = match &comp.kind {
                            Kind::Text(t) => Some(&t.text),
                            // Blockquote and Code are drawn inside a box of their own.
                            Kind::Kit(KitKind::Typography(t))
                                if !matches!(
                                    t.variant,
                                    crate::component::kit::TypographyVariant::Blockquote
                                        | crate::component::kit::TypographyVariant::Code
                                ) =>
                            {
                                Some(&t.text)
                            }
                            _ => None,
                        };
                        words
                            .and_then(|w| scope.string(w))
                            .is_some_and(|w| w.chars().count() > LONG_TEXT)
                    });
                    c = c.child(if long && comp_weight(self, id).is_none() {
                        // Breaking inside a word too, so one long token can't run over a
                        // button beside it.
                        child.wrap_anywhere().grow(1.0).min_w(0.0)
                    } else {
                        child
                    });
                }
            }
            _ => {
                for child in self.children(&f.children, scope, suffix, depth) {
                    c = c.child(child);
                }
            }
        }
        Some(c.w_full().min_w(0.0))
    }

    fn list(&self, l: &ListView, scope: &Scope, suffix: &str, depth: usize) -> Option<El> {
        let horizontal = matches!(l.direction, crate::Direction::Horizontal);
        let mut c = if horizontal {
            row().gap(8.0)
        } else {
            col().gap(6.0)
        };
        c = align(c, l.align, horizontal);
        c = c.role("list");
        for child in self.children(&l.children, scope, suffix, depth) {
            c = c.child(child.role("listitem"));
        }
        if horizontal {
            Some(c.w_full().min_w(0.0).wrap())
        } else {
            Some(c.w_full())
        }
    }

    fn icon(&self, name: &IconName, scope: &Scope, size: f32) -> Option<El> {
        let color = self.look.text;
        match name {
            IconName::Named(n) => Some(icon(icons::named(n)?, size).color(color)),
            IconName::Path(p) => {
                let n = scope.get(p).and_then(as_text)?;
                Some(icon(icons::named(&n)?, size).color(color))
            }
            IconName::SvgPath(d) => {
                let d = scope.string(d)?;
                Some(icon(icons::svg_path_icon(&d)?, size).color(color))
            }
        }
    }

    fn button(&self, comp: &Component, b: &Button, scope: &Scope, inst: &str) -> Option<El> {
        let child = self.surface.component(&b.child)?;
        let variant = match b.variant {
            ButtonVariant::Default => KitVariant::Outline,
            ButtonVariant::Primary => KitVariant::Contrast,
            ButtonVariant::Borderless => KitVariant::Ghost,
        };
        let disabled = failing_check(&comp.checks, scope).is_some();
        let label = comp
            .accessibility
            .as_ref()
            .and_then(|a| a.label.as_ref())
            .and_then(|l| scope.string(l));
        let handler = (!disabled).then(|| {
            let place = self.place(comp, scope, inst);
            let action = b.action.clone();
            let checks = comp.checks.clone();
            let lens = self.lens;
            move |s: &mut S| press(lens(s), &place, &action, &checks)
        });
        if let Kind::Icon(name) = &child.kind {
            // An icon alone: a square icon button, named for screen readers by its label.
            let glyph = self.icon(name, scope, 16.0)?;
            let mut ib = IconButton::from_el(glyph)
                .variant(match b.variant {
                    ButtonVariant::Borderless => IconButtonVariant::Ghost,
                    _ => IconButtonVariant::Neutral,
                })
                .label(
                    label
                        .as_deref()
                        .and_then(|l| plain_line(l, MAX_LINE))
                        .unwrap_or_else(|| "Button".into()),
                )
                .disabled(disabled);
            if let Some(h) = handler {
                ib = ib.on_press(h);
            }
            return Some(ib.build(self.kit()));
        }
        // The face is drawn from the agent's words cleaned to plain lines, and the button is
        // named by those same words, so what's read aloud is what's shown. A long label
        // wraps and the button grows to hold it, so its start is always shown, nothing spills
        // over the controls around it, and nothing moves under the pointer.
        let mut words = Vec::new();
        let mut kb = match self.button_face(&b.child, scope, 0, &mut words) {
            // A face whose words add up past the cap would be named by less than it shows.
            Some(face)
                if words.iter().map(|w| w.chars().count() + 1).sum::<usize>() <= MAX_LINE + 1 =>
            {
                let name = plain_line(&words.join(" "), MAX_LINE)
                    .or_else(|| label.as_deref().and_then(|l| plain_line(l, MAX_LINE)))?;
                KitButton::new(name).label_with(move |font, ink| face.draw(font, ink))
            }
            _ => {
                // Anything else could draw words that the button's name doesn't say, so it
                // isn't drawn: a fixed note says why.
                return Some(
                    text("This button isn't drawn: its label can only be text and icons, up to 200 characters.")
                        .font(self.look.font(CAPTION))
                        .color(self.look.danger)
                        .wrap(),
                );
            }
        };
        kb = kb.variant(variant).disabled(disabled);
        if let Some(h) = handler {
            kb = kb.on_press(h);
        }
        Some(self.fit_button(kb.build(self.kit())))
    }

    /// An agent's label as one plain line for a kit button, with its length for
    /// [`Self::fit_button`]; "…" when nothing is left of it.
    pub(in crate::render) fn button_words(raw: &str) -> (String, usize) {
        let w = plain_line(raw, MAX_LINE).unwrap_or_else(|| "…".into());
        let n = w.chars().count();
        (w, n)
    }

    /// A kit button drawing `words`, already one plain line, the way Button draws them.
    pub(in crate::render) fn text_button(words: String) -> KitButton {
        let w = words.clone();
        KitButton::new(words).label_with(move |font, ink| Face::Words(w).draw(font, ink))
    }

    /// What a Button shows: Text as plain lines and Icons, in Rows and Columns of those.
    /// `None` for anything else, which is drawn as it is.
    fn button_face(
        &self,
        id: &str,
        scope: &Scope,
        depth: usize,
        words: &mut Vec<String>,
    ) -> Option<Face> {
        if depth > MAX_FACE_DEPTH {
            return None;
        }
        let comp = self.surface.component(id)?;
        match &comp.kind {
            Kind::Text(t) => {
                let w = scope
                    .string(&t.text)
                    .and_then(|s| plain_line(&s, MAX_LINE))?;
                words.push(w.clone());
                Some(Face::Words(w))
            }
            Kind::Kit(KitKind::Typography(t)) => {
                let w = scope
                    .string(&t.text)
                    .and_then(|s| plain_line(&s, MAX_LINE))?;
                words.push(w.clone());
                Some(Face::Words(w))
            }
            // A Badge's words are drawn like the rest, so they wrap inside the button too.
            Kind::Kit(KitKind::Badge(b)) => {
                let w = scope
                    .string(&b.text)
                    .and_then(|s| plain_line(&s, MAX_LINE))?;
                words.push(w.clone());
                Some(Face::Words(w))
            }
            Kind::Icon(name) => Some(Face::Glyph(self.icon(name, scope, 16.0)?)),
            // A line draws no words. A picture is left out: its pixels could say anything.
            Kind::Divider { axis } => Some(Face::Glyph(match axis {
                Axis::Horizontal => KitDivider::horizontal().build(self.kit()),
                Axis::Vertical => KitDivider::vertical().build(self.kit()),
            })),
            Kind::Row(f) | Kind::Column(f) => {
                let ChildList::Static(ids) = &f.children else {
                    return None;
                };
                if ids.is_empty() || ids.len() > MAX_FACE_PARTS {
                    return None;
                }
                let parts = ids
                    .iter()
                    .map(|c| self.button_face(c, scope, depth + 1, words))
                    .collect::<Option<Vec<_>>>()?;
                Some(Face::Line(parts, matches!(comp.kind, Kind::Row(_))))
            }
            _ => None,
        }
    }

    fn checkbox(&self, comp: &Component, c: &CheckBox, scope: &Scope, inst: &str) -> Option<El> {
        let label = plain_line(&scope.string(&c.label)?, MAX_LINE)?;
        let (checked, target) = self.bool_value(&c.value, scope, inst);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let mut cb = Checkbox::new(checked)
            .label(label)
            .wrap()
            .on_toggle(move |s: &mut S| {
                lens(s).write(&place.key, target.as_deref(), Value::Bool(!checked))
            });
        if let Some(err) = self.error_for(comp, scope, inst) {
            cb = cb.description(err);
        }
        Some(cb.build(self.kit()))
    }

    fn choice_picker(
        &self,
        comp: &Component,
        c: &ChoicePicker,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let options = self.labels(&c.options, scope);
        let (selected, target) = self.list_value(&c.value, scope, inst);
        let exclusive = c.variant == ChoiceVariant::MutuallyExclusive;
        let label = self.opt_text(&c.label, scope);
        let filter_key = (self.surface.id.clone(), format!("{inst}#filter"));
        let filter = if c.filterable {
            self.ui
                .texts
                .get(&filter_key)
                .map(|d| d.state.text.to_lowercase())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let pick = move |value: String| {
            let target = target.clone();
            let place = place.clone();
            let selected = selected.clone();
            move |s: &mut S| {
                let next: Vec<Value> = if exclusive {
                    vec![Value::String(value.clone())]
                } else if selected.contains(&value) {
                    selected
                        .iter()
                        .filter(|v| **v != value)
                        .cloned()
                        .map(Value::String)
                        .collect()
                } else {
                    selected
                        .iter()
                        .cloned()
                        .chain(std::iter::once(value.clone()))
                        .map(Value::String)
                        .collect()
                };
                lens(s).write(&place.key, target.as_deref(), Value::Array(next))
            }
        };
        let shown: Vec<&(String, String)> = options
            .iter()
            .filter(|(l, _)| filter.is_empty() || l.to_lowercase().contains(&filter))
            .collect();
        let is_on = |v: &str| self.selected_has(scope, &c.value, inst, v);
        let control = match c.display_style {
            ChoiceStyle::Chips => {
                // Chips wrap onto the next line, so the last one stays on the card.
                let mut r = row()
                    .gap(6.0)
                    .flex_wrap()
                    .max_w_full()
                    .min_w(0.0)
                    .role(if exclusive { "radiogroup" } else { "group" });
                for (l, v) in &shown {
                    let on = is_on(v);
                    let b = Self::text_button(l.clone())
                        .variant(if on {
                            KitVariant::Contrast
                        } else {
                            KitVariant::Outline
                        })
                        .pressed(on)
                        .on_press(pick(v.clone()))
                        .build(self.kit());
                    let b = self.fit_button(b);
                    r = r.child(b.key(self.el_key(&format!("{inst}#{}", key_safe(v)))));
                }
                r
            }
            ChoiceStyle::Checkbox if exclusive => {
                let mut g = RadioGroup::new().key(self.el_key(&format!("{inst}#group")));
                if let Some(l) = &label {
                    g = g.label(l.clone()).hide_label();
                }
                for (l, v) in &shown {
                    g = g.item(
                        RadioItem::new(l.clone(), is_on(v))
                            .label_with(wrapping_label(l.clone()))
                            .key(self.el_key(&format!("{inst}#{}", key_safe(v))))
                            .on_select(pick(v.clone())),
                    );
                }
                g.build(self.kit())
            }
            ChoiceStyle::Checkbox => {
                let mut col_ = col().gap(6.0).role("group");
                for (l, v) in &shown {
                    col_ = col_.child(
                        Checkbox::new(is_on(v))
                            .label(l.clone())
                            .wrap()
                            .on_toggle(pick(v.clone()))
                            .build(self.kit())
                            .key(self.el_key(&format!("{inst}#{}", key_safe(v)))),
                    );
                }
                col_
            }
        };
        let mut body = col().gap(6.0).w_full();
        if c.filterable {
            let edit = self
                .ui
                .texts
                .get(&filter_key)
                .map(|d| d.state.clone())
                .unwrap_or_else(|| TextEdit::new(""));
            let fk = filter_key.clone();
            body = body.child(
                TextInput::new(&edit)
                    .placeholder("Filter")
                    .label("Filter options")
                    .width(None)
                    .on_edit(move |s: &mut S| {
                        &mut lens(s)
                            .texts
                            .entry(fk.clone())
                            .or_insert_with(|| Draft {
                                state: TextEdit::new(""),
                                target: None,
                            })
                            .state
                    })
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#filter"))),
            );
        }
        body = body.child(control);
        Some(self.field(label, body, comp, scope, inst))
    }

    fn selected_has(&self, scope: &Scope, value: &DynStringList, inst: &str, v: &str) -> bool {
        let list = match value {
            DynStringList::Path(_) => scope.strings(value),
            other => self
                .local(inst)
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(as_text).collect())
                .or_else(|| scope.strings(other)),
        };
        list.is_some_and(|l| l.iter().any(|x| x == v))
    }

    fn text_field(&self, comp: &Component, t: &TextField, scope: &Scope, inst: &str) -> Option<El> {
        let label = plain_line(&scope.string(&t.label)?, MAX_LINE)?;
        let (now, target) = self.string_value(&t.value, scope, inst);
        let now = now.unwrap_or_default();
        let key = self.ikey(inst);
        let edit = self
            .ui
            .texts
            .get(&key)
            .map(|d| d.state.clone())
            .unwrap_or_else(|| TextEdit::new(now.clone()));
        let placeholder = t
            .placeholder
            .as_ref()
            .and_then(|p| scope.string(p))
            .unwrap_or_default();
        let lens = self.lens;
        let (k1, k2) = (key.clone(), key.clone());
        let tgt = target.clone();
        let init = now.clone();
        let lens_edit = edit_lens(move |s: &mut S| {
            &mut lens(s)
                .texts
                .entry(k1.clone())
                .or_insert_with(|| Draft {
                    state: TextEdit::new(init.clone()),
                    target: tgt.clone(),
                })
                .state
        });
        let on_change = move |s: &mut S, _: &mut rune::Tx| {
            let ui = lens(s);
            if let Some(text) = ui.texts.get(&k2).map(|d| d.state.text.clone()) {
                ui.write(&k2, target.as_deref(), Value::String(text));
            }
        };
        let error = self.error_for(comp, scope, inst);
        let control = match t.variant {
            TextFieldVariant::LongText => TextArea::new(&edit)
                .placeholder(placeholder)
                .label(label.clone())
                .width(None)
                .auto_grow(3, 10)
                .return_inserts_newline(true)
                .invalid(error.is_some())
                .on_edit(lens_edit)
                .on_change(on_change)
                .build(self.kit()),
            variant => {
                let mut ti = TextInput::new(&edit)
                    .placeholder(placeholder)
                    .label(label.clone())
                    .width(None)
                    .invalid(error.is_some());
                if variant == TextFieldVariant::Number {
                    ti = ti.input_mode(rune::InputMode::Decimal);
                }
                ti.on_edit(lens_edit).on_change(on_change).build(self.kit())
            }
        };
        Some(self.field(Some(label), control, comp, scope, inst))
    }

    fn slider(&self, comp: &Component, sl: &Slider, scope: &Scope, inst: &str) -> Option<El> {
        let (min, max) = (sl.min.min(sl.max), sl.min.max(sl.max));
        let (now, target) = self.number_value(&sl.value, scope, inst);
        let now = now.unwrap_or(min).clamp(min, max);
        let label = self.opt_text(&sl.label, scope);
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut ks = KitSlider::new(self.el_key(&format!("{inst}#slider")), now as f32)
            .range(min as f32..=max as f32)
            .fill()
            .on_change(move |s: &mut S, v: f32, _done: bool| {
                if let Some(n) = Number::from_f64(f64::from(v)) {
                    lens(s).write(&place.key, target.as_deref(), Value::Number(n));
                }
            });
        if let Some(steps) = sl.steps.filter(|n| *n > 0)
            && max > min
        {
            ks = ks.step(((max - min) / f64::from(steps)) as f32);
        }
        match &label {
            Some(l) => ks = ks.label(l.clone()).hide_label(),
            None => ks = ks.label("Slider").hide_label(),
        }
        let value_text = format_slider(now);
        let head = row()
            .gap(8.0)
            .w_full()
            .justify_between()
            .child(
                text(label.unwrap_or_default())
                    .font(self.look.font(BODY))
                    .color(self.look.text)
                    .wrap_anywhere()
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                text(value_text)
                    .font(self.look.font(BODY))
                    .color(self.look.secondary),
            )
            .a11y_hidden();
        let mut c = col()
            .gap(4.0)
            .w_full()
            .child(head)
            .child(ks.build(self.kit()));
        if let Some(err) = self.error_for(comp, scope, inst) {
            c = c.child(self.error_line(err));
        }
        Some(c)
    }

    fn date_time(
        &self,
        comp: &Component,
        d: &DateTimeInput,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (raw, target) = self.string_value(&d.value, scope, inst);
        let parsed = raw.as_deref().and_then(parse_iso);
        let label = self.opt_text(&d.label, scope);
        let key = self.ikey(inst);
        let lens = self.lens;
        let a11y = label.clone().unwrap_or_else(|| "Date".into());
        // Without a key of its own the field's segments are named anew each time it's drawn, so the
        // first click on one lost the focus as soon as it had it.
        let field_key = self.el_key(&format!("{inst}#field"));
        let bound = |b: &Option<DynString>| parse_iso(&self.opt_text(b, scope)?);
        let (min, max) = (bound(&d.min), bound(&d.max));
        // rune-kit's date and time segments sit on one line that can't wrap, so past the zoom
        // at which they'd still fit a narrow card they stop growing with the note.
        let capped =
            self.kit()
                .with_text_scale(self.zoom_that_fits(if d.enable_date && d.enable_time {
                    DATE_TIME_WIDTH
                } else {
                    DATE_WIDTH
                }));
        let control = match (d.enable_date, d.enable_time) {
            (true, false) | (false, false) => {
                let value = parsed.and_then(|p| p.date).and_then(date_value);
                let state = self
                    .ui
                    .dates
                    .get(&key)
                    .map(|d| d.state.clone())
                    .unwrap_or_else(|| DateFieldState::new(value));
                let (k1, k2, t1, t2) = (key.clone(), key.clone(), target.clone(), target.clone());
                // No calendar popover: it would need the window's overlay layer, which the slot
                // that places this surface owns. The segments take typing and arrow keys.
                let mut no_layer = Vec::new();
                let day = |b: Option<DateTime>| date_value(b?.date?);
                let mut field = DateField::new(&state)
                    .key(field_key)
                    .show_picker(false)
                    .label(a11y)
                    .width(None);
                let (min, max) = in_order(day(min), day(max));
                if let Some(min) = min {
                    field = field.min(min);
                }
                if let Some(max) = max {
                    field = field.max(max);
                }
                field
                    .on_edit(move |s: &mut S| {
                        &mut lens(s)
                            .dates
                            .entry(k1.clone())
                            .or_insert_with(|| Draft {
                                state: DateFieldState::new(value),
                                target: t1.clone(),
                            })
                            .state
                    })
                    .on_change(move |s: &mut S, v: Option<DateValue>| {
                        let Some(v) = v else { return };
                        let iso = write_iso(DateTime {
                            date: Some((v.year(), v.month().into(), v.day().into())),
                            time: None,
                        });
                        lens(s).write(&k2, t2.as_deref(), Value::String(iso));
                    })
                    .build(&capped, &mut no_layer)
            }
            (false, true) => {
                let value = parsed.and_then(|p| p.time).and_then(time_value);
                let state = self
                    .ui
                    .times
                    .get(&key)
                    .map(|d| d.state.clone())
                    .unwrap_or_else(|| TimeFieldState::new(value));
                let (k1, k2, t1, t2) = (key.clone(), key.clone(), target.clone(), target.clone());
                let time = |b: Option<DateTime>| time_value(b?.time?);
                let mut field = TimeField::new(&state)
                    .key(field_key)
                    .label(a11y)
                    .width(None);
                let (min, max) = in_order(time(min), time(max));
                if let Some(min) = min {
                    field = field.min(min);
                }
                if let Some(max) = max {
                    field = field.max(max);
                }
                field
                    .on_edit(move |s: &mut S| {
                        &mut lens(s)
                            .times
                            .entry(k1.clone())
                            .or_insert_with(|| Draft {
                                state: TimeFieldState::new(value),
                                target: t1.clone(),
                            })
                            .state
                    })
                    .on_change(move |s: &mut S, v: Option<TimeValue>| {
                        let Some(v) = v else { return };
                        let iso = write_iso(DateTime {
                            date: None,
                            time: Some((v.hour().into(), v.minute().into(), v.second().into())),
                        });
                        lens(s).write(&k2, t2.as_deref(), Value::String(iso));
                    })
                    .build(&capped)
            }
            (true, true) => {
                let value = parsed.and_then(|p| {
                    Some(DateTimeValue::new(
                        date_value(p.date?)?,
                        p.time.and_then(time_value).or(TimeValue::hm(0, 0))?,
                    ))
                });
                let state = self
                    .ui
                    .date_times
                    .get(&key)
                    .map(|d| d.state.clone())
                    .unwrap_or_else(|| DateTimeFieldState::new(value));
                let (k1, k2, t1, t2) = (key.clone(), key.clone(), target.clone(), target.clone());
                // A bound that's only a date takes in that whole day.
                let moment = |b: Option<DateTime>, (h, m): (u8, u8)| {
                    let b = b?;
                    Some(DateTimeValue::new(
                        date_value(b.date?)?,
                        b.time.and_then(time_value).or(TimeValue::hm(h, m))?,
                    ))
                };
                let mut field = DateTimeField::new(&state)
                    .key(field_key)
                    .label(a11y)
                    .width(None);
                let (min, max) = in_order(moment(min, (0, 0)), moment(max, (23, 59)));
                if let Some(min) = min {
                    field = field.min(min);
                }
                if let Some(max) = max {
                    field = field.max(max);
                }
                field
                    .on_edit(move |s: &mut S| {
                        &mut lens(s)
                            .date_times
                            .entry(k1.clone())
                            .or_insert_with(|| Draft {
                                state: DateTimeFieldState::new(value),
                                target: t1.clone(),
                            })
                            .state
                    })
                    .on_change(move |s: &mut S, v: Option<DateTimeValue>| {
                        let Some(v) = v else { return };
                        let (dv, tv) = (v.date(), v.time());
                        let iso = write_iso(DateTime {
                            date: Some((dv.year(), dv.month().into(), dv.day().into())),
                            time: Some((tv.hour().into(), tv.minute().into(), tv.second().into())),
                        });
                        lens(s).write(&k2, t2.as_deref(), Value::String(iso));
                    })
                    .build(&capped)
            }
        };
        Some(self.field(label, control, comp, scope, inst))
    }

    fn image(&self, img: &Image, scope: &Scope) -> Option<El> {
        let rel = match &img.source {
            ImageSource::Local(p) => p.clone(),
            ImageSource::Path(p) => scope.get(p).and_then(as_text)?,
            ImageSource::Call(c) => scope.call(c).as_ref().and_then(as_text)?,
        };
        let path = resolve_image(self.look.note_dir.as_deref(), &rel).ok()?;
        let pixels = self.look.images.as_ref()?.pixels(&path)?;
        let fit = match img.fit {
            ImageFit::Cover => rune::SurfaceFit::Fill,
            _ => rune::SurfaceFit::Fit,
        };
        let base = el().pixels_fit(&pixels, fit).role("img");
        Some(match img.variant {
            ImageVariant::Icon => base.size(24.0, 24.0),
            ImageVariant::Avatar => base.size(40.0, 40.0).radius(20.0),
            ImageVariant::SmallFeature => base.w(120.0).max_w_full().radius(8.0),
            ImageVariant::MediumFeature => base.w(320.0).max_w_full().radius(8.0),
            ImageVariant::LargeFeature => base.w_full().radius(8.0),
            ImageVariant::Header => base.w_full().h(160.0).radius(8.0),
        })
    }
}

/// A press on a Button: works out the action from the data model as it is now, and queues it.
fn press(ui: &mut UiState, place: &Place, action: &Action, checks: &[CheckRule]) {
    let Some(surface) = ui.surfaces.get(&place.surface_id) else {
        return;
    };
    let scope = place.scope(surface);
    if failing_check(checks, &scope).is_some() {
        return;
    }
    let event = match action {
        Action::Event {
            name,
            user_message,
            context,
        } => event_from(surface, place, &scope, name, user_message, context, None),
        Action::Call(f) if f.name == "openUrl" => {
            // `call` gives back only http, https and mailto addresses.
            let Some(Value::String(url)) = scope.call(f) else {
                return;
            };
            UiEvent::OpenUrl {
                surface_id: place.surface_id.clone(),
                component_id: place.component_id.clone(),
                url,
            }
        }
        Action::Call(_) => return,
    };
    ui.events.push(event);
}

/// What an `event` action sends from `place`: its message and each context value worked out
/// from the data model as it is now, with `value`, when there is one, added to the context as
/// `"value"`.
fn event_from(
    surface: &Surface,
    place: &Place,
    scope: &Scope,
    name: &str,
    user_message: &Option<DynString>,
    context: &BTreeMap<String, DynValue>,
    value: Option<Value>,
) -> UiEvent {
    let mut ctx = Map::new();
    for (k, v) in context {
        ctx.insert(k.clone(), scope.value(v).unwrap_or(Value::Null));
    }
    if let Some(v) = value {
        ctx.insert("value".into(), v);
    }
    UiEvent::action(
        surface,
        &place.component_id,
        name.to_owned(),
        user_message.as_ref().and_then(|m| scope.string(m)),
        ctx,
    )
}

fn justify(c: El, j: Justify) -> El {
    match j {
        Justify::Start | Justify::Stretch => c,
        Justify::Center => c.justify_center(),
        Justify::End => c.justify_end(),
        Justify::SpaceBetween => c.justify_between(),
        Justify::SpaceAround => c.justify_around(),
        Justify::SpaceEvenly => c.justify_evenly(),
    }
}

fn align(c: El, a: Align, is_row: bool) -> El {
    match a {
        Align::Start => c.items_start(),
        Align::Center => c.items_center(),
        Align::End => c.items_end(),
        // Rows read better with their items centred on the line, as in Notes' toolbars.
        Align::Stretch if is_row => c.items_center(),
        Align::Stretch => c,
    }
}

fn date_value((y, m, d): (i32, u32, u32)) -> Option<DateValue> {
    DateValue::new(y, u8::try_from(m).ok()?, u8::try_from(d).ok()?)
}

fn time_value((h, m, s): (u32, u32, u32)) -> Option<TimeValue> {
    TimeValue::new(
        u8::try_from(h).ok()?,
        u8::try_from(m).ok()?,
        u8::try_from(s).ok()?,
    )
}

/// A field's earliest and latest values, or neither when they're the wrong way round: nothing
/// could be picked between them.
fn in_order<T: PartialOrd>(min: Option<T>, max: Option<T>) -> (Option<T>, Option<T>) {
    match (min, max) {
        (Some(lo), Some(hi)) if lo > hi => (None, None),
        both => both,
    }
}

fn format_slider(v: f64) -> String {
    crate::eval::format_number(v, None, true)
}

/// The weight an agent gave the component `id`, if any.
fn comp_weight<S: 'static>(cx: &Ctx<'_, S>, id: &str) -> Option<f64> {
    cx.surface
        .component(id)
        .and_then(|c| c.weight)
        .filter(|w| w.is_finite() && *w > 0.0)
}
