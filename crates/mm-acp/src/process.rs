//! Starting the agent process and ending it.
//!
//! The SDK's own process transport races the protocol against the process
//! exiting, and when the process wins it stops reading the agent's output. An
//! agent that streams an answer and then crashes would lose the end of it (or
//! all of it). So mm-acp starts the process itself and hands the SDK a plain
//! byte-stream transport: the agent's output is read to its end before the
//! connection closes, and the exit status is collected beside it.
//!
//! As with the SDK's transport, the agent leads its own process group (on
//! Unix), so `npx` and the node process it starts end together.

use std::collections::VecDeque;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_process::{ChildStdin, ChildStdout};
use futures::future::{BoxFuture, FutureExt, Shared};
use futures::io::{AsyncBufReadExt, AsyncReadExt as _};

use crate::lock;
use crate::types::{AgentCommand, Error};

/// How much of the agent's stderr a crash report keeps.
const STDERR_TAIL: usize = 8 * 1024;
/// The longest stderr line passed on as one [`Event::AgentLog`].
const STDERR_LINE: usize = 64 * 1024;
/// How long a crashed agent's stderr gets to finish after the exit.
const STDERR_GRACE: Duration = Duration::from_secs(1);
/// How long what an exited agent left running may keep its output open.
const ORPHAN_GRACE: Duration = Duration::from_secs(2);
/// How long after the agent exits the connection ends even if its output is still open.
const ABANDON_AFTER: Duration = Duration::from_secs(3);
/// How long a closed agent gets to exit on its own after its stdin closes.
const EXIT_GRACE: Duration = Duration::from_secs(1);
/// How long it then gets after `SIGTERM`, before its group gets `SIGKILL`.
const TERMINATE_GRACE: Duration = Duration::from_secs(2);

/// A started agent: its stdio for the transport, and the process.
pub(crate) struct Spawned {
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub process: AgentProcess,
}

/// The agent process. Dropping it kills the agent's process group.
/// [`AgentProcess::finish`] ends it more gently first.
pub(crate) struct AgentProcess {
    exit: Shared<BoxFuture<'static, Option<ExitStatus>>>,
    stderr_done: Shared<BoxFuture<'static, ()>>,
    tail: Arc<Mutex<Tail>>,
    /// Stops the stderr reader, which a descendant outside the agent's group could otherwise keep
    /// waiting forever.
    stderr_task: tokio::task::AbortHandle,
    group: GroupGuard,
}

pub(crate) fn spawn(
    command: &AgentCommand,
    log: impl Fn(String) + Send + 'static,
) -> Result<Spawned, Error> {
    let mut std_cmd = std::process::Command::new(&command.program);
    std_cmd.args(&command.args).envs(&command.env);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        std_cmd.process_group(0);
    }
    let mut child = async_process::Command::from(std_cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Error::Spawn(format!("{}: {e}", command.program.display())))?;
    let missing = || Error::Spawn("the agent's stdio could not be opened".into());
    let stdin = child.stdin.take().ok_or_else(missing)?;
    let stdout = child.stdout.take().ok_or_else(missing)?;
    let stderr = child.stderr.take().ok_or_else(missing)?;
    let group = GroupGuard(child.id());

    let tail = Arc::new(Mutex::new(Tail::default()));
    let stderr_reader = tokio::spawn(read_stderr(stderr, tail.clone(), log));
    let stderr_task = stderr_reader.abort_handle();
    let stderr_done = stderr_reader.map(|_| ()).boxed().shared();
    // The waiter owns the child; if it is dropped unfinished, kill_on_drop ends the agent.
    let exit = tokio::spawn(async move { child.status().await.ok() })
        .map(|r| r.ok().flatten())
        .boxed()
        .shared();

    // If the agent exits but something it started still holds its output open, the connection
    // would never see the end. Once the agent has been gone a moment, end the rest of its group:
    // what it already wrote stays in the pipe and is still read.
    let leader = group.0;
    let exited = exit.clone();
    tokio::spawn(async move {
        if exited.await.is_some() {
            tokio::time::sleep(ORPHAN_GRACE).await;
            #[cfg(unix)]
            signal_group(leader, rustix::process::Signal::KILL);
        }
    });

    Ok(Spawned {
        stdin,
        stdout,
        process: AgentProcess {
            exit,
            stderr_done,
            tail,
            stderr_task,
            group,
        },
    })
}

impl AgentProcess {
    /// Resolves once the agent has exited and its output has had [`ABANDON_AFTER`] to close.
    /// Something it started outside its own process group (detached, or in a new session) can
    /// hold the output open past the group kill, and then the connection never sees the end; this
    /// lets it end anyway. By then everything already in the pipe has been read.
    pub(crate) async fn abandoned(&self) {
        let _ = self.exit.clone().await;
        tokio::time::sleep(ABANDON_AFTER).await;
    }

