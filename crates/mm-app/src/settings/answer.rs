//! The one question a test asks an agent (see [`super::check`]), and what became of it.
//!
//! The agent works in an empty folder of its own, with none of mindmirror's tools, and
//! everything it asks permission for is refused, so a test can't reach a note or its history.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mm_acp::{AcpConnection, AgentConnection, Error, Event, Events, SessionId, StopReason, Update};

use super::check::{Found, SignIn, Step, Test, ended, failed, tail};
use crate::ask::link::{self, sign_in_options};

/// What a test asks. Any finished answer passes, whatever the word.
const QUESTION: &str = "This is a connection test from mindmirror. Reply with the single word OK. \
                        Don't use any tools.";
/// How long the agent gets to answer that.
pub(super) const ANSWER_TIMEOUT: Duration = Duration::from_secs(90);
/// The most characters of an answer that are kept: more than one word is already odd.
const MOST: usize = 4000;

/// Asks `session` the question, with the model and effort picked for the agent, and waits for
/// the answer to finish. `Ok` is how long that took; `asking` is told once it's sent.
pub(super) async fn answer(
    conn: &AcpConnection,
    events: &mut Events,
    session: &SessionId,
    test: &Test,
    asking: impl FnOnce(),
) -> Result<Duration, Found> {
    const STOPPED: &str = "It started, then stopped before it answered.";
    if link::set_pick(conn, session, &test.pick).await.is_err() {
        return Err(ended(Step::Answer, STOPPED, events, None).await);
    }
    // A real ask doesn't run in such a mode either.
    if let Some(mode) = link::unasking_mode(&conn.options(session)) {
        let why = link::unasking_words(&mode, "Test");
        return Err(failed(Step::Session, why, None));
    }
    asking();
    let asked = Instant::now();
    let mut heard = Heard::default();
    let result = {
        let turn = conn.prompt(session.clone(), vec![QUESTION.into()]);
        let turn = tokio::time::timeout(test.limit, turn);
        tokio::pin!(turn);
        loop {
            tokio::select! {
                biased;
                Some(ev) = events.recv() => heard.take(ev, session),
                result = &mut turn => break result,
            }
        }
    };
    let took = asked.elapsed();
    // What it sent before the turn ended is queued by now.
    while let Ok(ev) = events.try_recv() {
        heard.take(ev, session);
    }
    match result {
        Err(_) => Err(failed(
            Step::Time,
            format!(
                "It started, but didn't finish an answer in {} seconds.",
                test.limit.as_secs()
            ),
            Some(heard.text),
        )),
        Ok(Err(Error::Closed)) => Err(ended(Step::Answer, STOPPED, events, heard.closed).await),
        Ok(Err(Error::AuthRequired(why))) => Err(signed_out(conn, &why)),
        Ok(Err(e)) => {
            let why = match e {
                Error::Agent(e) => e,
                e => e.to_string(),
            };
            Err(explained(conn, &why).unwrap_or_else(|| {
                failed(
                    Step::Answer,
                    "It started, but gave an error instead of an answer.",
                    Some(why),
                )
            }))
        }
        // Some agents say in an ordinary answer that they can't give one.
        Ok(Ok(stop)) => match explained(conn, &heard.text) {
            Some(found) => Err(found),
            None if heard.text.trim().is_empty() || stop == StopReason::Refusal => Err(failed(
                Step::Answer,
                "It started, but ended without giving an answer.",
                Some(heard.text),
            )),
            None => Ok(took),
        },
    }
}

/// What came in while waiting for the answer.
#[derive(Default)]
struct Heard {
    text: String,
    /// The agent ended, and why.
    closed: Option<String>,
}

impl Heard {
    fn take(&mut self, ev: Event, session: &SessionId) {
        match ev {
            Event::Update {
                session: of,
                update: Update::AgentText(chunk),
            } if of == *session => {
                let room = MOST.saturating_sub(self.text.chars().count());
                self.text.extend(chunk.chars().take(room));
            }
            Event::Permission(request) => request.deny(),
            Event::Write(request) => request.refuse("this is a test: nothing is written"),
            Event::Closed { error } => self.closed = error,
            _ => {}
        }
    }
}

/// The reasons worth telling apart, from the agent's own words: agents have no code for them.
fn explained(conn: &AcpConnection, said: &str) -> Option<Found> {
    if out_of_usage(said) {
        let what = "It has no usage left, so it can't answer now.";
        return Some(failed(Step::Usage, what, Some(said.to_owned())));
    }
    wants_sign_in(said).then(|| signed_out(conn, said))
}

fn signed_out(conn: &AcpConnection, said: &str) -> Found {
    Found::SignIn(SignIn {
        methods: sign_in_options(conn.info()),
        said: tail(said),
        ..SignIn::default()
    })
}

pub(super) fn out_of_usage(said: &str) -> bool {
    says(
        said,
        &[
            "usage limit",
            "hit your limit",
            "reached your limit",
            "limit reached",
            "rate limit",
            "rate_limit",
            "too many requests",
            "quota",
            "resource_exhausted",
            "out of usage",
            "out of credits",
            "no credits",
            "insufficient credits",
            "credit balance",
        ],
    )
}

pub(super) fn wants_sign_in(said: &str) -> bool {
    says(
        said,
        &[
            "/login",
            "not logged in",
            "not signed in",
            "please log in",
            "please sign in",
            "login required",
            "authentication required",
            "unauthenticated",
            "401 unauthorized",
            "invalid api key",
        ],
    )
}

fn says(said: &str, any: &[&str]) -> bool {
    let said = said.to_lowercase();
    any.iter().any(|words| said.contains(words))
}

/// An empty folder in the system's temporary one, gone once this is dropped.
pub(super) struct EmptyFolder(PathBuf);

impl EmptyFolder {
    pub fn new() -> std::io::Result<EmptyFolder> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("mindmirror-test-{}-{n}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match make.create(&path) {
                Ok(()) => return Ok(EmptyFolder(path)),
                // Left by an earlier run that had this process id.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for EmptyFolder {
    fn drop(&mut self) {
        // What the agent may have left in it goes too. Links in it aren't followed.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
