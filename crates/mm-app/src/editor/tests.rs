//! Markdown round trips, and the editor driven headless through `rune::Runtime`.

use super::markdown::{Doc, doc_to_markdown, markdown_to_doc, parse_inline, task_id};
use super::test_support::{self, S, md_round_trip};
use super::*;
use rune::{Key, MarkRange, Mods, Runtime};

// ---------------------------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------------------------

fn doc_round_trip(doc: Doc) {
    let md = doc_to_markdown(&doc, &|_, _| None);
    let back = markdown_to_doc(&md);
    assert_eq!(
        back, doc,
        "editor -> Markdown -> editor changed the note; Markdown was:\n{md}"
    );
}

const LH: f32 = 22.0;

fn m(r: std::ops::Range<usize>, mark: Mark) -> MarkRange {
    MarkRange::new(r, mark)
}

#[test]
fn the_sample_note_round_trips() {
    md_round_trip(crate::SAMPLE);
}

#[test]
fn every_block_kind_round_trips() {
    md_round_trip(
        "# Title\n## Heading\n### Subheading\n#### Four\n##### Five\n###### Six\n\
         Body text\n\n- one\n- two\n    - nested\n        - deeper\n- back\n\
         1. first\n2. second\n    1. inner\n    2. inner two\n3. third\n\
         - [ ] open task\n- [x] done task\n\n```\nfn main() {}\n\n    indented\n```\nafter\n",
    );
}

#[test]
fn inline_marks_round_trip() {
    md_round_trip("Some **bold**, *italic*, ***both***, `code` and **bold with `code` in it**.\n");
    md_round_trip("**a***b* and *a***b** and **a*b*c**\n");
    md_round_trip("Literal \\*stars\\*, \\_underscores\\_, a \\` tick and a back\\\\slash\n");
    md_round_trip("``a ` tick``, `` `edge` `` and ` `\n");
}

#[test]
fn soft_breaks_round_trip() {
    md_round_trip(
        "first line\\\nsame paragraph\n- item\\\n  more of the item\n1. one\\\n   more of one\n- [ ] task\\\n      more task\n",
    );
}

#[test]
fn text_that_looks_like_markdown_stays_text() {
    // Each of these paragraphs would read as a block if written as is.
    for text in [
        "# not a heading",
        "- not a bullet",
        "+ not a bullet",
        "1. not numbered",
        "12) not numbered",
        "> not a quote",
        "```not a fence",
        "~~~",
        "---",
        "===",
        "   - indented dash",
        "ends with a backslash\\",
    ] {
        let doc = Doc {
            text: text.to_owned(),
            marks: vec![],
            blocks: vec![Block::Paragraph],
            soft_breaks: vec![],
        };
        doc_round_trip(doc);
    }
    // A bullet whose text starts like a task box stays a bullet.
    doc_round_trip(Doc {
        text: "[ ] not a task".into(),
        marks: vec![],
        blocks: vec![Block::Bullet(0)],
        soft_breaks: vec![],
    });
}

#[test]
fn tasks_are_pills_with_their_state_in_the_id() {
    let doc = markdown_to_doc("- [ ] milk\n- [x] eggs\n");
    assert_eq!(doc.text, format!("{TASK_OPEN}milk\n{TASK_DONE}eggs"));
    assert_eq!(doc.blocks, vec![Block::Paragraph, Block::Paragraph]);
    let pills: Vec<_> = doc.marks.iter().filter_map(|m| m.mark.pill_id()).collect();
    assert_eq!(pills, vec![task_id(1, false), task_id(2, true)]);
}

