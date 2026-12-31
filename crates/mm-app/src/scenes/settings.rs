//! The `settings*` scenes: the list of agents, an agent's page in each state, the page that adds a
//! custom one, the iCloud section in each state, and the models and efforts an agent offered
//! (which the agent window's pickers show too). None of them starts an agent.

use mm_settings::presets::{AGY_ID, CODEX_ID};
use rune::TextEdit;

use crate::State;
use crate::ask::permissions::CLAUDE_CODE;
use crate::ask::{Grant, SignInOption};
use crate::settings::{Found, SignIn, Step, checked, draft_checked};

/// Settings with Claude Code (the default, always allowed to read and to edit in the notes
/// folder) and Gemini CLI.
pub(crate) fn settings_open(s: &mut State) {
    use mm_settings::Agent;
    // Never the user's own permissions.json: these rules are for the picture only.
    s.asks.rules = crate::ask::Permissions::in_memory();
    // Settings open over a note.
    super::note(s, super::asks::NOTE);
    let rules = &mut s.asks.rules;
    let _ = rules.allow_always(CLAUDE_CODE, &Grant::Kind("read".into()));
    let _ = rules.allow_always(CLAUDE_CODE, &Grant::EditIn("/Users/me/mindmirror".into()));
    s.prefs
        .file
        .settings
        .agents
        .push(Agent::new("gemini-cli", "Gemini CLI", "gemini").args(["--experimental-acp"]));
    s.open_settings();
}

/// Claude Code ready, Codex waiting for a sign-in and Gemini CLI ready, as their last checks left
/// them. Nothing is started.
pub(super) fn settings_checked(s: &mut State) {
    with_models(s);
    settings_open(s);
    if let Some(p) = mm_settings::preset(CODEX_ID) {
        s.prefs.file.settings.agents.insert(1, p.agent());
    }
    let ready = || Found::Ready {
        name: None,
        options: Vec::new(),
        answered: None,
    };
    let way = |id: &str, name: &str| SignInOption {
        id: id.into(),
        name: name.into(),
    };
    checked(s, CLAUDE_CODE, ready());
    checked(s, "gemini-cli", ready());
    let sign_in = SignIn {
        methods: vec![
            way("chatgpt", "Log in with ChatGPT"),
            way("api-key", "Use CODEX_API_KEY"),
        ],
        ..SignIn::default()
    };
    checked(s, CODEX_ID, Found::SignIn(sign_in));
}

/// Settings with no agent at all: only what can be added.
pub(super) fn no_agents(s: &mut State) {
    super::note(s, super::asks::NOTE);
    s.prefs.file.settings.agents.clear();
    s.open_settings();
}

/// Claude Code's page after a test it passed, with a model, an effort and two rules.
pub(super) fn ready(s: &mut State) {
    settings_checked(s);
    checked(s, CLAUDE_CODE, answered(None));
    s.show_agent(CLAUDE_CODE);
}

fn answered(name: Option<&str>) -> Found {
    Found::Ready {
        name: name.map(str::to_owned),
        options: Vec::new(),
        answered: Some(std::time::Duration::from_millis(1840)),
    }
}

/// Claude Code's page after a test that found no usage left, with what it said.
pub(super) fn out_of_usage(s: &mut State) {
    settings_checked(s);
    s.show_agent(CLAUDE_CODE);
    let found = Found::Failed {
        step: Step::Usage,
        what: "It has no usage left, so it can't answer now.".into(),
        log: Some("You've hit your limit · resets 3pm".into()),
    };
    checked(s, CLAUDE_CODE, found);
    s.prefs.said = true;
}

/// The page of an agent the user added that people know: its logo, or an emoji over it.
pub(super) fn own_agent(s: &mut State) {
    settings_checked(s);
    s.show_agent("gemini-cli");
}

/// Gemini CLI's page with its start command being edited and Remove asking once more.
pub(super) fn editing(s: &mut State) {
    settings_checked(s);
    s.show_agent("gemini-cli");
    s.prefs.fields.env = vec![(TextEdit::new("DEBUG"), TextEdit::new("1"))];
    s.prefs.editing = true;
    s.prefs.removing = true;
}

/// Codex's page, with its ways to sign in.
pub(super) fn sign_in(s: &mut State) {
    settings_checked(s);
    s.show_agent(CODEX_ID);
}

/// Agy just added on a computer that doesn't have it.
pub(super) fn missing(s: &mut State) {
    settings_checked(s);
    s.add_ready_made(AGY_ID);
    let program = "agy".into();
    checked(s, AGY_ID, Found::Missing { program });
}

/// An agent that stops as soon as it starts.
pub(super) fn failed(s: &mut State) {
    settings_checked(s);
    s.show_agent("gemini-cli");
    s.prefs.fields.name = TextEdit::new("My Agent");
    s.prefs.fields.command = TextEdit::new("my-agent --apc");
    s.prefs.commit();
    checked(s, "gemini-cli", didnt_start());
    s.prefs.said = true;
}

fn didnt_start() -> Found {
    Found::Failed {
        step: Step::Start,
        what: "It closed with code 1.".into(),
        log: Some("error: unknown option '--apc'\nRun my-agent --help to see every option.".into()),
    }
}

