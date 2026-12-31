//! Zooming the note page, as Apple Notes does: pinch on the trackpad, or View › Zoom In (⌘+),
//! Zoom Out (⌘−) and Actual Size (⌘0). The page's text, answer blocks, cards and images grow
//! and reflow to the page's width; the sidebar, the bar and the margin's width stay as they are.
//!
//! One level for the whole window, so every note opens at it (Notes keeps its zoom when you move
//! between notes). It isn't saved: a new launch starts at actual size.

use rune::{GesturePhase, MagnifyEvent};

/// The smallest and largest zoom: half and three times the size (rune-kit's text scale range).
pub const MIN: f32 = 0.5;
pub const MAX: f32 = 3.0;

/// ⌘+ and ⌘− step through these, as Safari's page zoom does.
pub const STEPS: [f32; 13] = [
    0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];

/// A pinch that lets go this close to actual size lands on it.
const SNAP: f32 = 0.04;

/// While a pinch is moving the shown level moves in hundredths, so text isn't laid out and
/// rasterized again for every tiny change of the fingers.
const PER_UNIT: f32 = 100.0;

/// The page's zoom: 1 is actual size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// What the page is drawn at.
    level: f32,
    /// During a pinch: the exact level the fingers have reached, before rounding.
    raw: Option<f32>,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom {
            level: 1.0,
            raw: None,
        }
    }
}

impl Zoom {
    /// The level the page is drawn at.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// A trackpad pinch (or Ctrl+wheel): scale by `1 + delta`. Returns whether the level changed.
    /// Rune sends `delta` 0 on the gesture's start and end.
    pub fn pinch(&mut self, ev: &MagnifyEvent) -> bool {
        let before = self.level;
        let factor = 1.0 + ev.delta;
        let mut raw = self.raw.unwrap_or(self.level);
        if factor.is_finite() && factor > 0.0 {
            raw = (raw * factor).clamp(MIN, MAX);
        }
        if ev.phase == GesturePhase::Ended || ev.wheel {
            // Letting go: the level stays where the fingers left it, or lands on actual size
            // when it's close. A wheel notch has no end, so each one lands at once.
            self.raw = None;
            self.level = settle(raw);
        } else {
            self.raw = Some(raw);
            self.level = round(raw);
        }
        self.level != before
    }

    /// ⌘+: the next step up. Returns whether the level changed.
    pub fn zoom_in(&mut self) -> bool {
        let next = STEPS.iter().copied().find(|&s| s > self.level + 1e-3);
        self.set(next.unwrap_or(MAX))
    }

    /// ⌘−: the next step down. Returns whether the level changed.
    pub fn zoom_out(&mut self) -> bool {
        let next = STEPS.iter().rev().copied().find(|&s| s < self.level - 1e-3);
        self.set(next.unwrap_or(MIN))
    }

    /// ⌘0: actual size. Returns whether the level changed.
    pub fn actual_size(&mut self) -> bool {
        self.set(1.0)
    }

    fn set(&mut self, level: f32) -> bool {
        self.raw = None;
        let before = self.level;
        self.level = level.clamp(MIN, MAX);
        self.level != before
    }
}

/// `raw` rounded to a hundredth.
fn round(raw: f32) -> f32 {
    ((raw * PER_UNIT).round() / PER_UNIT).clamp(MIN, MAX)
}

/// Where a pinch rests: actual size when it's within [`SNAP`] of it, else `raw` rounded.
fn settle(raw: f32) -> f32 {
    if (raw - 1.0).abs() <= SNAP {
        1.0
    } else {
        round(raw)
    }
}

/// Which zoom command a key is: ⌘= or ⌘+ zooms in, ⌘− out, ⌘0 back to actual size (Ctrl off
/// macOS). Shift is allowed, since + is ⇧= on most keyboards; Option and (on a Mac) Control
/// make it another chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    In,
    Out,
    Actual,
}

pub fn command(ev: &rune::KeyEvent, mac: bool) -> Option<Command> {
    let m = ev.mods;
    if m.alt || (mac && m.ctrl) {
        return None;
    }
    let primary = if mac { m.cmd } else { m.ctrl };
    if !primary {
        return None;
    }
    let rune::Key::Command(c) = ev.key else {
        return None;
    };
    match c {
        '=' | '+' => Some(Command::In),
        '-' | '_' | '−' => Some(Command::Out),
        '0' | ')' => Some(Command::Actual),
        _ => None,
    }
}

