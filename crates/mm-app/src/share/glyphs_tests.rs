//! Fallback fonts: finding a font for each character, shaping, and the Type 3 fonts written.
//!
//! Most tests use Inter, the font Rune bundles (Latin, Cyrillic, Greek), so they don't depend
//! on the computer's fonts. The ones that need an emoji or a Devanagari font use the computer's
//! and say so when it has none.

use std::path::PathBuf;

use super::*;

/// Inter, written to a temporary file, as a test font.
fn inter() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Inter-Regular.ttf");
    std::fs::write(
        &path,
        &**rune_text_fonts::fonts::default_fonts::native_inter_bytes(0),
    )
    .unwrap();
    (dir, path)
}

/// Every object `fb` writes, in order.
fn written(fb: &Fallback) -> (Vec<usize>, Vec<String>) {
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let nums = fb.write(&mut |o| {
        objects.push(o);
        objects.len()
    });
    let text = objects
        .iter()
        .map(|o| match find(o, b"stream\n") {
            Some(i) => {
                let end = o.len() - b"\nendstream".len();
                let body = rune_deflate::decompress_zlib(&o[i + 7..end]).unwrap_or_default();
                format!(
                    "{}stream\n{}",
                    String::from_utf8_lossy(&o[..i]),
                    String::from_utf8_lossy(&body)
                )
            }
            None => String::from_utf8_lossy(o).into_owned(),
        })
        .collect();
    (nums, text)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[test]
fn cyrillic_is_shaped_in_the_first_font_that_has_it() {
    let (_dir, path) = inter();
    let mut fb = Fallback::files(vec![path]);
    let run = fb.shape("Привет").expect("Inter has Cyrillic");
    assert_eq!(run.glyphs.len(), 6);
    assert!(run.width > 2.0 && run.width < 5.0, "{}", run.width);
    // Glyphs advance left to right on the baseline, each with its own code.
    assert!(run.glyphs.windows(2).all(|w| w[1].x > w[0].x));
    assert!(run.glyphs.iter().all(|g| g.y == 0.0 && g.font == 0));
    let codes: Vec<u8> = run.glyphs.iter().map(|g| g.code).collect();
    assert_eq!(codes, [1, 2, 3, 4, 5, 6]);
    // The same letters again reuse their codes.
    let again = fb.shape("тит").unwrap();
    let codes: Vec<u8> = again.glyphs.iter().map(|g| g.code).collect();
    assert_eq!(codes, [6, 3, 6]);
}

#[test]
fn text_no_font_has_reads_as_none() {
    assert_eq!(Fallback::files(Vec::new()).shape("Привет"), None);
    let (_dir, path) = inter();
    // Inter has no Devanagari.
    assert_eq!(Fallback::files(vec![path]).shape("नमस्ते"), None);
}

#[test]
fn a_character_no_font_has_leaves_its_neighbours_shaped() {
    let (_dir, path) = inter();
    let mut fb = Fallback::files(vec![path]);
    // Inter has Cyrillic but no Chinese.
    let parts = fb.shape_parts("При中вет");
    assert_eq!(parts.len(), 3, "{parts:?}");
    assert!(matches!(&parts[0], Part::Run(r) if r.glyphs.len() == 3));
    assert_eq!(parts[1], Part::Missing("中".into()));
    assert!(matches!(&parts[2], Part::Run(r) if r.glyphs.len() == 3));
}

#[test]
fn the_type3_font_has_outlines_widths_and_a_text_map() {
    let (_dir, path) = inter();
    let mut fb = Fallback::files(vec![path]);
    fb.shape("Пр").unwrap();
    let (nums, objects) = written(&fb);
    assert_eq!(nums.len(), 1);
    let font = &objects[nums[0] - 1];
    assert!(font.contains("/Subtype /Type3"), "{font}");
    assert!(font.contains("/Differences [1 /g1 /g2 ]"), "{font}");
    assert!(font.contains("/FirstChar 1 /LastChar 2"), "{font}");
    // Inter has 2048 units an em.
    assert!(
        font.contains("/FontMatrix [0.00048828 0 0 0.00048828 0 0]"),
        "{font}"
    );
    // Each glyph is a filled outline with its width and box.
    let procs: Vec<&String> = objects.iter().filter(|o| o.contains(" d1\n")).collect();
    assert_eq!(procs.len(), 2);
    assert!(
        procs
            .iter()
            .all(|p| p.contains(" m\n") && p.trim_end().ends_with('f'))
    );
    // The text map gives back П and р.
    let map = objects.iter().find(|o| o.contains("beginbfchar")).unwrap();
    assert!(
        map.contains("<01> <041F>") && map.contains("<02> <0440>"),
        "{map}"
    );
}

#[test]
fn one_glyph_with_two_meanings_gets_two_codes() {
    let mut fb = Fallback::files(Vec::new());
    let a = fb.code_for(0, 7, "नि".into(), 500.0).unwrap();
    let b = fb.code_for(0, 7, String::new(), 500.0).unwrap();
    let a2 = fb.code_for(0, 7, "नि".into(), 500.0).unwrap();
    assert_ne!(a, b);
    assert_eq!(a, a2);
}

#[test]
fn a_type3_font_holds_255_glyphs_then_another_starts() {
    let mut fb = Fallback::files(Vec::new());
    for gid in 0..300u16 {
        fb.code_for(0, gid, gid.to_string(), 500.0).unwrap();
    }
    assert_eq!(fb.code_for(0, 254, "254".into(), 500.0), Some((0, 255)));
    assert_eq!(fb.code_for(0, 255, "255".into(), 500.0), Some((1, 1)));
}

#[test]
fn a_pdf_stops_adding_glyphs_at_the_limit() {
    let mut fb = Fallback::files(Vec::new());
    for gid in 0..MAX_GLYPHS {
        assert!(fb.code_for(0, gid as u16, String::new(), 1.0).is_some());
    }
    assert_eq!(fb.code_for(0, 9999, String::new(), 1.0), None);
}

#[test]
fn marks_joiners_and_selectors_stay_with_what_they_follow() {
    for c in ['\u{301}', '\u{200d}', '\u{fe0f}', '\u{1f3fd}', '\u{e0067}'] {
        assert!(joins_previous(c), "{c:?}");
    }
    assert!(!joins_previous('a'));
    assert!(is_emoji('😀') && is_emoji('🇪'));
    assert!(!is_emoji('✓') && !is_emoji('é'));
}

#[test]
fn quadratic_curves_become_cubics_inside_their_box() {
    let mut s = PathSink::default();
    s.move_to(0.0, 0.0);
    s.quad_to(50.0, 100.0, 100.0, 0.0);
    s.close();
    assert_eq!(s.path, "0.0 0.0 m\n33.3 66.7 66.7 66.7 100.0 0.0 c\nh\n");
    let want = [0.0, 0.0, 100.0, 200.0 / 3.0];
    assert!(
        s.bbox.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
        "{:?}",
        s.bbox
    );
}

/// The computer's emoji font, if it has one.
fn system_emoji() -> Option<Fallback> {
    let mut fb = Fallback::system();
    fb.shape("😀").map(|_| Fallback::system())
}

#[test]
fn emoji_come_from_the_computers_colour_font() {
    let Some(mut fb) = system_emoji() else {
        eprintln!("no emoji font on this computer: skipped");
        return;
    };
    let run = fb.shape("👍🏽").unwrap();
    // A thumb with a skin tone is one glyph in a colour font.
    assert_eq!(run.glyphs.len(), 1, "{run:?}");
    let (_, objects) = written(&fb);
    let proc_ = objects
        .iter()
        .find(|o| o.contains(" d0\n"))
        .expect("a picture glyph");
    assert!(proc_.contains(" Do Q"), "{proc_}");
    assert!(objects.iter().any(|o| o.contains("/Subtype /Image")));
}

#[test]
fn hindi_conjuncts_are_shaped_by_the_font() {
    let mut fb = Fallback::system();
    let Some(run) = fb.shape("क्ष") else {
        eprintln!("no Devanagari font on this computer: skipped");
        return;
    };
    // क + ् + ष: three characters, one conjunct glyph (a font may still use two).
    assert!(run.glyphs.len() < 3, "{run:?}");
    let (_, objects) = written(&fb);
    let map = objects.iter().find(|o| o.contains("beginbfchar")).unwrap();
    // The conjunct copies out as all three characters.
    assert!(map.contains("<0915094D0937>"), "{map}");
}
