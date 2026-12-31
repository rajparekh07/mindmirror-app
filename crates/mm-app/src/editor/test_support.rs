//! What the editor's tests share: the Markdown round trip, and a note's page in a headless window
//! with frames, keys and typing. Each test file says how large its window is and how many frames
//! it waits.

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, col};

use super::attach::{Attach, NoteFiles};
use super::attachments::Attachments;
use super::markdown::{self, Doc, doc_to_markdown, markdown_to_doc};
use super::{Editor, Look};

/// `md` reads into the editor's parts and writes back unchanged: as a `Doc`, through a real
/// `TextEdit`, and through the `Editor` a note opens in.
pub fn md_round_trip(md: &str) {
    let doc = markdown_to_doc(md);
    let back = doc_to_markdown(&doc, &|_, _| None);
    assert_eq!(
        back, md,
        "Markdown -> editor -> Markdown changed the text\n{doc:#?}"
    );
    let edit = doc.clone().into_edit();
    assert_eq!(Doc::from_edit(&edit), doc, "TextEdit changed the parts");
    assert_eq!(markdown::to_markdown_with(&edit, &|_, _| None), md);
    assert_eq!(Editor::from_markdown(md).to_markdown(), md);
}

/// A note's page with nothing around it: the editor, its attachments and the note's files.
pub struct S {
    pub ed: Editor,
    pub att: Attachments,
    pub files: Box<dyn NoteFiles>,
}

fn ed_of(s: &mut S) -> &mut Editor {
    &mut s.ed
}

fn att_of(s: &mut S) -> Attach<'_> {
    Attach {
        ed: &mut s.ed,
        att: &mut s.att,
        files: Box::new(s.files.as_mut()),
        note: None,
    }
}

fn view(s: &S, _: &mut Cx<S>) -> El {
    let shown = s.att.show(&s.ed, s.files.folder().as_deref(), 636.0);
    let mut page = col().w_full().h_full().padding(32.0);
    if let Some(n) = &s.att.notice {
        page = page.child(rune::text(n.as_str()).key("attach-notice"));
    }
    page.child(super::page(
        &s.ed,
        &Look::new(false),
        &[],
        &shown,
        ed_of,
        att_of,
    ))
}

/// The note `md` focused in a window of `size` points at twice the scale, in light mode, its
/// attachments kept in `files`. No frame has run.
pub fn window(md: &str, files: Box<dyn NoteFiles>, size: (f32, f32)) -> Runtime<S> {
    let mut ed = Editor::from_markdown(md);
    ed.doc.focused = true;
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let s = S {
        ed,
        att: Attachments::default(),
        files,
    };
    Runtime::new(s, view, size, env)
}

/// A first frame, then `frames` more at 60 a second.
pub fn settle(rt: &mut Runtime<S>, frames: usize) {
    rt.frame(0.0);
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

/// Sends one key, then settles for `frames`.
pub fn key(rt: &mut Runtime<S>, key: Key, mods: Mods, frames: usize) {
    rt.key(KeyEvent { key, mods });
    settle(rt, frames);
}

/// Types `s` a character at a time, a newline as Return, settling for `frames` after each.
pub fn typ(rt: &mut Runtime<S>, s: &str, frames: usize) {
    for c in s.chars() {
        let k = if c == '\n' {
            Key::Enter
        } else {
            Key::Text(c.to_string())
        };
        key(rt, k, Mods::default(), frames);
    }
}
