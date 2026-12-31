//! The Canvas component: an agent's SVG drawing, optionally driven by a sandboxed script.
//!
//! Each drawn canvas keeps a [`CanvasRun`]: its script's [`Program`] (run by mm-sandbox, with
//! no file, network or timer APIs and limits on memory, time and output size), its laid-out width,
//! and the last drawing that finished rastering, so a redraw never flashes empty.
//!
//! Rules kept here, whatever the agent sends:
//! - The drawing stays inside its own box: it's clipped to it and only gets pointer events there.
//! - SVG goes through Rune's sandboxed SVG renderer, which loads nothing from disk or the network
//!   (images inside an SVG must be `data:` URLs).
//! - A script runs in mm-sandbox's helper, never on the UI thread, and every call waits a bounded
//!   time. At most [`MAX_SCRIPTED_CANVASES`] run in one note, and none inside a list template.
//! - A script reaches its agent only through `send` while handling the user's click or key, once
//!   per gesture and at most once per [`MIN_SEND_GAP`], as a [`UiEvent::Action`]: the same path
//!   as a Button press.
//! - A script loads in the background: the frame never waits for it, and the app draws again
//!   when it's ready. Each later call waits at most about twice its 50 ms budget.
//! - A paused canvas shows its last drawing and runs nothing until the user presses Run. Kept
//!   cards are always paused ([`UiState::pause_scripts`]), whatever their JSON says, and a
//!   script an agent changes in one waits for Run again ([`UiState::edit`]). Once a script in a
//!   note runs out of time or memory, every script in that note waits for Run.
//! - A script that breaks a limit stops, and the canvas says why in a quiet line instead.
//! - A script with `onFrame` animates: while its canvas is on screen and its window shows, it
//!   gets a frame about every [`FRAME_GAP`], never before its last drawing has rastered, and
//!   less often when its frames are slow, so scripts take at most about half of the UI thread.
//!   It rests (no frames, no wakes) when `onFrame` leaves its state as it was, until the next
//!   input.
//!
//! Each canvas draws into one [`Pixels`] of its own that every new drawing replaces in place, so
//! the window never shows a frame without a drawing between two of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mm_sandbox::{CanvasEvent, Limits, Program, SandboxError};

use rune::{Key, KeyEvent, Pixels};
use serde_json::{Map, Value};

use super::state::{InstanceKey, UiEvent, UiState};

/// Width a canvas draws at before its first layout tells it the real one.
pub const CANVAS_FIRST_WIDTH: f32 = 560.0;

/// Most canvases with a running script in one note. Each runs in its own helper with its own
/// memory and time, so this bounds what one note can take.
pub const MAX_SCRIPTED_CANVASES: usize = 4;

/// Shortest gap between two sends from one canvas, so a held key can't fire off agent turns.
pub const MIN_SEND_GAP: Duration = Duration::from_millis(1000);

/// Shortest gap between two pointer moves handed to a script, so a slow script can't add its
/// time to every frame.
pub const MOVE_GAP: Duration = Duration::from_millis(33);

/// Shortest gap between two frames of an animating script: about 60 a second.
pub const FRAME_GAP: Duration = Duration::from_micros(16_667);

/// UI-thread time all of a note's animations may take in one frame, together. Canvases over it
/// wait for a later frame, longest-waiting first, and the next round of frames waits as long as
/// this one took, so scripts take at most about half of the UI thread.
pub const FRAME_BUDGET: Duration = Duration::from_millis(8);

/// A frame (`onFrame` and its render) slower than this is heavy: half its 50 ms call budget.
pub const HEAVY_FRAME: Duration = Duration::from_millis(25);

/// Heavy frames in a row that stop an animation for good.
pub const MAX_HEAVY_FRAMES: u32 = 30;

/// Longest `dt` a frame reports, so a script that rested or was off screen doesn't jump.
const MAX_FRAME_DT_MS: f64 = 100.0;

/// Largest last drawing saved with a kept card. Bigger ones aren't kept; the card asks for Run.
pub const MAX_SAVED_SVG_BYTES: usize = 128 * 1024;

