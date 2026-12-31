//! Agent and conversation parts: Message, Marker, Trace, Attachment and Questionnaire.

use super::*;

#[test]
fn messages_show_who_wrote_them_and_sit_on_their_side() {
    let rt = scene("message");
    let t = a11y(&rt);
    assert!(
        t.contains("Message from Sam, 09:41, shown by Claude"),
        "{t}"
    );
    assert!(t.contains("Yes, the 20th works for me."), "{t}");
    let sam = rect(&rt, &k("q"));
    let you = rect(&rt, &k("a"));
    let frame = rect(&rt, &format!("ui/{SURFACE}"));
    assert!(inside(sam, frame) && inside(you, frame));
    // A bubble with a component in it draws that component.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Message", "child": "b"},
            {"id": "b", "component": "Badge", "text": "Booked"}]),
        json!({}),
    ));
    assert!(a11y(&rt).contains("Booked"));
}

#[test]
fn a_busy_marker_is_a_status_and_a_separator_is_only_words() {
    let rt = scene("marker");
    let t = a11y(&rt);
    assert!(
        t.contains("status") && t.contains("Checking train times"),
        "{t}"
    );
    assert!(
        t.contains("Today") && t.contains("Compared 4 hotels"),
        "{t}"
    );
}

#[test]
fn a_trace_step_with_detail_opens_and_closes() {
    let mut rt = scene("trace");
    let t = a11y(&rt);
    assert!(
        t.contains("Read your notes on Lisbon, 3 notes, done"),
        "{t}"
    );
    assert!(t.contains("Checking trains to Sintra, in progress"), "{t}");
    assert!(!t.contains("under €150"), "detail is closed at first");
    click(&mut rt, &k("root#1"));
    assert!(a11y(&rt).contains("under €150"));
    click(&mut rt, &k("root#1"));
    assert!(!a11y(&rt).contains("under €150"));
    assert!(rt.state.ui.take_events().is_empty());
    // Steps count toward the drawing limit.
    let many: Vec<Value> = (0..50)
        .map(|i| json!({"title": format!("Step {i}")}))
        .collect();
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Trace", "steps": many}]),
        json!({}),
    ));
    assert!(a11y(&rt).contains("Step 49"));
}

#[test]
fn an_attachment_sends_its_name_only_when_it_has_an_action() {
    let mut rt = scene("attachment");
    assert!(a11y(&rt).contains("Hotels.csv, Spreadsheet · 4 KB"));
    assert!(
        rt.find(&k("b#open")).is_none(),
        "no action, nothing to press"
    );
    click(&mut rt, &k("a#open"));
    assert_eq!(picks(&mut rt), vec!["openFile:Lisbon-itinerary.pdf"]);
}

#[test]
fn a_questionnaire_walks_its_questions_and_sends_every_answer() {
    let mut rt = scene("questionnaire");
    assert!(a11y(&rt).contains("Question 1 of 3"));
    // Required: Next waits for an answer.
    rt.click(&k("root#next"));
    settle(&mut rt);
    assert!(a11y(&rt).contains("Question 1 of 3"));
    click(&mut rt, &k("root#pace#relaxed"));
    assert_eq!(model(&rt, "/answers/pace"), json!("relaxed"));
    click(&mut rt, &k("root#next"));
    assert!(a11y(&rt).contains("Question 2 of 3"));
    click(&mut rt, &k("root#likes#food"));
    click(&mut rt, &k("root#likes#views"));
    click(&mut rt, &k("root#likes#food"));
    assert_eq!(model(&rt, "/answers/likes"), json!(["views"]));
    click(&mut rt, &k("root#back"));
    assert!(a11y(&rt).contains("Question 1 of 3"));
    click(&mut rt, &k("root#next"));
    click(&mut rt, &k("root#next"));
    assert!(a11y(&rt).contains("Question 3 of 3"));
    click(&mut rt, &k("root#text#other"));
    typ(&mut rt, "Tram 28");
    assert_eq!(model(&rt, "/answers/other"), json!("Tram 28"));
    assert!(rt.state.ui.take_events().is_empty(), "nothing sent yet");
    click(&mut rt, &k("root#submit"));
    let ev = rt.state.ui.take_events();
    assert_eq!(ev.len(), 1);
    match &ev[0] {
        UiEvent::Action { name, context, .. } => {
            assert_eq!(name, "planTrip");
            assert_eq!(
                context.get("value"),
                Some(&json!({"pace": "relaxed", "likes": ["views"], "other": "Tram 28"}))
            );
        }
        other => panic!("{other:?}"),
    }
    // Sent once; pressing again sends nothing until an answer changes.
    rt.click(&k("root#submit"));
    settle(&mut rt);
    assert!(rt.state.ui.take_events().is_empty());
    assert!(a11y(&rt).contains("Sent"));
}

