//! What travels over the local socket between `mindmirror mcp` and the app.
//!
//! One connection carries one tool call: the server writes one JSON line ([`WireRequest`]) and
//! the app answers with one JSON line ([`WireReply`]), then closes. A fresh connection per call
//! means a restarted app or a dropped connection never leaves the server stuck.

use std::io::{self, BufRead};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version of the socket protocol. Bumped when [`WireRequest`] or [`WireReply`] change shape.
pub const WIRE_VERSION: u32 = 1;

/// Largest request line the app reads: a full A2UI payload plus room for the envelope.
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// Largest reply line the server reads. `note_read` sends the whole note back.
pub const MAX_REPLY_BYTES: usize = 16 * 1024 * 1024;

/// A tool call from the server to the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRequest {
    pub v: u32,
    /// The session token the app gave this server when it started it.
    pub token: String,
    pub tool: String,
    #[serde(default)]
    pub args: Value,
}

/// The app's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireReply {
    Ok {
        /// What the agent reads.
        text: String,
        /// The same, as data, for agents that read structured results.
        #[serde(default)]
        data: Value,
    },
    Error {
        kind: ErrorKind,
        message: String,
    },
}

impl WireReply {
    pub fn error(kind: ErrorKind, message: impl Into<String>) -> Self {
        WireReply::Error {
            kind,
            message: message.into(),
        }
    }
}

/// Why the app refused a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The request wasn't a valid request (bad JSON, unknown tool, wrong version, too big).
    Request,
    /// The token doesn't belong to an open session.
    Session,
    /// The A2UI payload was rejected; the message lists each problem.
    Ui,
    /// The app understood the call but couldn't do it (no note open, text not found, ...).
    Tool,
    /// The app didn't answer in time or went away while answering.
    App,
}

/// A line that was too long. The reader stopped at the limit.
#[derive(Debug)]
pub enum LineError {
    TooLong,
    Io(io::Error),
}

impl From<io::Error> for LineError {
    fn from(e: io::Error) -> Self {
        LineError::Io(e)
    }
}

/// Reads one `\n`-terminated line of at most `max` bytes (not counting the newline).
///
/// Returns `Ok(None)` at end of input with nothing read. A last line without a newline is
/// returned as a line. On [`LineError::TooLong`] the rest of the line is still unread; call
/// [`skip_line`] to drop it.
pub fn read_line(reader: &mut impl BufRead, max: usize) -> Result<Option<Vec<u8>>, LineError> {
    let mut line = Vec::new();
    loop {
        let buf = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(LineError::Io(e)),
        };
        if buf.is_empty() {
            return Ok(if line.is_empty() { None } else { Some(line) });
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                if line.len() + i > max {
                    return Err(LineError::TooLong);
                }
                line.extend_from_slice(&buf[..i]);
                reader.consume(i + 1);
                return Ok(Some(line));
            }
            None => {
                let n = buf.len();
                if line.len() + n > max {
                    return Err(LineError::TooLong);
                }
                line.extend_from_slice(buf);
                reader.consume(n);
            }
        }
    }
}

/// Drops input up to and including the next newline. Returns false at end of input.
pub fn skip_line(reader: &mut impl BufRead) -> io::Result<bool> {
    loop {
        let buf = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buf.is_empty() {
            return Ok(false);
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                reader.consume(i + 1);
                return Ok(true);
            }
            None => {
                let n = buf.len();
                reader.consume(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_lines_up_to_the_limit() {
        let mut r = Cursor::new(b"abc\nde\nlast".to_vec());
        assert_eq!(read_line(&mut r, 3).unwrap(), Some(b"abc".to_vec()));
        assert_eq!(read_line(&mut r, 3).unwrap(), Some(b"de".to_vec()));
        assert_eq!(read_line(&mut r, 4).unwrap(), Some(b"last".to_vec()));
        assert_eq!(read_line(&mut r, 3).unwrap(), None);
    }

    #[test]
    fn a_long_line_is_refused_and_can_be_skipped() {
        let mut r = Cursor::new(b"abcdef\nok\n".to_vec());
        assert!(matches!(read_line(&mut r, 3), Err(LineError::TooLong)));
        assert!(skip_line(&mut r).unwrap());
        assert_eq!(read_line(&mut r, 3).unwrap(), Some(b"ok".to_vec()));
        assert!(!skip_line(&mut r).unwrap());
    }

    #[test]
    fn replies_round_trip() {
        let ok = WireReply::Ok {
            text: "done".into(),
            data: serde_json::json!({"a": 1}),
        };
        let s = serde_json::to_string(&ok).unwrap();
        assert_eq!(serde_json::from_str::<WireReply>(&s).unwrap(), ok);
        let err = WireReply::error(ErrorKind::Session, "gone");
        let s = serde_json::to_string(&err).unwrap();
        assert!(s.contains("\"session\""), "{s}");
        assert_eq!(serde_json::from_str::<WireReply>(&s).unwrap(), err);
    }

    #[test]
    fn requests_refuse_unknown_fields() {
        let bad = r#"{"v":1,"token":"t","tool":"note_read","args":{},"agent":"other"}"#;
        assert!(serde_json::from_str::<WireRequest>(bad).is_err());
    }
}