/// One drawn canvas.
pub(crate) struct CanvasRun {
    /// Hash of the script and first state it was started with; a new one restarts it.
    source: u64,
    /// `None` for a canvas with no script.
    program: Option<Result<Program, SandboxError>>,
    /// Why the last event failed, shown until a later press or key goes through.
    event_error: Option<String>,
    /// Why the last drawing couldn't be shown (broken SVG, too big), from the last draw.
    drawn_error: Option<String>,
    /// Laid-out width, once known.
    pub(crate) width: Option<f32>,
    /// Height the agent asked for.
    height: f32,
    /// What the last render was for, and what it gave.
    rendered: Option<(RenderKey, Rendered)>,
    /// Bumped by every event, so the next draw renders again.
    events: u64,
    /// What the canvas shows: every finished raster replaces its pixels in place, so the
    /// window keeps drawing the same image and never one without a drawing.
    pixels: Pixels,
    /// Hash of the drawing and size now in `pixels`.
    drawn: Option<u64>,
    /// A drawing asked for and still rastering. A canvas asks for one at a time.
    asked: Option<(Arc<[u8]>, [f32; 2])>,
    /// A drawing that couldn't be rastered, and why, so it isn't tried again every frame.
    failed: Option<(u64, String)>,
    /// On screen (at least half of it showing), as the last layout said.
    pub(crate) visible: bool,
    /// The script's `onFrame` left its state alone: no frames until the next input.
    resting: bool,
    /// When the last frame ran, and the script's own clock in milliseconds.
    last_frame: Option<Instant>,
    clock_ms: f64,
    /// UI-thread time the last frame took, its `onFrame` and render together.
    frame_cost: Duration,
    /// What the render after the last frame took.
    render_cost: Duration,
    /// The next render follows a frame, so its time counts toward the frame.
    framed: bool,
    /// Drawn by the view since its last frame. A canvas that got a frame and wasn't drawn again
    /// left the page (a folded answer, another note): it gets no more frames until it's back.
    built: bool,
    ticked: bool,
    /// Frames in a row that took more than [`HEAVY_FRAME`].
    heavy_frames: u32,
    /// Why its animation was stopped for being too slow, for good.
    stalled: Option<String>,
    /// Whether the pointer is held down on the canvas.
    pub(crate) pressing: bool,
    /// The user pressed Run on a paused canvas.
    pub(crate) started: bool,
    /// The drawing from before an agent changed the script, saved with the card until the new
    /// script has drawn.
    before: Option<String>,
    /// When the script last reached its agent.
    last_send: Option<Instant>,
    /// When the script last got a pointer move.
    last_move: Option<Instant>,
}

impl CanvasRun {
    fn new(source: u64, height: f32) -> CanvasRun {
        CanvasRun {
            source,
            program: None,
            event_error: None,
            drawn_error: None,
            width: None,
            height,
            rendered: None,
            events: 0,
            pixels: Pixels::new(),
            drawn: None,
            asked: None,
            failed: None,
            visible: false,
            resting: false,
            last_frame: None,
            clock_ms: 0.0,
            frame_cost: Duration::ZERO,
            render_cost: Duration::ZERO,
            framed: false,
            built: false,
            ticked: false,
            heavy_frames: 0,
            stalled: None,
            pressing: false,
            started: false,
            before: None,
            last_send: None,
            last_move: None,
        }
    }
}

/// What a canvas shows and where: its image, its last drawing as SVG, its width, and whether
/// it's on screen (the view says so only when that changes).
#[derive(Default)]
pub(crate) struct Drawn {
    width: Option<f32>,
    pub(crate) visible: bool,
    image: Option<(Pixels, u64)>,
    /// Why its animation was stopped for being slow, if it was: only the user's Restart ends
    /// that.
    pub(crate) stalled: Option<String>,
    pub(crate) svg: Option<String>,
}

