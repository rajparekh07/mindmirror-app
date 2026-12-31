//! Drawing the kit's pickers: Calendar, ColorPicker and TransferList.
//!
//! Each writes what the user picks to its value, as other inputs do, and shows its `checks`
//! once the user has changed it. They draw in the page's flow inside the agent's surface; none
//! opens a popover.

use rune::{El, TextEdit, col, row, text};
use rune_kit::{
    Button as KitButton, ButtonVariant as KitVariant, ColorPicker as KitColor, DatePicker,
    DatePickerState, DateRange, DateValue, Hsv, Weekday,
};
use serde_json::{Map, Value};

use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::{Draft, InstanceKey};
use super::super::Ctx;
use crate::eval::Scope;
use crate::kit::{
    Calendar, CalendarMode, ColorPicker, Picked, TransferList, WeekStart, Ymd, hex_code, picked,
};
use crate::render::edit_lens;
use crate::{Component, DynValue};

/// What one Calendar draws, counted toward the drawing limit: 42 day cells, 7 weekday names,
/// the month's title and its 4 buttons.
const CALENDAR_PARTS: usize = 54;
/// What a TransferList draws besides its rows: the heading, two titles, two "Nothing here"
/// lines at most and four move buttons.
const TRANSFER_PARTS: usize = 9;
/// What one ColorPicker draws besides its swatches.
const COLOR_PARTS: usize = 10;

fn date((y, m, d): Ymd) -> Option<DateValue> {
    DateValue::new(y, u8::try_from(m).ok()?, u8::try_from(d).ok()?)
}

fn iso(d: DateValue) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

