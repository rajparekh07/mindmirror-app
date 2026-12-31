//! What went wrong with an agent and what to do about it, and the ways to sign in to one: on its
//! own page, and on the page that adds a custom one.

use super::*;

/// What's wrong and what to do about it. `None` when there's nothing to say.
pub(super) fn trouble(
    c: &Chrome,
    dark: bool,
    a: &Agent,
    name: &str,
    health: &Health,
    whose: Whose,
) -> Option<El> {
    let out = col().key("trouble").w_full().gap(10.0);
    let says = |words: String| {
        text(words)
            .key("trouble-what")
            .role("status")
            .font(BODY)
            .color(c.text)
            .wrap()
    };
    match health {
        Health::Broken(why) => Some(out.child(says(why.clone()))),
        Health::Unknown { .. } | Health::Found(Found::Checking | Found::Ready { .. }) => None,
        Health::Found(Found::SignIn(si)) => Some(sign_in(c, dark, a, name, si, whose)),
        Health::Found(Found::Missing { program }) => Some(
            out.child(says(format!("mindmirror couldn't find “{program}”.")))
                .child(small(
                    c,
                    "trouble-hint",
                    format!(
                        "{} mindmirror looked in your shell's PATH, Homebrew, nvm and \
                         ~/.local/bin.",
                        install_hint(a, program)
                    ),
                )),
        ),
        Health::Found(Found::Failed { what, log }) => {
            let mut out = out.child(says(what.clone()));
            if let Some(log) = log {
                out = out.child(output(c, log));
            }
            Some(out)
        }
    }
}

/// The last lines an agent printed, with Copy.
pub(super) fn output(c: &Chrome, log: &str) -> El {
    let copied = log.to_owned();
    col()
        .key("agent-output")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text("The last thing it said")
                        .font(SMALL)
                        .color(c.secondary)
                        .grow(1.0),
                )
                .child(button(c, "copy-output", "Copy", move |_, tx| {
                    tx.copy(copied.clone())
                })),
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
    let words = if !si.methods.is_empty() {
        format!("Pick how you want to sign in. {name} does the rest, then mindmirror checks again.")
    } else if let Some(p) = preset_of(a) {
        p.sign_in.to_owned()
    } else {
        "Sign in to it the way its maker says, often by running it once in Terminal, then check \
         again."
            .into()
    };
    out = out.child(
        text(words)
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
    if si.methods.is_empty() {
        return out;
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
    out.child(ways)
}
