//! Drawing the kit's layout and surface components.
//!
//! What the user opens, closes, picks or drags here (an accordion section, a tab, a split's
//! handle) is the view only: it lives in [`UiState`]'s `open` and `picks`, never in the data
//! model, and goes when the surface does.

use crate::render::components::shared::ThenWith;
use rune::{El, ScrollSpec, TextStyle, col, el, icon, row, text};
use rune_kit::{Button as KitButton, ButtonVariant as KitVariant, SplitAxis, SplitPane};

use std::rc::Rc;

use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::{InstanceKey, UiState};
use super::super::shared::plain_line;
use super::super::{Ctx, MAX_LINE};
use super::{CHEVRON_DOWN, CHEVRON_UP};
use crate::eval::Scope;
use crate::kit::{
    Accordion, AppBar, AspectRatio, BoxEl, BoxFill, Collapsible, Container, Empty, Grid, Resizable,
    ScrollArea, SplitDirection, Tabs,
};

impl<'a, S: 'static> Ctx<'a, S> {
    fn pick(&self, key: &InstanceKey) -> Option<f64> {
        self.ui.picks.get(key).copied()
    }

    /// A section header the user presses to open or close it: the title on the left, a
    /// chevron on the right.
    fn disclosure(
        &self,
        title: String,
        open: bool,
        key: String,
        on_press: impl Fn(&mut S) + 'static,
    ) -> El {
        let chevron =
            icon(if open { &CHEVRON_UP } else { &CHEVRON_DOWN }, 14.0).color(self.look.secondary);
        let (title, _) = Self::button_words(&title);
        let words = title.clone();
        let ink = self.look.text;
        let font = self.look.font(TextStyle::new(15.0, 500.0).lh(22.0));
        KitButton::new(title)
            .variant(KitVariant::Ghost)
            .expanded(open)
            .label_with(move |_, _| {
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .min_w(0.0)
                    .child(
                        text(words)
                            .font(font)
                            .color(ink)
                            .wrap_anywhere()
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(el().grow(1.0))
                    .child(chevron)
            })
            .on_press(on_press)
            .build(self.kit())
            // As tall as its wrapped title, so a long one doesn't spill over what's below.
            .then_with(|e| self.fit_button(e))
            .w_full()
            .key(key)
    }

    pub(super) fn kit_accordion(
        &self,
        a: &Accordion,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let lens = self.lens;
        let n = a.items.len();
        let keys: Vec<InstanceKey> = (0..n).map(|i| self.ikey(&format!("{inst}#{i}"))).collect();
        let is_open = |i: usize| match self.pick(&keys[i]) {
            Some(v) => v > 0.5,
            None => a.open.contains(&i),
        };
        let now: Vec<bool> = (0..n).map(is_open).collect();
        // Built once and shared by every header's press.
        let keys: Rc<[InstanceKey]> = keys.into();
        let now: Rc<[bool]> = now.into();
        let mut c = col().w_full().gap(0.0);
        for (i, item) in a.items.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(title) = scope.string(&item.title) else {
                continue;
            };
            let open = now[i];
            let keys2 = Rc::clone(&keys);
            let now2 = Rc::clone(&now);
            let multiple = a.multiple;
            let header = self.disclosure(
                title,
                open,
                self.el_key(&format!("{inst}#{i}")),
                move |s: &mut S| {
                    let ui = lens(s);
                    for (j, k) in keys2.iter().enumerate() {
                        let v = if j == i {
                            !now2[i]
                        } else if multiple {
                            now2[j]
                        } else {
                            false
                        };
                        ui.picks.insert(k.clone(), if v { 1.0 } else { 0.0 });
                    }
                },
            );
            let mut section = col()
                .w_full()
                .gap(4.0)
                .py(2.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], self.kit().c.border_muted)
                .child(header);
            if open && let Some(body) = self.node(&item.child, scope, suffix, depth + 1) {
                section = section.child(col().w_full().px(12.0).pb(10.0).child(body));
            }
            c = c.child(section);
        }
        Some(c)
    }

    pub(super) fn kit_collapsible(
        &self,
        c: &Collapsible,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let title = scope.string(&c.title)?;
        let key = self.ikey(inst);
        let open = self.pick(&key).map_or(c.open, |v| v > 0.5);
        let lens = self.lens;
        let header = self.disclosure(
            title,
            open,
            self.el_key(&format!("{inst}#toggle")),
            move |s: &mut S| {
                lens(s)
                    .picks
                    .insert(key.clone(), if open { 0.0 } else { 1.0 });
            },
        );
        let mut out = col().w_full().gap(4.0).child(header);
        if open && let Some(body) = self.node(&c.child, scope, suffix, depth + 1) {
            out = out.child(col().w_full().px(12.0).child(body));
        }
        Some(out)
    }

    pub(super) fn kit_tabs(
        &self,
        t: &Tabs,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let key = self.ikey(inst);
        let n = t.tabs.len();
        let selected = self
            .pick(&key)
            .map(|v| v as usize)
            .unwrap_or(t.selected)
            .min(n.saturating_sub(1));
        let lens = self.lens;
        let mut bar = row()
            .w_full()
            .gap(2.0)
            .role("tablist")
            .flex_wrap()
            .border_sides([0.0, 0.0, 1.0, 0.0], self.kit().c.border_muted);
        for (i, tab) in t.tabs.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(title) = scope.string(&tab.title) else {
                continue;
            };
            let on = i == selected;
            let k = key.clone();
            let (w, _) = Self::button_words(&title);
            let b = Self::text_button(w)
                .variant(KitVariant::Ghost)
                .pressed(on)
                .on_press(move |s: &mut S| {
                    lens(s).picks.insert(k.clone(), i as f64);
                })
                .build(self.kit())
                .then_with(|e| self.fit_button(e))
                .role("tab")
                .key(self.el_key(&format!("{inst}#{i}")));
            let underline = if on {
                self.kit().c.bg_accent
            } else {
                rune::Color::TRANSPARENT
            };
            bar = bar.child(
                col()
                    .shrink()
                    .min_w(0.0)
                    .max_w_full()
                    .border_sides([0.0, 0.0, 2.0, 0.0], underline)
                    .pb(2.0)
                    .child(b),
            );
        }
        let mut out = col().w_full().gap(10.0).child(bar);
        if let Some(tab) = t.tabs.get(selected)
            && let Some(body) = self.node(&tab.child, scope, suffix, depth + 1)
        {
            out = out.child(col().w_full().role("tabpanel").child(body));
        }
        Some(out)
    }

    pub(super) fn kit_grid(
        &self,
        g: &Grid,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let cells = self.children(&g.children, scope, suffix, depth);
        let cols = g.columns.max(1) as usize;
        let gap = g.gap as f32;
        let mut out = col().w_full().gap(gap).role("grid");
        let mut cells = cells.into_iter().peekable();
        while cells.peek().is_some() {
            let mut r = row().w_full().gap(gap);
            for _ in 0..cols {
                r = match cells.next() {
                    Some(c) => r.child(col().grow(1.0).flex_basis(0.0).min_w(0.0).child(c)),
                    // Empty cells keep the last row's columns as wide as the others.
                    None => r.child(el().grow(1.0).flex_basis(0.0)),
                };
            }
            out = out.child(r);
        }
        Some(out)
    }

    pub(super) fn kit_box(
        &self,
        b: &BoxEl,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let inner = self.node(&b.child, scope, suffix, depth + 1)?;
        let mut c = col()
            .w_full()
            .padding(b.padding as f32)
            .radius(b.radius as f32)
            .child(inner);
        c = match b.fill {
            BoxFill::None => c,
            BoxFill::Subtle => c.fill(self.kit().c.layer_01),
            BoxFill::Raised => c.fill(self.kit().c.surface_raised),
        };
        if b.border {
            c = c.border(1.0, self.kit().c.border_muted);
        }
        Some(c)
    }

    pub(super) fn kit_container(
        &self,
        c: &Container,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let inner = self.node(&c.child, scope, suffix, depth + 1)?;
        let body = col().w_full().max_w(c.max_width.points()).child(inner);
        let mut r = row().w_full();
        if c.center {
            r = r.justify_center();
        }
        Some(r.child(body))
    }

    pub(super) fn kit_aspect_ratio(
        &self,
        a: &AspectRatio,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let inner = self.node(&a.child, scope, suffix, depth + 1)?;
        Some(
            col()
                .w_full()
                .max_h(900.0)
                .aspect_fit(a.ratio as f32)
                // Content taller than the box is cut off at its edge, never drawn past it.
                .clip_rounded(8.0)
                .child(inner.w_full().h_full()),
        )
    }

    pub(super) fn kit_scroll_area(
        &self,
        sa: &ScrollArea,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let inner = self.node(&sa.child, scope, suffix, depth + 1)?;
        Some(
            col()
                .w_full()
                .h(sa.height as f32)
                .radius(8.0)
                .border(1.0, self.kit().c.border_muted)
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .padding(8.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(inner),
                ),
        )
    }

    pub(super) fn kit_resizable(
        &self,
        r: &Resizable,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let first = self.node(&r.start, scope, suffix, depth + 1)?;
        let second = self.node(&r.end, scope, suffix, depth + 1)?;
        let key = self.ikey(inst);
        let ratio = self.pick(&key).unwrap_or(r.split).clamp(0.1, 0.9) as f32;
        let axis = match r.direction {
            SplitDirection::Horizontal => SplitAxis::Horizontal,
            SplitDirection::Vertical => SplitAxis::Vertical,
        };
        let lens = self.lens;
        // Each pane cuts off what doesn't fit, so nothing spills over the other pane or out of
        // the box.
        let pane = |e: El| {
            col()
                .w_full()
                .h_full()
                .padding(8.0)
                .clip_rounded(0.0)
                .child(e)
        };
        let split = SplitPane::new(axis, ratio, pane(first), pane(second))
            .key(self.el_key(&format!("{inst}#split")))
            .handle_key(self.el_key(&format!("{inst}#handle")))
            .min_sizes(40.0, 40.0)
            .label("Resize panes")
            .on_change(move |s: &mut S, v: f32| {
                if v.is_finite() {
                    set_pick(lens(s), &key, f64::from(v).clamp(0.1, 0.9));
                }
            })
            .build(self.kit());
        Some(
            col()
                .w_full()
                .h(r.height as f32)
                .radius(8.0)
                .border(1.0, self.kit().c.border_muted)
                .clip_rounded(8.0)
                .child(split),
        )
    }

    pub(super) fn kit_app_bar(
        &self,
        a: &AppBar,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let title = plain_line(&scope.string(&a.title)?, MAX_LINE)?;
        let mut words = col().gap(0.0).grow(1.0).min_w(0.0).child(
            text(title)
                .font(self.look.font(TextStyle::new(17.0, 600.0).lh(24.0)))
                .color(self.look.text)
                .role("heading")
                .wrap_anywhere(),
        );
        if let Some(sub) = a
            .subtitle
            .as_ref()
            .and_then(|s| scope.string(s))
            .and_then(|s| plain_line(&s, MAX_LINE))
        {
            words = words.child(
                text(sub)
                    .font(self.look.font(CAPTION))
                    .color(self.look.secondary)
                    .wrap_anywhere(),
            );
        }
        let mut bar = row()
            .w_full()
            .gap(8.0)
            .items_center()
            .py(8.0)
            .role("group")
            .border_sides([0.0, 0.0, 1.0, 0.0], self.kit().c.border_muted)
            .flex_wrap()
            .child(words);
        // The actions wrap among themselves and give way, so none is pushed past the card
        // however long the title or an action's label is, at any zoom.
        let mut actions = row()
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .shrink()
            .min_w(0.0)
            .max_w_full();
        let mut any = false;
        for id in &a.actions {
            if let Some(e) = self.node(id, scope, suffix, depth + 1) {
                actions = actions.child(e);
                any = true;
            }
        }
        if any {
            bar = bar.child(actions);
        }
        Some(bar)
    }

    pub(super) fn kit_empty(
        &self,
        e: &Empty,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let title = scope.string(&e.title)?;
        let mut c = col().w_full().items_center().gap(6.0).py(24.0).px(16.0);
        if let Some(name) = &e.icon
            && let Some(glyph) = self.icon(name, scope, 32.0)
        {
            c = c.child(glyph.color(self.look.secondary).a11y_hidden());
        }
        c = c.child(
            text(title)
                .font(self.look.font(TextStyle::new(17.0, 600.0).lh(24.0)))
                .color(self.look.text)
                .wrap(),
        );
        if let Some(t) = e.text.as_ref().and_then(|t| scope.string(t)) {
            c = c.child(
                text(t)
                    .font(self.look.font(BODY))
                    .color(self.look.secondary)
                    .wrap(),
            );
        }
        if let Some(id) = &e.action
            && let Some(a) = self.node(id, scope, suffix, depth + 1)
        {
            c = c.child(row().pt(6.0).child(a));
        }
        Some(c)
    }
}

fn set_pick(ui: &mut UiState, key: &InstanceKey, v: f64) {
    ui.picks.insert(key.clone(), v);
}
