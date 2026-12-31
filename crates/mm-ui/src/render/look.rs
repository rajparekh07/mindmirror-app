//! How agent UI looks: rune-kit's controls on the note page's own colours, with Apple Notes'
//! quiet type and a warm yellow accent.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use rune::color::oklch;
use rune::{Color, Image, ImageCache, Pixels, TextStyle, Waker, tok};
use rune_kit::{CheckboxColors, Kit, PaletteSeed};

/// Body text, as the note's: 15 pt on a 22 pt line.
pub const BODY: TextStyle = TextStyle::new(15.0, 400.0).lh(22.0);
/// Captions and help text: 12 pt on a 16 pt line, in the secondary colour.
pub const CAPTION: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

/// Gives the pixels of an image file the renderer has already checked
/// ([`resolve_image`](super::resolve_image)). `None` while it loads or when it can't be read;
/// the renderer then draws nothing in its place.
pub trait ImageLoader {
    fn pixels(&self, path: &Path) -> Option<Pixels>;

    /// Rasters an SVG drawing (a Canvas's) to fit `size` points, as RGBA the canvas copies into
    /// its own [`Pixels`]. `None` while it rasters, or when it can't be drawn; `Err` with Rune's
    /// reason when the SVG is broken. Asking again for the same drawing and size gives the same
    /// answer until it's taken with [`ImageLoader::forget_svg`].
    fn svg(&self, _svg: &Arc<[u8]>, _size: [f32; 2]) -> Option<Result<SvgRaster, String>> {
        None
    }

    /// The canvas has taken this drawing's raster; it needn't be kept.
    fn forget_svg(&self, _svg: &Arc<[u8]>, _size: [f32; 2]) {}

    /// Whether a Canvas should wait for its script to load before the frame is drawn. Only for
    /// headless renders and tests; in a window the app draws again when the script is ready.
    fn wait_for_scripts(&self) -> bool {
        false
    }
}

/// One rastered Canvas drawing: straight-alpha sRGB RGBA8, rows top first.
#[derive(Clone)]
pub struct SvgRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl std::fmt::Debug for SvgRaster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SvgRaster({}x{})", self.width, self.height)
    }
}

type SvgKey = (u64, [u32; 2]);
type SvgSlot = Arc<std::sync::Mutex<Option<Result<SvgRaster, String>>>>;

/// Rasters Canvas drawings on a thread of its own, one at a time, and wakes the window when one
/// is done.
struct SvgRasterer {
    jobs: std::sync::mpsc::Sender<(Arc<[u8]>, u32, SvgSlot)>,
    /// A drawing finished since [`FileImages::take_new_drawings`] last asked.
    done: Arc<std::sync::atomic::AtomicBool>,
}

impl SvgRasterer {
    fn start(waker: Waker) -> Option<SvgRasterer> {
        let (tx, rx) = std::sync::mpsc::channel::<(Arc<[u8]>, u32, SvgSlot)>();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = done.clone();
        std::thread::Builder::new()
            .name("mm-canvas-raster".into())
            .spawn(move || {
                for (svg, px, slot) in rx {
                    let out = raster_svg(&svg, px);
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
                    flag.store(true, std::sync::atomic::Ordering::Release);
                    waker();
                }
            })
            .ok()?;
        Some(SvgRasterer { jobs: tx, done })
    }
}

/// Rasters `svg` to fit `px` device pixels on its longer side, with the canvas fonts.
fn raster_svg(svg: &[u8], px: u32) -> Result<SvgRaster, String> {
    let mut options = rune::SvgRasterOptions::new(px.clamp(1, 4096)).fallback_family("Inter");
    for font in svg_font_blobs() {
        options = options.font_bytes(font.clone());
    }
    let (width, height, rgba) =
        rune::svg_rgba_with_options(svg, &options).map_err(|e| e.to_string())?;
    Ok(SvgRaster {
        width,
        height,
        rgba: rgba.into(),
    })
}

fn svg_font_blobs() -> &'static [Arc<[u8]>] {
    static FONTS: std::sync::OnceLock<Vec<Arc<[u8]>>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| SVG_FONTS.iter().map(|f| Arc::<[u8]>::from(*f)).collect())
}

/// An [`ImageLoader`] on Rune's image cache. Decodes off the UI thread and wakes the window
/// when an image is ready.
pub struct FileImages {
    cache: ImageCache,
    loaded: RefCell<HashMap<PathBuf, Image>>,
    /// Canvas drawings rastering or rastered and not yet taken. Each canvas asks for one at a
    /// time, so this stays small.
    svgs: RefCell<HashMap<SvgKey, SvgSlot>>,
    rasterer: Option<SvgRasterer>,
    /// Raster SVG drawings and decode image files on the spot rather than in the background
    /// (headless renders and tests, where nothing redraws when one arrives).
    wait_svgs: std::cell::Cell<bool>,
}