impl<'a, S: 'static> Ctx<'a, S> {
    fn heading(&self, label: &str) -> El {
        text(label.to_owned())
            .font(self.look.font(BODY))
            .color(self.look.text)
            .wrap_anywhere()
            .a11y_hidden()
    }

    pub(super) fn kit_calendar(
        &self,
        comp: &Component,
        c: &Calendar,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (raw, target) = match &c.value {
            DynValue::Path(p) => (scope.get(p).cloned(), scope.tokens(p)),
            other => (
                self.local(inst).cloned().or_else(|| scope.value(other)),
                None,
            ),
        };
        let label = self.opt_text(&c.label, scope);
        let key: InstanceKey = self.ikey(inst);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let now =
            match picked(raw.as_ref(), c.mode) {
                Ok(p) => p,
                Err(_) => {
                    // A binding that holds something else draws a note, as a chart's data does.
                    return Some(
                        col()
                            .gap(4.0)
                            .children(label.map(|l| self.heading(&l)))
                            .child(self.error_line(
                                "This calendar's value isn't a date it can show.".into(),
                            )),
                    );
                }
            };
        let fresh = {
            let month = c
                .month
                .and_then(|(y, m)| u8::try_from(m).ok().map(|m| (y, m)));
            move || match (c.mode, now) {
                (CalendarMode::Single, Some(Picked::Day(d))) => DatePickerState::new(date(d)),
                (CalendarMode::Range, Some(Picked::Range(a, b))) => DatePickerState::new_range(
                    date(a).zip(date(b)).map(|(a, b)| DateRange::new(a, b)),
                ),
                (CalendarMode::Single, _) => match month {
                    Some((y, m)) => DatePickerState::for_month(y, m),
                    None => DatePickerState::new(None),
                },
                (CalendarMode::Range, _) => match month {
                    Some((y, m)) => DatePickerState::for_month_range(y, m),
                    None => DatePickerState::new_range(None),
                },
            }
        };
        let state = self
            .ui
            .calendars
            .get(&key)
            .map(|d| d.state.clone())
            .unwrap_or_else(&fresh);
        let starting = fresh();
        let (k1, t1) = (key.clone(), target.clone());
        let a11y = label.clone().unwrap_or_else(|| "Calendar".into());
        // A month draws up to 42 days, 7 weekday names and its header, all counted toward the
        // surface's drawing limit; a calendar the budget can't cover isn't drawn.
        if !self.charge_many(CALENDAR_PARTS) {
            return Some(self.error_line(
                "This calendar isn't drawn: the card already shows as much as it can.".into(),
            ));
        }
        let mut cal = DatePicker::new(&state)
            .key(self.el_key(&format!("{inst}#cal")))
            .label(a11y)
            .first_day_of_week(match c.week_start {
                WeekStart::Monday => Weekday::Monday,
                WeekStart::Sunday => Weekday::Sunday,
            })
            .on_edit(edit_lens(move |s: &mut S| {
                &mut lens(s)
                    .calendars
                    .entry(k1.clone())
                    .or_insert_with(|| Draft {
                        state: starting.clone(),
                        target: t1.clone(),
                    })
                    .state
            }));
        if let Some(d) = c.min.and_then(date) {
            cal = cal.min(d);
        }
        if let Some(d) = c.max.and_then(date) {
            cal = cal.max(d);
        }
        cal = match c.mode {
            CalendarMode::Single => {
                let (place, target) = (place.clone(), target.clone());
                cal.on_select(move |s: &mut S, d: DateValue| {
                    lens(s).write(&place.key, target.as_deref(), Value::String(iso(d)))
                })
            }
            CalendarMode::Range => {
                let (place, target) = (place.clone(), target.clone());
                cal.on_select_range(move |s: &mut S, r: DateRange| {
                    let mut o = Map::new();
                    o.insert("start".into(), Value::String(iso(r.start)));
                    o.insert("end".into(), Value::String(iso(r.end)));
                    lens(s).write(&place.key, target.as_deref(), Value::Object(o))
                })
            }
        };
        let mut out = col().gap(6.0).max_w_full().clip_rounded(0.0);
        if let Some(l) = &label {
            out = out.child(self.heading(l));
        }
        // The month grid's seven columns can't wrap, so the grid grows with the note's zoom only
        // as far as the card's width lets it; its heading grows anyway.
        let at_size = self
            .kit()
            .with_text_scale(self.zoom_that_fits(CALENDAR_WIDTH));
        out = out.child(cal.build(&at_size));
        if let Some(err) = self.error_for(comp, scope, inst) {
            out = out.child(self.error_line(err));
        }
        Some(out)
    }

    pub(super) fn kit_color_picker(
        &self,
        comp: &Component,
        c: &ColorPicker,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (raw, target) = self.string_value(&c.value, scope, inst);
        let label = self.opt_text(&c.label, scope);
        let key = self.ikey(inst);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let code = raw.as_deref().and_then(hex_code);
        if raw.as_deref().is_some_and(|r| !r.is_empty()) && code.is_none() {
            return Some(
                col()
                    .gap(4.0)
                    .children(label.map(|l| self.heading(&l)))
                    .child(self.error_line("This colour isn't a #rrggbb code.".into())),
            );
        }
        let code = code.unwrap_or_else(|| "#808080".into());
        // Mid-drag the picker keeps its own hue; once the value moves on, the value wins.
        let hsv = self
            .ui
            .colors
            .get(&key)
            .copied()
            .filter(|h| hex_code(&h.hex()).as_deref() == Some(code.as_str()))
            .or_else(|| Hsv::from_hex(&code))
            .unwrap_or_default();
        let hex_key = self.ikey(&format!("{inst}#hex"));
        let edit = self
            .ui
            .texts
            .get(&hex_key)
            .map(|d| d.state.clone())
            .unwrap_or_else(|| TextEdit::new(code.clone()));
        let swatches: Vec<Hsv> = c.swatches.iter().filter_map(|s| Hsv::from_hex(s)).collect();
        let (hk, ht, start) = (hex_key.clone(), target.clone(), code.clone());
        let write = {
            let (place, target, key) = (place.clone(), target.clone(), key.clone());
            move |s: &mut S, h: Hsv| {
                let ui = lens(s);
                ui.colors.insert(key.clone(), h);
                let Some(code) = hex_code(&h.hex()) else {
                    return;
                };
                ui.write(&place.key, target.as_deref(), Value::String(code));
            }
        };
        let w2 = write.clone();
        // The square, the strip, the hex field, the preview and each swatch count toward the
        // drawing limit.
        if !self.charge_many(COLOR_PARTS + swatches.len()) {
            return Some(self.error_line(
                "This colour picker isn't drawn: the card already shows as much as it can.".into(),
            ));
        }
        let picker = KitColor::new(hsv)
            .label(label.clone().unwrap_or_else(|| "Colour".into()))
            .size(220.0, 130.0)
            .swatches(swatches)
            .on_change(move |s: &mut S, h, _| write(s, h))
            .on_commit(move |s: &mut S, h, _| w2(s, h))
            .hex_field(
                &edit,
                edit_lens(move |s: &mut S| {
                    &mut lens(s)
                        .texts
                        .entry(hk.clone())
                        .or_insert_with(|| Draft {
                            state: TextEdit::new(start.clone()),
                            target: ht.clone(),
                        })
                        .state
                }),
            )
            .build(self.kit())
            .key(self.el_key(&format!("{inst}#picker")));
        let mut out = col().gap(6.0).max_w_full().clip_rounded(0.0).child(picker);
        if let Some(err) = self.error_for(comp, scope, inst) {
            out = out.child(self.error_line(err));
        }
        Some(out)
    }

    pub(super) fn kit_transfer_list(
        &self,
        comp: &Component,
        t: &TransferList,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (chosen, target) = self.list_value(&t.value, scope, inst);
        let label = self.opt_text(&t.label, scope);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let options = self.labels(&t.options, scope);
        // The whole list, or none of it: a list cut short at the drawing limit would let
        // "Move all" write rows the user never saw. Its heading, two titles, two
        // "Nothing here" lines and four buttons count with its rows.
        if !self.charge_many(TRANSFER_PARTS + options.len()) {
            return Some(self.error_line(
                "This list isn't drawn: the card already shows as much as it can.".into(),
            ));
        }
        let all: Vec<String> = options.iter().map(|(_, v)| v.clone()).collect();
        // Only listed options are shown, and only they are ever written: a chosen value the
        // options don't list is dropped at the user's first move, never sent on unseen.
        let left: Vec<&(String, String)> = options
            .iter()
            .filter(|(_, v)| !chosen.contains(v))
            .collect();
        // In the options' order, each once, so the list shows what a move would write.
        let right: Vec<&(String, String)> =
            options.iter().filter(|(_, v)| chosen.contains(v)).collect();
        let mark = |v: &str| self.ikey(&format!("{inst}#mark#{v}"));
        let marked = |side: &[&(String, String)]| -> Vec<String> {
            side.iter()
                .filter(|(_, v)| self.ui.open.contains(&mark(v)))
                .map(|(_, v)| v.clone())
                .collect()
        };
        let (left_marked, right_marked) = (marked(&left), marked(&right));

        let list = |title: &str, side: &[&(String, String)], which: &str| -> El {
            let mut c = col()
                .gap(1.0)
                .w_full()
                .role("listbox")
                .label(title.to_owned())
                .child(
                    text(title.to_owned())
                        .font(self.look.font(CAPTION))
                        .color(self.look.secondary)
                        .a11y_hidden(),
                );
            if side.is_empty() {
                c = c.child(
                    text("Nothing here")
                        .font(self.look.font(CAPTION))
                        .color(self.look.secondary),
                );
            }
            for (l, v) in side {
                let mk = mark(v);
                let on = self.ui.open.contains(&mk);
                c = c.child(
                    self.row_button(l.clone(), None, None, false, on)
                        .on_press(move |s: &mut S| {
                            let ui = lens(s);
                            if !ui.open.remove(&mk) {
                                ui.open.insert(mk.clone());
                            }
                        })
                        .build(self.kit())
                        .w_full()
                        .label(format!("{l}{}", if on { ", marked" } else { "" }))
                        .key(self.el_key(&format!("{inst}#{which}#{v}"))),
                );
            }
            c
        };

        // Moving writes the chosen side as it now shows, in the options' order.
        let mover = |glyph: &str, name: &str, moved: Vec<String>, to_right: bool, id: &str| -> El {
            let enabled = !moved.is_empty();
            let place = place.clone();
            let target = target.clone();
            let chosen = chosen.clone();
            let all = all.clone();
            let inst_owned = inst.to_owned();
            let surface = self.surface.id.clone();
            let mut b = KitButton::new(glyph.to_owned()).variant(KitVariant::Outline);
            if enabled {
                b = b.on_press(move |s: &mut S| {
                    let next: Vec<String> = all
                        .iter()
                        .filter(|v| {
                            if to_right {
                                chosen.contains(v) || moved.contains(v)
                            } else {
                                chosen.contains(v) && !moved.contains(v)
                            }
                        })
                        .cloned()
                        .collect();
                    let ui = lens(s);
                    for v in &moved {
                        ui.open
                            .remove(&(surface.clone(), format!("{inst_owned}#mark#{v}")));
                    }
                    ui.write(
                        &place.key,
                        target.as_deref(),
                        Value::Array(next.into_iter().map(Value::String).collect()),
                    );
                });
            }
            b.disabled(!enabled)
                .build(self.kit())
                .label(name.to_owned())
                .key(self.el_key(&format!("{inst}#{id}")))
        };
        let left_all: Vec<String> = left.iter().map(|(_, v)| v.clone()).collect();
        let right_all: Vec<String> = right.iter().map(|(_, v)| v.clone()).collect();
        let buttons = col()
            .gap(4.0)
            .items_center()
            .child(mover(
                "»",
                "Move all to the chosen list",
                left_all,
                true,
                "all-right",
            ))
            .child(mover(
                "›",
                "Move marked to the chosen list",
                left_marked,
                true,
                "right",
            ))
            .child(mover("‹", "Move marked back", right_marked, false, "left"))
            .child(mover("«", "Move all back", right_all, false, "all-left"));

        let lists = row()
            .gap(8.0)
            .w_full()
            .items_start()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(list(&t.titles.0, &left, "l")),
            )
            .child(buttons)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(list(&t.titles.1, &right, "r")),
            );
        let mut out = col().gap(6.0).w_full().role("group");
        if let Some(l) = label {
            out = out.label(l.clone()).child(self.heading(&l));
        }
        out = out.child(lists);
        if let Some(err) = self.error_for(comp, scope, inst) {
            out = out.child(self.error_line(err));
        }
        Some(out)
    }
}

/// About the width, in points at actual size, of the Calendar's month grid: a narrow margin
/// card's whole width.
const CALENDAR_WIDTH: f32 = 236.0;
