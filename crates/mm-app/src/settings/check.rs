//! Checking an agent: does it start, does it speak ACP, does it need the user to sign in, does it
//! answer?
//!
//! A [`Check`] runs on a thread of its own and starts the agent the way an ask does (the same
//! program, arguments and environment), opens one session, closes it and stops the agent. When
//! the agent says it needs the user to sign in, it is kept running so [`Check::sign_in`] can use
//! the ways it offers, and checked again once that worked.
//!
//! There are two kinds:
//!
//! - A **test** ([`Check::test`]) also asks one short question in that session and waits for the
//!   answer (see [`super::answer`]). That uses a little of the user's plan, so only a press of
//!   Test starts one. The agent runs in an empty folder that is removed afterwards.
//! - A **start check** ([`Check::start`]) sends no prompt, so it costs nothing. A ready-made
//!   agent gets one as it's added. It proves only that the agent opens a session: one that asks
//!   for a sign-in at the first question still passes.
//!
//! Dropping a [`Check`] stops it, and the agent with it.

use std::sync::mpsc;
use std::time::Duration;

use mm_acp::{AcpConnection, AgentConnection, ClientOptions, Error, Event, Events, NewSession};
use rune::Waker;

use super::answer::{ANSWER_TIMEOUT, EmptyFolder, answer};
use super::launch::{Located, locate, login_shell_path};
use super::wording::one_line;
use crate::ask::link::{Pick, SIGN_IN_TIMEOUT, SignInOption, sign_in_options};
use crate::ask::{Launch, ready_folder};

/// How long an agent that started gets to open a session.
const SESSION_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the connection gets to say why the agent ended.
const CLOSED_GRACE: Duration = Duration::from_secs(5);
/// The most lines and characters of an agent's own output the page shows.
const LOG_LINES: usize = 8;
const LOG_CHARS: usize = 1200;

/// What a check found, or is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// Starting the agent and opening a session.
    Checking,
    /// The agent started and has the test's question: waiting for its answer.
    Asking,
    /// The agent started and opened a session and, in a test, answered.
    Ready {
        /// The name the agent gives itself, on one line. Only ever offered as a name for the
        /// user's own agent; it is never shown as an agent's name by itself.
        name: Option<String>,
        /// The session's settings (its models, its efforts).
        options: Vec<mm_acp::SessionOption>,
        /// How long the answer took. `None` when nothing was asked.
        answered: Option<Duration>,
    },
    /// The agent needs the user to sign in.
    SignIn(SignIn),
    /// The agent's program isn't on this computer.
    Missing { program: String },
    /// Anything else: how far it got, why in a sentence, and what the agent itself said.
    Failed {
        step: Step,
        what: String,
        log: Option<String>,
    },
}

impl Found {
    /// The check is still finding out.
    pub fn under_way(&self) -> bool {
        matches!(self, Found::Checking | Found::Asking)
    }
}

/// What an agent couldn't do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Start, and speak ACP.
    Start,
    /// Open a session it can be asked in.
    Session,
    /// Answer.
    Answer,
    /// Answer in time.
    Time,
    /// Answer with what's left of the user's plan.
    Usage,
}

/// How the user can sign in to the agent, and how that is going.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignIn {
    /// The ways the agent runs itself.
    pub methods: Vec<SignInOption>,
    /// One of them is running: the user may be in the browser.
    pub running: bool,
    /// Why the last one didn't work.
    pub problem: Option<String>,
    /// What the agent said when it asked for this.
    pub said: Option<String>,
}

enum Ask {
    SignIn(String),
}

/// A running or finished check of one agent.
pub struct Check {
    pub found: Found,
    /// The user signed in during this check.
    pub signed_in: bool,
    /// It's a test: it asks the agent something.
    pub test: bool,
    rx: Option<mpsc::Receiver<Found>>,
    tx: Option<tokio::sync::mpsc::UnboundedSender<Ask>>,
}

impl Check {
    /// Starts checking what `launch` starts. `sign_in` is a way to sign in that the agent offered
    /// before: it is used as soon as the agent asks for one. `wake` wakes the window when
    /// something is found.
    pub fn start(launch: Launch, sign_in: Option<String>, wake: Option<Waker>) -> Check {
        Check::run(launch, None, ANSWER_TIMEOUT, sign_in, wake)
    }