/// Inter, the app's own face, for the `<text>` in Canvas drawings. SVG text never reads the
/// system's fonts, so a drawing looks the same everywhere. SIL Open Font License
/// (assets/fonts/Inter-LICENSE.txt).
const SVG_FONTS: [&[u8]; 2] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
];

/// Gives Rune's SVG renderer its fonts, once per process.
fn set_svg_fonts() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut options = rune::SvgRasterOptions::new(4096).fallback_family("Inter");
        for font in SVG_FONTS {
            options = options.font_bytes(font);
        }
        // Without fonts a drawing's text is left out; the shapes still draw.
        let _ = ImageCache::set_default_svg_fonts(&options);
    });
}

impl FileImages {
    pub fn new(waker: Waker) -> FileImages {
        set_svg_fonts();
        FileImages {
            rasterer: SvgRasterer::start(waker.clone()),
            cache: ImageCache::new(waker),
            loaded: RefCell::new(HashMap::new()),
            svgs: RefCell::new(HashMap::new()),
            wait_svgs: std::cell::Cell::new(false),
        }
    }
}

impl FileImages {
    /// Whether a Canvas drawing finished rastering since the last call, so the window should
    /// draw again to show it.
    pub fn take_new_drawings(&self) -> bool {
        self.rasterer
            .as_ref()
            .is_some_and(|r| r.done.swap(false, std::sync::atomic::Ordering::AcqRel))
    }

    /// Starts loading `path` and waits for it to decode. For headless renders and tests, where
    /// nothing redraws when the image arrives.
    pub fn load_now(&self, path: &Path) {
        if self.pixels(path).is_some()
            && let Some(image) = self.loaded.borrow().get(path)
        {
            let _ = image.wait();
        }
    }
}

impl FileImages {
    /// With `true`, SVG drawings raster and image files decode on the spot instead of in the
    /// background, and canvases wait for their scripts to load. For headless renders and tests,
    /// where nothing redraws when a drawing or an image arrives.
    pub fn wait_for_svgs(&self, wait: bool) {
        self.wait_svgs.set(wait);
    }
}

/// Rasters an SVG at twice its point size, as files load.
const SVG_SCALE: f32 = 2.0;

/// The raster key for `svg` at `size` points, and its longer side in device pixels.
fn svg_key(svg: &[u8], size: [f32; 2]) -> Option<(SvgKey, u32)> {
    let [w, h] = size;
    if !(w.is_finite() && h.is_finite()) || w < 1.0 || h < 1.0 {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(svg, &mut hasher);
    let key = (
        std::hash::Hasher::finish(&hasher),
        [w.round() as u32, h.round() as u32],
    );
    // Raster to the canvas box, not the drawing's own aspect: a square drawing in a wide, short
    // canvas fits its height, so it needn't be rastered as wide as the canvas.
    let side = match svg_aspect(svg) {
        Some(a) if a > w / h => w.max(w / a),
        Some(a) => h.max(h * a),
        None => w.max(h),
    };
    Some((key, (side * SVG_SCALE).ceil() as u32))
}

/// Width over height of the drawing, from its root `<svg>`'s `viewBox`, or its `width` and
/// `height` in plain numbers or `px`. `None` when it says neither, or something odd.
pub(crate) fn svg_aspect(svg: &[u8]) -> Option<f32> {
    let text = std::str::from_utf8(&svg[..svg.len().min(4096)]).ok()?;
    let start = text.find("<svg")?;
    let tag = &text[start..start + text[start..].find('>')?];
    let attr = |name: &str| -> Option<&str> {
        let mut rest = tag;
        loop {
            let i = rest.find(name)?;
            let before = rest[..i].chars().last();
            let after = &rest[i + name.len()..];
            let after = after.trim_start();
            if before.is_some_and(char::is_whitespace) && after.starts_with('=') {
                let v = after[1..].trim_start();
                let q = v.chars().next()?;
                if q != '"' && q != '\'' {
                    return None;
                }
                let v = &v[1..];
                return Some(&v[..v.find(q)?]);
            }
            rest = &rest[i + name.len()..];
        }
    };
    let num = |v: &str| -> Option<f32> {
        let v = v.trim();
        let v = v.strip_suffix("px").unwrap_or(v);
        v.parse::<f32>().ok().filter(|n| n.is_finite() && *n > 0.0)
    };
    // The drawing's own size wins, as for the renderer; then its viewBox.
    let sized = attr("width")
        .and_then(num)
        .zip(attr("height").and_then(num))
        .map(|(w, h)| w / h);
    let aspect = match sized {
        Some(a) => a,
        None => {
            let parts: Vec<f32> = attr("viewBox")?
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|p| !p.is_empty())
                .filter_map(|p| p.parse().ok())
                .collect();
            match parts[..] {
                [_, _, w, h] if w > 0.0 && h > 0.0 => w / h,
                _ => return None,
            }
        }
    };
    (aspect.is_finite() && aspect > 0.0).then_some(aspect)
}