#[test]
fn marks_round_trip_from_the_editor_side() {
    let text = "plain bold italic code end";
    doc_round_trip(Doc {
        text: text.into(),
        marks: vec![
            m(6..10, Mark::Bold),
            m(6..17, Mark::Italic),
            m(18..22, Mark::Code),
        ],
        blocks: vec![Block::Paragraph],
        soft_breaks: vec![],
    });
    // Bold that covers a code span, and code with stars inside.
    doc_round_trip(Doc {
        text: "x **y** z".into(),
        marks: vec![m(0..9, Mark::Bold), m(2..7, Mark::Code)],
        blocks: vec![Block::Heading(2)],
        soft_breaks: vec![],
    });
}

/// A small deterministic generator (no extra crates): random notes made of the editor's formats,
/// with marks on word boundaries, must come back from Markdown exactly.
#[test]
fn random_notes_round_trip() {
    let mut seed: u64 = 0x5eed_1234_abcd;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let words = [
        "notes",
        "Lisbon",
        "tram",
        "café",
        "x*y",
        "a_b",
        "`tick`",
        "#tag",
        "1.",
        "-",
        "[ ]",
        "back\\",
        "ünïcode",
        "日本",
        "plain",
        "(paren)",
        "end.",
        "[x](y.png)",
        "![z](w%20v.pdf)",
        "](",
        "[",
    ];
    let mut checked = 0;
    for _ in 0..2000 {
        let mut doc = Doc::default();
        let lines = 1 + next(8) as usize;
        let mut in_list = false;
        let mut task_n = 0;
        for li in 0..lines {
            if li > 0 {
                doc.text.push('\n');
            }
            let start = doc.text.len();
            let block = match next(9) {
                0 => Block::Heading(1 + next(3) as u8),
                1 | 2 => {
                    let l = if in_list { next(2) as u8 } else { 0 };
                    Block::Bullet(l)
                }
                3 => {
                    let l = if in_list { next(2) as u8 } else { 0 };
                    Block::Numbered(l)
                }
                4 => Block::Code,
                _ => Block::Paragraph,
            };
            in_list = block.is_list();
            if block == Block::Paragraph && next(4) == 0 {
                task_n += 1;
                let done = next(2) == 0;
                let label = if done { TASK_DONE } else { TASK_OPEN };
                doc.text.push_str(label);
                doc.marks.push(m(
                    start..start + label.len(),
                    Mark::Pill(task_id(task_n, done)),
                ));
            }
            let n_words = next(5) as usize;
            for w in 0..n_words {
                if w > 0 {
                    doc.text.push(' ');
                }
                let ws = doc.text.len();
                let word = words[next(words.len() as u64) as usize];
                // Text must not start with a space-only or empty line oddity: words never do.
                doc.text.push_str(word);
                if block != Block::Code {
                    let wr = ws..doc.text.len();
                    match next(8) {
                        0 => doc.marks.push(m(wr, Mark::Bold)),
                        1 => doc.marks.push(m(wr, Mark::Italic)),
                        2 => doc.marks.push(m(wr, Mark::Code)),
                        3 => doc.marks.push(m(wr, Mark::Underline)),
                        4 => doc.marks.push(m(wr, Mark::Strike)),
                        _ => {}
                    }
                }
            }
            doc.blocks.push(block);
        }
        // Words that start or end with punctuation next to a mark edge can't be expressed in
        // CommonMark (see the module docs); keep the cases the writer promises.
        let expressible = doc.marks.iter().all(|mr| {
            if !matches!(mr.mark, Mark::Bold | Mark::Italic) {
                return true;
            }
            let inner = &doc.text[mr.start..mr.end];
            let first = inner.chars().next().unwrap_or(' ');
            let last = inner.chars().last().unwrap_or(' ');
            !first.is_ascii_punctuation() && !last.is_ascii_punctuation()
        });
        if !expressible {
            continue;
        }
        // Now and then a bold or italic run over several words of one line, overlapping others.
        if next(3) == 0 {
            let line_start = doc.text.rfind('\n').map_or(0, |i| i + 1);
            let line = doc.text[line_start..].to_owned();
            let starts: Vec<usize> = line
                .match_indices(' ')
                .map(|(i, _)| line_start + i + 1)
                .collect();
            if starts.len() >= 2 && *doc.blocks.last().unwrap_or(&Block::Code) != Block::Code {
                let a = starts[0];
                let b = starts[starts.len() - 1] - 1;
                let kind = if next(2) == 0 {
                    Mark::Bold
                } else {
                    Mark::Italic
                };
                doc.marks
                    .retain(|mr| !(mr.mark == kind && mr.start < b && a < mr.end));
                if !doc.text[a..b].starts_with(|c: char| c.is_ascii_punctuation())
                    && !doc.text[a..b].ends_with(|c: char| c.is_ascii_punctuation())
                {
                    doc.marks.push(m(a..b, kind));
                }
            }
        }
        doc.marks = markdown::normalize_marks(doc.marks);
        doc_round_trip(doc);
        checked += 1;
    }
    assert!(checked > 500, "only {checked} notes were checked");
}

