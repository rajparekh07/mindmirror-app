//! The settings pages about agents: the lists on the first page (the agents there are, and the
//! ones to add) and the parts the pages share. [`agent`] is an agent's own page and [`custom`] the
//! page that adds a custom one.

use std::borrow::Cow;
use std::time::Duration;

use mm_settings::Agent;
use rune::{Color, El, Icon, Tx, col, icon, row, text};

use super::agents::{Health, install_hint};
use super::check::{Found, SignIn, Step};
use super::fields::{self, Whose, face};
use super::icons;
use super::known_start::{Completed, completed};
use super::launch::preset_of;
use super::view::{
    BODY, BUTTON, HEADING, SMALL, TITLE, button, button_in, danger, group, hairline, section,
};
use super::wording::{describe, shown_name};
use crate::State;
use crate::agent_picker::{self, Style};
use crate::desktop::words;
use crate::faces::Face;
use crate::shell::Chrome;
use rune::color::oklch;

mod agent;
mod custom;
mod trouble;

pub use agent::agent_page;
pub use custom::custom_page;
use trouble::trouble;

/// The colours a status can have. The words and the icon say the same.
struct Tones {
    good: Color,
    ask: Color,
    bad: Color,
}

impl Tones {
    fn new(dark: bool) -> Tones {
        let (good, ask) = if dark {
            (oklch(0.78, 0.14, 150.0), oklch(0.8, 0.13, 80.0))
        } else {
            (oklch(0.5, 0.13, 150.0), oklch(0.5, 0.11, 75.0))
        };
        Tones {
            good,
            ask,
            bad: danger(dark),
        }
    }
}

/// How an agent is doing, in an icon and a few words.
struct Status {
    icon: &'static Icon,
    tint: Color,
    /// The words are in the icon's colour: something needs the user.
    loud: bool,
    words: Cow<'static, str>,
}

fn status(health: &Health, c: &Chrome, dark: bool) -> Status {
    let t = Tones::new(dark);
    let (icon, tint, loud, words) = match health {
        Health::Broken(_) => (&icons::ATTENTION, t.ask, true, "Needs a start command"),
        Health::Incomplete(_) => (
            &icons::ATTENTION,
            t.ask,
            true,
            "Start command isn't complete",
        ),
        Health::Unknown { before: true } => (&icons::READY, c.secondary, false, "Worked last time"),
        Health::Unknown { before: false } => {
            (&icons::UNKNOWN, c.secondary, false, "Not tested yet")
        }
        Health::Found(found) => match found {
            Found::Checking => (&icons::UNKNOWN, c.secondary, false, "Starting…"),
            Found::Asking => (
                &icons::UNKNOWN,
                c.secondary,
                false,
                "Waiting for its answer…",
            ),
            Found::Ready { .. } => (&icons::READY, t.good, false, "Ready"),
            Found::SignIn(s) if s.running => (&icons::ATTENTION, t.ask, true, "Signing in…"),
            Found::SignIn(_) => (&icons::ATTENTION, t.ask, true, "Needs you to sign in"),
            Found::Missing { .. } => (&icons::FAILED, t.bad, true, "Not installed"),
            Found::Failed { step, .. } => {
                let words = match step {
                    Step::Start => "Didn't start",
                    Step::Session => "Couldn't get ready",
                    Step::Answer => "Didn't answer",
                    Step::Time => "Didn't answer in time",
                    Step::Usage => "Out of usage",
                };
                (&icons::FAILED, t.bad, true, words)
            }
        },
    };
    let words = match health {
        Health::Found(Found::Ready {
            answered: Some(took),
            ..
        }) => format!("Answered in {}", seconds(*took)).into(),
        _ => words.into(),
    };
    Status {
        icon,
        tint,
        loud,
        words,
    }
}