impl ImageLoader for FileImages {
    fn wait_for_scripts(&self) -> bool {
        self.wait_svgs.get()
    }

    fn svg(&self, svg: &Arc<[u8]>, size: [f32; 2]) -> Option<Result<SvgRaster, String>> {
        let (key, px) = svg_key(svg, size)?;
        let mut svgs = self.svgs.borrow_mut();
        if let Some(slot) = svgs.get(&key) {
            return slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        }
        // Each canvas has at most one drawing waiting; many more means drawings nobody took.
        if svgs.len() >= 32 {
            svgs.clear();
        }
        let slot: SvgSlot = Arc::new(std::sync::Mutex::new(None));
        match (&self.rasterer, self.wait_svgs.get()) {
            (Some(r), false) if r.jobs.send((svg.clone(), px, slot.clone())).is_ok() => {}
            // Headless, or the raster thread is gone: raster here and now.
            _ => *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(raster_svg(svg, px)),
        }
        let out = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        svgs.insert(key, slot);
        out
    }

    fn forget_svg(&self, svg: &Arc<[u8]>, size: [f32; 2]) {
        if let Some((key, _)) = svg_key(svg, size) {
            self.svgs.borrow_mut().remove(&key);
        }
    }

    fn pixels(&self, path: &Path) -> Option<Pixels> {
        let mut loaded = self.loaded.borrow_mut();
        if loaded.len() > 256 {
            loaded.clear();
        }
        let image = loaded
            .entry(path.to_path_buf())
            .or_insert_with(|| self.cache.file(path, 680.0, 2.0));
        if self.wait_svgs.get() {
            // A file that can't be read is an error below, as in a window.
            let _ = image.wait();
        }
        if image.error().is_some() {
            return None;
        }
        Some(image.pixels().clone())
    }
}

/// Colours, kit and context for drawing a note's agent UI.
#[derive(Clone)]
pub struct Look {
    pub dark: bool,
    pub kit: Kit,
    pub text: Color,
    pub secondary: Color,
    pub danger: Color,
    /// The folder of the note the surfaces belong to. Images resolve inside it only; with
    /// `None` (an unsaved note) no image is drawn.
    pub note_dir: Option<PathBuf>,
    pub images: Option<Rc<dyn ImageLoader>>,
    /// The note page's zoom: 1 at actual size. Text in the surfaces, and the kit's text and
    /// controls that hold a line of text, are drawn this many times their size.
    pub zoom: f32,
    /// The most width, in points, that a card drawn with this look gets, when the page knows
    /// it: an in-page card's is the note's text width. `None` means a narrow margin card.
    /// Controls whose line can't wrap, like a date field or a month grid, grow with the zoom
    /// only as far as this width lets them.
    pub width: Option<f32>,
}

impl Look {
    pub fn new(dark: bool) -> Look {
        let t = tok::theme(dark);
        // Apple Notes' accent: a warm yellow, a little deeper in light mode so it reads on white.
        let accent = if dark {
            oklch(0.82, 0.16, 85.0)
        } else {
            oklch(0.76, 0.16, 80.0)
        };
        let mut kit = Kit::from_palette(PaletteSeed {
            bg: t.bg,
            fg: t.text,
            accent,
        });
        // Primary buttons and picked chips in the accent, with dark ink as Notes' yellow
        // controls have, rather than the kit's near-black contrast fill.
        kit.c.bg_contrast = accent;
        kit.c.text_contrast = oklch(0.22, 0.02, 80.0);
        // An empty checkbox keeps a visible edge on any panel a card sits on: the kit's weak
        // border all but disappears on a tinted panel in dark mode (the margin's).
        let mut checkbox = CheckboxColors::kit(&kit);
        checkbox.unchecked_border = Some(t.text_secondary.alpha(if dark { 0.75 } else { 0.55 }));
        kit.metrics.checkbox = Some(checkbox);
        Look {
            dark,
            text: t.text,
            secondary: t.text_secondary,
            danger: if dark {
                oklch(0.72, 0.17, 25.0)
            } else {
                oklch(0.56, 0.2, 27.0)
            },
            kit,
            note_dir: None,
            images: None,
            zoom: 1.0,
            width: None,
        }
    }

