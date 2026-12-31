//! [`Program`]: the caller's handle to an engine running elsewhere, with a watchdog.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::worker::{Req, Resp, WORKER_FLAG, serve};
use crate::{CanvasEvent, Limits, SandboxError, Sent};

/// Where programs run. Unset: on threads of their own (tests, the gallery).
enum Mode {
    Helper(PathBuf),
    Refuse(String),
}

static MODE: OnceLock<Mode> = OnceLock::new();
static WAKER: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Runs every program from now on in its own helper process: `exe` started with
/// [`WORKER_FLAG`]. Usually the app's own binary, whose `main` calls
/// [`run_worker_if_asked`](crate::run_worker_if_asked) first. Set once; later calls are ignored.
pub fn use_helper_process(exe: PathBuf) {
    let _ = MODE.set(Mode::Helper(exe));
}

/// Runs no programs at all: for an app that can't start a helper, where a thread couldn't stop
/// a stuck built-in. Every [`Program::start`] fails with `why`. Set once.
pub fn refuse_scripts(why: impl Into<String>) {
    let _ = MODE.set(Mode::Refuse(why.into()));
}

/// Called (from another thread) whenever an answer arrives from a program, so the app can draw
/// again: a program that finished loading, for one. Set once.
pub fn set_waker(wake: Arc<dyn Fn() + Send + Sync>) {
    let _ = WAKER.set(wake);
}

fn wake() {
    if let Some(w) = WAKER.get() {
        w();
    }
}

/// Wakes the app at `at`, so a load that never answers is stopped on time even when nothing
/// else redraws. One thread serves every program.
fn wake_at(at: Instant) {
    static TIMER: OnceLock<Option<Sender<Instant>>> = OnceLock::new();
    let tx = TIMER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Instant>();
        std::thread::Builder::new()
            .name("mm-sandbox-timer".into())
            .spawn(move || {
                let mut due: std::collections::BinaryHeap<std::cmp::Reverse<Instant>> =
                    std::collections::BinaryHeap::new();
                loop {
                    let next = due.peek().map(|r| r.0);
                    let got = match next {
                        Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    };
                    match got {
                        Ok(t) => due.push(std::cmp::Reverse(t)),
                        Err(RecvTimeoutError::Timeout) => {
                            while due.peek().is_some_and(|r| r.0 <= Instant::now()) {
                                due.pop();
                            }
                            wake();
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })
            .ok()
            .map(|_| tx)
    });
    if let Some(tx) = tx {
        let _ = tx.send(at);
    }
}

/// Time a helper process gets to start, on top of the script's load budget.
const START_SLACK_MS: u64 = 1500;
/// Time on top of a call's budget for the round trip and the scheduler.
const CALL_SLACK_MS: u64 = 100;
/// Room for passing a call and its answer between processes, on top of the call's budget.
const HANDOFF_MS: u64 = 40;

enum Backend {
    Process {
        child: Child,
        stdin: ChildStdin,
        rx: Receiver<Resp>,
    },
    Thread {
        tx: Sender<Req>,
        rx: Receiver<Resp>,
    },
}

/// One running program. The engine runs in a helper process (or, without one, a thread of its
/// own), never on the caller's thread; every call waits a bounded time. A program that runs past
/// its budget is killed (or, on a thread, abandoned) and stays stopped ([`Program::broken`]).
pub struct Program {
    backend: Option<Backend>,
    limits: Limits,
    state: Value,
    broken: Option<SandboxError>,
    /// While loading: when loading has taken too long.
    loading: Option<Instant>,
    /// Whether the loaded script has `onFrame`.
    animates: bool,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program")
            .field("state", &self.state)
            .field("broken", &self.broken)
            .field("in_helper_process", &self.in_helper_process())
            .finish_non_exhaustive()
    }
}