impl CanvasRun {
    /// A fresh start for a new script or first state. What it showed stays until its first
    /// drawing replaces it, so a re-sent card doesn't flash empty.
    fn restart(&mut self, source: u64, height: f32, started: bool) {
        let old = std::mem::replace(self, CanvasRun::new(source, height));
        self.width = old.width;
        self.started = started;
        self.pixels = old.pixels;
        self.drawn = old.drawn;
        self.visible = old.visible;
    }
}

/// What a render gave: the SVG to draw, or why there is none.
type Rendered = Result<Arc<[u8]>, String>;

#[derive(Clone, Copy, PartialEq)]
struct RenderKey {
    size: [f32; 2],
    dark: bool,
    events: u64,
}

/// Every canvas drawn in a note. Shared between clones of [`UiState`]: a clone is a view of the
/// same note, and a script's runtime can't be copied.
#[derive(Clone, Default)]
pub(crate) struct CanvasRuns {
    runs: Rc<RefCell<HashMap<InstanceKey, CanvasRun>>>,
    note: Rc<RefCell<NoteScripts>>,
}

/// What holds for the whole note, whatever surfaces come and go.
#[derive(Default)]
struct NoteScripts {
    /// A script in this note ran out of time or memory, or its helper died. From then on no
    /// script in the note starts by itself: each waits for the user's Run. Kept for the life of
    /// the note's UI, so an agent can't get around it by sending a new card.
    tripped: bool,
    /// Surfaces whose scripts wait for Run, whatever their JSON says: cards kept in the note.
    paused_surfaces: std::collections::HashSet<String>,
    /// No animation frames before this: the last round's frames took this long again.
    frames_after: Option<Instant>,
}

impl std::fmt::Debug for CanvasRuns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasRuns")
            .field("count", &self.runs.borrow().len())
            .field("tripped", &self.note.borrow().tripped)
            .finish()
    }
}

/// Whether `e` means the script misbehaved (not just a bug in it), so the note stops starting
/// scripts by itself.
fn trips(e: &SandboxError) -> bool {
    matches!(
        e,
        SandboxError::TooSlow { .. } | SandboxError::OutOfMemory | SandboxError::HelperFailed(_)
    )
}

fn raster_hash(svg: &[u8], size: [f32; 2]) -> u64 {
    let mut h = DefaultHasher::new();
    svg.hash(&mut h);
    size.map(|v| v.round() as i64).hash(&mut h);
    h.finish()
}

fn source_hash(script: &str, state: Option<&Value>) -> u64 {
    let mut h = DefaultHasher::new();
    script.hash(&mut h);
    state.map(Value::to_string).hash(&mut h);
    h.finish()
}

impl CanvasRuns {
    /// Drops every canvas of `surface_id`.
    pub(crate) fn forget(&self, surface_id: &str) {
        self.runs.borrow_mut().retain(|(s, _), _| s != surface_id);
    }

    pub(crate) fn width(&self, key: &InstanceKey) -> Option<f32> {
        self.runs.borrow().get(key).and_then(|r| r.width)
    }

    /// Records the laid-out width. True when it changed.
    pub(crate) fn set_width(&self, key: &InstanceKey, width: f32) -> bool {
        if !width.is_finite() || width <= 0.0 {
            return false;
        }
        let mut runs = self.runs.borrow_mut();
        let Some(run) = runs.get_mut(key) else {
            return false;
        };
        let changed = run.width.is_none_or(|w| (w - width).abs() > 0.5);
        if changed {
            run.width = Some(width);
        }
        changed
    }

