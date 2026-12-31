//! The PDF export: a file readers open (objects where the cross-reference table says), the
//! note's text in the base fonts' encoding, wrapping, page breaks and numbers.

use super::blocks::Block;
use super::text::{Face, pdf_string, spans, width, win_ansi, wrap, wrap_code};
use super::*;

/// The PDF for `md`, with no fallback fonts (so tests don't depend on the computer's fonts).
fn to_pdf(title: &str, md: &str) -> Vec<u8> {
    render(title, md, None, Fallback::files(Vec::new()))
}

/// Every stream in `pdf`, decompressed, in file order.
fn streams(pdf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = find(pdf, b"stream\n", at) {
        let start = i + 7;
        let Some(end) = find(pdf, b"\nendstream", start) else {
            break;
        };
        let body = &pdf[start..end];
        let head = String::from_utf8_lossy(&pdf[at..i]);
        let text = if head
            .rsplit("<<")
            .next()
            .is_some_and(|d| d.contains("/FlateDecode"))
        {
            rune_deflate::decompress_zlib(body).unwrap_or_default()
        } else {
            body.to_vec()
        };
        out.push(String::from_utf8_lossy(&text).into_owned());
        at = end + 10;
    }
    out
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Every `N 0 obj` sits at the offset the xref table gives it.
fn check_xref(pdf: &[u8]) {
    let text = ascii(pdf);
    let start: usize = text
        .rsplit("startxref\n")
        .next()
        .and_then(|t| t.lines().next())
        .and_then(|n| n.trim().parse().ok())
        .expect("startxref");
    assert!(
        text[start..].starts_with("xref\n"),
        "startxref points at the table"
    );
    let mut lines = text[start..].lines().skip(1);
    let count: usize = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse().ok())
        .expect("xref count");
    lines.next(); // object 0
    for n in 1..count {
        let off: usize = lines.next().unwrap()[..10].parse().unwrap();
        let head = format!("{n} 0 obj\n");
        assert!(
            pdf[off..].starts_with(head.as_bytes()),
            "object {n} at {off}"
        );
    }
    assert!(text.ends_with("%%EOF\n"));
}

/// `pdf` with each byte past ASCII as `?`, so string offsets are byte offsets.
fn ascii(pdf: &[u8]) -> String {
    pdf.iter()
        .map(|b| if b.is_ascii() { char::from(*b) } else { '?' })
        .collect()
}

/// The text drawn on the pages, in drawing order (`(...) Tj` strings, escapes undone).
fn drawn(pdf: &[u8]) -> Vec<String> {
    let text = streams(pdf).join("\n");
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(i) = line.find(" Td (")
            && let Some(j) = line.rfind(") Tj")
        {
            out.push(unescape(&line[i + 5..j]));
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            if b[i + 1].is_ascii_digit() {
                let v = u8::from_str_radix(&s[i + 1..i + 4], 8).unwrap();
                out.push(char::from(v));
                i += 4;
            } else {
                out.push(char::from(b[i + 1]));
                i += 2;
            }
        } else {
            out.push(char::from(b[i]));
            i += 1;
        }
    }
    out
}

fn pages(pdf: &[u8]) -> usize {
    String::from_utf8_lossy(pdf).matches("/Type /Page ").count()
}

#[test]
fn a_note_becomes_a_pdf_readers_can_open() {
    let pdf = to_pdf("Weekend in Lisbon", crate::SAMPLE);
    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    check_xref(&pdf);
    assert_eq!(pages(&pdf), 1);
    let words = drawn(&pdf);
    assert_eq!(words[0], "Weekend in Lisbon");
    for w in ["Lisbon", "10:40", "Book", "check_in", "Packing", "1 of 1"] {
        assert!(words.iter().any(|x| x.contains(w)), "{w} in {words:?}");
    }
    // The title is in the document's info in UTF-16.
    assert!(String::from_utf8_lossy(&pdf).contains("/Title <FEFF005700650065006B"));
}

#[test]
fn markup_turns_into_faces_not_characters() {
    let s = spans(
        "a **b** *c* `d` [e](f.md) ![g](h.png) \\*i\\*",
        Face::Regular,
        &mut Fallback::files(Vec::new()),
    );
    let faces: Vec<(String, Face)> = s
        .iter()
        .map(|s| (String::from_utf8_lossy(&s.text).into_owned(), s.face))
        .collect();
    assert_eq!(
        faces,
        [
            ("a ".into(), Face::Regular),
            ("b".into(), Face::Bold),
            (" ".into(), Face::Regular),
            ("c".into(), Face::Italic),
            (" ".into(), Face::Regular),
            ("d".into(), Face::Code),
            (" e ".into(), Face::Regular),
            ("[Image: g]".into(), Face::Italic),
            (" *i*".into(), Face::Regular),
        ]
    );
    assert!(s[7].grey);
}

