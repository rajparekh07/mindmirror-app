//! Drawing the kit's display and feedback components.
//!
//! A Tooltip's hint is drawn in the page's flow under its child, inside the agent's surface, so
//! it never covers anything outside it, like mindmirror's "Open this link?" row or a
//! permission card. Its text is one short line.

use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::UiEvent;
use super::super::shared::plain_line;
use super::super::{Ctx, MAX_LINE, press};
use crate::eval::Scope;
use crate::kit::{
    Alert, Avatar, Badge, Chip, CodeBlock, Kbd, Link, MAX_CODE_CHARS, MAX_CODE_LINES, Progress,
    ProgressVariant, Size, Skeleton, SkeletonShape, Spinner, Tone, Tooltip, Typography,
    TypographyVariant, code_ok, tip_ok,
};
use crate::{Component, Image, ImageFit, ImageVariant, is_web_url};
use rune::{El, TextStyle, col, row, text};
use rune_kit::Badge as KitBadge;
use rune_kit::{
    BadgeVariant, ButtonVariant as KitVariant, Callout, CopyButton, IconButton, IconButtonVariant,
    Keybind, Progress as KitProgress, ProgressCircle, Skeleton as KitSkeleton,
    Spinner as KitSpinner,
};

impl<'a, S: 'static> Ctx<'a, S> {
    pub(super) fn kit_typography(&self, t: &Typography, scope: &Scope) -> Option<El> {
        let s = scope.string(&t.text)?;
        let strong = self.look.text;
        let soft = self.look.secondary;
        let (style, color, s) = match t.variant {
            TypographyVariant::H1 => (TextStyle::new(30.0, 700.0).lh(36.0), strong, s),
            TypographyVariant::H2 => (TextStyle::new(24.0, 650.0).lh(30.0), strong, s),
            TypographyVariant::H3 => (TextStyle::new(20.0, 600.0).lh(26.0), strong, s),
            TypographyVariant::H4 => (TextStyle::new(17.0, 600.0).lh(24.0), strong, s),
            TypographyVariant::H5 => (TextStyle::new(15.0, 600.0).lh(22.0), strong, s),
            TypographyVariant::H6 => (TextStyle::new(13.0, 600.0).lh(18.0), strong, s),
            TypographyVariant::Subtitle => (TextStyle::new(16.0, 500.0).lh(22.0), soft, s),
            TypographyVariant::Lead => (TextStyle::new(18.0, 400.0).lh(26.0), soft, s),
            TypographyVariant::Body => (BODY, strong, s),
            TypographyVariant::Small => (TextStyle::new(13.0, 500.0).lh(18.0), strong, s),
            TypographyVariant::Muted => (TextStyle::new(13.0, 400.0).lh(18.0), soft, s),
            TypographyVariant::Caption => (CAPTION, soft, s),
            TypographyVariant::Overline => {
                (TextStyle::new(11.0, 600.0).lh(16.0), soft, s.to_uppercase())
            }
            TypographyVariant::Blockquote => {
                let quote = text(s)
                    .font(self.look.font(BODY))
                    .color(soft)
                    .wrap()
                    .shrink();
                return Some(
                    row()
                        .w_full()
                        .pl(12.0)
                        .border_sides([0.0, 0.0, 0.0, 3.0], self.kit().c.border_base)
                        .role("blockquote")
                        .child(quote),
                );
            }
            TypographyVariant::Code => {
                let code = text(s)
                    .font(self.look.font(self.kit().ty.mono))
                    .color(strong)
                    .wrap();
                return Some(
                    row()
                        .px(5.0)
                        .py(1.0)
                        .radius(5.0)
                        .fill(self.kit().c.layer_01)
                        .role("code")
                        .child(code),
                );
            }
        };
        let mut el = text(s)
            .font(self.look.font(style))
            .color(color)
            .wrap_anywhere()
            .shrink();
        if matches!(
            t.variant,
            TypographyVariant::H1
                | TypographyVariant::H2
                | TypographyVariant::H3
                | TypographyVariant::H4
                | TypographyVariant::H5
                | TypographyVariant::H6
        ) {
            el = el.role("heading");
        }
        Some(el)
    }

    pub(in crate::render) fn kit_badge(&self, b: &Badge, scope: &Scope) -> Option<El> {
        let s = scope
            .string(&b.text)
            .and_then(|s| plain_line(&s, MAX_LINE))?;
        Some(
            KitBadge::new(s)
                .variant(badge_variant(b.tone))
                .build(self.kit()),
        )
    }

    pub(super) fn kit_chip(
        &self,
        comp: &Component,
        c: &Chip,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = plain_line(&scope.string(&c.label)?, MAX_LINE)?;
        let lens = self.lens;
        let glyph = c.icon.as_ref().and_then(|n| self.icon(n, scope, 14.0));
        let body = match &c.action {
            Some(action) => {
                let place = self.place(comp, scope, inst);
                let action = action.clone();
                let mut b = Self::text_button(label.clone())
                    .variant(match c.tone {
                        Tone::Accent => KitVariant::Contrast,
                        _ => KitVariant::Ghost,
                    })
                    .on_press(move |s: &mut S| press(lens(s), &place, &action, &[]));
                if let Some(g) = glyph {
                    b = b.leading(g);
                }
                self.fit_button(b.build(self.kit()))
                    .key(self.el_key(&format!("{inst}#press")))
            }
            None => {
                let mut r = row()
                    .gap(4.0)
                    .items_center()
                    .px(8.0)
                    .py(2.0)
                    .shrink()
                    .min_w(0.0);
                if let Some(g) = glyph {
                    r = r.child(g);
                }
                r.child(
                    text(label.clone())
                        .font(self.look.font(TextStyle::new(13.0, 500.0).lh(18.0)))
                        .color(self.look.text)
                        .wrap_anywhere()
                        .shrink()
                        .min_w(0.0),
                )
            }
        };
        let mut pill = row()
            .gap(2.0)
            .items_center()
            .radius(999.0)
            .padding(2.0)
            .border(1.0, self.kit().c.border_muted)
            .max_w_full()
            .shrink()
            .min_w(0.0)
            .child(body);
        if let Some(remove) = &c.remove_action {
            let place = self.place(comp, scope, inst);
            let action = remove.clone();
            let close = super::super::icons::named("close")?;
            pill = pill.child(
                IconButton::new(close)
                    .variant(IconButtonVariant::Ghost)
                    .label(format!("Remove {label}"))
                    .on_press(move |s: &mut S| press(lens(s), &place, &action, &[]))
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#remove"))),
            );
        }
        Some(row().max_w_full().min_w(0.0).child(pill))
    }

    pub(super) fn kit_avatar(&self, a: &Avatar, scope: &Scope) -> Option<El> {
        let name = plain_line(&scope.string(&a.name)?, MAX_LINE)?;
        let d = match a.size {
            Size::Small => 28.0,
            Size::Medium => 40.0,
            Size::Large => 56.0,
        };
        if let Some(source) = &a.image {
            let img = Image {
                source: source.clone(),
                fit: ImageFit::Cover,
                variant: ImageVariant::Avatar,
            };
            if let Some(pic) = self.image(&img, scope) {
                return Some(pic.size(d, d).radius(d / 2.0).label(name));
            }
        }
        let hue = name
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)))
            % 360;
        let fill = rune::color::oklch(if self.look.dark { 0.42 } else { 0.86 }, 0.07, hue as f32);
        Some(
            col()
                .size(d, d)
                .radius(d / 2.0)
                .fill(fill)
                .items_center()
                .justify_center()
                .role("img")
                .label(name.clone())
                .child(
                    text(initials(&name))
                        .font(self.look.font(TextStyle::new(d * 0.38, 600.0).lh(d * 0.5)))
                        .color(self.look.text)
                        .a11y_hidden(),
                ),
        )
    }

    pub(super) fn kit_kbd(&self, k: &Kbd) -> Option<El> {
        Some(Keybind::new(&k.keys).keep_case().build(self.kit()))
    }

    pub(super) fn kit_alert(&self, a: &Alert, scope: &Scope) -> Option<El> {
        let body = scope.string(&a.text)?;
        let mut c = match a.tone {
            Tone::Success => Callout::success(),
            Tone::Warning => Callout::warning(),
            Tone::Danger => Callout::danger(),
            Tone::Neutral => Callout::neutral(),
            _ => Callout::info(),
        };
        if let Some(t) = a
            .title
            .as_ref()
            .and_then(|t| scope.string(t))
            .and_then(|t| plain_line(&t, MAX_LINE))
        {
            c = c.title(t);
        }
        Some(c.description(body).build(self.kit()).w_full())
    }

    pub(super) fn kit_progress(&self, p: &Progress, scope: &Scope) -> Option<El> {
        let value = match &p.value {
            Some(v) => Some(scope.number(v)?.clamp(0.0, 100.0)),
            None => None,
        };
        let label = p
            .label
            .as_ref()
            .and_then(|l| scope.string(l))
            .and_then(|l| plain_line(&l, MAX_LINE));
        match (p.variant, value) {
            (ProgressVariant::Circular, Some(v)) => {
                let mut ring = ProgressCircle::new((v / 100.0) as f32)
                    .size(40.0)
                    .color(self.kit().c.bg_accent)
                    .value_text(format!("{}%", v.round()));
                if let Some(l) = &label {
                    ring = ring.label(l.clone());
                }
                let mut r = row()
                    .gap(10.0)
                    .items_center()
                    .max_w_full()
                    .min_w(0.0)
                    .child(ring.build(self.kit()));
                if let Some(l) = label {
                    r = r.child(
                        text(format!("{l} · {}%", v.round()))
                            .font(self.look.font(BODY))
                            .color(self.look.text)
                            .wrap_anywhere()
                            .shrink()
                            .min_w(0.0)
                            .a11y_hidden(),
                    );
                }
                Some(r)
            }
            (ProgressVariant::Circular, None) => {
                let mut r = row()
                    .gap(10.0)
                    .items_center()
                    .max_w_full()
                    .min_w(0.0)
                    .child(KitSpinner::new().size(24.0).build(self.kit()));
                if let Some(l) = label {
                    r = r.child(
                        text(l)
                            .font(self.look.font(BODY))
                            .color(self.look.text)
                            .wrap_anywhere()
                            .shrink()
                            .min_w(0.0),
                    );
                }
                Some(r)
            }
            (ProgressVariant::Linear, v) => {
                let k = self.kit();
                let shown = v.map(|v| format!("{}%", v.round()));
                let mut bar = KitProgress::new(v.map(|v| (v / 100.0) as f32)).color(k.c.bg_accent);
                if let Some(s) = &shown {
                    bar = bar.value_text(s.clone());
                }
                let mut bar = bar.build(k).w_full();
                if label.is_none() && shown.is_none() {
                    return Some(bar);
                }
                // rune-kit's header draws the label on one line, so a long one would run past
                // the card; the same header, drawn here so the label wraps.
                let mut header = row().key("header").gap(8.0).center_y().w_full();
                match &label {
                    Some(l) => {
                        bar = bar.label(l.clone());
                        header = header.child(
                            text(l.clone())
                                .key("label")
                                .font(k.ty.text_small)
                                .color(k.c.std_text)
                                .wrap_anywhere()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        );
                    }
                    None => header = header.child(rune::el().grow(1.0)),
                }
                if let Some(s) = shown {
                    header = header.child(
                        text(s)
                            .key("value")
                            .font(k.ty.text_small)
                            .color(k.c.text_weak),
                    );
                }
                Some(
                    col()
                        .w_full()
                        .gap(4.0)
                        .child(header.a11y_hidden())
                        .child(bar),
                )
            }
        }
    }

    pub(super) fn kit_spinner(&self, sp: &Spinner, scope: &Scope) -> Option<El> {
        let size = match sp.size {
            Size::Small => 14.0,
            Size::Medium => 20.0,
            Size::Large => 32.0,
        };
        let label = sp.label.as_ref().and_then(|l| scope.string(l));
        let mut r = row()
            .gap(8.0)
            .items_center()
            .role("status")
            .child(KitSpinner::new().size(size).build(self.kit()));
        if let Some(l) = label {
            r = r.label(l.clone()).child(
                text(l)
                    .font(self.look.font(BODY))
                    .color(self.look.secondary)
                    .a11y_hidden(),
            );
        }
        Some(r)
    }

    pub(super) fn kit_skeleton(&self, sk: &Skeleton) -> Option<El> {
        let w = sk.width.map(|w| w as f32);
        let h = sk.height.map(|h| h as f32);
        let el = match sk.shape {
            SkeletonShape::Circle => {
                let d = w.or(h).unwrap_or(40.0);
                KitSkeleton::new().circle(d).build(self.kit())
            }
            SkeletonShape::Rect => {
                let s = KitSkeleton::new().height(h.unwrap_or(80.0)).radius(8.0);
                match w {
                    Some(w) => s.width(w).build(self.kit()),
                    None => s.build(self.kit()).w_full(),
                }
            }
            SkeletonShape::Text => {
                let mut c = col().gap(8.0);
                c = match w {
                    Some(w) => c.w(w),
                    None => c.w_full(),
                };
                for i in 0..sk.lines {
                    let last = i + 1 == sk.lines && sk.lines > 1;
                    let line = KitSkeleton::new().height(h.unwrap_or(12.0)).radius(4.0);
                    let line = line.build(self.kit());
                    c = c.child(if last {
                        // The last line runs about three fifths across, as text does.
                        row()
                            .w_full()
                            .child(line.grow(3.0))
                            .child(rune::el().grow(2.0))
                    } else {
                        line.w_full()
                    });
                }
                c
            }
        };
        Some(el.a11y_hidden())
    }

    pub(super) fn kit_tooltip(
        &self,
        t: &Tooltip,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let child = self.node(&t.child, scope, suffix, depth + 1)?;
        // A hint from the data model is checked as a literal one is; a bad one isn't shown.
        let Some(tip) = scope.string(&t.text).filter(|s| tip_ok(s)) else {
            return Some(child);
        };
        let key = self.ikey(&format!("{inst}#tip"));
        let open = self.ui.open.contains(&key);
        let lens = self.lens;
        let (k1, k2) = (key.clone(), key.clone());
        let mut wrap = col()
            .gap(4.0)
            .append_control_description(&tip)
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
            .child(row().child(child));
        if open {
            wrap = wrap.child(
                row()
                    .key(self.el_key(&format!("{inst}#tip")))
                    .role("tooltip")
                    .max_w(260.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(8.0)
                    .fill(self.kit().c.surface_float)
                    .child(
                        // rune-kit's float surface is the inverse of the page, so its text is too.
                        text(tip)
                            .font(self.look.font(CAPTION))
                            .color(self.kit().c.text_inverse)
                            .wrap_anywhere()
                            .shrink(),
                    ),
            );
        }
        Some(wrap)
    }

    pub(super) fn kit_link(
        &self,
        comp: &Component,
        l: &Link,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let label = plain_line(&scope.string(&l.text)?, MAX_LINE)?;
        // Only an address that's a web or mail address now gets a working link; it's checked
        // again at the press, against the data as it is then.
        let shown = scope.string(&l.url).filter(|u| is_web_url(u))?;
        let place = self.place(comp, scope, inst);
        let url = l.url.clone();
        let lens = self.lens;
        Some(
            rune_kit::Link::new(label)
                .wrap()
                .on_press(move |s: &mut S| {
                    let ui = lens(s);
                    let Some(surface) = ui.surfaces.get(&place.surface_id) else {
                        return;
                    };
                    let Some(now) = place.scope(surface).string(&url) else {
                        return;
                    };
                    if is_web_url(&now) {
                        ui.events.push(UiEvent::OpenUrl {
                            surface_id: place.surface_id.clone(),
                            component_id: place.component_id.clone(),
                            url: now,
                        });
                    }
                })
                .build(self.kit())
                .append_control_description(&shown),
        )
    }

    pub(super) fn kit_code_block(&self, c: &CodeBlock, scope: &Scope, inst: &str) -> Option<El> {
        let code = scope.string(&c.code)?.replace("\r\n", "\n");
        if !code_ok(&code) {
            // What would be copied could differ from what's shown, or is too long to show.
            return Some(
                col()
                    .key(self.el_key(&format!("{inst}#refused")))
                    .role("code")
                    .w_full()
                    .padding(12.0)
                    .radius(10.0)
                    .fill(self.kit().c.layer_01)
                    .border(1.0, self.kit().c.border_muted)
                    .child(
                        text(format!(
                            "This code isn't shown or copied: it's over {MAX_CODE_CHARS} characters or has hidden characters."
                        ))
                        .font(self.look.font(CAPTION))
                        .color(self.look.secondary)
                        .wrap(),
                    ),
            );
        }
        let total = code.lines().count();
        let shown: String = code
            .lines()
            .take(MAX_CODE_LINES)
            .collect::<Vec<_>>()
            .join("\n");
        let mono = self.look.font(self.kit().ty.mono);
        let mut head = row().w_full().items_center().justify_between();
        head = head.child(
            text(c.language.clone().unwrap_or_default())
                .font(self.look.font(CAPTION))
                .color(self.look.secondary),
        );
        head = head.child(
            CopyButton::new(code.clone())
                .label("Copy code")
                .build(self.kit())
                .key(self.el_key(&format!("{inst}#copy"))),
        );
        let mut body = col()
            .role("code")
            .w_full()
            .gap(6.0)
            .padding(12.0)
            .radius(10.0)
            .fill(self.kit().c.layer_01)
            .border(1.0, self.kit().c.border_muted)
            .child(head)
            .child(text(shown).font(mono).color(self.look.text).wrap_anywhere());
        if total > MAX_CODE_LINES {
            body = body.child(
                text(format!(
                    "{} more lines not shown; Copy copies all of it.",
                    total - MAX_CODE_LINES
                ))
                .font(self.look.font(CAPTION))
                .color(self.look.secondary),
            );
        }
        Some(body)
    }
}

fn badge_variant(t: Tone) -> BadgeVariant {
    match t {
        Tone::Accent | Tone::Info => BadgeVariant::Accent,
        Tone::Subtle => BadgeVariant::Subtle,
        Tone::Success => BadgeVariant::Success,
        Tone::Warning => BadgeVariant::Warning,
        Tone::Danger => BadgeVariant::Danger,
        Tone::Neutral => BadgeVariant::Neutral,
    }
}

/// Up to two initials: the first letters of the first and last words.
fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |w: &str| {
        w.chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
    };
    match words.as_slice() {
        [] => "?".into(),
        [one] => first(one).unwrap_or_default(),
        [a, .., b] => format!(
            "{}{}",
            first(a).unwrap_or_default(),
            first(b).unwrap_or_default()
        ),
    }
}
