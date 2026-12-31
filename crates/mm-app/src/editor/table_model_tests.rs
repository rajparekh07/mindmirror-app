//! Tests of the table model alone: reading and writing a table's Markdown, and changing its
//! rows, columns and cells.

use super::*;

#[test]
fn reads_a_plain_table() {
    let t = parse("| Date | Amount |\n|---|--:|\n| Dec 23 | 12 |").unwrap();
    assert_eq!(t.header, ["Date", "Amount"]);
    assert_eq!(t.aligns, [None, Some(Align::Right)]);
    assert_eq!(t.rows, [["Dec 23", "12"]]);
}

#[test]
fn reads_tables_without_outer_pipes_and_with_alignments() {
    let t = parse("a | b | c\n:-- | :-: | ---:\n1 | 2 | 3").unwrap();
    assert_eq!(t.header, ["a", "b", "c"]);
    assert_eq!(
        t.aligns,
        [Some(Align::Left), Some(Align::Center), Some(Align::Right)]
    );
    assert_eq!(t.rows, [["1", "2", "3"]]);
}

#[test]
fn reads_what_an_agent_wrote_with_a_stray_pipe() {
    // A table an agent wrote: a doubled pipe at the end of the delimiter row.
    let md = "| Date | Description | Amount |\n|---|---|---||\n| Dec 23, 2026 | 12 | 123 |\n| | | |\n| | | |";
    let t = parse(md).unwrap();
    assert_eq!(t.header, ["Date", "Description", "Amount"]);
    assert_eq!(t.rows.len(), 3);
    assert_eq!(t.rows[0], ["Dec 23, 2026", "12", "123"]);
    assert_eq!(t.rows[1], ["", "", ""]);
}

#[test]
fn short_rows_are_padded_and_extra_cells_kept() {
    let t = parse("|a|b|\n|-|-|\n|1|\n|1|2|3|").unwrap();
    assert_eq!(t.rows, [vec!["1", ""], vec!["1", "2", "3"]]);
    // Shown as two columns; the third cell isn't one of them.
    assert_eq!(t.cell(2, 2), None);
}

#[test]
fn editing_one_cell_keeps_every_other_line_and_cell_as_written() {
    // A ragged table: the last row has two extra cells.
    let md = "| a | b | c |\n|---|---|---|\n| 1 |\n| 1 | 2 | 3 | 4 | 5 |";
    let mut t = parse(md).unwrap();
    assert!(t.set_cell(0, 0, "aQ"));
    assert_eq!(
        t.to_markdown(),
        "| aQ | b | c |\n|---|---|---|\n| 1 |\n| 1 | 2 | 3 | 4 | 5 |"
    );
    // An edit in the long row keeps its extra cells and its spacing.
    let mut t = parse("a|b\n-|-\n1|2|  3  ").unwrap();
    t.set_cell(1, 1, "two");
    assert_eq!(t.to_markdown(), "a|b\n-|-\n1|two|  3  ");
    // An empty cell gets spaces round what's typed.
    let mut t = parse("| a | b |\n|---|---|\n||  |").unwrap();
    t.set_cell(1, 0, "x");
    t.set_cell(1, 1, "y|z");
    assert_eq!(t.to_markdown(), "| a | b |\n|---|---|\n| x | y\\|z |");
    // A cell the short row doesn't have: that row alone is written anew.
    let mut t = parse("  | a | b |\n  |:-:|---|\n  | 1 |\n  | 3 | 4 |").unwrap();
    t.set_cell(1, 1, "2");
    assert_eq!(
        t.to_markdown(),
        "  | a | b |\n  |:-:|---|\n  | 1 | 2 |\n  | 3 | 4 |"
    );
    // A new row is written in the table's own indent and pipe style; the rest stay.
    let mut t = parse("a | b\n:-: | ---\n1 | 2").unwrap();
    t.insert_row(1);
    t.set_cell(2, 0, "x");
    assert_eq!(t.to_markdown(), "a | b\n:-: | ---\n1 | 2\nx | ");
}

/// Saves `t` and reads it back: the cells must be the same.
fn reloads(t: &Table) -> Table {
    let md = t.to_markdown();
    let back = parse(&md).unwrap_or_else(|| panic!("not a table any more:\n{md}"));
    assert_eq!(back, *t, "read back differently:\n{md}");
    back
}