#[test]
fn text_outside_windows_1252_prints_as_question_marks() {
    assert_eq!(win_ansi("café – “ok” …"), b"caf\xe9 \x96 \x93ok\x94 \x85");
    assert_eq!(win_ansi("€5 • x"), b"\x805 \x95 x");
    assert_eq!(win_ansi("日本 ✓"), b"?? ?");
    // Parentheses and backslashes are escaped in the content stream.
    assert_eq!(pdf_string(b"(a\\b)"), "\\(a\\\\b\\)");
    assert_eq!(pdf_string(b"\xe9"), "\\351");
}

#[test]
fn long_lines_wrap_inside_the_margins() {
    let para = "word ".repeat(200);
    let lines = wrap(
        &spans(&para, Face::Regular, &mut Fallback::files(Vec::new())),
        BODY,
        CONTENT_W,
    );
    assert!(lines.len() > 5);
    for l in &lines {
        let (x, last) = l.last().unwrap();
        assert!(x + width(&last.text, last.face, BODY) <= CONTENT_W + 0.01);
    }
    // One word wider than the line breaks inside the word.
    let long = "x".repeat(400);
    let lines = wrap(
        &spans(&long, Face::Regular, &mut Fallback::files(Vec::new())),
        BODY,
        CONTENT_W,
    );
    assert!(lines.len() > 1);
    let total: usize = lines
        .iter()
        .flat_map(|l| l.iter().map(|(_, s)| s.text.len()))
        .sum();
    assert_eq!(total, 400);
}

#[test]
fn a_long_note_runs_over_numbered_pages() {
    let md: String = (1..=200).map(|i| format!("Line {i}\n")).collect();
    let pdf = to_pdf("Long", &md);
    check_xref(&pdf);
    let n = pages(&pdf);
    assert!(n >= 4, "{n} pages");
    let words = drawn(&pdf);
    assert!(words.contains(&format!("1 of {n}")));
    assert!(words.contains(&format!("{n} of {n}")));
    assert!(words.contains(&"Line 200".to_owned()));
}

#[test]
fn a_huge_note_stops_at_the_page_limit() {
    let md = "x\n".repeat(40_000);
    let pdf = to_pdf("Huge", &md);
    check_xref(&pdf);
    assert!(pages(&pdf) <= MAX_PAGES + 1);
}

#[test]
fn blocks_read_like_the_editor_writes_them() {
    let md = "# H\n- a\n    - b\n1. c\n- [ ] d\n- [x] e\n> f\n* * *\n```\ncode\n```\n\
              | A | B |\n| --- | --- |\n| 1 \\| 2 | 3 |\n\nend";
    assert_eq!(
        blocks(md),
        [
            Block::Heading(1, "H".into()),
            Block::Bullet(0, "a".into()),
            Block::Bullet(1, "b".into()),
            Block::Numbered(0, "1".into(), "c".into()),
            Block::Task(0, false, "d".into()),
            Block::Task(0, true, "e".into()),
            Block::Quote("f".into()),
            Block::Rule,
            Block::Code(vec!["code".into()]),
            Block::Table(
                vec![mm_ui::CellAlign::Start, mm_ui::CellAlign::End],
                vec![
                    vec!["A".into(), "B".into()],
                    vec!["1 | 2".into(), "3".into()]
                ],
                vec![],
            ),
            Block::Blank,
            Block::Para("end".into()),
        ]
    );
    let pdf = to_pdf("Blocks", md);
    check_xref(&pdf);
    let words = drawn(&pdf);
    // A table cell's escaped pipe prints as a pipe.
    assert!(words.iter().any(|w| w == "1 | 2"), "{words:?}");
    // Done and open tasks both draw a box; the done one a tick too.
    let text = streams(&pdf).join("\n");
    assert_eq!(text.matches(" re S").count(), 2);
}

#[test]
fn an_empty_note_is_one_numbered_page() {
    let pdf = to_pdf("", "");
    check_xref(&pdf);
    assert_eq!(pages(&pdf), 1);
    assert_eq!(drawn(&pdf), ["1 of 1"]);
}

