//! An answer takes the place of the prompt it was asked with: out of sight once it's there, gone
//! with Keep, back with Discard. Lines that are more than a prompt stay.

use super::*;

/// The prompts out of sight, as the note's text has them.
fn hidden(rt: &Runtime<State>) -> Vec<String> {
    let ed = &rt.state.notes.open().editor;
    rt.state
        .asks
        .hidden_prompts(ed)
        .into_iter()
        .map(|r| ed.doc.text[r].to_owned())
        .collect()
}

fn redo(rt: &mut Runtime<State>) {
    let mods = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    key(rt, Key::Command('z'), mods);
}

/// Where the mark is in the note's text.
fn mark_of(rt: &Runtime<State>) -> usize {
    let doc = &rt.state.notes.open().editor.doc;
    doc.text.find(MARK).expect("the mark")
}

/// `md` asked with ⌘Return after `needle`, answered with `answer`.
fn answered(md: &str, needle: &str, answer: &str) -> (Runtime<State>, Sent) {
    let (mut rt, sent) = app(md);
    caret_after(&mut rt, needle);
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", answer);
    done(&mut rt, "answer:1");
    (rt, sent)
}

fn click(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    settle(rt);
}

/// `md` asked after `needle` and answered "Layers.", then kept: the note as it is saved.
fn kept(md_before: &str, needle: &str) -> String {
    let (mut rt, _) = answered(md_before, needle, "Layers.");
    click(&mut rt, "answer:1/keep");
    md(&rt)
}

const TRIP: &str = "Trip\nWhat should I **pack**?\nAfter\n";

#[test]
fn a_prompt_shows_until_its_answer_is_there() {
    let (mut rt, _) = app(TRIP);
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    assert!(hidden(&rt).is_empty(), "while the agent thinks");
    text(&mut rt, "answer:1", "Layers.");
    assert!(hidden(&rt).is_empty(), "while it writes");
    let tall = height(&rt, "note");
    done(&mut rt, "answer:1");
    assert_eq!(hidden(&rt), ["What should I pack?"]);
    assert!(height(&rt, "note") <= tall, "nothing jumps down");
    // Out of sight only: the file and the next run still have it.
    assert_eq!(md(&rt), TRIP);
}

#[test]
fn discard_shows_the_prompt_again_exactly() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    click(&mut rt, "answer:1/discard");
    assert!(hidden(&rt).is_empty());
    assert_eq!(md(&rt), TRIP);
    undo(&mut rt);
    assert!(rt.find("answer:1/block").is_some());
    assert_eq!(hidden(&rt), ["What should I pack?"]);
}

#[test]
fn keep_takes_the_prompt_out_and_undo_goes_back_a_step_at_a_time() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    click(&mut rt, "answer:1/keep");
    assert_eq!(md(&rt), "Trip\nLayers.\nAfter\n");
    let doc = &rt.state.notes.open().editor.doc;
    assert_eq!(&doc.text[..doc.focus], "Trip\nLayers.", "the caret follows");

    undo(&mut rt);
    assert_eq!(md(&rt), TRIP);
    assert!(
        rt.find("answer:1/block").is_some(),
        "the answer waits again"
    );
    assert_eq!(hidden(&rt), ["What should I pack?"]);
    redo(&mut rt);
    assert_eq!(md(&rt), "Trip\nLayers.\nAfter\n", "redo keeps it again");
    assert!(rt.find("answer:1/block").is_none());
    undo(&mut rt);
    undo(&mut rt);
    assert!(rt.find("answer:1/block").is_none());
    assert!(hidden(&rt).is_empty(), "just the prompt, as before asking");
    assert_eq!(md(&rt), TRIP);
}

#[test]
fn a_failed_or_stopped_ask_leaves_the_prompt() {
    let (mut rt, _) = app(TRIP);
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    agent_says(
        &mut rt,
        FromAgent::Failed {
            ask: "answer:1".into(),
            error: AskError::Agent("overloaded".into()),
        },
    );
    assert!(hidden(&rt).is_empty());

    // Try again asks the same, and its answer takes the prompt's place.
    click(&mut rt, "answer:1/retry");
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    assert_eq!(hidden(&rt), ["What should I pack?"]);

    let (mut rt, _) = app(TRIP);
    caret_after(&mut rt, "pack?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Lay");
    click(&mut rt, "answer:1/stop");
    assert!(hidden(&rt).is_empty(), "stopped half-way");
    // Kept all the same, it goes where the prompt was.
    click(&mut rt, "answer:1/keep");
    assert_eq!(md(&rt), "Trip\nLay\nAfter\n");
}

