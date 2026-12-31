//! Putting images and files into a note: paste, drop, and the copy into the note's assets folder.
//!
//! Every file is copied into the note's `<title>.assets/` folder through mm-store before it is
//! linked, so a note never points at a file somewhere else on the disk. Images go on a line of
//! their own; other files go in as chips at the caret. One paste or drop is one undo step.

use std::path::{Path, PathBuf};

use rune::{Block, ClipboardContent};

use super::media::{self, Kind, Media};
use super::{Editor, line_range};

/// Largest file copied into a note (bigger ones are refused with a notice).
pub const MAX_ATTACH_BYTES: u64 = 200 * 1024 * 1024;

/// The name a pasted image is saved under (mm-store adds " 2", " 3", ... when it's taken).
pub const PASTED_IMAGE_NAME: &str = "Pasted image.png";

/// What the page needs from storage for the open note: where its file is, and a way to copy a
/// file into its assets folder. The app gives one over its notes folder; [`NoFiles`] stands in
/// while notes only live in memory.
pub trait NoteFiles {
    /// The folder holding the open note's `.md` file. Links in the note resolve from here.
    fn folder(&self) -> Option<PathBuf>;
    /// Saves `bytes` as `name` in the open note's assets folder; returns its link target and
    /// the name it was saved under.
    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<mm_store::AssetRef, String>;
}

impl<T: NoteFiles + ?Sized> NoteFiles for &mut T {
    fn folder(&self) -> Option<PathBuf> {
        (**self).folder()
    }
    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<mm_store::AssetRef, String> {
        (**self).add(name, bytes)
    }
}

/// No folder: notes aren't on disk, so nothing can be attached.
#[derive(Debug, Default)]
pub struct NoFiles;

impl NoteFiles for NoFiles {
    fn folder(&self) -> Option<PathBuf> {
        None
    }
    fn add(&mut self, _: &str, _: &[u8]) -> Result<mm_store::AssetRef, String> {
        Err("this note isn't saved to disk yet".into())
    }
}

/// A note in an mm-store folder.
#[derive(Debug)]
pub struct StoreFiles {
    pub store: mm_store::Store,
    pub note: mm_store::NoteId,
}

impl NoteFiles for StoreFiles {
    fn folder(&self) -> Option<PathBuf> {
        Some(self.store.root().to_path_buf())
    }
    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<mm_store::AssetRef, String> {
        self.store
            .add_asset(&self.note, name, bytes)
            .map_err(|e| e.to_string())
    }
}

/// What a paste, drop or click on the note works with: the open note's editor, the page's
/// attachment state, and the note's files.
pub struct Attach<'a> {
    pub ed: &'a mut Editor,
    pub att: &'a mut super::attachments::Attachments,
    pub files: Box<dyn NoteFiles + 'a>,
    /// The open note, to know it again; `None` when nothing can be pasted into it.
    pub note: Option<crate::notes::NoteId>,
}

/// What came of attaching: what went in, and a line for each file that didn't.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Attached {
    pub added: Vec<Media>,
    pub problems: Vec<String>,
}

/// Copies each file into the note's assets folder and puts it in the note at the caret, as one
/// undo step. Folders and files that can't be read are skipped and reported.
pub fn attach_paths(ed: &mut Editor, files: &mut dyn NoteFiles, paths: &[PathBuf]) -> Attached {
    let mut out = Attached::default();
    for path in paths {
        match copy_in(files, path) {
            Ok(m) => out.added.push(m),
            Err(why) => out
                .problems
                .push(format!("Couldn't attach {}: {why}.", shown_name(path))),
        }
    }
    ed.insert_media(&out.added);
    out
}

/// A paste into the note: files on the clipboard are attached; failing that, an image (a
/// screenshot) is saved as a PNG. `None` when the clipboard has neither, so the editor pastes
/// the text as usual.
pub fn attach_clipboard(
    ed: &mut Editor,
    files: &mut dyn NoteFiles,
    content: &ClipboardContent,
) -> Option<Attached> {
    if !content.files().is_empty() {
        return Some(attach_paths(ed, files, content.files()));
    }
    let image = content.image()?;
    let mut out = Attached::default();
    match files.add(PASTED_IMAGE_NAME, image.png()) {
        Ok(asset) => out.added.push(Media {
            kind: Kind::Image,
            target: asset.link,
            label: asset.file_name,
        }),
        Err(why) => out
            .problems
            .push(format!("Couldn't paste the image: {why}.")),
    }
    ed.insert_media(&out.added);
    Some(out)
}