impl Program {
    /// Loads `script` with `state` as its first state (`null` when `None`), and waits until it
    /// has loaded. Blocks for up to the load budget; the UI uses [`Program::start`].
    pub fn new(
        script: &str,
        state: Option<&Value>,
        limits: Limits,
    ) -> Result<Program, SandboxError> {
        let mut p = Program::start(script, state, limits)?;
        p.wait_loaded()?;
        Ok(p)
    }

    /// Starts loading `script` with `state` as its first state (`null` when `None`) and returns
    /// at once. Until it has loaded, [`Program::ready`] says false and calls fail with
    /// [`SandboxError::Loading`]; the waker runs when it's done.
    pub fn start(
        script: &str,
        state: Option<&Value>,
        limits: Limits,
    ) -> Result<Program, SandboxError> {
        if script.len() > limits.max_script_bytes {
            return Err(SandboxError::ScriptTooLarge {
                bytes: script.len(),
                max: limits.max_script_bytes,
            });
        }
        let state = state.cloned().unwrap_or(Value::Null);
        let n = state.to_string().len();
        if n > limits.max_state_bytes {
            return Err(SandboxError::BadOutput(format!(
                "The starting state is {n} bytes as JSON; the most is {}.",
                limits.max_state_bytes
            )));
        }
        let mut program = Program {
            backend: Some(launch()?),
            limits,
            state: state.clone(),
            broken: None,
            loading: None,
            animates: false,
        };
        let req = Req::Load {
            script: script.to_string(),
            state,
            limits,
        };
        program.send(req)?;
        let wait = limits.load_ms.saturating_mul(2) + START_SLACK_MS;
        let deadline = Instant::now() + Duration::from_millis(wait);
        program.loading = Some(deadline);
        if WAKER.get().is_some() {
            // Just past the deadline, so `ready` sees it passed.
            wake_at(deadline + Duration::from_millis(5));
        }
        Ok(program)
    }