#[test]
fn a_prompt_changed_since_asking_shows_and_stays() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        doc.set_caret("Trip\n".len());
        doc.insert("Rain. ");
    });
    settle(&mut rt);
    assert!(hidden(&rt).is_empty());
    click(&mut rt, "answer:1/keep");
    assert_eq!(
        md(&rt),
        "Trip\nRain. What should I **pack**?\nLayers.\nAfter\n"
    );
}

#[test]
fn text_typed_after_the_mark_is_not_the_prompt() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        let end = doc.text.find("\nAfter").unwrap();
        doc.set_caret(end);
        doc.insert("My own words");
    });
    settle(&mut rt);
    click(&mut rt, "answer:1/keep");
    assert_eq!(md(&rt), "Trip\nMy own words\nLayers.\nAfter\n");
}

#[test]
fn lines_that_are_more_than_a_prompt_stay() {
    for (note, needle) in [
        ("Trip\n- [ ] book flights\nAfter\n", "flights"),
        ("Trip\n## Ideas for the weekend\nAfter\n", "weekend"),
        // The note's title.
        ("What to pack\nAfter\n", "pack"),
        ("\n\nWhat to pack\nAfter\n", "pack"),
        (
            "Trip\n![sea](N.assets/sea.png) where is this\nAfter\n",
            "this",
        ),
    ] {
        let (mut rt, _) = answered(note, needle, "Layers.");
        assert!(hidden(&rt).is_empty(), "{note}");
        click(&mut rt, "answer:1/discard");
        assert_eq!(md(&rt), note);
    }

    // Text the user selected is the note's own.
    let (mut rt, _) = app(TRIP);
    rt.update(|s, _| {
        let doc = &mut s.notes.open_mut().editor.doc;
        doc.set_selection(0, "Trip\nWhat should I pack?".len());
    });
    settle(&mut rt);
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    assert!(hidden(&rt).is_empty());

    // The agent window and slash commands ask about a line.
    let (mut rt, _) = app(TRIP);
    rt.update(|s, _| {
        let with = crate::asking::AskAt::request("Shorter", None);
        assert!(s.ask_at("Trip\nWhat".len(), with));
    });
    text(&mut rt, "answer:1", "Layers.");
    done(&mut rt, "answer:1");
    assert!(hidden(&rt).is_empty());
    click(&mut rt, "answer:1/keep");
    assert_eq!(md(&rt), "Trip\nWhat should I **pack**?\nLayers.\nAfter\n");
}

#[test]
fn an_answer_goes_in_wherever_the_prompt_was() {
    assert_eq!(kept("Trip\nWhat to pack?", "pack?"), "Trip\nLayers.\n");
    // One line stays the bullet or number its prompt was; more brings its own lines.
    assert_eq!(
        kept("- Shoes\n- What else?\n- Hat\n", "else?"),
        "- Shoes\n- Layers.\n- Hat\n"
    );
    let (mut rt, _) = answered("Trip\n- What else?\n- Hat\n", "else?", "Take:\n\n- Socks\n");
    click(&mut rt, "answer:1/keep");
    assert_eq!(md(&rt), "Trip\nTake:\n\n- Socks\n- Hat\n");
}

#[test]
fn a_follow_up_is_replaced_like_any_prompt() {
    let (mut rt, sent) = answered("Trip\nWhat to pack?\nAnd shoes?\n", "pack?", "Layers.");
    caret_after(&mut rt, "shoes?");
    cmd_return(&mut rt);
    text(&mut rt, "answer:2", "Trainers.");
    done(&mut rt, "answer:2");
    let asks = asks_sent(&sent);
    assert_eq!(asks[0].1, asks[1].1, "the same session");
    assert_eq!(hidden(&rt), ["What to pack?", "And shoes?"]);
    click(&mut rt, "answer:1/keep");
    click(&mut rt, "answer:2/keep");
    assert_eq!(md(&rt), "Trip\nLayers.\nTrainers.\n");
}

#[test]
fn once_the_note_was_changed_as_asked_discard_takes_the_prompt_too() {
    let note = "Milk\nadd eggs to the list\nAfter\n";
    let (mut rt, _) = answered(note, "the list", "Added eggs.");
    rt.update(|s, _| s.asks.mark_note_edited("answer:1"));
    settle(&mut rt);
    click(&mut rt, "answer:1/discard");
    assert_eq!(md(&rt), "Milk\nAfter\n");
    undo(&mut rt);
    assert_eq!(md(&rt), note);
    assert!(rt.find("answer:1/block").is_some());
}

