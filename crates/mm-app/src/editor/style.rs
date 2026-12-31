//! How the note page looks: Apple Notes' quiet type and spacing, and the round checkbox.

use std::cell::RefCell;

use rune::color::oklch;
use rune::tok;
use rune::{
    Block, Color, El, InlineImage, Pixels, RichStyle, Span, TextEdit, TextHighlight, TextStyle,
    text_input,
};

use super::Editor;
use super::attach::{Attach, attach_clipboard, attach_paths};
use super::attachments::{self, Shown};
use super::copy_image;
use super::markdown::task_state;

/// Body text: 15 pt on a 22 pt line, as Notes' default size on macOS reads.
pub const BODY: TextStyle = TextStyle::new(15.0, 400.0).lh(22.0);
/// Title (`#`), heading (`##`) and subheading (`###`) sizes, as in Notes.
pub const TITLE_SIZE: f32 = 26.0;
pub const HEADING_SIZE: f32 = 20.0;
pub const SUBHEADING_SIZE: f32 = 17.0;

/// Checkbox: a 16 pt circle and a 7 pt gap before the text.
const BOX: f32 = 16.0;
const GAP: f32 = 7.0;
/// Pixels per point in the checkbox images (sharp at 2x and 3x), doubled when zoomed past 1.5.
const RES: f32 = 3.0;

/// How wide the outline of a selected picture is.
const RING: f32 = 3.0;

/// The page's colours for one appearance.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub dark: bool,
    pub text: Color,
    pub secondary: Color,
    pub code_bg: Color,
    pub code_block_bg: Color,
    /// The page's zoom (see [`crate::zoom`]): 1 at actual size. Text, checkboxes, images and
    /// answer blocks on the page are drawn this many times their size.
    pub zoom: f32,
}

impl Look {
    pub fn new(dark: bool) -> Look {
        let t = tok::theme(dark);
        Look {
            dark,
            text: t.text,
            secondary: t.text_secondary,
            code_bg: if dark {
                oklch(1.0, 0.0, 0.0).alpha(0.09)
            } else {
                oklch(0.2, 0.01, 265.0).alpha(0.07)
            },
            code_block_bg: if dark {
                oklch(1.0, 0.0, 0.0).alpha(0.06)
            } else {
                oklch(0.2, 0.01, 265.0).alpha(0.045)
            },
            zoom: 1.0,
        }
    }

    /// This look with the page at `zoom` (clamped to [`crate::zoom::MIN`]..=[`crate::zoom::MAX`]).
    pub fn zoomed(mut self, zoom: f32) -> Look {
        self.zoom = if zoom.is_finite() {
            zoom.clamp(crate::zoom::MIN, crate::zoom::MAX)
        } else {
            1.0
        };
        self
    }

    /// `points` at the page's zoom.
    pub fn z(&self, points: f32) -> f32 {
        points * self.zoom
    }

    /// `style` at the page's zoom: its size, line height and tracking.
    pub fn font(&self, style: TextStyle) -> TextStyle {
        scaled(style, self.zoom)
    }
}

/// `style` at `k` times its size.
pub fn scaled(mut style: TextStyle, k: f32) -> TextStyle {
    style.size *= k;
    style.line_height *= k;
    style.tracking *= k;
    style
}