/// A notes folder with `Note.assets/<name>` holding a `w`×`h` PNG of `rgba` pixels.
fn folder_with_png(name: &str, w: u32, h: u32, px: [u8; 4]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("Note.assets");
    std::fs::create_dir_all(&assets).unwrap();
    let rgba: Vec<u8> = std::iter::repeat_n(px, (w * h) as usize)
        .flatten()
        .collect();
    let png = rune::encode_png_rgba8(w, h, &rgba).unwrap();
    std::fs::write(assets.join(name), png).unwrap();
    dir
}

#[test]
fn an_image_on_its_own_line_is_drawn_as_a_photo() {
    let dir = folder_with_png("photo.png", 400, 300, [200, 120, 40, 255]);
    let md = "Note\n![photo](Note.assets/photo.png)\nAfter";
    let pdf = render("Note", md, Some(dir.path()), Fallback::files(Vec::new()));
    check_xref(&pdf);
    let text = ascii(&pdf);
    // Opaque pixels go in as JPEG, and the page names the image.
    assert!(
        text.contains("/Subtype /Image /Width 400 /Height 300"),
        "image object"
    );
    assert!(text.contains("/Filter /DCTDecode"));
    assert!(!text.contains("/SMask"));
    assert!(text.contains("/XObject << /P1 "));
    let page = streams(&pdf).join("\n");
    // 400 px wide shows 200 pt wide, 150 pt tall.
    assert!(page.contains("q 200.00 0 0 150.00 64.00 "), "{page}");
    assert!(page.contains("/P1 Do Q"));
    let words = drawn(&pdf);
    assert!(words.contains(&"After".to_owned()));
}

#[test]
fn an_image_with_see_through_pixels_keeps_them() {
    let dir = folder_with_png("icon.png", 8, 8, [0, 0, 0, 128]);
    let md = "![icon](Note.assets/icon.png)";
    let pdf = render("Note", md, Some(dir.path()), Fallback::files(Vec::new()));
    check_xref(&pdf);
    let text = ascii(&pdf);
    assert!(text.contains("/SMask"));
    assert!(text.contains("/ColorSpace /DeviceGray"));
    assert!(!text.contains("/DCTDecode"));
}

#[test]
fn a_wide_image_fits_the_text_and_a_tall_one_the_page() {
    let dir = folder_with_png("wide.png", 1600, 100, [1, 2, 3, 255]);
    let pdf = render(
        "Note",
        "![w](Note.assets/wide.png)",
        Some(dir.path()),
        Fallback::files(Vec::new()),
    );
    let page = streams(&pdf).join("\n");
    assert!(page.contains(&format!("q {CONTENT_W:.2} 0 0 ")), "{page}");
    let dir = folder_with_png("tall.png", 100, 1600, [1, 2, 3, 255]);
    let pdf = render(
        "Note",
        "![t](Note.assets/tall.png)",
        Some(dir.path()),
        Fallback::files(Vec::new()),
    );
    let page = streams(&pdf).join("\n");
    let max_h = PAGE_H - MARGIN_TOP - MARGIN_BOTTOM - 16.0;
    assert!(page.contains(&format!(" {max_h:.2} 64.00 ")), "{page}");
}

#[test]
fn an_image_that_cant_be_read_is_named_instead() {
    let dir = folder_with_png("photo.png", 4, 4, [9, 9, 9, 255]);
    std::fs::write(dir.path().join("Note.assets/broken.png"), b"not a png").unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.png"), b"x").unwrap();
    let rel = format!(
        "../{}/secret.png",
        outside.path().file_name().unwrap().to_string_lossy()
    );
    for (md, name) in [
        ("![gone](Note.assets/gone.png)".to_owned(), "gone"),
        ("![](Note.assets/broken.png)".to_owned(), "broken.png"),
        (format!("![out]({rel})"), "out"),
    ] {
        let pdf = render("Note", &md, Some(dir.path()), Fallback::files(Vec::new()));
        assert!(!ascii(&pdf).contains("/Subtype /Image"), "{md}");
        let words = drawn(&pdf);
        assert!(
            words.contains(&format!("[Image: {name}]")),
            "{md}: {words:?}"
        );
    }
    // With no notes folder, nothing is read.
    let pdf = render(
        "Note",
        "![photo](Note.assets/photo.png)",
        None,
        Fallback::files(Vec::new()),
    );
    assert!(!ascii(&pdf).contains("/Subtype /Image"));
}