    /// Whether the program has loaded, without waiting. An error when loading failed or took
    /// too long; the program is stopped then.
    pub fn ready(&mut self) -> Result<bool, SandboxError> {
        let Some(deadline) = self.loading else {
            return match &self.broken {
                Some(e) => Err(SandboxError::Stopped(e.to_string())),
                None => Ok(true),
            };
        };
        let got = match self.rx() {
            Some(rx) => rx.try_recv(),
            None => return Err(self.stop(SandboxError::HelperFailed("it isn't running".into()))),
        };
        match got {
            Ok(resp) => self.loaded(resp).map(|()| true),
            Err(mpsc::TryRecvError::Empty) if Instant::now() < deadline => Ok(false),
            Err(mpsc::TryRecvError::Empty) => Err(self.stop(SandboxError::TooSlow {
                ms: self.limits.load_ms,
            })),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(self.stop(SandboxError::HelperFailed("its helper stopped".into())))
            }
        }
    }

    /// Waits until the program has loaded, up to its load deadline.
    pub fn wait_loaded(&mut self) -> Result<(), SandboxError> {
        let Some(deadline) = self.loading else {
            return self.ready().map(|_| ());
        };
        let left = deadline.saturating_duration_since(Instant::now());
        let got = match self.rx() {
            Some(rx) => rx.recv_timeout(left),
            None => return Err(self.stop(SandboxError::HelperFailed("it isn't running".into()))),
        };
        match got {
            Ok(resp) => self.loaded(resp),
            Err(RecvTimeoutError::Timeout) => Err(self.stop(SandboxError::TooSlow {
                ms: self.limits.load_ms,
            })),
            Err(RecvTimeoutError::Disconnected) => {
                Err(self.stop(SandboxError::HelperFailed("its helper stopped".into())))
            }
        }
    }

    fn loaded(&mut self, resp: Resp) -> Result<(), SandboxError> {
        self.loading = None;
        match resp {
            Resp::Loaded { animates } => {
                self.animates = animates;
                Ok(())
            }
            Resp::Err(e) => Err(self.stop(e)),
            _ => Err(self.stop(SandboxError::HelperFailed(
                "an odd answer to loading".into(),
            ))),
        }
    }

    fn rx(&self) -> Option<&Receiver<Resp>> {
        match self.backend.as_ref() {
            Some(Backend::Process { rx, .. } | Backend::Thread { rx, .. }) => Some(rx),
            None => None,
        }
    }

    /// The program's state now.
    pub fn state(&self) -> &Value {
        &self.state
    }

    /// Why the program stopped, if it did.
    pub fn broken(&self) -> Option<&SandboxError> {
        self.broken.as_ref()
    }

    /// Whether the program runs in a helper process that can be killed.
    pub fn in_helper_process(&self) -> bool {
        matches!(self.backend, Some(Backend::Process { .. }))
    }

    /// Whether the script has `onFrame`, so it wants a frame clock while it's shown. False until
    /// it has loaded.
    pub fn animates(&self) -> bool {
        self.animates && self.broken.is_none()
    }

    /// Hands the program one frame: `dt` milliseconds since its last frame and `t` since its
    /// first, on a canvas of `size` points. True when its state changed. A script without
    /// `onFrame` never changes here.
    pub fn frame(&mut self, dt: f64, t: f64, size: [f32; 2]) -> Result<bool, SandboxError> {
        if !self.animates {
            return Ok(false);
        }
        match self.timed(Req::Frame { dt, t, size })? {
            Resp::Frame { state, changed } => {
                self.state = state;
                Ok(changed)
            }
            Resp::Err(e) => Err(e),
            _ => Err(SandboxError::HelperFailed(
                "an odd answer to a frame".into(),
            )),
        }
    }

    /// Asks the program for its drawing at `size` (points).
    pub fn render(&mut self, size: [f32; 2], dark: bool) -> Result<String, SandboxError> {
        match self.timed(Req::Render { size, dark })? {
            Resp::Svg(svg) if svg.len() <= self.limits.max_svg_bytes => Ok(svg),
            Resp::Svg(svg) => Err(SandboxError::BadOutput(format!(
                "render() returned {} bytes of SVG; the most is {}.",
                svg.len(),
                self.limits.max_svg_bytes
            ))),
            Resp::Err(e) => Err(e),
            _ => Err(SandboxError::HelperFailed("an odd answer to render".into())),
        }
    }

    /// Hands the program an event on a canvas of `size` points. Returns what it sent, when the
    /// event is a click or a key.
    pub fn event(
        &mut self,
        event: &CanvasEvent,
        size: [f32; 2],
    ) -> Result<Option<Sent>, SandboxError> {
        let req = Req::Event {
            event: event.clone(),
            size,
        };
        match self.timed(req)? {
            Resp::Event { state, sent } => {
                self.state = state;
                // The helper only reports a send for a gesture; check again here all the same.
                Ok(sent.filter(|_| event.is_gesture()))
            }
            Resp::Err(e) => Err(e),
            _ => Err(SandboxError::HelperFailed(
                "an odd answer to an event".into(),
            )),
        }
    }

    fn timed(&mut self, req: Req) -> Result<Resp, SandboxError> {
        if !self.ready()? {
            return Err(SandboxError::Loading);
        }
        let budget = self.limits.call_ms;
        self.call(req, budget, budget.saturating_mul(2) + CALL_SLACK_MS)
    }

    fn send(&mut self, req: Req) -> Result<(), SandboxError> {
        let sent = match self.backend.as_mut() {
            Some(Backend::Process { stdin, .. }) => serde_json::to_string(&req)
                .map_err(|e| e.to_string())
                .and_then(|line| {
                    writeln!(stdin, "{line}")
                        .and_then(|()| stdin.flush())
                        .map_err(|e| e.to_string())
                }),
            Some(Backend::Thread { tx, .. }) => tx.send(req).map_err(|e| e.to_string()),
            None => Err("it isn't running".into()),
        };
        sent.map_err(|e| self.stop(SandboxError::HelperFailed(e)))
    }

    /// Sends `req` and waits at most `wait_ms` for the answer. Past that the program is stopped
    /// as too slow for its `budget_ms`.
    fn call(&mut self, req: Req, budget_ms: u64, wait_ms: u64) -> Result<Resp, SandboxError> {
        if let Some(e) = &self.broken {
            return Err(SandboxError::Stopped(e.to_string()));
        }
        let began = Instant::now();
        self.send(req)?;
        let rx = match self.backend.as_ref() {
            Some(Backend::Process { rx, .. } | Backend::Thread { rx, .. }) => rx,
            None => return Err(self.stop(SandboxError::HelperFailed("it isn't running".into()))),
        };
        match rx.recv_timeout(Duration::from_millis(wait_ms)) {
            Ok(Resp::Err(e @ (SandboxError::TooSlow { .. } | SandboxError::OutOfMemory))) => {
                Err(self.stop(e))
            }
            // The helper checks its own budget; this catches what its clock didn't, with a
            // little room for passing the answer between processes.
            Ok(_) if began.elapsed() > Duration::from_millis(budget_ms + HANDOFF_MS) => {
                Err(self.stop(SandboxError::TooSlow { ms: budget_ms }))
            }
            Ok(resp) => Ok(resp),
            Err(RecvTimeoutError::Timeout) => {
                Err(self.stop(SandboxError::TooSlow { ms: budget_ms }))
            }
            // The helper died: most likely the C engine ran out of memory and aborted.
            Err(RecvTimeoutError::Disconnected) => {
                Err(self.stop(SandboxError::HelperFailed("its helper stopped".into())))
            }
        }
    }

    /// Stops the program for good: kills its helper, or abandons its thread.
    fn stop(&mut self, why: SandboxError) -> SandboxError {
        if let Some(Backend::Process { mut child, .. }) = self.backend.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.loading = None;
        self.broken = Some(why.clone());
        why
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        if let Some(Backend::Process { mut child, .. }) = self.backend.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Starts an engine: in the helper process when one is set, else on a thread of its own.
fn launch() -> Result<Backend, SandboxError> {
    match MODE.get() {
        Some(Mode::Helper(exe)) => start_process(exe),
        Some(Mode::Refuse(why)) => Err(SandboxError::HelperFailed(why.clone())),
        None => Ok(start_thread()),
    }
}

fn start_process(exe: &PathBuf) -> Result<Backend, SandboxError> {
    let mut child = Command::new(exe)
        .arg(WORKER_FLAG)
        .env_clear()
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| SandboxError::HelperFailed(format!("its helper didn't start: {e}")))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(SandboxError::HelperFailed("its helper has no pipes".into()));
    };
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("mm-sandbox-reader".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let resp = serde_json::from_str::<Resp>(&line).unwrap_or_else(|e| {
                    Resp::Err(SandboxError::HelperFailed(format!("an odd answer: {e}")))
                });
                if tx.send(resp).is_err() {
                    break;
                }
                wake();
            }
        })
        .map_err(|e| SandboxError::HelperFailed(e.to_string()))?;
    Ok(Backend::Process { child, stdin, rx })
}

fn start_thread() -> Backend {
    let (req_tx, req_rx) = mpsc::channel::<Req>();
    let (resp_tx, resp_rx) = mpsc::channel::<Resp>();
    let _ = std::thread::Builder::new()
        .name("mm-sandbox".into())
        .spawn(move || {
            let mut engine = None;
            while let Ok(req) = req_rx.recv() {
                if resp_tx.send(serve(req, &mut engine)).is_err() {
                    break;
                }
                wake();
            }
        });
    Backend::Thread {
        tx: req_tx,
        rx: resp_rx,
    }
}
