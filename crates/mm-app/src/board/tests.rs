//! Tests of reading a note as a board, the user's changes and an agent's layouts, on lines alone.

use mm_ui::board::CardSpec;
use mm_ui::{BoardEdit, CardAt, ColumnSpec};
use rune::{Mark, MarkRange};

use super::arrange::{MAX_CARD_TEXT, MAX_TITLE, arrange, checked, missing};
use super::lines::{Line, doc_of, lines_of};
use super::note::{Note, apply, task_of, view};
use crate::editor::Editor;
use crate::editor::markdown::{Doc, task_id};

fn lines(md: &str) -> Vec<Line> {
    lines_of(&Doc::from_edit(&Editor::from_markdown(md).doc))
}

fn md(lines: &[Line]) -> String {
    let ed = Editor {
        doc: doc_of(lines).into_edit(),
        cell: Default::default(),
        pressed_picture: None,
        under_table: None,
    };
    ed.to_markdown()
}

const TRIP: &str = "Trip\n\nPacking for Lisbon.\n\n## To do\n- [ ] Book flights\n- Pack bags\n    - socks\n\n## Done\n- Renew passport\n";

#[test]
fn lines_round_trip_through_the_editor_model() {
    for text in [
        TRIP,
        "",
        "One line",
        "Title\n\n**bold** and `code`\n\n```\nx\n```\n",
        "a\\\nb\n",
    ] {
        let doc = Doc::from_edit(&Editor::from_markdown(text).doc);
        assert_eq!(doc_of(&lines_of(&doc)), doc, "{text:?}");
    }
}

#[test]
fn reading_and_writing_a_note_changes_nothing() {
    for text in [
        TRIP,
        "Title\n## A\n## B\n- x",
        "Only a title",
        "T\n- loose\n- items\n",
    ] {
        let l = lines(text);
        assert_eq!(Note::read(&l).write(), l, "{text:?}");
    }
}

#[test]
fn headings_are_columns_and_list_items_are_cards() {
    let v = view(&lines(TRIP), None);
    assert_eq!(v.columns.len(), 2);
    assert_eq!(v.columns[0].title, "To do");
    let cards: Vec<_> = v.columns[0].cards.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(cards, ["Book flights", "Pack bags"]);
    assert_eq!(v.columns[0].cards[0].done, Some(false));
    assert_eq!(v.columns[0].cards[1].done, None);
    assert_eq!(
        v.columns[0].cards[1].more, 1,
        "the nested item moves with it"
    );
    assert_eq!(v.columns[1].cards[0].text, "Renew passport");
}

#[test]
fn the_title_is_never_a_column() {
    let v = view(&lines("# Plan\n## A\n- x\n## B"), None);
    let titles: Vec<_> = v.columns.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["A", "B"]);
}

#[test]
fn deeper_headings_stay_inside_a_column() {
    let v = view(&lines("T\n## A\n### Notes\n- x\n## B"), None);
    assert_eq!(v.columns.len(), 2);
    assert_eq!(v.columns[0].cards[0].text, "x");
}

fn at(column: usize, card: usize, text: &str) -> CardAt {
    CardAt {
        column,
        card,
        text: text.into(),
    }
}

#[test]
fn moving_a_card_moves_its_lines() {
    let l = lines(TRIP);
    let out = apply(
        &l,
        &BoardEdit::Move {
            card: at(0, 1, "Pack bags"),
            column: 1,
            title: "Done".into(),
            index: 0,
        },
        9,
    )
    .unwrap();
    assert_eq!(
        md(&out),
        "Trip\n\nPacking for Lisbon.\n\n## To do\n- [ ] Book flights\n\n## Done\n- Pack bags\n    - socks\n- Renew passport\n"
    );
}