#[test]
fn text_the_base_fonts_lack_is_embedded_and_still_copies_out() {
    let dir = tempfile::tempdir().unwrap();
    let inter = dir.path().join("Inter.ttf");
    std::fs::write(
        &inter,
        &**rune_text_fonts::fonts::default_fonts::native_inter_bytes(0),
    )
    .unwrap();
    let md = "Tere, õhtu! Привет, мир";
    let pdf = render("Note", md, None, Fallback::files(vec![inter]));
    check_xref(&pdf);
    let text = ascii(&pdf);
    assert!(text.contains("/Subtype /Type3"));
    assert!(text.contains("/T0 "), "the page lists the Type 3 font");
    let page = streams(&pdf).join("\n");
    // Estonian stays in Helvetica; the Cyrillic is drawn glyph by glyph.
    assert!(page.contains("(Tere, \\365htu!) Tj"), "{page}");
    assert!(page.contains("/T0 11.00 Tf 1 0 0 1 "), "{page}");
    assert!(page.contains("<01> Tj"));
    // With no font for it, it's question marks.
    let pdf = render("Note", "Привет", None, Fallback::files(Vec::new()));
    assert!(drawn(&pdf).contains(&"??????".to_owned()));
}

#[test]
fn a_character_no_font_has_prints_as_a_question_mark_beside_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let inter = dir.path().join("Inter.ttf");
    std::fs::write(
        &inter,
        &**rune_text_fonts::fonts::default_fonts::native_inter_bytes(0),
    )
    .unwrap();
    // Inter has Cyrillic but no Chinese.
    let pdf = render("Note", "При中вет", None, Fallback::files(vec![inter]));
    assert_eq!(
        drawn(&pdf),
        ["?", "1 of 1"],
        "only the Chinese character is a question mark"
    );
    let page = streams(&pdf).join("\n");
    // The Cyrillic on both sides is drawn glyph by glyph from the embedded font.
    assert_eq!(page.matches("/T0 11.00 Tf").count(), 2, "{page}");
    assert_eq!(page.matches(" Tm <0").count(), 6, "{page}");
}

#[test]
fn a_picture_shown_many_times_is_stored_once() {
    let dir = folder_with_png("photo.png", 400, 300, [200, 120, 40, 255]);
    let md = "Note\n".to_owned() + &"![photo](Note.assets/photo.png)\n".repeat(30);
    let pdf = render("Note", &md, Some(dir.path()), Fallback::files(Vec::new()));
    check_xref(&pdf);
    let text = ascii(&pdf);
    assert_eq!(
        text.matches("/Subtype /Image").count(),
        1,
        "one image object"
    );
    let page = streams(&pdf).join("\n");
    assert_eq!(page.matches("/P1 Do Q").count(), 30, "drawn every time");
    assert!(!page.contains("/P2 "));
}

#[test]
fn pictures_past_the_size_budget_print_as_their_names() {
    let dir = folder_with_png("a.png", 400, 300, [200, 120, 40, 255]);
    std::fs::copy(
        dir.path().join("Note.assets/a.png"),
        dir.path().join("Note.assets/b.png"),
    )
    .unwrap();
    let md =
        "![first](Note.assets/a.png)\n![second](Note.assets/b.png)\n![first](Note.assets/a.png)";
    let one = render(
        "Note",
        "![first](Note.assets/a.png)",
        Some(dir.path()),
        Fallback::files(Vec::new()),
    );
    // Room for one picture, not two.
    let budget = ascii(&one).len();
    let pdf = render_within(
        "Note",
        md,
        Some(dir.path()),
        Fallback::files(Vec::new()),
        budget,
    );
    check_xref(&pdf);
    assert_eq!(ascii(&pdf).matches("/Subtype /Image").count(), 1);
    assert!(
        drawn(&pdf).contains(&"[Image: second]".to_owned()),
        "{:?}",
        drawn(&pdf)
    );
    // The first, already kept, is drawn again.
    assert_eq!(streams(&pdf).join("\n").matches("/P1 Do Q").count(), 2);
}

