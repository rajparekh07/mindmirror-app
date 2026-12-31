//! An ask from a line in a code block: the answer sits under the block, and the code stays code.

use super::*;

/// `md` asked with ⌘Return after `needle`, answered "It lists files.".
fn answered(md: &str, needle: &str) -> Runtime<State> {
    let (mut rt, _) = app(md);
    caret_after(&mut rt, needle);
    cmd_return(&mut rt);
    text(&mut rt, "answer:1", "It lists files.");
    done(&mut rt, "answer:1");
    assert!(rt.find("answer:1/block").is_some(), "the answer shows");
    rt
}

fn click(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    settle(rt);
}

/// The note's lines that hold a mark, and the text before the first one.
fn marks(rt: &Runtime<State>) -> Vec<String> {
    let doc = &rt.state.notes.open().editor.doc;
    assert_eq!(
        doc.text.matches(MARK).count(),
        doc.pills().count(),
        "no mark is text"
    );
    doc.pills()
        .map(|(r, _)| doc.text[..r.start].to_owned())
        .collect()
}

const CODE: &str = "```\nls -la\npwd\n```\nAfter\n";

#[test]
fn an_answer_to_code_sits_under_the_block_and_leaves_no_mark_in_it() {
    let mut rt = answered(CODE, "-la");
    assert_eq!(marks(&rt), ["ls -la\npwd\n"]);
    assert!(!md(&rt).contains(MARK), "{}", md(&rt));

    click(&mut rt, "answer:1/discard");
    assert_eq!(md(&rt), CODE, "as it was");
    undo(&mut rt);
    assert!(rt.find("answer:1/block").is_some());
    undo(&mut rt);
    assert_eq!(md(&rt), CODE, "and one more takes the ask back");
}

#[test]
fn keep_puts_the_answer_under_the_code() {
    let mut rt = answered(CODE, "-la");
    click(&mut rt, "answer:1/keep");
    assert_eq!(md(&rt), "```\nls -la\npwd\n```\n\nIt lists files.\nAfter\n");
}

#[test]
fn an_empty_line_under_the_code_is_used_and_stays() {
    let note = "```\nls -la\n```\n\nAfter\n";
    let mut rt = answered(note, "-la");
    assert_eq!(marks(&rt), ["ls -la\n"]);
    assert_eq!(md(&rt), note);
    click(&mut rt, "answer:1/discard");
    assert_eq!(md(&rt), note);
}

#[test]
fn code_at_the_notes_end_and_text_typed_on_the_answers_line() {
    let note = "```\nls -la\n```\n";
    let mut rt = answered(note, "-la");
    assert_eq!(marks(&rt), ["ls -la\n"]);
    typ(&mut rt, "mine");
    click(&mut rt, "answer:1/discard");
    assert_eq!(md(&rt), "```\nls -la\n```\nmine\n", "the line isn't empty");
}

#[test]
fn an_ask_that_ends_in_inline_code_keeps_its_mark_out_of_it() {
    let mut rt = answered("What does `ls -la`\nAfter\n", "-la");
    assert_eq!(marks(&rt), ["What does ls -la"]);
    click(&mut rt, "answer:1/discard");
    assert_eq!(md(&rt), "What does `ls -la`\nAfter\n");
}

#[test]
fn an_earlier_answer_to_code_comes_back_under_the_block() {
    let (mut rt, _) = app(CODE);
    rt.update(|s, _| {
        let ed = &mut s.notes.open_mut().editor;
        s.asks.reopen(ed, "ls -la", "It lists files.", None);
    });
    settle(&mut rt);
    assert_eq!(marks(&rt), ["ls -la\npwd\n"]);
    assert_eq!(rt.state.asks.answers.len(), 1);
    let id = rt.state.asks.answers.keys().next().unwrap().clone();
    click(&mut rt, &format!("{id}/discard"));
    assert_eq!(md(&rt), CODE);
}