/// "0.8 s", "12 s".
fn seconds(took: Duration) -> String {
    // Rounded first, so 9.96 is "10 s".
    let tenths = (took.as_secs_f64() * 10.0).round().max(1.0);
    if tenths < 100.0 {
        format!("{:.1} s", tenths / 10.0)
    } else {
        format!("{:.0} s", took.as_secs_f64())
    }
}

/// Test, wherever it stands: the same words and the same hint. `next`: it's the thing to do now.
fn test_button(c: &Chrome, key: &str, next: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let button = if next {
        primary(c, key, "Test", f)
    } else {
        button(c, key, "Test", f)
    };
    button.help(TEST_HINT)
}

const TEST_HINT: &str = "Test: asks the agent for a one-word answer. It uses a little of your plan \
                         with it.";

/// The status as a line: its icon, its words, then `more` in grey.
fn status_line(st: &Status, more: Option<String>, c: &Chrome) -> El {
    let mut out = row()
        .key("status")
        .role("status")
        .gap(5.0)
        .center_y()
        .min_w(0.0)
        .child(icon(st.icon, 14.0).color(st.tint).a11y_hidden())
        .child(text(st.words.clone()).font(SMALL).color(if st.loud {
            st.tint
        } else {
            c.secondary
        }));
    if let Some(more) = more {
        out = out.child(
            text(format!("·  {more}"))
                .key("more")
                .font(SMALL)
                .color(c.secondary)
                .truncate()
                .min_w(0.0),
        );
    }
    out
}

fn tile(c: &Chrome, size: f32, child: El) -> El {
    row()
        .w(size)
        .h(size)
        .min_w(size)
        .center()
        .radius(8.0)
        .fill(c.field)
        .a11y_hidden()
        .child(child)
}

/// An agent's picture: its logo or its emoji.
fn picture(c: &Chrome, dark: bool, face: &Face, size: f32) -> El {
    tile(c, size, face.picture((size * 0.625).round(), dark))
}

/// A button filled with the text's colour: the one thing to do next.
fn primary(c: &Chrome, key: &str, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .px(12.0)
        .py(4.0)
        .radius(6.0)
        .fill(c.text)
        .border(1.0, c.text)
        .on_press(move |s: &mut State, tx: &mut Tx| f(s, tx))
        .child(text(label.to_owned()).font(BUTTON).color(c.page))
}

/// A button that can't be pressed yet.
fn unavailable(c: &Chrome, key: &str, label: &str) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .disabled(true)
        .px(12.0)
        .py(4.0)
        .radius(6.0)
        .fill(c.field)
        .border(1.0, c.separator)
        .child(text(label.to_owned()).font(BUTTON).color(c.secondary))
}

/// A row of a list of agents: a tile, a name with a line under it, and `end` before the chevron.
fn agent_line(c: &Chrome, key: String, tile: El, name: &str, under: El, end: Option<El>) -> El {
    let mut out = row()
        .key(key)
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .press_on_return()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(12.0)
        .radius(7.0)
        .center_y()
        .hover(c.hover)
        .press(c.press)
        .child(tile)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(name.to_owned())
                        .key("name")
                        .font(TITLE)
                        .color(c.text)
                        .truncate(),
                )
                .child(under),
        );
    if let Some(end) = end {
        out = out.child(end);
    }
    out.child(icon(&icons::FORWARD, 14.0).color(c.secondary).a11y_hidden())
}

fn listed(c: &Chrome, key: &'static str, label: &'static str, rows: Vec<El>) -> El {
    let mut list = group(c).key(key).role("group").label(label).padding(4.0);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            list = list.child(row().w_full().pl(54.0).pr(10.0).py(2.0).child(hairline(c)));
        }
        list = list.child(r);
    }
    list
}

/// The model and effort the user chose for `agent`: "Opus, High effort".
fn picks(s: &State, agent: &str) -> Option<String> {
    let chosen: Vec<String> = agent_picker::choices(s, agent, None)
        .iter()
        .filter(|p| p.picked.is_some() && !p.unavailable())
        .map(|p| match p.kind {
            mm_acp::OptionKind::Effort => format!("{} effort", p.label()),
            _ => p.label(),
        })
        .collect();
    (!chosen.is_empty()).then(|| chosen.join(", "))
}

