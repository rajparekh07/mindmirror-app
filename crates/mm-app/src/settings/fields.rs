//! The fields that say how an agent starts: its start command (one line, as in Terminal), its
//! name and its environment variables. An agent's page and the Custom Agent page share them.

use std::collections::BTreeMap;

use mm_settings::{Agent, words};
use rune::{El, TextEdit, Tx, col, icon, row, text, text_input};

use super::icons;
use super::known_start::completed;
use super::view::{BODY, LABEL, LABEL_W, SMALL, button, danger, group};
use super::wording::shown_name;
use crate::State;
use crate::desktop;
use crate::faces::{DEFAULT_EMOJI, EMOJI, Face, emoji_in};
use crate::logos;
use crate::shell::Chrome;

/// How agent `a` shows: a ready-made one by its logo; any other by the emoji picked for it, else
/// the logo of the agent it runs or is named after, else [`DEFAULT_EMOJI`].
pub(super) fn face(a: &Agent) -> Face {
    let picked = a.emoji.as_deref().and_then(emoji_in);
    let (logo, emoji) = match (logos::ready_made(&a.id), picked) {
        (Some(logo), _) => (Some(logo), None),
        (None, Some(emoji)) => (None, Some(emoji)),
        (None, None) => match logos::of(a) {
            Some(logo) => (Some(logo), None),
            None => (None, Some(DEFAULT_EMOJI)),
        },
    };
    Face {
        logo,
        emoji: emoji.map(str::to_owned),
        name: shown_name(a.display_name()),
    }
}

/// What's typed in the fields.
#[derive(Default)]
pub struct Fields {
    pub name: TextEdit,
    /// The emoji picked for an agent the user added; empty for its logo, or until one is picked.
    pub emoji: String,
    /// The box for an emoji that isn't one of those offered.
    pub other_emoji: TextEdit,
    /// The program and its arguments, as one line.
    pub command: TextEdit,
    /// Variables, a name and a value each.
    pub env: Vec<(TextEdit, TextEdit)>,
    pub command_error: Option<String>,
    pub env_error: Option<String>,
}

impl Fields {
    pub fn of(a: &Agent) -> Fields {
        Fields {
            name: TextEdit::new(a.name.clone()),
            emoji: a.emoji.clone().unwrap_or_default(),
            other_emoji: TextEdit::new(match face(a).emoji {
                Some(e) if !EMOJI.contains(&e.as_str()) => e,
                _ => String::new(),
            }),
            command: TextEdit::new(a.command_line()),
            env: a
                .env
                .iter()
                .map(|(k, v)| (TextEdit::new(k.clone()), TextEdit::new(v.clone())))
                .collect(),
            command_error: None,
            env_error: None,
        }
    }

    /// Writes the fields into `a`. One that doesn't read (an open quote, a variable's name with a
    /// space) leaves `a` with the last value that did, and says why. Returns whether `a` or what
    /// is said about it changed.
    pub fn write(&mut self, a: &mut Agent) -> bool {
        let before = a.clone();
        let errors = (self.command_error.take(), self.env_error.take());
        a.name = self.name.text.trim().to_owned();
        if let Some(typed) = emoji_in(&self.other_emoji.text).map(str::to_owned) {
            // Just the emoji, whatever was typed around it.
            if self.other_emoji.text != typed {
                self.other_emoji = TextEdit::new(typed.clone());
                self.other_emoji.focused = true;
            }
            self.emoji = typed;
        }
        if logos::ready_made(&a.id).is_none() {
            a.emoji = (!self.emoji.is_empty()).then(|| self.emoji.clone());
        }
        let mut env = BTreeMap::new();
        for (name, value) in &self.env {
            let name = name.text.trim();
            if name.is_empty() {
                if !value.text.is_empty() && self.env_error.is_none() {
                    self.env_error = Some("A variable has a value but no name.".into());
                }
                continue;
            }
            if value.text.contains('\0') {
                self.env_error = Some(format!(
                    "The value of “{name}” has a character that can't be used."
                ));
                continue;
            }
            if !words::valid_variable(name) {
                self.env_error = Some(format!(
                    "“{name}” can't be a variable's name. Use letters, digits and _, and start \
                     with a letter."
                ));
                continue;
            }
            env.insert(name.to_owned(), value.text.clone());
        }
        match words::split_command(&self.command.text) {
            Ok(line) => {
                a.command = line.command;
                a.args = line.args;
                // KEY=value typed before the program, as in Terminal.
                env.extend(line.env);
            }
            Err(e) => self.command_error = Some(format!("The start command can't be read: {e}.")),
        }
        if self.env_error.is_none() && self.command_error.is_none() {
            a.env = env;
        }
        *a != before || errors != (self.command_error.clone(), self.env_error.clone())
    }

    pub fn problem(&self) -> bool {
        self.command_error.is_some() || self.env_error.is_some()
    }
}

