//! `mindmirror compare-snapshots REF OUT`: holds each reference render in `REF` (the repo's
//! `snapshots/`) against the render of the same name in `OUT`, so a change to what the window
//! draws can't land with references that no longer match. `scripts/snapshot.sh` runs it.
//!
//! Two pixels match when no channel (red, green, blue, alpha) differs by more than
//! [`CHANNEL_TOLERANCE`]; a render matches when at most [`PIXEL_TOLERANCE`] of its pixels don't.
//! A renamed header or a moved button changes a thousand pixels or more, so that stays well
//! below anything a change to the window makes.
//! The renders are the CPU painter's (`RUNE_CPU_FIRST=only`), which draws the same pixels on
//! every machine, so the slack only absorbs rounding.

use std::fmt::Write as _;
use std::path::Path;

/// The most a channel may differ, out of 255, and still count as the same.
pub const CHANNEL_TOLERANCE: u8 = 16;

/// How many of a render's pixels may differ before it counts as changed.
pub const PIXEL_TOLERANCE: usize = 16;

/// How one reference compares with its render.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Same,
    /// `changed` pixels differ, inside `bbox` (`[x0, y0, x1, y1]`, end exclusive).
    Changed {
        changed: usize,
        bbox: [u32; 4],
    },
    /// The two have different sizes.
    Size {
        reference: (u32, u32),
        render: (u32, u32),
    },
    /// No render of that name in `OUT`.
    Missing,
    /// One of the two isn't a PNG that can be read.
    Unreadable(String),
}

/// Compares two RGBA8 images of the same size, `w` pixels wide.
pub fn compare_rgba(w: u32, reference: &[u8], render: &[u8]) -> Outcome {
    let mut changed = 0usize;
    let mut bbox = [u32::MAX, u32::MAX, 0, 0];
    let (reference, _) = reference.as_chunks::<4>();
    let (render, _) = render.as_chunks::<4>();
    for (i, (a, b)) in reference.iter().zip(render).enumerate() {
        if a.iter()
            .zip(b)
            .any(|(x, y)| x.abs_diff(*y) > CHANNEL_TOLERANCE)
        {
            changed += 1;
            let i = u32::try_from(i).unwrap_or(u32::MAX);
            let (x, y) = (i % w.max(1), i / w.max(1));
            bbox = [
                bbox[0].min(x),
                bbox[1].min(y),
                bbox[2].max(x + 1),
                bbox[3].max(y + 1),
            ];
        }
    }
    if changed <= PIXEL_TOLERANCE {
        Outcome::Same
    } else {
        Outcome::Changed { changed, bbox }
    }
}

/// Compares two PNG files' pixels.
pub fn compare_files(reference: &Path, render: &Path) -> Outcome {
    let read = |p: &Path| -> Result<(u32, u32, Vec<u8>), String> {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        rune::image::png_rgba_bytes(&bytes)
            .ok_or_else(|| format!("{}: not a PNG that can be read", p.display()))
    };
    if !render.exists() {
        return Outcome::Missing;
    }
    let (a, b) = match (read(reference), read(render)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return Outcome::Unreadable(e),
    };
    if (a.0, a.1) != (b.0, b.1) {
        return Outcome::Size {
            reference: (a.0, a.1),
            render: (b.0, b.1),
        };
    }
    if a.2.len() != b.2.len() {
        return Outcome::Unreadable(format!("{}: pixel data cut short", render.display()));
    }
    compare_rgba(a.0, &a.2, &b.2)
}

/// Compares every `.png` in `reference_dir` with the file of the same name in `render_dir`.
/// `Ok` lists the names it checked; `Err` is the report of those that don't match.
pub fn compare_dirs(reference_dir: &Path, render_dir: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = std::fs::read_dir(reference_dir)
        .map_err(|e| format!("{}: {e}", reference_dir.display()))?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".png"))
        .collect();
    names.sort();
    let mut report = String::new();
    for name in &names {
        let line = match compare_files(&reference_dir.join(name), &render_dir.join(name)) {
            Outcome::Same => continue,
            Outcome::Changed { changed, bbox } => format!(
                "{name}: {changed} pixels differ, in x {}..{}, y {}..{}",
                bbox[0], bbox[2], bbox[1], bbox[3]
            ),
            Outcome::Size { reference, render } => format!(
                "{name}: the reference is {}x{}, the render {}x{}",
                reference.0, reference.1, render.0, render.1
            ),
            Outcome::Missing => format!("{name}: no render of that name"),
            Outcome::Unreadable(why) => format!("{name}: {why}"),
        };
        let _ = writeln!(report, "  {line}");
    }
    if report.is_empty() {
        Ok(names)
    } else {
        Err(report)
    }
}