/// The page of an agent people know, added with only its program: what's missing, and the fix.
pub(super) fn unfinished(s: &mut State) {
    settings_checked(s);
    let cursor = mm_settings::Agent::new("cursor", "Cursor", "cursor-agent");
    s.prefs.file.settings.agents.push(cursor);
    s.show_agent("cursor");
}

/// The page that adds a custom agent, with only the name of one people know typed in.
pub(super) fn custom_known(s: &mut State) {
    custom(s);
    s.prefs.draft.command = TextEdit::new("cursor");
}

/// The page that adds a custom agent, empty.
pub(super) fn custom(s: &mut State) {
    settings_open(s);
    s.prefs.adding = true;
}

/// The same with a start command being tested: it was asked, and hasn't answered yet.
pub(super) fn custom_testing(s: &mut State) {
    custom(s);
    s.prefs.draft.command = TextEdit::new("my-agent --acp");
    draft_checked(s, Found::Asking);
}

/// The same once it answered, with the name the agent gave.
pub(super) fn custom_ready(s: &mut State) {
    custom(s);
    s.prefs.draft.command = TextEdit::new("my-agent --acp");
    s.prefs.draft.name = TextEdit::new("My Agent");
    draft_checked(s, answered(Some("My Agent")));
}

/// The same with a mistake in the start command.
pub(super) fn custom_failed(s: &mut State) {
    custom(s);
    s.prefs.draft.command = TextEdit::new("my-agent --apc");
    draft_checked(s, didnt_start());
}

/// What the iCloud scenes show.
pub(super) enum Icloud {
    /// iCloud Drive is on and the notes are only on this Mac.
    Ready,
    /// The notes folder is in iCloud Drive, after a sync.
    Synced,
    /// This Mac isn't signed in to iCloud.
    SignedOut,
}

/// Settings with the iCloud section in a given state. The scenes never check the Mac they run on.
pub(super) fn icloud(s: &mut State, dark: bool, state: Icloud) {
    crate::in_memory(s);
    s.dark = Some(dark);
    settings_open(s);
    let home = std::path::PathBuf::from("/Users/me");
    s.prefs.home = Some(home.clone());
    let drive = mm_icloud::drive_folder(&home);
    s.prefs.icloud = match state {
        Icloud::SignedOut => mm_icloud::Status::SignedOut,
        _ => mm_icloud::Status::Ready(drive.clone()),
    };
    if let Icloud::Synced = state {
        let notes = mm_icloud::notes_folder(&drive);
        s.prefs.file.settings.notes_folder = Some(notes.clone());
        s.prefs.root = Some(notes);
        s.prefs.icloud_note = Some(
            "Your notes are in iCloud Drive now: 12 copied. ~/mindmirror is still there as it was."
                .into(),
        );
    }
}

/// Claude Code offered three models and four efforts the last time it ran, and Opus is chosen.
pub(super) fn with_models(s: &mut State) {
    use mm_settings::Offer;
    if let Some(a) = s.prefs.file.settings.agent_mut(CLAUDE_CODE) {
        a.offered.models = vec![
            Offer::new("default", "Default (recommended)"),
            Offer::new("opus", "Opus"),
            Offer::new("haiku", "Haiku"),
        ];
        a.offered.efforts = ["low", "medium", "high", "max"]
            .iter()
            .map(|e| Offer::new(*e, crate::agent_picker::capitalized(e)))
            .collect();
        a.model = Some("opus".into());
        a.effort = Some("high".into());
    }
    s.apply_picks();
}

/// Claude Code offered models and efforts the last time it ran, and nothing is chosen yet: the
/// window's buttons say Default, Default and Full access.
pub(super) fn with_default_picks(s: &mut State) {
    with_models(s);
    if let Some(a) = s.prefs.file.settings.agent_mut(CLAUDE_CODE) {
        a.model = None;
        a.effort = None;
    }
    s.apply_picks();
}

/// The longest values the picker shows: a model with a long name, Extra high and Supervised.
pub(super) fn with_long_picks(s: &mut State) {
    use mm_settings::{Access, Offer};
    with_models(s);
    if let Some(a) = s.prefs.file.settings.agent_mut(CLAUDE_CODE) {
        a.offered.models.push(Offer::new(
            "opus-1m",
            "Opus 4.5 with a 1M token context window (beta)",
        ));
        a.offered.efforts.push(Offer::new("xhigh", "Extra high"));
        a.model = Some("opus-1m".into());
        a.effort = Some("xhigh".into());
        a.access = Access::Supervised;
    }
    s.apply_picks();
}

/// The chosen model has a long name with no space in it.
pub(super) fn with_unbroken_model(s: &mut State) {
    use mm_settings::Offer;
    if let Some(a) = s.prefs.file.settings.agent_mut(CLAUDE_CODE) {
        a.offered.models.push(Offer::new(
            "unbroken",
            "Opus-4.5-with-a-1M-token-context-window-for-very-long-sessions-in-big-repositories",
        ));
        a.model = Some("unbroken".into());
    }
    s.apply_picks();
}
