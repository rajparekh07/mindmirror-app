//! Where an ask's time goes, for `MINDMIRROR_TIMING=1`.
//!
//! Each mark prints one stderr line: milliseconds since the ask was sent, the ask, and the step
//! (`mindmirror timing: +412 ms answer:3 session opened (new)`). Off unless the variable is set,
//! and then it costs a map lookup per step; nothing is written anywhere else.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MINDMIRROR_TIMING").is_some_and(|v| v != "0"))
}

fn starts() -> &'static Mutex<HashMap<String, Instant>> {
    static S: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    S.get_or_init(Mutex::default)
}

/// `ask` was sent: later marks count from now.
pub fn start(ask: &str) {
    if !on() {
        return;
    }
    let mut s = starts().lock().unwrap_or_else(PoisonError::into_inner);
    // Old asks' starts would only grow the map.
    if s.len() > 256 {
        s.clear();
    }
    s.insert(ask.to_owned(), Instant::now());
    drop(s);
    eprintln!("mindmirror timing: +0 ms {ask} sent");
}

/// One step of `ask`.
pub fn mark(ask: &str, step: &str) {
    if !on() {
        return;
    }
    let since = starts()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(ask)
        .map(|t| t.elapsed().as_millis());
    match since {
        Some(ms) => eprintln!("mindmirror timing: +{ms} ms {ask} {step}"),
        None => eprintln!("mindmirror timing: {ask} {step}"),
    }
}

/// `ask` ended: forget when it started.
pub fn end(ask: &str, step: &str) {
    mark(ask, step);
    if on() {
        starts()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(ask);
    }
}
