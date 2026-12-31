//! What went wrong with an agent and what to do about it, and the ways to sign in to one: on its
//! own page, and on the page that adds a custom one.

use super::*;

/// What's wrong and what to do about it. `None` when there's nothing to say.
pub(super) fn trouble(
    s: &State,
    c: &Chrome,
    dark: bool,
    a: &Agent,
    name: &str,
    health: &Health,
    whose: Whose,
) -> Option<El> {
    let out = col().key("trouble").w_full().gap(10.0);
    let says = |what: String| {
        text(what)
            .key("trouble-what")
            .role("status")
            .font(BODY)
            .color(c.text)
            .wrap()
    };
    match health {
        Health::Broken(why) => Some(out.child(says(why.clone()))),
        Health::Incomplete(needs) => Some(out.child(says(needed(needs))).child(complete(c, needs))),
        Health::Unknown { .. }
        | Health::Found(Found::Checking | Found::Asking | Found::Ready { .. }) => None,
        Health::Found(Found::SignIn(si)) => Some(sign_in(s, c, dark, a, name, si, whose)),
        Health::Found(Found::Missing { program }) if completed(a).is_some() => {
            let needs = completed(a)?;
            let what = format!("mindmirror couldn't find “{program}”. {}", needed(&needs));
            Some(out.child(says(what)).child(complete(c, &needs)))
        }
        Health::Found(Found::Missing { program }) => Some(
            out.child(says(format!("mindmirror couldn't find “{program}”.")))
                .child(small(
                    c,
                    "trouble-hint",
                    format!(
                        "{} {}",
                        install_hint(a, program),
                        words(
                            "mindmirror looked in your shell's PATH, Homebrew, nvm and \
                             ~/.local/bin."
                        )
                    ),
                )),
        ),
        Health::Found(Found::Failed { step, what, log }) => {
            // The likeliest reason by far: it was started as a terminal program.
            if let Some(needs) = completed(a) {
                let out = out
                    .child(says(what.clone()))
                    .child(small(c, "trouble-hint", needed(&needs)))
                    .child(complete(c, &needs));
                return Some(match log {
                    Some(log) => out.child(output(s, c, log)),
                    None => out,
                });
            }
            let next = match step {
                Step::Start => {
                    "Look for a mistake in the start command, or run it in Terminal to see more. \
                     Then test again."
                }
                Step::Session => {
                    "Run it once in Terminal to see if it needs something first, then test again."
                }
                Step::Answer => {
                    "Ask it something in Terminal to see if it answers there, then test again."
                }
                Step::Time => {
                    "Test again in a moment. If it keeps happening, run it in Terminal to see \
                     what it's waiting for."
                }
                Step::Usage if whose == Whose::Draft => {
                    "Wait until your plan's limit resets, then test again. You can add it now all \
                     the same."
                }
                Step::Usage => {
                    "Wait until your plan's limit resets, or pick another model below, then test \
                     again. You can also ask another agent with @."
                }
            };
            let mut out =
                out.child(says(what.clone()))
                    .child(small(c, "trouble-hint", words(next)));
            if let Some(log) = log {
                out = out.child(output(s, c, log));
            }
            Some(out)
        }
    }
}

fn needed(c: &Completed) -> String {
    format!(
        "{} answers here only when it's started with “{}”.",
        c.name,
        c.line()
    )
}

/// Gives a known agent the start command it needs.
fn complete(c: &Chrome, needs: &Completed) -> El {
    row().child(
        primary(c, "complete-start", "Fix Start Command", |s, tx| {
            s.complete_selected();
            tx.focus("test-agent", false);
        })
        .help(format!("Makes it {}", needs.line())),
    )
}

/// What the agent itself said, a press away, with Copy.
pub(super) fn output(s: &State, c: &Chrome, log: &str) -> El {
    let toggle = |label: &str, show: bool| {
        button(c, "agent-said", label, move |s: &mut State, _| {
            s.prefs.said = show
        })
    };
    if !s.prefs.said {
        return row().child(toggle("Show Its Message", true));
    }
    let copied = log.to_owned();
    col()
        .key("agent-output")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("The last thing it said")
                        .font(SMALL)
                        .color(c.secondary)
                        .grow(1.0),
                )
                .child(button(c, "copy-output", "Copy", move |_, tx| {
                    tx.copy(copied.clone())
                }))
                .child(toggle("Hide", false)),
        )
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(c.field)
                .child(
                    text(log.to_owned())
                        .key("agent-output-text")
                        .font(SMALL.family(rune::Family::Mono))
                        .color(c.text)
                        .wrap()
                        .min_w(0.0),
                ),
        )
}

pub(super) fn sign_in(
    s: &State,
    c: &Chrome,
    dark: bool,
    a: &Agent,
    name: &str,
    si: &SignIn,
    whose: Whose,
) -> El {
    let mut out = col().key("sign-in-ways").w_full().gap(10.0);
    if si.running {
        let id = a.id.clone();
        return out
            .child(
                text("Finish signing in where it opened, usually your browser. This page follows along.")
                    .key("trouble-what")
                    .role("status")
                    .font(BODY)
                    .color(c.text)
                    .wrap(),
            )
            .child(row().child(button(c, "stop-sign-in", "Stop", move |s, _| {
                match whose {
                    Whose::Selected => s.stop_check(&id),
                    Whose::Draft => s.stop_draft_check(),
                }
            })));
    }
    let how = if !si.methods.is_empty() {
        format!("Pick how you want to sign in. {name} does the rest, and this page follows along.")
    } else if let Some(p) = preset_of(a) {
        words(p.sign_in).into_owned()
    } else {
        words(
            "Sign in to it the way its maker says, often by running it once in Terminal, then \
             test again.",
        )
        .into_owned()
    };
    out = out.child(
        text(how)
            .key("trouble-what")
            .role("status")
            .font(BODY)
            .color(c.text)
            .wrap(),
    );
    if let Some(problem) = &si.problem {
        out = out.child(
            text(format!("That didn't work: {problem}"))
                .key("sign-in-problem")
                .role("status")
                .font(SMALL)
                .color(danger(dark))
                .wrap(),
        );
    }
    let said = si.said.as_ref().map(|said| output(s, c, said));
    if si.methods.is_empty() {
        return match said {
            Some(said) => out.child(said),
            None => out,
        };
    }
    let mut ways = row().flex_wrap().gap(8.0).items_center();
    for (i, m) in si.methods.iter().enumerate() {
        let (id, method) = (a.id.clone(), m.id.clone());
        let press = move |s: &mut State, _: &mut Tx| match whose {
            Whose::Selected => s.sign_in_agent(&id, &method),
            Whose::Draft => s.sign_in_draft(&method),
        };
        let label = shown_name(&m.name);
        let key = format!("sign-in-{i}");
        ways = ways.child(if i == 0 {
            primary(c, &key, &label, press)
        } else {
            button(c, key, &label, press)
        });
    }
    out = out.child(ways);
    match said {
        Some(said) => out.child(said),
        None => out,
    }
}
