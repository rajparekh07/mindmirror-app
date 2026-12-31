//! Drawing the kit's overlay components.
//!
//! Every panel here opens in the page's flow, inside the agent's surface: under its trigger,
//! pushing what follows down. None is modal, mounted at the window root or positioned out of
//! flow (a modal is lifted out of flow, so none is used), so none can cover mindmirror's chrome,
//! a permission card or another surface, or block the rest of the window. Escape closes one
//! while focus is in it; its close or cancel button and its trigger close it too. Dialog-like
//! panels carry a "From <agent>" line so they can't be taken for mindmirror's own prompts.

use super::super::MAX_LINE;
use super::super::shared::plain_line;
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::{ButtonVariant as KitVariant, IconButton, IconButtonVariant, Spinner as KitSpinner};
use serde_json::Value;

use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::{InstanceKey, UiState};
use super::super::{Ctx, press};
use super::nav::pick_event;
use crate::eval::Scope;
use crate::kit::{
    AlertDialog, Backdrop, Dialog, HoverCard, Popover, Sheet, SheetSide, Toast, Tone,
};
use crate::{Component, DynBool};

/// Whether an overlay is open, and where opening or closing it writes.
struct OpenState {
    open: bool,
    /// The data model value it's bound to, when bound.
    target: Option<Vec<String>>,
    key: InstanceKey,
}

/// Opens or closes an overlay: in the data model when bound, else in the view's own state.
fn set_open(ui: &mut UiState, st_key: &InstanceKey, target: Option<&[String]>, open: bool) {
    match target {
        Some(t) => ui.write(st_key, Some(t), Value::Bool(open)),
        None => {
            ui.picks
                .insert(st_key.clone(), if open { 1.0 } else { 0.0 });
        }
    }
}

