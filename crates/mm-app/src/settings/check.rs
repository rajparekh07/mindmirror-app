//! Checking an agent: does it start, does it speak ACP, does it need the user to sign in?
//!
//! A [`Check`] runs on a thread of its own and starts the agent the way an ask does (the same
//! program, arguments, environment and folder), opens one session, closes it and stops the
//! agent. It never sends a prompt, so it costs nothing and sends no note. When the agent says it
//! needs the user to sign in, it is kept running so [`Check::sign_in`] can use the ways it
//! offers, and checked again once that worked.
//!
//! What a check proves is only that: the agent started and opened a session. An agent that asks
//! for a sign-in at the first question, not before, still passes.
//!
//! Dropping a [`Check`] stops it, and the agent with it.

use std::sync::mpsc;
use std::time::Duration;

use mm_acp::{AcpConnection, AgentConnection, ClientOptions, Error, Event, Events, NewSession};
use rune::Waker;

use super::launch::{Located, locate, login_shell_path};
use super::wording::one_line;
use crate::ask::link::{SIGN_IN_TIMEOUT, SignInOption, sign_in_options};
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
    /// The agent started and opened a session.
    Ready {
        /// The name the agent gives itself, on one line. Only ever offered as a name for the
        /// user's own agent; it is never shown as an agent's name by itself.
        name: Option<String>,
        /// The session's settings (its models, its efforts).
        options: Vec<mm_acp::SessionOption>,
    },
    /// The agent needs the user to sign in.
    SignIn(SignIn),
    /// The agent's program isn't on this computer.
    Missing { program: String },
    /// Anything else, in a sentence, with what the agent itself said.
    Failed { what: String, log: Option<String> },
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
}

enum Ask {
    SignIn(String),
}

/// A running or finished check of one agent.
pub struct Check {
    pub found: Found,
    /// The user signed in during this check.
    pub signed_in: bool,
    rx: Option<mpsc::Receiver<Found>>,
    tx: Option<tokio::sync::mpsc::UnboundedSender<Ask>>,
}

impl Check {
    /// Starts checking what `launch` starts. `sign_in` is a way to sign in that the agent offered
    /// before: it is used as soon as the agent asks for one. `wake` wakes the window when
    /// something is found.
    pub fn start(launch: Launch, sign_in: Option<String>, wake: Option<Waker>) -> Check {
        let (found_tx, rx) = mpsc::channel();
        let (tx, asks) = tokio::sync::mpsc::unbounded_channel();
        let out = Out { tx: found_tx, wake };
        let signed_in = sign_in.is_some();
        let spawned = std::thread::Builder::new()
            .name("mindmirror agent check".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match rt {
                    Ok(rt) => rt.block_on(run(launch, sign_in, asks, &out)),
                    Err(e) => out.send(failed("The check couldn't run.", Some(e.to_string()))),
                }
            });
        let found = match spawned {
            // Straight to "finish in the browser" when that's what this is for.
            Ok(_) if signed_in => Found::SignIn(SignIn {
                running: true,
                ..SignIn::default()
            }),
            Ok(_) => Found::Checking,
            Err(e) => failed("The check couldn't run.", Some(e.to_string())),
        };
        Check {
            found,
            signed_in,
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
            Found::Checking => true,
            Found::SignIn(s) => s.running,
            _ => false,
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
            s.problem = None;
            self.signed_in = true;
        }
        sent
    }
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

fn failed(what: impl Into<String>, log: Option<String>) -> Found {
    Found::Failed {
        what: what.into(),
        log: log.as_deref().and_then(tail),
    }
}

/// Runs the check, then waits for sign-ins while the agent needs one. Ends as soon as the
/// [`Check`] is dropped, which closes `asks`.
async fn run(
    launch: Launch,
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
        _ = check(launch, sign_in, sign, out) => {}
    }
}

async fn check(
    launch: Launch,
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
        let found = session(&conn, &mut events, problem.take()).await;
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
                out.send(ended("It stopped while you were signing in.", &mut events).await);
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
    ready_folder(&launch.folder).map_err(|e| failed(format!("It can't start: {e}"), None))?;
    let command = match locate(launch.command, launch.own_path, login_shell_path) {
        Located::Found(command) => command,
        Located::Missing { program } => return Err(Found::Missing { program }),
    };
    mm_acp::connect(&command, ClientOptions::new(launch.folder))
        .await
        .map_err(|e| match e {
            Error::Spawn(why) => crashed(&why),
            Error::Timeout(d) => failed(
                format!(
                    "It started but said nothing for {} minutes. {NOT_ACP}",
                    d.as_secs().div_ceil(60)
                ),
                None,
            ),
            Error::Version(v) => failed(
                "It speaks a version of ACP that mindmirror doesn't. Update the agent, or \
                 mindmirror.",
                Some(v),
            ),
            Error::AuthRequired(_) => Found::SignIn(SignIn::default()),
            Error::Agent(e) => failed(
                format!("It started, then gave an error. {NOT_ACP}"),
                Some(e),
            ),
            Error::Closed => failed(QUIT, None),
        })
}

/// Opens a session, notes what it offers and closes it.
async fn session(conn: &AcpConnection, events: &mut Events, problem: Option<String>) -> Found {
    let opened =
        tokio::time::timeout(SESSION_TIMEOUT, conn.new_session(NewSession::default())).await;
    match opened {
        Ok(Ok(id)) => {
            let options = conn.options(&id);
            let info = conn.info();
            if info.can_close_sessions {
                let close = conn.close_session(id);
                let _ = tokio::time::timeout(Duration::from_secs(2), close).await;
            }
            let name = [&info.title, &info.name]
                .into_iter()
                .flatten()
                .map(|n| one_line(n))
                .find(|n| !n.is_empty());
            Found::Ready { name, options }
        }
        Ok(Err(Error::AuthRequired(_))) => Found::SignIn(SignIn {
            methods: sign_in_options(conn.info()),
            running: false,
            problem: problem.map(|p| one_line(&p)),
        }),
        Ok(Err(Error::Closed)) => {
            ended("It started, then stopped before it was ready.", events).await
        }
        Ok(Err(e)) => {
            let why = match e {
                Error::Agent(e) => e,
                e => e.to_string(),
            };
            failed("It started, but couldn't get ready to answer.", Some(why))
        }
        Err(_) => failed(
            "It started, but took more than a minute to get ready. Try again in a moment.",
            None,
        ),
    }
}

/// The connection closed under the check: what the agent said as it ended, else `what`.
async fn ended(what: &str, events: &mut Events) -> Found {
    let why = tokio::time::timeout(CLOSED_GRACE, async {
        while let Some(ev) = events.recv().await {
            if let Event::Closed { error } = ev {
                return error;
            }
        }
        None
    });
    match why.await.ok().flatten().map(|w| crashed(&w)) {
        Some(Found::Failed { log, .. }) if log.is_some() => Found::Failed {
            what: what.to_owned(),
            log,
        },
        _ => failed(what, None),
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
            Some(log) => failed(format!("It closed with {status}."), Some(log.to_owned())),
            None => failed(format!("It closed with {status} and said nothing."), None),
        };
    }
    if why == "the agent exited unexpectedly" || why == "the agent exited during startup" {
        return failed(QUIT, None);
    }
    failed("It couldn't be started.", Some(why.to_owned()))
}

/// The last lines of an agent's own output, cut short, with characters that draw nothing or
/// reorder text left out. `None` when nothing is left.
fn tail(log: &str) -> Option<String> {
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