    /// This look for cards that get up to `width` points across; anything not finite or not
    /// positive leaves it unknown.
    pub fn width(mut self, width: f32) -> Look {
        self.width = (width.is_finite() && width > 0.0).then_some(width);
        self
    }

    /// This look with the note page at `zoom`, clamped to the kit's text scale range
    /// (0.5..=3); anything not finite is 1.
    pub fn zoomed(mut self, zoom: f32) -> Look {
        let zoom = if zoom.is_finite() {
            zoom.clamp(0.5, 3.0)
        } else {
            1.0
        };
        self.kit = self.kit.with_text_scale(zoom);
        self.zoom = zoom;
        self
    }

    /// `style` at the look's zoom: its size, line height and tracking.
    pub fn font(&self, mut style: TextStyle) -> TextStyle {
        style.size *= self.zoom;
        style.line_height *= self.zoom;
        style.tracking *= self.zoom;
        style
    }

    pub fn note_dir(mut self, dir: impl Into<PathBuf>) -> Look {
        self.note_dir = Some(dir.into());
        self
    }

    pub fn images(mut self, loader: Rc<dyn ImageLoader>) -> Look {
        self.images = Some(loader);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zoomed_look_scales_text_and_the_kit() {
        let look = Look::new(false).zoomed(1.5);
        assert_eq!(look.zoom, 1.5);
        assert_eq!(look.font(BODY).size, 22.5);
        assert_eq!(look.font(BODY).line_height, 33.0);
        assert_eq!(look.kit.text_scale(), 1.5);
        let plain = Look::new(false);
        assert_eq!(plain.font(BODY), BODY);
        assert_eq!(plain.kit.text_scale(), 1.0);
    }

    #[test]
    fn a_zoom_out_of_range_is_clamped_or_ignored() {
        assert_eq!(Look::new(true).zoomed(10.0).zoom, 3.0);
        assert_eq!(Look::new(true).zoomed(0.1).zoom, 0.5);
        assert_eq!(Look::new(true).zoomed(f32::NAN).zoom, 1.0);
        assert_eq!(Look::new(true).zoomed(f32::INFINITY).zoom, 1.0);
    }
}

#[cfg(test)]
mod svg_tests {
    use super::{svg_aspect, svg_key};

    #[test]
    fn a_drawing_rasters_to_the_canvas_box_not_its_own_shape() {
        let square = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"></svg>"#;
        assert_eq!(svg_aspect(square), Some(1.0));
        // A square drawing in a 688 x 100 canvas fits its height: 100 points, 200 pixels.
        assert_eq!(svg_key(square, [688.0, 100.0]).map(|k| k.1), Some(200));
        let wide = br#"<svg width="600px" height='200' viewBox="0 0 1 1">"#;
        assert_eq!(svg_aspect(wide), Some(3.0));
        assert_eq!(svg_key(wide, [300.0, 300.0]).map(|k| k.1), Some(600));
        // Unknown shape: the canvas's longer side, as before.
        let bare = b"<svg width='100%'>";
        assert_eq!(svg_aspect(bare), None);
        assert_eq!(svg_key(bare, [400.0, 100.0]).map(|k| k.1), Some(800));
        assert_eq!(svg_aspect(b"<svg viewBox='0 0 0 10'>"), None);
        assert_eq!(svg_aspect(b"not svg"), None);
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn a_headless_render_has_its_picture_at_once() {
        let file = std::env::temp_dir().join(format!("mm-ui-look-{}.png", std::process::id()));
        let png = rune::encode_png_rgba8(1200, 900, &[120; 1200 * 900 * 4]).unwrap();
        std::fs::write(&file, png).unwrap();

        let images = FileImages::new(Arc::new(|| {}));
        images.wait_for_svgs(true);
        assert!(images.pixels(&file).is_some());
        assert!(images.loaded.borrow()[&file].is_ready());

        std::fs::write(&file, "not a picture").unwrap();
        let images = FileImages::new(Arc::new(|| {}));
        images.wait_for_svgs(true);
        assert!(images.pixels(&file).is_none());
        let _ = std::fs::remove_file(&file);
    }
}