    /// The pixels to show for `svg` at `size` points: the drawing itself once it has rastered,
    /// and until then the drawing before it. `Ok(None)` before any drawing is ready. Rasters
    /// one drawing at a time per canvas, so a fast script can't queue up work.
    pub(crate) fn picture(
        &self,
        key: &InstanceKey,
        svg: &Arc<[u8]>,
        size: [f32; 2],
        images: &dyn super::look::ImageLoader,
    ) -> Result<Option<Pixels>, String> {
        let want = raster_hash(svg, size);
        let mut runs = self.runs.borrow_mut();
        let Some(run) = runs.get_mut(key) else {
            return Ok(None);
        };
        let shown = |run: &CanvasRun| run.drawn.map(|_| run.pixels.clone());
        if run.drawn == Some(want) {
            return Ok(shown(run));
        }
        if let Some((h, e)) = &run.failed
            && *h == want
        {
            return Err(e.clone());
        }
        // Finish the drawing already asked for before asking for a newer one.
        if let Some((asked, asked_size)) = run.asked.clone() {
            match images.svg(&asked, asked_size) {
                None => return Ok(shown(run)),
                Some(out) => {
                    images.forget_svg(&asked, asked_size);
                    run.asked = None;
                    let h = raster_hash(&asked, asked_size);
                    match out {
                        Ok(r) => {
                            run.pixels.set_shared(r.width, r.height, r.rgba);
                            run.drawn = Some(h);
                        }
                        Err(e) => run.failed = Some((h, e)),
                    }
                }
            }
            if run.drawn == Some(want) {
                return Ok(shown(run));
            }
            if let Some((h, e)) = &run.failed
                && *h == want
            {
                return Err(e.clone());
            }
        }
        match images.svg(svg, size) {
            None => {
                run.asked = Some((svg.clone(), size));
                Ok(shown(run))
            }
            Some(out) => {
                images.forget_svg(svg, size);
                match out {
                    Ok(r) => {
                        run.pixels.set_shared(r.width, r.height, r.rgba);
                        run.drawn = Some(want);
                        Ok(shown(run))
                    }
                    Err(e) => {
                        run.failed = Some((want, e.clone()));
                        Err(e)
                    }
                }
            }
        }
    }

    /// The canvas's image, once a drawing is in it.
    pub(crate) fn shown_pixels(&self, key: &InstanceKey) -> Option<Pixels> {
        let runs = self.runs.borrow();
        let run = runs.get(key)?;
        run.drawn.map(|_| run.pixels.clone())
    }

    /// Records whether the canvas is on screen. True when it changed.
    pub(crate) fn set_visible(&self, key: &InstanceKey, on: bool) -> bool {
        let mut runs = self.runs.borrow_mut();
        let Some(run) = runs.get_mut(key) else {
            return false;
        };
        let changed = run.visible != on;
        run.visible = on;
        if on {
            // Back on screen: time spent away doesn't count as one long frame.
            run.last_frame = None;
        }
        changed
    }

    /// Whether `run` wants a frame now: an animating script that has loaded, isn't resting, is
    /// on screen, and whose last drawing has rastered.
    fn wants_frame(run: &CanvasRun) -> bool {
        run.visible
            && !run.resting
            && run.asked.is_none()
            && run.event_error.is_none()
            && run.stalled.is_none()
            && matches!(&run.program, Some(Ok(p)) if p.animates())
    }

    /// The gap before `run`'s next frame: [`FRAME_GAP`], or twice what its last frame took on
    /// the UI thread when that's longer.
    fn gap(run: &CanvasRun) -> Duration {
        FRAME_GAP.max(run.frame_cost * 2)
    }

    /// When the next frame of an animating canvas is due, if any wants one.
    pub(crate) fn next_frame(&self) -> Option<Instant> {
        self.runs
            .borrow()
            .values()
            .filter(|r| Self::wants_frame(r))
            .map(|r| r.last_frame.map_or_else(Instant::now, |t| t + Self::gap(r)))
            .min()
            .map(|due| match self.note.borrow().frames_after {
                Some(after) => due.max(after),
                None => due,
            })
    }

