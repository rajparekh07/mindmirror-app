//! Edits an agent proposes with `note_propose_edit`, applied to the note once the user allows
//! them on the answer's permission card (see [`crate::ask`]).
//!
//! The agent quotes the note's Markdown as `note_read` gives it. The edit is worked out on that
//! Markdown, and only the lines it changes are replaced in the editor, so everything else on the
//! page stays as it is: answer anchors (which write no Markdown), kept cards, pictures, and the
//! task numbers that cards and the board refer to. A line with an answer on it stays as the user
//! wrote it, unless it's the answer that proposes the edit (`/fix` changes the very line it was
//! asked from): then the answer moves to the line's new text, or keeps a line of its own where the
//! edit takes the line out. The change is one undoable edit.

use std::ops::Range;

use mm_mcp::ProposedEdit;

use crate::board::{Line, doc_of, lines_of};
use crate::editor::Editor;
use crate::editor::markdown::{self, Doc, task_id, task_state};

/// How the card marks the lines an edit takes out and puts in.
const DIFF_PREFIX_OLD: &str = "- ";
const DIFF_PREFIX_NEW: &str = "+ ";

/// What the permission card shows of `edit` in its mono box: the old lines with `- ` and the
/// new ones with `+ `.
pub fn diff_text(edit: &ProposedEdit) -> String {
    let side = |text: &str, prefix: &str| -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        text.split('\n').map(|l| format!("{prefix}{l}")).collect()
    };
    let mut lines = side(&edit.old_text, DIFF_PREFIX_OLD);
    lines.extend(side(&edit.new_text, DIFF_PREFIX_NEW));
    lines.join("\n")
}

/// Unchanged lines [`changes_text`] keeps on each side of a change, to show where it is.
const AROUND: usize = 1;

/// What the card shows of a change that spans the note: for each of `edits`, the lines it takes
/// out with `- ` and those it puts in with `+ `, each beside the other, and `…` for the
/// unchanged lines left out.
pub fn changes_text(edits: &[ProposedEdit]) -> String {
    let lines = |t: &str| -> Vec<String> {
        if t.is_empty() {
            Vec::new()
        } else {
            t.split('\n').map(str::to_owned).collect()
        }
    };
    let gap = "…".to_owned();
    let mut out: Vec<String> = Vec::new();
    for e in edits {
        let (old, new) = (lines(&e.old_text), lines(&e.new_text));
        if !out.is_empty() && out.last() != Some(&gap) {
            out.push(gap.clone());
        }
        // Each line, and whether it changed.
        let mut all: Vec<(bool, String)> = Vec::new();
        for (was, now) in hunks(&old, &new) {
            if was.len() == 1 && now.len() == 1 && old[was.start] == new[now.start] {
                all.push((false, format!("  {}", old[was.start])));
                continue;
            }
            all.extend(
                old[was]
                    .iter()
                    .map(|l| (true, format!("{DIFF_PREFIX_OLD}{l}"))),
            );
            all.extend(
                new[now]
                    .iter()
                    .map(|l| (true, format!("{DIFF_PREFIX_NEW}{l}"))),
            );
        }
        for (i, (changed, line)) in all.iter().enumerate() {
            let near = &all[i.saturating_sub(AROUND)..(i + AROUND + 1).min(all.len())];
            if *changed || near.iter().any(|(c, _)| *c) {
                out.push(line.clone());
            } else if out.last() != Some(&gap) {
                out.push(gap.clone());
            }
        }
    }
    out.join("\n")
}

/// Checks `edit` against the note as it is now, for the agent's tool call: the version it read
/// (when it passed one), that the edit can be placed, and that it's clear of `held`, the edits
/// it will be made together with. `ask` is the answer it comes from. Changes nothing. True when the
/// edit changes or takes out a line that is there, rather than only adding lines.
pub fn check(
    ed: &Editor,
    edit: &ProposedEdit,
    held: &[ProposedEdit],
    ask: &str,
) -> Result<bool, String> {
    let md = ed.to_markdown();
    if let Some(v) = &edit.version
        && *v != crate::agent_ui::version(&md)
    {
        return Err(
            "The note changed since you read it. Read it again with note_read and \
                    propose the edit on its text now."
                .into(),
        );
    }
    let (_, rewrites) = plan(ed, std::slice::from_ref(edit), ask)?;
    let at = edit.locate(&md)?;
    if held
        .iter()
        .filter_map(|h| h.locate(&md).ok())
        .any(|h| overlap(&h, &at))
    {
        return Err(TWICE.into());
    }
    Ok(rewrites)
}

