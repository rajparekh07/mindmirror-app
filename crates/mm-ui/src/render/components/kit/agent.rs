//! Drawing the kit's agent and conversation parts: Message, Marker, Trace, Attachment and
//! Questionnaire.
//!
//! All of them draw in the page's flow inside the agent's surface, so a quoted conversation or a
//! set of questions always reads as part of the agent's card.

use rune::{El, TextEdit, TextStyle, col, el, icon, row, text};
use rune_kit::{
    Button as KitButton, ButtonVariant as KitVariant, Spinner as KitSpinner, TextInput,
};
use std::collections::HashMap;

use serde_json::{Map, Value};

use super::super::super::icons;
use super::super::super::look::{BODY, CAPTION};
use super::super::super::state::{Draft, InstanceKey};
use super::super::Ctx;
use super::super::MAX_LINE;
use super::super::shared::plain_line;
use super::nav::pick;
use super::{CHEVRON_DOWN, CHEVRON_UP};
use crate::eval::{Scope, as_text};
use crate::kit::{
    Attachment, FileKind, Marker, MarkerVariant, Message, Question, Questionnaire, Side,
    StepStatus, Trace, long_ok, names_mindmirror,
};
use crate::render::edit_lens;
use crate::{Component, DynString, DynValue};

/// Longest name or time shown with a Message.
pub(super) const MAX_NAME: usize = 80;
/// Where the questionnaire's state at its last Submit is kept, beside its answers. Question names
/// are letters, digits, - and _, so none can take this slot.
const SENT: &str = "#sent";
/// What a question takes, to check an answer against: its name, its choices' values, whether
/// several may be picked and whether it takes typed words.
#[derive(Clone)]
struct Takes {
    name: String,
    choices: Vec<String>,
    multiple: bool,
    freeform: bool,
    /// The question as the user sees it now: its prompt, hint and choices, as drawn.
    asked: String,
}

/// The answers a Questionnaire sends: only its own questions, each with what it accepts (a
/// listed choice, listed choices in their order, or typed words up to the limit).
///
/// An answer counts only while its question reads as it did when the user answered: if the
/// agent rewrites the prompt or the choices afterwards, the answer is dropped, so the user is
/// never taken to have answered a question they didn't see.
fn valid_answers(
    takes: &[Takes],
    given: &Map<String, Value>,
    asked: Option<&HashMap<String, String>>,
) -> Map<String, Value> {
    let mut out = Map::new();
    for t in takes {
        let Some(v) = given.get(&t.name) else {
            continue;
        };
        if asked.and_then(|a| a.get(&t.name)) != Some(&t.asked) {
            continue;
        }
        let ok = match v {
            Value::Array(a) if t.multiple => {
                let picked: Vec<Value> = t
                    .choices
                    .iter()
                    .filter(|c| a.iter().any(|x| x.as_str() == Some(c.as_str())))
                    .map(|c| Value::String(c.clone()))
                    .collect();
                (!picked.is_empty()).then_some(Value::Array(picked))
            }
            Value::String(s) if !t.multiple && t.choices.contains(s) => Some(v.clone()),
            Value::String(s)
                if !t.multiple
                    && t.freeform
                    && !s.trim().is_empty()
                    && s.chars().count() <= crate::kit::MAX_LONG_TEXT =>
            {
                Some(v.clone())
            }
            _ => None,
        };
        if let Some(v) = ok {
            out.insert(t.name.clone(), v);
        }
    }
    out
}

