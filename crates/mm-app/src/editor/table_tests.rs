//! Tables in a note: Markdown in and out, editing cells, and the grid driven headless.

use super::table::{CellAt, TABLE_MARK, TableOp, is_table};
use super::test_support::{self, S, md_round_trip};
use super::*;
use rune::{Key, KeyEvent, Mods, Runtime};

/// The tables in `md` once read, as their Markdown.
fn tables(md: &str) -> Vec<String> {
    Editor::from_markdown(md)
        .tables()
        .into_iter()
        .map(|(_, t)| t)
        .collect()
}

const NOTE: &str = "# Expenses\n\n| Date | Amount |\n|---|--:|\n| Dec 23 | 12 |\n\nThat's all.\n";

// ---------------------------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------------------------

#[test]
fn a_table_reads_as_one_line_and_writes_back_as_it_was() {
    md_round_trip(NOTE);
    let ed = Editor::from_markdown(NOTE);
    let lines: Vec<&str> = ed.doc.text.split('\n').collect();
    assert_eq!(
        lines,
        ["Expenses", "", table::TABLE_MARK, "", "That's all."]
    );
    assert_eq!(
        tables(NOTE),
        ["| Date | Amount |\n|---|--:|\n| Dec 23 | 12 |"]
    );
}

#[test]
fn an_agents_table_with_a_doubled_pipe_and_empty_rows_reads_as_a_table() {
    // What Claude Code wrote into a note: the ask line, then a table with a doubled pipe at
    // the end of its delimiter row and two empty rows.
    let md = "can you add table for expenses\n| Date | Description | Amount |\n|---|---|---||\n| Dec 23, 2026 | 12 | 123 |\n| | | |\n| | | |\n\nThe first row is copied from your expense card.\n";
    md_round_trip(md);
    let ts = tables(md);
    assert_eq!(ts.len(), 1);
    let t = table::parse(&ts[0]).unwrap();
    assert_eq!(t.header, ["Date", "Description", "Amount"]);
    assert_eq!(t.rows.len(), 3);
    let ed = Editor::from_markdown(md);
    assert!(
        ed.doc
            .text
            .starts_with("can you add table for expenses\n▦\n")
    );
}

#[test]
fn tables_in_many_shapes_round_trip() {
    for md in [
        "| a |\n| - |\n",
        "a | b\n--- | ---\n1 | 2\n",
        "| a | b |\n|:--|:-:|\n| `x \\| y` | **bold** |\n",
        "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n| 5 | 6 |\n",
        "Intro\n| a | b |\n|---|---|\n| 1 | 2 |\n## After\n",
        "| a | b |\n|---|---|\n\n| c | d |\n|---|---|\n",
        "- list\n\n| a | b |\n|---|---|\n",
        "| table at the end | x |\n|---|---|\n| 1 | 2 |\n",
    ] {
        md_round_trip(md);
        assert!(!tables(md).is_empty(), "{md:?} has a table");
    }
}

#[test]
fn pipes_that_arent_tables_stay_text() {
    for md in [
        "a | b\n",
        "| a | b |\n",
        "| a | b |\nnot a delimiter\n",
        "```\n| a | b |\n|---|---|\n```\n",
        "    | indented | code |\n    |---|---|\n",
        "- | a | b |\n- |---|---|\n",
    ] {
        assert!(tables(md).is_empty(), "{md:?}");
    }
    md_round_trip("a | b\n");
    md_round_trip("```\n| a | b |\n|---|---|\n```\n");
}