#[test]
fn moving_within_a_column_and_to_the_end() {
    let l = lines("T\n## A\n- one\n- two\n- three\n## B\n");
    let mv = |card: usize, text: &str, column, index| {
        md(&apply(
            &l,
            &BoardEdit::Move {
                card: at(0, card, text),
                column,
                title: ["A", "B"][column].into(),
                index,
            },
            1,
        )
        .unwrap())
    };
    assert_eq!(mv(0, "one", 0, 2), "T\n## A\n- two\n- one\n- three\n## B\n");
    assert_eq!(
        mv(2, "three", 0, 0),
        "T\n## A\n- three\n- one\n- two\n## B\n"
    );
    assert_eq!(
        mv(0, "one", 1, usize::MAX),
        "T\n## A\n- two\n- three\n## B\n- one\n"
    );
    assert!(
        apply(
            &l,
            &BoardEdit::Move {
                card: at(0, 0, "one"),
                column: 0,
                title: "A".into(),
                index: 1
            },
            1
        )
        .is_none(),
        "dropping a card where it is changes nothing"
    );
}

#[test]
fn a_stale_card_or_column_changes_nothing() {
    let l = lines(TRIP);
    let stale = BoardEdit::Move {
        card: at(0, 1, "Something else"),
        column: 1,
        title: "Done".into(),
        index: 0,
    };
    assert!(apply(&l, &stale, 1).is_none());
    let gone = BoardEdit::Move {
        card: at(0, 1, "Pack bags"),
        column: 7,
        title: "Done".into(),
        index: 0,
    };
    assert!(apply(&l, &gone, 1).is_none());
    let renamed = BoardEdit::Move {
        card: at(0, 1, "Pack bags"),
        column: 1,
        title: "Finished".into(),
        index: 0,
    };
    assert!(
        apply(&l, &renamed, 1).is_none(),
        "a column renamed since the board was drawn"
    );
    assert!(
        apply(
            &l,
            &BoardEdit::Rename {
                column: 0,
                old: "Nope".into(),
                title: "X".into()
            },
            1
        )
        .is_none()
    );
}

#[test]
fn new_cards_look_like_their_column() {
    let l = lines(TRIP);
    let add = |column, text: &str| {
        md(&apply(
            &l,
            &BoardEdit::Add {
                column,
                title: ["To do", "Done"][column].into(),
                text: text.into(),
            },
            5,
        )
        .unwrap())
    };
    assert!(add(0, "Pack bags").contains("- Pack bags\n    - socks\n- Pack bags\n"));
    assert!(add(1, " Get euros ").ends_with("- Renew passport\n- Get euros\n"));
    let tasks = lines("T\n## A\n- [ ] one\n");
    let out = apply(
        &tasks,
        &BoardEdit::Add {
            column: 0,
            title: "A".into(),
            text: "two".into(),
        },
        2,
    )
    .unwrap();
    assert_eq!(md(&out), "T\n## A\n- [ ] one\n- [ ] two\n");
    assert_eq!(task_of(&out, &at(0, 1, "two")), Some(task_id(2, false)));
}

#[test]
fn editing_keeps_the_checkbox() {
    let l = lines(TRIP);
    let out = apply(
        &l,
        &BoardEdit::Edit {
            card: at(0, 0, "Book flights"),
            text: "Book flights to Lisbon".into(),
        },
        1,
    )
    .unwrap();
    assert!(md(&out).contains("- [ ] Book flights to Lisbon\n"));
}

#[test]
fn cards_with_images_or_answers_aren_t_retyped() {
    let mut l = lines("T\n## A\n- see x\n");
    l[2].text.push('▦');
    let n = l[2].text.len();
    l[2].marks.push(MarkRange::new(
        n - "▦".len()..n,
        Mark::Pill("answer:1".into()),
    ));
    let v = view(&l, None);
    assert!(!v.columns[0].cards[0].editable);
    assert_eq!(v.columns[0].cards[0].text, "see x");
    let edit = BoardEdit::Edit {
        card: at(0, 0, "see x"),
        text: "y".into(),
    };
    assert!(apply(&l, &edit, 1).is_none());
}