impl<'a, S: 'static> Ctx<'a, S> {
    pub(super) fn kit_message(
        &self,
        m: &Message,
        scope: &Scope,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        let end = m.align == Side::End;
        // A bound name that claims to be mindmirror is left out.
        // Bound words reach the label cleaned, so a hidden mark can't turn "shown by …" around.
        let from = self
            .opt_text(&m.from, scope)
            .and_then(|f| plain_line(&f, MAX_NAME))
            .filter(|f| !names_mindmirror(f));
        let time = self
            .opt_text(&m.time, scope)
            .and_then(|t| plain_line(&t, MAX_NAME));
        let k = self.kit();
        // Neither side looks like the user's own writing or mindmirror's: both bubbles are
        // quiet fills, and every message says which agent is showing it.
        let fill = if end { k.c.layer_03 } else { k.c.layer_02 };
        let ink = self.look.text;
        let agent = self.agent_label();
        let body = match (&m.text, &m.child) {
            (Some(t), _) => {
                // Bound words are held to the same limits as literal ones.
                let words = scope.string(t).filter(|w| long_ok(w))?;
                text(words).font(self.look.font(BODY)).color(ink).wrap()
            }
            (None, Some(c)) => self.node(c, scope, suffix, depth + 1)?,
            (None, None) => return None,
        };
        let bubble = col()
            .px(12.0)
            .py(8.0)
            .radius(14.0)
            .fill(fill)
            .max_w_full()
            .clip_rounded(14.0)
            .child(body);
        let mut stack = col().gap(3.0).max_w_full().shrink();
        stack = if end {
            stack.items_end()
        } else {
            stack.items_start()
        };
        // The sender's name is its own text, apart from "shown by …", so a name in a
        // right-to-left script can't reorder the words that say which agent shows it.
        let by = match &from {
            Some(f) => row()
                .flex_wrap()
                .max_w_full()
                .child(self.caption(f.clone()))
                .child(self.caption(format!(", shown by {agent}"))),
            None => row().child(self.caption(format!("Shown by {agent}"))),
        };
        stack = stack.child(by.a11y_hidden()).child(bubble);
        if let Some(t) = &time {
            stack = stack.child(self.caption(t.clone()));
        }
        let label = match (&from, &time) {
            (Some(f), Some(t)) => format!("Message from {f}, {t}, shown by {agent}"),
            (Some(f), None) => format!("Message from {f}, shown by {agent}"),
            (None, Some(t)) => format!("Message, {t}, shown by {agent}"),
            (None, None) => format!("Message shown by {agent}"),
        };
        let mut line = row().w_full().role("group").label(label);
        if end {
            line = line.child(el().grow(1.0).min_w(32.0)).child(stack);
        } else {
            line = line.child(stack).child(el().grow(1.0).min_w(32.0));
        }
        Some(line)
    }

    /// A plain row the user can press: unlike a kit button it grows with its content.
    fn pressable(&self, content: El, label: String, on_press: impl Fn(&mut S) + 'static) -> El {
        let k = self.kit();
        k.focus_ring(
            content
                .role("button")
                .label(label)
                .focusable(true)
                .hover_fill(k.c.hover)
                .on_press(on_press),
            2.0,
            1.0,
        )
    }

    fn busy_or_icon(&self, busy: bool, glyph: Option<El>) -> Option<El> {
        if busy {
            Some(KitSpinner::new().size(14.0).build(self.kit()))
        } else {
            glyph
        }
    }

    /// A bound line as it's drawn: one line, nothing hidden, at most [`MAX_LINE`] characters.
    fn plain_of(&self, d: &DynString, scope: &Scope) -> Option<String> {
        scope.string(d).and_then(|s| plain_line(&s, MAX_LINE))
    }

    fn opt_plain_of(&self, d: &Option<DynString>, scope: &Scope) -> Option<String> {
        d.as_ref().and_then(|d| self.plain_of(d, scope))
    }

    pub(super) fn kit_marker(&self, m: &Marker, scope: &Scope) -> Option<El> {
        let words = self.plain_of(&m.text, scope)?;
        let glyph = m.icon.as_ref().and_then(|n| self.icon(n, scope, 14.0));
        let k = self.kit();
        let line = || el().grow(1.0).h(1.0).fill(k.c.border_muted);
        Some(match m.variant {
            MarkerVariant::Separator => row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(line())
                .child(self.caption(words))
                .child(line()),
            variant => {
                let mut r = row().gap(8.0).items_center().max_w_full();
                if let Some(g) = self.busy_or_icon(m.busy, glyph) {
                    r = r.child(g);
                }
                r = r.child(
                    text(words.clone())
                        .font(self.look.font(BODY))
                        .color(self.look.secondary)
                        .wrap()
                        .shrink(),
                );
                if m.busy {
                    r = r.role("status").label(words);
                }
                if variant == MarkerVariant::Border {
                    r = r.px(10.0).py(6.0).radius(8.0).border(1.0, k.c.border_muted);
                }
                r
            }
        })
    }

    pub(super) fn kit_trace(&self, t: &Trace, scope: &Scope, inst: &str) -> Option<El> {
        let lens = self.lens;
        // Steps always say whose they are, so they can't pass for mindmirror's own.
        let from = format!("Steps from {}", self.agent_label());
        let mut out = col()
            .w_full()
            .gap(2.0)
            .role("list")
            .label(from.clone())
            .child(self.agent_line());
        if let Some(l) = self.opt_plain_of(&t.label, scope) {
            out = out.label(format!("{from}: {l}")).child(self.caption(l));
        }
        for (i, step) in t.steps.iter().enumerate() {
            if !self.charge() {
                break;
            }
            let Some(title) = self.plain_of(&step.title, scope) else {
                continue;
            };
            let description = self.opt_plain_of(&step.description, scope);
            let detail = step
                .detail
                .as_ref()
                .and_then(|d| scope.string(d))
                .filter(|d| long_ok(d));
            let (status_word, tone) = match step.status {
                StepStatus::Done => ("done", self.look.secondary),
                StepStatus::Running => ("in progress", self.look.text),
                StepStatus::Pending => ("not started", self.look.secondary),
                StepStatus::Error => ("failed", self.look.danger),
            };
            let glyph: Option<El> = match step.status {
                StepStatus::Running => Some(KitSpinner::new().size(14.0).build(self.kit())),
                StepStatus::Error => {
                    icons::named("error").map(|g| icon(g, 14.0).color(self.look.danger))
                }
                _ => step
                    .icon
                    .as_ref()
                    .and_then(|n| self.icon(n, scope, 14.0))
                    .or_else(|| {
                        icons::named(if step.status == StepStatus::Done {
                            "check"
                        } else {
                            "moreHoriz"
                        })
                        .map(|g| icon(g, 14.0).color(self.look.secondary))
                    }),
            };
            let font = self.look.font(TextStyle::new(14.0, 400.0).lh(20.0));
            let small = self.look.font(CAPTION);
            let soft = self.look.secondary;
            let ink = if step.status == StepStatus::Pending {
                soft
            } else {
                tone
            };
            let words = title.clone();
            let desc = description.clone();
            let head = move |chevron: Option<El>| {
                let mut r = row().w_full().gap(8.0).items_center();
                if let Some(g) = glyph {
                    r = r.child(g);
                }
                r = r.child(text(words).font(font).color(ink).wrap().shrink());
                if let Some(d) = desc {
                    r = r.child(text(d).font(small).color(soft));
                }
                r = r.child(el().grow(1.0));
                if let Some(c) = chevron {
                    r = r.child(c);
                }
                r
            };
            let label = format!(
                "{title}{}, {status_word}",
                description
                    .as_ref()
                    .map(|d| format!(", {d}"))
                    .unwrap_or_default()
            );
            let row_el = match detail {
                None => head(None).role("listitem").label(label).py(4.0),
                Some(d) => {
                    let key: InstanceKey = self.ikey(&format!("{inst}#{i}"));
                    let open = self.ui.open.contains(&key);
                    let chevron = icon(if open { &CHEVRON_UP } else { &CHEVRON_DOWN }, 12.0)
                        .color(self.look.secondary);
                    let k2 = key.clone();
                    let toggle = self
                        .pressable(
                            head(Some(chevron)).py(4.0).radius(6.0),
                            format!("{label}, {}", if open { "open" } else { "closed" }),
                            move |s: &mut S| {
                                let ui = lens(s);
                                if !ui.open.remove(&k2) {
                                    ui.open.insert(k2.clone());
                                }
                            },
                        )
                        .key(self.el_key(&format!("{inst}#{i}")));
                    let mut c = col().w_full().gap(2.0).role("listitem").child(toggle);
                    if open {
                        c = c.child(
                            col().w_full().pl(30.0).pr(8.0).pb(6.0).child(
                                text(d)
                                    .font(self.look.font(BODY))
                                    .color(self.look.text)
                                    .wrap(),
                            ),
                        );
                    }
                    c
                }
            };
            out = out.child(row_el);
        }
        Some(out)
    }

    pub(super) fn kit_attachment(
        &self,
        comp: &Component,
        a: &Attachment,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        // The name the user sees is the one a press sends, cleaned the same way.
        let name = self.plain_of(&a.name, scope)?;
        let size = self.opt_plain_of(&a.size, scope);
        let (glyph, kind) = match a.kind {
            FileKind::Image => ("photo", "Image"),
            FileKind::Pdf => ("attachFile", "PDF"),
            FileKind::Sheet => ("attachFile", "Spreadsheet"),
            FileKind::Code => ("attachFile", "Code"),
            FileKind::Audio => ("volumeUp", "Audio"),
            FileKind::Video => ("play", "Video"),
            FileKind::File => ("attachFile", "File"),
        };
        let meta = match &size {
            Some(s) => format!("{kind} · {s}"),
            None => kind.to_owned(),
        };
        let k = self.kit();
        let ink = self.look.text;
        let font = self.look.font(TextStyle::new(14.0, 500.0).lh(20.0));
        let small = self.look.font(CAPTION);
        let soft = self.look.secondary;
        let g = icons::named(glyph).map(|g| icon(g, 18.0).color(soft));
        let words = name.clone();
        let m2 = meta.clone();
        let content = move || {
            let mut r = row().gap(10.0).items_center().max_w_full();
            if let Some(g) = g {
                r = r.child(g);
            }
            r.child(
                col()
                    .gap(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(text(words).font(font).color(ink).wrap_anywhere())
                    .child(text(m2).font(small).color(soft)),
            )
        };
        let label = format!("{name}, {meta}");
        let card = match &a.action {
            Some(action) => {
                let place = self.place(comp, scope, inst);
                let action = action.clone();
                let lens = self.lens;
                let n = name.clone();
                let button = self
                    .pressable(
                        content()
                            .px(12.0)
                            .py(8.0)
                            .radius(10.0)
                            .border(1.0, k.c.border_base),
                        label,
                        move |s: &mut S| pick(lens(s), &place, &action, Value::String(n.clone())),
                    )
                    .key(self.el_key(&format!("{inst}#open")));
                // The component's own key goes on a wrapper, so the button keeps this one.
                col().max_w_full().child(button)
            }
            None => content()
                .px(12.0)
                .py(8.0)
                .radius(10.0)
                .border(1.0, k.c.border_muted)
                .role("group")
                .label(label),
        };
        Some(card)
    }

    pub(super) fn kit_questionnaire(
        &self,
        comp: &Component,
        q: &Questionnaire,
        scope: &Scope,
        inst: &str,
    ) -> Option<El> {
        let (raw, target) = match &q.value {
            DynValue::Path(p) => (scope.get(p).cloned(), scope.tokens(p)),
            other => (
                self.local(inst).cloned().or_else(|| scope.value(other)),
                None,
            ),
        };
        // A binding that holds something other than answers can't be written to.
        if !matches!(raw, None | Some(Value::Null) | Some(Value::Object(_))) {
            return Some(self.error_line(
                "This questionnaire's answers aren't an object, so it can't be shown.".into(),
            ));
        }
        let key = self.ikey(inst);
        let takes: Vec<Takes> = q
            .questions
            .iter()
            .map(|qq| Takes {
                name: qq.name.clone(),
                choices: qq.choices.iter().map(|c| c.value.clone()).collect(),
                multiple: qq.multiple,
                freeform: qq.freeform,
                asked: self.fingerprint(qq, scope),
            })
            .collect();
        // What the user picked and typed here, checked against the questions as they are now.
        // The data model only mirrors it: what's shown and sent never comes from there.
        let answers = valid_answers(
            &takes,
            &self.ui.answers.get(&key).cloned().unwrap_or_default(),
            self.ui.asked.get(&key),
        );
        let n = q.questions.len();
        let step_key = self.ikey(&format!("{inst}#step"));
        let sent_key = self.ikey(&format!("{inst}#sent"));
        let step = self
            .ui
            .picks
            .get(&step_key)
            .map(|v| *v as usize)
            .unwrap_or(0)
            .min(n - 1);
        // "Sent" holds only while every question reads as it did at the press: a rewritten
        // question can be answered and sent again.
        let all_asked: String = takes
            .iter()
            .map(|t| t.asked.as_str())
            .collect::<Vec<_>>()
            .join("\u{1E}");
        let sent = self.ui.picks.contains_key(&sent_key)
            && self.ui.asked.get(&key).and_then(|a| a.get(SENT)) == Some(&all_asked);
        let place = self.place(comp, scope, inst);
        let lens = self.lens;
        let question = &q.questions[step];
        let prompt = self.plain_of(&question.prompt, scope)?;

        // Records one of the user's answers, mirrors them all into `value` for the agent, and
        // clears "Sent", so a changed answer can go again.
        let write = {
            let place = place.clone();
            let target = target.clone();
            let sent_key = sent_key.clone();
            let key = key.clone();
            let takes = takes.clone();
            move |s: &mut S, name: &str, v: Value| {
                let ui = lens(s);
                // The answer is kept with what its question said, as the user saw it.
                let asked = ui.asked.entry(key.clone()).or_default();
                match takes.iter().find(|t| t.name == name) {
                    Some(t) if !v.is_null() => {
                        asked.insert(name.to_owned(), t.asked.clone());
                    }
                    _ => {
                        asked.remove(name);
                    }
                }
                let mine = ui.answers.entry(key.clone()).or_default();
                if v.is_null() {
                    mine.remove(name);
                } else {
                    mine.insert(name.to_owned(), v);
                }
                let shown = valid_answers(&takes, mine, ui.asked.get(&key));
                ui.picks.remove(&sent_key);
                ui.write(&place.key, target.as_deref(), Value::Object(shown));
            }
        };

        let mut out = col().w_full().gap(10.0).role("group").label(prompt.clone());
        out = out.child(self.caption(format!("Question {} of {n}", step + 1)));
        out = out.child(
            text(prompt)
                .font(self.look.font(TextStyle::new(16.0, 600.0).lh(22.0)))
                .color(self.look.text)
                .wrap()
                .a11y_hidden(),
        );
        if let Some(d) = question
            .description
            .as_ref()
            .and_then(|d| scope.string(d))
            .filter(|d| long_ok(d))
        {
            out = out.child(self.caption(d));
        }

        let current = answers.get(&question.name).cloned().unwrap_or(Value::Null);
        out = out.child(self.question_body(question, scope, inst, &current, write.clone()));

        let answered = |qq: &Question| match answers.get(&qq.name) {
            Some(Value::String(s)) => !s.trim().is_empty(),
            Some(Value::Array(a)) => !a.is_empty(),
            _ => false,
        };
        let this_done = answered(question);
        let all_done = q.questions.iter().all(|qq| !qq.required || answered(qq));
        let go = |to: usize| {
            let k = step_key.clone();
            move |s: &mut S| {
                lens(s).picks.insert(k.clone(), to as f64);
            }
        };
        let mut bar = row().w_full().gap(8.0).items_center().flex_wrap();
        if step > 0 {
            bar = bar.child(
                KitButton::new("Back")
                    .variant(KitVariant::Ghost)
                    .on_press(go(step - 1))
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#back"))),
            );
        }
        bar = bar.child(el().grow(1.0));
        if step + 1 < n {
            if !question.required {
                let name = question.name.clone();
                let w = write.clone();
                let next = go(step + 1);
                bar = bar.child(
                    KitButton::new("Skip")
                        .variant(KitVariant::Ghost)
                        .on_press(move |s: &mut S| {
                            if !this_done {
                                w(s, &name, Value::Null);
                            }
                            next(s);
                        })
                        .build(self.kit())
                        .key(self.el_key(&format!("{inst}#skip"))),
                );
            }
            let ok = this_done || !question.required;
            let mut b = KitButton::new("Next").variant(KitVariant::Contrast);
            if ok {
                b = b.on_press(go(step + 1));
            }
            bar = bar.child(
                b.disabled(!ok)
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#next"))),
            );
        } else {
            let label = self
                .opt_plain_of(&q.submit_label, scope)
                .unwrap_or_else(|| "Submit".into());
            let ok = all_done && !sent;
            let mut b = KitButton::new(if sent { "Sent".to_owned() } else { label })
                .variant(KitVariant::Contrast);
            if ok {
                let place = place.clone();
                let action = q.action.clone();
                let sk = sent_key.clone();
                let all = all_asked.clone();
                let (key, takes) = (key.clone(), takes.clone());
                b = b.on_press(move |s: &mut S| {
                    let ui = lens(s);
                    // Sent as the user left them, read at the press and checked again.
                    let mine = ui.answers.get(&key).cloned().unwrap_or_default();
                    let answers = Value::Object(valid_answers(&takes, &mine, ui.asked.get(&key)));
                    pick(ui, &place, &action, answers);
                    ui.asked
                        .entry(key.clone())
                        .or_default()
                        .insert(SENT.to_owned(), all.clone());
                    ui.picks.insert(sk.clone(), 1.0);
                });
            }
            bar = bar.child(
                b.disabled(!ok)
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#submit"))),
            );
        }
        if question.required && !this_done {
            out = out.child(self.caption("This one needs an answer.".into()));
        } else if step + 1 == n && !all_done {
            out = out.child(self.caption("An earlier question still needs an answer.".into()));
        }
        out = out.child(bar);
        Some(out)
    }

    /// What a question says to the user now, as it's drawn: its prompt, hint, and each
    /// choice's value and words, joined. It changes exactly when the agent changes something
    /// the user can see, and it's compared as text, so no two different questions match.
    fn fingerprint(&self, q: &Question, scope: &Scope) -> String {
        const SEP: char = '\u{1F}';
        let mut out = String::new();
        let mut put = |part: Option<String>| {
            out.push_str(part.as_deref().unwrap_or(""));
            out.push(SEP);
        };
        put(self.plain_of(&q.prompt, scope));
        put(q
            .description
            .as_ref()
            .and_then(|d| scope.string(d))
            .filter(|d| long_ok(d)));
        for c in &q.choices {
            put(Some(c.value.clone()));
            put(self.plain_of(&c.label, scope));
        }
        put(Some(format!("{}{}", q.multiple, q.freeform)));
        out
    }

    /// Where a question's typed words are kept: per question, and per wording of it.
    fn typed_key(&self, inst: &str, q: &Question, scope: &Scope) -> InstanceKey {
        self.ikey(&format!(
            "{inst}#text#{}#{}",
            q.name,
            self.fingerprint(q, scope)
        ))
    }

    /// A choice's box or dot, filled when it's chosen.
    fn choice_mark(&self, on: bool, multiple: bool) -> El {
        let k = self.kit();
        let r = if multiple { 4.0 } else { 8.0 };
        let edge = if on { k.c.bg_accent } else { k.c.border_strong };
        let mut m = el().size(16.0, 16.0).radius(r).border(1.5, edge);
        if on {
            m = m.items_center().justify_center().child(
                el().size(8.0, 8.0)
                    .radius(if multiple { 2.0 } else { 4.0 })
                    .fill(k.c.bg_accent),
            );
        }
        m.a11y_hidden()
    }

    fn question_body(
        &self,
        q: &Question,
        scope: &Scope,
        inst: &str,
        current: &Value,
        write: impl Fn(&mut S, &str, Value) + Clone + 'static,
    ) -> El {
        let lens = self.lens;
        let mut c = col()
            .w_full()
            .gap(2.0)
            .role(if q.multiple { "group" } else { "radiogroup" });
        let chosen: Vec<String> = match current {
            Value::Array(a) => a.iter().filter_map(as_text).collect(),
            Value::String(s) => vec![s.clone()],
            _ => Vec::new(),
        };
        for ch in &q.choices {
            if !self.charge() {
                break;
            }
            let Some(label) = self.plain_of(&ch.label, scope) else {
                continue;
            };
            let on = chosen.contains(&ch.value);
            let v = ch.value.clone();
            let name = q.name.clone();
            let multiple = q.multiple;
            let now = chosen.clone();
            let w = write.clone();
            let typed_key: InstanceKey = self.typed_key(inst, q, scope);
            c = c.child(
                self.row_button(
                    label.clone(),
                    Some(self.choice_mark(on, multiple)),
                    None,
                    false,
                    on,
                )
                .on_press(move |s: &mut S| {
                    if multiple {
                        let mut next = now.clone();
                        if on {
                            next.retain(|x| x != &v);
                        } else {
                            next.push(v.clone());
                        }
                        w(
                            s,
                            &name,
                            Value::Array(next.into_iter().map(Value::String).collect()),
                        );
                    } else {
                        // A picked choice replaces typed words, and the box empties to match.
                        lens(s).texts.remove(&typed_key);
                        w(s, &name, Value::String(v.clone()));
                    }
                })
                .build(self.kit())
                .w_full()
                .label(format!("{label}{}", if on { ", chosen" } else { "" }))
                .key(self.el_key(&format!("{inst}#{}#{}", q.name, ch.value))),
            );
        }
        if q.freeform {
            // The draft belongs to the question as the user saw it: once the agent rewrites
            // the question, the box starts empty rather than carrying words typed for another.
            let tkey: InstanceKey = self.typed_key(inst, q, scope);
            let typed = match current {
                Value::String(s) if !q.choices.iter().any(|c| &c.value == s) => s.clone(),
                _ => String::new(),
            };
            let edit = self
                .ui
                .texts
                .get(&tkey)
                .map(|d| d.state.clone())
                .unwrap_or_else(|| TextEdit::new(typed.clone()));
            let (k1, k2) = (tkey.clone(), tkey.clone());
            let name = q.name.clone();
            let w = write.clone();
            let placeholder = if q.choices.is_empty() {
                "Your answer"
            } else {
                "Or type your own"
            };
            c = c.child(
                TextInput::new(&edit)
                    .placeholder(placeholder)
                    .label(placeholder)
                    .width(None)
                    .on_edit(edit_lens(move |s: &mut S| {
                        &mut lens(s)
                            .texts
                            .entry(k1.clone())
                            .or_insert_with(|| Draft {
                                state: TextEdit::new(typed.clone()),
                                target: None,
                            })
                            .state
                    }))
                    .on_change(move |s: &mut S, _: &mut rune::Tx| {
                        let t = lens(s).texts.get(&k2).map(|d| d.state.text.clone());
                        if let Some(t) = t {
                            // Kept exactly as typed, so what's sent is what the box shows.
                            let v = if t.trim().is_empty() {
                                Value::Null
                            } else {
                                Value::String(t)
                            };
                            w(s, &name, v);
                        }
                    })
                    .build(self.kit())
                    .key(self.el_key(&format!("{inst}#text#{}", q.name))),
            );
            if edit.text.chars().count() > crate::kit::MAX_LONG_TEXT {
                c = c.child(self.caption(format!(
                    "Keep this under {} characters to send it.",
                    crate::kit::MAX_LONG_TEXT
                )));
            }
        }
        c
    }
}
