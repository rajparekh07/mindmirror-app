//! Drawing the kit's data components: Chart, DescriptionList, Timeline, Carousel and TreeView.
//!
//! Each draws in the page's flow inside the agent's surface. Charts are rune-kit's native bar
//! and line charts. A Carousel draws only its current slide, and a TreeView only the items of
//! open branches, each counted toward the surface's drawing limit.

use rune::{El, TextStyle, col, el, row, text};
use rune_kit::{
    BarChart, DescriptionList as KitList, DescriptionListLayout, IconButton, IconButtonVariant,
    LineChart,
};
use serde_json::Value;

use super::super::super::key_safe;
use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::InstanceKey;
use super::super::MAX_LINE;
use super::super::shared::plain_line;
use super::super::{Ctx, Place};
use super::nav::{CHEVRON_LEFT, CHEVRON_RIGHT, pick};
use super::{CHEVRON_DOWN, toggle_open};
use crate::eval::Scope;
use crate::kit::{
    Carousel, Chart, ChartKind, DescriptionList, Timeline, Tone, TreeItem, TreeView, chart_rows,
    round_rows,
};
use crate::{Action, Component, DynValue};

impl<'a, S: 'static> Ctx<'a, S> {
    pub(super) fn kit_chart(&self, c: &Chart, scope: &Scope, inst: &str) -> Option<El> {
        let label = scope
            .string(&c.label)
            .and_then(|s| plain_line(&s, MAX_LINE))?;
        let caption = text(label.clone())
            .font(self.look.font(CAPTION))
            .color(self.look.secondary)
            .wrap();
        // Bound data is checked as a literal is; data that doesn't fit isn't drawn. A binding
        // is read in place rather than copied each frame.
        let data: Option<std::borrow::Cow<'_, Value>> = match &c.data {
            DynValue::Path(p) => scope.get(p).map(std::borrow::Cow::Borrowed),
            other => scope.value(other).map(std::borrow::Cow::Owned),
        };
        let rows = data
            .ok_or_else(|| "has no data yet".to_owned())
            .and_then(|d| chart_rows(&d, &c.x, &c.series))
            .and_then(|r| {
                if c.kind.round() {
                    round_rows(&r).map(|()| r)
                } else {
                    Ok(r)
                }
            });
        let rows =
            match rows {
                Ok(r) => r,
                Err(_) => {
                    return Some(col().w_full().gap(4.0).child(caption).child(
                        self.caption("This chart's data isn't in the shape it needs.".into()),
                    ));
                }
            };
        // Each row draws a mark per series and a label, and all of them count toward the
        // surface's drawing limit. A chart the budget can't cover shows only its caption.
        let marks = rows.labels.len() * (c.series.len() + 1);
        if !self.charge_many(marks) {
            return Some(col().w_full().gap(4.0).child(caption).child(self.caption(
                "This chart isn't drawn: the card already shows as much as it can.".into(),
            )));
        }
        if !matches!(c.kind, ChartKind::Bar | ChartKind::Line) {
            let chart = self
                .kit_more_chart(c, &rows, label)
                .key(self.el_key(&format!("{inst}#chart")));
            return Some(col().w_full().gap(6.0).child(caption).child(chart));
        }
        let key = self.el_key(&format!("{inst}#chart"));
        let hover_key = self.ikey(&format!("{inst}#hover"));
        let hovered = self
            .ui
            .picks
            .get(&hover_key)
            .and_then(|v| (*v >= 0.0).then_some(*v as usize));
        let lens = self.lens;
        let hk = hover_key.clone();
        let set_hover = move |s: &mut S, i: Option<usize>| {
            lens(s)
                .picks
                .insert(hk.clone(), i.map_or(-1.0, |i| i as f64));
        };
        let chart = match c.kind {
            ChartKind::Bar => {
                let mut b = BarChart::new(key)
                    .label(label)
                    .height(c.height as f32)
                    .hovered(hovered)
                    .on_hover(set_hover)
                    .bars(
                        rows.labels
                            .iter()
                            .cloned()
                            .zip(rows.values[0].iter().copied()),
                    );
                if c.horizontal {
                    b = b.horizontal();
                }
                b.build(self.kit())
            }
            ChartKind::Line
            | ChartKind::Area
            | ChartKind::Pie
            | ChartKind::Donut
            | ChartKind::Radial => {
                let mut l = LineChart::new(key)
                    .label(label)
                    .height(c.height as f32)
                    .hovered(hovered)
                    .on_hover(set_hover)
                    .labels(rows.labels.iter().cloned());
                for (name, values) in c.series.iter().zip(rows.values) {
                    l = l.series(name.clone(), values);
                }
                l.build(self.kit())
            }
        };
        Some(col().w_full().gap(6.0).child(caption).child(chart))
    }

    pub(super) fn kit_description_list(&self, d: &DescriptionList, scope: &Scope) -> Option<El> {
        // Each item counts toward the drawing limit; the list stops where the budget does.
        let mut items: Vec<(String, String)> = Vec::new();
        for it in &d.items {
            if !self.charge() {
                break;
            }
            if let (Some(t), Some(v)) = (scope.string(&it.term), scope.string(&it.detail)) {
                items.push((t, v));
            }
        }
        let layout = if d.inline {
            DescriptionListLayout::Horizontal
        } else {
            DescriptionListLayout::Stacked
        };
        Some(
            KitList::new()
                .layout(layout)
                .items(items)
                .build(self.kit())
                .w_full(),
        )
    }

    pub(super) fn kit_timeline(&self, t: &Timeline, scope: &Scope) -> Option<El> {
        let n = t.items.len();
        let mut out = col().w_full().gap(0.0).role("list");
        for (i, it) in t.items.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(title) = scope.string(&it.title) else {
                continue;
            };
            let dot = match it.tone {
                Tone::Success => self.kit().c.success.fg,
                Tone::Warning => self.kit().c.warning.fg,
                Tone::Danger => self.kit().c.danger.fg,
                Tone::Info | Tone::Accent => self.kit().c.bg_accent,
                _ => self.kit().c.border_strong,
            };
            let mut rail = col()
                .w(12.0)
                .items_center()
                .gap(0.0)
                .child(el().size(10.0, 10.0).radius(5.0).fill(dot).mt(5.0));
            if i + 1 < n {
                rail = rail.child(
                    el().w(2.0)
                        .grow(1.0)
                        .min_h(12.0)
                        .fill(self.kit().c.border_muted),
                );
            }
            let mut words = col().grow(1.0).min_w(0.0).gap(2.0).pb(12.0).child(
                text(title)
                    .font(self.look.font(TextStyle::new(14.0, 600.0).lh(20.0)))
                    .color(self.look.text)
                    .wrap(),
            );
            if let Some(time) = it.time.as_ref().and_then(|x| scope.string(x)) {
                words = words.child(self.caption(time));
            }
            if let Some(d) = it.description.as_ref().and_then(|x| scope.string(x)) {
                words = words.child(
                    text(d)
                        .font(self.look.font(BODY))
                        .color(self.look.text)
                        .wrap(),
                );
            }
            out = out.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .items_stretch()
                    .role("listitem")
                    .child(rail)
                    .child(words),
            );
        }
        Some(out)
    }

    pub(super) fn kit_carousel(
        &self,
        c: &Carousel,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let n = c.children.len();
        let key = self.ikey(&format!("{inst}#slide"));
        let at = self
            .ui
            .picks
            .get(&key)
            .map_or(0, |v| (*v).max(0.0) as usize)
            .min(n.saturating_sub(1));
        let lens = self.lens;
        let go = |to: usize| {
            let k = key.clone();
            move |s: &mut S| {
                lens(s).picks.insert(k.clone(), to as f64);
            }
        };
        let slide = self.node(&c.children[at], scope, suffix, depth + 1)?;
        let label = c.label.as_ref().and_then(|l| scope.string(l));
        let arrow = |glyph: &'static rune::Icon, name: &str, to: usize, enabled: bool, k: &str| {
            IconButton::new(glyph)
                .variant(IconButtonVariant::Ghost)
                .label(name)
                .disabled(!enabled)
                .on_press(go(to))
                .build(self.kit())
                .key(self.el_key(&format!("{inst}#{k}")))
        };
        let mut dots = row().gap(6.0).items_center();
        for i in 0..n {
            if !self.charge() {
                break;
            }
            let on = i == at;
            dots = dots.child(
                el().size(8.0, 8.0)
                    .radius(4.0)
                    .fill(if on {
                        self.kit().c.bg_accent
                    } else {
                        self.kit().c.border_strong
                    })
                    .role("button")
                    .label(format!("Slide {}", i + 1))
                    .focusable(true)
                    .on_press(go(i))
                    .key(self.el_key(&format!("{inst}#dot{i}"))),
            );
        }
        let mut out = col()
            .w_full()
            .gap(8.0)
            .role("group")
            .child(col().w_full().min_w(0.0).child(slide))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(arrow(
                        &CHEVRON_LEFT,
                        "Previous slide",
                        at.saturating_sub(1),
                        at > 0,
                        "prev",
                    ))
                    .child(el().grow(1.0))
                    .child(dots)
                    .child(el().grow(1.0))
                    .child(arrow(
                        &CHEVRON_RIGHT,
                        "Next slide",
                        (at + 1).min(n - 1),
                        at + 1 < n,
                        "next",
                    )),
            );
        out = out.label(match label {
            Some(l) => format!("{l}, slide {} of {n}", at + 1),
            None => format!("Slide {} of {n}", at + 1),
        });
        Some(out)
    }

    pub(super) fn kit_tree_view(
        &self,
        comp: &Component,
        t: &TreeView,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let place = self.place(comp, scope, inst);
        let selected_key = self.ikey(&format!("{inst}#selected"));
        let mut out = col().w_full().gap(1.0).role("tree");
        let open_at_first: std::collections::HashSet<&str> =
            t.open.iter().map(String::as_str).collect();
        out = self.tree_rows(
            out,
            &t.items,
            TreeCtx {
                scope,
                inst,
                place: &place,
                action: t.action.as_ref(),
                open_at_first: &open_at_first,
                selected_key: &selected_key,
            },
            0,
        );
        Some(out)
    }

    fn tree_rows(&self, mut out: El, items: &[TreeItem], cx: TreeCtx<'_>, level: usize) -> El {
        let lens = self.lens;
        let selected = self.ui.picks.get(cx.selected_key).map(|v| *v as usize);
        for it in items {
            if !self.charge() {
                break;
            }
            let Some(label) = cx.scope.string(&it.label) else {
                continue;
            };
            let id = tree_id(&it.value);
            let open_key = self.ikey(&format!("{}#{id}#open", cx.inst));
            let closed_key = self.ikey(&format!("{}#{id}#closed", cx.inst));
            // Open at first unless the user closed it; opened by the user otherwise.
            let open = !it.children.is_empty()
                && if cx.open_at_first.contains(it.value.as_str()) {
                    !self.ui.open.contains(&closed_key)
                } else {
                    self.ui.open.contains(&open_key)
                };
            let toggle_key = if cx.open_at_first.contains(it.value.as_str()) {
                closed_key
            } else {
                open_key
            };
            let hash = tree_hash(&it.value);
            let is_selected = selected == Some(hash);
            let mut r = row()
                .w_full()
                .gap(4.0)
                .items_center()
                .pl(level as f32 * 16.0);
            if it.children.is_empty() {
                r = r.child(el().size(24.0, 24.0));
            } else {
                let tk = toggle_key.clone();
                r = r.child(
                    IconButton::new(if open { &CHEVRON_DOWN } else { &CHEVRON_RIGHT })
                        .variant(IconButtonVariant::Ghost)
                        .label(if open { "Close" } else { "Open" })
                        .on_press(move |s: &mut S| toggle_open(lens(s), &tk))
                        .build(self.kit())
                        .key(self.el_key(&format!("{}#{id}#toggle", cx.inst))),
                );
            }
            let place = cx.place.clone();
            let action = cx.action.cloned();
            let value = it.value.clone();
            let sk = cx.selected_key.clone();
            r = r.child(
                self.row_button(label, None, None, false, is_selected)
                    .on_press(move |s: &mut S| {
                        let ui = lens(s);
                        ui.picks.insert(sk.clone(), hash as f64);
                        if let Some(a) = &action {
                            pick(ui, &place, a, Value::String(value.clone()));
                        }
                    })
                    .build(self.kit())
                    .role("treeitem")
                    .expanded(open)
                    .grow(1.0)
                    .min_w(0.0)
                    .key(self.el_key(&format!("{}#{id}", cx.inst))),
            );
            out = out.child(r);
            if open {
                out = self.tree_rows(out, &it.children, cx, level + 1);
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct TreeCtx<'c> {
    scope: &'c Scope<'c>,
    inst: &'c str,
    place: &'c Place,
    action: Option<&'c Action>,
    open_at_first: &'c std::collections::HashSet<&'c str>,
    selected_key: &'c InstanceKey,
}

/// A tree item's part of its element keys: the value itself when that's a plain key, and
/// otherwise its hash, so values like "a/b" and "a_b", or "c#toggle" and "c"'s toggle, never
/// share a key.
fn tree_id(value: &str) -> String {
    if !value.is_empty() && key_safe(value) == value && !value.contains('#') {
        value.to_owned()
    } else {
        format!("h{:x}", tree_hash(value))
    }
}

/// A small stable number for a tree value, so the selection fits the view's number map.
fn tree_hash(value: &str) -> usize {
    // FNV-1a over the value, cut to 2^52 so it's exact as an f64.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in value.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h & ((1 << 52) - 1)) as usize
}