impl Zoom {
    /// Runs `cmd`. Returns whether the level changed.
    pub fn run(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::In => self.zoom_in(),
            Command::Out => self.zoom_out(),
            Command::Actual => self.actual_size(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Key, KeyEvent, Mods};

    fn pinch(delta: f32, phase: GesturePhase) -> MagnifyEvent {
        MagnifyEvent::new(delta).phase(phase)
    }

    fn gesture(z: &mut Zoom, deltas: &[f32]) {
        z.pinch(&pinch(0.0, GesturePhase::Began));
        for &d in deltas {
            z.pinch(&pinch(d, GesturePhase::Moved));
        }
        z.pinch(&pinch(0.0, GesturePhase::Ended));
    }

    #[test]
    fn starts_at_actual_size() {
        let z = Zoom::default();
        assert_eq!(z.level(), 1.0);
    }

    #[test]
    fn pinching_out_zooms_in_and_in_zooms_out() {
        let mut z = Zoom::default();
        gesture(&mut z, &[0.1, 0.1, 0.1]);
        assert!((z.level() - 1.33).abs() < 0.006, "{}", z.level());
        let mut z = Zoom::default();
        gesture(&mut z, &[-0.1, -0.1]);
        assert!((z.level() - 0.81).abs() < 0.006, "{}", z.level());
    }

    #[test]
    fn the_level_follows_the_fingers_while_pinching() {
        let mut z = Zoom::default();
        z.pinch(&pinch(0.0, GesturePhase::Began));
        assert!(z.pinch(&pinch(0.2, GesturePhase::Moved)));
        assert_eq!(z.level(), 1.2);
        // Tiny moves add up rather than being rounded away.
        for _ in 0..10 {
            z.pinch(&pinch(0.002, GesturePhase::Moved));
        }
        assert_eq!(z.level(), 1.22);
    }

    #[test]
    fn letting_go_near_actual_size_lands_on_it() {
        let mut z = Zoom::default();
        gesture(&mut z, &[0.03]);
        assert_eq!(z.level(), 1.0);
        gesture(&mut z, &[0.3]);
        assert_eq!(z.level(), 1.3);
        gesture(&mut z, &[-0.22]);
        // 1.3 × 0.78 = 1.014: close enough to snap.
        assert_eq!(z.level(), 1.0);
    }

    #[test]
    fn a_pinch_stops_at_the_limits() {
        let mut z = Zoom::default();
        gesture(&mut z, &[5.0, 5.0, 5.0]);
        assert_eq!(z.level(), MAX);
        // Pinching back in starts from the limit, not from where the fingers overshot.
        gesture(&mut z, &[-0.5]);
        assert_eq!(z.level(), 1.5);
        gesture(&mut z, &[-0.9, -0.9, -0.9]);
        assert_eq!(z.level(), MIN);
    }

    #[test]
    fn garbage_deltas_change_nothing() {
        let mut z = Zoom::default();
        for d in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, -3.0] {
            z.pinch(&pinch(d, GesturePhase::Moved));
        }
        z.pinch(&pinch(0.0, GesturePhase::Ended));
        assert_eq!(z.level(), 1.0);
    }

    #[test]
    fn a_cancelled_pinch_keeps_where_it_got_to() {
        let mut z = Zoom::default();
        z.pinch(&pinch(0.0, GesturePhase::Began));
        z.pinch(&pinch(0.5, GesturePhase::Moved));
        let mut end = pinch(0.0, GesturePhase::Ended);
        end.cancelled = true;
        z.pinch(&end);
        assert_eq!(z.level(), 1.5);
    }

    #[test]
    fn a_wheel_notch_zooms_at_once() {
        let mut z = Zoom::default();
        // Ctrl+wheel sends 1.2^ticks - 1 with no begin or end.
        assert!(z.pinch(&MagnifyEvent::new(0.2).wheel(true).ticks(Some(1.0))));
        assert_eq!(z.level(), 1.2);
        assert!(z.pinch(&MagnifyEvent::new(1.0 / 1.2 - 1.0).wheel(true)));
        assert_eq!(z.level(), 1.0);
    }

    #[test]
    fn keys_step_through_the_levels() {
        let mut z = Zoom::default();
        assert!(z.zoom_in());
        assert_eq!(z.level(), 1.1);
        z.zoom_in();
        assert_eq!(z.level(), 1.25);
        assert!(z.zoom_out());
        z.zoom_out();
        z.zoom_out();
        assert_eq!(z.level(), 0.9);
        assert!(z.actual_size());
        assert!(!z.actual_size());
        assert_eq!(z.level(), 1.0);
    }

    #[test]
    fn keys_from_between_steps_go_to_the_next_one() {
        let mut z = Zoom::default();
        gesture(&mut z, &[0.3]);
        assert_eq!(z.level(), 1.3);
        z.zoom_in();
        assert_eq!(z.level(), 1.5);
        gesture(&mut z, &[-0.2]);
        assert_eq!(z.level(), 1.2);
        z.zoom_out();
        assert_eq!(z.level(), 1.1);
    }

    #[test]
    fn keys_stop_at_the_ends() {
        let mut z = Zoom::default();
        for _ in 0..20 {
            z.zoom_in();
        }
        assert_eq!(z.level(), MAX);
        assert!(!z.zoom_in());
        for _ in 0..20 {
            z.zoom_out();
        }
        assert_eq!(z.level(), MIN);
        assert!(!z.zoom_out());
    }

    fn key(c: char, mods: Mods) -> KeyEvent {
        KeyEvent {
            key: Key::Command(c),
            mods,
        }
    }

    #[test]
    fn the_zoom_keys_on_a_mac_and_elsewhere() {
        let cmd = Mods {
            cmd: true,
            ..Mods::default()
        };
        let cmd_shift = Mods { shift: true, ..cmd };
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(command(&key('=', cmd), true), Some(Command::In));
        assert_eq!(command(&key('+', cmd_shift), true), Some(Command::In));
        assert_eq!(command(&key('-', cmd), true), Some(Command::Out));
        assert_eq!(command(&key('0', cmd), true), Some(Command::Actual));
        // Off a Mac, Ctrl is the primary key.
        assert_eq!(command(&key('=', ctrl), false), Some(Command::In));
        assert_eq!(command(&key('0', ctrl), false), Some(Command::Actual));
        assert_eq!(command(&key('0', ctrl), true), None);
        // Other chords and other keys aren't zoom.
        let cmd_alt = Mods { alt: true, ..cmd };
        assert_eq!(command(&key('=', cmd_alt), true), None);
        let ctrl_cmd = Mods { ctrl: true, ..cmd };
        assert_eq!(command(&key('-', ctrl_cmd), true), None);
        assert_eq!(command(&key('9', cmd), true), None);
        assert_eq!(command(&key('=', Mods::default()), true), None);
    }
}