impl<'a, S: 'static> Ctx<'a, S> {
    fn open_state(
        &self,
        open: &Option<DynBool>,
        scope: &Scope,
        inst: &str,
        default: bool,
    ) -> OpenState {
        let key = self.ikey(&format!("{inst}#open"));
        match open {
            Some(DynBool::Path(p)) => OpenState {
                open: scope.boolean(&DynBool::Path(p.clone())).unwrap_or(false),
                target: scope.tokens(p),
                key,
            },
            other => {
                let start = other
                    .as_ref()
                    .and_then(|b| scope.boolean(b))
                    .unwrap_or(default);
                OpenState {
                    open: self.ui.picks.get(&key).map_or(start, |v| *v > 0.5),
                    target: None,
                    key,
                }
            }
        }
    }

    /// The agent's name as the user set it in Settings, or "the agent".
    pub(super) fn agent_label(&self) -> String {
        self.ui
            .agent_name(&self.surface.owner)
            .map_or_else(|| "the agent".to_owned(), str::to_owned)
    }

    /// The line that says which agent a panel comes from.
    pub(super) fn agent_line(&self) -> El {
        text(match self.ui.agent_name(&self.surface.owner) {
            Some(name) => format!("From {name}"),
            None => "From the agent".to_owned(),
        })
        .font(self.look.font(TextStyle::new(11.0, 500.0).lh(14.0)))
        .color(self.look.secondary)
    }

    /// A trigger button that opens an overlay.
    fn opener(&self, label: String, st: &OpenState, inst: &str) -> El {
        let lens = self.lens;
        let key = st.key.clone();
        let target = st.target.clone();
        let open = st.open;
        let words = clean(&label, "Open");
        let built = Self::text_button(words)
            .variant(KitVariant::Outline)
            .pressed(open)
            .expanded(open)
            .on_press(move |s: &mut S| set_open(lens(s), &key, target.as_deref(), !open))
            .build(self.kit());
        self.fit_button(built)
            .key(self.el_key(&format!("{inst}#trigger")))
    }

    /// A raised panel in the page's flow.
    fn panel(&self, _st: &OpenState, inst: &str, role: &'static str, label: String) -> El {
        col()
            .key(self.el_key(&format!("{inst}#panel")))
            .role(role)
            .label(label)
            .w_full()
            .gap(10.0)
            .padding(16.0)
            .radius(12.0)
            .fill(self.kit().c.surface_raised)
            .border(1.0, self.kit().c.border_base)
    }

    /// The overlay's whole: Escape closes it while focus is anywhere in it.
    fn closes_on_escape(&self, el: El, st: &OpenState) -> El {
        if !st.open {
            return el;
        }
        let lens = self.lens;
        let key = st.key.clone();
        let target = st.target.clone();
        el.on_key(move |s: &mut S, ev: &rune::KeyEvent, _| {
            if ev.key == rune::Key::Escape {
                set_open(lens(s), &key, target.as_deref(), false);
                true
            } else {
                false
            }
        })
    }

    /// A panel's header: title, the agent it's from, and a close button.
    fn panel_head(&self, title: String, st: &OpenState, inst: &str) -> El {
        let lens = self.lens;
        let key = st.key.clone();
        let target = st.target.clone();
        let close = super::super::icons::named("close");
        let mut head = row().w_full().gap(8.0).items_center().child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(self.look.font(TextStyle::new(17.0, 600.0).lh(24.0)))
                        .color(self.look.text)
                        .role("heading")
                        .wrap(),
                )
                .child(self.agent_line()),
        );
        if let Some(glyph) = close {
            head = head.child(
                IconButton::new(glyph)
                    .variant(IconButtonVariant::Ghost)
                    .label("Close")
                    .on_press(move |s: &mut S| set_open(lens(s), &key, target.as_deref(), false))
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#close"))),
            );
        }
        head
    }

    fn description(&self, d: Option<String>) -> Option<El> {
        d.map(|d| {
            text(d)
                .font(self.look.font(BODY))
                .color(self.look.secondary)
                .wrap()
        })
    }

    pub(super) fn kit_dialog(
        &self,
        d: &Dialog,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let trigger = scope.string(&d.trigger)?;
        let title = plain_line(&scope.string(&d.title)?, MAX_LINE)?;
        let st = self.open_state(&d.open, scope, inst, false);
        let mut out = col()
            .w_full()
            .gap(8.0)
            .child(opener_row(self.opener(trigger, &st, inst)));
        if st.open {
            let mut p = self.panel(&st, inst, "dialog", title.clone());
            p = p.child(self.panel_head(title, &st, inst));
            if let Some(desc) =
                self.description(d.description.as_ref().and_then(|x| scope.string(x)))
            {
                p = p.child(desc);
            }
            if let Some(id) = &d.child
                && let Some(body) = self.node(id, scope, suffix, depth + 1)
            {
                p = p.child(body);
            }
            if !d.actions.is_empty() {
                // Wraps onto more lines in a narrow card, so no button reaches past it.
                let mut foot = row().w_full().gap(8.0).justify_end().flex_wrap();
                for id in &d.actions {
                    if let Some(a) = self.node(id, scope, suffix, depth + 1) {
                        foot = foot.child(a);
                    }
                }
                p = p.child(foot);
            }
            out = out.child(p);
        }
        Some(self.closes_on_escape(out, &st))
    }

    pub(super) fn kit_alert_dialog(
        &self,
        comp: &Component,
        a: &AlertDialog,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let trigger = scope.string(&a.trigger)?;
        let title = scope.string(&a.title)?;
        let st = self.open_state(&a.open, scope, inst, false);
        let mut out = col()
            .w_full()
            .gap(8.0)
            .child(opener_row(self.opener(trigger, &st, inst)));
        if st.open {
            let lens = self.lens;
            let mut p = self.panel(&st, inst, "alertdialog", title.clone());
            p = p.child(self.panel_head(title, &st, inst));
            if let Some(desc) =
                self.description(a.description.as_ref().and_then(|x| scope.string(x)))
            {
                p = p.child(desc);
            }
            let cancel = a
                .cancel
                .as_ref()
                .and_then(|c| scope.string(c))
                .map_or_else(|| "Cancel".into(), |c| clean(&c, "Cancel"));
            let confirm = a
                .confirm
                .as_ref()
                .and_then(|c| scope.string(c))
                .map_or_else(|| "Continue".into(), |c| clean(&c, "Continue"));
            let (k1, t1) = (st.key.clone(), st.target.clone());
            let (k2, t2) = (st.key.clone(), st.target.clone());
            let place = self.place(comp, scope, inst);
            let action = a.action.clone();
            let foot = row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .flex_wrap()
                .child(
                    self.fit_button(
                        Self::text_button(cancel)
                            .variant(KitVariant::Outline)
                            .on_press(move |s: &mut S| set_open(lens(s), &k1, t1.as_deref(), false))
                            .build(self.kit()),
                    )
                    .key(self.el_key(&format!("{inst}#cancel"))),
                )
                .child(
                    self.fit_button(
                        Self::text_button(confirm)
                            .variant(if a.tone == Tone::Danger {
                                KitVariant::Danger
                            } else {
                                KitVariant::Contrast
                            })
                            .on_press(move |s: &mut S| {
                                let ui = lens(s);
                                set_open(ui, &k2, t2.as_deref(), false);
                                press(ui, &place, &action, &[]);
                            })
                            .build(self.kit()),
                    )
                    .key(self.el_key(&format!("{inst}#confirm"))),
                );
            out = out.child(p.child(foot));
        }
        Some(self.closes_on_escape(out, &st))
    }

    pub(super) fn kit_popover(
        &self,
        p: &Popover,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let trigger = scope.string(&p.trigger)?;
        let st = self.open_state(&None, scope, inst, false);
        let mut out = col()
            .gap(6.0)
            .max_w_full()
            .min_w(0.0)
            .child(opener_row(self.opener(trigger.clone(), &st, inst)));
        if st.open
            && let Some(body) = self.node(&p.child, scope, suffix, depth + 1)
        {
            out = out.child(
                self.panel(&st, inst, "dialog", trigger)
                    .padding(12.0)
                    .max_w(360.0)
                    .child(body),
            );
        }
        Some(self.closes_on_escape(out, &st))
    }

    pub(super) fn kit_hover_card(
        &self,
        h: &HoverCard,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let trigger = self.node(&h.child, scope, suffix, depth + 1)?;
        let key = self.ikey(&format!("{inst}#hover"));
        let open = self.ui.open.contains(&key);
        let lens = self.lens;
        let (k1, k2) = (key.clone(), key);
        let mut out = col()
            .gap(6.0)
            .shrink()
            .min_w(0.0)
            .max_w_full()
            .on_hover_change(move |s: &mut S, over: bool, _| {
                let ui = lens(s);
                if over {
                    ui.open.insert(k1.clone());
                } else {
                    ui.open.remove(&k1);
                }
            })
            .on_focus_within_change(move |s: &mut S, focused: bool, _| {
                let ui = lens(s);
                if focused {
                    ui.open.insert(k2.clone());
                } else {
                    ui.open.remove(&k2);
                }
            })
            .child(row().max_w_full().min_w(0.0).flex_wrap().child(trigger));
        if open && let Some(card) = self.node(&h.card, scope, suffix, depth + 1) {
            out = out.child(
                col()
                    .key(self.el_key(&format!("{inst}#card")))
                    .role("group")
                    // As wide as the card at most, and 360pt in a wide one.
                    .w_full()
                    .max_w(360.0)
                    .padding(12.0)
                    .radius(10.0)
                    .fill(self.kit().c.surface_raised)
                    .border(1.0, self.kit().c.border_muted)
                    .child(card),
            );
        }
        Some(out)
    }

    pub(super) fn kit_sheet(
        &self,
        sh: &Sheet,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let trigger = scope.string(&sh.trigger)?;
        let title = scope.string(&sh.title)?;
        let st = self.open_state(&sh.open, scope, inst, false);
        let mut out = col()
            .w_full()
            .gap(8.0)
            .child(opener_row(self.opener(trigger, &st, inst)));
        if st.open {
            let mut p = self.panel(&st, inst, "dialog", title.clone());
            p = p.child(self.panel_head(title, &st, inst));
            if let Some(desc) =
                self.description(sh.description.as_ref().and_then(|x| scope.string(x)))
            {
                p = p.child(desc);
            }
            if let Some(body) = self.node(&sh.child, scope, suffix, depth + 1) {
                p = p.child(body);
            }
            let placed = match sh.side {
                SheetSide::Bottom => row().w_full().child(p),
                SheetSide::Right => row().w_full().justify_end().child(p.w(320.0).max_w_full()),
                SheetSide::Left => row().w_full().child(p.w(320.0).max_w_full()),
            };
            out = out.child(placed);
        }
        Some(self.closes_on_escape(out, &st))
    }

    pub(super) fn kit_toast(
        &self,
        comp: &Component,
        t: &Toast,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let st = self.open_state(&t.open, scope, inst, true);
        if !st.open {
            return Some(el().a11y_hidden());
        }
        let message = scope.string(&t.message)?;
        let lens = self.lens;
        let bar = match t.tone {
            Tone::Success => self.kit().c.success.fg,
            Tone::Warning => self.kit().c.warning.fg,
            Tone::Danger => self.kit().c.danger.fg,
            Tone::Info | Tone::Accent => self.kit().c.bg_accent,
            _ => self.kit().c.border_strong,
        };
        let mut words = col().grow(1.0).min_w(0.0).gap(2.0);
        if let Some(title) = t.title.as_ref().and_then(|x| scope.string(x)) {
            words = words.child(
                text(title)
                    .font(self.look.font(TextStyle::new(14.0, 600.0).lh(20.0)))
                    .color(self.look.text)
                    .wrap(),
            );
        }
        words = words
            .child(
                text(message)
                    .font(self.look.font(BODY))
                    .color(self.look.text)
                    .wrap(),
            )
            .child(self.agent_line());
        // The message and Dismiss share the first line, so Dismiss is always in reach; the
        // action goes on its own line under them, as wide as the toast allows.
        let mut head = row().w_full().gap(10.0).items_start().child(words);
        if let Some(glyph) = super::super::icons::named("close") {
            let key = st.key.clone();
            let target = st.target.clone();
            head = head.child(
                IconButton::new(glyph)
                    .variant(IconButtonVariant::Ghost)
                    .label("Dismiss")
                    .on_press(move |s: &mut S| set_open(lens(s), &key, target.as_deref(), false))
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#close"))),
            );
        }
        let mut r = col()
            .key(self.el_key(&format!("{inst}#toast")))
            .role("status")
            .w_full()
            .gap(8.0)
            .padding(12.0)
            .radius(10.0)
            .fill(self.kit().c.surface_raised)
            .border_sides([0.0, 0.0, 0.0, 3.0], bar)
            .child(head);
        if let (Some(action), Some(label)) = (
            &t.action,
            t.action_label
                .as_ref()
                .and_then(|l| scope.string(l))
                .and_then(|l| plain_line(&l, MAX_LINE)),
        ) {
            let place = self.place(comp, scope, inst);
            let action = action.clone();
            r = r.child(row().w_full().min_w(0.0).child({
                let built = Self::text_button(label)
                    .variant(KitVariant::Outline)
                    .on_press(move |s: &mut S| pick_event(lens(s), &place, &action))
                    .build(self.kit());
                self.fit_button(built)
                    .key(self.el_key(&format!("{inst}#action")))
            }));
        }
        // Wrapped so the toast keeps its own key under the component's.
        Some(col().w_full().child(r))
    }

    pub(super) fn kit_backdrop(
        &self,
        b: &Backdrop,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let child = self.node(&b.child, scope, suffix, depth + 1)?;
        let busy = scope.boolean(&b.open).unwrap_or(false);
        if !busy {
            return Some(col().w_full().child(child));
        }
        let label = b
            .label
            .as_ref()
            .and_then(|l| scope.string(l))
            .unwrap_or_else(|| "Working".into());
        let mut veil = col()
            .key(self.el_key(&format!("{inst}#veil")))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(8.0)
            .fill(self.kit().c.scrim)
            .items_center()
            .justify_center()
            .gap(8.0)
            .role("status")
            .label(label.clone())
            .child(KitSpinner::new().size(24.0).build(self.kit()));
        veil = veil.child(
            text(label)
                .font(self.look.font(CAPTION))
                .color(self.look.text)
                .a11y_hidden(),
        );
        Some(
            col()
                .w_full()
                .min_h(64.0)
                .child(child.inert().a11y_hidden())
                .child(veil),
        )
    }
}

/// An agent's button label as one plain line, or `fallback` when nothing is left of it.
fn clean(label: &str, fallback: &str) -> String {
    plain_line(label, MAX_LINE).unwrap_or_else(|| fallback.to_owned())
}

/// The row an overlay's opener sits in: as wide as the card at most, so a long label wraps.
fn opener_row(opener: El) -> El {
    row().max_w_full().min_w(0.0).child(opener)
}