fn shown_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn copy_in(files: &mut dyn NoteFiles, path: &Path) -> Result<Media, String> {
    let meta = std::fs::metadata(path).map_err(|e| describe(&e))?;
    if meta.is_dir() {
        return Err("folders can't be attached".into());
    }
    if !meta.is_file() {
        return Err("it isn't a regular file".into());
    }
    if meta.len() > MAX_ATTACH_BYTES {
        return Err(format!(
            "it's larger than {} MB",
            MAX_ATTACH_BYTES / (1024 * 1024)
        ));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("its name isn't valid text")?;
    let bytes = std::fs::read(path).map_err(|e| describe(&e))?;
    let asset = files.add(name, &bytes)?;
    Ok(Media {
        kind: media::kind_for_name(&asset.file_name),
        target: asset.link,
        label: asset.file_name,
    })
}

fn describe(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "it's no longer there".into(),
        std::io::ErrorKind::PermissionDenied => "mindmirror isn't allowed to read it".into(),
        _ => e.to_string(),
    }
}

impl Editor {
    /// Gives pills new ids, as one undo step: `to(id)` returns a pill's new id when it changes
    /// (a mention pointed at a moved file, a kept card's image at its new place). Labels stay.
    /// Returns how many changed.
    pub fn retarget_pills(&mut self, to: impl Fn(&str) -> Option<String>) -> usize {
        let changes: Vec<(std::ops::Range<usize>, String, String)> = self
            .doc
            .pills()
            .filter_map(|(range, id)| {
                let new = to(id).filter(|n| n != id)?;
                let label = self.doc.text.get(range.clone())?.to_owned();
                Some((range, new, label))
            })
            .collect();
        if changes.is_empty() {
            return 0;
        }
        let (anchor, focus) = (self.doc.anchor, self.doc.focus);
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            for (range, id, label) in changes.iter().rev() {
                d.replace_with_pill(range.clone(), id.clone(), label);
            }
        });
        self.doc.break_history_group();
        self.doc.set_selection(anchor, focus);
        changes.len()
    }

    /// Points image and attachment pills somewhere else, as one undo step: `to(markdown)` gets
    /// each pill's Markdown and returns the new Markdown when it changes (a renamed note's
    /// [`mm_store::Renamed::link_edits`] applied to it). Returns how many changed.
    pub fn retarget_media(&mut self, to: impl Fn(&str) -> Option<String>) -> usize {
        let mut changes: Vec<(std::ops::Range<usize>, String, String)> = Vec::new();
        for (range, id) in self.doc.pills() {
            let Some((kind, target)) = media::parse_id(id) else {
                continue;
            };
            let label = self
                .doc
                .text
                .get(range.clone())
                .unwrap_or_default()
                .to_owned();
            let md = media::to_markdown(kind, &label, target);
            let Some(new_md) = to(&md) else { continue };
            let chars: Vec<char> = new_md.chars().collect();
            let Some(link) = media::parse_link(&chars, 0) else {
                continue;
            };
            if link.dest != target && media::is_local(&link.dest) {
                changes.push((range.clone(), media::pill_id(kind, &link.dest), label));
            }
        }
        if changes.is_empty() {
            return 0;
        }
        let (anchor, focus) = (self.doc.anchor, self.doc.focus);
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            // Last first, so earlier ranges stay put. Labels don't change, so neither do offsets.
            for (range, id, label) in changes.iter().rev() {
                d.replace_with_pill(range.clone(), id.clone(), label);
            }
        });
        self.doc.break_history_group();
        self.doc.set_selection(anchor, focus);
        changes.len()
    }

    /// Puts `items` in at the caret (replacing a selection) as one undo step. An image gets a
    /// paragraph line of its own and the caret ends up on the line after it; a file goes in as a
    /// chip followed by a space. In a code block, chips get their own line too, since code is
    /// written to Markdown as plain text.
    pub fn insert_media(&mut self, items: &[Media]) {
        if items.is_empty() {
            return;
        }
        self.doc.break_history_group();
        self.doc.undo_group(|d| {
            if d.anchor != d.focus {
                d.insert("");
            }
            for m in items {
                let id = media::pill_id(m.kind, &m.target);
                let label = if m.label.is_empty() {
                    media::file_name(&m.target)
                } else {
                    m.label.clone()
                };
                let block = d.current_block();
                if m.kind == Kind::File && block != Block::Code {
                    d.insert_pill(id, &label);
                    d.insert(" ");
                    continue;
                }
                // On a line of its own: split the line before and after.
                let start = line_range(&d.text, d.focus).start;
                if d.focus > start {
                    d.insert("\n");
                }
                d.set_block(Block::Paragraph);
                d.insert_pill(id, &label);
                let end_now = line_range(&d.text, d.focus).end;
                if d.focus < end_now {
                    // Text after it moves to the next line, keeping its block.
                    d.insert("\n");
                    d.set_block(block);
                } else if d.focus < d.text.len() {
                    // Already the end of a line: carry on at the start of the next one.
                    d.set_caret(d.focus + 1);
                } else {
                    d.insert("\n");
                    d.set_block(Block::Paragraph);
                }
            }
        });
        self.doc.break_history_group();
    }
}