#[test]
fn once_the_budget_is_full_later_pictures_and_refused_ones_arent_read_again() {
    let dir = folder_with_png("a.png", 400, 300, [200, 120, 40, 255]);
    let assets = dir.path().join("Note.assets");
    std::fs::copy(assets.join("a.png"), assets.join("b.png")).unwrap();
    let one = render(
        "Note",
        "![a](Note.assets/a.png)",
        Some(dir.path()),
        Fallback::files(Vec::new()),
    );
    let budget = ascii(&one).len();
    let md = "![a](Note.assets/a.png)\n![b](Note.assets/b.png)\n![c](Note.assets/c.png)";
    std::fs::copy(assets.join("a.png"), assets.join("c.png")).unwrap();
    let mut doc = Doc::new(Fallback::files(Vec::new()), Some(dir.path()));
    doc.image_budget = budget;
    for block in blocks(md) {
        doc.block(&block);
    }
    // b overflowed the budget, so c wasn't read at all: both are remembered as refused.
    let b = std::fs::canonicalize(assets.join("b.png")).unwrap();
    let c = std::fs::canonicalize(assets.join("c.png")).unwrap();
    assert_eq!(doc.placed.get(&b), Some(&None));
    assert_eq!(doc.placed.get(&c), Some(&None));
    assert_eq!(doc.images.len(), 1);
    assert_eq!(doc.image_bytes, budget);
}

#[test]
fn a_letter_with_a_separate_accent_prints_as_one_character() {
    let pdf = render(
        "Note",
        "Cafe\u{301} and \u{f5}htu",
        None,
        Fallback::files(Vec::new()),
    );
    assert_eq!(drawn(&pdf)[0], "Café and õhtu");
}

#[test]
fn an_emoji_sequence_no_font_has_is_one_question_mark() {
    // Woman technologist (four code points), then a keycap.
    let pdf = render(
        "Note",
        "a 👩\u{200d}💻 b 1\u{fe0f}\u{20e3}",
        None,
        Fallback::files(Vec::new()),
    );
    assert_eq!(drawn(&pdf)[0], "a ? b ?");
}

#[test]
fn underline_and_strikethrough_are_drawn_as_lines() {
    let md = "a ~~gone~~ <u>under</u> <s>x</s>y 5 ~ 6";
    let looks: Vec<(String, bool, bool)> =
        spans(md, Face::Regular, &mut Fallback::files(Vec::new()))
            .iter()
            .map(|s| {
                let t = String::from_utf8_lossy(&s.text).into_owned();
                (t, s.underline, s.strike)
            })
            .collect();
    assert_eq!(
        looks,
        [
            ("a ".into(), false, false),
            ("gone".into(), false, true),
            (" ".into(), false, false),
            ("under".into(), true, false),
            (" ".into(), false, false),
            ("x".into(), false, true),
            ("y 5 ~ 6".into(), false, false),
        ]
    );
    // One line each on the page, as wide as its words, with no marks printed.
    let pdf = to_pdf("Note", "~~gone away~~");
    assert_eq!(drawn(&pdf)[0], "gone away");
    let page = streams(&pdf).join("\n");
    let right = MARGIN_X + width(b"gone away", Face::Regular, BODY);
    let stroke: Vec<&str> = page.lines().filter(|l| l.ends_with(" l S")).collect();
    assert_eq!(stroke.len(), 1, "{page}");
    assert!(stroke[0].starts_with("0 G "), "{stroke:?}");
    assert!(stroke[0].contains(&format!("{MARGIN_X:.2} ")), "{stroke:?}");
    assert!(stroke[0].contains(&format!("m {right:.2} ")), "{stroke:?}");
}

#[test]
fn code_with_backticks_inside_prints_as_the_code() {
    let s = spans(
        "``a`b`` and `c`, 2 * 3 * 4",
        Face::Regular,
        &mut Fallback::files(Vec::new()),
    );
    let got: Vec<(&[u8], Face)> = s.iter().map(|s| (&*s.text, s.face)).collect();
    assert_eq!(
        got,
        [
            (&b"a`b"[..], Face::Code),
            (b" and ", Face::Regular),
            (b"c", Face::Code),
            (b", 2 * 3 * 4", Face::Regular),
        ]
    );
}

#[test]
fn a_web_link_prints_as_its_words_and_a_web_image_as_its_name() {
    let pdf = to_pdf(
        "Note",
        "[docs](https://example.com/a_b) ![](https://example.com/x.png)",
    );
    assert_eq!(drawn(&pdf)[..2], ["docs", "[Image: x.png]"]);
}