#[test]
fn what_markdown_loses_is_documented() {
    // A numbered list's first number: the editor numbers from 1.
    assert_eq!(
        doc_to_markdown(&markdown_to_doc("3. three\n4. four\n"), &|_, _| None),
        "1. three\n2. four\n"
    );
    // A fence's language tag.
    assert_eq!(
        doc_to_markdown(&markdown_to_doc("```rust\nfn x() {}\n```\n"), &|_, _| None),
        "```\nfn x() {}\n```\n"
    );
    // Bold on edge spaces moves outside the delimiters.
    let doc = Doc {
        text: "a bold b".into(),
        marks: vec![m(1..7, Mark::Bold)],
        blocks: vec![Block::Paragraph],
        soft_breaks: vec![],
    };
    assert_eq!(doc_to_markdown(&doc, &|_, _| None), "a **bold** b\n");
    // An indented task reads as a top-level task.
    assert_eq!(
        doc_to_markdown(&markdown_to_doc("- one\n    - [ ] sub task\n"), &|_, _| {
            None
        }),
        "- one\n- [ ] sub task\n"
    );
}

#[test]
fn markdown_from_elsewhere_reads_sensibly() {
    let doc = markdown_to_doc(
        "Title\r\n* star bullet\r\n  * two-space nested\r\n__strong__ and _em_ and snake_case_name\r\n",
    );
    assert_eq!(
        doc.text,
        "Title\nstar bullet\ntwo-space nested\nstrong and em and snake_case_name"
    );
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph,
            Block::Bullet(0),
            Block::Bullet(1),
            Block::Paragraph
        ]
    );
    let marks: Vec<_> = doc
        .marks
        .iter()
        .map(|m| (&doc.text[m.range()], m.mark.clone()))
        .collect();
    assert_eq!(marks, vec![("strong", Mark::Bold), ("em", Mark::Italic)]);
    // Unclosed things stay literal.
    let (t, marks) = parse_inline("**not closed and `no end");
    assert_eq!(t, "**not closed and `no end");
    assert!(marks.is_empty());
    // An unclosed fence runs to the end.
    let doc = markdown_to_doc("```\ncode");
    assert_eq!(doc.blocks, vec![Block::Code]);
}

#[test]
fn other_pills_go_through_the_callback() {
    let doc = Doc {
        text: "see @ada here".into(),
        marks: vec![m(4..8, Mark::Pill("mention:ada".into()))],
        blocks: vec![Block::Paragraph],
        soft_breaks: vec![],
    };
    assert_eq!(doc_to_markdown(&doc, &|_, _| None), "see @ada here\n");
    let md = doc_to_markdown(&doc, &|id, _| {
        id.strip_prefix("mention:")
            .map(|n| format!("[@{n}](people/{n})"))
    });
    assert_eq!(md, "see [@ada](people/ada) here\n");
}

#[test]
fn an_empty_note_is_an_empty_file() {
    md_round_trip("");
    assert_eq!(Editor::from_markdown("").to_markdown(), "");
    md_round_trip("\n\n");
}

