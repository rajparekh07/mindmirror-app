//! The kit's agent and conversation parts: Message, Marker, Trace, Attachment and Questionnaire.
//!
//! They let an agent show a conversation it's quoting, what it's doing, the files it means and
//! a short guided set of questions, all inside its own card. None of them looks like mindmirror's
//! own asks for permission: a Message is always drawn as part of the agent's card.

use serde_json::Value;

use super::super::{IconName, child, event_action};
use super::data::{opt_short, plain, short_string};
use super::{KitKind, opt_icon};
use crate::component::ChoiceOption;
use crate::error::Cx;
use crate::read::{Obj, short};
use crate::value::{Action, DynString, DynValue, dyn_string, dyn_value};

/// Most steps in a Trace.
pub const MAX_TRACE_STEPS: usize = 50;
/// Most questions in a Questionnaire.
pub const MAX_QUESTIONS: usize = 20;
/// Most choices one question offers.
pub const MAX_CHOICES: usize = 12;
/// Longest text in a Message, a step's detail or a question's description.
pub const MAX_LONG_TEXT: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Who wrote it, shown over the bubble.
    pub from: Option<DynString>,
    pub align: Side,
    /// The words in the bubble; or `child`, a component drawn in it.
    pub text: Option<DynString>,
    pub child: Option<String>,
    /// When, shown under the bubble, like "09:41".
    pub time: Option<DynString>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerVariant {
    Plain,
    Border,
    Separator,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub text: DynString,
    pub icon: Option<IconName>,
    pub variant: MarkerVariant,
    /// Still going: draws a spinner and is announced as a status.
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Done,
    Running,
    Pending,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraceStep {
    pub title: DynString,
    pub description: Option<DynString>,
    pub status: StepStatus,
    pub icon: Option<IconName>,
    /// More about the step, shown when the user opens it.
    pub detail: Option<DynString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub label: Option<DynString>,
    pub steps: Vec<TraceStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    File,
    Image,
    Pdf,
    Sheet,
    Code,
    Audio,
    Video,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub name: DynString,
    pub kind: FileKind,
    /// Its size as the agent says it, like "2.4 MB".
    pub size: Option<DynString>,
    /// Pressing it sends this event with the file's name.
    pub action: Option<Action>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    /// The key its answer is written under.
    pub name: String,
    pub prompt: DynString,
    pub description: Option<DynString>,
    pub choices: Vec<ChoiceOption>,
    pub multiple: bool,
    pub required: bool,
    /// The user may type an answer of their own (the only way, with no choices).
    pub freeform: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Questionnaire {
    pub questions: Vec<Question>,
    /// Where the answers go: an object keyed by question name, or a binding to one.
    pub value: DynValue,
    /// Sent with the answers when the user presses Submit.
    pub action: Action,
    pub submit_label: Option<DynString>,
}

fn long_string(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<Option<DynString>> {
    let Some(v) = o.get(key) else {
        return Some(None);
    };
    let s = dyn_string(cx, &o.at(key), key, v)?;
    if let DynString::Literal(t) = &s
        && !long_ok(t)
    {
        cx.invalid(
            o.at(key),
            format!("\"{key}\" holds 1 to {MAX_LONG_TEXT} characters with nothing hidden."),
        );
        return None;
    }
    Some(Some(s))
}

/// Text for a bubble or a detail: up to [`MAX_LONG_TEXT`] characters, line breaks allowed,
/// nothing hidden.
pub fn long_ok(t: &str) -> bool {
    !t.trim().is_empty()
        && t.chars().count() <= MAX_LONG_TEXT
        && !t
            .chars()
            .any(|c| c != '\n' && c != '\t' && crate::value::hides_text(c))
}

/// Whether a sender's name claims to be mindmirror, however it's spaced or cased.
pub fn names_mindmirror(name: &str) -> bool {
    let squashed: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    squashed.contains("mindmirror")
}

fn steps(cx: &mut Cx, o: &mut Obj) -> Option<Vec<TraceStep>> {
    let at = o.at("steps");
    let v = o.require(cx, "steps")?;
    let Value::Array(a) = v else {
        cx.invalid(at, format!("\"steps\" is a list; got {}.", short(v)));
        return None;
    };
    if a.is_empty() || a.len() > MAX_TRACE_STEPS {
        cx.invalid(
            at,
            format!(
                "A Trace holds 1 to {MAX_TRACE_STEPS} steps; this has {}.",
                a.len()
            ),
        );
        return None;
    }
    let mut out = Vec::with_capacity(a.len());
    let mut ok = true;
    for (i, sv) in a.iter().enumerate() {
        let path = format!("{at}/{i}");
        let Some(mut so) = Obj::new(cx, &path, sv, "A step") else {
            ok = false;
            continue;
        };
        let title = short_string(cx, &mut so, "title", true);
        let description = opt_short(cx, &mut so, "description");
        let status = match so.choice(
            cx,
            "status",
            &["done", "running", "pending", "error"],
            "done",
        ) {
            "running" => StepStatus::Running,
            "pending" => StepStatus::Pending,
            "error" => StepStatus::Error,
            _ => StepStatus::Done,
        };
        let icon = opt_icon(cx, &mut so, "icon");
        let detail = long_string(cx, &mut so, "detail");
        so.finish(cx);
        match (title, description, icon, detail) {
            (Some(title), Some(description), Some(icon), Some(detail)) => out.push(TraceStep {
                title,
                description,
                status,
                icon,
                detail,
            }),
            _ => ok = false,
        }
    }
    ok.then_some(out)
}

fn questions(cx: &mut Cx, o: &mut Obj) -> Option<Vec<Question>> {
    let at = o.at("questions");
    let v = o.require(cx, "questions")?;
    let Value::Array(a) = v else {
        cx.invalid(at, format!("\"questions\" is a list; got {}.", short(v)));
        return None;
    };
    if a.is_empty() || a.len() > MAX_QUESTIONS {
        cx.invalid(
            at,
            format!(
                "A Questionnaire asks 1 to {MAX_QUESTIONS} questions; this has {}.",
                a.len()
            ),
        );
        return None;
    }
    let mut out: Vec<Question> = Vec::with_capacity(a.len());
    let mut ok = true;
    for (i, qv) in a.iter().enumerate() {
        let path = format!("{at}/{i}");
        let Some(mut qo) = Obj::new(cx, &path, qv, "A question") else {
            ok = false;
            continue;
        };
        let name = match qo.require(cx, "name") {
            Some(Value::String(s))
                if plain(s)
                    && s.chars().count() <= 64
                    && s.chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-') =>
            {
                Some(s.clone())
            }
            Some(other) => {
                cx.invalid(
                    qo.at("name"),
                    format!(
                        "A question's \"name\" is up to 64 letters, digits, - or _; got {}.",
                        short(other)
                    ),
                );
                None
            }
            None => None,
        };
        let prompt = short_string(cx, &mut qo, "prompt", true);
        let description = long_string(cx, &mut qo, "description");
        let choices = match qo.get("choices") {
            None => Some(Vec::new()),
            Some(cv) => {
                let cat = qo.at("choices");
                match crate::component::basic::choice_options(cx, &cat, cv) {
                    Some(c) if c.len() <= MAX_CHOICES => Some(c),
                    Some(c) => {
                        cx.invalid(
                            cat,
                            format!(
                                "A question offers at most {MAX_CHOICES} choices; this has {}.",
                                c.len()
                            ),
                        );
                        None
                    }
                    None => None,
                }
            }
        };
        let multiple = qo.boolean(cx, "multiple").unwrap_or(false);
        let required = qo.boolean(cx, "required").unwrap_or(false);
        let freeform = qo.boolean(cx, "freeform").unwrap_or(false);
        qo.finish(cx);
        let (Some(name), Some(prompt), Some(description), Some(choices)) =
            (name, prompt, description, choices)
        else {
            ok = false;
            continue;
        };
        if choices.is_empty() && !freeform {
            cx.invalid(
                path.clone(),
                "A question needs \"choices\", or \"freeform\": true for a typed answer.",
            );
            ok = false;
            continue;
        }
        if multiple && (choices.is_empty() || freeform) {
            cx.invalid(
                path.clone(),
                "\"multiple\" picks from \"choices\" and takes no typed answer.",
            );
            ok = false;
            continue;
        }
        if out.iter().any(|q| q.name == name) {
            cx.invalid(path.clone(), format!("Two questions are named \"{name}\"."));
            ok = false;
            continue;
        }
        let mut seen = std::collections::HashSet::new();
        if let Some(d) = choices.iter().find(|c| !seen.insert(c.value.as_str())) {
            cx.invalid(
                path.clone(),
                format!("Two choices have the value \"{}\".", d.value),
            );
            ok = false;
            continue;
        }
        out.push(Question {
            name,
            prompt,
            description,
            choices,
            multiple,
            required,
            freeform,
        });
    }
    ok.then_some(out)
}

pub(super) fn parse(cx: &mut Cx, o: &mut Obj, name: &str) -> Option<KitKind> {
    Some(match name {
        "Message" => {
            let from = opt_short(cx, o, "from");
            let align = match o.choice(cx, "align", &["start", "end"], "start") {
                "end" => Side::End,
                _ => Side::Start,
            };
            let text = long_string(cx, o, "text");
            let ch = if o.get("child").is_some() {
                child(cx, o, "child").map(Some)
            } else {
                Some(None)
            };
            let time = opt_short(cx, o, "time");
            let (from, text, ch, time) = (from?, text?, ch?, time?);
            // A quoted message can't say it comes from mindmirror itself.
            if let Some(DynString::Literal(f)) = &from
                && names_mindmirror(f)
            {
                cx.invalid(
                    o.at("from"),
                    "A Message can't be from mindmirror; it's always shown as yours.",
                );
                return None;
            }
            if text.is_some() == ch.is_some() {
                cx.invalid(
                    o.at("text"),
                    "A Message holds either \"text\" or a \"child\" component.",
                );
                return None;
            }
            KitKind::Message(Message {
                from,
                align,
                text,
                child: ch,
                time,
            })
        }
        "Marker" => {
            let text = short_string(cx, o, "text", true);
            let icon = opt_icon(cx, o, "icon");
            let variant = match o.choice(cx, "variant", &["plain", "border", "separator"], "plain")
            {
                "border" => MarkerVariant::Border,
                "separator" => MarkerVariant::Separator,
                _ => MarkerVariant::Plain,
            };
            let busy = o.boolean(cx, "busy").unwrap_or(false);
            KitKind::Marker(Marker {
                text: text?,
                icon: icon?,
                variant,
                busy,
            })
        }
        "Trace" => {
            let label = opt_short(cx, o, "label");
            let steps = steps(cx, o);
            KitKind::Trace(Trace {
                label: label?,
                steps: steps?,
            })
        }
        "Attachment" => {
            let name = short_string(cx, o, "name", true);
            let kind = match o.choice(
                cx,
                "kind",
                &["file", "image", "pdf", "sheet", "code", "audio", "video"],
                "file",
            ) {
                "image" => FileKind::Image,
                "pdf" => FileKind::Pdf,
                "sheet" => FileKind::Sheet,
                "code" => FileKind::Code,
                "audio" => FileKind::Audio,
                "video" => FileKind::Video,
                _ => FileKind::File,
            };
            let size = opt_short(cx, o, "size");
            let act = event_action(
                cx,
                o,
                "action",
                false,
                format_args!("An Attachment's \"action\" must be an event."),
            );
            KitKind::Attachment(Attachment {
                name: name?,
                kind,
                size: size?,
                action: act?,
            })
        }
        "Questionnaire" => {
            let qs = questions(cx, o);
            let value = o
                .require(cx, "value")
                .and_then(|v| dyn_value(cx, &o.at("value"), "value", v));
            let act = event_action(
                cx,
                o,
                "action",
                true,
                format_args!("A Questionnaire's \"action\" must be an event."),
            );
            let submit_label = opt_short(cx, o, "submitLabel");
            let (qs, value, act) = (qs?, value?, act?);
            if let DynValue::Literal(v) = &value
                && !v.is_object()
            {
                cx.invalid(
                    o.at("value"),
                    format!(
                        "A Questionnaire's \"value\" is an object of answers, often {{}}; got {}.",
                        short(v)
                    ),
                );
                return None;
            }
            KitKind::Questionnaire(Questionnaire {
                questions: qs,
                value,
                action: act?,
                submit_label: submit_label?,
            })
        }
        _ => return None,
    })
}