/// The note field, keyed `note`. The caller places it on the page and can add answer blocks to
/// it first (`line_widget_auto`). `extra` spans (dimmed ask lines) are laid
/// over the heading sizes.
///
/// Images and attachments: `shown` (from [`Attachments::show`]) draws them; a paste or a drop of
/// files or an image attaches them through `attach`, and a click on a file chip opens it. A
/// caller that sets its own `pill_style` should fall back to [`Shown::pill_style`].
pub fn page<S: 'static>(
    ed: &Editor,
    look: &Look,
    extra: &[Span],
    shown: &Shown,
    access: fn(&mut S) -> &mut Editor,
    attach: fn(&mut S) -> Attach<'_>,
) -> El {
    let dark = look.dark;
    let zoom = look.zoom;
    let secondary = look.secondary;
    let images = shown.clone();
    let chips = shown.clone();
    let field = text_input(&ed.doc, look.font(BODY))
        .key("note")
        .label("Note text")
        .w_full()
        .color(look.text)
        .placeholder("Start typing", look.secondary)
        .return_inserts_newline(true)
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: look.code_bg,
            code_block_bg: look.code_block_bg,
            link: look.text,
            quote_bar: look.secondary,
            marker: Some(look.secondary),
        })
        .code_padding(look.z(10.0), look.z(6.0))
        .code_spacing(look.z(4.0))
        .spans(merge_spans(heading_spans(&ed.doc, look.zoom), extra))
        .text_highlights(picture_ring(ed, dark))
        .pill_inline_image(move |id| {
            task_state(id)
                .map(|done| checkbox(dark, done, zoom))
                .or_else(|| images.image(id))
        })
        .pill_style(move |id| {
            if super::table::is_table(id) {
                super::table_view::pill_style(secondary)
            } else {
                chips.pill_style(id, secondary)
            }
        })
        .on_edit(move |s: &mut S| &mut access(s).doc)
        .on_pill_press(move |s: &mut S, id, at, tx| {
            if task_state(id).is_some() {
                return access(s).toggle_task(id);
            }
            if copy_image::picture(id).is_some() {
                return press_picture(s, access, id, at, tx);
            }
            let a = attach(s);
            let folder = a.files.folder();
            attachments::press(folder.as_deref(), id, a.att, tx)
        })
        .on_pill_secondary(move |s: &mut S, id, _, _| {
            // The menu that opens is the note's, with Copy Image in it (see `copy_image`).
            if let Some(id) = copy_image::picture(id) {
                let a = attach(s);
                a.ed.select_picture(id, None);
                a.att.menu_picture = Some(id.to_owned());
            }
            false
        })
        .on_input_copy(move |s: &mut S, _, _| copy_image::copy_selection(&mut attach(s)))
        .on_input_paste(move |s: &mut S, content, _| {
            let mut a = attach(s);
            let done = copy_image::paste(&mut a, content)
                .or_else(|| attach_clipboard(a.ed, a.files.as_mut(), content));
            match done {
                Some(done) => {
                    a.att.notice = notice(done.problems);
                    true
                }
                None => false,
            }
        })
        .on_drop_files(move |s: &mut S, paths, tx| {
            // Where the files were let go, when the platform says; else at the caret.
            let Some(at) = tx.drop_point() else {
                drop_at(s, attach, None, paths, tx);
                return;
            };
            let paths = paths.to_vec();
            tx.text_offset_at(
                "note",
                at.window_x,
                at.window_y,
                move |s: &mut S, offset, tx| drop_at(s, attach, offset, &paths, tx),
            );
        })
        .on_input_selection(move |s: &mut S, _| attach(s).att.notice = None)
        .on_key_preview(move |s: &mut S, ev, _| access(s).key(ev));
    let field =
        super::table_view::add_tables(field, &ed.doc, Some(&ed.cell), look, Some(access), "");
    field.conceal(super::table_view::marks(&ed.doc))
}

/// The yellow outline of the selected picture, as in Notes: the text's own selection colour is
/// painted behind the picture, where it can't be seen.
fn picture_ring(ed: &Editor, dark: bool) -> Option<TextHighlight> {
    let (range, _) = ed.selected_picture().filter(|_| ed.doc.focused)?;
    let yellow = oklch(if dark { 0.83 } else { 0.8 }, 0.165, 88.0);
    Some(
        TextHighlight::new(range, Color::TRANSPARENT)
            .ring(yellow, RING)
            .pad(RING)
            .vpad(RING)
            .radius(RING),
    )
}

/// A click on picture `id` selects it, so ⌘C copies it.
fn press_picture<S: 'static>(
    s: &mut S,
    access: fn(&mut S) -> &mut Editor,
    id: &str,
    at: rune::PointerPress,
    tx: &mut rune::Tx,
) -> bool {
    let ed = access(s);
    if !ed.select_picture(id, None) {
        return false;
    }
    ed.doc.focused = true;
    tx.focus("note", false);
    // Shown more than once, it's the one under the pointer.
    if ed.doc.pills().filter(|(_, pill)| *pill == id).count() > 1 {
        let id = id.to_owned();
        tx.text_offset_at("note", at.x, at.y, move |s: &mut S, offset, _| {
            access(s).select_picture(&id, offset);
        });
    }
    true
}

/// Attaches `paths` at the caret, as a drop with no point does: the toolbar's Attach.
pub fn attach_at_caret<S>(
    s: &mut S,
    attach: fn(&mut S) -> Attach<'_>,
    paths: &[std::path::PathBuf],
    tx: &mut rune::Tx,
) {
    drop_at(s, attach, None, paths, tx)
}

/// Attaches dropped `paths` at byte `offset` of the note (the drop point), or at the caret.
fn drop_at<S>(
    s: &mut S,
    attach: fn(&mut S) -> Attach<'_>,
    offset: Option<usize>,
    paths: &[std::path::PathBuf],
    tx: &mut rune::Tx,
) {
    let mut a = attach(s);
    a.ed.doc.focused = true;
    if let Some(at) = offset.filter(|&at| a.ed.doc.text.is_char_boundary(at)) {
        // Never inside a chip's label: after the chip instead.
        let at =
            a.ed.doc
                .pills()
                .find(|(r, _)| r.start < at && at < r.end)
                .map_or(at, |(r, _)| r.end);
        a.ed.doc.set_caret(at);
    }
    let done = attach_paths(a.ed, a.files.as_mut(), paths);
    a.att.notice = notice(done.problems);
    tx.focus("note", false);
}

fn notice(problems: Vec<String>) -> Option<String> {
    (!problems.is_empty()).then(|| problems.join(" "))
}