#[test]
fn columns_are_added_and_renamed() {
    let l = lines("T\n- a");
    let out = apply(
        &l,
        &BoardEdit::AddColumn {
            title: "Later".into(),
        },
        1,
    )
    .unwrap();
    assert_eq!(md(&out), "T\n- a\n\n## Later\n");
    let out = apply(
        &out,
        &BoardEdit::Rename {
            column: 1,
            old: "Later".into(),
            title: "Someday".into(),
        },
        1,
    )
    .unwrap();
    assert_eq!(md(&out), "T\n- a\n\n## Someday\n");
    assert!(
        apply(
            &out,
            &BoardEdit::Rename {
                column: 0,
                old: String::new(),
                title: "X".into()
            },
            1
        )
        .is_none(),
        "items before the first heading have no heading to rename"
    );
}

#[test]
fn items_before_the_first_heading_are_a_column_too() {
    let l = lines("T\n- a\n- b\n## Later\n- c\n");
    let v = view(&l, None);
    assert_eq!(v.columns.len(), 2);
    assert_eq!(v.columns[0].title, "");
    let mv = BoardEdit::Move {
        card: at(0, 1, "b"),
        column: 1,
        title: "Later".into(),
        index: 0,
    };
    assert_eq!(
        md(&apply(&l, &mv, 1).unwrap()),
        "T\n- a\n## Later\n- b\n- c\n"
    );
    let back = BoardEdit::Move {
        card: at(1, 0, "c"),
        column: 0,
        title: String::new(),
        index: 0,
    };
    assert_eq!(
        md(&apply(&l, &back, 1).unwrap()),
        "T\n- c\n- a\n- b\n## Later\n"
    );
}

fn spec(cols: &[(&str, &[&str])]) -> Vec<ColumnSpec> {
    cols.iter()
        .map(|(t, cards)| ColumnSpec {
            key: t.to_lowercase(),
            title: t.to_string(),
            cards: cards
                .iter()
                .map(|c| CardSpec {
                    key: c.to_lowercase(),
                    text: c.to_string(),
                })
                .collect(),
        })
        .collect()
}

#[test]
fn a_layout_only_reorders_what_the_note_has() {
    let l = lines("Groceries\n\n- [ ] oat milk\n- [ ] coffee beans\n- [x] lemons\n");
    let layout = spec(&[
        ("To buy", &["Oat milk", "Coffee beans"]),
        ("Bought", &["lemons"]),
    ]);
    assert!(
        arrange(&l, &layout, false).is_none(),
        "no headings are written until the user asks"
    );
    assert_eq!(
        missing(&l, &layout).0,
        ["To buy", "Bought"],
        "they're offered instead"
    );
    let out = arrange(&l, &layout, true).unwrap();
    assert_eq!(
        md(&out),
        "Groceries\n\n## To buy\n- [ ] oat milk\n- [ ] coffee beans\n\n## Bought\n- [x] lemons\n"
    );
    assert!(arrange(&out, &layout, true).is_none(), "already arranged");
}

#[test]
fn cards_the_note_lacks_are_offered_not_written() {
    let l = lines(TRIP);
    let layout = spec(&[
        ("Done", &["Renew passport", "Book flights"]),
        ("Doing", &["Pack bags", "Get euros"]),
    ]);
    let out = arrange(&l, &layout, false).unwrap();
    assert_eq!(
        md(&out),
        "Trip\n\nPacking for Lisbon.\n\n## Done\n- Renew passport\n- [ ] Book flights\n\n## To do\n- Pack bags\n    - socks\n"
    );
    assert_eq!(
        missing(&out, &layout),
        (vec!["Doing".to_string()], vec![vec![], vec![]])
    );
    let out = arrange(&l, &layout, true).unwrap();
    assert_eq!(
        md(&out),
        "Trip\n\nPacking for Lisbon.\n\n## Done\n- Renew passport\n- [ ] Book flights\n\n## Doing\n- Pack bags\n    - socks\n\n## To do\n"
    );
    assert!(
        !md(&out).contains("euros"),
        "a card the note lacks isn't added"
    );
    let named = spec(&[("Done", &["Renew passport", "Get euros", "get Euros"])]);
    assert_eq!(
        missing(&l, &named).1,
        vec![vec![], vec!["Get euros".to_string()]]
    );
}

