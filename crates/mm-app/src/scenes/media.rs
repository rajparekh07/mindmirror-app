//! The `media` scenes and the media tests' fixtures: a notes folder in the system's temp folder
//! with a note holding two images, an attachment, and links to an image and a file that are
//! missing.

use std::path::{Path, PathBuf};

use crate::editor::attach::StoreFiles;
use crate::{Disk, State};

/// A `w`×`h` PNG: a soft sky-to-sea gradient with a sun, so it reads as a photo in snapshots.
pub fn landscape_png(w: u32, h: u32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let (sx, sy, r) = (w as f32 * 0.72, h as f32 * 0.38, h as f32 * 0.12);
    for y in 0..h {
        let t = y as f32 / h as f32;
        for x in 0..w {
            let sea = t > 0.62;
            let (mut cr, mut cg, mut cb) = if sea {
                let u = (t - 0.62) / 0.38;
                (30.0 + 20.0 * u, 92.0 - 30.0 * u, 140.0 - 40.0 * u)
            } else {
                (250.0 - 120.0 * t, 196.0 - 40.0 * t, 160.0 + 80.0 * t)
            };
            let d = ((x as f32 - sx).powi(2) + (y as f32 - sy).powi(2)).sqrt();
            if !sea && d < r {
                (cr, cg, cb) = (255.0, 236.0, 180.0);
            }
            rgba.extend_from_slice(&[cr as u8, cg as u8, cb as u8, 255]);
        }
    }
    rune::encode_png_rgba8(w, h, &rgba).unwrap_or_default()
}

/// A fresh notes folder under the temp folder, unique to this process, `tag` and call.
pub fn temp_folder(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    empty_folder(std::env::temp_dir().join(format!(
        "mindmirror-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )))
}

/// `dir`, made empty: an earlier run whose process had the same id left its notes there once
/// process ids wrapped, and a scene would show them beside its own.
fn empty_folder(dir: PathBuf) -> PathBuf {
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The scene's note, saved in `folder`: Markdown and the store holding it.
pub fn media_note(folder: &Path) -> Result<(String, StoreFiles), String> {
    let mut store = mm_store::Store::open(folder).map_err(|e| e.to_string())?;
    let note = store
        .create("Lisbon photos", "")
        .map_err(|e| e.to_string())?
        .id;
    let sea = store
        .add_asset(&note, "Sea view.png", &landscape_png(1200, 640))
        .map_err(|e| e.to_string())?;
    let small = store
        .add_asset(&note, "tram ticket.png", &landscape_png(240, 140))
        .map_err(|e| e.to_string())?;
    let pdf = store
        .add_asset(&note, "Boarding pass.pdf", b"%PDF-1.4\n%mindmirror scene\n")
        .map_err(|e| e.to_string())?;
    store
        .create("Packing list", "Packing list\n\n- [ ] sun hat\n")
        .map_err(|e| e.to_string())?;
    let md = format!(
        "# Lisbon photos\n\nThe view from the hotel on the first evening.\n{}\nTickets: {} and the ferry receipt [ferry.pdf](Lisbon%20photos.assets/ferry.pdf)\nWhat to bring: [Packing list](Packing%20list.md)\n\n{}\nThis one was on the old laptop:\n![castle.jpg](Lisbon%20photos.assets/castle.jpg)\n",
        sea.image_markdown(),
        pdf.link_markdown(),
        small.image_markdown(),
    );
    store.overwrite(&note, &md).map_err(|e| e.to_string())?;
    Ok((md, StoreFiles { store, note }))
}

/// Points `s` at a fresh notes folder holding the media note; the app opens it on the first
/// frame, as it opens `$MINDMIRROR_NOTES`.
pub fn load(s: &mut State) {
    let root = temp_folder("media-scene");
    match media_note(&root) {
        Ok(_) => s.disk = Disk::Closed { root, named: true },
        Err(e) => eprintln!("mindmirror: media scene: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temp_folder_left_by_an_earlier_run_starts_empty() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("mindmirror-trash-scene-28726-0");
        std::fs::create_dir_all(dir.join(".mindmirror")).unwrap();
        std::fs::write(dir.join("Old note.md"), "from an earlier run").unwrap();
        let dir = empty_folder(dir);
        assert!(dir.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn each_call_gets_its_own_empty_folder() {
        let (a, b) = (temp_folder("compare-test"), temp_folder("compare-test"));
        assert_ne!(a, b);
        assert_eq!(std::fs::read_dir(&a).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }
}
