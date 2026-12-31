//! Every v1 catalog component, drawn on a note page: one scene per component, light and dark.
//!
//! ```sh
//! cargo run -p mm-ui --example gallery                       # opens the window
//! crates/mm-ui/snapshots.sh                                  # headless PNGs of every scene
//! ```

#![forbid(unsafe_code)]

#[path = "../tests/common/gallery.rs"]
mod gallery;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use mm_ui::render::{self, FileImages, Look, UiState, resolve_image};
use mm_ui::{AgentId, Limits, parse_ui_show};
use rune::{AppSpec, Cx, El, Pixels, col, text, tok};

struct State {
    dark: bool,
    title: &'static str,
    ui: UiState,
    note_dir: Option<PathBuf>,
    images: Option<Rc<FileImages>>,
}

impl Default for State {
    fn default() -> Self {
        let mut s = State {
            dark: false,
            title: "",
            ui: UiState::new(Limits::default()),
            note_dir: None,
            images: None,
        };
        show(&mut s, "text");
        s
    }
}

fn ui_of(s: &mut State) -> &mut UiState {
    &mut s.ui
}

/// Loads fixture `name` into the note, and for the image scene, a note folder with a picture.
fn show(s: &mut State, name: &'static str) {
    let Some((_, payload)) = gallery::fixtures().into_iter().find(|(n, _)| *n == name) else {
        return;
    };
    s.title = name;
    s.ui = UiState::new(Limits::default());
    let payload = match parse_ui_show(&payload, &Limits::default()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("gallery: fixture {name} doesn't parse:\n{e}");
            return;
        }
    };
    s.ui.name_agent(&AgentId::new("claude"), "Claude");
    if let Err(e) = s.ui.apply(&AgentId::new("claude"), &payload) {
        eprintln!("gallery: fixture {name} doesn't apply:\n{e}");
    }
    if name == "canvas" {
        let images = Rc::new(FileImages::new(Arc::new(|| {})));
        images.wait_for_svgs(true);
        s.note_dir = None;
        s.images = Some(images);
    }
    if name == "image" {
        let dir = std::env::temp_dir().join("mm-ui-gallery-note");
        let (w, h, rgba) = gallery::harbour_rgba();
        let png = Pixels::from_rgba(w, h, rgba).to_png().unwrap_or_default();
        let _ = std::fs::create_dir_all(dir.join("assets"));
        let _ = std::fs::write(dir.join("assets/harbour.png"), png);
        let images = Rc::new(FileImages::new(Arc::new(|| {})));
        if let Ok(path) = resolve_image(Some(&dir), "assets/harbour.png") {
            images.load_now(&path);
        }
        s.note_dir = Some(dir);
        s.images = Some(images);
    }
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(s.dark);
    let mut look = Look::new(s.dark);
    if let Some(dir) = &s.note_dir {
        look = look.note_dir(dir.clone());
    }
    if let Some(images) = &s.images {
        look = look.images(images.clone());
    }
    let page = col()
        .key("page")
        .w_full()
        .max_w(680.0)
        .px(32.0)
        .py(28.0)
        .gap(14.0)
        .child(
            text(s.title)
                .font(rune::TextStyle::new(12.0, 600.0).lh(16.0))
                .color(t.text_secondary),
        )
        .child(render::surface(&s.ui, gallery::SURFACE, &look, ui_of));
    col()
        .key("window")
        .w_full()
        .h_full()
        .items_center()
        .fill(t.bg)
        .child(page)
}

macro_rules! scenes {
    ($($name:literal),*) => {
        &[$(
            ($name, |s: &mut State| show(s, $name)),
            (concat!($name, "-dark"), |s: &mut State| { s.dark = true; show(s, $name) }),
        )*]
    };
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: scenes!(
            "text",
            "row",
            "column",
            "card",
            "divider",
            "icon",
            "button",
            "checkbox",
            "choicepicker",
            "textfield",
            "slider",
            "datetimeinput",
            "list",
            "image",
            "switch",
            "select",
            "combobox",
            "radiogroup",
            "togglegroup",
            "toggle",
            "buttongroup",
            "rangeslider",
            "numberfield",
            "rating",
            "typography",
            "badge",
            "chip",
            "avatar",
            "kbd",
            "alert",
            "progress",
            "spinner",
            "skeleton",
            "tooltip",
            "link",
            "codeblock",
            "accordion",
            "collapsible",
            "tabs",
            "grid",
            "box",
            "container",
            "aspectratio",
            "scrollarea",
            "resizable",
            "appbar",
            "empty",
            "breadcrumbs",
            "pagination",
            "stepper",
            "bottomnavigation",
            "navigationmenu",
            "sidebar",
            "menu",
            "contextmenu",
            "menubar",
            "command",
            "speeddial",
            "fab",
            "dialog",
            "alertdialog",
            "popover",
            "hovercard",
            "sheet",
            "toast",
            "backdrop",
            "chart",
            "gauge",
            "sparkline",
            "descriptionlist",
            "timeline",
            "carousel",
            "treeview",
            "calendar",
            "colorpicker",
            "transferlist",
            "message",
            "marker",
            "trace",
            "attachment",
            "questionnaire",
            "item",
            "field",
            "inputgroup",
            "canvas",
            "areachart",
            "piechart",
            "donutchart",
            "radialchart"
        ),
        ..AppSpec::new("mm-ui gallery", (720.0, 560.0), State::default, view)
    });
}