    /// Steps every animating canvas whose frame is due at `now`. True when any drawing changed,
    /// so the view draws again. Frames don't count as the user's change (no [`UiState::bump`]):
    /// an animation alone doesn't save the note.
    pub(crate) fn tick(&self, now: Instant) -> bool {
        if self.note.borrow().frames_after.is_some_and(|t| now < t) {
            return false;
        }
        let mut changed = false;
        let mut runs = self.runs.borrow_mut();
        // A canvas the view didn't draw again after its last frame has left the page.
        for run in runs.values_mut() {
            if run.ticked && !run.built {
                run.visible = false;
                run.ticked = false;
            }
        }
        let mut due: Vec<&mut CanvasRun> = runs
            .values_mut()
            .filter(|r| Self::wants_frame(r))
            .filter(|r| r.last_frame.is_none_or(|t| now >= t + Self::gap(r)))
            .collect();
        // The one that has waited longest goes first, so a deferred canvas isn't starved.
        due.sort_by_key(|r| r.last_frame);
        let mut spent = Duration::ZERO;
        for run in due {
            if !spent.is_zero() && spent + run.frame_cost > FRAME_BUDGET {
                continue;
            }
            // The first frame (and the first after a rest or time off screen) counts as one gap.
            let dt = run
                .last_frame
                .map_or(FRAME_GAP.as_secs_f64() * 1000.0, |t| {
                    (now.duration_since(t).as_secs_f64() * 1000.0).min(MAX_FRAME_DT_MS)
                });
            run.last_frame = Some(now);
            run.clock_ms += dt;
            let size = [run.width.unwrap_or(CANVAS_FIRST_WIDTH), run.height];
            let Some(Ok(program)) = run.program.as_mut() else {
                continue;
            };
            let began = Instant::now();
            let out = program.frame(dt, run.clock_ms, size);
            let call = began.elapsed();
            let before = changed;
            changed = false;
            // Only a frame the script answered counts toward stopping it for being slow.
            let answered = out.is_ok();
            match out {
                Ok(true) => {
                    run.events += 1;
                    run.framed = true;
                    changed = true;
                    // Its render comes with the view; count the last one until then.
                    run.frame_cost = call + run.render_cost;
                }
                Ok(false) => {
                    run.resting = true;
                    run.frame_cost = call;
                }
                Err(SandboxError::Loading) => run.frame_cost = call,
                Err(e) => {
                    if trips(&e) {
                        self.note.borrow_mut().tripped = true;
                    }
                    run.frame_cost = call;
                    run.event_error = Some(e.to_string());
                    run.events += 1;
                    changed = true;
                }
            }
            // A frame that changed the drawing is drawn again by the view; one that isn't left
            // the page (see the sweep above).
            if changed {
                run.ticked = true;
                run.built = false;
            }
            changed |= before;
            spent += run.frame_cost;
            if !answered {
                continue;
            }
            if run.frame_cost > HEAVY_FRAME {
                run.heavy_frames += 1;
            } else {
                run.heavy_frames = 0;
            }
            if run.heavy_frames >= MAX_HEAVY_FRAMES {
                // It keeps its last drawing, with a line and a Restart under it.
                run.stalled =
                    Some("This animation stopped because its frames were too slow.".to_string());
                changed = true;
            }
        }
        // As long again before the next round: from when this one ended.
        self.note.borrow_mut().frames_after = (!spent.is_zero()).then(|| Instant::now() + spent);
        changed
    }

    /// Why the canvas's animation was stopped for being slow, if it was.
    pub(crate) fn stalled(&self, key: &InstanceKey) -> Option<String> {
        self.runs.borrow().get(key)?.stalled.clone()
    }

    /// The user pressed Restart on an animation that was stopped for being slow: it gets
    /// frames again, from a fresh frame, and a clean count of slow ones.
    pub(crate) fn restart_animation(&self, key: &InstanceKey) {
        if let Some(run) = self.runs.borrow_mut().get_mut(key) {
            run.stalled = None;
            run.heavy_frames = 0;
            run.last_frame = None;
            run.resting = false;
        }
        // Its first frame comes at once, not after the hold that the last slow round left on
        // the note. That gives the note one round early, which the budget still caps.
        self.note.borrow_mut().frames_after = None;
    }

    /// Whether the canvas's script waits for the user's Run before it starts: the card said so,
    /// it's a kept card, or a script in this note misbehaved. A Run counts only for the script it
    /// was pressed for.
    pub(crate) fn needs_run(
        &self,
        key: &InstanceKey,
        script: &str,
        state: Option<&Value>,
        paused: bool,
    ) -> bool {
        let source = source_hash(script, state);
        // Run pressed for this source, or this app already started it (it keeps showing its
        // own drawing or error).
        let started = self
            .runs
            .borrow()
            .get(key)
            .is_some_and(|r| r.source == source && (r.started || r.program.is_some()));
        let note = self.note.borrow();
        !started && (paused || note.tripped || note.paused_surfaces.contains(&key.0))
    }