const TWICE: &str = "You already proposed an edit to some of that text. The user is shown your \
edits together when you finish, and the note doesn't change before that. Propose edits only to \
other parts of the note.";

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start == b.start || (a.start < b.end && b.start < a.end)
}

/// Applies `edits`, from answer `ask`, to the note as it is now, all of them or none, as one
/// undoable edit. The note may have changed since the agent proposed them; they still apply when
/// the text of each is there once.
pub fn apply(ed: &mut Editor, edits: &[ProposedEdit], ask: &str) -> Result<(), String> {
    let (doc, _) = plan(ed, edits, ask)?;
    ed.replace_doc(doc);
    Ok(())
}

/// The note's lines after `edits`, worked out on the Markdown and spliced into the editor's own
/// lines. With whether they change or take out a line that isn't empty.
fn plan(ed: &Editor, edits: &[ProposedEdit], ask: &str) -> Result<(Doc, bool), String> {
    let md = ed.to_markdown();
    let mut places = Vec::with_capacity(edits.len());
    for e in edits {
        places.push((e.locate(&md)?, e.new_text.as_str()));
    }
    places.sort_by_key(|(at, _)| at.start);
    if places.windows(2).any(|w| overlap(&w[0].0, &w[1].0)) {
        return Err(TWICE.into());
    }
    let mut new_md = String::with_capacity(md.len());
    let mut done = 0;
    for (at, new) in places {
        new_md.push_str(&md[done..at.start]);
        new_md.push_str(new);
        done = at.end;
    }
    new_md.push_str(&md[done..]);

    let shown = lines_of(&Doc::from_edit(&ed.doc));
    let old = lines_in(&md);
    let new = lines_in(&new_md);
    // Each line on the page should be one line of its Markdown. When it isn't, the edit can't
    // be placed without guessing.
    if old.len() != shown.len() {
        return Err(cant_place());
    }
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    let changed = &shown[prefix..shown.len() - suffix];
    let mut next_task = ed.next_task_number();
    let mut middle: Vec<Line> = Vec::new();
    let mut rewrites = false;
    let olds = &old[prefix..old.len() - suffix];
    let news = &new[prefix..new.len() - suffix];
    for (was, now) in hunks(olds, news) {
        if was.len() == 1 && now.len() == 1 && olds[was.start] == news[now.start] {
            // The same line before and after: the page's own, with all it holds.
            middle.push(changed[was.start].clone());
            continue;
        }
        if changed[was.clone()].iter().any(|l| another_answer(l, ask)) {
            return Err(
                "That edit changes a line with another answer on it, which mindmirror keeps as \
                 the user wrote it. Leave that line as it is and propose an edit for each place \
                 around it, or put the change in your answer."
                    .into(),
            );
        }
        rewrites |= olds[was.clone()]
            .iter()
            .any(|l| !l.text.trim().is_empty() || !l.marks.is_empty());
        let from = middle.len();
        middle.extend(news[now.clone()].iter().map(|l| {
            let mut l = l.clone();
            // New tasks get numbers of their own, so a card or the board never mixes two up.
            for m in &mut l.marks {
                if let Some(done) = m.mark.pill_id().and_then(task_state) {
                    m.mark = rune::Mark::Pill(task_id(next_task, done));
                    next_task += 1;
                }
            }
            l
        }));
        for (i, line) in changed[was.clone()].iter().enumerate() {
            let answers: Vec<String> = answers(line).collect();
            if answers.is_empty() {
                continue;
            }
            // One line for one line keeps its place; else the last of the new lines has it.
            let to = if was.len() == now.len() {
                i
            } else {
                now.len().saturating_sub(1)
            };
            match middle.get_mut(from + to).filter(|l| takes_a_mark(l)) {
                Some(l) => answers.iter().for_each(|id| add_answer(l, id)),
                None => {
                    let mut l = Line {
                        text: String::new(),
                        block: rune::Block::Paragraph,
                        marks: Vec::new(),
                        soft: false,
                    };
                    answers.iter().for_each(|id| add_answer(&mut l, id));
                    middle.push(l);
                }
            }
        }
    }
    let lines: Vec<Line> = shown[..prefix]
        .iter()
        .cloned()
        .chain(middle)
        .chain(shown[shown.len() - suffix..].iter().cloned())
        .collect();
    Ok((doc_of(&lines), rewrites))
}

