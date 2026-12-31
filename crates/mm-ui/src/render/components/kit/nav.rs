//! Drawing the kit's navigation components.
//!
//! Menus open as small panels in the page's flow, under their trigger, inside the agent's
//! surface: never modal or out of flow, so they can't cover or block anything outside it.
//! Escape closes one while focus is in it, and so does picking an item or its trigger. Picking an item sends the
//! component's event with the item's value added to its context as `"value"`.

use crate::render::components::shared::ThenWith;
use rune::{El, PopupItem, PopupMenu, TextEdit, TextStyle, col, el, icon, row, text};
use rune_kit::{
    Button as KitButton, ButtonVariant as KitVariant, IconButton, IconButtonVariant, TextInput,
};
use serde_json::Value;

use super::super::super::key_safe;
use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::{Draft, InstanceKey, UiEvent, UiState};
use super::super::shared::plain_line;
use super::super::{Ctx, MAX_LINE, Place, event_from, press};
use super::{CHEVRON_DOWN, MINUS, PLUS};
use crate::eval::Scope;
use crate::kit::{
    BottomNavigation, Breadcrumbs, Command, ContextMenu, Fab, Menu, MenuEntry, Menubar, NavItem,
    NavigationMenu, Orientation, Pagination, Sidebar, SpeedDial, Stepper,
};
use crate::render::edit_lens;
use crate::{Action, Component, DynNumber};

/// The id of mindmirror's own follow-up in a ContextMenu's pop-up; the agent's items are
/// `item:<value>`, so they can't take it.
const FOLLOW_UP: &str = "mindmirror:ask";

pub(super) static CHEVRON_LEFT: rune::Icon = rune::Icon {
    name: "mm-kit-chevron-left",
    view: 24.0,
    body: r#"<path d="M15 6l-6 6 6 6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(super) static CHEVRON_RIGHT: rune::Icon = rune::Icon {
    name: "mm-kit-chevron-right",
    view: 24.0,
    body: r#"<path d="M9 6l6 6-6 6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Queues `action` (an event) as it is.
pub(super) fn pick_event(ui: &mut UiState, place: &Place, action: &Action) {
    pick_with(ui, place, action, None);
}

/// Longest item in a native pop-up menu.
const MAX_POPUP_TEXT: usize = 80;

/// An agent's menu label made fit for a native pop-up: line breaks and tabs become spaces,
/// hidden characters go, and it's cut to [`MAX_POPUP_TEXT`] characters. `None` when nothing is
/// left.
fn popup_text(label: &str) -> Option<String> {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else if !crate::value::hides_text(c) {
            out.push(c);
        }
    }
    let out = out.trim_end();
    if out.is_empty() {
        return None;
    }
    if out.chars().count() > MAX_POPUP_TEXT {
        let cut: String = out.chars().take(MAX_POPUP_TEXT - 1).collect();
        return Some(format!("{}\u{2026}", cut.trim_end()));
    }
    Some(out.to_owned())
}

/// Queues `action` (an event) with `value` added to its context, read at the press.
pub(super) fn pick(ui: &mut UiState, place: &Place, action: &Action, value: Value) {
    pick_with(ui, place, action, Some(value));
}

fn pick_with(ui: &mut UiState, place: &Place, action: &Action, value: Option<Value>) {
    let Some(surface) = ui.surfaces.get(&place.surface_id) else {
        return;
    };
    let Action::Event {
        name,
        user_message,
        context,
    } = action
    else {
        return;
    };
    let scope = place.scope(surface);
    let event = event_from(surface, place, &scope, name, user_message, context, value);
    ui.events.push(event);
}