#[test]
fn a_key_never_deletes_a_prompt_out_of_sight() {
    let start = "Trip\n".len();
    let plain = Mods::default();
    let word = Mods {
        alt: true,
        ..Mods::default()
    };
    let line = Mods {
        cmd: true,
        ..Mods::default()
    };
    // The caret at the prompt, on either side of what's hidden, before a frame could show it.
    for (k, after_it) in [(Key::Backspace, true), (Key::Delete, false)] {
        for mods in [plain, word, line] {
            let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
            let at = if after_it { mark_of(&rt) } else { start };
            rt.state.notes.open_mut().editor.doc.set_caret(at);
            key(&mut rt, k.clone(), mods);
            assert_eq!(md(&rt), TRIP, "{k:?} {mods:?}: nothing went");
            assert!(hidden(&rt).is_empty(), "and the prompt shows");
        }
    }

    // Now that it shows, the same key deletes a letter of it, as anywhere.
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    let at = mark_of(&rt);
    caret_to(&mut rt, at);
    assert!(hidden(&rt).is_empty());
    key(&mut rt, Key::Backspace, plain);
    assert_eq!(md(&rt), "Trip\nWhat should I **pack**\nAfter\n");
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    caret_to(&mut rt, start);
    key(&mut rt, Key::Delete, plain);
    assert_eq!(md(&rt), "Trip\nhat should I **pack**?\nAfter\n");

    // Away from the line it goes out of sight again.
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    caret_to(&mut rt, start + 3);
    assert!(hidden(&rt).is_empty());
    caret_to(&mut rt, 1);
    assert_eq!(hidden(&rt), ["What should I pack?"]);
}

#[test]
fn deleting_beside_a_hidden_prompt_takes_only_what_shows() {
    let mods = |alt, cmd| Mods {
        alt,
        cmd,
        ..Mods::default()
    };
    for m in [mods(false, false), mods(true, false), mods(false, true)] {
        // After the mark: the mark goes, and with it the answer, so the prompt shows.
        let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
        key(&mut rt, Key::Backspace, m);
        assert_eq!(md(&rt), TRIP, "{m:?}");
        assert!(rt.find("answer:1/block").is_none(), "{m:?}");
        undo(&mut rt);
        assert!(rt.find("answer:1/block").is_some(), "{m:?}");

        // At the end of the line above: the line break goes.
        let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
        caret_to(&mut rt, "Trip".len());
        assert_eq!(hidden(&rt), ["What should I pack?"]);
        key(&mut rt, Key::Delete, m);
        assert_eq!(md(&rt), "TripWhat should I **pack**?\nAfter\n", "{m:?}");
        assert!(hidden(&rt).is_empty(), "{m:?}");
    }
}

#[test]
fn a_failed_or_stopped_answer_leaves_the_prompt_after_an_edit_too() {
    for stop in [true, false] {
        let (mut rt, _) = app(TRIP);
        caret_after(&mut rt, "pack?");
        cmd_return(&mut rt);
        rt.update(|s, _| s.asks.mark_note_edited("answer:1"));
        if stop {
            click(&mut rt, "answer:1/stop");
        } else {
            let error = AskError::Agent("overloaded".into());
            let ask = "answer:1".into();
            agent_says(&mut rt, FromAgent::Failed { ask, error });
        }
        assert!(hidden(&rt).is_empty(), "stopped: {stop}");
        click(&mut rt, "answer:1/discard");
        assert_eq!(md(&rt), TRIP, "stopped: {stop}");
    }
}

#[test]
fn an_answer_reopened_from_the_history_takes_its_prompts_place() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    click(&mut rt, "answer:1/discard");
    rt.update(|s, _| {
        let ed = &mut s.notes.open_mut().editor;
        let id = s.asks.reopen(ed, "What should I pack?", "Layers.", None);
        assert_eq!(id.as_deref(), Some("answer:2"));
    });
    settle(&mut rt);
    assert_eq!(hidden(&rt), ["What should I pack?"]);
    click(&mut rt, "answer:2/discard");
    assert_eq!(md(&rt), TRIP);
    undo(&mut rt);
    click(&mut rt, "answer:2/keep");
    assert_eq!(md(&rt), "Trip\nLayers.\nAfter\n");
}