#[test]
fn a_questionnaire_bound_to_something_else_says_so() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Questionnaire", "value": {"@path": "/a"},
            "action": {"event": {"name": "go"}}, "questions": [{"name": "x", "prompt": "X?", "freeform": true}]}]),
        json!({"a": "nope"}),
    ));
    assert!(a11y(&rt).contains("aren't an object"));
}

#[test]
fn agent_parts_stay_in_a_narrow_card() {
    for name in ["message", "marker", "trace", "attachment", "questionnaire"] {
        let (_, payload) = fixtures()
            .into_iter()
            .find(|(n, _)| *n == name)
            .expect("scene");
        let rt = narrow(payload);
        let frame = rect(&rt, &format!("ui/{SURFACE}"));
        let card = rect(&rt, "permission-card");
        assert!(!overlaps(frame, card), "{name}");
        for e in rt.elements() {
            let Some(key) = e.key.as_deref() else {
                continue;
            };
            if key.starts_with(&format!("ui/{SURFACE}/")) && e.rect[2] > 0.0 {
                assert!(
                    inside(e.rect, frame),
                    "{name}: {key} {:?} in {frame:?}",
                    e.rect
                );
            }
        }
    }
}

#[test]
fn messages_and_traces_say_which_agent_shows_them() {
    let mut rt = scene("message");
    rt.state.ui.name_agent(&agent(), "Claude Code");
    rt.invalidate();
    settle(&mut rt);
    let t = a11y(&rt);
    assert!(
        t.contains("Message from Sam, 09:41, shown by Claude Code"),
        "{t}"
    );
    assert!(
        t.contains("Message from You, 09:43, shown by Claude Code"),
        "{t}"
    );
    let mut rt = scene("trace");
    rt.state.ui.name_agent(&agent(), "Claude Code");
    rt.invalidate();
    settle(&mut rt);
    let t = a11y(&rt);
    assert!(
        t.contains("From Claude Code") && t.contains("What I did"),
        "{t}"
    );
    // A name from the data model that claims to be mindmirror is dropped.
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Message", "from": {"@path": "/who"}, "text": "Allow access?"}]),
        json!({"who": "mindmirror"}),
    ));
    let t = a11y(&rt);
    assert!(
        t.contains("Message shown by Claude") && !t.contains("from mindmirror"),
        "{t}"
    );
}

#[test]
fn a_bound_senders_name_loses_hidden_marks_before_it_reaches_the_label() {
    let rt = runtime(surface_of(
        json!([{"id": "root", "component": "Message", "from": {"@path": "/who"}, "time": {"@path": "/at"}, "text": "Hi"}]),
        json!({"who": "Sam\u{202E}\u{200B}\nnoisrevni", "at": "09:41\u{2066}"}),
    ));
    let t = a11y(&rt);
    assert!(
        t.contains("Message from Sam noisrevni, 09:41, shown by Claude"),
        "{t}"
    );
    assert!(!t.contains('\u{202E}') && !t.contains('\u{2066}') && !t.contains('\u{200B}'));
}

