//! Drawing the kit's form parts: Item, Field and InputGroup.

use rune::{El, TextStyle, col, row, text};
use serde_json::Value;

use super::super::super::look::CAPTION;
use super::super::Ctx;
use super::super::MAX_LINE;
use super::super::shared::plain_line;
use super::agent::MAX_NAME;
use super::nav::pick;
use crate::Component;
use crate::eval::Scope;
use crate::kit::{Field, InputGroup, Item};

impl<'a, S: 'static> Ctx<'a, S> {
    pub(super) fn kit_item(
        &self,
        comp: &Component,
        it: &Item,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        // Bound words are cleaned as literal ones are checked: one line, nothing hidden.
        let title = scope
            .string(&it.title)
            .and_then(|t| plain_line(&t, MAX_NAME))?;
        let description = self
            .opt_text(&it.description, scope)
            .and_then(|d| plain_line(&d, MAX_LINE));
        let k = self.kit();
        let mut words = col().gap(1.0).grow(1.0).min_w(0.0).child(
            text(title.clone())
                .font(self.look.font(TextStyle::new(14.0, 500.0).lh(20.0)))
                .color(self.look.text)
                .wrap(),
        );
        if let Some(d) = &description {
            words = words.child(
                text(d.clone())
                    .font(self.look.font(CAPTION))
                    .color(self.look.secondary)
                    .wrap(),
            );
        }
        let mut head = row().w_full().gap(12.0).items_center();
        if let Some(g) = it.icon.as_ref().and_then(|n| self.icon(n, scope, 18.0)) {
            head = head.child(g.a11y_hidden());
        }
        head = head.child(words);
        // The words and the buttons wrap as a pair: buttons sit beside the words while they
        // fit and drop under them in a narrow card, each no wider than the row, so every
        // button stays in reach.
        let mut r = row()
            .w_full()
            .gap(12.0)
            .items_center()
            .flex_wrap()
            .px(10.0)
            .py(8.0)
            .radius(10.0)
            .child(head.grow(1.0).flex_basis(0.0).min_w(160.0).max_w_full());
        if !it.actions.is_empty() {
            let mut end = row()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .max_w_full()
                .min_w(0.0);
            for id in &it.actions {
                if let Some(a) = self.node(id, scope, suffix, depth + 1) {
                    end = end.child(a.max_w_full().min_w(0.0));
                }
            }
            r = r.child(end);
        }
        if it.outline {
            r = r.border(1.0, k.c.border_base);
        }
        let label = match &description {
            Some(d) => format!("{title}, {d}"),
            None => title,
        };
        Some(match &it.action {
            Some(action) => {
                let place = self.place(comp, scope, inst);
                let action = action.clone();
                let lens = self.lens;
                let row_el = k
                    .focus_ring(
                        r.role("button")
                            .label(label)
                            .focusable(true)
                            .hover_fill(k.c.hover)
                            .on_press(move |s: &mut S| pick(lens(s), &place, &action, Value::Null)),
                        2.0,
                        1.0,
                    )
                    .key(self.el_key(&format!("{inst}#press")));
                col().w_full().child(row_el)
            }
            None => r.role("group").label(label),
        })
    }

    pub(super) fn kit_field(
        &self,
        f: &Field,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let label = scope
            .string(&f.label)
            .and_then(|l| plain_line(&l, MAX_NAME))?;
        let control = self.node(&f.child, scope, suffix, depth + 1)?;
        let mut head = row()
            .gap(4.0)
            .items_center()
            .flex_wrap()
            .max_w_full()
            .min_w(0.0)
            .child(
                text(label.clone())
                    .font(self.look.font(TextStyle::new(14.0, 500.0).lh(20.0)))
                    .color(self.look.text)
                    .wrap_anywhere()
                    .shrink()
                    .min_w(0.0),
            );
        if f.required {
            head = head.child(
                text("Required")
                    .font(self.look.font(CAPTION))
                    .color(self.look.secondary),
            );
        }
        let mut c = col()
            .w_full()
            .gap(4.0)
            .role("group")
            .label(if f.required {
                format!("{label}, required")
            } else {
                label
            })
            .child(head.a11y_hidden());
        if let Some(d) = self
            .opt_text(&f.description, scope)
            .and_then(|d| plain_line(&d, MAX_LINE))
        {
            c = c.child(self.caption(d));
        }
        Some(c.child(control))
    }

    pub(super) fn kit_input_group(
        &self,
        g: &InputGroup,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let control = self.node(&g.child, scope, suffix, depth + 1)?;
        let addon = |words: Option<String>, glyph: Option<El>| -> Option<El> {
            if words.is_none() && glyph.is_none() {
                return None;
            }
            let mut r = row().gap(4.0).items_center().max_w(120.0).min_w(0.0);
            if let Some(gl) = glyph {
                r = r.child(gl.a11y_hidden());
            }
            if let Some(w) = words {
                r = r.child(
                    text(w)
                        .font(self.look.font(TextStyle::new(14.0, 400.0).lh(20.0)))
                        .color(self.look.secondary)
                        .wrap_anywhere()
                        .shrink(),
                );
            }
            Some(r)
        };
        let start = addon(
            self.opt_text(&g.start, scope)
                .and_then(|t| plain_line(&t, MAX_NAME)),
            g.start_icon
                .as_ref()
                .and_then(|n| self.icon(n, scope, 16.0)),
        );
        let end = addon(
            self.opt_text(&g.end, scope)
                .and_then(|t| plain_line(&t, MAX_NAME)),
            g.end_icon.as_ref().and_then(|n| self.icon(n, scope, 16.0)),
        );
        let mut r = row().w_full().gap(8.0).items_center().flex_wrap();
        if let Some(s) = start {
            r = r.child(s);
        }
        r = r.child(col().grow(1.0).min_w(120.0).max_w_full().child(control));
        if let Some(e) = end {
            r = r.child(e);
        }
        Some(r)
    }
}