// ---------------------------------------------------------------------------------------------
// The editor, headless
// ---------------------------------------------------------------------------------------------

fn rt(md: &str) -> Runtime<S> {
    let mut rt = test_support::window(md, Box::new(attach::NoFiles), (700.0, 600.0));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<S>) {
    test_support::settle(rt, 10);
}

fn key(rt: &mut Runtime<S>, k: Key, mods: Mods) {
    test_support::key(rt, k, mods, 10);
}

fn typ(rt: &mut Runtime<S>, s: &str) {
    test_support::typ(rt, s, 10);
}

fn cmd(c: char) -> (Key, Mods) {
    (
        Key::Command(c),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    )
}

fn shift_cmd(c: char) -> (Key, Mods) {
    (
        Key::Command(c),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    )
}

fn chord(rt: &mut Runtime<S>, (k, m): (Key, Mods)) {
    key(rt, k, m);
}

fn md(rt: &Runtime<S>) -> String {
    rt.state.ed.to_markdown()
}

fn end(rt: &mut Runtime<S>) {
    let n = rt.state.ed.doc.text.len();
    rt.state.ed.doc.set_caret(n);
    settle(rt);
}

#[test]
fn typing_markdown_at_line_start_formats_the_line() {
    let mut rt = rt("");
    // Return on an empty list item ends the list (Rune's rule, and Notes'), so a blank line
    // after a list takes two more Returns.
    typ(
        &mut rt,
        "# Trip\n## Days\n- one\ntwo\n\n\n1. first\nsecond\n\n\n[] milk\neggs",
    );
    assert_eq!(
        md(&rt),
        "# Trip\n## Days\n- one\n- two\n\n1. first\n2. second\n\n- [ ] milk\n- [ ] eggs\n"
    );
}

#[test]
fn undo_after_a_shortcut_gives_back_what_was_typed() {
    let mut rt = rt("");
    typ(&mut rt, "## ");
    assert_eq!(rt.state.ed.doc.current_block(), Block::Heading(2));
    chord(&mut rt, cmd('z'));
    assert_eq!(rt.state.ed.doc.text, "## ");
    assert_eq!(rt.state.ed.doc.current_block(), Block::Paragraph);
}

#[test]
fn return_on_an_empty_task_ends_the_checklist() {
    let mut rt = rt("- [ ] milk\n");
    end(&mut rt);
    typ(&mut rt, "\n\nafter");
    assert_eq!(md(&rt), "- [ ] milk\nafter\n");
}

#[test]
fn fence_then_return_makes_a_code_block() {
    let mut rt = rt("");
    typ(&mut rt, "```\nlet x = 1;");
    assert_eq!(md(&rt), "```\nlet x = 1;\n```\n");
}

#[test]
fn clicking_a_checkbox_checks_it_and_undo_unchecks() {
    let mut rt = rt("- [ ] milk\n- [ ] eggs\n");
    let before = rt.state.ed.doc.focus;
    // The second line's checkbox: find it from the field's rect and the line height.
    let (x, y, _w, _h) = {
        let r = rt.presented("note").expect("note is drawn").0;
        (r[0], r[1], r[2], r[3])
    };
    let (px, py) = (x + 8.0, y + LH * 1.5);
    rt.pointer_down(px, py);
    rt.pointer_up(px, py);
    settle(&mut rt);
    assert_eq!(md(&rt), "- [ ] milk\n- [x] eggs\n");
    assert_eq!(rt.state.ed.doc.focus, before, "the caret didn't move");
    chord(&mut rt, cmd('z'));
    assert_eq!(md(&rt), "- [ ] milk\n- [ ] eggs\n");
}

