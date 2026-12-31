//! What the basic and the kit components draw with: reading an input's value, labels and
//! messages, plain lines of text, and sizing a button.

use rune::{El, col, row, text};
use rune_kit::{ButtonMetrics, ControlSize, Field};
use serde_json::Value;

use super::super::look::CAPTION;
use super::super::state::InstanceKey;
use super::{Ctx, MAX_LINE, NARROW_CARD_W, ROOM_INSIDE_PADDING};
use crate::eval::{Scope, as_text};
use crate::{CheckRule, ChoiceOption, Component, DynBool, DynNumber, DynString, DynStringList};

impl<'a, S: 'static> Ctx<'a, S> {
    /// The message to show under an input, once the user has changed it.
    pub(super) fn error_for(&self, comp: &Component, scope: &Scope, inst: &str) -> Option<String> {
        if !self.ui.touched.contains(&self.ikey(inst)) {
            return None;
        }
        failing_check(&comp.checks, scope)
    }

    /// The note's zoom, or less if that's what keeps a line of `need` points at actual size,
    /// which can't wrap, inside the card; never less than actual size.
    pub(in crate::render) fn zoom_that_fits(&self, need: f32) -> f32 {
        // A known width is the whole card's; containers inside it take some of it as padding.
        let width = self
            .look
            .width
            .map_or(NARROW_CARD_W, |w| w * ROOM_INSIDE_PADDING);
        self.look.zoom.min((width / need).max(1.0))
    }

    /// A built kit button, sized the way every button is: as wide as the card at most, as tall
    /// as its wrapped label, and never shorter than the kit's button. Its row wraps, so it
    /// gives way only when its label alone is wider than the line, at any zoom, and then wraps,
    /// keeping a button beside it, such as Deny, whole inside the card.
    pub(in crate::render) fn fit_button(&self, built: El) -> El {
        let k = self.kit();
        let mut floor = k
            .metrics
            .button
            .unwrap_or_else(|| ButtonMetrics::kit(k))
            .get(ControlSize::Regular)
            .height;
        if k.touch_controls() {
            floor = floor.max(44.0);
        }
        built
            .max_w_full()
            .h_fit()
            .min_h(floor)
            .py(2.0)
            .shrink()
            .min_w(0.0)
    }

    /// The input's current value: its local value when unbound and changed, else the bound data
    /// or the literal.
    pub(super) fn local(&self, inst: &str) -> Option<&Value> {
        self.ui.locals.get(&self.ikey(inst))
    }

    pub(super) fn ikey(&self, inst: &str) -> InstanceKey {
        (self.surface.id.clone(), inst.to_string())
    }

    /// A boolean input's value and where it writes.
    pub(super) fn bool_value(
        &self,
        v: &DynBool,
        scope: &Scope,
        inst: &str,
    ) -> (bool, Option<Vec<String>>) {
        match v {
            DynBool::Path(p) => (
                scope.get(p).and_then(Value::as_bool).unwrap_or(false),
                scope.tokens(p),
            ),
            other => (
                self.local(inst)
                    .and_then(Value::as_bool)
                    .or_else(|| scope.boolean(other))
                    .unwrap_or(false),
                None,
            ),
        }
    }

    /// A string input's value and where it writes.
    pub(super) fn string_value(
        &self,
        v: &DynString,
        scope: &Scope,
        inst: &str,
    ) -> (Option<String>, Option<Vec<String>>) {
        match v {
            DynString::Path(p) => (scope.get(p).and_then(as_text), scope.tokens(p)),
            other => (
                self.local(inst)
                    .and_then(as_text)
                    .or_else(|| scope.string(other)),
                None,
            ),
        }
    }

    /// A string-list input's value and where it writes.
    pub(super) fn list_value(
        &self,
        v: &DynStringList,
        scope: &Scope,
        inst: &str,
    ) -> (Vec<String>, Option<Vec<String>>) {
        match v {
            DynStringList::Path(p) => (scope.strings(v).unwrap_or_default(), scope.tokens(p)),
            other => (
                self.local(inst)
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(as_text).collect())
                    .or_else(|| scope.strings(other))
                    .unwrap_or_default(),
                None,
            ),
        }
    }

    /// A number input's value (if any) and where it writes.
    pub(super) fn number_value(
        &self,
        v: &DynNumber,
        scope: &Scope,
        inst: &str,
    ) -> (Option<f64>, Option<Vec<String>>) {
        match v {
            DynNumber::Path(p) => (scope.number(v), scope.tokens(p)),
            other => (
                self.local(inst)
                    .and_then(Value::as_f64)
                    .or_else(|| scope.number(other)),
                None,
            ),
        }
    }

    pub(super) fn labels(&self, options: &[ChoiceOption], scope: &Scope) -> Vec<(String, String)> {
        options
            .iter()
            // Each option's label is one plain line wherever it's drawn or read.
            .filter_map(|o| {
                let l = plain_line(&scope.string(&o.label)?, MAX_LINE)?;
                Some((l, o.value.clone()))
            })
            .collect()
    }

    /// An optional label, placeholder or one-line description, as one plain line.
    pub(super) fn opt_text(&self, v: &Option<DynString>, scope: &Scope) -> Option<String> {
        v.as_ref()
            .and_then(|s| scope.string(s))
            .and_then(|s| plain_line(&s, MAX_LINE))
    }

    pub(super) fn caption(&self, s: String) -> El {
        text(s)
            .font(self.look.font(CAPTION))
            .color(self.look.secondary)
            .wrap_anywhere()
    }

    pub(super) fn error_line(&self, s: String) -> El {
        text(s)
            .font(self.look.font(CAPTION))
            .color(self.look.danger)
            .wrap()
    }

    /// Wraps `control` in a labelled field with the input's check message.
    pub(in crate::render) fn field(
        &self,
        label: Option<String>,
        control: El,
        comp: &Component,
        scope: &Scope,
        inst: &str,
    ) -> El {
        let field = Field::new()
            .control(control)
            .error_opt(self.error_for(comp, scope, inst))
            .build(self.kit());
        let Some(l) = label.and_then(|l| plain_line(&l, MAX_LINE)) else {
            return field;
        };
        // rune-kit's Field draws its label on one line, so a long one would run past the card.
        // The same group and label, drawn here so the label wraps.
        let k = self.kit();
        rune_kit::headless::FieldGroup::new(col().gap(8.0).w_full().items_start())
            .label_opt(Some(l.clone()))
            .build()
            .child(
                row()
                    .key("label")
                    .w_full()
                    .min_h(k.text_size(16.0))
                    .gap(4.0)
                    .center_y()
                    .child(
                        text(l)
                            .key("text")
                            .font(rune::TextStyle {
                                line_height: k.text_size(16.0),
                                ..k.ty.ui_medium
                            })
                            .color(k.c.text_base)
                            .wrap_anywhere()
                            .shrink()
                            .min_w(0.0),
                    )
                    .a11y_hidden(),
            )
            .child(field)
    }
}