/// Which fields a card edits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// The agent whose page is open.
    Selected,
    /// The custom agent being added.
    Draft,
}

impl Whose {
    fn of(self, s: &State) -> &Fields {
        match self {
            Whose::Selected => &s.prefs.fields,
            Whose::Draft => &s.prefs.draft,
        }
    }

    fn edit(self, s: &mut State) -> &mut Fields {
        match self {
            Whose::Selected => &mut s.prefs.fields,
            Whose::Draft => &mut s.prefs.draft,
        }
    }
}

fn labelled(c: &Chrome, label: &'static str, control: El) -> El {
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            text(label)
                .font(LABEL)
                .color(c.secondary)
                .w(LABEL_W)
                .a11y_hidden(),
        )
        .child(control)
}

/// A text box on the card's grey.
fn boxed(c: &Chrome, input: El) -> El {
    row()
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .px(8.0)
        .center_y()
        .radius(6.0)
        .fill(c.field)
        .child(input.key("input").grow(1.0).min_w(0.0).color(c.text))
}

fn hint(c: &Chrome, key: &'static str, words: &str) -> El {
    text(words.to_owned())
        .key(key)
        .font(SMALL)
        .color(c.secondary)
        .wrap()
        .pl(LABEL_W + 12.0)
}

/// The card with the fields. `problem` is what else is wrong with the agent, under them.
pub fn view(s: &State, c: &Chrome, dark: bool, whose: Whose, problem: Option<String>) -> El {
    let f = whose.of(s);
    // Return goes on to Test, and doesn't press it: a test uses some of the user's plan.
    let to_test = move |s: &mut State, tx: &mut Tx| match whose {
        Whose::Selected => tx.focus("test-agent", false),
        Whose::Draft => {
            s.prefs.complete_draft();
            tx.focus("test-custom", false);
        }
    };
    let needs = match whose {
        Whose::Selected => None,
        Whose::Draft => completed(&typed(f)),
    };
    let command_hint = match needs {
        Some(needs) => format!(
            "{} is started with “{}”, so that's filled in for you when you test or add it.",
            needs.name,
            needs.line()
        ),
        None => {
            desktop::words("The line you'd type in Terminal. Quote a part that has spaces in it.")
                .into_owned()
        }
    };
    let name_hint = match whose {
        Whose::Draft if f.name.text.trim().is_empty() => {
            "Leave it empty to use the name the agent gives."
        }
        _ => "What you type after @ to ask it.",
    };
    let mut card = group(c)
        .key("agent-fields")
        .role("group")
        .label("How it starts")
        .padding(14.0)
        .gap(6.0)
        .child(
            labelled(
                c,
                "Start command",
                boxed(
                    c,
                    text_input(&f.command, BODY)
                        .label("Start command")
                        .placeholder("my-agent --acp", c.secondary)
                        .on_edit(move |s: &mut State| &mut whose.edit(s).command)
                        .on_submit(to_test),
                ),
            )
            .key("agent-command"),
        )
        .child(hint(c, "command-hint", &command_hint))
        .child(
            labelled(
                c,
                "Name",
                boxed(
                    c,
                    text_input(&f.name, BODY)
                        .label("Name")
                        .placeholder(
                            if whose == Whose::Draft {
                                "Optional"
                            } else {
                                "Untitled agent"
                            },
                            c.secondary,
                        )
                        .on_edit(move |s: &mut State| &mut whose.edit(s).name),
                ),
            )
            .key("agent-name")
            .pt(6.0),
        )
        .child(hint(c, "name-hint", name_hint));
    if let Some(choices) = emoji_choices(s, c, dark, whose) {
        card = card
            .child(labelled(c, choices_label(s, whose), choices.grow(1.0)).pt(6.0))
            .child(hint(
                c,
                "emoji-hint",
                "Stands for it in your notes. Type any other in the box.",
            ));
    }
    let mut card = card.child(environment(c, f, whose).pt(6.0)).child(hint(
        c,
        "env-hint",
        &desktop::words(
            "For keys or settings it reads when it starts. They're saved unencrypted in \
             mindmirror's settings file on this Mac.",
        ),
    ));
    let red = danger(dark);
    let problems = [f.command_error.clone(), f.env_error.clone(), problem];
    for (i, msg) in problems.into_iter().flatten().enumerate() {
        card = card.child(
            text(msg)
                .key(format!("agent-problem-{i}"))
                .role("status")
                .font(SMALL)
                .color(red)
                .wrap()
                .pl(LABEL_W + 12.0),
        );
    }
    card
}

/// The logo of the agent the fields start, if it's one people know.
fn known_logo(s: &State, whose: Whose) -> Option<&'static str> {
    if whose == Whose::Selected {
        return logos::of(s.prefs.settings().agent(s.prefs.selected.as_deref()?)?);
    }
    let a = typed(whose.of(s));
    // `cursor` is about to be `cursor-agent acp`.
    match completed(&a) {
        Some(c) => logos::of(&Agent::new("", "", c.command).args(c.args)),
        None => logos::of(&a),
    }
}

