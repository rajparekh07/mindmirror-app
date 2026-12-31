//! The page that adds a custom agent: its fields, what its check found, and Add.

use super::*;

/// The page that adds an agent of the user's own.
pub fn custom_page(s: &State, c: &Chrome, dark: bool) -> El {
    let p = &s.prefs;
    let found = p.draft_found();
    let empty = p.draft.command.text.trim().is_empty();
    let mut out = col()
        .key("custom-page")
        .w_full()
        .gap(16.0)
        .child(section(
            "Add your own agent",
            "Any program that speaks ACP, the Agent Client Protocol, can answer in your notes.",
            c,
        ))
        .child(fields::view(s, c, dark, Whose::Draft, None));
    if let Some(card) = found.map(|f| result(c, dark, f)) {
        out = out.child(card);
    }
    let checking = matches!(found, Some(Found::Checking))
        || matches!(found, Some(Found::SignIn(si)) if si.running);
    let mut buttons = row()
        .key("custom-actions")
        .gap(8.0)
        .justify_end()
        .center_y();
    let note = match found {
        None => {
            "Checking starts it once, without sending any note. It runs as you, on this Mac, so \
             only add programs you trust."
        }
        Some(Found::Checking) => "The first start can take a while if it downloads something.",
        Some(Found::Ready { .. }) => "It's asked only when you ask it, or make it the default.",
        Some(_) => "",
    };
    buttons = buttons.child(small(c, "custom-note", note).grow(1.0).min_w(0.0).px(4.0));
    let blocked = empty || p.draft.problem();
    buttons = match found {
        _ if blocked => buttons.child(unavailable(c, "check-custom", "Check")),
        _ if checking => buttons.child(button(c, "stop-custom", "Stop", |s, _| {
            s.stop_draft_check()
        })),
        None => buttons
            .child(button(c, "add-anyway", "Add Without Checking", add))
            .child(primary(c, "check-custom", "Check", |s, _| s.check_draft())),
        Some(Found::Ready { .. } | Found::SignIn(_)) => buttons
            .child(button(c, "check-custom", "Check Again", |s, _| {
                s.check_draft()
            }))
            .child(primary(c, "add-checked", "Add Agent", add)),
        Some(_) => buttons
            .child(button(c, "add-anyway", "Add Anyway", add))
            .child(primary(c, "check-custom", "Check Again", |s, _| {
                s.check_draft()
            })),
    };
    out.child(buttons)
}

fn add(s: &mut State, tx: &mut Tx) {
    s.add_draft();
    tx.focus("settings-back", false);
}

/// What the check of the custom agent found.
fn result(c: &Chrome, dark: bool, found: &Found) -> El {
    let health = Health::Found(found.clone());
    let st = status(&health, c, dark);
    let title = match found {
        Found::Ready { .. } => "It started",
        Found::Failed { .. } => "It didn't start",
        Found::Missing { .. } => "It isn't installed",
        _ => st.words,
    };
    let mut card = group(c).key("custom-result").padding(14.0).gap(10.0).child(
        row()
            .key("custom-found")
            .role("status")
            .gap(7.0)
            .center_y()
            .child(icon(st.icon, 15.0).color(st.tint).a11y_hidden())
            .child(text(title).font(TITLE).color(c.text)),
    );
    if let Found::Ready { options, .. } = found {
        let models = agent_picker::offered(options).models.len();
        let what = match models {
            0 => "It opened a session, so it can answer your notes.".to_owned(),
            1 => "It opened a session, so it can answer your notes. It offers one model.".into(),
            n => format!(
                "It opened a session, so it can answer your notes. It offers {n} models, to pick \
                 from once it's added."
            ),
        };
        card = card.child(small(c, "custom-ready", what));
    }
    // Nothing of an agent in settings: the draft has no id and no ready-made hints.
    let nobody = Agent::new("", "", "");
    match trouble(c, dark, &nobody, "The agent", &health, Whose::Draft) {
        Some(body) => card.child(body),
        None => card,
    }
}