/// The lines `md` reads as, for comparing with others: every task has the same number, since
/// reading Markdown counts them, and one more task above would make all those under it differ.
fn lines_in(md: &str) -> Vec<Line> {
    let mut lines = lines_of(&markdown::markdown_to_doc(md));
    for m in lines.iter_mut().flat_map(|l| &mut l.marks) {
        if let Some(done) = m.mark.pill_id().and_then(task_state) {
            m.mark = rune::Mark::Pill(task_id(0, done));
        }
    }
    lines
}

/// The most line pairs [`hunks`] compares; past it the whole stretch counts as changed.
const MAX_PAIRS: usize = 4_000_000;

/// `old` and `new` cut into stretches, in order: a line in both (one line each), or what changed
/// between two such lines. The longest run of lines in common, as a diff finds them.
fn hunks<T: PartialEq>(old: &[T], new: &[T]) -> Vec<(Range<usize>, Range<usize>)> {
    if old.is_empty() && new.is_empty() {
        return Vec::new();
    }
    if old.len().saturating_mul(new.len()) > MAX_PAIRS {
        return vec![(0..old.len(), 0..new.len())];
    }
    // `common[i][j]`: how many lines `old[i..]` and `new[j..]` have in common, in order.
    let w = new.len() + 1;
    let mut common = vec![0u32; (old.len() + 1) * w];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i * w + j] = if old[i] == new[j] {
                common[(i + 1) * w + j + 1] + 1
            } else {
                common[(i + 1) * w + j].max(common[i * w + j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j, mut from) = (0, 0, (0, 0));
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            if from != (i, j) {
                out.push((from.0..i, from.1..j));
            }
            out.push((i..i + 1, j..j + 1));
            i += 1;
            j += 1;
            from = (i, j);
        } else if common[(i + 1) * w + j] >= common[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    if from != (old.len(), new.len()) {
        out.push((from.0..old.len(), from.1..new.len()));
    }
    out
}

/// The answers on `line`, by id.
fn answers(line: &Line) -> impl Iterator<Item = String> + '_ {
    line.marks
        .iter()
        .filter_map(|m| m.mark.pill_id())
        .filter(|id| crate::ask::is_answer(id))
        .map(str::to_owned)
}

/// `line` holds an answer, and `ask` isn't on it.
fn another_answer(line: &Line, ask: &str) -> bool {
    let mut on_it = answers(line).peekable();
    on_it.peek().is_some() && !on_it.any(|id| id == ask)
}

/// An answer's mark can go at the end of `line`: not in a code block, where it would be code.
fn takes_a_mark(line: &Line) -> bool {
    line.block != rune::Block::Code
}

/// Puts answer `id`'s mark at the end of `line`, as an ask leaves it.
fn add_answer(line: &mut Line, id: &str) {
    let start = line.text.len();
    line.text.push_str(crate::ask::MARK);
    line.marks.push(rune::MarkRange {
        start,
        end: line.text.len(),
        mark: rune::Mark::Pill(id.into()),
    });
}