    /// [`Check::start`], then asks a short question with the model and effort in `pick`.
    pub fn test(launch: Launch, pick: Pick, sign_in: Option<String>, wake: Option<Waker>) -> Check {
        Check::run(launch, Some(pick), ANSWER_TIMEOUT, sign_in, wake)
    }

    /// [`Check::test`] that waits only `limit` for the answer.
    #[cfg(test)]
    pub fn test_within(launch: Launch, limit: Duration) -> Check {
        Check::run(launch, Some(Pick::default()), limit, None, None)
    }

    fn run(
        mut launch: Launch,
        test: Option<Pick>,
        limit: Duration,
        sign_in: Option<String>,
        wake: Option<Waker>,
    ) -> Check {
        let (found_tx, rx) = mpsc::channel();
        let (tx, asks) = tokio::sync::mpsc::unbounded_channel();
        let out = Out { tx: found_tx, wake };
        let (signed_in, is_test) = (sign_in.is_some(), test.is_some());
        let spawned = std::thread::Builder::new()
            .name("mindmirror agent check".into())
            .spawn(move || {
                let couldnt = |e: std::io::Error| {
                    out.send(failed(
                        Step::Start,
                        "The check couldn't run.",
                        Some(e.to_string()),
                    ));
                };
                // Outlives the agent, which ends with the runtime.
                let folder = match test.is_some().then(EmptyFolder::new).transpose() {
                    Ok(folder) => folder,
                    Err(e) => return couldnt(e),
                };
                if let Some(folder) = &folder {
                    launch.folder = folder.path().to_owned();
                }
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match rt {
                    Ok(rt) => {
                        let test = test.map(|pick| Test { pick, limit });
                        rt.block_on(run(launch, test, sign_in, asks, &out));
                    }
                    Err(e) => couldnt(e),
                }
            });
        let found = match spawned {
            // Straight to "finish in the browser" when that's what this is for.
            Ok(_) if signed_in => Found::SignIn(SignIn {
                running: true,
                ..SignIn::default()
            }),
            Ok(_) => Found::Checking,
            Err(e) => failed(Step::Start, "The check couldn't run.", Some(e.to_string())),
        };
        Check {
            found,
            signed_in,
            test: is_test,
            rx: Some(rx),
            tx: Some(tx),
        }
    }

    /// A check that found `found` without starting anything: a launch that can't start, what an
    /// ask found out, and pictures of the page.
    pub fn done(found: Found) -> Check {
        Check {
            found,
            signed_in: false,
            test: false,
            rx: None,
            tx: None,
        }
    }

    /// Takes in what the check found since the last call. True when anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(found) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.found = found;
            changed = true;
        }
        changed
    }

    /// Something is still running: the check, or a sign-in.
    pub fn running(&self) -> bool {
        match &self.found {
            Found::SignIn(s) => s.running,
            found => found.under_way(),
        }
    }

    /// The agent may still be running.
    #[cfg(test)]
    pub fn live(&self) -> bool {
        self.tx.is_some()
    }

    /// Nobody is looking at the page any more: an agent kept running only for a sign-in nobody
    /// started stops. What was found stays.
    pub fn let_go(&mut self) {
        if !self.running() {
            (self.rx, self.tx) = (None, None);
        }
    }

    /// Signs in with the agent's method `method`; the agent is checked again once it worked.
    /// False when the agent isn't running any more, or offers no such way. One already running
    /// goes on.
    pub fn sign_in(&mut self, method: &str) -> bool {
        let Found::SignIn(s) = &mut self.found else {
            return false;
        };
        if s.running {
            return true;
        }
        if !s.methods.iter().any(|m| m.id == method) {
            return false;
        }
        let sent = self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send(Ask::SignIn(method.to_owned())).is_ok());
        if sent {
            s.running = true;
            (s.problem, s.said) = (None, None);
            self.signed_in = true;
        }
        sent
    }
}

/// What a test runs its question with.
pub(super) struct Test {
    pub pick: Pick,
    /// How long the agent gets to answer.
    pub limit: Duration,
}

struct Out {
    tx: mpsc::Sender<Found>,
    wake: Option<Waker>,
}

impl Out {
    fn send(&self, found: Found) {
        // The page is gone when the receiver is; nothing left to tell.
        if self.tx.send(found).is_ok()
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }
}