#[test]
fn an_oversized_or_repeated_layout() {
    let l = lines(TRIP);
    let many: Vec<(String, Vec<&str>)> = (0..=mm_ui::board::MAX_COLUMNS)
        .map(|i| (format!("C{i}"), vec![]))
        .collect();
    let many: Vec<(&str, &[&str])> = many
        .iter()
        .map(|(t, c)| (t.as_str(), c.as_slice()))
        .collect();
    assert!(checked(&spec(&many)).is_none());
    assert!(arrange(&l, &spec(&many), true).is_none());
    let long = "x".repeat(MAX_TITLE + 1);
    assert!(checked(&spec(&[(long.as_str(), &[])])).is_none());
    let long_card = "y".repeat(MAX_CARD_TEXT + 1);
    assert!(checked(&spec(&[("Done", &[long_card.as_str()])])).is_none());
    // The same title twice: the first one counts, and a card is used once.
    let twice = spec(&[
        ("Done", &["Book flights", "Book flights"]),
        ("done", &["Pack bags"]),
    ]);
    assert_eq!(checked(&twice).unwrap().len(), 1);
    let out = md(&arrange(&l, &twice, false).unwrap());
    assert_eq!(out.matches("Book flights").count(), 1);
    assert!(out.contains("## To do\n- Pack bags\n"));
}

/// A note with everything a board might move or step around.
const TRICKY: &str = concat!(
    "Trip plan\n",
    "\n",
    "Lead text before any list.\n",
    "* loose item\n",
    "\n",
    "## To do\n",
    "- [ ] Book flights\n",
    "3. Pack bags\n",
    "    1. socks\n",
    "4. Charge camera\n",
    "```rust\n",
    "fn main() {}\n",
    "```\n",
    "- See the map\n",
    "![map](files/map.png)\n",
    "Why these first: they need a deposit.\n",
    "- **Ask** the hotel about *late* check-in\n",
    "\n",
    "A note under the list.\n",
    "\n",
    "## Done\n",
    "- Renew passport\n",
    "[ticket.pdf](files/ticket.pdf)\n",
    "```a2ui\n",
    "{\"version\": \"1.0\"}\n",
    "```\n",
    "> a quote\n",
    "## Later\n",
    "- someday\n",
    "7. try the tram\n",
    "8. see Belem\n",
);

/// Each line of `text` with how often it appears; blank lines are spacing and left out.
fn counted(text: &str) -> std::collections::BTreeMap<&str, usize> {
    let mut m = std::collections::BTreeMap::new();
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        *m.entry(l).or_insert(0) += 1;
    }
    m
}

fn canonical(md: &str) -> String {
    Editor::from_markdown(md).to_markdown()
}

/// `doc` as the file would be saved over `original`.
fn saved(original: &str, ed: &Editor) -> String {
    let s = crate::merge::Saved::new(original.into(), canonical);
    crate::merge::text_to_save(&s, &ed.to_markdown(), canonical)
}