#[test]
fn text_that_would_read_as_a_table_is_written_so_it_doesnt() {
    // Typed as text (not turned into a table): two lines that would read as a header and its
    // delimiter row.
    let mut ed = Editor::from_markdown("");
    ed.doc.insert("a | b\n--|--");
    let md = ed.to_markdown();
    assert_eq!(md, "a \\| b\n--|--\n");
    let back = Editor::from_markdown(&md);
    assert_eq!(back.doc.text, "a | b\n--|--");
    assert!(back.tables().is_empty());

    // A line with a pipe right under a table would read as one more row.
    let mut ed = Editor::from_markdown("| a | b |\n|---|---|\n| 1 | 2 |");
    let end = ed.doc.text.len();
    ed.doc.set_caret(end);
    ed.doc.insert("\nx | y and `p|q`");
    let md = ed.to_markdown();
    // (The backticks were typed as text, so they're escaped too.)
    assert_eq!(
        md,
        "| a | b |\n|---|---|\n| 1 | 2 |\nx \\| y and \\`p\\|q\\`\n"
    );
    let back = Editor::from_markdown(&md);
    assert!(back.doc.text.ends_with("\nx | y and `p|q`"));
    assert_eq!(back.tables().len(), 1);
}

#[test]
fn text_with_a_pipe_in_code_stays_text_after_a_save() {
    // Deleting the blank line under a table puts a line with a pipe in
    // code and one outside right under it.
    let mut ed = Editor::from_markdown("| a | b |\n|---|---|\n| 1 | 2 |\n\nsee `a|b` and c\\|d\n");
    let blank = ed.doc.text.find("\n\n").unwrap();
    ed.doc.set_selection(blank, blank + 1);
    ed.doc.insert("");
    let md = ed.to_markdown();
    assert_eq!(md, "| a | b |\n|---|---|\n| 1 | 2 |\nsee `a|b` and c\\|d\n");
    let back = Editor::from_markdown(&md);
    assert_eq!(back.tables().len(), 1);
    assert!(
        back.doc.text.ends_with("\nsee a|b and c|d"),
        "{:?}",
        back.doc.text
    );
    assert_eq!(only_table(&back).rows.len(), 1);

    // A code pipe over a `-|-` line.
    let mut ed = Editor::from_markdown("x `|` y\n\n-|-\n");
    let blank = ed.doc.text.find("\n\n").unwrap();
    ed.doc.set_selection(blank, blank + 1);
    ed.doc.insert("");
    let md = ed.to_markdown();
    let back = Editor::from_markdown(&md);
    assert!(back.tables().is_empty(), "{md:?}");
    assert_eq!(back.doc.text, "x | y\n-|-");
}

#[test]
fn editing_a_cell_of_a_ragged_table_leaves_the_other_rows_alone() {
    let md = "Spend\n| a | b | c |\n|---|---|---|\n| 1 |\n| 1 | 2 | 3 | 4 | 5 |\n| `x|y` | 2 |\n";
    let mut ed = Editor::from_markdown(md);
    let at = at_of(&ed);
    ed.open_cell(at, 0, 0);
    typed(&mut ed, "Q");
    assert_eq!(
        ed.to_markdown(),
        "Spend\n| aQ | b | c |\n|---|---|---|\n| 1 |\n| 1 | 2 | 3 | 4 | 5 |\n| `x|y` | 2 |\n"
    );
}

#[test]
fn a_table_inside_a_list_item_keeps_its_indent_when_edited() {
    let md = "- item\n\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n";
    md_round_trip(md);
    let mut ed = Editor::from_markdown(md);
    let at = at_of(&ed);
    ed.open_cell(at, 1, 0);
    ed.table_op(TableOp::RowBelow);
    typed(&mut ed, "3");
    assert_eq!(
        ed.to_markdown(),
        "- item\n\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n  | 3 |  |\n"
    );
}

#[test]
fn a_table_sharing_its_line_with_text_keeps_both() {
    let mut ed = Editor::from_markdown("| a | b |\n|---|---|");
    ed.doc.set_caret(0);
    ed.doc.insert("before ");
    let md = ed.to_markdown();
    assert_eq!(md, "before \n| a | b |\n|---|---|\n");
    assert_eq!(Editor::from_markdown(&md).tables().len(), 1);
}