#[test]
fn a_blank_first_cell_without_outer_pipes_keeps_its_column() {
    // Clearing cell (1,0) must not write ` | 2`, which reads back as ["2", ""].
    for md in ["a | b\n--|--\n1 | 2", "a|b\n-|-\n1|2"] {
        let mut t = parse(md).unwrap();
        t.set_cell(1, 0, "");
        let back = reloads(&t);
        assert_eq!(back.rows, [["", "2"]], "{md}");
        // Only that line gets outer pipes; the header and delimiter stay as written.
        let lines: Vec<String> = t.to_markdown().lines().map(str::to_owned).collect();
        assert_eq!(lines[..2], md.lines().take(2).collect::<Vec<_>>()[..]);
        assert!(lines[2].starts_with('|'), "{}", lines[2]);
    }
    // Clearing the header's first cell: the table stays a table of two columns.
    let mut t = parse("a | b\n--|--\n1 | 2").unwrap();
    t.set_cell(0, 0, "");
    assert_eq!(reloads(&t).header, ["", "b"]);
    // A new row with only its second cell filled.
    let mut t = parse("a | b\n--|--\n1 | 2").unwrap();
    t.insert_row(1);
    t.set_cell(2, 1, "x");
    assert_eq!(reloads(&t).rows[1], ["", "x"]);
    // Deleting column 0 when the next cell of a row is blank.
    let mut t = parse("a | b | c\n--|--|--\n1 |  | 3").unwrap();
    t.remove_column(0);
    assert_eq!(reloads(&t).rows, [["", "3"]]);
    // A row that's all blank.
    let mut t = parse("a | b\n--|--\n1 | 2").unwrap();
    t.set_cell(1, 0, "");
    t.set_cell(1, 1, "");
    assert_eq!(reloads(&t).rows, [["", ""]]);
    // A blank last cell needs nothing: a short row reads back padded.
    let mut t = parse("a | b\n--|--\n1 | 2").unwrap();
    t.set_cell(1, 1, "");
    reloads(&t);
    assert_eq!(t.to_markdown(), "a | b\n--|--\n1 | ");
}

