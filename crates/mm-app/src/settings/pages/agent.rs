//! An agent's own page: how it is, its model, effort and access, what it may always do, how it
//! starts, and Remove.

use super::*;

/// The page of agent `a`.
pub fn agent_page(s: &State, c: &Chrome, dark: bool, a: &Agent) -> El {
    let health = s.prefs.health(a);
    let name = shown_name(a.display_name());
    let mut out = col()
        .key("agent-page")
        .role("group")
        .label(format!("{name} settings"))
        .w_full()
        .gap(20.0)
        .child(head(s, c, dark, a, &name, &health));
    // A start command that needs fixing comes right under what's wrong with it.
    let missing = matches!(health, Health::Found(Found::Missing { .. }));
    let fix = missing || start_may_be_wrong(&health);
    if fix {
        out = out.child(start(s, c, dark, a, &health));
    }
    out = out
        .child(choices(s, c, a, &name, &health))
        .child(permissions(s, c, a, &name));
    if !fix {
        out = out.child(start(s, c, dark, a, &health));
    }
    out.child(remove(s, c, dark, &name))
}

/// The card on top: how the agent is, what to do about it, and whether it's the default.
fn head(s: &State, c: &Chrome, dark: bool, a: &Agent, name: &str, health: &Health) -> El {
    let id = a.id.clone();
    let running = matches!(health, Health::Found(f) if f.under_way());
    let act = match health {
        Health::Broken(_) => None,
        Health::Found(Found::SignIn(si)) if si.running => None,
        _ if running => Some(button(c, "stop-test", "Stop", {
            let id = id.clone();
            move |s, _| s.stop_check(&id)
        })),
        _ => {
            let wrong = matches!(
                health,
                Health::Found(Found::Failed { .. } | Found::Missing { .. })
            );
            Some(test_button(c, "test-agent", wrong, |s, _| {
                s.test_selected()
            }))
        }
    };
    let more = match health {
        Health::Found(Found::Checking) => {
            Some("The first start can take a while if it downloads something.".to_owned())
        }
        _ => None,
    };
    let mut top = row()
        .w_full()
        .padding(14.0)
        .gap(14.0)
        .center_y()
        .child(picture(c, dark, &face(a), 40.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(name.to_owned())
                        .key("agent-title")
                        .font(HEADING)
                        .color(c.text)
                        .truncate(),
                )
                .child(status_line(&status(health, c, dark), more, c)),
        );
    if let Some(act) = act {
        top = top.child(act);
    }
    let mut card = group(c).key("agent-head").child(top);
    if let Some(body) = trouble(s, c, dark, a, name, health, Whose::Selected) {
        card = card.child(rule(c)).child(body.px(14.0).py(12.0));
    }
    let default = s.prefs.settings().default_agent();
    let (under, control) = if default.is_some_and(|d| d.id == a.id) {
        (
            words("⌘Return in a note asks this one.").into_owned(),
            row()
                .key("default")
                .gap(5.0)
                .center_y()
                .child(icon(&icons::TICK, 13.0).color(c.text).a11y_hidden())
                .child(text("Yes").font(BUTTON).color(c.text)),
        )
    } else {
        let now = default.map_or("nothing".into(), |d| shown_name(d.display_name()));
        (
            format!("{} in a note asks {now} now.", words("⌘Return")),
            button(c, "make-default", "Make Default", move |s, _| {
                s.set_default_agent(&id)
            }),
        )
    };
    card.child(rule(c)).child(line(
        c,
        "agent-default",
        "Default agent",
        Some(small(c, "default-what", under)),
        control,
    ))
}

/// Model, effort and access.
fn choices(s: &State, c: &Chrome, a: &Agent, name: &str, health: &Health) -> El {
    let mut card = group(c).key("agent-choices");
    let offers = agent_picker::choices(s, &a.id, None);
    for choice in &offers {
        let under = choice.unavailable().then(|| {
            small(
                c,
                "settings-pick-gone",
                format!("{name} doesn't offer this one any more, so it uses its own."),
            )
        });
        card = card
            .child(line(
                c,
                &format!("agent-{}", choice.title().to_lowercase()),
                choice.title(),
                under,
                agent_picker::button(c, "settings-pick", &a.id, choice, Style::Value),
            ))
            .child(rule(c));
    }
    if offers.is_empty() {
        let ready = matches!(health, Health::Found(Found::Ready { .. }));
        let why = if ready || s.asks.offered.contains_key(&a.id) {
            format!("{name} doesn't offer a choice.")
        } else {
            "You can pick these once it's ready.".into()
        };
        card = card
            .child(line(
                c,
                "agent-models",
                "Model and effort",
                None,
                small(c, "settings-pick-none", why).role("status"),
            ))
            .child(rule(c));
    }
    let now = s.asks.pick(&a.id).access;
    let what = match now {
        mm_settings::Access::Full => {
            "Goes ahead without asking. It still asks before it edits mindmirror's own settings \
             and rules, version control or the agents' own settings, and before commands that \
             name them."
        }
        mm_settings::Access::Supervised => {
            "Asks in the note before everything it does, except what's always allowed below."
        }
    };
    card.child(line(
        c,
        "agent-access",
        "Access",
        Some(small(c, "settings-access-what", what)),
        agent_picker::access_button(c, "settings-pick", &a.id, now, Style::Value),
    ))
}

