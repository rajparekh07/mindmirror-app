//! Underline, strikethrough and quotes in Markdown, and the Aa menu's picks.

use super::format::LineStyle;
use super::markdown::{Doc, doc_to_markdown, markdown_to_doc};
use super::test_support::md_round_trip;
use super::*;
use rune::{MarkRange, PopupEntry};

fn doc_round_trip(doc: Doc) {
    let md = doc_to_markdown(&doc, &|_, _| None);
    assert_eq!(
        sorted(markdown_to_doc(&md)),
        sorted(doc),
        "Markdown was:\n{md}"
    );
}

/// `doc` with marks on the same text in one order, as the editor doesn't care which comes first.
fn sorted(mut doc: Doc) -> Doc {
    doc.marks
        .sort_by_key(|m| (m.start, m.end, format!("{:?}", m.mark)));
    doc
}

fn m(r: std::ops::Range<usize>, mark: Mark) -> MarkRange {
    MarkRange::new(r, mark)
}

fn para(text: &str, marks: Vec<MarkRange>) -> Doc {
    Doc {
        text: text.into(),
        marks: super::markdown::normalize_marks(marks),
        blocks: vec![Block::Paragraph],
        soft_breaks: vec![],
    }
}

#[test]
fn strikethrough_and_underline_round_trip() {
    md_round_trip("Some ~~gone~~, <u>under</u> and <u>**both** ~~x~~</u> text\n");
    let doc = markdown_to_doc("a ~~b~~ c <u>d</u>\n");
    assert_eq!(doc.text, "a b c d");
    assert_eq!(
        doc.marks,
        vec![m(2..3, Mark::Strike), m(6..7, Mark::Underline)]
    );
    doc_round_trip(para(
        "plain struck under both",
        vec![
            m(6..12, Mark::Strike),
            m(13..18, Mark::Underline),
            m(19..23, Mark::Underline),
            m(19..23, Mark::Bold),
            m(19..23, Mark::Strike),
        ],
    ));
}

#[test]
fn tildes_and_tags_typed_as_text_stay_text() {
    for text in [
        "~~not struck~~",
        "a~~b",
        "~5 minutes",
        "about ~5 min",
        "ends with ~",
        "<u>not underlined</u>",
        "a </u> alone",
        "<b>other tags</b> stay",
    ] {
        doc_round_trip(para(text, vec![]));
    }
    // A single tilde in the middle of a line is written as it is.
    assert_eq!(
        doc_to_markdown(&para("about ~5 min", vec![]), &|_, _| None),
        "about ~5 min\n"
    );
}

#[test]
fn markdown_from_elsewhere_reads_tildes_and_tags_sensibly() {
    // One tilde (GFM allows it) or three aren't strikethrough here; they stay text.
    assert!(markdown_to_doc("~a~ ~~~b~~~\n").marks.is_empty());
    // An unclosed tag stays text, and so does a closing tag with no opener.
    let doc = markdown_to_doc("<u>open and </u>shut</u>\n");
    assert_eq!(doc.text, "open and shut</u>");
    assert_eq!(doc.marks, vec![m(0..9, Mark::Underline)]);
    let doc = markdown_to_doc("<u>never closed\n");
    assert_eq!(doc.text, "<u>never closed");
    assert!(doc.marks.is_empty());
}

#[test]
fn quotes_round_trip() {
    md_round_trip("before\n> a quote with **bold**\n> second line\n>\nafter\n");
    let doc = markdown_to_doc("> one\n>two\n");
    assert_eq!(doc.blocks, vec![Block::Quote, Block::Quote]);
    assert_eq!(doc.text, "one\ntwo");
    // A quote line whose text looks like a marker keeps it as text.
    doc_round_trip(Doc {
        text: "- not a list\n# not a heading\n> not nested".into(),
        marks: vec![],
        blocks: vec![Block::Quote; 3],
        soft_breaks: vec![],
    });
    // A soft break inside a quote.
    doc_round_trip(Doc {
        text: "first\nsame quote".into(),
        marks: vec![],
        blocks: vec![Block::Quote, Block::Quote],
        soft_breaks: vec![1],
    });
}

#[test]
fn a_plain_line_starting_with_a_bracket_is_still_not_a_quote() {
    doc_round_trip(para("> just text", vec![]));
    assert_eq!(
        doc_to_markdown(&para("> just text", vec![]), &|_, _| None),
        "\\> just text\n"
    );
}

fn ed(md: &str) -> Editor {
    let mut ed = Editor::from_markdown(md);
    ed.doc.focused = true;
    ed
}