/// Other apps read text right under a table as one more row, so what's typed after one gets an
/// empty line between, and nothing is added above the table.
#[test]
fn text_typed_after_a_table_is_a_paragraph_of_its_own() {
    const TABLE: &str = "| a | b |\n|---|---|\n| 1 | 2 |";
    // The caret just after the table, or on an empty line right under it.
    for (md, down) in [(TABLE.to_owned(), 0), (format!("{TABLE}\n\n"), 1)] {
        for above in ["", "Trip\n"] {
            let mut rt = rt(&format!("{above}{md}"));
            let at = at_of(&rt.state.ed) + TABLE_MARK.len() + down;
            rt.state.ed.doc.set_caret(at);
            rt.state.ed.doc.focused = true;
            settle(&mut rt);
            typ(&mut rt, "- after");
            let got = rt.state.ed.to_markdown();
            assert_eq!(
                got.trim_end(),
                format!("{above}{TABLE}\n\n- after"),
                "{md:?}"
            );
            assert_eq!(Editor::from_markdown(&got).tables().len(), 1);
        }
    }
}

#[test]
fn text_typed_before_a_table_goes_on_a_line_above() {
    let mut rt = rt("| a | b |\n|---|---|");
    rt.state.ed.doc.set_caret(0);
    rt.state.ed.doc.focused = true;
    settle(&mut rt);
    typ(&mut rt, "Costs");
    assert_eq!(rt.state.ed.to_markdown(), "Costs\n| a | b |\n|---|---|\n");
}

#[test]
fn text_pasted_after_a_table_is_a_paragraph_of_its_own() {
    let mut rt = rt("| a | b |\n|---|---|");
    let clip = rune::clipboard::memory();
    clip.set_text("pasted");
    rt.use_clipboard(&clip);
    rt.state.ed.caret_to_end();
    settle(&mut rt);
    rt.update(|_, tx| tx.request_paste());
    settle(&mut rt);
    assert_eq!(
        rt.state.ed.to_markdown(),
        "| a | b |\n|---|---|\n\npasted\n"
    );
}

#[test]
fn a_paste_with_no_text_after_a_table_changes_nothing() {
    let mut rt = rt("| a | b |\n|---|---|");
    let clip = rune::clipboard::memory();
    clip.set_content(rune::ClipboardContent::new("").with_html("<br>"));
    rt.use_clipboard(&clip);
    rt.state.ed.caret_to_end();
    settle(&mut rt);
    let before = rt.state.ed.doc.text.clone();
    rt.update(|_, tx| tx.request_paste());
    settle(&mut rt);
    assert_eq!(rt.state.ed.doc.text, before);
}

/// An input method (Japanese, say) puts text in without a key press.
#[test]
fn text_from_an_input_method_under_a_table_is_a_paragraph_of_its_own() {
    let mut rt = rt("| a | b |\n|---|---|\n\n");
    let at = TABLE_MARK.len() + 1;
    rt.state.ed.doc.set_caret(at);
    rt.state.ed.doc.focused = true;
    settle(&mut rt);
    for word in ["旅行", "代"] {
        rt.ime(rune::Ime::Preedit("り".into(), None, Vec::new()));
        settle(&mut rt);
        rt.ime(rune::Ime::Commit(word.into()));
        settle(&mut rt);
    }
    let md = rt.state.ed.to_markdown();
    assert_eq!(md.trim_end(), "| a | b |\n|---|---|\n\n旅行代");
}

/// The first letter and the empty line it brings are one step, so no undo leaves only the lines.
#[test]
fn undo_after_typing_beside_a_table_takes_the_empty_lines_too() {
    const TABLE: &str = "| a | b |\n|---|---|";
    let end = TABLE_MARK.len();
    for (md, at) in [
        (TABLE.to_owned(), end),
        (TABLE.to_owned(), 0),
        (format!("{TABLE}\n\n"), end + 1),
    ] {
        let mut rt = rt(&md);
        rt.state.ed.doc.set_caret(at);
        rt.state.ed.doc.focused = true;
        settle(&mut rt);
        let before = rt.state.ed.doc.text.clone();
        typ(&mut rt, "x");
        let after = rt.state.ed.doc.text.clone();
        rt.state.ed.doc.undo();
        settle(&mut rt);
        assert_eq!(rt.state.ed.doc.text, before, "{md:?} at {at}");
        rt.state.ed.doc.redo();
        settle(&mut rt);
        assert_eq!(rt.state.ed.doc.text, after, "{md:?} at {at}");
    }
}