/// `mindmirror compare-snapshots REF OUT`: 0 when every reference matches, 1 when any doesn't
/// (with a line for each on stderr), 2 when the arguments are wrong.
pub fn run(args: &[std::ffi::OsString]) -> i32 {
    let [reference, render] = args else {
        eprintln!("usage: mindmirror compare-snapshots REFERENCE_DIR RENDER_DIR");
        return 2;
    };
    match compare_dirs(Path::new(reference), Path::new(render)) {
        Ok(names) => {
            println!("snapshot: {} renders match their references", names.len());
            0
        }
        Err(report) => {
            eprintln!(
                "snapshot: these renders don't match snapshots/:\n{report}\
                 If the change is intended, copy the new renders over the references:\n  \
                 cp {}/NAME.png snapshots/",
                Path::new(render).display()
            );
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        (0..w * h).flat_map(|_| rgba).collect()
    }

    #[test]
    fn the_same_pixels_and_small_rounding_match() {
        let a = solid(40, 30, [10, 20, 30, 255]);
        assert_eq!(compare_rgba(40, &a, &a), Outcome::Same);
        let b = solid(40, 30, [10 + CHANNEL_TOLERANCE, 20, 30, 255]);
        assert_eq!(compare_rgba(40, &a, &b), Outcome::Same);
    }

    #[test]
    fn a_changed_colour_is_caught_even_when_alpha_is_the_same() {
        let a = solid(40, 30, [255, 255, 255, 255]);
        let mut b = a.clone();
        // A 10×4 block of black, all opaque: alpha alone shows nothing.
        for y in 5..9 {
            for x in 20..30 {
                let i = ((y * 40 + x) * 4) as usize;
                b[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        assert_eq!(
            compare_rgba(40, &a, &b),
            Outcome::Changed {
                changed: 40,
                bbox: [20, 5, 30, 9]
            }
        );
    }

    #[test]
    fn a_few_stray_pixels_are_rounding_but_more_are_a_change() {
        let a = solid(100, 100, [0, 0, 0, 255]);
        let mut b = a.clone();
        for i in 0..PIXEL_TOLERANCE {
            b[i * 4] = 200;
        }
        assert_eq!(compare_rgba(100, &a, &b), Outcome::Same);
        b[PIXEL_TOLERANCE * 4] = 200;
        assert!(matches!(
            compare_rgba(100, &a, &b),
            Outcome::Changed { changed, .. } if changed == PIXEL_TOLERANCE + 1
        ));
    }

    #[test]
    fn folders_report_each_render_that_differs_is_missing_or_another_size() {
        let dir = tempfile::tempdir().unwrap();
        let (refs, out) = (dir.path().join("refs"), dir.path().join("out"));
        std::fs::create_dir_all(&refs).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let png = |w, h, c| rune::encode_png_rgba8(w, h, &solid(w, h, c)).unwrap();
        let write = |p: std::path::PathBuf, b: Vec<u8>| std::fs::write(p, b).unwrap();
        write(refs.join("same.png"), png(8, 8, [1, 2, 3, 255]));
        write(out.join("same.png"), png(8, 8, [1, 2, 3, 255]));
        write(refs.join("changed.png"), png(8, 8, [255, 255, 255, 255]));
        write(out.join("changed.png"), png(8, 8, [0, 0, 0, 255]));
        write(refs.join("bigger.png"), png(8, 8, [0, 0, 0, 255]));
        write(out.join("bigger.png"), png(9, 8, [0, 0, 0, 255]));
        write(refs.join("gone.png"), png(8, 8, [0, 0, 0, 255]));
        write(refs.join("notes.txt"), b"not an image".to_vec());
        let report = compare_dirs(&refs, &out).unwrap_err();
        assert!(report.contains("changed.png: 64 pixels differ"), "{report}");
        assert!(report.contains("bigger.png: the reference is 8x8, the render 9x8"));
        assert!(report.contains("gone.png: no render of that name"));
        assert!(!report.contains("same.png"));
        assert!(!report.contains("notes.txt"));

        std::fs::remove_file(refs.join("changed.png")).unwrap();
        std::fs::remove_file(refs.join("bigger.png")).unwrap();
        std::fs::remove_file(refs.join("gone.png")).unwrap();
        assert_eq!(compare_dirs(&refs, &out), Ok(vec!["same.png".to_owned()]));
    }
}
