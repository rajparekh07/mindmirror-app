//! Inputs: Switch, Select, Combobox, RadioGroup, ToggleGroup, Toggle, ButtonGroup, RangeSlider,
//! NumberField and Rating.

use rune::{El, Icon, TextEdit, col, icon, row, text};
use rune_kit::{
    ButtonVariant as KitVariant, IconButton, IconButtonVariant, RadioGroup as KitRadioGroup,
    RadioItem, RangeHandle, RangeSlider as KitRangeSlider, Switch as KitSwitch, TextInput,
};
use serde_json::{Number, Value};

use super::super::super::key_safe;
use super::super::super::look::BODY;
use super::super::super::state::Draft;
use super::super::MAX_LINE;
use super::super::shared::{ThenWith, plain_line};
use super::super::{Ctx, format_slider};
use super::{CHEVRON_DOWN, CHEVRON_UP, MINUS, PLUS, toggle_open};
use crate::eval::{Scope, plain_number};
use crate::kit::{
    ButtonGroup, Combobox, NumberField, RadioGroup, RangeSlider, Rating, Select, Switch, Toggle,
    ToggleGroup,
};
use crate::render::edit_lens;
use crate::{Component, Direction};

/// Most matches a Combobox lists at once.
const MAX_MATCHES: usize = 50;

static STAR_ON: Icon = Icon {
    name: "mm-kit-star-on",
    view: 24.0,
    body: r#"<path d="M12 3.8l2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.7l-5.1 2.7 1-5.6-4.1-4 5.7-.8z" fill="currentColor" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
};
static STAR_OFF: Icon = Icon {
    name: "mm-kit-star-off",
    view: 24.0,
    body: r#"<path d="M12 3.8l2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.7l-5.1 2.7 1-5.6-4.1-4 5.7-.8z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
};

/// The width, in points, that a horizontal RadioGroup's options may take side by side: a narrow
/// card's inside, less room for a container's padding. Options that might need more are stacked.
const HORIZONTAL_RADIO_WIDTH: f32 = 180.0;
/// Each option's circle, the gap beside it and the gap to the next option.
const RADIO_CIRCLE_AND_GAPS: f32 = 40.0;

/// The most room, in points, that the character `c` can take in a radio option's label: wide
/// letters, capitals, and anything outside plain ASCII (wide scripts, emoji) are counted at
/// their widest, so an estimate is never short.
fn widest_width(c: char) -> f32 {
    match c {
        'M' | 'W' | 'm' | 'w' | '@' | '%' => 16.0,
        'A'..='Z' | '0'..='9' => 12.0,
        ' '..='~' => 9.0,
        _ => 18.0,
    }
}