#[test]
fn redo_brings_back_every_word_from_an_input_method_under_a_table() {
    let mut rt = rt("| a | b |\n|---|---|\n\n");
    rt.state.ed.doc.set_caret(TABLE_MARK.len() + 1);
    rt.state.ed.doc.focused = true;
    settle(&mut rt);
    let before = rt.state.ed.doc.text.clone();
    for word in ["旅行", "の", "費用"] {
        rt.ime(rune::Ime::Commit(word.into()));
        settle(&mut rt);
        rt.state.ed.doc.break_history_group();
    }
    let all = rt.state.ed.doc.text.clone();
    assert!(all.ends_with("\n\n旅行の費用"), "{all:?}");
    let steps = rt.state.ed.doc.history_len().0;
    for _ in 0..steps {
        rt.state.ed.doc.undo();
        settle(&mut rt);
    }
    assert_eq!(rt.state.ed.doc.text, before);
    for _ in 0..steps {
        rt.state.ed.doc.redo();
        settle(&mut rt);
    }
    assert_eq!(rt.state.ed.doc.text, all);
}

/// Text can still get on a table's line, by Backspace under it say: it's written apart too.
#[test]
fn text_on_a_tables_line_is_written_with_an_empty_line_between() {
    let mut ed = Editor::from_markdown("| a | b |\n|---|---|");
    ed.caret_to_end();
    ed.doc.insert("after");
    let md = ed.to_markdown();
    assert_eq!(md, "| a | b |\n|---|---|\n\nafter\n");
    assert_eq!(Editor::from_markdown(&md).to_markdown(), md);
}

#[test]
fn an_answer_with_a_table_reads_it_as_a_table() {
    let view = markdown::from_markdown("Here:\n\n| a | b |\n|---|---|\n| 1 | 2 |");
    assert_eq!(view.pills().filter(|(_, id)| is_table(id)).count(), 1);
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

fn at_of(ed: &Editor) -> usize {
    ed.tables()[0].0.start
}

fn typed(ed: &mut Editor, s: &str) {
    ed.cell.edit.insert(s);
    ed.sync_cell();
}

fn only_table(ed: &Editor) -> table::Table {
    table::parse(&ed.tables()[0].1).unwrap()
}

#[test]
fn typing_in_a_cell_writes_the_table_and_undo_takes_it_back() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    assert!(ed.open_cell(at, 1, 0));
    assert!(ed.cell.edit.focused && !ed.doc.focused);
    assert_eq!(ed.cell.edit.text, "Dec 23");
    typed(&mut ed, ", lunch | tip");
    let t = only_table(&ed);
    assert_eq!(t.rows[0][0], "Dec 23, lunch | tip");
    assert_eq!(
        ed.to_markdown(),
        "# Expenses\n\n| Date | Amount |\n|---|--:|\n| Dec 23, lunch \\| tip | 12 |\n\nThat's all.\n"
    );
    // Nothing changed: no new edit.
    assert!(!ed.sync_cell());
    // The note's undo takes the cell back, and the cell shows it.
    ed.doc.undo();
    assert!(ed.sync_cell());
    assert_eq!(ed.cell.edit.text, "Dec 23");
    assert_eq!(ed.to_markdown(), NOTE, "back as the file had it");
}

#[test]
fn bold_typed_in_a_cell_is_saved_as_markdown() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 0, 1);
    ed.cell.edit.set_selection(0, ed.cell.edit.text.len());
    ed.cell.edit.toggle_mark(rune::Mark::Bold);
    ed.sync_cell();
    assert_eq!(only_table(&ed).header[1], "**Amount**");
}

#[test]
fn a_table_changed_elsewhere_reloads_the_cell_or_closes_it() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 1, 1);
    // An agent rewrites the note: the cell shows the new value.
    let doc = markdown::markdown_to_doc(&NOTE.replace("| 12 |", "| 15 |"));
    ed.replace_doc(doc);
    assert!(ed.sync_cell());
    assert_eq!(ed.cell.edit.text, "15");
    // The table goes: the cell closes.
    ed.replace_doc(markdown::markdown_to_doc("# Expenses\n"));
    assert!(ed.sync_cell());
    assert_eq!(ed.cell.at, None);
}