/// The agent the fields start, as far as they can be read.
fn typed(f: &Fields) -> Agent {
    let line = words::split_command(&f.command.text).unwrap_or_default();
    Agent::new("", f.name.text.trim(), line.command).args(line.args)
}

/// What [`emoji_choices`] offers.
pub(super) fn choices_label(s: &State, whose: Whose) -> &'static str {
    match known_logo(s, whose) {
        Some(_) => "Logo or emoji",
        None => "Emoji",
    }
}

/// How the agent can show: its logo, when it's one people know, the emoji to pick from, and a
/// box for any other. `None` for a ready-made agent, which shows its logo.
pub(super) fn emoji_choices(s: &State, c: &Chrome, dark: bool, whose: Whose) -> Option<El> {
    if whose == Whose::Selected && logos::ready_made(s.prefs.selected.as_deref()?).is_some() {
        return None;
    }
    let logo = known_logo(s, whose);
    let default = match whose {
        Whose::Draft => s.prefs.free_emoji(),
        Whose::Selected => DEFAULT_EMOJI,
    };
    // The emoji it shows as now; none when that's the logo.
    let chosen = emoji_in(&whose.of(s).emoji).or(logo.is_none().then_some(default));
    let mut all = row()
        .key("agent-emoji")
        .role("listbox")
        .label(choices_label(s, whose))
        .gap(2.0)
        .center_y();
    let own = logo.map(|_| ("logo".to_owned(), None));
    let emoji = EMOJI.into_iter().enumerate();
    let emoji = emoji.map(|(i, e)| (format!("emoji-{i}"), Some(e)));
    for (key, e) in own.into_iter().chain(emoji) {
        let on = e == chosen;
        let face = Face {
            logo,
            emoji: e.map(str::to_owned),
            ..Face::default()
        };
        let mut one = row()
            .key(key)
            .role("option")
            .label(e.unwrap_or("Its logo"))
            .a11y_selected(on)
            .focusable(true)
            .press_on_return()
            .w(28.0)
            .h(28.0)
            .center()
            .radius(6.0)
            .hover(c.hover)
            .press(c.press)
            .on_press(move |s: &mut State, _: &mut Tx| {
                let f = whose.edit(s);
                f.emoji = e.unwrap_or_default().to_owned();
                f.other_emoji = TextEdit::default();
            })
            .child(face.picture(18.0, dark));
        if on {
            one = one.fill(c.field).border(1.5, c.secondary);
        }
        all = all.child(one);
    }
    let other = boxed(
        c,
        text_input(&whose.of(s).other_emoji, BODY)
            .label("Another emoji")
            .placeholder("Other", c.secondary)
            .on_edit(move |s: &mut State| &mut whose.edit(s).other_emoji),
    )
    .key("other-emoji");
    let both = row().min_w(0.0).gap(6.0).center_y();
    Some(both.child(all).child(other))
}

fn environment(c: &Chrome, f: &Fields, whose: Whose) -> El {
    let mut rows = col().key("agent-env").grow(1.0).min_w(0.0).gap(6.0);
    for (i, (name, value)) in f.env.iter().enumerate() {
        rows = rows.child(
            row()
                .key(format!("var-{i}"))
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    boxed(
                        c,
                        text_input(name, BODY)
                            .label("Variable name")
                            .placeholder("API_KEY", c.secondary)
                            .on_edit_opt(move |s: &mut State| {
                                whose.edit(s).env.get_mut(i).map(|v| &mut v.0)
                            }),
                    )
                    .key("name"),
                )
                .child(
                    boxed(
                        c,
                        text_input(value, BODY)
                            .label("Variable value")
                            .placeholder("Value", c.secondary)
                            .on_edit_opt(move |s: &mut State| {
                                whose.edit(s).env.get_mut(i).map(|v| &mut v.1)
                            }),
                    )
                    .key("value"),
                )
                .child(
                    row()
                        .key("remove")
                        .role("button")
                        .label("Remove Variable")
                        .focusable(true)
                        .press_on_return()
                        .w(24.0)
                        .h(24.0)
                        .center()
                        .radius(6.0)
                        .hover(c.hover)
                        .press(c.press)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            let env = &mut whose.edit(s).env;
                            if i < env.len() {
                                env.remove(i);
                            }
                        })
                        .child(icon(&icons::CROSS, 12.0).color(c.secondary).a11y_hidden()),
                ),
        );
    }
    let add = row().child(button(c, "add-variable", "Add Variable", move |s, tx| {
        let env = &mut whose.edit(s).env;
        env.push(Default::default());
        let last = env.len() - 1;
        tx.focus(format!("var-{last}/name/input"), false);
    }));
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(
            text("Environment")
                .font(LABEL)
                .color(c.secondary)
                .w(LABEL_W)
                .pt(5.0)
                .a11y_hidden(),
        )
        .child(rows.child(add))
}