pub(super) fn failed(step: Step, what: impl Into<String>, log: Option<String>) -> Found {
    Found::Failed {
        step,
        what: what.into(),
        log: log.as_deref().and_then(tail),
    }
}

/// Runs the check, then waits for sign-ins while the agent needs one. Ends as soon as the
/// [`Check`] is dropped, which closes `asks`.
async fn run(
    launch: Launch,
    test: Option<Test>,
    sign_in: Option<String>,
    mut asks: tokio::sync::mpsc::UnboundedReceiver<Ask>,
    out: &Out,
) {
    let (stop_tx, mut stop) = tokio::sync::oneshot::channel::<()>();
    let (sign_tx, sign) = tokio::sync::mpsc::unbounded_channel();
    // Watches for the page letting go of the check, whatever the check is waiting on.
    tokio::spawn(async move {
        while let Some(ask) = asks.recv().await {
            let _ = sign_tx.send(ask);
        }
        drop(stop_tx);
    });
    tokio::select! {
        _ = &mut stop => {}
        _ = check(launch, test, sign_in, sign, out) => {}
    }
}

async fn check(
    launch: Launch,
    test: Option<Test>,
    mut sign_in: Option<String>,
    mut asks: tokio::sync::mpsc::UnboundedReceiver<Ask>,
    out: &Out,
) {
    let (conn, mut events) = match open(launch).await {
        Ok(opened) => opened,
        Err(found) => return out.send(found),
    };
    let mut problem = None;
    loop {
        let found = session(&conn, &mut events, test.as_ref(), problem.take(), out).await;
        let methods = match &found {
            Found::SignIn(s) => s.methods.as_slice(),
            _ => &[],
        };
        let method = match sign_in.take() {
            // Chosen already: the page shows it running, and nothing new to press.
            Some(m) if methods.iter().any(|o| o.id == m) => m,
            _ => {
                let waits = !methods.is_empty();
                out.send(found);
                if !waits {
                    break;
                }
                let Some(Ask::SignIn(method)) = asks.recv().await else {
                    break;
                };
                method
            }
        };
        match tokio::time::timeout(SIGN_IN_TIMEOUT, conn.authenticate(&method)).await {
            Ok(Ok(())) => {}
            Ok(Err(Error::Closed)) => {
                let what = "It stopped while you were signing in.";
                out.send(ended(Step::Session, what, &mut events, None).await);
                break;
            }
            Ok(Err(Error::Agent(e) | Error::AuthRequired(e))) => problem = Some(e),
            Ok(Err(e)) => problem = Some(e.to_string()),
            Err(_) => problem = Some("It didn't finish in time.".into()),
        }
    }
    conn.shutdown().await;
}

/// Starts the agent and connects to it.
async fn open(launch: Launch) -> Result<(AcpConnection, Events), Found> {
    ready_folder(&launch.folder)
        .map_err(|e| failed(Step::Start, format!("It can't start: {e}"), None))?;
    let command = match locate(launch.command, launch.own_path, login_shell_path) {
        Located::Found(command) => command,
        Located::Missing { program } => return Err(Found::Missing { program }),
    };
    mm_acp::connect(&command, ClientOptions::new(launch.folder))
        .await
        .map_err(|e| match e {
            Error::Spawn(why) => crashed(&why),
            Error::Timeout(d) => failed(
                Step::Start,
                format!(
                    "It started but said nothing for {} minutes. {NOT_ACP}",
                    d.as_secs().div_ceil(60)
                ),
                None,
            ),
            Error::Version(v) => failed(
                Step::Start,
                "It speaks a version of ACP that mindmirror doesn't. Update the agent, or \
                 mindmirror.",
                Some(v),
            ),
            Error::AuthRequired(_) => Found::SignIn(SignIn::default()),
            Error::Agent(e) => failed(
                Step::Start,
                format!("It started, then gave an error. {NOT_ACP}"),
                Some(e),
            ),
            Error::Closed => failed(Step::Start, QUIT, None),
        })
}