fn cant_place() -> String {
    "mindmirror couldn't line that edit up with the note's text. Put the change in your answer, \
     and the user can keep it from there."
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(old: &str, new: &str) -> ProposedEdit {
        ProposedEdit {
            old_text: old.into(),
            new_text: new.into(),
            version: None,
            summary: None,
        }
    }

    #[test]
    fn an_edit_replaces_its_text_as_one_undoable_step() {
        let mut ed = Editor::from_markdown("Trip\n\nFly **Tuesday**\nPack\n");
        apply(
            &mut ed,
            &[edit("Fly **Tuesday**", "Fly **Wednesday**")],
            "answer:1",
        )
        .unwrap();
        assert_eq!(ed.to_markdown(), "Trip\n\nFly **Wednesday**\nPack\n");
        ed.doc.undo();
        assert_eq!(ed.to_markdown(), "Trip\n\nFly **Tuesday**\nPack\n");
    }

    #[test]
    fn lines_can_be_added_and_removed() {
        let mut ed = Editor::from_markdown("One\nTwo\nThree\n");
        apply(
            &mut ed,
            &[edit("Two\n", "Two\nTwo and a half\n")],
            "answer:1",
        )
        .unwrap();
        assert_eq!(ed.to_markdown(), "One\nTwo\nTwo and a half\nThree\n");
        apply(&mut ed, &[edit("One\n", "")], "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), "Two\nTwo and a half\nThree\n");
    }

    #[test]
    fn an_empty_note_can_be_filled() {
        let mut ed = Editor::from_markdown("");
        apply(&mut ed, &[edit("", "Packing\n- [ ] socks\n")], "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), "Packing\n- [ ] socks\n");
    }

    #[test]
    fn new_tasks_never_take_an_existing_tasks_number() {
        let mut ed = Editor::from_markdown("- [ ] socks\n- [x] passport\nEnd\n");
        apply(&mut ed, &[edit("End", "- [ ] charger")], "answer:1").unwrap();
        let ids: Vec<String> = ed.doc.pills().map(|(_, id)| id.to_owned()).collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(ids.len(), 3);
        assert_eq!(unique.len(), 3, "{ids:?}");
        assert_eq!(
            ed.to_markdown(),
            "- [ ] socks\n- [x] passport\n- [ ] charger\n"
        );
    }

    #[test]
    fn answers_pictures_and_cards_on_other_lines_stay() {
        let mut ed = Editor::from_markdown("Ask?\n![sea](N.assets/sea.png)\nOld line\n");
        // An answer anchor at the end of the first line, as an ask leaves it.
        ed.doc.set_caret(4);
        ed.doc.insert_pill("answer:1", crate::ask::MARK);
        apply(&mut ed, &[edit("Old line", "New line")], "answer:1").unwrap();
        assert!(
            ed.doc.pills().any(|(_, id)| id == "answer:1"),
            "the answer stays"
        );
        assert_eq!(
            ed.to_markdown(),
            "Ask?\n![sea](N.assets/sea.png)\nNew line\n"
        );
    }

    /// The answers in `ed`: the line each is on, and its id.
    fn placed(ed: &Editor) -> Vec<(String, String)> {
        ed.doc
            .pills()
            .filter(|(_, id)| crate::ask::is_answer(id))
            .map(|(r, id)| {
                let line = crate::editor::line_range(&ed.doc.text, r.start);
                (ed.doc.text[line].to_owned(), id.to_owned())
            })
            .collect()
    }

    fn with_answer(md: &str, after: &str) -> Editor {
        let mut ed = Editor::from_markdown(md);
        let at = ed.doc.text.find(after).unwrap() + after.len();
        ed.doc.set_caret(at);
        ed.doc.insert_pill("answer:1", crate::ask::MARK);
        ed
    }

    #[test]
    fn an_answer_moves_with_the_line_it_is_on() {
        let mark = crate::ask::MARK;
        // /fix on a line: that line changes, the answer stays on it.
        let mut ed = with_answer("Teh cat sat\nMore\n", "sat");
        apply(&mut ed, &[edit("Teh cat sat", "The cat sat")], "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), "The cat sat\nMore\n");
        assert_eq!(
            placed(&ed),
            [(format!("The cat sat{mark}"), "answer:1".into())]
        );
        ed.doc.undo();
        assert_eq!(ed.to_markdown(), "Teh cat sat\nMore\n");
        assert_eq!(placed(&ed).len(), 1, "undo has it too");

        // Lines around the answer's change, its own doesn't.
        let mut ed = with_answer("aa\nAsk?\nbb\n", "Ask?");
        apply(
            &mut ed,
            &[edit("aa\nAsk?\nbb", "AA\nAsk?\nBB\nCC")],
            "answer:1",
        )
        .unwrap();
        assert_eq!(ed.to_markdown(), "AA\nAsk?\nBB\nCC\n");
        assert_eq!(placed(&ed), [(format!("Ask?{mark}"), "answer:1".into())]);

        // One line becomes two: it follows the last.
        let mut ed = with_answer("One two\nEnd\n", "two");
        apply(&mut ed, &[edit("One two", "One\nTwo")], "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), "One\nTwo\nEnd\n");
        assert_eq!(placed(&ed), [(format!("Two{mark}"), "answer:1".into())]);
    }

    #[test]
    fn several_edits_go_in_together_or_not_at_all() {
        let md = "Trip\n\nFly at 8\nPack\nEat\n";
        let mut ed = Editor::from_markdown(md);
        // In any order, and one may grow where another shrinks.
        let edits = [
            edit("Eat", "Dinner\nBed"),
            edit("Fly at 8\n", ""),
            edit("Pack", "Pack light"),
        ];
        check(&ed, &edits[2], &edits[..2], "answer:1").unwrap();
        apply(&mut ed, &edits, "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), "Trip\n\nPack light\nDinner\nBed\n");
        ed.doc.undo();
        assert_eq!(ed.to_markdown(), md, "one undo");
        // One whose text is gone takes the others with it.
        let gone = [edit("Pack", "Pack light"), edit("Swim", "Run")];
        assert!(apply(&mut ed, &gone, "answer:1").is_err());
        assert_eq!(ed.to_markdown(), md);
        // Two of the same text.
        let first = edit("Pack\nEat", "Pack, eat");
        for again in [
            edit("Eat", "Dine"),
            edit("Pack\nEat", "x"),
            edit("8\nPack", "9"),
        ] {
            let why = check(&ed, &again, std::slice::from_ref(&first), "answer:1").unwrap_err();
            assert!(why.contains("already proposed"), "{why}");
            assert!(apply(&mut ed, &[first.clone(), again], "answer:1").is_err());
        }
        assert_eq!(ed.to_markdown(), md);
    }

    #[test]
    fn a_change_across_the_note_reads_line_by_line() {
        let whole = edit("a\nb\nc\nd\ne\nf\ng", "a\nB\nc\nd\ne\nf\ng\nh");
        assert_eq!(
            changes_text(std::slice::from_ref(&whole)),
            "  a\n- b\n+ B\n  c\n…\n  g\n+ h"
        );
        assert_eq!(
            changes_text(&[edit("x", "y"), edit("one\ntwo", "")]),
            "- x\n+ y\n…\n- one\n- two"
        );
        assert_eq!(changes_text(&[edit("", "new")]), "+ new");
    }

    #[test]
    fn only_new_lines_arent_a_rewrite() {
        let md = "Trip\n\nWe will fly at 8\n- [ ] socks\n- [x] passport\n\nEnd\n";
        let ed = Editor::from_markdown(md);
        let rewrites = |old: &str, new: &str| check(&ed, &edit(old, new), &[], "a").unwrap();
        for (old, new) in [
            ("End", "End\nMore"),
            ("Trip", "# Packing\nTrip"),
            ("- [ ] socks", "- [ ] tea\n- [ ] socks"),
            ("passport\n\nEnd", "passport\nBed\n\nEnd"),
        ] {
            assert!(!rewrites(old, new), "{old:?} to {new:?} only adds lines");
        }
        for (old, new) in [
            ("will", "will not"),
            ("Trip", "# Trip"),
            ("End", "- End"),
            ("fly", "fly\nout"),
            ("- [ ] socks", "- [x] socks"),
            ("End", ""),
            (md, &format!("```\n{md}```\n")),
        ] {
            assert!(rewrites(old, new), "{old:?} to {new:?} changes a line");
        }
        let empty = Editor::from_markdown("");
        assert!(!check(&empty, &edit("", "All of it"), &[], "a").unwrap());
    }

    #[test]
    fn a_task_added_above_others_leaves_them_their_numbers() {
        let mut ed = Editor::from_markdown("- [ ] socks\n- [x] passport\n");
        let ids =
            |ed: &Editor| -> Vec<String> { ed.doc.pills().map(|(_, id)| id.to_owned()).collect() };
        let before = ids(&ed);
        apply(
            &mut ed,
            &[edit("- [ ] socks", "- [ ] tea\n- [ ] socks")],
            "a",
        )
        .unwrap();
        assert_eq!(ids(&ed)[1..], before[..]);
    }

    #[test]
    fn a_line_with_another_answer_stays_as_it_is() {
        let mut ed = with_answer("Teh cat\nTeh dog\nTeh end\n", "cat");
        let at = ed.doc.text.find("dog").unwrap() + 3;
        ed.doc.set_caret(at);
        ed.doc.insert_pill("answer:2", crate::ask::MARK);
        let before = ed.to_markdown();
        let all = edit("Teh cat\nTeh dog\nTeh end", "The cat\nThe dog\nThe end");
        for e in [edit("Teh dog", "The dog"), edit("Teh dog\n", ""), all] {
            let why = check(&ed, &e, &[], "answer:1").unwrap_err();
            assert!(why.contains("another answer"), "{why}");
            assert!(apply(&mut ed, &[e], "answer:1").is_err());
        }
        assert_eq!(ed.to_markdown(), before);
        // Around it is fine, and so is that line for its own answer.
        let around = edit("Teh cat\nTeh dog\nTeh end", "The cat\nTeh dog\nThe end");
        apply(&mut ed, &[around], "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), "The cat\nTeh dog\nThe end\n");
        apply(&mut ed, &[edit("Teh dog", "The dog")], "answer:2").unwrap();
        assert_eq!(ed.to_markdown(), "The cat\nThe dog\nThe end\n");
        let ids: Vec<String> = placed(&ed).into_iter().map(|(_, id)| id).collect();
        assert_eq!(ids, ["answer:1", "answer:2"]);
    }

    #[test]
    fn an_answer_on_a_line_taken_out_or_turned_to_code_gets_its_own_line() {
        let mark = crate::ask::MARK;
        let mut ed = with_answer("One\nTwo\nThree\n", "Two");
        apply(&mut ed, &[edit("Two\n", "")], "answer:1").unwrap();
        assert_eq!(placed(&ed), [(mark.to_owned(), "answer:1".into())]);
        assert!(ed.doc.text.starts_with(&format!("One\n{mark}\nThree")));

        let mut ed = with_answer("One\nls -la\nThree\n", "-la");
        apply(&mut ed, &[edit("ls -la", "```\nls -la\n```")], "answer:1").unwrap();
        assert_eq!(placed(&ed), [(mark.to_owned(), "answer:1".into())]);
        assert!(ed.to_markdown().contains("```\nls -la\n```"));
    }

    #[test]
    fn unchanged_lines_between_changes_keep_their_tasks_and_pictures() {
        let mut ed = with_answer("aa\n- [ ] socks\n![s](N.assets/s.png)\nbb\n", "socks");
        let ids =
            |ed: &Editor| -> Vec<String> { ed.doc.pills().map(|(_, id)| id.to_owned()).collect() };
        let before = ids(&ed);
        let md = ed.to_markdown();
        let new = md.replace("aa", "AA").replace("bb", "BB");
        apply(&mut ed, &[edit(md.trim_end(), new.trim_end())], "answer:1").unwrap();
        assert_eq!(ed.to_markdown(), new);
        assert_eq!(ids(&ed), before);
    }

    #[test]
    fn text_not_there_or_there_twice_is_refused_with_a_reason() {
        let mut ed = Editor::from_markdown("a b a\n");
        assert!(
            apply(&mut ed, &[edit("zzz", "y")], "answer:1")
                .unwrap_err()
                .contains("isn't in the note")
        );
        assert!(apply(&mut ed, &[edit("a", "y")], "answer:1").is_err());
        assert_eq!(ed.to_markdown(), "a b a\n");
    }

    #[test]
    fn a_stale_version_is_refused_but_the_current_one_passes() {
        let ed = Editor::from_markdown("One\n");
        let mut e = edit("One", "Two");
        e.version = Some("0000".into());
        assert!(
            check(&ed, &e, &[], "answer:1")
                .unwrap_err()
                .contains("changed since")
        );
        e.version = Some(crate::agent_ui::version(&ed.to_markdown()));
        assert!(check(&ed, &e, &[], "answer:1").is_ok());
    }

    #[test]
    fn the_card_shows_old_and_new_lines() {
        assert_eq!(diff_text(&edit("a\nb", "c")), "- a\n- b\n+ c");
        assert_eq!(diff_text(&edit("", "c")), "+ c");
    }
}
