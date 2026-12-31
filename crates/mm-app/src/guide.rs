//! The first note: on a new install the window opens on a short setup guide instead of an empty
//! page.
//!
//! It's an ordinary note. It's written once, on the first launch (there's no settings file yet),
//! into a notes folder mindmirror has never opened and that holds no notes ([`State::add_guide`]).
//! So nobody who has notes gets it, and a deleted one never comes back. A second Mac has a guide
//! of its own until it joins a notes folder in iCloud Drive that's already in use: a guide nobody
//! changed stays behind then ([`is_guide`]).
//!
//! Its links are pills that do what they say when they're pressed ([`Opens`]): "Open Settings" and
//! "Copy the prompt", which have a `mindmirror:` address like a mention's ([`crate::mention`]),
//! and the two web pages where people get an agent. The [`prompt`] has an agent add itself to
//! mindmirror's settings.

use std::borrow::Cow;
use std::path::Path;

use crate::desktop::words;
use crate::editor::media;
use crate::notes::Notes;
use crate::{Disk, State};

/// The guide's Markdown, exactly as the editor writes it, so opening it changes nothing. As a Mac
/// has it: [`text`] is this computer's.
pub const TEXT: &str = include_str!("guide.md");

/// The guide with this computer's keys.
pub fn text() -> Cow<'static, str> {
    words(TEXT)
}

/// The guides of earlier versions, whose copies may still be in a notes folder. When `guide.md`
/// changes after a release, the released text goes here.
const EARLIER: &[&str] = &[];

/// The line that's ready to ask. The caret starts at its end, so ⌘Return asks it.
const READY: &str = "What can I cook with eggs, rice and spinach?";

/// Whether a note's file holds a guide as mindmirror wrote it.
pub fn is_guide(file: &[u8]) -> bool {
    file == text().as_bytes()
        || file == TEXT.as_bytes()
        || EARLIER.iter().any(|t| file == t.as_bytes())
}

impl State {
    /// Writes the guide into the notes folder that just opened and opens it, when the folder has
    /// no notes: neither read, nor left out as unreadable (`problems`), nor still in iCloud, nor
    /// typed earlier and recovered. A guide that can't be written leaves the empty note.
    pub(crate) fn add_guide(&mut self, problems: &[String]) -> bool {
        let Disk::Open(lib) = &mut self.disk else {
            return false;
        };
        if !problems.is_empty()
            || lib.not_downloaded() > 0
            || self.notes.iter().any(|n| n.file.is_some())
        {
            return false;
        }
        let mut notes = Notes::from_markdown(&[&text()]);
        let title = notes.open().title();
        let file = match lib.create_in(None, &title, &text()) {
            Ok(file) => file,
            Err(e) => {
                eprintln!("mindmirror: can't write the setup guide: {e}");
                return false;
            }
        };
        lib.track(&file, notes.open().markdown(), &title);
        notes.open_mut().edited = Some(self.file_time(&file));
        notes.open_mut().file = Some(file);
        ready(&mut notes);
        self.notes = notes;
        true
    }
}

/// Puts the caret at the end of the line that's ready to ask, with the note taking the keys.
pub fn ready(notes: &mut Notes) {
    let doc = &mut notes.open_mut().editor.doc;
    if let Some(at) = doc.text.find(READY) {
        doc.set_caret(at + READY.len());
        doc.focused = true;
    }
}

// ---------------------------------------------------------------------------------------------
// The prompt an agent sets itself up with
// ---------------------------------------------------------------------------------------------

/// What the guide's "Copy the prompt" copies: how the agent it's pasted to adds itself to the
/// settings file at `settings`, as Settings would, and changes nothing else. mindmirror picks the
/// change up while it's open (see [`State::pick_up_settings`]).
pub fn prompt(settings: &str) -> String {
    let known: String = mm_settings::PRESETS
        .iter()
        .filter_map(|p| serde_json::to_string(&p.agent()).ok())
        .map(|entry| entry + "\n")
        .collect();
    words(include_str!("guide_prompt.md"))
        .replace("{settings}", settings)
        .replace("{agents}", known.trim_end())
}

impl State {
    /// The prompt for this Mac. The settings file is written first if there's none yet, so the
    /// agent has one to add itself to.
    pub(crate) fn agent_prompt(&mut self) -> String {
        self.save_settings();
        let path = self.prefs.file.path().map(Path::to_owned);
        let path = path.or_else(mm_settings::default_path).unwrap_or_default();
        prompt(&path.display().to_string())
    }
}

// ---------------------------------------------------------------------------------------------
// The guide's links
// ---------------------------------------------------------------------------------------------

/// The address that opens settings.
const SETTINGS: &str = "mindmirror:settings";
/// The address that copies the prompt for an agent (see [`prompt`]).
const PROMPT: &str = "mindmirror:copy-prompt";
/// The web pages the guide sends people to. Only links to these are pills that open: any other
/// web link in a note stays text.
const PAGES: [&str; 2] = [
    "https://claude.com/claude-code",
    "https://developers.openai.com/codex/cli",
];

/// What starts the id of a pill for one of the guide's links; its address follows.
const PREFIX: &str = "open:";

/// What pressing one of the guide's links opens or does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Settings,
    Prompt,
    Page(&'static str),
}

fn opens(dest: &str) -> Option<Opens> {
    match dest {
        SETTINGS => Some(Opens::Settings),
        PROMPT => Some(Opens::Prompt),
        _ => PAGES.into_iter().find(|p| *p == dest).map(Opens::Page),
    }
}

/// What the pill `id` opens, when it's one of the guide's links.
pub fn opened_by(id: &str) -> Option<Opens> {
    opens(id.strip_prefix(PREFIX)?)
}

/// The pill (id and label) for a link read from Markdown, when it's one of the guide's. `written`
/// is the link as the note has it. A pill keeps only its label and address, so a link written any
/// other way than [`to_markdown`] does (with a title, or its address in `<…>`) stays text, and
/// saving the note doesn't change it.
pub fn from_link(link: &media::Link, written: &[char]) -> Option<(String, String)> {
    if link.image || link.label.is_empty() || link.label.trim() != link.label {
        return None;
    }
    opens(&link.dest)?;
    let id = format!("{PREFIX}{}", link.dest);
    let same = to_markdown(&id, &link.label)?
        .chars()
        .eq(written.iter().copied());
    same.then(|| (id, link.label.clone()))
}

/// The Markdown of a pill for one of the guide's links (`None` for any other pill).
pub fn to_markdown(id: &str, label: &str) -> Option<String> {
    opened_by(id)?;
    let dest = id.strip_prefix(PREFIX)?;
    Some(format!("[{}]({dest})", media::escape_label(label)))
}

/// The settings and prompt links look like small buttons, a web page's like a link, both in the colour of
/// the agents' things.
pub fn pill_style(id: &str, dark: bool) -> Option<rune::PillStyle> {
    let accent = crate::ask::block::accent(dark);
    let style = rune::PillStyle::new().fg(accent);
    Some(match opened_by(id)? {
        Opens::Settings | Opens::Prompt => style.bg(accent.alpha(if dark { 0.18 } else { 0.10 })),
        // No room around it, so it sits in a sentence as text does.
        Opens::Page(_) => style.bg(rune::Color::TRANSPARENT).pad_x(0.0).margin_x(0.0),
    })
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