/// The first `@checks` rule that fails, with its message. A rule that can't be worked out
/// (data still missing, a pattern that doesn't compile) doesn't fail.
pub(crate) fn failing_check(checks: &[CheckRule], scope: &Scope) -> Option<String> {
    checks
        .iter()
        .find_map(|c| match scope.boolean(&c.condition) {
            Some(false) => Some(
                c.message
                    .clone()
                    .unwrap_or_else(|| "Check this value.".to_string()),
            ),
            _ => None,
        })
}

/// `s` as one line with nothing hidden, for words an agent sends: line breaks and tabs become
/// spaces, controls, direction marks and other hidden characters go, and it's cut to `max`
/// characters. `None` when nothing is left.
pub(in crate::render) fn plain_line(s: &str, max: usize) -> Option<String> {
    let shown = |c: char| !c.is_control() && !crate::value::hides_text(c);
    let mut out = String::new();
    let mut n = 0;
    let mut chars = s.chars();
    for c in chars.by_ref() {
        if c.is_whitespace() {
            if n > 0 && !out.ends_with(' ') {
                out.push(' ');
                n += 1;
            }
        } else if shown(c) {
            out.push(c);
            n += 1;
        }
        if n >= max {
            break;
        }
    }
    let mut out = out.trim_end().to_owned();
    // Cut short with words still to come: say so, as a cut label does on screen.
    if n >= max && chars.any(|c| !c.is_whitespace() && shown(c)) {
        out.pop();
        out.push('…');
    }
    (!out.is_empty()).then_some(out)
}

/// `f(self)`, for a step in the middle of a builder chain.
pub(crate) trait ThenWith: Sized {
    fn then_with(self, f: impl FnOnce(Self) -> Self) -> Self {
        f(self)
    }
}
impl ThenWith for El {}

/// A radio item's label that wraps, drawn in the item's own type and ink.
pub(in crate::render) fn wrapping_label(
    words: String,
) -> impl FnOnce(rune::TextStyle, rune::Color) -> El + 'static {
    move |font, ink| {
        text(words)
            .font(font)
            .color(ink)
            .wrap_anywhere()
            .shrink()
            .min_w(0.0)
    }
}
