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
        .map(|(_, r)| ed.doc.text[r].to_owned())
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

fn typ(rt: &mut Runtime<State>, text: &str) {
    if !text.is_empty() {
        key(rt, Key::Text(text.into()), Mods::default());
    }
    settle(rt);
}

/// ⌘, ⌥ or neither.
fn with(alt: bool, cmd: bool) -> Mods {
    Mods {
        alt,
        cmd,
        ..Mods::default()
    }
}

#[test]
fn deleting_beside_a_hidden_prompt_shows_it_before_taking_it() {
    let (word, line) = (with(true, false), with(false, true));
    // After the mark: the mark goes, and with it the answer, so the prompt shows.
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    key(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(md(&rt), TRIP);
    assert!(rt.find("answer:1/block").is_none());
    undo(&mut rt);
    assert!(rt.find("answer:1/block").is_some());
    // At the end of the line above: the line break goes.
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    caret_to(&mut rt, "Trip".len());
    assert_eq!(hidden(&rt), ["What should I pack?"]);
    key(&mut rt, Key::Delete, Mods::default());
    assert_eq!(md(&rt), "TripWhat should I **pack**?\nAfter\n");

    // Whatever would take the prompt too shows it instead, and takes it the next time.
    let above = "Trip".len();
    for (k, m, at) in [
        (Key::Backspace, word, None),
        (Key::Backspace, line, None),
        (Key::Delete, word, Some(above)),
    ] {
        let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
        if let Some(at) = at {
            caret_to(&mut rt, at);
        }
        assert_eq!(hidden(&rt), ["What should I pack?"]);
        key(&mut rt, k.clone(), m);
        assert_eq!(md(&rt), TRIP, "{k:?} {m:?}");
        if rt.find("answer:1/block").is_some() {
            assert!(hidden(&rt).is_empty(), "{k:?} {m:?}: it shows");
        }
    }
}

#[test]
fn deleting_the_line_after_the_mark_shows_the_prompt_first() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    typ(&mut rt, " and more");
    let typed = md(&rt);
    assert_eq!(hidden(&rt), ["What should I pack?"]);
    let line = with(false, true);
    key(&mut rt, Key::Backspace, line);
    assert_eq!(md(&rt), typed, "nothing goes");
    assert!(rt.find("answer:1/block").is_some());
    assert!(hidden(&rt).is_empty(), "the prompt shows");
    // It stays there while the caret is on its line, and Undo still has what was typed.
    typ(&mut rt, "!");
    assert!(hidden(&rt).is_empty());
    undo(&mut rt);
    // Now the line is all there to see, so the key takes it.
    key(&mut rt, Key::Backspace, line);
    assert_eq!(md(&rt), "Trip\n\nAfter\n");
    undo(&mut rt);
    assert!(md(&rt).contains("What should I **pack**?"));

    // Left alone, it goes out of sight again.
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    typ(&mut rt, " and more");
    key(&mut rt, Key::Backspace, line);
    caret_to(&mut rt, 1);
    test_support::polled_frames(&mut rt);
    assert_eq!(hidden(&rt), ["What should I pack?"]);
    let end = mark_of(&rt) + MARK.len();
    caret_to(&mut rt, end);
    assert_eq!(hidden(&rt), ["What should I pack?"]);
}

#[test]
fn several_carets_never_take_a_hidden_prompt() {
    for (m, typed) in [(Mods::default(), ""), (with(false, true), " more")] {
        for main_is_there in [true, false] {
            let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
            typ(&mut rt, typed);
            let note = md(&rt);
            // A plain Backspace right after the hidden text; the others after the mark.
            let there = if m == Mods::default() {
                mark_of(&rt)
            } else {
                mark_of(&rt) + MARK.len() + typed.len()
            };
            let doc = &mut rt.state.notes.open_mut().editor.doc;
            let after = doc.text.find("After").expect("the last line") + 3;
            let (one, two) = if main_is_there {
                (there, after)
            } else {
                (after, there)
            };
            doc.set_caret(one);
            assert!(doc.add_caret(two));
            key(&mut rt, Key::Backspace, m);
            assert_eq!(md(&rt), note, "{m:?} {main_is_there}: nothing goes");
            assert!(hidden(&rt).is_empty(), "{m:?} {main_is_there}: it shows");
            assert!(rt.state.notes.open().editor.doc.has_extra_carets());
        }
    }
}

#[test]
fn an_edit_that_leaves_a_hidden_prompt_alone_goes_through() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    let doc = &mut rt.state.notes.open_mut().editor.doc;
    let after = doc.text.find("After").expect("the last line") + 5;
    doc.set_caret(4);
    assert!(doc.add_caret(after));
    settle(&mut rt);
    typ(&mut rt, "s");
    assert_eq!(md(&rt), "Trips\nWhat should I **pack**?\nAfters\n");
    key(&mut rt, Key::Backspace, with(false, true));
    assert_eq!(md(&rt), "\nWhat should I **pack**?\n\n");
    assert_eq!(hidden(&rt), ["What should I pack?"]);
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