#[test]
fn every_line_survives_a_layout_moves_an_edit_and_the_save() {
    let mut ed = Editor::from_markdown(TRICKY);
    let lines_now = |ed: &Editor| lines_of(&Doc::from_edit(&ed.doc));
    // The agent's layout: Done first, some cards moved, one it made up, a column it made up.
    let layout = spec(&[
        (
            "Done",
            &["Charge camera", "Renew passport", "Invented card"],
        ),
        ("To do", &["See the map", "Book flights"]),
        ("Invented column", &["loose item"]),
    ]);
    let out = arrange(&lines_now(&ed), &layout, false).unwrap();
    assert!(ed.replace_doc(doc_of(&out)));
    let text = saved(TRICKY, &ed);
    assert_eq!(
        counted(&text),
        counted(TRICKY),
        "a layout only moves lines\n{text}"
    );
    assert!(
        !text.contains("Invented"),
        "nothing the agent made up is written"
    );
    assert!(
        text.contains("4. Charge camera\n```rust\nfn main() {}\n```\n"),
        "{text}"
    );
    assert!(
        text.contains("- See the map\n![map](files/map.png)\n"),
        "{text}"
    );
    assert!(
        text.contains("## Later\n- someday\n7. try the tram\n"),
        "{text}"
    );

    // The user moves a card back, and back again across columns.
    let v = view(&lines_now(&ed), None);
    let done = v.columns.iter().position(|c| c.title == "Done").unwrap();
    let later = v.columns.iter().position(|c| c.title == "Later").unwrap();
    let k = v.columns[done]
        .cards
        .iter()
        .position(|c| c.text == "Charge camera")
        .unwrap();
    let mv = BoardEdit::Move {
        card: at(done, k, "Charge camera"),
        column: later,
        title: "Later".into(),
        index: 0,
    };
    let out = apply(&lines_now(&ed), &mv, ed.next_task_number()).unwrap();
    assert!(ed.replace_doc(doc_of(&out)));
    let text = saved(TRICKY, &ed);
    assert_eq!(
        counted(&text),
        counted(TRICKY),
        "a move only moves lines\n{text}"
    );
    assert!(
        text.contains("## Later\n4. Charge camera\n```rust\n"),
        "the item keeps its number and its code block its language\n{text}"
    );

    // The first item of a numbered list moves out: the list left behind still starts at 7.
    let v = view(&lines_now(&ed), None);
    let later = v.columns.iter().position(|c| c.title == "Later").unwrap();
    let todo = v.columns.iter().position(|c| c.title == "To do").unwrap();
    let k = v.columns[later]
        .cards
        .iter()
        .position(|c| c.text == "try the tram")
        .unwrap();
    let mv = BoardEdit::Move {
        card: at(later, k, "try the tram"),
        column: todo,
        title: "To do".into(),
        index: usize::MAX,
    };
    let out = apply(&lines_now(&ed), &mv, ed.next_task_number()).unwrap();
    assert!(ed.replace_doc(doc_of(&out)));
    let text = saved(TRICKY, &ed);
    let mut renumbered = counted(TRICKY);
    renumbered.remove("8. see Belem");
    renumbered.insert("7. see Belem", 1);
    assert_eq!(counted(&text), renumbered, "{text}");
    assert!(text.contains("- someday\n7. see Belem\n"), "{text}");
    assert!(
        text.contains("7. try the tram\n"),
        "the item keeps its number: {text}"
    );
    assert_eq!(canonical(&text), ed.to_markdown());

    // An edit changes one line and nothing else.
    let v = view(&lines_now(&ed), None);
    let todo = v.columns.iter().position(|c| c.title == "To do").unwrap();
    let k = v.columns[todo]
        .cards
        .iter()
        .position(|c| c.text == "Book flights")
        .unwrap();
    let edit = BoardEdit::Edit {
        card: at(todo, k, "Book flights"),
        text: "Book flights to Lisbon".into(),
    };
    let out = apply(&lines_now(&ed), &edit, ed.next_task_number()).unwrap();
    assert!(ed.replace_doc(doc_of(&out)));
    let text = saved(TRICKY, &ed);
    let mut want = renumbered;
    want.remove("- [ ] Book flights");
    want.insert("- [ ] Book flights to Lisbon", 1);
    assert_eq!(counted(&text), want, "{text}");
    assert_eq!(
        canonical(&text),
        ed.to_markdown(),
        "the file reads back as the board"
    );
}

#[test]
fn styled_cards_are_moved_but_not_retyped() {
    let l = lines("T\n## A\n- **Ask** the hotel\n## B\n");
    let v = view(&l, None);
    assert!(
        !v.columns[0].cards[0].editable,
        "retyping would drop the bold"
    );
    let edit = BoardEdit::Edit {
        card: at(0, 0, "Ask the hotel"),
        text: "x".into(),
    };
    assert!(apply(&l, &edit, 1).is_none());
}