#[test]
fn clicking_back_into_the_text_closes_the_cell() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 1, 1);
    ed.doc.focused = true;
    assert!(ed.sync_cell());
    assert_eq!(ed.cell.at, None);
}

#[test]
fn tab_walks_the_cells_and_adds_a_row_at_the_end() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 0, 0);
    let pos = |ed: &Editor| ed.cell.at.map(|c| (c.row, c.col));
    ed.cell_step(false);
    assert_eq!(pos(&ed), Some((0, 1)));
    ed.cell_step(false);
    assert_eq!(pos(&ed), Some((1, 0)));
    ed.cell_step(true);
    assert_eq!(pos(&ed), Some((0, 1)));
    ed.open_cell(at, 1, 1);
    ed.cell_step(false);
    assert_eq!(pos(&ed), Some((2, 0)), "a new row");
    assert_eq!(only_table(&ed).rows.len(), 2);
    ed.open_cell(at, 0, 0);
    assert!(ed.cell_step(true));
    assert_eq!(pos(&ed), Some((0, 0)), "Shift+Tab in the first cell stays");
}

#[test]
fn return_adds_a_row_under_the_cell_and_moves_into_it() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 0, 1);
    let enter = KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    };
    assert!(ed.cell_key(&enter));
    assert_eq!(
        ed.cell.at,
        Some(CellAt {
            table: at,
            row: 1,
            col: 1
        })
    );
    let t = only_table(&ed);
    assert_eq!(t.rows, [vec!["", ""], vec!["Dec 23", "12"]]);
    // Shift+Return can't put a line break in a cell: it does nothing.
    let shift_enter = KeyEvent {
        key: Key::Enter,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    };
    assert!(ed.cell_key(&shift_enter));
    assert_eq!(only_table(&ed).rows.len(), 2);
}

#[test]
fn rows_and_columns_are_added_and_deleted_and_each_is_one_undo() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 1, 0);
    assert!(ed.table_op(TableOp::ColumnRight));
    assert_eq!(only_table(&ed).header, ["Date", "", "Amount"]);
    assert_eq!(ed.cell.at.map(|c| c.col), Some(1));
    assert!(ed.table_op(TableOp::DeleteColumn));
    assert_eq!(only_table(&ed).header, ["Date", "Amount"]);
    assert!(ed.table_op(TableOp::DeleteRow));
    assert!(only_table(&ed).rows.is_empty());
    // On the header now: there's no row to delete.
    assert_eq!(ed.cell.at.map(|c| c.row), Some(0));
    assert!(!ed.table_op(TableOp::DeleteRow));
    ed.doc.undo();
    assert_eq!(only_table(&ed).rows.len(), 1, "undo brings the row back");
    ed.sync_cell();
    assert!(ed.table_op(TableOp::DeleteColumn));
    assert!(!ed.table_op(TableOp::DeleteColumn), "the last column stays");
    assert!(ed.table_op(TableOp::DeleteTable));
    assert!(ed.tables().is_empty());
    assert_eq!(ed.to_markdown(), "# Expenses\n\n\nThat's all.\n");
    assert!(ed.doc.focused);
    ed.doc.undo();
    assert_eq!(ed.tables().len(), 1, "undo brings the table back");
}

#[test]
fn escape_and_the_arrows_go_back_to_the_text() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 1, 1);
    let k = |key| KeyEvent {
        key,
        mods: Mods::default(),
    };
    assert!(ed.cell_key(&k(Key::Up)));
    assert_eq!(ed.cell.at.map(|c| c.row), Some(0));
    assert!(ed.cell_key(&k(Key::Up)));
    assert_eq!(ed.cell.at, None);
    assert!(ed.doc.focused);
    let line_above = ed.doc.text[..at].trim_end_matches('\n').len();
    assert!(ed.doc.focus <= at && ed.doc.focus >= line_above.saturating_sub(1));
    ed.open_cell(at, 1, 1);
    assert!(ed.cell_key(&k(Key::Down)));
    assert_eq!(ed.cell.at, None);
    assert!(ed.doc.focus > at);
    ed.open_cell(at, 1, 1);
    assert!(ed.cell_key(&k(Key::Escape)));
    assert_eq!(ed.cell.at, None);
    assert_eq!(ed.doc.focus, at + table::TABLE_MARK.len());
}