/// The first page's two lists.
pub fn lists(s: &State, c: &Chrome, dark: bool) -> El {
    let settings = s.prefs.settings();
    let default = settings.default_agent().map(|a| a.id.as_str());
    let mut mine = Vec::new();
    for a in &settings.agents {
        let health = s.prefs.health(a);
        let id = a.id.clone();
        let end = if default == Some(id.as_str()) {
            Some(
                text("Default")
                    .key("default")
                    .font(SMALL)
                    .color(c.secondary),
            )
        } else {
            None
        };
        let end = match &health {
            Health::Found(Found::SignIn(si)) if !si.running => {
                let id = id.clone();
                let act = button(c, "sign-in", "Sign In…", move |s, tx| {
                    s.show_agent(&id);
                    tx.focus("settings-back", false);
                });
                Some(match end {
                    Some(d) => row().gap(10.0).center_y().child(d).child(act),
                    None => act,
                })
            }
            _ => end,
        };
        let name = shown_name(a.display_name());
        let under = status_line(&status(&health, c, dark), picks(s, &id), c);
        mine.push(
            agent_line(
                c,
                format!("agent-{id}"),
                picture(c, dark, &face(a), 32.0),
                &name,
                under,
                end,
            )
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.show_agent(&id);
                tx.focus("settings-back", false);
            }),
        );
    }
    let mut add = Vec::new();
    for p in mm_settings::PRESETS {
        if settings.agent(p.id).is_some() {
            continue;
        }
        let id = p.id;
        add.push(
            agent_line(
                c,
                format!("add-{id}"),
                picture(c, dark, &face(&p.agent()), 32.0),
                p.name,
                text(p.about).font(SMALL).color(c.secondary).truncate(),
                None,
            )
            .label(format!("Add {}", p.name))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.add_ready_made(id);
                tx.focus("settings-back", false);
            }),
        );
    }
    add.push(
        agent_line(
            c,
            "add-custom".into(),
            tile(c, 32.0, icon(&icons::PLUS, 16.0).color(c.text)),
            "Custom Agent",
            text("Any program that speaks ACP, including one you wrote")
                .font(SMALL)
                .color(c.secondary)
                .truncate(),
            None,
        )
        .label("Add a custom agent")
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.start_custom_agent();
            tx.focus("agent-command/input", false);
        }),
    );
    let mut out = col().key("agents-section").w_full().gap(28.0);
    if !mine.is_empty() {
        out = out.child(
            col()
                .w_full()
                .gap(10.0)
                .child(section(
                    "Your agents",
                    &words("⌘Return in a note asks the default agent. Type @ to ask another one."),
                    c,
                ))
                .child(listed(c, "agents", "Your agents", mine)),
        );
    }
    let caption = if settings.agents.is_empty() {
        "You need one to ask anything in a note. mindmirror sets it up, then checks that it starts."
    } else {
        "mindmirror sets it up, then checks that it starts."
    };
    out.child(
        col()
            .w_full()
            .gap(10.0)
            .child(section("Add an agent", caption, c))
            .child(listed(c, "add-agents", "Add an agent", add)),
    )
}

/// A row in a card: a label, a line under it that says what it does, and a control.
fn line(c: &Chrome, key: &str, label: &str, under: Option<El>, control: El) -> El {
    let mut words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(label.to_owned()).font(BODY).color(c.text));
    if let Some(under) = under {
        words = words.child(under);
    }
    row()
        .key(key.to_owned())
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(16.0)
        .center_y()
        .child(words)
        .child(control)
}

fn small(c: &Chrome, key: &'static str, says: impl Into<String>) -> El {
    text(says.into())
        .key(key)
        .font(SMALL)
        .color(c.secondary)
        .wrap()
}

fn rule(c: &Chrome) -> El {
    row().w_full().px(14.0).child(hairline(c))
}