impl<'a, S: 'static> Ctx<'a, S> {
    /// Escape, while focus is anywhere in `el`, closes every menu of component `inst`.
    fn escape_closes_menus(&self, el: El, inst: &str) -> El {
        let lens = self.lens;
        let surface = self.surface.id.clone();
        let prefix = format!("{inst}#");
        el.on_key(move |s: &mut S, ev: &rune::KeyEvent, _| {
            if ev.key != rune::Key::Escape {
                return false;
            }
            let ui = lens(s);
            let before = ui.open.len();
            ui.open
                .retain(|(sid, k)| !(*sid == surface && k.starts_with(&prefix)));
            ui.open.len() != before
        })
    }

    /// A full-width, left-aligned row button: icon, label, then a hint on the right.
    pub(super) fn row_button(
        &self,
        label: String,
        glyph: Option<El>,
        hint: Option<String>,
        danger: bool,
        selected: bool,
    ) -> KitButton {
        let ink = if danger {
            self.look.danger
        } else {
            self.look.text
        };
        let soft = self.look.secondary;
        let font = self.look.font(TextStyle::new(14.0, 400.0).lh(20.0));
        let small = self.look.font(CAPTION);
        let (label, _) = Self::button_words(&label);
        let words = label.clone();
        KitButton::new(label)
            .variant(KitVariant::Ghost)
            .pressed(selected)
            .label_with(move |_, _| {
                let mut r = row().w_full().gap(8.0).items_center();
                if let Some(g) = glyph {
                    r = r.child(g);
                }
                r = r
                    .child(text(words).font(font).color(ink).shrink())
                    .child(el().grow(1.0));
                if let Some(h) = hint {
                    r = r.child(text(h).font(small).color(soft));
                }
                r
            })
    }

    fn item_glyph(&self, it: &NavItem, scope: &Scope, size: f32) -> Option<El> {
        it.icon.as_ref().and_then(|n| self.icon(n, scope, size))
    }

    /// An open menu's panel, in flow under its trigger, inside the surface: as wide as the
    /// surface allows, up to 320 points. Each item counts toward the drawing limit. With no
    /// `action`, items only show where things go and send nothing.
    fn menu_panel(
        &self,
        entries: &[MenuEntry],
        scope: &Scope,
        inst: &str,
        open_key: InstanceKey,
        action: Option<&Action>,
        place: &Place,
    ) -> El {
        let lens = self.lens;
        let mut panel = col()
            .key(self.el_key(&format!("{inst}#panel")))
            .role(if action.is_some() { "menu" } else { "group" })
            .w_full()
            .max_w(320.0)
            .min_w(0.0)
            .gap(1.0)
            .padding(4.0)
            .radius(10.0)
            .fill(self.kit().c.surface_float)
            .border(1.0, self.kit().c.border_muted);
        for e in entries {
            if !self.charge() {
                break;
            }
            match e {
                MenuEntry::Separator => {
                    panel = panel.child(
                        el().w_full()
                            .h(1.0)
                            .my(3.0)
                            .fill(self.kit().c.border_muted)
                            .a11y_hidden(),
                    );
                }
                MenuEntry::Item(it) => {
                    let Some(label) = scope.string(&it.label) else {
                        continue;
                    };
                    let glyph = self.item_glyph(it, scope, 14.0);
                    let mut b = self
                        .row_button(label, glyph, it.shortcut.clone(), it.danger, false)
                        .disabled(it.disabled);
                    if !it.disabled
                        && let Some(action) = action
                    {
                        let place = place.clone();
                        let action = action.clone();
                        let value = it.value.clone();
                        let ok = open_key.clone();
                        b = b.on_press(move |s: &mut S| {
                            let ui = lens(s);
                            ui.open.remove(&ok);
                            pick(ui, &place, &action, Value::String(value.clone()));
                        });
                    }
                    panel = panel.child(
                        b.build(self.kit())
                            .w_full()
                            .role(if action.is_some() {
                                "menuitem"
                            } else {
                                "listitem"
                            })
                            .key(self.el_key(&format!("{inst}#{}", key_safe(&it.value)))),
                    );
                }
            }
        }
        panel
    }

    pub(super) fn kit_breadcrumbs(
        &self,
        comp: &Component,
        b: &Breadcrumbs,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let n = b.items.len();
        let mut r = row()
            .gap(4.0)
            .items_center()
            .flex_wrap()
            .max_w_full()
            .min_w(0.0)
            .role("navigation");
        for (i, it) in b.items.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(label) = scope
                .string(&it.label)
                .and_then(|l| plain_line(&l, MAX_LINE))
            else {
                continue;
            };
            let last = i + 1 == n;
            let crumb = match (&b.action, last) {
                (Some(action), false) => {
                    let place = place.clone();
                    let action = action.clone();
                    let value = it.value.clone();
                    rune_kit::Link::new(label)
                        .wrap()
                        .on_press(move |s: &mut S| {
                            pick(lens(s), &place, &action, Value::String(value.clone()))
                        })
                        .build(self.kit())
                        .max_w_full()
                        .min_w(0.0)
                        .key(self.el_key(&format!("{inst}#{}", key_safe(&it.value))))
                }
                _ => text(label)
                    .font(self.look.font(BODY))
                    .color(if last {
                        self.look.text
                    } else {
                        self.look.secondary
                    })
                    .wrap_anywhere()
                    .shrink()
                    .min_w(0.0),
            };
            r = r.child(crumb);
            if !last {
                r = r.child(
                    icon(&CHEVRON_RIGHT, 12.0)
                        .color(self.look.secondary)
                        .a11y_hidden(),
                );
            }
        }
        Some(r)
    }

    pub(super) fn kit_pagination(
        &self,
        comp: &Component,
        p: &Pagination,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let count = scope.number(&p.count)?;
        if !count.is_finite() || count < 1.0 {
            return None;
        }
        let count = count.min(crate::kit::MAX_PAGES as f64).floor() as u64;
        let (now, target) = match &p.value {
            DynNumber::Path(path) => (scope.number(&p.value), scope.tokens(path)),
            other => (
                self.local(inst)
                    .and_then(Value::as_f64)
                    .or_else(|| scope.number(other)),
                None,
            ),
        };
        let current = now.unwrap_or(1.0).clamp(1.0, count as f64).round() as u64;
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let go = |page: u64| {
            let place = place.clone();
            let target = target.clone();
            let action = p.action.clone();
            move |s: &mut S| {
                let ui = lens(s);
                ui.write(&place.key, target.as_deref(), Value::from(page));
                if let Some(a) = &action {
                    pick(ui, &place, a, Value::from(page));
                }
            }
        };
        let arrow = |glyph: &'static rune::Icon, page: u64, name: &str, enabled: bool| {
            let mut b = IconButton::new(glyph)
                .variant(IconButtonVariant::Ghost)
                .label(format!("{name} page"))
                .disabled(!enabled);
            if enabled {
                b = b.on_press(go(page));
            }
            b.build(self.kit())
                .key(self.el_key(&format!("{inst}#{}", name.to_lowercase())))
        };
        // Wraps onto more lines in a narrow card or at a large zoom, so no page is pushed off.
        let mut r = row()
            .gap(2.0)
            .items_center()
            .flex_wrap()
            .max_w_full()
            .min_w(0.0)
            .role("navigation")
            .label("Pages");
        r = r.child(arrow(
            &CHEVRON_LEFT,
            current.saturating_sub(1).max(1),
            "Previous",
            current > 1,
        ));
        let mut last_shown = 0u64;
        for page in page_window(current, count) {
            if !self.charge() {
                break;
            }
            if page > last_shown + 1 {
                r = r.child(
                    text("…")
                        .font(self.look.font(BODY))
                        .color(self.look.secondary)
                        .a11y_hidden(),
                );
            }
            last_shown = page;
            let on = page == current;
            r = r.child(
                KitButton::new(page.to_string())
                    .variant(if on {
                        KitVariant::Contrast
                    } else {
                        KitVariant::Ghost
                    })
                    .pressed(on)
                    .on_press(go(page))
                    .build(self.kit())
                    .label(format!("Page {page}"))
                    .key(self.el_key(&format!("{inst}#{page}"))),
            );
        }
        r = r.child(arrow(
            &CHEVRON_RIGHT,
            (current + 1).min(count),
            "Next",
            current < count,
        ));
        Some(r)
    }

    pub(super) fn kit_stepper(&self, st: &Stepper, scope: &Scope) -> Option<El> {
        let active = scope.number(&st.active).unwrap_or(0.0).max(0.0).floor() as usize;
        let accent = self.kit().c.bg_accent;
        let mut steps: Vec<El> = Vec::new();
        for (i, step) in st.steps.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(label) = scope
                .string(&step.label)
                .and_then(|l| plain_line(&l, MAX_LINE))
            else {
                continue;
            };
            let done = i < active;
            let current = i == active;
            let dot = col()
                .size(24.0, 24.0)
                .radius(12.0)
                .items_center()
                .justify_center()
                .fill(if done || current {
                    accent
                } else {
                    self.kit().c.layer_01
                })
                .border(
                    1.0,
                    if done || current {
                        accent
                    } else {
                        self.kit().c.border_muted
                    },
                )
                .a11y_hidden()
                .child(if done {
                    icon(super::super::icons::named("check")?, 14.0)
                        .color(self.kit().c.text_contrast)
                } else {
                    text((i + 1).to_string())
                        .font(self.look.font(TextStyle::new(12.0, 600.0).lh(16.0)))
                        .color(if current {
                            self.kit().c.text_contrast
                        } else {
                            self.look.secondary
                        })
                });
            let mut words =
                col().gap(0.0).shrink().min_w(0.0).child(
                    text(label.clone())
                        .font(self.look.font(
                            TextStyle::new(14.0, if current { 600.0 } else { 400.0 }).lh(20.0),
                        ))
                        .color(if done || current {
                            self.look.text
                        } else {
                            self.look.secondary
                        })
                        .wrap_anywhere()
                        .a11y_hidden(),
                );
            if let Some(d) = step.description.as_ref().and_then(|d| scope.string(d)) {
                words = words.child(self.caption(d).a11y_hidden());
            }
            let state = if done {
                "done"
            } else if current {
                "current"
            } else {
                "to do"
            };
            steps.push(
                row()
                    .gap(8.0)
                    .items_center()
                    .role("listitem")
                    // Gives way so a long label wraps beside its dot, inside the card.
                    .shrink()
                    .min_w(0.0)
                    .max_w_full()
                    .label(format!(
                        "Step {} of {}: {label}, {state}",
                        i + 1,
                        st.steps.len()
                    ))
                    .child(dot)
                    .child(words),
            );
        }
        let line = |vertical: bool| {
            let l = el().fill(self.kit().c.border_muted).a11y_hidden();
            if vertical {
                l.w(2.0).h(16.0).ml(11.0)
            } else {
                l.h(2.0).w(24.0).grow(1.0)
            }
        };
        let vertical = st.orientation == Orientation::Vertical;
        let mut out = if vertical {
            col().gap(4.0)
        } else {
            row().gap(8.0).items_center().w_full()
        };
        out = out.role("list").label("Steps");
        let n = steps.len();
        for (i, s) in steps.into_iter().enumerate() {
            out = out.child(s);
            if i + 1 < n {
                out = out.child(line(vertical));
            }
        }
        Some(out)
    }

    pub(super) fn kit_bottom_navigation(
        &self,
        comp: &Component,
        b: &BottomNavigation,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (current, target) = self.string_value(&b.value, scope, inst);
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut r = row()
            .w_full()
            .gap(2.0)
            .padding(4.0)
            .radius(12.0)
            .fill(self.kit().c.layer_01)
            .role("tablist");
        for it in &b.items {
            if !self.charge() {
                break;
            }
            let Some(label) = scope.string(&it.label) else {
                continue;
            };
            let on = current.as_deref() == Some(it.value.as_str());
            let ink = if on {
                self.kit().c.text_accent
            } else {
                self.look.secondary
            };
            let glyph = self.item_glyph(it, scope, 20.0).map(|g| g.color(ink));
            let small = self
                .look
                .font(TextStyle::new(11.0, if on { 600.0 } else { 500.0 }).lh(14.0));
            let (label, _) = Self::button_words(&label);
            let words = label.clone();
            let place = place.clone();
            let target = target.clone();
            let action = b.action.clone();
            let value = it.value.clone();
            r = r.child(
                KitButton::new(label)
                    .variant(KitVariant::Ghost)
                    .pressed(on)
                    .label_with(move |_, _| {
                        let mut c = col().items_center().gap(2.0).py(2.0);
                        if let Some(g) = glyph {
                            c = c.child(g);
                        }
                        c.child(
                            text(words)
                                .font(small)
                                .color(ink)
                                .wrap_anywhere()
                                .max_lines(4)
                                .shrink()
                                .min_w(0.0),
                        )
                        .shrink()
                        .min_w(0.0)
                        .max_w_full()
                    })
                    .on_press(move |s: &mut S| {
                        let ui = lens(s);
                        ui.write(&place.key, target.as_deref(), Value::String(value.clone()));
                        if let Some(a) = &action {
                            pick(ui, &place, a, Value::String(value.clone()));
                        }
                    })
                    .build(self.kit())
                    .role("tab")
                    .grow(1.0)
                    .flex_basis(0.0)
                    // Every tab gives way, so the row's tabs share the card's width however
                    // long a label is, and each label wraps inside its tab.
                    .shrink()
                    .min_w(0.0)
                    .h_fit()
                    .key(self.el_key(&format!("{inst}#{}", key_safe(&it.value)))),
            );
        }
        Some(r)
    }

    pub(super) fn kit_navigation_menu(
        &self,
        comp: &Component,
        n: &NavigationMenu,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut r = row()
            .gap(2.0)
            .items_center()
            .flex_wrap()
            .max_w_full()
            .min_w(0.0)
            .role("navigation");
        let mut panels: Vec<El> = Vec::new();
        for it in &n.items {
            if !self.charge() {
                break;
            }
            let Some(label) = scope.string(&it.label) else {
                continue;
            };
            let key = self.el_key(&format!("{inst}#{}", key_safe(&it.value)));
            if it.items.is_empty() {
                let (w, _) = Self::button_words(&label);
                let mut b = Self::text_button(w).variant(KitVariant::Ghost);
                if let Some(a) = &n.action {
                    let place = place.clone();
                    let a = a.clone();
                    let value = it.value.clone();
                    b = b.on_press(move |s: &mut S| {
                        pick(lens(s), &place, &a, Value::String(value.clone()))
                    });
                }
                r = r.child(
                    b.build(self.kit())
                        .then_with(|e| self.fit_button(e))
                        .key(key),
                );
            } else {
                let open_key = self.ikey(&format!("{inst}#{}#open", it.value));
                let open = self.ui.open.contains(&open_key);
                let ok = open_key.clone();
                let (w, _) = Self::button_words(&label);
                r = r.child(
                    Self::text_button(w)
                        .variant(KitVariant::Ghost)
                        .pressed(open)
                        .expanded(open)
                        .trailing(icon(&CHEVRON_DOWN, 12.0).color(self.look.secondary))
                        .on_press(move |s: &mut S| super::toggle_open(lens(s), &ok))
                        .build(self.kit())
                        .then_with(|e| self.fit_button(e))
                        .key(key.clone()),
                );
                if open {
                    let entries: Vec<MenuEntry> =
                        it.items.iter().cloned().map(MenuEntry::Item).collect();
                    let sub_inst = format!("{inst}#{}", key_safe(&it.value));
                    // With no action, the panel only shows where things go and sends nothing.
                    panels.push(self.menu_panel(
                        &entries,
                        scope,
                        &sub_inst,
                        open_key.clone(),
                        n.action.as_ref(),
                        &place,
                    ));
                }
            }
        }
        // Gives way beside other parts of a row, so its items wrap rather than push a
        // neighbour off the card.
        let mut out = col().gap(4.0).shrink().min_w(0.0).max_w_full().child(r);
        for p in panels {
            out = out.child(p);
        }
        Some(self.escape_closes_menus(out, inst))
    }

    pub(super) fn kit_sidebar(
        &self,
        comp: &Component,
        sb: &Sidebar,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let (current, target) = self.string_value(&sb.value, scope, inst);
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let mut nav = col()
            .w(200.0)
            .gap(2.0)
            .padding(6.0)
            .radius(10.0)
            .fill(self.kit().c.layer_01)
            .role("navigation");
        for sec in &sb.sections {
            if let Some(t) = sec.title.as_ref().and_then(|t| scope.string(t)) {
                nav = nav.child(
                    text(t.to_uppercase())
                        .font(self.look.font(TextStyle::new(11.0, 600.0).lh(16.0)))
                        .color(self.look.secondary)
                        .px(8.0)
                        .pt(8.0)
                        .pb(2.0),
                );
            }
            for it in &sec.items {
                if !self.charge() {
                    break;
                }
                let Some(label) = scope.string(&it.label) else {
                    continue;
                };
                let on = current.as_deref() == Some(it.value.as_str());
                let glyph = self.item_glyph(it, scope, 16.0);
                let place = place.clone();
                let target = target.clone();
                let action = sb.action.clone();
                let value = it.value.clone();
                nav = nav.child(
                    self.row_button(label, glyph, None, false, on)
                        .disabled(it.disabled)
                        .on_press(move |s: &mut S| {
                            let ui = lens(s);
                            ui.write(&place.key, target.as_deref(), Value::String(value.clone()));
                            if let Some(a) = &action {
                                pick(ui, &place, a, Value::String(value.clone()));
                            }
                        })
                        .build(self.kit())
                        .w_full()
                        .key(self.el_key(&format!("{inst}#{}", key_safe(&it.value)))),
                );
            }
        }
        let mut out = row().w_full().gap(12.0).child(nav);
        if let Some(id) = &sb.child
            && let Some(page) = self.node(id, scope, suffix, depth + 1)
        {
            out = out.child(col().grow(1.0).min_w(0.0).child(page));
        }
        Some(out)
    }

    pub(super) fn kit_menu(
        &self,
        comp: &Component,
        m: &Menu,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = scope.string(&m.label)?;
        let open_key = self.ikey(&format!("{inst}#open"));
        let open = self.ui.open.contains(&open_key);
        let lens = self.lens;
        let trigger_key = self.el_key(&format!("{inst}#trigger"));
        let ok = open_key.clone();
        let label = plain_line(&label, MAX_LINE)?;
        let mut b = Self::text_button(label.clone())
            .variant(KitVariant::Outline)
            .pressed(open)
            .expanded(open)
            .trailing(icon(&CHEVRON_DOWN, 12.0).color(self.look.secondary))
            .on_press(move |s: &mut S| super::toggle_open(lens(s), &ok));
        if let Some(g) = m.icon.as_ref().and_then(|n| self.icon(n, scope, 14.0)) {
            b = b.leading(g);
        }
        let mut out = col().items_start().gap(4.0).max_w_full().min_w(0.0).child(
            self.fit_button(b.build(self.kit()))
                .key(trigger_key.clone()),
        );
        if open {
            let place = self.place(comp, scope, inst);
            out = out.child(self.menu_panel(
                &m.items,
                scope,
                inst,
                open_key,
                Some(&m.action),
                &place,
            ));
        }
        Some(self.escape_closes_menus(out, inst))
    }

    pub(super) fn kit_context_menu(
        &self,
        comp: &Component,
        c: &ContextMenu,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let child = self.node(&c.child, scope, suffix, depth + 1)?;
        // The menu is mindmirror's own pop-up at the pointer, outside the surface's flow and
        // clip, so the agent can't hide, move or restyle it. It leads with mindmirror's own
        // follow-up, as a right-click on any other card offers, when this card has an answer
        // to follow up.
        let lead = self.ui.follows_up(&self.surface.id).then(|| {
            match self.ui.agent_name(&self.surface.owner) {
                Some(name) => format!("Ask {name}\u{2026}"),
                None => "Ask about this\u{2026}".to_owned(),
            }
        });
        let mut entries: Vec<Option<(String, String, bool, bool)>> = Vec::new();
        for e in &c.items {
            match e {
                MenuEntry::Separator => entries.push(None),
                MenuEntry::Item(it) => {
                    // The pop-up is native, so its words are cleaned here: one line, nothing
                    // hidden, and short.
                    if let Some(label) = scope.string(&it.label).and_then(|l| popup_text(&l)) {
                        entries.push(Some((it.value.clone(), label, it.disabled, it.danger)));
                    }
                }
            }
        }
        let place = self.place(comp, scope, inst);
        let action = c.action.clone();
        let surface_id = self.surface.id.clone();
        let lens = self.lens;
        Some(
            col()
                .w_full()
                .on_secondary_press(move |_: &mut S, at, tx| {
                    let mut menu = PopupMenu::new();
                    if let Some(title) = &lead {
                        menu = menu
                            .item(PopupItem::new(FOLLOW_UP, title.clone()))
                            .separator();
                    }
                    for e in &entries {
                        menu = match e {
                            None => menu.separator(),
                            Some((value, label, disabled, danger)) => menu.item(
                                PopupItem::new(format!("item:{value}"), label.clone())
                                    .enabled(!disabled)
                                    .destructive(*danger),
                            ),
                        };
                    }
                    let picked_from: Vec<String> = entries
                        .iter()
                        .flatten()
                        .filter(|(_, _, disabled, _)| !disabled)
                        .map(|(v, ..)| v.clone())
                        .collect();
                    let follow = lead.is_some();
                    let (place, action, surface_id) =
                        (place.clone(), action.clone(), surface_id.clone());
                    let point = (at.x, at.y);
                    tx.popup_menu(menu, at, move |s: &mut S, picked: Option<&str>, _| {
                        let ui = lens(s);
                        match picked {
                            Some(FOLLOW_UP) if follow => ui.events.push(UiEvent::FollowUp {
                                surface_id,
                                at: point,
                            }),
                            Some(id) => {
                                if let Some(v) = id.strip_prefix("item:")
                                    && picked_from.iter().any(|x| x == v)
                                {
                                    pick(ui, &place, &action, Value::String(v.to_owned()));
                                }
                            }
                            None => {}
                        }
                    });
                })
                .child(child),
        )
    }

    pub(super) fn kit_menubar(
        &self,
        comp: &Component,
        mb: &Menubar,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        // As wide as the card and no wider, so its triggers wrap onto more lines in a narrow
        // margin card instead of running past the clip.
        let mut bar = row()
            .w_full()
            .min_w(0.0)
            .gap(2.0)
            .padding(2.0)
            .radius(8.0)
            .border(1.0, self.kit().c.border_muted)
            .flex_wrap()
            .role("menubar");
        let mut panels = Vec::new();
        let keys: Vec<InstanceKey> = (0..mb.menus.len())
            .map(|i| self.ikey(&format!("{inst}#menu{i}")))
            .collect();
        for (i, m) in mb.menus.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(label) = scope.string(&m.label) else {
                continue;
            };
            let open = self.ui.open.contains(&keys[i]);
            let trigger_key = self.el_key(&format!("{inst}#menu{i}"));
            let all = keys.clone();
            let (w, _) = Self::button_words(&label);
            bar = bar.child(
                Self::text_button(w)
                    .variant(KitVariant::Ghost)
                    .pressed(open)
                    .expanded(open)
                    .on_press(move |s: &mut S| {
                        let ui = lens(s);
                        let was = ui.open.contains(&all[i]);
                        for k in &all {
                            ui.open.remove(k);
                        }
                        if !was {
                            ui.open.insert(all[i].clone());
                        }
                    })
                    .build(self.kit())
                    .then_with(|e| self.fit_button(e))
                    .key(trigger_key.clone()),
            );
            if open {
                panels.push(self.menu_panel(
                    &m.items,
                    scope,
                    &format!("{inst}#menu{i}"),
                    keys[i].clone(),
                    Some(&mb.action),
                    &place,
                ));
            }
        }
        let mut out = col().w_full().gap(4.0).child(bar);
        for p in panels {
            out = out.child(p);
        }
        Some(self.escape_closes_menus(out, inst))
    }

    pub(super) fn kit_command(
        &self,
        comp: &Component,
        c: &Command,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let filter_key = self.ikey(&format!("{inst}#filter"));
        let typed = self
            .ui
            .texts
            .get(&filter_key)
            .map(|d| d.state.text.clone())
            .unwrap_or_default();
        let query = typed.trim().to_lowercase();
        let lens = self.lens;
        let edit = self
            .ui
            .texts
            .get(&filter_key)
            .map(|d| d.state.clone())
            .unwrap_or_else(|| TextEdit::new(""));
        let fk = filter_key.clone();
        let placeholder = c
            .placeholder
            .as_ref()
            .and_then(|p| scope.string(p))
            .unwrap_or_else(|| "Type a command or search".into());
        let input = TextInput::new(&edit)
            .placeholder(placeholder)
            .label("Search commands")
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
        let place = self.place(comp, scope, inst);
        let mut groups: Vec<(Option<String>, Vec<&crate::kit::NavItem>)> = Vec::new();
        for it in &c.items {
            let Some(label) = scope.string(&it.label) else {
                continue;
            };
            if !query.is_empty() && !label.to_lowercase().contains(&query) {
                continue;
            }
            match groups.iter_mut().find(|(g, _)| *g == it.group) {
                Some((_, v)) => v.push(it),
                None => groups.push((it.group.clone(), vec![it])),
            }
        }
        let mut list = col().w_full().gap(1.0).role("listbox");
        if groups.is_empty() {
            list = list.child(self.caption("No results".into()).padding(8.0));
        }
        for (g, its) in groups {
            if let Some(g) = g {
                list = list.child(
                    text(g)
                        .font(self.look.font(TextStyle::new(11.0, 600.0).lh(16.0)))
                        .color(self.look.secondary)
                        .px(8.0)
                        .pt(6.0),
                );
            }
            for it in its {
                if !self.charge() {
                    break;
                }
                let Some(label) = scope.string(&it.label) else {
                    continue;
                };
                let glyph = self.item_glyph(it, scope, 14.0);
                let mut b = self
                    .row_button(label, glyph, it.shortcut.clone(), false, false)
                    .disabled(it.disabled);
                if !it.disabled {
                    let place = place.clone();
                    let action = c.action.clone();
                    let value = it.value.clone();
                    let fk = filter_key.clone();
                    b = b.on_press(move |s: &mut S| {
                        let ui = lens(s);
                        ui.texts.remove(&fk);
                        pick(ui, &place, &action, Value::String(value.clone()));
                    });
                }
                list = list.child(
                    b.build(self.kit())
                        .w_full()
                        .role("option")
                        .key(self.el_key(&format!("{inst}#{}", key_safe(&it.value)))),
                );
            }
        }
        Some(
            col()
                .w_full()
                .gap(6.0)
                .padding(6.0)
                .radius(12.0)
                .fill(self.kit().c.layer_01)
                .border(1.0, self.kit().c.border_muted)
                .child(input)
                .child(list),
        )
    }

    pub(super) fn kit_speed_dial(
        &self,
        comp: &Component,
        sd: &SpeedDial,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = plain_line(&scope.string(&sd.label)?, MAX_LINE)?;
        let open_key = self.ikey(&format!("{inst}#open"));
        let open = self.ui.open.contains(&open_key);
        let lens = self.lens;
        let ok = open_key.clone();
        let glyph = match (&sd.icon, open) {
            (_, true) => icon(&MINUS, 20.0),
            (Some(n), false) => self
                .icon(n, scope, 20.0)
                .unwrap_or_else(|| icon(&PLUS, 20.0)),
            (None, false) => icon(&PLUS, 20.0),
        };
        let main = IconButton::from_el(glyph.color(self.kit().c.text_contrast))
            .variant(IconButtonVariant::Neutral)
            .label(label)
            .on_press(move |s: &mut S| super::toggle_open(lens(s), &ok))
            .build(self.kit())
            .size(48.0, 48.0)
            .radius(24.0)
            .fill(self.kit().c.bg_accent)
            .expanded(open)
            .key(self.el_key(&format!("{inst}#main")));
        let mut r = row()
            .gap(8.0)
            .items_center()
            .w_full()
            .justify_end()
            .flex_wrap();
        if open {
            let place = self.place(comp, scope, inst);
            for it in &sd.items {
                let Some(l) = scope.string(&it.label) else {
                    continue;
                };
                let place = place.clone();
                let action = sd.action.clone();
                let value = it.value.clone();
                let ok = open_key.clone();
                let (w, _) = Self::button_words(&l);
                let mut b = Self::text_button(w)
                    .variant(KitVariant::Outline)
                    .disabled(it.disabled)
                    .on_press(move |s: &mut S| {
                        let ui = lens(s);
                        ui.open.remove(&ok);
                        pick(ui, &place, &action, Value::String(value.clone()));
                    });
                if let Some(g) = self.item_glyph(it, scope, 14.0) {
                    b = b.leading(g);
                }
                r = r.child(
                    b.build(self.kit())
                        .then_with(|e| self.fit_button(e))
                        .key(self.el_key(&format!("{inst}#{}", key_safe(&it.value)))),
                );
            }
        }
        Some(r.child(main))
    }

    pub(super) fn kit_fab(
        &self,
        comp: &Component,
        f: &Fab,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = plain_line(&scope.string(&f.label)?, MAX_LINE)?;
        let glyph = self.icon(&f.icon, scope, 20.0)?;
        let lens = self.lens;
        let place = self.place(comp, scope, inst);
        let action = f.action.clone();
        let handler = move |s: &mut S| press(lens(s), &place, &action, &[]);
        let button = if f.extended {
            let built = Self::text_button(label)
                .variant(KitVariant::Contrast)
                .leading(glyph.color(self.kit().c.text_contrast))
                .on_press(handler)
                .build(self.kit());
            self.fit_button(built).min_h(48.0).px(8.0).radius(24.0)
        } else {
            IconButton::from_el(glyph.color(self.kit().c.text_contrast))
                .variant(IconButtonVariant::Neutral)
                .label(label)
                .on_press(handler)
                .build(self.kit())
                .size(56.0, 56.0)
                .radius(28.0)
                .fill(self.kit().c.bg_accent)
        };
        Some(
            row()
                .w_full()
                .justify_end()
                .child(button.key(self.el_key(&format!("{inst}#press")))),
        )
    }
}

/// The page numbers to show: the first, the last, and two either side of the current one.
fn page_window(current: u64, count: u64) -> Vec<u64> {
    let mut pages: Vec<u64> = vec![1, count];
    for p in current.saturating_sub(2)..=current.saturating_add(2) {
        if (1..=count).contains(&p) {
            pages.push(p);
        }
    }
    pages.sort_unstable();
    pages.dedup();
    pages
}

#[cfg(test)]
mod tests {
    use super::page_window;

    #[test]
    fn page_window_keeps_ends_and_neighbours() {
        assert_eq!(page_window(1, 1), vec![1]);
        assert_eq!(page_window(4, 12), vec![1, 2, 3, 4, 5, 6, 12]);
        assert_eq!(page_window(12, 12), vec![1, 10, 11, 12]);
        assert_eq!(page_window(50, 100), vec![1, 48, 49, 50, 51, 52, 100]);
    }
}