fn undo(e: &mut Editor) {
    let ev = rune::KeyEvent {
        key: rune::Key::Command('z'),
        mods: rune::Mods {
            cmd: true,
            ..rune::Mods::default()
        },
    };
    e.doc.key(&ev, None);
}

fn picked(menu: &rune::PopupMenu) -> Vec<&str> {
    menu.entries()
        .iter()
        .filter_map(|e| match e {
            PopupEntry::Item(i) if i.is_checked() => Some(i.id()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_aa_menu_shows_the_caret_lines_styles() {
    let mut e = ed("## Plan\n- **milk**\n> said\n");
    e.doc.set_caret(2);
    assert_eq!(e.line_style(), Some(LineStyle::Heading));
    assert_eq!(picked(&e.format_menu()), vec!["heading", "bold"]);
    let milk = e.doc.text.find("milk").unwrap() + 2;
    e.doc.set_caret(milk);
    assert_eq!(e.line_style(), None);
    assert_eq!(picked(&e.format_menu()), vec!["bold", "bulleted"]);
    let said = e.doc.text.find("said").unwrap() + 1;
    e.doc.set_caret(said);
    assert_eq!(picked(&e.format_menu()), vec!["quote"]);
}

#[test]
fn aa_menu_picks_format_the_selection_and_undo() {
    let mut e = ed("Trip\nmilk eggs\nsaid\n");
    e.doc.set_caret(1);
    assert!(e.pick_format("title"));
    let milk = e.doc.text.find("milk").unwrap();
    e.doc.set_selection(milk, milk + 4);
    assert!(e.pick_format("strike"));
    assert!(e.pick_format("underline"));
    e.doc.set_caret(milk);
    assert!(e.pick_format("bulleted"));
    let said = e.doc.text.find("said").unwrap();
    e.doc.set_caret(said);
    assert!(e.pick_format("quote"));
    assert_eq!(e.to_markdown(), "# Trip\n- <u>~~milk~~</u> eggs\n> said\n");
    // Picking a list or the quote again takes it off.
    assert!(e.pick_format("quote"));
    assert_eq!(e.to_markdown(), "# Trip\n- <u>~~milk~~</u> eggs\nsaid\n");
    assert!(e.pick_format("monospaced"));
    assert_eq!(
        e.to_markdown(),
        "# Trip\n- <u>~~milk~~</u> eggs\n```\nsaid\n```\n"
    );
    assert!(!e.pick_format("nonsense"));
    // Each pick is its own undo step.
    undo(&mut e);
    undo(&mut e);
    assert_eq!(e.to_markdown(), "# Trip\n- <u>~~milk~~</u> eggs\n> said\n");
}

#[test]
fn inline_styles_dont_apply_in_code() {
    let mut e = ed("```\ncode\n```\n");
    e.doc.set_selection(0, 4);
    let menu = e.format_menu();
    let bold = menu.find("bold").expect("bold item");
    assert!(!bold.is_enabled());
    assert_eq!(picked(&menu), vec!["monospaced"]);
}

/// What a note's Markdown reads back as must be the text it was written from, and writing that
/// again must give the same file: a mark Markdown can't express is left out, never written as
/// delimiters that come back as text.
fn saves_safely(doc: Doc) -> Doc {
    let md = doc_to_markdown(&doc, &|_, _| None);
    let back = markdown_to_doc(&md);
    assert_eq!(back.text, doc.text, "the text changed; Markdown was:\n{md}");
    assert_eq!(
        doc_to_markdown(&back, &|_, _| None),
        md,
        "a second save changed the file"
    );
    back
}

#[test]
fn bold_with_underline_inside_a_word_round_trips() {
    // 这是重要的: bold, then underline, on 重要.
    let text = "这是重要的";
    let (s, e) = (text.find('重').unwrap(), text.find('的').unwrap());
    let doc = para(text, vec![m(s..e, Mark::Bold), m(s..e, Mark::Underline)]);
    let md = doc_to_markdown(&doc, &|_, _| None);
    assert_eq!(md, "这是<u>**重要**</u>的\n");
    doc_round_trip(doc);
    // Italic too, and with Latin letters right next to the marks.
    doc_round_trip(para(
        "abc",
        vec![m(1..2, Mark::Italic), m(1..2, Mark::Underline)],
    ));
    let doc = para("abcd", vec![m(0..2, Mark::Bold), m(1..2, Mark::Underline)]);
    assert_eq!(doc_to_markdown(&doc, &|_, _| None), "**a**<u>**b**</u>cd\n");
    doc_round_trip(doc);
    // A file from elsewhere with the tag outside keeps it there.
    md_round_trip("<u>**a**</u>b\n");
}

#[test]
fn underlining_a_word_inside_bold_or_italic_keeps_both() {
    let text = "This is very important";
    let (s, e) = (8, 12);
    let doc = para(
        text,
        vec![m(0..text.len(), Mark::Bold), m(s..e, Mark::Underline)],
    );
    assert_eq!(
        doc_to_markdown(&doc, &|_, _| None),
        "**This is <u>very</u> important**\n"
    );
    doc_round_trip(doc);
    let doc = para(
        text,
        vec![m(0..text.len(), Mark::Italic), m(s..e, Mark::Underline)],
    );
    assert_eq!(
        doc_to_markdown(&doc, &|_, _| None),
        "*This is <u>very</u> important*\n"
    );
    doc_round_trip(doc);
    // CJK, with no spaces: 重要 underlined inside an italic sentence.
    let text = "这是重要的";
    let (s, e) = (text.find('重').unwrap(), text.find('的').unwrap());
    let doc = para(
        text,
        vec![m(0..text.len(), Mark::Italic), m(s..e, Mark::Underline)],
    );
    assert_eq!(doc_to_markdown(&doc, &|_, _| None), "*这是<u>重要</u>的*\n");
    doc_round_trip(doc);
    // A file from elsewhere keeps its underline when the line is made italic. (Its `*`s can't
    // open or close next to the tag, so they read as text.)
    let mut doc = markdown_to_doc("a*<u>b</u>*c\n");
    assert_eq!(doc.text, "a*b*c");
    assert_eq!(doc.marks, vec![m(2..3, Mark::Underline)]);
    doc.marks.push(m(0..5, Mark::Italic));
    doc.marks = super::markdown::normalize_marks(doc.marks);
    doc_round_trip(doc);
}

#[test]
fn strikethrough_markdown_cant_write_as_tildes_is_written_as_a_tag() {
    // Strikethrough inside bold in the middle of a word: GFM can't close `~~` or `**` there.
    let text = "这是重要的";
    let (s, e) = (text.find('重').unwrap(), text.find('的').unwrap());
    let doc = para(text, vec![m(s..e, Mark::Bold), m(s..e, Mark::Strike)]);
    let md = doc_to_markdown(&doc, &|_, _| None);
    assert!(md.contains("<s>"), "{md}");
    doc_round_trip(doc);
    // Strikethrough partly over bold.
    doc_round_trip(para(
        "abcdef",
        vec![m(0..3, Mark::Bold), m(2..5, Mark::Strike)],
    ));
    // `<s>` and `<del>` from elsewhere read as strikethrough.
    let doc = markdown_to_doc("<s>a</s> <del>b</del>\n");
    assert_eq!(doc.text, "a b");
    assert_eq!(
        doc.marks,
        vec![m(0..1, Mark::Strike), m(2..3, Mark::Strike)]
    );
    // Typed as text, they stay text.
    doc_round_trip(para("<s>x</s> and <del>y</del>", vec![]));
}

#[test]
fn a_mark_markdown_cant_write_is_left_out_not_turned_into_text() {
    // Bold around code next to a letter: CommonMark can't close the bold there.
    let back = saves_safely(para("abc", vec![m(0..2, Mark::Bold), m(1..2, Mark::Code)]));
    assert_eq!(back.marks, vec![m(1..2, Mark::Code)]);
}

#[test]
fn a_lone_tilde_is_written_as_it_is() {
    for text in ["~/Documents", "cd ~", "a ~ b", "~5 minutes"] {
        assert_eq!(
            doc_to_markdown(&para(text, vec![]), &|_, _| None),
            format!("{text}\n")
        );
    }
    // Next to another tilde, or next to a strikethrough, it's escaped.
    assert_eq!(
        doc_to_markdown(&para("a~~b", vec![]), &|_, _| None),
        "a\\~\\~b\n"
    );
    let doc = para("~xy~", vec![m(1..3, Mark::Strike)]);
    assert_eq!(doc_to_markdown(&doc, &|_, _| None), "\\~~~xy~~\\~\n");
    doc_round_trip(doc);
}

#[test]
fn an_empty_underline_pair_stays_text() {
    let doc = markdown_to_doc("x <u></u> y\n");
    assert_eq!(doc.text, "x <u></u> y");
    assert!(doc.marks.is_empty());
    saves_safely(doc);
}

/// Random lines of Latin, CJK and punctuation with every style mark at random places: what's
/// saved always reads back as the same text, and saving again changes nothing.
#[test]
fn random_marks_never_change_the_text() {
    let mut seed: u64 = 0x7001_ba55_cafe;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let pieces = [
        "ab",
        "重要",
        "的",
        " ",
        "x.",
        "~",
        "<",
        "u>",
        "*",
        "_",
        "`",
        "日本語",
        "q",
    ];
    let kinds = [
        Mark::Bold,
        Mark::Italic,
        Mark::Underline,
        Mark::Strike,
        Mark::Code,
    ];
    for _ in 0..400 {
        let mut text = String::new();
        for _ in 0..(2 + next(6)) {
            text.push_str(pieces[next(pieces.len() as u64) as usize]);
        }
        let bounds: Vec<usize> = (0..=text.len())
            .filter(|&i| text.is_char_boundary(i))
            .collect();
        let mut marks = Vec::new();
        for _ in 0..next(4) {
            let a = bounds[next(bounds.len() as u64) as usize];
            let b = bounds[next(bounds.len() as u64) as usize];
            if a < b {
                marks.push(m(a..b, kinds[next(5) as usize].clone()));
            }
        }
        saves_safely(para(&text, marks));
    }
}

/// Random sentences of whole words, with every style mark on whole words or runs of words, one
/// inside another or overlapping: every mark survives the save.
#[test]
fn random_marks_on_words_survive() {
    let mut seed: u64 = 0x0dd5_eed5_1234;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let words = [
        "This",
        "is",
        "very",
        "important",
        "重要",
        "这是",
        "milk",
        "日本語",
    ];
    let kinds = [
        Mark::Bold,
        Mark::Italic,
        Mark::Underline,
        Mark::Strike,
        Mark::Code,
    ];
    for _ in 0..400 {
        let mut text = String::new();
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for w in 0..(1 + next(5)) {
            if w > 0 {
                text.push(' ');
            }
            let at = text.len();
            text.push_str(words[next(words.len() as u64) as usize]);
            spans.push((at, text.len()));
        }
        let mut marks = Vec::new();
        for _ in 0..(1 + next(3)) {
            let a = next(spans.len() as u64) as usize;
            let b = a + next((spans.len() - a) as u64) as usize;
            let kind = kinds[next(5) as usize].clone();
            // Code holds no other marks, as the editor keeps it.
            if kind == Mark::Code && a != b {
                continue;
            }
            marks.push(m(spans[a].0..spans[b].1, kind));
        }
        let doc = para(&text, marks);
        // Bold and italic runs that cross at a space (`*a **b* c**`) can't be written in
        // CommonMark: one of them must close and open again at the space, outside it.
        let emphasis = |k: &Mark| matches!(k, Mark::Bold | Mark::Italic);
        let crossing = doc.marks.iter().any(|x| {
            doc.marks.iter().any(|y| {
                emphasis(&x.mark)
                    && emphasis(&y.mark)
                    && x.start < y.start
                    && y.start < x.end
                    && x.end < y.end
            })
        });
        let code_inside = doc.marks.iter().any(|c| {
            c.mark == Mark::Code
                && doc
                    .marks
                    .iter()
                    .any(|o| o.mark != Mark::Code && o.start < c.end && c.start < o.end)
        });
        if crossing || code_inside {
            // Crossing bold and italic, and emphasis around code beside a letter, can't
            // always be written: what can't is left out, but every code span stays, and so
            // does every mark that neither crosses nor holds code.
            let back = sorted(saves_safely(doc.clone()));
            for x in &doc.marks {
                let crosses = doc.marks.iter().any(|y| {
                    emphasis(&x.mark)
                        && emphasis(&y.mark)
                        && x != y
                        && x.start < y.end
                        && y.start < x.end
                        && !(x.start <= y.start && y.end <= x.end)
                        && !(y.start <= x.start && x.end <= y.end)
                });
                let holds_code = x.mark != Mark::Code
                    && doc
                        .marks
                        .iter()
                        .any(|c| c.mark == Mark::Code && c.start < x.end && x.start < c.end);
                if x.mark == Mark::Code || (!crosses && !holds_code) {
                    assert!(back.marks.contains(x), "{x:?} was lost from {doc:?}");
                }
            }
            continue;
        }
        doc_round_trip(doc);
    }
}

/// A line with hundreds of marks that can't all be written saves in a moment: the writer tries
/// leaving out only a few marks one at a time before it leaves out whole kinds.
#[test]
fn a_line_full_of_unwritable_marks_saves_quickly() {
    // `**a`b`**c` 400 times: bold around code beside a letter, which can't be written.
    let unit = "abc ";
    let text = unit.repeat(400);
    let mut marks = Vec::new();
    for i in 0..400 {
        let at = i * unit.len();
        marks.push(m(at..at + 2, Mark::Bold));
        marks.push(m(at + 1..at + 2, Mark::Code));
    }
    let doc = para(&text[..text.len() - 1], marks);
    let started = std::time::Instant::now();
    saves_safely(doc);
    // Generous for a debug build on a busy machine; before the cap this took minutes.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
}

/// Only the marks that can't be written are left out, however many there are on a line: the
/// rest of the line's formatting is kept.
#[test]
fn only_the_unwritable_marks_are_left_out() {
    // Twelve `**a`b`**c` units, each followed by a bold and an underlined word.
    let mut text = String::new();
    let mut marks = Vec::new();
    let mut keep = Vec::new();
    for _ in 0..12 {
        let at = text.len();
        text.push_str("abc good fine ");
        marks.push(m(at..at + 2, Mark::Bold));
        marks.push(m(at + 1..at + 2, Mark::Code));
        keep.push(m(at + 1..at + 2, Mark::Code));
        keep.push(m(at + 4..at + 8, Mark::Bold));
        keep.push(m(at + 9..at + 13, Mark::Underline));
    }
    marks.extend(keep.iter().cloned());
    let text = text.trim_end().to_owned();
    let back = saves_safely(para(&text, marks));
    assert_eq!(sorted(back).marks, sorted(para(&text, keep)).marks);

    // A bold sentence holding a strikethrough word and a code span beside a letter: the bold
    // and the strikethrough stay, and so does the code; only what can't be written goes.
    let text = "This is very important xcodey";
    let code = text.find("code").unwrap();
    let marks = vec![
        m(0..text.len(), Mark::Bold),
        m(8..12, Mark::Strike),
        m(code..code + 4, Mark::Code),
    ];
    let back = sorted(saves_safely(para(text, marks)));
    assert!(
        back.marks.contains(&m(code..code + 4, Mark::Code)),
        "{back:?}"
    );
    assert!(back.marks.contains(&m(8..12, Mark::Strike)), "{back:?}");
}

/// Leading spaces written before a delimiter moved the text's offset, so the check for a `~`
/// looked at the wrong byte: inside a character in CJK text, which panicked.
#[test]
fn emphasis_over_cjk_after_a_space_saves() {
    let text = "word 的~*";
    saves_safely(para(text, vec![m(1..5, Mark::Italic), m(3..9, Mark::Bold)]));
    for (a, b) in [(0, 4), (4, 8), (5, 9), (4, 9)] {
        saves_safely(para(text, vec![m(a..b, Mark::Bold), m(1..5, Mark::Strike)]));
    }
}

/// A long line with thousands of marks that can't all be written still saves in a moment:
/// each cluster of marks is checked on its own part of the line.
#[test]
fn a_long_line_with_many_marks_saves_quickly() {
    // About 8 KB and 2,000 marks: units of `**a`b`**c` beside bold and underlined words.
    let unit = "abc good fine ";
    let n = 600;
    let text = unit.repeat(n);
    let mut marks = Vec::new();
    for i in 0..n {
        let at = i * unit.len();
        marks.push(m(at..at + 2, Mark::Bold));
        marks.push(m(at + 1..at + 2, Mark::Code));
        marks.push(m(at + 4..at + 8, Mark::Bold));
        marks.push(m(at + 9..at + 13, Mark::Underline));
    }
    let doc = para(&text[..text.len() - 1], marks);
    let started = std::time::Instant::now();
    let back = saves_safely(doc);
    assert_eq!(
        back.marks.len(),
        3 * n,
        "only the bolds beside the code are left out"
    );
    // Generous for a debug build on a busy machine.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
}

/// One mark over the whole line makes the line one cluster: its other marks are still kept,
/// and only the one that can't be written goes.
#[test]
fn a_mark_over_the_whole_line_doesnt_take_the_rest_with_it() {
    let mut text = String::new();
    let mut codes = Vec::new();
    for i in 0..41 {
        let at = text.len();
        text.push_str(&format!("x {i} "));
        codes.push(m(at..at + 1, Mark::Code));
    }
    // The line ends in a code span beside the bold's end: `**…`y`**z` can't be written.
    let at = text.len();
    text.push_str("yz");
    codes.push(m(at..at + 1, Mark::Code));
    let mut marks = codes.clone();
    marks.push(m(0..at + 1, Mark::Bold));
    let back = sorted(saves_safely(para(&text, marks)));
    assert_eq!(
        back.marks,
        sorted(para(&text, codes)).marks,
        "every code span is kept"
    );
}