#[test]
fn every_edit_reads_back_as_its_cells() {
    // Each cell of each style set to each value, alone and in turn: a save and a reload
    // give the same cells.
    let tables = [
        "a | b | c\n--|:-:|--\n1 | 2 | 3\n4 | 5 | 6",
        "a|b|c\n-|-|-\n1|2|3\n4|5|6",
        "| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n| 4 | 5 | 6 |",
        "  a | b | c\n  --|--|--\n  1 | `x|y` | 3\n  4 | 5 | 6",
    ];
    let values = ["", "x", "a|b", "`c`", "`", r"\", " "];
    for md in tables {
        for v in values {
            let mut t = parse(md).unwrap();
            for row in 0..=t.rows.len() {
                for col in 0..t.columns() {
                    let mut one = parse(md).unwrap();
                    one.set_cell(row, col, v);
                    let back = parse(&one.to_markdown()).expect("still a table");
                    assert_eq!(back.columns(), 3, "{md:?} ({row},{col}) = {v:?}");
                    assert_eq!(back.rows.len(), 2);
                    let read = |t: &Table| -> Vec<Vec<String>> {
                        std::iter::once(&t.header)
                            .chain(&t.rows)
                            .map(|r| r.iter().map(|c| as_read(c)).collect())
                            .collect()
                    };
                    assert_eq!(read(&back), read(&one), "{md:?} ({row},{col}) = {v:?}");
                    t.set_cell(row, col, v);
                    let all = parse(&t.to_markdown()).expect("still a table");
                    assert_eq!(all.columns(), 3, "{md:?} up to ({row},{col}) = {v:?}");
                }
            }
        }
    }
}

#[test]
fn one_column_without_outer_pipes_gets_a_real_delimiter() {
    // A bare `---` isn't a delimiter row: the table would end at once.
    for md in [
        "a | b\n--|--\n1 | 2",
        "a|b\n-|-\n1|2",
        "a | b |\n--|--|\n1 | 2 |",
        "  a | b\n  --|--\n  1 | 2",
    ] {
        let mut t = parse(md).unwrap();
        assert!(t.remove_column(1));
        let back = reloads(&t);
        assert_eq!(back.header, ["a"], "{md}");
        assert_eq!(back.rows, [["1"]], "{md}");
        assert!(
            t.to_markdown().lines().nth(1).unwrap().contains("| --- |"),
            "{}",
            t.to_markdown()
        );
        // And it reads as a table in a note, not a heading under a rule.
        let doc = super::super::markdown::from_markdown(&t.to_markdown());
        assert_eq!(doc.text, TABLE_MARK, "{md}");
    }
    // With two columns the table's own style stays.
    let mut t = parse("a | b | c\n--|--|--\n1 | 2 | 3").unwrap();
    t.remove_column(2);
    assert_eq!(t.to_markdown(), "a | b\n--- | ---\n1 | 2");
}

#[test]
fn a_header_that_starts_like_another_block_stays_a_table() {
    for v in [
        "# x", "- x", "1. x", "+ x", "~~~", "- [ ] x", "> x", "    x", "***", "```",
    ] {
        let mut t = parse("a | b\n--|--\n1 | 2").unwrap();
        assert!(t.set_cell(0, 0, v));
        let md = t.to_markdown();
        let doc = super::super::markdown::from_markdown(&md);
        assert_eq!(doc.text, TABLE_MARK, "{v:?} saved as\n{md}");
        let back = parse(&md).unwrap();
        assert_eq!(as_read(&back.header[0]), as_read(v), "{v:?}");
        assert_eq!(back.header[1], "b");
        // Only the header line changed style.
        assert_eq!(md.lines().nth(1), Some("--|--"), "{v:?}");
        assert_eq!(md.lines().nth(2), Some("1 | 2"), "{v:?}");
    }
    // A plain header cell keeps the table's own style.
    let mut t = parse("a | b\n--|--\n1 | 2").unwrap();
    t.set_cell(0, 0, "x");
    assert_eq!(t.to_markdown(), "x | b\n--|--\n1 | 2");
}

#[test]
fn a_cell_full_of_backticks_is_written_quickly() {
    // Runs of many lengths, none closed: each length is looked for once.
    let mut cell = String::new();
    for n in 1..200 {
        cell.push_str(&"`".repeat(n));
        cell.push('x');
    }
    let cell = cell.repeat(20);
    let start = std::time::Instant::now();
    let out = escape_cell(&cell);
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
    // Every run here has a twin later on (the text repeats), so the last copy's runs are
    // the only ones left open.
    assert!(out.len() >= cell.len());
    assert_eq!(escape_cell("`a|b` x ` y"), r"`a\|b` x \` y");
}

#[test]
fn a_backtick_that_opens_no_code_doesnt_join_cells() {
    // Making (1,1) code next to an unclosed backtick must not join the two into one cell.
    let mut t = parse("| a | b |\n|---|---|\n| `x | y |").unwrap();
    assert!(t.set_cell(1, 1, "`y`"));
    // The stray backtick is escaped, which shows the same: a plain backtick.
    assert_eq!(t.to_markdown(), "| a | b |\n|---|---|\n| \\`x | `y` |");
    assert_eq!(parse(&t.to_markdown()).unwrap().rows, [[r"\`x", "`y`"]]);
    // Editing a cell beside an unclosed backtick keeps that cell as written.
    let mut t = parse("| a | b |\n|---|---|\n| `x | y |").unwrap();
    t.set_cell(1, 1, "z");
    assert_eq!(t.to_markdown(), "| a | b |\n|---|---|\n| `x | z |");
    // Real code spans are written as they are, their pipes escaped.
    assert_eq!(escape_cell("`a|b` and ``c`d``"), r"`a\|b` and ``c`d``");
    assert_eq!(escape_cell(r"`a\|b`"), r"`a\|b`");
    assert_eq!(escape_cell("a ` b"), r"a \` b");
}

#[test]
fn an_escaped_backslash_before_a_pipe_stays() {
    // `\\|` in a code span: the backslash is the code's own, so it stays.
    assert_eq!(split_row(r"| `a\\|b` | c |").unwrap(), [r"`a\\|b`", "c"]);
    assert_eq!(unescape_pipes(r"a\|b"), "a|b");
    assert_eq!(unescape_pipes(r"a\\|b"), r"a\\|b");
}

#[test]
fn a_pipe_in_a_code_span_belongs_to_the_code() {
    let t = parse("| a | b |\n|---|---|\n| `x|y` | 2 |").unwrap();
    assert_eq!(t.rows, [["`x|y`", "2"]]);
    let mut t = t;
    t.set_cell(1, 1, "3");
    assert_eq!(t.to_markdown(), "| a | b |\n|---|---|\n| `x|y` | 3 |");
    // A double-backtick span, and an unclosed backtick (which is just a character).
    assert_eq!(split_row("``a|`b`` | c").unwrap(), ["``a|`b``", "c"]);
    assert_eq!(split_row("`a | b").unwrap(), ["`a", "b"]);
    assert_eq!(separators("x `|` y"), Vec::<usize>::new());
    assert_eq!(separators(r"a \| b | c"), [7]);
}

#[test]
fn spaces_other_than_plain_ones_stay_in_cells() {
    let t = parse("| a | b |\n|---|---|\n| \u{a0}x\u{a0} | 2 |").unwrap();
    assert_eq!(t.rows[0][0], "\u{a0}x\u{a0}");
}

#[test]
fn escaped_pipes_stay_in_their_cell() {
    let t = parse(
        r"| a \| b | `x\|y` |
|---|---|
| 1 | 2 |",
    )
    .unwrap();
    assert_eq!(t.header, ["a | b", "`x|y`"]);
    let md = t.to_markdown();
    assert!(md.starts_with(r"| a \| b | `x\|y` |"), "{md}");
    assert_eq!(parse(&md).unwrap(), t);
}

#[test]
fn not_tables() {
    for md in [
        "just text",
        "| a | b |",
        "| a | b |\n| --- |",
        "| a | b |\n| -- | x |",
        "a | b\nnot a delimiter",
        "    | indented | code |\n    | --- | --- |",
        "\t| tab | code |\n\t| --- | --- |",
        "",
    ] {
        assert_eq!(parse(md), None, "{md:?}");
    }
    let wide = format!(
        "{}\n{}",
        "|a".repeat(MAX_COLUMNS + 1) + "|",
        "|-".repeat(MAX_COLUMNS + 1) + "|"
    );
    assert_eq!(parse(&wide), None);
}

#[test]
fn a_table_ends_at_a_blank_line_or_a_line_without_pipes() {
    let lines = ["|a|b|", "|-|-|", "|1|2|", "", "|3|4|"];
    assert_eq!(starts_table(&lines), Some(3));
    let lines = ["|a|b|", "|-|-|", "|1|2|", "after"];
    assert_eq!(starts_table(&lines), Some(3));
}

#[test]
fn writes_its_own_form_and_reads_it_back() {
    let mut t = Table::blank(3, 1);
    t.set_cell(0, 0, "Date");
    t.set_cell(0, 2, "**Amount**");
    t.aligns[2] = Some(Align::Right);
    t.set_cell(1, 0, "Dec 23");
    t.set_cell(1, 2, "12\nsplit");
    let md = t.to_markdown();
    assert_eq!(
        md,
        "| Date |  | **Amount** |\n| --- | --- | --: |\n| Dec 23 |  | 12 split |"
    );
    assert_eq!(parse(&md).unwrap(), t);
}

#[test]
fn rows_and_columns_come_and_go() {
    let mut t = Table::blank(2, 1);
    t.insert_row(5);
    assert_eq!(t.rows.len(), 2);
    assert!(t.insert_column(1));
    assert_eq!(t.columns(), 3);
    assert!(t.rows.iter().all(|r| r.len() == 3));
    assert!(t.remove_column(0));
    assert!(t.remove_column(0));
    assert!(!t.remove_column(0), "the last column stays");
    assert!(t.remove_row(0));
    assert!(!t.remove_row(9));
    assert!(!t.set_cell(9, 0, "x"));
    let mut full = Table::blank(MAX_COLUMNS, 0);
    assert!(!full.insert_column(0));
}