    /// A script in this note ran out of time or memory: every script waits for the user's Run.
    pub(crate) fn tripped(&self) -> bool {
        self.note.borrow().tripped
    }

    /// As if a script in this note had run out of time.
    #[cfg(test)]
    pub(crate) fn trip(&self) {
        self.note.borrow_mut().tripped = true;
    }

    /// Kept cards: `surface_id`'s scripts wait for Run whatever its JSON says.
    pub(crate) fn pause_surface(&self, surface_id: &str) {
        self.note
            .borrow_mut()
            .paused_surfaces
            .insert(surface_id.to_string());
    }

    /// The SVG the canvas's script draws now, starting the script on first use or when the
    /// agent changed it. `Ok(None)` while it loads; loading never blocks, and the app draws
    /// again when it's done. With `wait` (headless renders, tests) it waits for the load.
    pub(crate) fn render(
        &self,
        key: &InstanceKey,
        script: &str,
        state: Option<&Value>,
        height: f32,
        dark: bool,
        wait: bool,
    ) -> Result<Option<Arc<[u8]>>, String> {
        let source = source_hash(script, state);
        let mut runs = self.runs.borrow_mut();
        let running = runs
            .iter()
            .filter(|(k, r)| k != &key && r.program.is_some())
            .count();
        let run = runs
            .entry(key.clone())
            .or_insert_with(|| CanvasRun::new(source, height));
        run.height = height;
        if run.source != source {
            // A new script, or a new first state: a fresh start, and a Run for the old one
            // doesn't carry over.
            let started = run.started && run.program.is_none();
            run.restart(source, height, started);
        }
        if run.program.is_none() {
            if running >= MAX_SCRIPTED_CANVASES {
                return Err(format!(
                    "This note already has {MAX_SCRIPTED_CANVASES} interactive drawings running, so this one doesn't start."
                ));
            }
            run.program = Some(Program::start(script, state, Limits::default()));
        }
        let size = [run.width.unwrap_or(CANVAS_FIRST_WIDTH), height];
        let want = RenderKey {
            size,
            dark,
            events: run.events,
        };
        // Drawn this build: it's still on the page.
        run.built = true;
        if let Some((k, out)) = &run.rendered
            && *k == want
        {
            return out.clone().map(Some);
        }
        if let Some(e) = &run.event_error {
            return Err(e.clone());
        }
        let out = match &mut run.program {
            None => Err(SandboxError::Stopped("no script".into())),
            Some(Ok(p)) => {
                let ready = if wait {
                    p.wait_loaded().map(|()| true)
                } else {
                    p.ready()
                };
                match ready {
                    Ok(false) => return Ok(None),
                    Ok(true) => {
                        let began = Instant::now();
                        let svg = p.render(size, dark);
                        // A frame's cost is its onFrame (counted in tick) and this render;
                        // renders after input don't count.
                        if std::mem::take(&mut run.framed) {
                            run.render_cost = began.elapsed();
                        }
                        svg.map(|svg| Arc::<[u8]>::from(svg.into_bytes()))
                    }
                    Err(e) => Err(e),
                }
            }
            Some(Err(e)) => Err(e.clone()),
        };
        if let Err(e) = &out {
            if matches!(e, SandboxError::Loading) {
                return Ok(None);
            }
            let stopped = run
                .program
                .as_ref()
                .and_then(|p| p.as_ref().ok())
                .and_then(|p| p.broken());
            if trips(e) || stopped.is_some_and(trips) {
                self.note.borrow_mut().tripped = true;
            }
        }
        let out = out.map_err(|e| e.to_string());
        run.rendered = Some((want, out.clone()));
        out.map(Some)
    }