    /// Whether the agent has exited, or does within `wait`.
    pub(crate) async fn exits_within(&self, wait: Duration) -> bool {
        tokio::time::timeout(wait, self.exit.clone())
            .await
            .is_ok_and(|status| status.is_some())
    }

    /// Why the agent's output closed when nobody asked it to: its exit status and the end of its
    /// stderr if it exits within `grace`, otherwise a bare "exited unexpectedly".
    pub(crate) async fn crash_report(&self, grace: Duration) -> String {
        let status = tokio::time::timeout(grace, self.exit.clone())
            .await
            .ok()
            .flatten();
        match status {
            Some(status) if !status.success() => {
                let _ = tokio::time::timeout(STDERR_GRACE, self.stderr_done.clone()).await;
                let tail = lock(&self.tail).text();
                if tail.is_empty() {
                    format!("Process exited with {status}")
                } else {
                    format!("Process exited with {status}: {tail}")
                }
            }
            _ => "the agent exited unexpectedly".to_owned(),
        }
    }

    /// Ends the agent once the connection is closed (and with it the agent's stdin): it gets a
    /// moment to exit on its own, then `SIGTERM`, then its whole group gets `SIGKILL`.
    pub(crate) async fn finish(&self) {
        if tokio::time::timeout(EXIT_GRACE, self.exit.clone())
            .await
            .is_err()
        {
            self.group.signal_term();
            let _ = tokio::time::timeout(TERMINATE_GRACE, self.exit.clone()).await;
        }
        // Whatever is left of the group, such as a launcher's child, goes too.
        self.group.signal_kill();
    }
}

/// Kills the agent's process group when dropped.
struct GroupGuard(u32);

impl GroupGuard {
    fn signal_term(&self) {
        #[cfg(unix)]
        signal_group(self.0, rustix::process::Signal::TERM);
    }

    fn signal_kill(&self) {
        #[cfg(unix)]
        signal_group(self.0, rustix::process::Signal::KILL);
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        self.stderr_task.abort();
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        self.signal_kill();
    }
}

/// Sends `signal` to the process group that `leader` leads. An error (ESRCH) means the group is
/// already gone.
#[cfg(unix)]
fn signal_group(leader: u32, signal: rustix::process::Signal) {
    let raw = i32::try_from(leader).ok();
    if let Some(pid) = raw.and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process_group(pid, signal);
    }
}

/// The last [`STDERR_TAIL`] bytes of stderr.
#[derive(Default)]
struct Tail {
    bytes: VecDeque<u8>,
    cut: bool,
}

impl Tail {
    fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes);
        if self.bytes.len() > STDERR_TAIL {
            let extra = self.bytes.len() - STDERR_TAIL;
            self.bytes.drain(..extra);
            self.cut = true;
        }
    }

    fn text(&self) -> String {
        let bytes: Vec<u8> = self.bytes.iter().copied().collect();
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim();
        if self.cut && !text.is_empty() {
            format!("[earlier stderr cut]\n{text}")
        } else {
            text.to_owned()
        }
    }
}

/// Drains stderr until it closes, passing each line to `log` (as an [`Event::AgentLog`](crate::Event::AgentLog)) and keeping the tail.
async fn read_stderr(
    stderr: async_process::ChildStderr,
    tail: Arc<Mutex<Tail>>,
    log: impl Fn(String),
) {
    let mut reader = futures::io::BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = (&mut reader)
            .take(STDERR_LINE as u64)
            .read_until(b'\n', &mut line)
            .await;
        match read {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        lock(&tail).push(&line);
        let ended = line.ends_with(b"\n");
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\n', '\r']);
        if ended {
            log(text.to_owned());
        } else {
            log(format!("{text}… [stderr line cut]"));
            // Skip the rest of the overlong line, a bounded piece at a time.
            loop {
                line.clear();
                let read = (&mut reader)
                    .take(STDERR_LINE as u64)
                    .read_until(b'\n', &mut line)
                    .await;
                match read {
                    Ok(0) | Err(_) => return,
                    Ok(_) => lock(&tail).push(&line),
                }
                if line.ends_with(b"\n") {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_keeps_the_end() {
        let mut t = Tail::default();
        t.push(b"first\n");
        assert_eq!(t.text(), "first");
        t.push(&vec![b'x'; STDERR_TAIL]);
        t.push(b"\nlast line\n");
        let text = t.text();
        assert!(text.starts_with("[earlier stderr cut]"), "{text}");
        assert!(text.ends_with("last line"), "{text}");
        assert!(!text.contains("first"));
    }
}