#[test]
fn notes_keys_set_blocks_and_tasks() {
    let mut rt = rt("Trip\nmilk\nplan\n");
    rt.state.ed.doc.set_caret(1);
    settle(&mut rt);
    chord(&mut rt, shift_cmd('t'));
    let milk = rt.state.ed.doc.text.find("milk").unwrap();
    rt.state.ed.doc.set_caret(milk + 2);
    settle(&mut rt);
    chord(&mut rt, shift_cmd('l'));
    chord(&mut rt, shift_cmd('u'));
    let plan = rt.state.ed.doc.text.find("plan").unwrap();
    rt.state.ed.doc.set_caret(plan);
    settle(&mut rt);
    chord(&mut rt, shift_cmd('7'));
    assert_eq!(md(&rt), "# Trip\n- [x] milk\n- plan\n");
    chord(&mut rt, shift_cmd('7'));
    chord(&mut rt, shift_cmd('m'));
    assert_eq!(md(&rt), "# Trip\n- [x] milk\n```\nplan\n```\n");
}

#[test]
fn bold_italic_and_code_keys_mark_the_selection() {
    let mut rt = rt("one two three\n");
    rt.state.ed.doc.set_selection(0, 3);
    settle(&mut rt);
    chord(&mut rt, cmd('b'));
    rt.state.ed.doc.set_selection(4, 7);
    settle(&mut rt);
    chord(&mut rt, cmd('i'));
    rt.state.ed.doc.set_selection(8, 13);
    settle(&mut rt);
    chord(&mut rt, cmd('e'));
    assert_eq!(md(&rt), "**one** *two* `three`\n");
}

#[test]
fn underline_strike_and_quote_keys() {
    let mut rt = rt("one two three\nsaid\n");
    rt.state.ed.doc.set_selection(0, 3);
    settle(&mut rt);
    chord(&mut rt, cmd('u'));
    rt.state.ed.doc.set_selection(4, 7);
    settle(&mut rt);
    chord(&mut rt, shift_cmd('x'));
    let said = rt.state.ed.doc.text.find("said").unwrap();
    rt.state.ed.doc.set_caret(said);
    settle(&mut rt);
    chord(&mut rt, cmd('\''));
    assert_eq!(md(&rt), "<u>one</u> ~~two~~ three\n> said\n");
    // ⌘' again takes the quote off, as a list key does.
    chord(&mut rt, cmd('\''));
    assert_eq!(md(&rt), "<u>one</u> ~~two~~ three\nsaid\n");
}

#[test]
fn return_in_a_list_continues_it() {
    let mut rt = rt("- one\n1. first\n");
    let one = rt.state.ed.doc.text.find("one").unwrap() + 3;
    rt.state.ed.doc.set_caret(one);
    settle(&mut rt);
    typ(&mut rt, "\ntwo");
    end(&mut rt);
    typ(&mut rt, "\nsecond");
    assert_eq!(md(&rt), "- one\n- two\n1. first\n2. second\n");
}

#[test]
fn the_tree_names_the_note() {
    let rt = rt(crate::SAMPLE);
    assert!(rt.find("note").is_some());
    let r = rt.presented("note").expect("drawn").0;
    // The sample is taller than one line of text: headings, lists and the code block all lay out.
    assert!(r[3] > 20.0 * LH, "note is {r:?}");
}

#[test]
fn text_that_isnt_a_marker_types_as_is() {
    let mut rt = rt("");
    typ(&mut rt, "1é ##x #- a *b ");
    assert_eq!(rt.state.ed.doc.text, "1é ##x #- a *b ");
    assert_eq!(rt.state.ed.doc.current_block(), Block::Paragraph);
    // A marker typed in the middle of a line stays text too.
    typ(&mut rt, "\nsay - then # ");
    assert_eq!(md(&rt), "1é ##x #- a \\*b \nsay - then # \n");
}

#[test]
fn shortcuts_dont_fire_inside_code_or_headings() {
    let mut rt = rt("```\n\n```\n");
    rt.state.ed.doc.set_caret(0);
    settle(&mut rt);
    typ(&mut rt, "- ");
    assert_eq!(md(&rt), "```\n- \n```\n");
}