#[test]
fn option_command_t_makes_a_table() {
    let mut ed = Editor::from_markdown("Shopping");
    ed.doc.focused = true;
    let ev = KeyEvent {
        key: Key::Command('t'),
        mods: Mods {
            cmd: true,
            alt: true,
            ..Mods::default()
        },
    };
    assert!(ed.key(&ev));
    assert_eq!(ed.tables().len(), 1);
    assert_eq!(ed.cell.at.map(|c| (c.row, c.col)), Some((0, 0)));
    typed(&mut ed, "Item");
    assert_eq!(
        ed.to_markdown(),
        "Shopping\n| Item |  |\n| --- | --- |\n|  |  |\n"
    );
    // One undo takes the cell's text back, another the table.
    ed.doc.undo();
    ed.doc.undo();
    assert_eq!(ed.to_markdown(), "Shopping\n");
}

#[test]
fn return_after_a_typed_header_and_delimiter_makes_a_table() {
    let mut ed = Editor::from_markdown("");
    ed.doc.focused = true;
    ed.doc.insert("| Date | Amount |\n|---|---|");
    let enter = KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    };
    assert!(ed.key(&enter));
    let t = only_table(&ed);
    assert_eq!(t.header, ["Date", "Amount"]);
    assert_eq!(t.rows.len(), 1);
    assert_eq!(ed.cell.at.map(|c| (c.row, c.col)), Some((1, 0)));
    // Not after a line that isn't a header.
    let mut ed = Editor::from_markdown("");
    ed.doc.focused = true;
    ed.doc.insert("plain\n|---|---|");
    assert!(!ed.key(&enter) || ed.tables().is_empty());
}

#[test]
fn a_cell_of_a_table_that_isnt_there_wont_open() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    assert!(!ed.open_cell(at + 1, 0, 0));
    assert!(!ed.open_cell(at, 9, 0));
    assert!(!ed.open_cell(at, 0, 9));
    assert_eq!(ed.cell.at, None);
    assert!(!ed.table_op(TableOp::RowBelow));
    assert!(!ed.cell_step(false));
    assert!(!ed.leave_table());
}

#[test]
fn pasted_line_breaks_stay_on_the_cells_line() {
    let mut ed = Editor::from_markdown(NOTE);
    let at = at_of(&ed);
    ed.open_cell(at, 1, 0);
    typed(&mut ed, "\nsecond line");
    assert_eq!(only_table(&ed).rows[0][0], "Dec 23 second line");
    assert!(ed.to_markdown().contains("| Dec 23 second line | 12 |"));
}

// ---------------------------------------------------------------------------------------------
// The grid, headless
// ---------------------------------------------------------------------------------------------

fn rt(md: &str) -> Runtime<S> {
    let mut rt = test_support::window(md, Box::new(attach::NoFiles), (700.0, 600.0));
    settle(&mut rt);
    rt
}

/// Frames, with the app's per-frame step that writes a cell into its table.
fn settle(rt: &mut Runtime<S>) {
    rt.frame(0.0);
    for _ in 0..8 {
        rt.state.ed.sync_cell();
        rt.state.ed.part_written_under_table();
        rt.invalidate();
        rt.frame(1.0 / 60.0);
    }
}

fn key(rt: &mut Runtime<S>, k: Key, mods: Mods) {
    rt.key(KeyEvent { key: k, mods });
    settle(rt);
}

fn typ(rt: &mut Runtime<S>, s: &str) {
    for c in s.chars() {
        key(rt, Key::Text(c.to_string()), Mods::default());
    }
}

