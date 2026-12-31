//! What the window shows about updates: one quiet line, and the Updates section of settings.
//!
//! The line sits under the notes list, or across the bottom while the list is hidden or settings
//! are open. It never covers anything and never takes the keys. It says one thing, with the button
//! that goes with it, and a cross takes it away.

use mm_update::{Blocked, DOWNLOAD_PAGE, Error, Offer};
use rune::color::oklch;
use rune::{Color, El, TextStyle, Tx, col, el, icon, row, text};

use super::{Stage, Updates, Wait};
use crate::State;
use crate::ask::block::CROSS_ICON;
use crate::shell::Chrome;

const TEXT: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const BUTTON: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0);

/// Where the line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Under the notes list: as wide as the list, buttons under the words.
    List,
    /// Across the bottom of the page, all on one line.
    Bottom,
    /// The same across the bottom of the settings panel.
    Panel,
}

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Update,
    Again,
    Look,
    Cancel,
    Download,
}

impl Act {
    fn label(self) -> &'static str {
        match self {
            Act::Update => "Update",
            Act::Again | Act::Look => "Try Again",
            Act::Cancel => "Cancel",
            Act::Download => "Download",
        }
    }

    fn run(self, s: &mut State, tx: &mut Tx) {
        match self {
            Act::Update | Act::Again => s.updates.get(),
            Act::Look => s.check_for_updates(),
            Act::Cancel => s.updates.cancel(),
            Act::Download => {
                let _ = tx.open_url(DOWNLOAD_PAGE);
            }
        }
    }
}

/// What the line says, its button, and whether a cross takes it away.
pub(super) fn words(up: &Updates) -> Option<(String, Option<Act>, bool)> {
    let out = |o: &Offer| format!("mindmirror {} is out.", o.version);
    let said = match &up.stage {
        Stage::Quiet => return None,
        Stage::Looking => ("Looking for updates…".into(), None, false),
        Stage::Newest => {
            let said = format!("mindmirror {} is the newest version.", up.version());
            (said, None, true)
        }
        Stage::NeedsMacos { version, macos } => {
            let said = format!("mindmirror {version} is out. It needs macOS {macos} or later.");
            (said, None, true)
        }
        Stage::Found(offer) => match up.blocked {
            None => (out(offer), Some(Act::Update), true),
            Some(why) => (
                format!("{} {}", out(offer), how_to(why)),
                Some(Act::Download),
                true,
            ),
        },
        Stage::Getting { offer, here } => {
            let done = here.min(&offer.size) * 100 / offer.size.max(1);
            let said = if done < 100 {
                format!("Getting mindmirror {}: {done}%", offer.version)
            } else {
                format!("Checking mindmirror {}…", offer.version)
            };
            (said, Some(Act::Cancel), false)
        }
        Stage::Waiting(offer) => (
            waiting(offer, up.waits_for.as_ref()),
            Some(Act::Cancel),
            false,
        ),
        Stage::Installing(offer) => {
            let said = format!("Installing mindmirror {}…", offer.version);
            (said, None, false)
        }
        Stage::Installed(offer) => (waiting(offer, up.waits_for.as_ref()), None, false),
        Stage::CantLook => {
            let said = "Couldn't look for updates. Check your internet connection.";
            (said.into(), Some(Act::Look), true)
        }
        Stage::Failed(_, why) => {
            let (said, act) = failed(why);
            (said.into(), act, true)
        }
        Stage::NotOurs => {
            let said = "This mindmirror was built from its code, so it doesn't update itself.";
            (said.into(), Some(Act::Download), true)
        }
    };
    Some(said)
}

/// What to do about a copy that can't be replaced where it is.
fn how_to(why: Blocked) -> &'static str {
    match why {
        Blocked::NotInApplications => {
            "To get updates here, quit mindmirror, move it to your Applications folder and open \
             it from there."
        }
        Blocked::NoPermission => {
            "Your account can't change this copy. Ask whoever looks after this Mac to update it."
        }
    }
}

fn waiting(offer: &Offer, wait: Option<&Wait>) -> String {
    let until = match wait {
        Some(Wait::Agent) => "when the agent is done",
        Some(Wait::Answer(title)) => {
            return format!(
                "Keep or discard the answer in “{title}”, and mindmirror restarts to update."
            );
        }
        Some(Wait::Unfinished) => "when you're done with what you're typing",
        Some(Wait::Saving) => "when your notes are saved",
        Some(Wait::Typing) | None => "when you pause",
    };
    format!(
        "mindmirror {} is ready. It restarts {until}.",
        offer.version
    )
}

fn failed(why: &Error) -> (&'static str, Option<Act>) {
    match why {
        Error::Offline | Error::Cut | Error::Stopped | Error::Unreadable(_) => (
            "The update didn't download. Nothing changed.",
            Some(Act::Again),
        ),
        Error::NoRoom => (
            "There's no room for the update on this Mac. Nothing changed.",
            Some(Act::Again),
        ),
        Error::NotGenuine(_) => (
            "The download didn't pass mindmirror's checks, so it wasn't installed.",
            None,
        ),
        Error::WontRun(_) => (
            "This update doesn't run on this Mac, so it wasn't installed.",
            None,
        ),
        Error::Blocked(why) => (how_to(*why), Some(Act::Download)),
        Error::CantReplace(_) | Error::Program(_) => (
            "The update couldn't be installed. Nothing changed.",
            Some(Act::Download),
        ),
        Error::Broken(_) => (
            "The update went wrong. Download mindmirror again before you quit it.",
            Some(Act::Download),
        ),
    }
}