#[test]
fn tables_are_read_as_the_editor_reads_them() {
    let table = |md: &str| match blocks(md).as_slice() {
        [Block::Table(_, rows, _)] => rows.clone(),
        other => panic!("{md:?}: {other:?}"),
    };
    let ab = |rows: &[[&str; 2]]| -> Vec<Vec<String>> {
        rows.iter()
            .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
            .collect()
    };
    // Without outer pipes.
    assert_eq!(
        table("Day | Plan\n--- | ---\nFri | walk"),
        ab(&[["Day", "Plan"], ["Fri", "walk"]])
    );
    // A pipe inside code belongs to the cell.
    assert_eq!(
        table("| A | B |\n|---|---|\n| `x|y` | 2 |"),
        ab(&[["A", "B"], ["`x|y`", "2"]])
    );
    // An empty cell keeps its place, a missing one is blank, one too many isn't shown.
    assert_eq!(
        table("| A | B |\n|---|---|\n| | 2 |\n| 3 |\n| 4 | 5 | 6 |"),
        ab(&[["A", "B"], ["", "2"], ["3", ""], ["4", "5"]])
    );
    // A delimiter row with another number of columns: text, as in the note.
    assert!(
        blocks("a | b\n---|---|---\n")
            .iter()
            .all(|b| matches!(b, Block::Para(_)))
    );
}

/// Each piece of text on each page, with where it starts and its baseline.
fn placed(pdf: &[u8]) -> Vec<Vec<(f32, f32, String)>> {
    let pages = streams(pdf);
    let pages = pages.iter().filter(|p| p.contains(" Tj ET"));
    pages
        .map(|p| {
            p.lines()
                .filter_map(|l| {
                    let (head, rest) = l.split_once(" Td (")?;
                    let mut at = head.rsplit(' ');
                    let y = at.next()?.parse().ok()?;
                    let x = at.next()?.parse().ok()?;
                    Some((x, y, unescape(&rest[..rest.rfind(") Tj")?])))
                })
                .collect()
        })
        .collect()
}

/// Where `text` starts and ends on the first page, set in `face` as a table's cell.
fn cell_at(page: &[(f32, f32, String)], text: &str, face: Face) -> (f32, f32) {
    let (x, ..) = page
        .iter()
        .find(|(.., t)| t == text)
        .unwrap_or_else(|| panic!("{text:?} is on the page: {page:?}"));
    (*x, x + width(&win_ansi(text), face, CELL))
}

#[test]
fn table_columns_line_up_as_the_note_shows_them() {
    let pdf = to_pdf(
        "Note",
        "| Left | Middle one | Right one | Amount |\n\
         | --- | :-: | --: | --- |\n\
         | a | b | c | 9.50 |\n\
         | aaaa | bbbb | cccc | 1,200 |",
    );
    let page = &placed(&pdf)[0];
    let at = |t, header: bool| cell_at(page, t, if header { Face::Bold } else { Face::Regular });
    let near = |a: f32, b: f32| (a - b).abs() < 0.05;
    assert!(near(at("Left", true).0, at("a", false).0));
    let middle = |(a, b): (f32, f32)| (a + b) / 2.0;
    assert!(near(middle(at("Middle one", true)), middle(at("b", false))));
    assert!(near(middle(at("b", false)), middle(at("bbbb", false))));
    assert!(near(at("Right one", true).1, at("c", false).1));
    assert!(near(at("c", false).1, at("cccc", false).1));
    // Nobody said how the amounts line up: numbers go at the end, as in the note.
    assert!(near(at("9.50", false).1, at("1,200", false).1));
    assert!(near(at("Amount", true).1, at("1,200", false).1));
}

#[test]
fn a_long_tables_header_is_on_every_page() {
    let mut md = String::from("| Day | Plan |\n|---|---|\n");
    for i in 0..120 {
        md.push_str(&format!("| d{i} | p{i} |\n"));
    }
    let pdf = to_pdf("Note", &md);
    let pages = placed(&pdf);
    assert!(pages.len() >= 3);
    for (i, page) in pages.iter().enumerate() {
        let words: Vec<&str> = page.iter().map(|(.., t)| t.as_str()).collect();
        assert_eq!(words[..2], ["Day", "Plan"], "page {}", i + 1);
        assert!(words[2].starts_with('d'), "then its rows");
        for (_, y, t) in page {
            assert!(
                *y > MARGIN_BOTTOM - 0.1 || t.contains(" of "),
                "{t:?} in the margin"
            );
        }
    }
    let all: Vec<String> = pages.concat().into_iter().map(|(.., t)| t).collect();
    for i in 0..120 {
        assert_eq!(all.iter().filter(|t| **t == format!("d{i}")).count(), 1);
    }
}

#[test]
fn a_tables_header_is_never_left_alone_at_the_foot_of_a_page() {
    for lines in 38..48 {
        let md = format!(
            "{}\n| Day | Plan |\n|---|---|\n| Fri | walk |",
            "x\n".repeat(lines)
        );
        let pages = placed(&to_pdf("Note", &md));
        let on = |t: &str| pages.iter().position(|p| p.iter().any(|(.., w)| w == t));
        assert_eq!(on("Day"), on("Fri"), "after {lines} lines");
    }
}