fn grid(rt: &Runtime<S>) -> String {
    format!("table-{}", at_of(&rt.state.ed))
}

#[test]
fn the_grid_is_drawn_with_a_cell_per_value() {
    let rt = rt(NOTE);
    let g = grid(&rt);
    assert!(rt.find(&g).is_some(), "the grid is drawn");
    assert!(rt.find("c0-0").is_some() && rt.find("c1-1").is_some());
    let a11y = format!("{:?}", rt.accessibility_json());
    for s in ["Date", "Amount", "Dec 23", "12"] {
        assert!(a11y.contains(s), "{s}");
    }
}

#[test]
fn clicking_a_cell_edits_it_and_typing_saves_into_the_note() {
    let mut rt = rt(NOTE);
    rt.click("c1-0");
    settle(&mut rt);
    assert_eq!(rt.state.ed.cell.at.map(|c| (c.row, c.col)), Some((1, 0)));
    assert!(rt.find(table_view::CELL_KEY).is_some(), "the cell's field");
    assert!(rt.find("table-bar").is_some(), "the table's bar");
    typ(&mut rt, "!");
    assert!(rt.state.ed.to_markdown().contains("| Dec 23! | 12 |"));
    // Tab moves on, and the field follows.
    key(&mut rt, Key::Tab, Mods::default());
    assert_eq!(rt.state.ed.cell.at.map(|c| (c.row, c.col)), Some((1, 1)));
    typ(&mut rt, "5");
    assert!(rt.state.ed.to_markdown().contains("| Dec 23! | 125 |"));
    // The bar's buttons work.
    rt.click("table-row");
    settle(&mut rt);
    assert_eq!(only_table(&rt.state.ed).rows.len(), 2);
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.ed.cell.at, None);
    assert!(rt.find("table-bar").is_none());
}

#[test]
fn the_tables_line_is_hidden_and_the_note_text_around_it_still_edits() {
    let mut rt = rt(NOTE);
    let end = rt.state.ed.doc.text.len();
    rt.state.ed.doc.set_caret(end);
    settle(&mut rt);
    typ(&mut rt, " Done.");
    assert!(rt.state.ed.to_markdown().ends_with("That's all. Done.\n"));
    assert_eq!(rt.state.ed.tables().len(), 1);
}

#[test]
fn the_cell_stays_with_its_table_when_text_above_moves_it() {
    let md = "| a | b |\n|---|---|\n| 1 | 2 |\n\n| c | d |\n|---|---|\n| 3 | 4 |\n";
    let mut ed = Editor::from_markdown(md);
    let second = ed.tables()[1].0.start;
    ed.open_cell(second, 1, 0);
    assert_eq!(ed.cell.edit.text, "3");
    // An agent adds a line at the top: both tables move.
    ed.replace_doc(markdown::markdown_to_doc(&format!("Intro line\n{md}")));
    ed.sync_cell();
    let second = ed.tables()[1].0.start;
    assert_eq!(ed.cell.at.map(|c| c.table), Some(second));
    typed(&mut ed, "!");
    let t = table::parse(&ed.tables()[1].1).unwrap();
    assert_eq!(t.rows[0][0], "3!");
    let first = table::parse(&ed.tables()[0].1).unwrap();
    assert_eq!(first.rows[0][0], "1", "the other table is untouched");
}

/// A note with `n` tables that read the same, a line of text after each.
fn same_tables(n: usize) -> String {
    (1..=n)
        .map(|i| format!("| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter {i}\n"))
        .collect()
}

/// The first body cell of every table in the note.
fn first_cells(ed: &Editor) -> Vec<String> {
    let cell = |(_, md): (_, String)| table::parse(&md).unwrap().rows[0][0].clone();
    ed.tables().into_iter().map(cell).collect()
}

