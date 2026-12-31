//! Driving a drawn surface in a test: each test file has its own page (its state and view) and
//! says here where its `UiState` is and how long it settles; the helpers every file used to
//! copy are written once on top of that.

use mm_ui::render::UiState;
use rune::{Key, KeyEvent, Mods, Runtime};
use serde_json::Value;

use super::gallery::SURFACE;

/// A test file's page state.
pub trait Page: 'static {
    /// Frames drawn after the first one before a test looks at the page.
    const SETTLE_FRAMES: usize;

    fn ui(&self) -> &UiState;
    fn ui_mut(&mut self) -> &mut UiState;
}

/// The lens the page's handlers reach its `UiState` through.
pub fn ui_of<S: Page>(s: &mut S) -> &mut UiState {
    s.ui_mut()
}

pub fn settle<S: Page>(rt: &mut Runtime<S>) {
    rt.frame(0.0);
    for _ in 0..S::SETTLE_FRAMES {
        rt.frame(1.0 / 60.0);
    }
}

/// The key a component of the gallery's surface is drawn under.
pub fn k(inst: &str) -> String {
    format!("ui/{SURFACE}/{inst}")
}

/// Types `s`, a key at a time.
pub fn typ<S: Page>(rt: &mut Runtime<S>, s: &str) {
    for c in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
        settle(rt);
    }
}

/// What the gallery surface's data model holds at `pointer`; null when nothing.
pub fn model<S: Page>(rt: &Runtime<S>, pointer: &str) -> Value {
    rt.state
        .ui()
        .surfaces
        .get(SURFACE)
        .and_then(|s| s.data_model.pointer(pointer).cloned())
        .unwrap_or(Value::Null)
}

/// Where the element `key` is on screen, as `[x, y, width, height]`.
pub fn rect<S: 'static>(rt: &Runtime<S>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
        .0
}

/// Everything the page tells a screen reader, as text to search.
pub fn a11y<S: 'static>(rt: &Runtime<S>) -> String {
    format!("{:?}", rt.accessibility_json())
}

/// Small deterministic generator, so failures reproduce.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}
