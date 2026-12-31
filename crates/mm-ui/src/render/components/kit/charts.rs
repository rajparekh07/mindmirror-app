//! Drawing the kit's chart kinds beyond rune-kit's bar and line charts: area, pie, donut and
//! radial Charts, a Gauge and a Sparkline.
//!
//! Each is one vector shape in the page's flow inside the agent's surface, with a legend in
//! plain text where it needs one. None of them takes presses; screen readers get every value
//! in the shape's label.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use rune::{Color, El, Shape, col, el, row, text};
use serde_json::Value;

use super::super::super::look::CAPTION;
use super::super::Ctx;
use super::super::MAX_LINE;
use super::super::shared::plain_line;
use crate::DynValue;
use crate::eval::Scope;
use crate::kit::{
    Chart, ChartKind, ChartRows, Gauge, MAX_VALUE_TEXT, SPARK_POINTS, SparkKind, Sparkline,
    spark_values,
};

/// Gap between slices, in radians, so neighbours stay apart.
const SLICE_GAP: f32 = 0.02;

/// A number as people write it: up to two decimals, no trailing zeros, and a huge or tiny one
/// in short scientific form (`3.4e38`), so it stays readable.
pub(super) fn num(v: f64) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 0.005) {
        let s = format!("{v:.2e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        return format!("{m}e{e}");
    }
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// Points along a circle of radius `r` round `c`, from angle `a0` to `a1` (radians, 0 at the
/// top, clockwise), a point every few degrees.
fn arc(c: [f32; 2], r: f32, a0: f32, a1: f32) -> Vec<[f32; 2]> {
    let steps = (((a1 - a0).abs() / 0.06).ceil() as usize).max(1);
    (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32 - FRAC_PI_2;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

impl<'a, S: 'static> Ctx<'a, S> {
    /// The colours for series or slices, in order: the kit's status colours, then the same a
    /// shade lighter, so eight slices stay apart.
    fn chart_color(&self, i: usize) -> Color {
        let c = &self.kit().c;
        // Warning sits last: in some themes it's close to the accent, so it never comes next.
        let base = [
            c.icon_accent,
            c.success.icon,
            c.info.icon,
            c.danger.icon,
            c.warning.icon,
        ];
        let ink = base[i % base.len()];
        if (i / base.len()) % 2 == 1 {
            ink.alpha(0.55)
        } else {
            ink
        }
    }

    /// A legend row: a swatch and its words.
    fn key_row(&self, i: usize, words: String) -> El {
        row()
            .gap(6.0)
            .items_center()
            .max_w_full()
            .child(el().size(10.0, 10.0).radius(3.0).fill(self.chart_color(i)))
            .child(
                text(words)
                    .font(self.look.font(CAPTION))
                    .color(self.look.text)
                    .wrap()
                    .shrink()
                    .min_w(0.0),
            )
    }

    /// An area, pie, donut or radial chart of `rows`, already checked and charged.
    pub(super) fn kit_more_chart(&self, c: &Chart, rows: &ChartRows, label: String) -> El {
        match c.kind {
            ChartKind::Area => self.area_chart(c, rows, label),
            _ => self.round_chart(c, rows, label),
        }
    }

    fn area_chart(&self, c: &Chart, rows: &ChartRows, label: String) -> El {
        let n = rows.labels.len();
        // Worked out in f64: values may be as large as f32 allows, and their spread larger.
        let all = rows.values.iter().flatten().map(|v| f64::from(*v));
        let (lo, hi) = all.fold((0.0_f64, 0.0_f64), |(l, h), v| (l.min(v), h.max(v)));
        let span = if hi > lo { hi - lo } else { 1.0 };
        let (w, h) = (100.0_f32, 100.0_f32);
        let x = |i: usize| {
            if n > 1 {
                w * i as f32 / (n - 1) as f32
            } else {
                w / 2.0
            }
        };
        let y = |v: f32| h - ((f64::from(v) - lo) / span) as f32 * h;
        let k = self.kit();
        let mut shape = Shape::new().view_box(w, h);
        for g in 1..4 {
            let gy = h * g as f32 / 4.0;
            shape = shape.stroke(vec![[0.0, gy], [w, gy]], 1.0, k.c.border_muted);
        }
        let base = y(0.0_f64.clamp(lo, hi) as f32);
        for (si, values) in rows.values.iter().enumerate() {
            let ink = self.chart_color(si);
            let line: Vec<[f32; 2]> = values
                .iter()
                .enumerate()
                .map(|(i, v)| [x(i), y(*v)])
                .collect();
            let mut area = line.clone();
            area.push([x(n - 1), base]);
            area.push([x(0), base]);
            shape = shape.fill(area, ink.alpha(0.18)).stroke(line, 2.0, ink);
        }
        // Every value, for screen readers: "Mar: rain 70, snow 0; Apr: …".
        let read = rows
            .labels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let vals: Vec<String> = c
                    .series
                    .iter()
                    .zip(&rows.values)
                    .map(|(s, v)| format!("{s} {}", num(f64::from(v[i]))))
                    .collect();
                format!("{l}: {}", vals.join(", "))
            })
            .collect::<Vec<_>>()
            .join("; ");
        let plot = el()
            .w_full()
            .h(c.height as f32)
            .shape(shape)
            .role("img")
            .label(format!("{label}. {read}"));
        let small = |s: String| {
            text(s)
                .font(self.look.font(CAPTION))
                .color(self.look.secondary)
        };
        // A label with no spaces is cut at its end rather than pushed out of the card.
        let end = |s: String| small(s).max_lines(1).shrink().min_w(0.0);
        let mut ends = row().w_full().gap(8.0).child(end(rows.labels[0].clone()));
        ends = ends.child(el().grow(1.0));
        if n > 1 {
            ends = ends.child(end(rows.labels[n - 1].clone()));
        }
        let range = small(format!("{} to {}", num(lo), num(hi)));
        let mut out = col()
            .w_full()
            .gap(4.0)
            .child(range.a11y_hidden())
            .child(plot)
            .child(ends.a11y_hidden());
        if c.series.len() > 1 {
            let mut keys = row().gap(12.0).flex_wrap().max_w_full();
            for (i, s) in c.series.iter().enumerate() {
                keys = keys.child(self.key_row(i, s.clone()));
            }
            out = out.child(keys.a11y_hidden());
        }
        out
    }

    fn round_chart(&self, c: &Chart, rows: &ChartRows, label: String) -> El {
        let values = &rows.values[0];
        // Summed in f64, so values near f32's limit don't add up to infinity.
        let total: f64 = values.iter().map(|v| f64::from(*v)).sum();
        let top = values.iter().map(|v| f64::from(*v)).fold(0.0_f64, f64::max);
        let mut size = (c.height as f32).clamp(80.0, 240.0);
        if c.kind == ChartKind::Radial {
            // Every ring gets at least RING_MIN points, so a small radial chart grows
            // until all its rows fit instead of dropping the inner ones.
            let need = 2.0 * (4.0 + values.len() as f32 * (RING_MIN + RING_GAP));
            size = size.max(need).min(240.0);
        }
        let mid = [size / 2.0, size / 2.0];
        let k = self.kit();
        let mut shape = Shape::new().view_box(size, size);
        let share = |v: f32| {
            if total > 0.0 {
                (f64::from(v) / total) as f32
            } else {
                0.0
            }
        };
        match c.kind {
            ChartKind::Radial => {
                // Rings from the outside in, each as long as its share of the largest.
                let n = values.len() as f32;
                let gap = RING_GAP;
                let ring = ((size / 2.0 - 4.0) / n - gap).clamp(RING_MIN, 18.0);
                for (i, v) in values.iter().enumerate() {
                    let r = size / 2.0 - 2.0 - ring / 2.0 - i as f32 * (ring + gap);
                    if r <= ring / 2.0 {
                        break;
                    }
                    shape = shape.stroke(arc(mid, r, 0.0, TAU), ring, k.c.border_muted);
                    let sweep = if top > 0.0 {
                        (f64::from(*v) / top) as f32 * TAU
                    } else {
                        0.0
                    };
                    if sweep > 0.0 {
                        shape = shape.stroke(arc(mid, r, 0.0, sweep), ring, self.chart_color(i));
                    }
                }
            }
            _ => {
                let outer = size / 2.0 - 1.0;
                let inner = if c.kind == ChartKind::Donut {
                    outer * 0.6
                } else {
                    0.0
                };
                let gap = if values.iter().filter(|v| **v > 0.0).count() > 1 {
                    SLICE_GAP
                } else {
                    0.0
                };
                let mut at = 0.0_f32;
                for (i, v) in values.iter().enumerate() {
                    let sweep = share(*v) * TAU;
                    if sweep <= gap {
                        at += sweep;
                        continue;
                    }
                    let (a0, a1) = (at + gap / 2.0, at + sweep - gap / 2.0);
                    let mut pts = arc(mid, outer, a0, a1);
                    if inner > 0.0 {
                        let mut back = arc(mid, inner, a0, a1);
                        back.reverse();
                        pts.extend(back);
                    } else {
                        pts.push(mid);
                    }
                    shape = shape.fill(pts, self.chart_color(i));
                    at += sweep;
                }
            }
        }
        let pct = |v: f32| format!("{}%", num(f64::from(share(v) * 100.0)));
        let words: Vec<String> = rows
            .labels
            .iter()
            .zip(values)
            .map(|(l, v)| match c.kind {
                ChartKind::Radial => format!("{l}: {}", num(f64::from(*v))),
                _ => format!("{l}: {} ({})", num(f64::from(*v)), pct(*v)),
            })
            .collect();
        let plot = fit_square(
            el().shape(shape)
                .role("img")
                .label(format!("{label}. {}", words.join("; "))),
            size,
        );
        let mut keys = col().gap(4.0).shrink().min_w(0.0);
        for (i, w) in words.into_iter().enumerate() {
            keys = keys.child(self.key_row(i, w));
        }
        // The legend sits beside the circle while it fits, and under it in a narrow card.
        row()
            .w_full()
            .gap(16.0)
            .items_center()
            .flex_wrap()
            .child(plot)
            .child(keys.a11y_hidden())
    }

    pub(super) fn kit_gauge(&self, g: &Gauge, scope: &Scope) -> Option<El> {
        if !self.charge_many(3) {
            return Some(self.error_line(
                "This gauge isn't drawn: the card already shows as much as it can.".into(),
            ));
        }
        let label = scope
            .string(&g.label)
            .and_then(|s| plain_line(&s, MAX_LINE))?;
        let caption = text(label.clone())
            .font(self.look.font(CAPTION))
            .color(self.look.secondary)
            .wrap();
        let Some(value) = scope.number(&g.value).filter(|v| v.is_finite()) else {
            return Some(
                col()
                    .gap(4.0)
                    .child(caption)
                    .child(self.caption("This gauge has no number to show yet.".into())),
            );
        };
        let shown = g
            .value_text
            .as_ref()
            .and_then(|t| scope.string(t))
            .and_then(|s| plain_line(&s, MAX_VALUE_TEXT))
            .unwrap_or_else(|| num(value));
        let frac = ((value - g.min) / (g.max - g.min)).clamp(0.0, 1.0) as f32;
        let size = g.size as f32;
        let mid = [size / 2.0, size / 2.0];
        let thick = (size * 0.09).max(6.0);
        let r = size / 2.0 - thick / 2.0 - 1.0;
        // A three-quarter dial, open at the bottom.
        let (start, sweep) = (-0.75 * PI, 1.5 * PI);
        let k = self.kit();
        let mut shape = Shape::new().view_box(size, size).stroke(
            arc(mid, r, start, start + sweep),
            thick,
            k.c.border_muted,
        );
        if frac > 0.0 {
            shape = shape.stroke(
                arc(mid, r, start, start + sweep * frac),
                thick,
                self.chart_color(0),
            );
        }
        let dial = el()
            .shape(shape)
            .items_center()
            .justify_center()
            .role("img")
            .label(format!(
                "{label}: {shown}, on a scale from {} to {}",
                num(g.min),
                num(g.max)
            ))
            .child(
                text(shown)
                    .font(self.look.font(rune::TextStyle::new(size * 0.16, 600.0)))
                    .color(self.look.text)
                    .max_lines(1)
                    .a11y_hidden(),
            );
        let dial = fit_square(dial, size);
        let small = |s: String| {
            text(s)
                .font(self.look.font(CAPTION))
                .color(self.look.secondary)
        };
        let ends = row()
            .w(size)
            .max_w_full()
            .child(small(num(g.min)))
            .child(el().grow(1.0))
            .child(small(num(g.max)))
            .a11y_hidden();
        Some(
            col()
                .gap(4.0)
                .items_center()
                .child(caption.a11y_hidden())
                .child(dial)
                .child(ends),
        )
    }

    pub(super) fn kit_sparkline(&self, sp: &Sparkline, scope: &Scope) -> Option<El> {
        let label = scope
            .string(&sp.label)
            .and_then(|s| plain_line(&s, MAX_LINE))?;
        // Borrowed in place, as Chart does, so bound data isn't copied every frame.
        let data: Option<std::borrow::Cow<'_, Value>> = match &sp.data {
            DynValue::Path(p) => scope.get(p).map(std::borrow::Cow::Borrowed),
            other => scope.value(other).map(std::borrow::Cow::Owned),
        };
        let Some(values) = data.and_then(|d| spark_values(&d).ok()) else {
            return Some(self.caption(format!(
                "This sparkline needs {} to {} numbers.",
                SPARK_POINTS.0, SPARK_POINTS.1
            )));
        };
        if !self.charge_many(2) {
            return Some(self.error_line(
                "This sparkline isn't drawn: the card already shows as much as it can.".into(),
            ));
        }
        let n = values.len();
        let (lo, hi) = values
            .iter()
            .map(|v| f64::from(*v))
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        let (w, h) = (100.0_f32, 100.0_f32);
        let ink = self.chart_color(0);
        let mut shape = Shape::new().view_box(w, h);
        match sp.kind {
            SparkKind::Line => {
                let span = if hi > lo { hi - lo } else { 1.0 };
                let pts: Vec<[f32; 2]> = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let f = ((f64::from(*v) - lo) / span) as f32;
                        [w * i as f32 / (n - 1) as f32, h - 6.0 - f * (h - 12.0)]
                    })
                    .collect();
                shape = shape.stroke(pts, 1.5, ink);
            }
            SparkKind::Bar => {
                let floor = lo.min(0.0);
                let span = if hi > floor { hi - floor } else { 1.0 };
                let slot = w / n as f32;
                let at = |v: f64| h - ((v - floor) / span) as f32 * h;
                for (i, v) in values.iter().enumerate() {
                    let top = at(f64::from(*v));
                    let base = at(0.0_f64.max(floor));
                    let (y0, y1) = if top < base { (top, base) } else { (base, top) };
                    let x0 = i as f32 * slot + slot * 0.15;
                    shape = shape.rect([x0, y0, slot * 0.7, (y1 - y0).max(1.0)], ink);
                }
            }
        }
        let first = values[0];
        let last = values[n - 1];
        Some(
            el().w_full()
                .h(sp.height as f32)
                .shape(shape)
                .role("img")
                .label(format!(
                    "{label}: {n} values, from {} to {}, lowest {}, highest {}",
                    num(f64::from(first)),
                    num(f64::from(last)),
                    num(lo),
                    num(hi)
                )),
        )
    }
}

/// The smallest ring a radial chart draws, and the space between rings, in points.
const RING_MIN: f32 = 4.0;
const RING_GAP: f32 = 3.0;

/// A square `size` points wide that shrinks to the card's width when the card is narrower,
/// so a circle is never cut off at the card's edge.
fn fit_square(plot: El, size: f32) -> El {
    col()
        .w(size)
        .max_w_full()
        .shrink()
        .min_w(0.0)
        .items_center()
        .child(plot.aspect_fit(1.0).max_w(size).max_h(size))
}