#[test]
fn typing_stays_in_its_table_when_another_reads_the_same() {
    let md = same_tables(3);
    // What an agent puts above: some text, and as much as moves the first table to where the
    // second one was.
    let start = |ed: &Editor, i: usize| ed.tables()[i].0.start;
    let ed = Editor::from_markdown(&md);
    let gap = start(&ed, 1) - start(&ed, 0);
    for above in ["Intro".to_owned(), "x".repeat(gap - 1)] {
        let mut ed = Editor::from_markdown(&md);
        ed.open_cell(start(&ed, 1), 1, 0);
        ed.replace_doc(markdown::markdown_to_doc(&format!("{above}\n{md}")));
        typed(&mut ed, "!");
        assert_eq!(first_cells(&ed), ["1", "1!", "1"], "{} above", above.len());
        // And back in the same note, now that the tables differ.
        ed.doc.undo();
        ed.sync_cell();
        typed(&mut ed, "?");
        assert_eq!(first_cells(&ed), ["1", "1?", "1"]);
    }
}

#[test]
fn a_table_that_reads_the_same_coming_or_going_doesnt_take_the_typing() {
    let md = same_tables(3);
    let open_second = || {
        let mut ed = Editor::from_markdown(&md);
        let second = ed.tables()[1].0.start;
        ed.open_cell(second, 1, 0);
        ed
    };
    // The first one changes: only two read the same now.
    let mut ed = open_second();
    ed.replace_doc(markdown::markdown_to_doc(&md.replacen("| 1 |", "| 9 |", 1)));
    typed(&mut ed, "!");
    assert_eq!(first_cells(&ed), ["9", "1!", "1"]);
    // The first one goes, with its line.
    let mut ed = open_second();
    let rest = md.split_once("After 1\n").unwrap().1;
    ed.replace_doc(markdown::markdown_to_doc(rest));
    typed(&mut ed, "!");
    assert_eq!(first_cells(&ed), ["1!", "1"]);
    // One more comes at the top.
    let mut ed = open_second();
    let more = format!("{}{md}", same_tables(1).replace("After 1", "New"));
    ed.replace_doc(markdown::markdown_to_doc(&more));
    typed(&mut ed, "!");
    assert_eq!(first_cells(&ed), ["1", "1", "1!", "1"]);
}

#[test]
fn a_cell_whose_table_goes_closes_and_leaves_its_neighbour_alone() {
    let other = "| c | d |\n|---|---|\n| 3 | 4 |\n";
    let md = format!("{other}\n{}", same_tables(1));
    let mut ed = Editor::from_markdown(&md);
    let second = ed.tables()[1].0.start;
    ed.open_cell(second, 1, 0);
    ed.replace_doc(markdown::markdown_to_doc(&format!("{other}\nAfter 1\n")));
    typed(&mut ed, "!");
    assert_eq!(ed.cell.at, None);
    assert_eq!(first_cells(&ed), ["3"]);
    // The neighbour below moves up into its place.
    for between in ["\n", "\nSome text\n\n"] {
        let rest = format!("{other}\nAfter\n");
        let md = format!("Intro\n\n| a | b |\n|---|---|\n| 1 | 2 |\n{between}{rest}");
        let mut ed = Editor::from_markdown(&md);
        let first = at_of(&ed);
        ed.open_cell(first, 1, 0);
        ed.replace_doc(markdown::markdown_to_doc(&format!("Intro\n\n{rest}")));
        assert_eq!(at_of(&ed), first, "just where the one being edited was");
        typed(&mut ed, "!");
        assert_eq!(ed.cell.at, None);
        assert_eq!(first_cells(&ed), ["3"]);
    }
}

#[test]
fn a_table_on_the_first_line_doesnt_name_the_note() {
    let notes =
        crate::notes::Notes::from_markdown(&["| a | b |\n|---|---|\n| 1 | 2 |\nExpenses\n"]);
    assert_eq!(notes.open().title(), "Expenses");
}

#[test]
fn a_ragged_table_draws_only_its_columns() {
    let rt = rt("| a | b |\n|---|---|\n| 1 | 2 | 3 | 4 |\n| 5 |\n");
    assert!(rt.find("c1-1").is_some() && rt.find("c2-1").is_some());
    assert!(rt.find("c1-2").is_none(), "an extra cell isn't a column");
}