    /// Makes sure a canvas without a running script has a run, so its width is kept.
    pub(crate) fn touch(&self, key: &InstanceKey) {
        self.runs
            .borrow_mut()
            .entry(key.clone())
            .or_insert_with(|| CanvasRun::new(0, 0.0))
            .built = true;
    }

    /// The user pressed Run on a paused canvas showing `script` with `state`.
    pub(crate) fn start(&self, key: &InstanceKey, script: &str, state: Option<&Value>) {
        let source = source_hash(script, state);
        let mut runs = self.runs.borrow_mut();
        let run = runs
            .entry(key.clone())
            .or_insert_with(|| CanvasRun::new(source, 0.0));
        if run.source != source {
            let height = run.height;
            run.restart(source, height, false);
        }
        run.started = true;
    }

    /// What the canvas shows and how wide it is, to go on showing after a change.
    pub(crate) fn drawn(&self, key: &InstanceKey) -> Drawn {
        let svg = self.last_svg(key);
        let runs = self.runs.borrow();
        let run = runs.get(key);
        Drawn {
            width: run.and_then(|r| r.width),
            visible: run.is_some_and(|r| r.visible),
            image: run.and_then(|r| Some((r.pixels.clone(), r.drawn?))),
            stalled: run.and_then(|r| r.stalled.clone()),
            svg,
        }
    }

    /// Starts the canvas's script again after a change that left it word for word as it was.
    /// An animation stopped for being slow stays stopped, for the reason `stalled`.
    pub(crate) fn go_on(
        &self,
        key: &InstanceKey,
        script: &str,
        state: Option<&Value>,
        stalled: Option<String>,
    ) {
        self.start(key, script, state);
        if let Some(run) = self.runs.borrow_mut().get_mut(key) {
            run.stalled = stalled;
        }
    }

    /// As if the canvas's animation had been stopped for being slow.
    #[cfg(test)]
    pub(crate) fn stall(&self, key: &InstanceKey) {
        if let Some(run) = self.runs.borrow_mut().get_mut(key) {
            run.stalled = Some("slow".into());
        }
    }

    /// Ends the canvas's script, if one runs, so its state no longer counts. `drawn` stays on
    /// show.
    pub(crate) fn stop(&self, key: &InstanceKey, drawn: Drawn) {
        let mut run = CanvasRun {
            width: drawn.width,
            visible: drawn.visible,
            before: drawn.svg,
            ..CanvasRun::new(0, 0.0)
        };
        if let Some((pixels, hash)) = drawn.image {
            run.pixels = pixels;
            run.drawn = Some(hash);
        }
        self.runs.borrow_mut().insert(key.clone(), run);
    }

    /// The last drawing the script made, for a kept card.
    pub(crate) fn last_svg(&self, key: &InstanceKey) -> Option<String> {
        let runs = self.runs.borrow();
        let run = runs.get(key)?;
        match &run.rendered {
            Some((_, Ok(svg))) => String::from_utf8(svg.to_vec()).ok(),
            _ => run.before.clone(),
        }
    }

    /// Hands `event` to the canvas's script. Returns what it sent to its agent, if anything,
    /// and whether its state changed.
    fn event(&self, key: &InstanceKey, event: &CanvasEvent) -> (Option<mm_sandbox::Sent>, bool) {
        let mut runs = self.runs.borrow_mut();
        let Some(run) = runs.get_mut(key) else {
            return (None, false);
        };
        match event {
            CanvasEvent::Down { .. } => run.pressing = true,
            CanvasEvent::Up { .. } | CanvasEvent::Leave => run.pressing = false,
            _ => {}
        }
        // Moves come faster than a frame; a script gets at most one each MOVE_GAP.
        let now = Instant::now();
        if matches!(event, CanvasEvent::Move { .. }) {
            if run
                .last_move
                .is_some_and(|t| now.duration_since(t) < MOVE_GAP)
            {
                return (None, false);
            }
            run.last_move = Some(now);
        }
        let size = [run.width.unwrap_or(CANVAS_FIRST_WIDTH), run.height];
        let Some(Ok(program)) = run.program.as_mut() else {
            return (None, false);
        };
        // Any input may set a resting animation going again, from a fresh frame.
        if std::mem::take(&mut run.resting) {
            run.last_frame = None;
        }
        let before = program.state().clone();
        let out = program.event(event, size);
        let changed = *program.state() != before;
        match out {
            Ok(sent) => {
                // A new press or key that works clears the error; the release or moves after
                // a failed press don't, so the user gets to read it.
                let cleared = matches!(event, CanvasEvent::Down { .. } | CanvasEvent::Key { .. })
                    && run.event_error.take().is_some();
                if changed || cleared {
                    run.events += 1;
                }
                let sent = sent.filter(|_| {
                    run.last_send
                        .is_none_or(|t| now.duration_since(t) >= MIN_SEND_GAP)
                });
                if sent.is_some() {
                    run.last_send = Some(now);
                }
                (sent, changed || cleared)
            }
            // Still loading: the event is dropped.
            Err(SandboxError::Loading) => (None, false),
            Err(e) => {
                if trips(&e) {
                    self.note.borrow_mut().tripped = true;
                }
                run.event_error = Some(e.to_string());
                run.events += 1;
                (None, true)
            }
        }
    }