/// Opens a session, asks the `test`'s question in it, notes what it offers and closes it.
async fn session(
    conn: &AcpConnection,
    events: &mut Events,
    test: Option<&Test>,
    problem: Option<String>,
    out: &Out,
) -> Found {
    let opened =
        tokio::time::timeout(SESSION_TIMEOUT, conn.new_session(NewSession::default())).await;
    match opened {
        Ok(Ok(id)) => {
            let answered = match test {
                Some(test) => {
                    let asking = || out.send(Found::Asking);
                    Some(answer(conn, events, &id, test, asking).await)
                }
                None => None,
            };
            let options = conn.options(&id);
            let info = conn.info();
            if info.can_close_sessions {
                let close = conn.close_session(id);
                let _ = tokio::time::timeout(Duration::from_secs(2), close).await;
            }
            let answered = match answered.transpose() {
                Ok(answered) => answered,
                Err(found) => return found,
            };
            let name = [&info.title, &info.name]
                .into_iter()
                .flatten()
                .map(|n| one_line(n))
                .find(|n| !n.is_empty());
            Found::Ready {
                name,
                options,
                answered,
            }
        }
        Ok(Err(Error::AuthRequired(why))) => Found::SignIn(SignIn {
            methods: sign_in_options(conn.info()),
            running: false,
            problem: problem.map(|p| one_line(&p)),
            said: tail(&why),
        }),
        Ok(Err(Error::Closed)) => {
            let what = "It started, then stopped before it was ready.";
            ended(Step::Session, what, events, None).await
        }
        Ok(Err(e)) => {
            let why = match e {
                Error::Agent(e) => e,
                e => e.to_string(),
            };
            failed(
                Step::Session,
                "It started, but couldn't get ready to answer.",
                Some(why),
            )
        }
        Err(_) => failed(
            Step::Time,
            "It started, but took more than a minute to get ready.",
            None,
        ),
    }
}

/// The connection closed under the check: what the agent said as it ended (`closed`, when that
/// was read already), else `what`.
pub(super) async fn ended(
    step: Step,
    what: &str,
    events: &mut Events,
    closed: Option<String>,
) -> Found {
    let why = tokio::time::timeout(CLOSED_GRACE, async {
        while let Some(ev) = events.recv().await {
            if let Event::Closed { error } = ev {
                return error;
            }
        }
        None
    });
    let why = match closed {
        Some(why) => Some(why),
        None => why.await.ok().flatten(),
    };
    match why.map(|w| crashed(&w)) {
        Some(Found::Failed { log, .. }) if log.is_some() => Found::Failed {
            step,
            what: what.to_owned(),
            log,
        },
        _ => failed(step, what, None),
    }
}

const NOT_ACP: &str = "It may not speak ACP, or may need another word in its start command to \
                       turn it on, such as acp.";
const QUIT: &str = "It closed right away. It may not speak ACP, or may need another word in its \
                    start command to turn it on, such as acp.";

/// mm-acp's account of an agent that ended while starting ("Process exited with exit status: 1:
/// <the last lines it printed>") as a sentence and those lines.
fn crashed(why: &str) -> Found {
    if let Some(rest) = why.strip_prefix("Process exited with ") {
        let (status, log) = match rest.find(": ") {
            // "exit status: 1" has a colon of its own.
            Some(i) if rest[..i] == *"exit status" => {
                let after = &rest[i + 2..];
                match after.split_once(": ") {
                    Some((code, log)) => (format!("code {code}"), Some(log)),
                    None => (format!("code {after}"), None),
                }
            }
            Some(i) if rest[..i] == *"signal" => ("a crash".to_owned(), Some(rest)),
            _ => (rest.to_owned(), None),
        };
        return match log {
            Some(log) => failed(
                Step::Start,
                format!("It closed with {status}."),
                Some(log.to_owned()),
            ),
            None => failed(
                Step::Start,
                format!("It closed with {status} and said nothing."),
                None,
            ),
        };
    }
    if why == "the agent exited unexpectedly" || why == "the agent exited during startup" {
        return failed(Step::Start, QUIT, None);
    }
    failed(Step::Start, "It couldn't be started.", Some(why.to_owned()))
}

/// The last lines of an agent's own output, cut short, with characters that draw nothing or
/// reorder text left out. `None` when nothing is left.
pub(super) fn tail(log: &str) -> Option<String> {
    let lines: Vec<String> = log
        .lines()
        .map(one_line)
        .filter(|l| !l.is_empty())
        .collect();
    let mut out = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    let long = out.chars().count();
    if long > LOG_CHARS {
        out = format!(
            "…{}",
            out.chars().skip(long - LOG_CHARS).collect::<String>()
        );
    }
    (!out.is_empty()).then_some(out)
}