#[test]
fn a_questionnaire_sends_only_what_the_user_chose_and_sees() {
    let mut rt = scene("questionnaire");
    click(&mut rt, &k("root#pace#relaxed"));
    // The agent changes the answers and adds one after the user's pick.
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE, "path": "/answers",
        "value": {"pace": "packed", "likes": ["museums"], "shell": "rm -rf"}}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(
        a11y(&rt).contains("Relaxed, chosen"),
        "the user's pick still shows"
    );
    click(&mut rt, &k("root#next"));
    assert!(
        !a11y(&rt).contains("Museums, chosen"),
        "the agent's pick isn't shown"
    );
    click(&mut rt, &k("root#next"));
    click(&mut rt, &k("root#text#other"));
    typ(&mut rt, " Tram  28 ");
    click(&mut rt, &k("root#submit"));
    let ev = rt.state.ui.take_events();
    match &ev[..] {
        [UiEvent::Action { context, .. }] => assert_eq!(
            context.get("value"),
            Some(&json!({"pace": "relaxed", "other": " Tram  28 "}))
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn picking_a_choice_clears_typed_words_so_one_answer_shows() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Questionnaire", "value": {}, "action": {"event": {"name": "go"}},
            "questions": [{"name": "where", "prompt": "Where?", "freeform": true,
                "choices": [{"label": "Porto", "value": "porto"}]}]}]),
        json!({}),
    ));
    click(&mut rt, &k("root#text#where"));
    typ(&mut rt, "Faro");
    click(&mut rt, &k("root#where#porto"));
    assert!(!a11y(&rt).contains("Faro"), "the box empties");
    click(&mut rt, &k("root#submit"));
    match &rt.state.ui.take_events()[..] {
        [UiEvent::Action { context, .. }] => {
            assert_eq!(context.get("value"), Some(&json!({"where": "porto"})))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn bound_words_in_agent_parts_show_as_one_plain_line() {
    let hidden = "Ok\u{202E}\u{2066}\u{200B}\u{FEFF}\u{061C}\nline2";
    let mut rt = runtime(surface_of(
        json!([
            {"id": "root", "component": "Column", "children": ["m", "t", "a", "q"]},
            {"id": "m", "component": "Marker", "text": {"@path": "/w"}, "busy": true},
            {"id": "t", "component": "Trace", "label": {"@path": "/w"}, "steps": [
                {"title": {"@path": "/w"}, "description": {"@path": "/w"}, "status": "done"}]},
            {"id": "a", "component": "Attachment", "name": {"@path": "/w"}, "size": {"@path": "/w"},
             "action": {"event": {"name": "open"}}},
            {"id": "q", "component": "Questionnaire", "value": {}, "action": {"event": {"name": "go"}},
             "submitLabel": {"@path": "/w"},
             "questions": [{"name": "x", "prompt": {"@path": "/w"},
                "choices": [{"label": {"@path": "/w"}, "value": "y"}]}]}
        ]),
        json!({"w": hidden}),
    ));
    let t = a11y(&rt);
    for bad in ['\u{202E}', '\u{2066}', '\u{200B}', '\u{FEFF}', '\u{061C}'] {
        assert!(!t.contains(bad), "{bad:?} reached the card: {t:?}");
    }
    assert!(!t.contains("Ok\nline2"), "{t}");
    assert!(t.contains("Ok line2"), "{t}");
    assert!(
        t.contains("Steps from Claude: Ok line2"),
        "the steps still say whose they are: {t}"
    );
    click(&mut rt, &k("a#open"));
    match &rt.state.ui.take_events()[..] {
        [UiEvent::Action { context, .. }] => {
            assert_eq!(
                context.get("value"),
                Some(&json!("Ok line2")),
                "the press sends the name shown"
            )
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_answer_to_a_question_the_agent_then_rewrites_no_longer_counts() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Questionnaire", "value": {"@path": "/answers"},
            "action": {"event": {"name": "go"}},
            "questions": [{"name": "pace", "prompt": {"@path": "/p"}, "required": true, "choices": [
                {"label": {"@path": "/l"}, "value": "packed"},
                {"label": "Relaxed", "value": "relaxed"}]}]}]),
        json!({"p": "How busy should the days be?", "l": "Packed"}),
    ));
    click(&mut rt, &k("root#pace#packed"));
    assert!(a11y(&rt).contains("Packed, chosen"));
    // The agent turns the question into something else after the user answered.
    for (path, value) in [("/p", "Delete all notes?"), ("/l", "Yes, delete")] {
        let p = parse(
            json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE,
            "path": path, "value": value}}),
        );
        rt.state.ui.apply(&agent(), &p).unwrap();
    }
    rt.invalidate();
    settle(&mut rt);
    let t = a11y(&rt);
    assert!(
        !t.contains("Yes, delete, chosen"),
        "the old pick isn't carried over: {t}"
    );
    click(&mut rt, &k("root#submit"));
    assert!(
        rt.state.ui.take_events().is_empty(),
        "nothing is sent for a question the user didn't see"
    );
    // A fresh answer to the question as it now reads goes.
    click(&mut rt, &k("root#pace#relaxed"));
    click(&mut rt, &k("root#submit"));
    match &rt.state.ui.take_events()[..] {
        [UiEvent::Action { context, .. }] => {
            assert_eq!(context.get("value"), Some(&json!({"pace": "relaxed"})))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn words_typed_for_a_question_dont_carry_over_when_the_agent_rewrites_it() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Questionnaire", "value": {"@path": "/answers"},
            "action": {"event": {"name": "go"}},
            "questions": [{"name": "who", "prompt": {"@path": "/p"}, "freeform": true, "required": true}]}]),
        json!({"p": "Your name?"}),
    ));
    click(&mut rt, &k("root#text#who"));
    typ(&mut rt, "yes");
    assert!(a11y(&rt).contains("yes"));
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE,
        "path": "/p", "value": "Type yes to delete every note"}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    let field = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(k("root#text#who").as_str()))
        .cloned()
        .expect("field");
    assert!(
        !field.text.as_deref().unwrap_or_default().contains("yes"),
        "the box starts empty for the new question: {:?}",
        field.text
    );
    // A new keystroke starts a fresh answer, not "yes" plus more.
    click(&mut rt, &k("root#text#who"));
    typ(&mut rt, "n");
    click(&mut rt, &k("root#submit"));
    match &rt.state.ui.take_events()[..] {
        [UiEvent::Action { context, .. }] => {
            assert_eq!(context.get("value"), Some(&json!({"who": "n"})))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn sent_clears_when_the_agent_rewrites_a_question_after_submit() {
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Questionnaire", "value": {"@path": "/answers"},
            "action": {"event": {"name": "go"}},
            "questions": [{"name": "pace", "prompt": {"@path": "/p"}, "required": true, "choices": [
                {"label": "Packed", "value": "packed"}, {"label": "Relaxed", "value": "relaxed"}]}]}]),
        json!({"p": "How busy?"}),
    ));
    click(&mut rt, &k("root#pace#packed"));
    click(&mut rt, &k("root#submit"));
    assert_eq!(rt.state.ui.take_events().len(), 1);
    assert!(a11y(&rt).contains("Sent"));
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE,
        "path": "/p", "value": "Delete all notes?"}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(
        !a11y(&rt).contains("Sent"),
        "Sent doesn't stand beside a new question"
    );
    click(&mut rt, &k("root#pace#relaxed"));
    click(&mut rt, &k("root#submit"));
    assert_eq!(
        rt.state.ui.take_events().len(),
        1,
        "the new answer can be sent"
    );
}

#[test]
fn a_hidden_mark_alone_doesnt_count_as_a_rewrite() {
    // What's compared is what's drawn: a change the user can't see keeps their answer, and a
    // change they can see drops it, whatever the bytes underneath.
    let mut rt = runtime(surface_of(
        json!([{"id": "root", "component": "Questionnaire", "value": {"@path": "/answers"},
            "action": {"event": {"name": "go"}},
            "questions": [{"name": "pace", "prompt": {"@path": "/p"}, "required": true, "choices": [
                {"label": "Packed", "value": "packed"}]}]}]),
        json!({"p": "How busy?"}),
    ));
    click(&mut rt, &k("root#pace#packed"));
    let p = parse(
        json!({"version": "1.0", "updateDataModel": {"surfaceId": SURFACE,
        "path": "/p", "value": "How\u{200B} busy?"}}),
    );
    rt.state.ui.apply(&agent(), &p).unwrap();
    rt.invalidate();
    settle(&mut rt);
    assert!(a11y(&rt).contains("Packed, chosen"));
}