#[test]
fn untouched_columns_stay_byte_for_byte() {
    // A column the layout doesn't change keeps its text where it was.
    let l = lines("T\n## A\n- a\nnote\n- b\n## B\n- c");
    let out = md(&arrange(&l, &spec(&[("B", &["c"])]), false).unwrap());
    assert!(out.contains("## A\n- a\nnote\n- b"), "{out}");
    assert!(out.find("## B").unwrap() < out.find("## A").unwrap());
}

#[test]
fn text_after_a_list_stays_put_when_its_cards_move() {
    let l = lines("T\n\n- a\n- b\n    - b2\n\nAsk this\n");
    let out = arrange(&l, &spec(&[("Later", &["b"])]), true).unwrap();
    assert_eq!(
        md(&out),
        "T\n\n- a\n\nAsk this\n\n## Later\n- b\n    - b2\n"
    );
    let l = lines("T\n\n- a\n\nAsk this\n");
    let out = arrange(&l, &spec(&[("Later", &["a"])]), true).unwrap();
    assert_eq!(
        md(&out),
        "T\n\nAsk this\n\n## Later\n- a\n",
        "one blank line, not two"
    );
    let l = lines("T\n## A\nWhy these.\n- a\n\nA note under the list.\n\n## B\n- b\n");
    let mv = BoardEdit::Move {
        card: at(0, 0, "a"),
        column: 1,
        title: "B".into(),
        index: 9,
    };
    assert_eq!(
        md(&apply(&l, &mv, 1).unwrap()),
        "T\n## A\nWhy these.\n\nA note under the list.\n\n## B\n- b\n- a\n"
    );
    let add = BoardEdit::Add {
        column: 0,
        title: "A".into(),
        text: "c".into(),
    };
    assert_eq!(
        md(&apply(&l, &add, 1).unwrap()),
        "T\n## A\nWhy these.\n- a\n- c\n\nA note under the list.\n\n## B\n- b\n"
    );
}

#[test]
fn a_card_goes_into_an_empty_column_before_its_blank_lines() {
    let l = lines("T\n## A\n- a\n## B\nNothing yet.\n\n## C\n");
    let mv = BoardEdit::Move {
        card: at(0, 0, "a"),
        column: 1,
        title: "B".into(),
        index: 0,
    };
    assert_eq!(
        md(&apply(&l, &mv, 1).unwrap()),
        "T\n## A\n## B\nNothing yet.\n- a\n\n## C\n"
    );
}

#[test]
fn undo_takes_a_board_change_back_whole() {
    let mut ed = Editor::from_markdown(TRIP);
    let before = Doc::from_edit(&ed.doc);
    let out = apply(
        &lines_of(&before),
        &BoardEdit::Move {
            card: at(0, 0, "Book flights"),
            column: 1,
            title: "Done".into(),
            index: 0,
        },
        1,
    )
    .unwrap();
    assert!(ed.replace_doc(doc_of(&out)));
    assert!(ed.to_markdown().contains("## Done\n- [ ] Book flights\n"));
    assert!(
        !ed.replace_doc(doc_of(&out)),
        "the same doc again is no edit"
    );
    ed.doc.undo();
    assert_eq!(
        Doc::from_edit(&ed.doc),
        before,
        "marks, blocks and text come back"
    );
}

#[test]
fn an_arrangement_with_nothing_new_changes_nothing() {
    let l = lines(TRIP);
    assert!(
        arrange(
            &l,
            &spec(&[
                ("To do", &["Book flights", "Pack bags"]),
                ("Done", &["Renew passport"])
            ]),
            true
        )
        .is_none()
    );
    let tight = lines("T\n## A\n\n- x\n## B\n- y");
    assert!(arrange(&tight, &spec(&[("A", &["x"]), ("B", &["y"])]), true).is_none());
}