impl<'a, S: 'static> Ctx<'a, S> {
    pub(super) fn kit_switch(
        &self,
        comp: &Component,
        sw: &Switch,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = plain_line(&scope.string(&sw.label)?, MAX_LINE)?;
        let (on, target) = self.bool_value(&sw.value, scope, inst);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let toggle = KitSwitch::new(on)
            .label(label.clone())
            .hide_label()
            .on_toggle(move |s: &mut S| {
                lens(s).write(&place.key, target.as_deref(), Value::Bool(!on))
            })
            .build(self.kit())
            .key(self.el_key(&format!("{inst}#switch")));
        // Label and description on the left in body text, the switch on the right, as in a
        // settings row.
        let mut words = col().gap(2.0).grow(1.0).min_w(0.0).child(
            text(label)
                .font(self.look.font(BODY))
                .color(self.look.text)
                .wrap()
                .a11y_hidden(),
        );
        if let Some(d) = self.opt_text(&sw.description, scope) {
            words = words.child(self.caption(d));
        }
        if let Some(err) = self.error_for(comp, scope, inst) {
            words = words.child(self.error_line(err));
        }
        Some(
            row()
                .gap(12.0)
                .w_full()
                .items_center()
                .child(words)
                .child(toggle),
        )
    }

    pub(super) fn kit_select(
        &self,
        comp: &Component,
        sel: &Select,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let options = self.labels(&sel.options, scope);
        let (current, target) = self.string_value(&sel.value, scope, inst);
        let label = self.opt_text(&sel.label, scope);
        let key = self.ikey(inst);
        let open = self.ui.open.contains(&key);
        let shown = current
            .as_ref()
            .and_then(|c| options.iter().find(|(_, v)| v == c))
            .map(|(l, _)| l.clone());
        let placeholder = self
            .opt_text(&sel.placeholder, scope)
            .unwrap_or_else(|| "Choose".into());
        let lens = self.lens;
        let k2 = key.clone();
        let face = shown
            .as_deref()
            .and_then(|v| plain_line(v, MAX_LINE))
            .or_else(|| plain_line(&placeholder, MAX_LINE))
            .unwrap_or_else(|| "Choose".into());
        let face_name = face.clone();
        let trigger = Self::text_button(face)
            .variant(KitVariant::Outline)
            .pressed(open)
            .trailing(
                icon(if open { &CHEVRON_UP } else { &CHEVRON_DOWN }, 14.0)
                    .color(self.look.secondary),
            )
            .on_press(move |s: &mut S| toggle_open(lens(s), &k2))
            .build(self.kit());
        let trigger = self
            .fit_button(trigger)
            .key(self.el_key(&format!("{inst}#trigger")))
            // Named by what the face shows, after the field's own label.
            .label(
                match label.as_deref().and_then(|l| plain_line(l, MAX_LINE)) {
                    Some(l) => format!("{l}: {face_name}"),
                    None => face_name,
                },
            );
        let mut body = col()
            .gap(4.0)
            .w_full()
            .child(row().max_w_full().min_w(0.0).child(trigger));
        if open {
            let place = self.place(comp, scope, inst);
            let mut list = col()
                .role("listbox")
                .gap(2.0)
                .w_full()
                .padding(4.0)
                .radius(10.0)
                .fill(self.kit().c.layer_01)
                .border(1.0, self.kit().c.border_muted);
            for (l, v) in options.iter().take(super::super::super::MAX_TEMPLATE_ITEMS) {
                let on = current.as_deref() == Some(v.as_str());
                let place = place.clone();
                let target = target.clone();
                let value = v.clone();
                let (w, _) = Self::button_words(l);
                let b = Self::text_button(w)
                    .variant(if on {
                        KitVariant::Contrast
                    } else {
                        KitVariant::Ghost
                    })
                    .pressed(on)
                    .on_press(move |s: &mut S| {
                        let ui = lens(s);
                        ui.write(&place.key, target.as_deref(), Value::String(value.clone()));
                        ui.open.remove(&place.key);
                    })
                    .build(self.kit())
                    .then_with(|e| self.fit_button(e))
                    .role("option")
                    .key(self.el_key(&format!("{inst}#{}", key_safe(v))));
                list = list.child(row().w_full().child(b));
            }
            body = body.child(list);
        }
        Some(self.field(label, body, comp, scope, inst))
    }

    pub(super) fn kit_combobox(
        &self,
        comp: &Component,
        cb: &Combobox,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let options = self.labels(&cb.options, scope);
        let (chosen, target) = self.list_value(&cb.value, scope, inst);
        let label = self.opt_text(&cb.label, scope);
        let filter_key = self.ikey(&format!("{inst}#filter"));
        let typed = self
            .ui
            .texts
            .get(&filter_key)
            .map(|d| d.state.text.clone())
            .unwrap_or_default();
        let query = typed.trim().to_lowercase();
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let multiple = cb.multiple;

        // The chosen values, as chips the user can remove.
        let mut chips = row().gap(6.0).flex_wrap().w_full();
        let mut any_chip = false;
        for v in &chosen {
            let Some((l, _)) = options.iter().find(|(_, ov)| ov == v) else {
                continue;
            };
            any_chip = true;
            let rest: Vec<Value> = chosen
                .iter()
                .filter(|x| *x != v)
                .cloned()
                .map(Value::String)
                .collect();
            let place = place.clone();
            let target = target.clone();
            let (w, _) = Self::button_words(l);
            chips = chips.child(
                Self::text_button(w)
                    .variant(KitVariant::Outline)
                    .trailing(
                        icon(super::super::icons::named("close")?, 12.0).color(self.look.secondary),
                    )
                    .on_press(move |s: &mut S| {
                        lens(s).write(&place.key, target.as_deref(), Value::Array(rest.clone()))
                    })
                    .build(self.kit())
                    .then_with(|e| self.fit_button(e))
                    .label(format!("Remove {}", Self::button_words(l).0))
                    .key(self.el_key(&format!("{inst}#chip-{}", key_safe(v)))),
            );
        }

        let edit = self
            .ui
            .texts
            .get(&filter_key)
            .map(|d| d.state.clone())
            .unwrap_or_else(|| TextEdit::new(""));
        let fk = filter_key.clone();
        let placeholder = self
            .opt_text(&cb.placeholder, scope)
            .unwrap_or_else(|| "Search".into());
        let input = TextInput::new(&edit)
            .placeholder(placeholder)
            .label(label.clone().unwrap_or_else(|| "Search".into()))
            .width(None)
            .on_edit(edit_lens(move |s: &mut S| {
                &mut lens(s)
                    .texts
                    .entry(fk.clone())
                    .or_insert_with(|| Draft {
                        state: TextEdit::new(""),
                        target: None,
                    })
                    .state
            }))
            .build(self.kit())
            .key(self.el_key(&format!("{inst}#filter")));

        let open_key = self.ikey(inst);
        let listed = self.ui.open.contains(&open_key);
        let ok2 = open_key.clone();
        let show_all = IconButton::new(if listed { &CHEVRON_UP } else { &CHEVRON_DOWN })
            .variant(IconButtonVariant::Ghost)
            .label(if listed {
                "Hide options"
            } else {
                "Show all options"
            })
            .on_press(move |s: &mut S| toggle_open(lens(s), &ok2))
            .build(self.kit())
            .key(self.el_key(&format!("{inst}#all")));
        let mut body = col().gap(6.0).w_full();
        if any_chip {
            body = body.child(chips);
        }
        body = body.child(
            row()
                .gap(4.0)
                .w_full()
                .items_center()
                .child(col().grow(1.0).min_w(0.0).child(input))
                .child(show_all),
        );

        let open = listed || !query.is_empty();
        if open {
            let matches: Vec<&(String, String)> = options
                .iter()
                .filter(|(l, _)| query.is_empty() || l.to_lowercase().contains(&query))
                .take(MAX_MATCHES)
                .collect();
            let mut list = col()
                .role("listbox")
                .gap(2.0)
                .w_full()
                .padding(4.0)
                .radius(10.0)
                .fill(self.kit().c.layer_01)
                .border(1.0, self.kit().c.border_muted);
            if matches.is_empty() {
                list = list.child(self.caption("No matches".into()).padding(6.0));
            }
            for (l, v) in matches {
                let on = chosen.contains(v);
                let next: Vec<Value> = if !multiple {
                    vec![Value::String(v.clone())]
                } else if on {
                    chosen
                        .iter()
                        .filter(|x| *x != v)
                        .cloned()
                        .map(Value::String)
                        .collect()
                } else {
                    chosen
                        .iter()
                        .cloned()
                        .chain(std::iter::once(v.clone()))
                        .map(Value::String)
                        .collect()
                };
                let place = place.clone();
                let target = target.clone();
                let fk = filter_key.clone();
                let (w, _) = Self::button_words(l);
                let b = Self::text_button(w)
                    .variant(if on {
                        KitVariant::Contrast
                    } else {
                        KitVariant::Ghost
                    })
                    .pressed(on)
                    .on_press(move |s: &mut S| {
                        let ui = lens(s);
                        ui.write(&place.key, target.as_deref(), Value::Array(next.clone()));
                        if !multiple {
                            ui.open.remove(&place.key);
                            ui.texts.remove(&fk);
                        }
                    })
                    .build(self.kit())
                    .then_with(|e| self.fit_button(e))
                    .role("option")
                    .key(self.el_key(&format!("{inst}#{}", key_safe(v))));
                list = list.child(row().w_full().child(b));
            }
            body = body.child(list);
        }
        Some(self.field(label, body, comp, scope, inst))
    }

    pub(super) fn kit_radio_group(
        &self,
        comp: &Component,
        rg: &RadioGroup,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let options = self.labels(&rg.options, scope);
        let (current, target) = self.string_value(&rg.value, scope, inst);
        let label = self.opt_text(&rg.label, scope);
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut g = KitRadioGroup::new().key(self.el_key(&format!("{inst}#group")));
        if let Some(l) = &label {
            g = g.label(l.clone()).hide_label();
        }
        // rune-kit lays a horizontal group out on one line that neither wraps nor gives way,
        // so options that may not fit beside each other are stacked, keeping every one on the
        // card. Short options still sit side by side.
        let fits_beside = options.len() <= 3
            && options
                .iter()
                .map(|(l, _)| l.chars().map(widest_width).sum::<f32>() + RADIO_CIRCLE_AND_GAPS)
                .sum::<f32>()
                // Labels and circles grow with the note's zoom; the card's width doesn't.
                * self.look.zoom.max(1.0)
                <= HORIZONTAL_RADIO_WIDTH;
        if rg.direction == Direction::Horizontal && fits_beside {
            g = g.horizontal();
        }
        for (l, v) in &options {
            let on = current.as_deref() == Some(v.as_str());
            let place = place.clone();
            let target = target.clone();
            let value = v.clone();
            g = g.item(
                RadioItem::new(l.clone(), on)
                    .label_with(super::super::shared::wrapping_label(l.clone()))
                    .key(self.el_key(&format!("{inst}#{}", key_safe(v))))
                    .on_select(move |s: &mut S| {
                        lens(s).write(&place.key, target.as_deref(), Value::String(value.clone()))
                    }),
            );
        }
        Some(self.field(label, g.build(self.kit()), comp, scope, inst))
    }

    pub(super) fn kit_toggle_group(
        &self,
        comp: &Component,
        tg: &ToggleGroup,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let options = self.labels(&tg.options, scope);
        let (chosen, target) = self.list_value(&tg.value, scope, inst);
        let label = self.opt_text(&tg.label, scope);
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut r = row()
            .gap(2.0)
            .flex_wrap()
            .max_w_full()
            .min_w(0.0)
            .padding(2.0)
            .radius(10.0)
            .fill(self.kit().c.layer_01)
            .role(if tg.multiple { "group" } else { "radiogroup" });
        if let Some(l) = &label {
            r = r.label(l.clone());
        }
        for (l, v) in &options {
            let on = chosen.contains(v);
            let next: Vec<Value> = if !tg.multiple {
                vec![Value::String(v.clone())]
            } else if on {
                chosen
                    .iter()
                    .filter(|x| *x != v)
                    .cloned()
                    .map(Value::String)
                    .collect()
            } else {
                chosen
                    .iter()
                    .cloned()
                    .chain(std::iter::once(v.clone()))
                    .map(Value::String)
                    .collect()
            };
            let place = place.clone();
            let target = target.clone();
            let (w, _) = Self::button_words(l);
            r = r.child(
                Self::text_button(w)
                    .variant(if on {
                        KitVariant::Contrast
                    } else {
                        KitVariant::Ghost
                    })
                    .pressed(on)
                    .on_press(move |s: &mut S| {
                        lens(s).write(&place.key, target.as_deref(), Value::Array(next.clone()))
                    })
                    .build(self.kit())
                    .then_with(|e| self.fit_button(e))
                    .key(self.el_key(&format!("{inst}#{}", key_safe(v)))),
            );
        }
        Some(self.field(label, row().child(r), comp, scope, inst))
    }

    pub(super) fn kit_toggle(
        &self,
        comp: &Component,
        t: &Toggle,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = scope.string(&t.label)?;
        let (on, target) = self.bool_value(&t.value, scope, inst);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let words = plain_line(&label, MAX_LINE)?;
        let mut b = Self::text_button(words)
            .variant(if on {
                KitVariant::Contrast
            } else {
                KitVariant::Outline
            })
            .pressed(on)
            .on_press(move |s: &mut S| {
                lens(s).write(&place.key, target.as_deref(), Value::Bool(!on))
            });
        if let Some(name) = &t.icon
            && let Some(glyph) = self.icon(name, scope, 14.0)
        {
            b = b.leading(glyph);
        }
        Some(self.fit_button(b.build(self.kit())))
    }

    pub(super) fn kit_button_group(
        &self,
        g: &ButtonGroup,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        // Wraps like a row of buttons, so Deny at its end is always on the card.
        let mut r = row()
            .gap(0.0)
            .role("group")
            .padding(2.0)
            .radius(10.0)
            .border(1.0, self.kit().c.border_muted)
            .flex_wrap()
            .max_w_full()
            .min_w(0.0);
        for id in &g.children {
            if let Some(el) = self.node(id, scope, suffix, depth + 1) {
                r = r.child(el);
            }
        }
        Some(row().max_w_full().min_w(0.0).child(r))
    }

    pub(super) fn kit_range_slider(
        &self,
        comp: &Component,
        rs: &RangeSlider,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (min, max) = (rs.min.min(rs.max), rs.min.max(rs.max));
        let (lo, lo_target) = self.number_value(&rs.low, scope, &format!("{inst}#low"));
        let (hi, hi_target) = self.number_value(&rs.high, scope, &format!("{inst}#high"));
        let lo = lo.unwrap_or(min).clamp(min, max);
        let hi = hi.unwrap_or(max).clamp(lo, max);
        let label = self.opt_text(&rs.label, scope);
        let lens = self.lens;
        let lo_place = self.place(comp, scope, &format!("{inst}#low"));
        let hi_place = self.place(comp, scope, &format!("{inst}#high"));
        let touched = self.ikey(inst);
        let mut ks =
            KitRangeSlider::new(self.el_key(&format!("{inst}#range")), lo as f32, hi as f32)
                .range(min as f32..=max as f32)
                .low_label(
                    format!("{} minimum", label.clone().unwrap_or_default())
                        .trim()
                        .to_string(),
                )
                .high_label(
                    format!("{} maximum", label.clone().unwrap_or_default())
                        .trim()
                        .to_string(),
                )
                .on_change(move |s: &mut S, handle: RangeHandle, v: f32, _done: bool| {
                    let Some(n) = Number::from_f64(f64::from(v)) else {
                        return;
                    };
                    let ui = lens(s);
                    match handle {
                        RangeHandle::Low => {
                            ui.write(&lo_place.key, lo_target.as_deref(), Value::Number(n))
                        }
                        RangeHandle::High => {
                            ui.write(&hi_place.key, hi_target.as_deref(), Value::Number(n))
                        }
                    }
                    ui.touched.insert(touched.clone());
                });
        if let Some(steps) = rs.steps.filter(|n| *n > 0) {
            ks = ks.step(((max - min) / f64::from(steps)) as f32);
        }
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
                text(format!("{} – {}", format_slider(lo), format_slider(hi)))
                    .font(self.look.font(BODY))
                    .color(self.look.secondary),
            )
            .a11y_hidden();
        let mut c = col()
            .gap(4.0)
            .w_full()
            .child(head)
            // rune-kit's RangeSlider has no fill option yet; widen it to the field.
            .child(ks.build(self.kit()).w_full());
        if let Some(err) = self.error_for(comp, scope, inst) {
            c = c.child(self.error_line(err));
        }
        Some(c)
    }

    pub(super) fn kit_number_field(
        &self,
        comp: &Component,
        n: &NumberField,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = plain_line(&scope.string(&n.label)?, MAX_LINE)?;
        let (now, target) = self.number_value(&n.value, scope, inst);
        let key = self.ikey(inst);
        let shown = now.map(plain_number).unwrap_or_default();
        let edit = self
            .ui
            .texts
            .get(&key)
            .map(|d| d.state.clone())
            .unwrap_or_else(|| TextEdit::new(shown.clone()));
        let lens = self.lens;
        let (k1, k2) = (key.clone(), key.clone());
        let tgt = target.clone();
        let init = shown.clone();
        let (min, max) = (n.min, n.max);
        let clamp = move |v: f64| {
            let v = min.map_or(v, |m| v.max(m));
            max.map_or(v, |m| v.min(m))
        };
        let t2 = target.clone();
        let input = TextInput::new(&edit)
            .label(label.clone())
            .width(None)
            .input_mode(rune::InputMode::Decimal)
            .on_edit(edit_lens(move |s: &mut S| {
                &mut lens(s)
                    .texts
                    .entry(k1.clone())
                    .or_insert_with(|| Draft {
                        state: TextEdit::new(init.clone()),
                        target: tgt.clone(),
                    })
                    .state
            }))
            .on_change(move |s: &mut S, _: &mut rune::Tx| {
                let ui = lens(s);
                let typed = ui.texts.get(&k2).map(|d| d.state.text.clone());
                if let Some(v) = typed.as_deref().and_then(parse_number)
                    && let Some(num) = Number::from_f64(clamp(v))
                {
                    ui.write(&k2, t2.as_deref(), Value::Number(num));
                }
            })
            .build(self.kit())
            .key(self.el_key(&format!("{inst}#input")));
        let step = n.step;
        let stepper = |glyph: &'static Icon, delta: f64, name: &str, enabled: bool| {
            let key = key.clone();
            let target = target.clone();
            let start = now.unwrap_or_else(|| min.unwrap_or(0.0));
            let mut b = IconButton::new(glyph)
                .variant(IconButtonVariant::Neutral)
                .label(format!("{name} {label}"))
                .disabled(!enabled);
            if enabled {
                b = b.on_press(move |s: &mut S| {
                    let v = clamp(start + delta);
                    if let Some(num) = Number::from_f64(v) {
                        let ui = lens(s);
                        ui.texts.remove(&key);
                        ui.write(&key, target.as_deref(), Value::Number(num));
                    }
                });
            }
            b.build(self.kit())
                .key(self.el_key(&format!("{inst}#{}", name.to_lowercase())))
        };
        let can_down = match (now, min) {
            (Some(v), Some(m)) => v > m,
            _ => true,
        };
        let can_up = match (now, max) {
            (Some(v), Some(m)) => v < m,
            _ => true,
        };
        let control = row()
            .gap(6.0)
            .w_full()
            .items_center()
            .child(stepper(&MINUS, -step, "Decrease", can_down))
            .child(col().grow(1.0).min_w(0.0).child(input))
            .child(stepper(&PLUS, step, "Increase", can_up));
        Some(self.field(Some(label), control, comp, scope, inst))
    }

    pub(super) fn kit_rating(
        &self,
        comp: &Component,
        r: &Rating,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (now, target) = self.number_value(&r.value, scope, inst);
        let now = now.unwrap_or(0.0).clamp(0.0, f64::from(r.max));
        let filled = now.round() as u32;
        let label = self.opt_text(&r.label, scope);
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut stars = row()
            .gap(2.0)
            .flex_wrap()
            .max_w_full()
            .min_w(0.0)
            .role(if r.read_only { "img" } else { "radiogroup" })
            .label(format!(
                "{}{} of {} stars",
                label.as_ref().map(|l| format!("{l}: ")).unwrap_or_default(),
                plain_number(now),
                r.max
            ));
        for i in 1..=r.max {
            let glyph = if i <= filled { &STAR_ON } else { &STAR_OFF };
            let color = if i <= filled {
                self.kit().c.warning.fg
            } else {
                self.look.secondary
            };
            if r.read_only {
                stars = stars.child(icon(glyph, 18.0).color(color).a11y_hidden());
            } else {
                let place = place.clone();
                let target = target.clone();
                stars = stars.child(
                    IconButton::from_el(icon(glyph, 18.0).color(color))
                        .variant(IconButtonVariant::Ghost)
                        .label(format!("{i} of {} stars", r.max))
                        .on_press(move |s: &mut S| {
                            lens(s).write(&place.key, target.as_deref(), Value::Number(i.into()))
                        })
                        .build(self.kit())
                        .key(self.el_key(&format!("{inst}#{i}"))),
                );
            }
        }
        let mut c = col().gap(4.0).shrink().min_w(0.0).max_w_full();
        if let Some(l) = label {
            c = c.child(
                text(l)
                    .font(self.look.font(BODY))
                    .color(self.look.text)
                    .wrap_anywhere()
                    .max_w_full()
                    .a11y_hidden(),
            );
        }
        c = c.child(stars);
        if let Some(err) = self.error_for(comp, scope, inst) {
            c = c.child(self.error_line(err));
        }
        Some(c)
    }
}

/// A number as typed: digits with an optional sign and decimal point (comma accepted).
fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim().replace(',', ".");
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}