/// The line, when there's something to say.
pub fn line(up: &Updates, c: &Chrome, place: Place) -> Option<El> {
    let (said, act, cross) = words(up)?;
    let said = text(said)
        .key("update-text")
        .role("status")
        .font(TEXT)
        .color(c.text)
        .wrap()
        .grow(1.0)
        .min_w(0.0);
    let button = act.map(|act| {
        row()
            .key("update-go")
            .role("button")
            .label(act.label())
            .focusable(true)
            .press_on_return()
            .px(10.0)
            .py(3.0)
            .radius(6.0)
            .fill(c.page)
            .border(1.0, c.separator)
            .hover(c.hover)
            .press(c.press)
            .on_press(move |s: &mut State, tx: &mut Tx| act.run(s, tx))
            .child(text(act.label()).font(BUTTON).color(c.text))
    });
    let cross = cross.then(|| {
        el().key("update-dismiss")
            .role("button")
            .label("Dismiss")
            .help("Dismiss")
            .focusable(true)
            .press_on_return()
            .size(20.0, 20.0)
            .center()
            .radius(5.0)
            .hover(c.hover)
            .press(c.press)
            .on_press(|s: &mut State, _: &mut Tx| s.updates.dismiss())
            .child(icon(&CROSS_ICON, 10.0).color(c.secondary).a11y_hidden())
    });
    let out = match place {
        Place::List => {
            let first = row()
                .key("update-line")
                .w_full()
                .gap(6.0)
                .child(said.py(2.0))
                .children(cross);
            let under = button.map(|b| row().key("update-act").w_full().child(b));
            let words = col().gap(8.0).child(first).children(under);
            words.mx(10.0).mb(10.0).px(10.0).py(9.0).radius(8.0)
        }
        Place::Bottom | Place::Panel => row()
            .w_full()
            .px(16.0)
            .py(7.0)
            .gap(12.0)
            .center_y()
            .border_sides([1.0, 0.0, 0.0, 0.0], c.separator)
            .child(said)
            .children(button)
            .children(cross),
    };
    let out = match place {
        Place::List => out.fill(c.field),
        Place::Bottom => out.fill(c.sidebar),
        // The panel's own, with its round corners.
        Place::Panel => out,
    };
    Some(out.key("update").role("group").label("mindmirror update"))
}

/// The Updates section of settings: the switch, and this version with Check Now. Nothing in scenes
/// and tests that don't update.
pub fn section(s: &State, c: &Chrome, dark: bool) -> Option<El> {
    if !s.updates.on {
        return None;
    }
    let on = s.prefs.settings().look_for_updates;
    let label = "Look for updates automatically";
    let line = || row().w_full().px(14.0).py(10.0).gap(12.0).center_y();
    let words = |t: String| {
        text(t)
            .font(crate::settings::BODY)
            .color(c.text)
            .grow(1.0)
            .min_w(0.0)
            .wrap()
    };
    let switch = line()
        .key("update-switch")
        .role("switch")
        .label(label)
        .a11y_selected(on)
        .focusable(true)
        .press_on_return()
        .on_press(move |s: &mut State, _: &mut Tx| s.set_look_for_updates(!on))
        .child(words(label.into()).a11y_hidden())
        .child(knob(on, dark));
    let version = line()
        .key("update-version")
        .child(words(format!("mindmirror {}", s.updates.version())))
        .child(crate::settings::button(
            c,
            "update-check",
            "Check Now",
            |s, _| s.check_for_updates(),
        ));
    let caption = "mindmirror asks GitHub for the newest version when it opens and once a day. \
                   Nothing about you or your notes is sent.";
    Some(
        col()
            .key("update-section")
            .w_full()
            .gap(10.0)
            .child(crate::settings::section("Updates", caption, c))
            .child(
                crate::settings::group(c)
                    .child(switch)
                    .child(crate::settings::hairline(c))
                    .child(version),
            ),
    )
}

/// A switch as macOS draws one.
fn knob(on: bool, dark: bool) -> El {
    let track = match (on, dark) {
        (true, true) => oklch(0.62, 0.17, 255.0),
        (true, false) => oklch(0.6, 0.19, 257.0),
        (false, true) => oklch(1.0, 0.0, 0.0).alpha(0.18),
        (false, false) => oklch(0.2, 0.01, 265.0).alpha(0.16),
    };
    let dot = el().size(18.0, 18.0).radius(9.0).fill(Color::WHITE);
    let track = row().size(38.0, 22.0).radius(11.0).padding(2.0).fill(track);
    let track = if on { track.justify_end() } else { track };
    track.center_y().child(dot).a11y_hidden()
}