#[test]
fn a_very_tall_row_prints_once_with_no_header_squeezed_in() {
    let tall = "word ".repeat(2000);
    let md = format!("| {tall} | A |\n|---|---|\n| {tall} | b |\n| c | d |");
    let pdf = to_pdf("Note", &md);
    check_xref(&pdf);
    let words = drawn(&pdf);
    assert_eq!(words.iter().filter(|w| *w == "A").count(), 1);
    assert_eq!(words.iter().filter(|w| *w == "b").count(), 1);
    assert_eq!(words.iter().filter(|w| *w == "d").count(), 1);
}

#[test]
fn a_very_wide_table_prints_in_parts_with_whole_words() {
    let names: Vec<String> = (0..20).map(|c| format!("Heading{c}")).collect();
    let cells: Vec<String> = (0..20).map(|c| format!("value{c}")).collect();
    let md = format!(
        "| {} |\n|{}\n| {} |",
        names.join(" | "),
        "---|".repeat(20),
        cells.join(" | ")
    );
    let pdf = to_pdf("Note", &md);
    let page = &placed(&pdf)[0];
    let count = |t: &str| page.iter().filter(|(.., w)| w == t).count();
    for t in names[1..].iter().chain(&cells[1..]) {
        assert_eq!(count(t), 1, "{t} prints once, whole");
    }
    let parts = count("Heading0");
    assert!(parts > 1, "in parts");
    assert_eq!(count("value0"), parts, "each says which row it is");
    for (x, _, t) in page {
        assert!(x + width(&win_ansi(t), Face::Bold, CELL) <= MARGIN_X + CONTENT_W + 0.1);
    }
}