/// `extra` spans (a colour) laid over `base` spans (heading sizes). Rune takes one span per
/// range, so overlaps are split: where both cover text, the heading keeps its size and takes the
/// colour. Spans within each list don't overlap.
fn merge_spans(base: Vec<Span>, extra: &[Span]) -> Vec<Span> {
    if extra.is_empty() {
        return base;
    }
    let mut cuts: Vec<u32> = base
        .iter()
        .chain(extra)
        .flat_map(|s| [s.start, s.end])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let covering =
        |list: &[Span], a: u32, b: u32| list.iter().find(|s| s.start <= a && b <= s.end).cloned();
    let mut out: Vec<Span> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (base_span, extra_span) = (covering(&base, a, b), covering(extra, a, b));
        let mut span = match (base_span, &extra_span) {
            (Some(s), _) => s,
            (None, Some(e)) => e.clone(),
            (None, None) => continue,
        };
        if let Some(e) = extra_span {
            span.color = e.color.or(span.color);
        }
        span.start = a;
        span.end = b;
        out.push(span);
    }
    out
}

/// Notes' title, heading and subheading sizes over Rune's default heading sizes, at `zoom`.
pub fn heading_spans(doc: &TextEdit, zoom: f32) -> Vec<Span> {
    let mut out = Vec::new();
    for p in doc.paragraphs() {
        let size = match p.block {
            Block::Heading(1) => TITLE_SIZE,
            Block::Heading(2) => HEADING_SIZE,
            Block::Heading(3) => SUBHEADING_SIZE,
            _ => continue,
        };
        if p.range.start < p.range.end {
            let mut s = Span::new(p.range.start, p.range.end);
            s.size = Some(size * zoom);
            s.weight = Some(if p.block == Block::Heading(1) {
                700.0
            } else {
                650.0
            });
            out.push(s);
        }
    }
    out
}

thread_local! {
    static BOXES: RefCell<[Option<Pixels>; 8]> = const { RefCell::new([const { None }; 8]) };
}

/// The checkbox image for a task pill at the page's `zoom`: an open ring, or a filled yellow
/// circle with a tick.
pub fn checkbox(dark: bool, done: bool, zoom: f32) -> InlineImage {
    // Zoomed past 1.5 the 3x image would blur on a Retina screen: draw it at twice that.
    let sharp = zoom > 1.5;
    let px = BOXES.with(|b| {
        let i = (sharp as usize) * 4 + (dark as usize) * 2 + done as usize;
        b.borrow_mut()[i]
            .get_or_insert_with(|| draw_checkbox(dark, done, if sharp { RES * 2.0 } else { RES }))
            .clone()
    });
    let (width, ascent, descent) = checkbox_box(zoom);
    InlineImage::new(px, width, ascent, descent)
}

/// The checkbox's width (with its gap), ascent and descent at `zoom`, centred on the lowercase
/// letters: about 4.5 pt above the baseline at actual size.
pub fn checkbox_box(zoom: f32) -> (f32, f32, f32) {
    let descent = (BOX / 2.0 - 4.5) * zoom;
    ((BOX + GAP) * zoom, BOX * zoom - descent, descent)
}

fn draw_checkbox(dark: bool, done: bool, res: f32) -> Pixels {
    let (w, h) = (((BOX + GAP) * res) as usize, (BOX * res) as usize);
    let mut data = vec![0u8; w * h * 4];
    let c = BOX * res / 2.0;
    let r = c - 0.75 * res;
    let ring = 1.25 * res;
    // sRGB colours: Notes' grey ring, and its yellow for a done task.
    let ring_rgb: [f32; 3] = if dark {
        [120.0, 120.0, 125.0]
    } else {
        [176.0, 176.0, 182.0]
    };
    let fill_rgb: [f32; 3] = if dark {
        [230.0, 178.0, 20.0]
    } else {
        [234.0, 179.0, 8.0]
    };
    // The tick: two strokes, in points relative to the circle's centre.
    let tick = [(-4.0, 0.2), (-1.2, 3.0), (4.2, -3.2)].map(|(x, y)| (c + x * res, c + y * res));
    let tick_w = 1.6 * res / 2.0;
    for y in 0..h {
        for x in 0..w {
            // 4x4 supersampling.
            let (mut cov_shape, mut cov_tick) = (0.0f32, 0.0f32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                    let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                    let d = ((px - c).powi(2) + (py - c).powi(2)).sqrt();
                    let inside = if done {
                        d <= r
                    } else {
                        (d - (r - ring / 2.0)).abs() <= ring / 2.0
                    };
                    if inside {
                        cov_shape += 1.0 / 16.0;
                        if done
                            && (seg_dist((px, py), tick[0], tick[1]) <= tick_w
                                || seg_dist((px, py), tick[1], tick[2]) <= tick_w)
                        {
                            cov_tick += 1.0 / 16.0;
                        }
                    }
                }
            }
            if cov_shape <= 0.0 {
                continue;
            }
            let base = if done { fill_rgb } else { ring_rgb };
            let t = if cov_shape > 0.0 {
                cov_tick / cov_shape
            } else {
                0.0
            };
            let i = (y * w + x) * 4;
            for k in 0..3 {
                data[i + k] = (base[k] * (1.0 - t) + 255.0 * t).round() as u8;
            }
            data[i + 3] = (cov_shape * 255.0).round() as u8;
        }
    }
    let px = Pixels::new();
    px.set(w as u32, h as u32, data);
    px
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}