    pub(crate) fn pressing(&self, key: &InstanceKey) -> bool {
        self.runs.borrow().get(key).is_some_and(|r| r.pressing)
    }

    /// Records why the last draw couldn't show the drawing (`None` when it could).
    pub(crate) fn set_drawn_error(&self, key: &InstanceKey, error: Option<String>) {
        if let Some(run) = self.runs.borrow_mut().get_mut(key) {
            run.drawn_error = error;
        }
    }

    /// The error a canvas shows instead of its drawing, if any.
    pub(crate) fn error(&self, key: &InstanceKey) -> Option<String> {
        let runs = self.runs.borrow();
        runs.get(key)?.drawn_error.clone()
    }

    /// The script's state now, for tests and snapshots.
    pub(crate) fn state(&self, key: &InstanceKey) -> Option<Value> {
        let runs = self.runs.borrow();
        runs.get(key)?
            .program
            .as_ref()?
            .as_ref()
            .ok()
            .map(|p| p.state().clone())
    }
}

/// Where a canvas sits, so a handler can find its surface again.
#[derive(Clone)]
pub(crate) struct CanvasPlace {
    pub surface_id: String,
    pub component_id: String,
    pub key: InstanceKey,
}

/// Runs `event` on the canvas at `place` and queues what its script sent.
pub(crate) fn dispatch(ui: &mut UiState, place: &CanvasPlace, event: CanvasEvent) {
    let (sent, changed) = ui.canvases.event(&place.key, &event);
    // Only a real change counts, so a hover that changes nothing doesn't save the note.
    if changed || sent.is_some() {
        ui.bump();
    }
    let Some(sent) = sent else {
        return;
    };
    let Some(surface) = ui.surfaces.get(&place.surface_id) else {
        return;
    };
    let mut context = Map::new();
    context.insert("data".into(), sent.data);
    let event = UiEvent::action(
        surface,
        &place.component_id,
        sent.name,
        // A fixed phrase: the surface id is the agent's, and this is sent as the user's words.
        Some("I used the interactive drawing on your card.".to_string()),
        context,
    );
    ui.events.push(event);
}

/// A key as a script sees it, like the web's `KeyboardEvent.key`. `None` for keys the canvas
/// leaves to the app (Escape and Tab move focus, shortcuts stay shortcuts).
pub(crate) fn key_event(k: &KeyEvent) -> Option<CanvasEvent> {
    let name = match &k.key {
        Key::Text(t) if !k.mods.cmd && !k.mods.ctrl => t.clone(),
        Key::Enter => "Enter".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Left => "ArrowLeft".into(),
        Key::Right => "ArrowRight".into(),
        Key::Up => "ArrowUp".into(),
        Key::Down => "ArrowDown".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        _ => return None,
    };
    if name.chars().count() > 16 {
        return None;
    }
    Some(CanvasEvent::Key {
        key: name,
        shift: k.mods.shift,
        alt: k.mods.alt,
        cmd: k.mods.cmd,
    })
}
