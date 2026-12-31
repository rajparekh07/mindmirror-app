//! The `commands*` and `custom*` scenes: the slash commands' menu under the caret, a command's
//! change to the whole note on a card, and the window for the user's own commands.

use mm_acp::StopReason;

use super::asks::asked;
use super::mentions::mention_picker;
use crate::State;
use crate::ask::{Asks, FromAgent, NullLink};
use crate::notes::Notes;

/// The trip note with `line` under it, being typed, and the slash commands' menu open.
pub(super) fn commands_menu(s: &mut State, line: &str, dark: bool) {
    crate::in_memory(s);
    mention_picker(s, line);
    s.dark = Some(dark);
}

/// Three commands of the user's own.
pub(super) fn own_commands(s: &mut State) {
    let own = &mut s.prefs.file.settings;
    for (name, prompt) in [
        (
            "standup",
            "Write my standup from this note: what I did, what's next, what's in the way. One \
             line each.",
        ),
        (
            "recipe",
            "A weeknight recipe for {input}, for two people, in under 40 minutes.\n\nShow the \
             shopping list as a checklist and the steps under it.",
        ),
        (
            "roast",
            "Roast this idea like a friend who wants it to work.",
        ),
    ] {
        own.put_command(None, name, prompt);
    }
}

/// `/shorten` run on an empty line, with full access: two edits proposed, on one card.
pub(super) fn whole_note_change(s: &mut State, dark: bool) {
    let long = [
        "Flights from Vienna leave on Friday evening, and we come back on Monday.",
        "On Saturday we should probably try to take the early tram up to the castle.",
    ];
    let note = format!(
        "# Weekend in Lisbon\n{}\nPack light.\n{}\n",
        long[0], long[1]
    );
    crate::in_memory(s);
    asked(s);
    s.dark = Some(dark);
    s.notes = Notes::from_markdown(&[&note]);
    s.asks = Asks::new(Box::new(|_| Box::new(NullLink)));
    s.asks.receive(FromAgent::Agent {
        name: "Claude Code".into(),
    });
    let doc = &mut s.notes.open_mut().editor.doc;
    doc.set_caret(doc.text.len());
    doc.insert("\n");
    let at = doc.focus;
    let Some(shorten) = s.commands().into_iter().find(|c| c.name == "shorten") else {
        return;
    };
    let target = crate::agent_window::Target::Line(at);
    s.run_command(&shorten, "", &[], &target, Some(at));
    let Some(id) = s.asks.answers.keys().next().cloned() else {
        return;
    };
    for (old, new) in [
        (long[0], "Fly from Vienna Friday evening, back Monday."),
        (long[1], "Saturday: early tram to the castle."),
    ] {
        let edit = mm_mcp::ProposedEdit {
            old_text: old.into(),
            new_text: new.into(),
            version: None,
            summary: None,
        };
        let key = s.notes.open().id.key();
        s.asks
            .propose(&id, key, "Weekend in Lisbon", None, edit, true);
    }
    s.asks.receive(FromAgent::Done {
        ask: id,
        stop: StopReason::EndTurn,
    });
}

/// The window for the user's own commands: a new one half written, or `change` one of theirs.
pub(super) fn custom_window(s: &mut State, dark: bool, change: Option<&str>) {
    commands_menu(s, "", dark);
    s.notes.open_mut().editor.doc.focused = false;
    let field = |text: &str| {
        let mut e = rune::TextEdit::new(text);
        e.set_caret(text.len());
        e
    };
    let all = &s.prefs.settings().commands;
    let at = change.and_then(|n| all.iter().position(|c| c.name == n));
    let own = at.map(|i| &all[i]);
    let mut w = crate::commands::custom::Window {
        editing: at.map(|i| (i, all[i].name.clone())),
        name: field(own.map_or("standup", |c| &c.name)),
        prompt: field(own.map_or("", |c| &c.prompt)),
        ..Default::default()
    };
    w.prompt.focused = true;
    s.custom = Some(w);
}
