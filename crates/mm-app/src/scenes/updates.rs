//! The `update*` and `settings-updates*` scenes: the line about a newer version, under the notes
//! list and under the page, and Settings' Updates section. Nothing is looked up or downloaded.

use mm_update::{Offer, Version};

use super::settings::settings_open;
use crate::State;
use crate::updates::Stage;

/// A version of the pictures' own, so they stay the same when the app's goes up.
const HERE: Version = Version([1, 0, 0]);

fn next() -> Offer {
    Offer {
        version: Version([1, 1, 0]),
        size: 20_000_000,
    }
}

/// A newer version is out.
pub(super) fn found(s: &mut State) {
    crate::with_notes(s);
    s.updates.stage = Stage::Found(next());
}

/// The same with the notes list hidden.
pub(super) fn found_hidden(s: &mut State) {
    found(s);
    s.sidebar = false;
}

/// Downloading it.
pub(super) fn getting(s: &mut State) {
    found(s);
    let here = 8_400_000;
    s.updates.stage = Stage::Getting {
        offer: next(),
        here,
    };
}

/// It's ready, and waits for an agent to finish.
pub(super) fn waiting(s: &mut State) {
    found(s);
    s.updates.stage = Stage::Waiting(next());
    s.updates.waits_for_an_agent();
}

/// Settings' Updates section, after Check Now found nothing newer.
pub(super) fn in_settings(s: &mut State) {
    settings_open(s);
    s.updates.shown_in_settings(HERE);
    s.updates.stage = Stage::Newest;
}