#[test]
fn a_cards_table_prints_with_the_widths_it_has_in_the_note() {
    let md = |widths: [&str; 3]| {
        let card = format!(
            r#"{{"version": "1.0", "createSurface": {{"surfaceId": "t", "components": [
  {{"id": "root", "component": "List", "children": ["t"]}},
  {{"id": "t", "component": "Table", "columns": [{{"key": "a", "title": "One"{}}}, {{"key": "b", "title": "Two"{}}}, {{"key": "c", "title": "Three"{}}}],
   "rows": [["x", "y", "z"]]}}]}}}}"#,
            widths[0], widths[1], widths[2]
        );
        super::super::export::export_for_print(&format!("Before\n```a2ui\n{card}\n```\nAfter"))
    };
    let starts = |md: &str| {
        let page = &placed(&to_pdf("Note", md))[0];
        for (.., t) in page {
            assert!(!t.contains("widths"), "{page:?}");
        }
        ["One", "Two", "Three"].map(|t| cell_at(page, t, Face::Bold).0)
    };
    let near = |got: f32, want: f32| assert!((got - want).abs() < 0.5, "{got}, not {want}");
    let [a, b, c] = starts(&md([
        r#", "width": 20"#,
        r#", "width": 50"#,
        r#", "width": 30"#,
    ]));
    near(b - a, CONTENT_W * 0.2);
    near(c - b, CONTENT_W * 0.5);
    // One without a width shares what's left; one far too narrow keeps its longest word whole.
    let [a, b, c] = starts(&md([r#", "width": 60"#, "", ""]));
    near(b - a, CONTENT_W * 0.6);
    assert!(c > b + 20.0);
    let [a, b, _] = starts(&md([
        r#", "width": 1"#,
        r#", "width": 98"#,
        r#", "width": 1"#,
    ]));
    assert!(b - a >= width(&win_ansi("One"), Face::Bold, CELL));
    // Nobody set a width: as before, only as wide as the text.
    let [_, _, c] = starts(&md(["", "", ""]));
    assert!(c < MARGIN_X + CONTENT_W / 2.0);
}

#[test]
fn columns_share_a_page_they_dont_fit() {
    use super::layout::{Column, in_parts, share_width};
    let column = |least: f32, natural: f32| Column {
        at: 0,
        align: mm_ui::CellAlign::Start,
        least,
        natural,
    };
    let sum = |w: &[f32]| w.iter().sum::<f32>();
    // They fit: each gets what it asks for.
    let fits = [column(30.0, 40.0), column(30.0, 90.0)];
    assert_eq!(share_width(&fits, 400.0), [40.0, 90.0]);
    // They don't: the narrower ones keep theirs, and the long one gets the rest.
    let long = [
        column(30.0, 40.0),
        column(30.0, 120.0),
        column(50.0, 2000.0),
    ];
    let w = share_width(&long, 400.0);
    assert!(
        (w[0] - 40.0).abs() < 0.1 && (w[1] - 120.0).abs() < 0.1,
        "{w:?}"
    );
    assert!(sum(&w) <= 400.0 && sum(&w) > 399.0, "{w:?}");
    // No column goes under its least, and every part fits with the first column in it.
    let many: Vec<Column> = (0..30)
        .map(|at| Column {
            at,
            ..column(60.0, 300.0)
        })
        .collect();
    let parts = in_parts(&many, 400.0);
    for p in &parts {
        assert_eq!(p[0].at, 0);
        let w = share_width(p, 400.0);
        assert!(sum(&w) <= 400.1 && w.iter().all(|w| *w >= 60.0), "{w:?}");
    }
    let shown: Vec<usize> = parts
        .iter()
        .flat_map(|p| p[1..].iter().map(|c| c.at))
        .collect();
    assert_eq!(shown, (1..30).collect::<Vec<_>>());
    assert!(in_parts(&[], 400.0).is_empty());
    assert_eq!(in_parts(&[column(60.0, 60.0)], 400.0).len(), 1);
}

#[test]
fn a_fence_indented_like_code_doesnt_start_a_block() {
    assert_eq!(
        blocks("    ```\n# H"),
        [Block::Para("```".into()), Block::Heading(1, "H".into())]
    );
}

#[test]
fn code_keeps_its_indentation_and_spacing() {
    let pdf = to_pdf(
        "Note",
        "```\nfn a() {\n    let x  =  1;\n\tif\tb {\n\n  }\n```",
    );
    assert_eq!(
        drawn(&pdf)[..5],
        [
            "fn a() {",
            "    let x  =  1;",
            "    if  b {",
            "  }",
            "1 of 1"
        ]
    );
    // Too long for the page: it breaks at a space, and what's there stays as typed.
    let long = format!("    {}end", "word  ".repeat(40));
    let lines = wrap_code(&long, CODE, CONTENT_W, &mut Fallback::files(Vec::new()));
    assert!(lines.len() > 1);
    let text = |l: &Vec<(f32, _)>| -> String {
        l.iter()
            .map(|(_, s): &(f32, super::text::Span)| String::from_utf8_lossy(&s.text).into_owned())
            .collect()
    };
    let all: Vec<String> = lines.iter().map(text).collect();
    assert!(
        all.iter()
            .all(|l| l.starts_with("    w") || l.starts_with("    end"))
    );
    assert!(all[0].starts_with("    word  word  "), "{all:?}");
    assert!(all.iter().all(|l| !l.trim().starts_with("ord")), "{all:?}");
    for l in &lines {
        let (x, last) = l.last().unwrap();
        assert!(x + last.width(CODE) <= CONTENT_W + 0.01);
    }
}

#[test]
fn code_indented_past_half_the_page_wraps_to_its_start() {
    let deep = format!("{}{}", " ".repeat(60), "word ".repeat(20));
    let lines = wrap_code(&deep, CODE, CONTENT_W, &mut Fallback::files(Vec::new()));
    let starts = |l: &Vec<(f32, super::text::Span)>| {
        let text = &l[0].1.text;
        text.iter().take_while(|b| **b == b' ').count()
    };
    assert_eq!(starts(&lines[0]), 60);
    assert!(lines.len() > 1);
    assert!(lines[1..].iter().all(|l| starts(l) == 0));
}

#[test]
fn an_underline_covers_the_spaces_that_have_it_and_no_others() {
    let strokes = |md: &str| {
        let pdf = to_pdf("Note", md);
        let page = streams(&pdf).join("\n");
        page.lines().filter(|l| l.ends_with(" l S")).count()
    };
    assert_eq!(strokes("<u>a b</u>"), 1, "one line under both words");
    assert_eq!(
        strokes("<u>a</u> <u>b</u>"),
        2,
        "not under the space between"
    );
    // Across a change of face the line has no gaps.
    let s = spans(
        "<u>x **y** z</u>",
        Face::Regular,
        &mut Fallback::files(Vec::new()),
    );
    let line = &wrap(&s, BODY, CONTENT_W)[0];
    let mut end = 0.0;
    for (x, s) in line {
        assert!((x - end).abs() < 0.01, "no gap in the line under them");
        assert!(s.underline);
        end = x + s.width(BODY);
    }
}