/// What this agent may do without asking: the permission cards' Always allow answers, read from
/// their own store (`permissions.json`), with Forget for each.
fn permissions(s: &State, c: &Chrome, a: &Agent, name: &str) -> El {
    let grants = s.asks.rules.always_for(&a.id);
    let mut card = group(c)
        .key("permissions")
        .role("group")
        .label("Always allowed");
    if grants.is_empty() {
        card = card.child(
            small(
                c,
                "none",
                "Nothing yet. When you press Always allow on a permission card, or pick an \
                 option in an answer's ✓ menu, it shows here and you can take it back.",
            )
            .px(14.0)
            .py(12.0),
        );
    }
    for (i, grant) in grants.into_iter().enumerate() {
        if i > 0 {
            card = card.child(rule(c));
        }
        let forget = {
            let grant = grant.clone();
            button(c, "forget", "Forget", move |s, _| {
                s.forget_permission(&grant)
            })
        };
        card = card.child(line(
            c,
            &format!("rule-{i}"),
            &describe(&grant),
            None,
            forget,
        ));
    }
    col()
        .w_full()
        .gap(10.0)
        .child(section(
            "Always allowed",
            &format!("What {name} does without asking. Forget one and it asks again."),
            c,
        ))
        .child(card)
}

/// What went wrong may come from the start command. One that got as far as being asked is fine.
fn start_may_be_wrong(health: &Health) -> bool {
    match health {
        Health::Broken(_) => true,
        Health::Found(Found::Failed { step, .. }) => matches!(step, Step::Start | Step::Session),
        _ => false,
    }
}

/// The start command: one quiet line for an agent that starts, its fields when they're wanted.
fn start(s: &State, c: &Chrome, dark: bool, a: &Agent, health: &Health) -> El {
    let broken = start_may_be_wrong(health);
    // The page's head says a missing command already; anything else about it is said here.
    if s.prefs.editing || broken || s.prefs.fields.problem() {
        return fields::view(s, c, dark, Whose::Selected, None);
    }
    let mut card = group(c).key("agent-start");
    if let Some(choices) = fields::emoji_choices(s, c, dark, Whose::Selected) {
        let under = small(c, "emoji-note", "Shown in your notes");
        let label = fields::choices_label(s, Whose::Selected);
        card = card
            .child(line(c, "emoji-line", label, Some(under), choices.w(392.0)))
            .child(rule(c));
    }
    card.child(line(
        c,
        "start-line",
        "Start command",
        Some(
            text(a.command_line())
                .key("start-command")
                .font(SMALL)
                .color(c.secondary)
                .truncate(),
        ),
        button(c, "edit-start", "Edit", |s, tx| {
            s.prefs.editing = true;
            tx.focus("agent-command/input", false);
        }),
    ))
}

fn remove(s: &State, c: &Chrome, dark: bool, name: &str) -> El {
    let red = danger(dark);
    let out = row().key("remove-row").w_full().gap(8.0).center_y();
    if !s.prefs.removing {
        return out
            .child(button_in(
                c,
                "remove-agent",
                "Remove Agent…",
                red,
                |s, tx| {
                    s.prefs.removing = true;
                    tx.focus("remove-cancel", false);
                },
            ))
            .child(small(c, "remove-note", "Your notes and past answers stay.").px(4.0));
    }
    out.child(
        text(format!(
            "Remove {name}? Its start command and what it's always allowed go too."
        ))
        .key("remove-ask")
        .role("status")
        .font(BODY)
        .color(c.text)
        .wrap()
        .grow(1.0)
        .min_w(0.0)
        .px(4.0),
    )
    .child(button(c, "remove-cancel", "Cancel", |s, tx| {
        s.prefs.removing = false;
        tx.focus("remove-agent", false);
    }))
    .child(button_in(c, "remove-confirm", "Remove", red, |s, tx| {
        s.remove_selected_agent();
        tx.focus("settings-done", false);
    }))
}