/// How far the line "After" is under answer 1's block, and the block's height, as laid out.
fn below_the_block(rt: &mut Runtime<State>) -> (f32, f32) {
    let block = Rc::new(std::cell::Cell::new(None));
    let seen = block.clone();
    rt.update(|_, tx| tx.read_layout("answer:1/block", move |_: &mut State, r, _| seen.set(r)));
    let [_, y, _, h] = block.get().expect("laid out");
    let at = rt.state.notes.open().editor.doc.text.find("After");
    let line = rt.text_line("note", at.expect("the last line"));
    (line.expect("its line").rect[1] - (y + h), h)
}

#[test]
fn what_follows_an_answer_stays_right_under_it_while_typing() {
    let long = "A longer answer that goes on to a second line when the page is narrow. ".repeat(4);
    let (mut rt, _) = answered(TRIP, "pack?", &long);
    rt.poll = Some(crate::poll);
    caret_after(&mut rt, "After");
    let given = |rt: &Runtime<State>| {
        let drawn = rt.state.asks.heights.drawn.borrow();
        drawn.get("answer:1").and_then(|d| d.height)
    };
    let one_frame = |rt: &mut Runtime<State>| {
        rt.key(rune::KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let (gap, tall) = below_the_block(&mut rt);
    one_frame(&mut rt);
    let taken = given(&rt).expect("typing takes the height it had");
    assert!(taken > tall, "with the space around it: {taken} {tall}");
    let is = |rt: &mut Runtime<State>, tall: f32| {
        let (g, t) = below_the_block(rt);
        assert!(near(g, gap) && near(t, tall), "{g} {t}, not {gap} {tall}");
    };
    is(&mut rt, tall);

    // A block that changes in the same frame as a key is measured.
    rt.state.asks.toggle_fold("answer:1");
    one_frame(&mut rt);
    let folded = below_the_block(&mut rt).1;
    assert!(folded < tall, "{folded} {tall}");
    is(&mut rt, folded);
    rt.state.asks.toggle_fold("answer:1");
    one_frame(&mut rt);
    is(&mut rt, tall);
    rt.set_viewport((500.0, 900.0), 2.0);
    one_frame(&mut rt);
    let narrow = below_the_block(&mut rt).1;
    assert!(narrow > tall, "{narrow} {tall}");
    is(&mut rt, narrow);

    // A height that's wrong all the same is put right by the next frame.
    one_frame(&mut rt);
    let wrong = |rt: &mut Runtime<State>| {
        let mut drawn = rt.state.asks.heights.drawn.borrow_mut();
        let d = drawn.get_mut("answer:1").expect("drawn");
        (d.height, d.block) = (Some(10.0), 4.0);
    };
    wrong(&mut rt);
    one_frame(&mut rt);
    is(&mut rt, narrow);

    // And once nobody types, nothing keeps the window drawing.
    let still = (0..300).any(|_| {
        rt.frame(1.0 / 60.0);
        !rt.animating()
    });
    assert!(still);
}

/// The answer gets taller and shorter with nothing to say so, as when a font loads late, in the
/// same frame as a key and with no pause in the typing after it.
#[test]
fn an_answer_that_changes_height_while_typing_goes_on_is_never_left_cut_off() {
    let (mut rt, _) = answered(TRIP, "pack?", "Layers.");
    rt.poll = Some(crate::poll);
    caret_after(&mut rt, "After");
    let one_frame = |rt: &mut Runtime<State>| {
        rt.key(rune::KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    };
    let show = |rt: &mut Runtime<State>, text: &str| {
        let a = rt.state.asks.answers.get_mut("answer:1").expect("it");
        a.view = crate::editor::markdown::from_markdown(text);
    };
    let (gap, short) = below_the_block(&mut rt);
    for _ in 0..3 {
        one_frame(&mut rt);
    }
    let long = "A longer answer that takes several lines on the page. ".repeat(12);
    for (text, taller) in [(long.as_str(), true), ("Layers.", false)] {
        show(&mut rt, text);
        one_frame(&mut rt);
        // The next key's frame has it right, and so does every one after it.
        for key in 2..6 {
            one_frame(&mut rt);
            let (g, h) = below_the_block(&mut rt);
            assert_eq!(h > short + 40.0, taller, "key {key}: {h}, was {short}");
            assert!((g - gap).abs() < 0.01, "key {key}: {g}, not {gap}");
        }
    }
}

/// A prompt out of sight right under a table, and text put in after the table: the text is a
/// paragraph of its own, and the prompt stays whole.
#[test]
fn text_after_a_table_over_a_hidden_prompt_is_a_paragraph_of_its_own() {
    const TABLE: &str = "| a | b |\n|---|---|\n| 1 | 2 |";
    let note = format!("{TABLE}\nWhat should I pack?\nAfter\n");
    for paste in [false, true] {
        let (mut rt, _) = answered(&note, "pack?", "Layers.");
        assert_eq!(hidden(&rt), ["What should I pack?"]);
        caret_to(&mut rt, crate::editor::table::TABLE_MARK.len());
        assert_eq!(hidden(&rt).len(), 1, "still out of sight");
        if paste {
            let clip = rune::clipboard::memory();
            clip.set_text("words");
            rt.use_clipboard(&clip);
            rt.update(|_, tx| tx.request_paste());
            settle(&mut rt);
        } else {
            typ(&mut rt, "words");
        }
        let want = format!("{TABLE}\n\nwords\nWhat should I pack?\nAfter\n");
        assert_eq!(md(&rt), want, "pasted: {paste}");
    }
}
