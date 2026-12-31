//! Errors that go back to the agent.
//!
//! Every problem carries a code, a JSON Pointer into the payload the agent sent, and a sentence
//! that says what to change. [`UiErrors`] formats them as one tool error, so an agent can fix its
//! message and send it again.

use std::fmt;

use serde_json::{Value, json};

/// Kind of problem. The first three are the A2UI v1.0 validation codes; the rest are A2UI's
/// generic error codes plus a few of mindmirror's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// The value does not match the schema or the catalog.
    ValidationFailed,
    /// A component sits under a parent it may not have.
    UnallowedParent,
    /// A container holds a child it may not have.
    UnallowedChild,
    /// The payload is not valid JSON, or not an A2UI message at all.
    Parse,
    /// An unknown catalog, component or function.
    Catalog,
    /// A function used where it may not be (for example `openUrl` outside a button action).
    Expression,
    /// The message does not fit the surface's current state (unknown or duplicate surface).
    Integrity,
    /// One of mindmirror's size limits was hit.
    LimitExceeded,
    /// The agent tried to touch something that is not its own.
    PermissionDenied,
    /// Valid A2UI that mindmirror v1 does not support.
    Unsupported,
}

impl ErrorCode {
    /// The code as sent on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::ValidationFailed => "VALIDATION_FAILED",
            ErrorCode::UnallowedParent => "UNALLOWED_PARENT",
            ErrorCode::UnallowedChild => "UNALLOWED_CHILD",
            ErrorCode::Parse => "PARSE_ERROR",
            ErrorCode::Catalog => "CATALOG_ERROR",
            ErrorCode::Expression => "EXPRESSION_ERROR",
            ErrorCode::Integrity => "INTEGRITY_ERROR",
            ErrorCode::LimitExceeded => "LIMIT_EXCEEDED",
            ErrorCode::PermissionDenied => "PERMISSION_DENIED",
            ErrorCode::Unsupported => "UNSUPPORTED",
        }
    }

    fn is_validation(self) -> bool {
        matches!(
            self,
            ErrorCode::ValidationFailed | ErrorCode::UnallowedParent | ErrorCode::UnallowedChild
        )
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One problem with a payload.
#[derive(Debug, Clone, PartialEq)]
pub struct UiError {
    pub code: ErrorCode,
    /// The surface the problem is about, when known.
    pub surface_id: Option<String>,
    /// JSON Pointer into the payload, for example `/updateComponents/components/2/text`.
    /// Empty means the payload as a whole.
    pub path: String,
    /// What is wrong and how to fix it, in a sentence or two.
    pub message: String,
}

impl UiError {
    pub fn new(code: ErrorCode, path: impl Into<String>, message: impl Into<String>) -> Self {
        UiError {
            code,
            surface_id: None,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn with_surface(mut self, surface_id: impl Into<String>) -> Self {
        self.surface_id = Some(surface_id.into());
        self
    }

    /// The A2UI v1.0 renderer-to-agent `error` message for this problem, for transports that
    /// speak A2UI back to the agent. A2UI requires a surface id on every error, so this is
    /// `None` when the problem is not tied to a surface.
    pub fn to_a2ui(&self) -> Option<Value> {
        let surface_id = self.surface_id.as_ref()?;
        let error = if self.code.is_validation() {
            json!({
                "code": self.code.as_str(),
                "surfaceId": surface_id,
                "path": self.path,
                "message": self.message,
            })
        } else {
            json!({
                "code": self.code.as_str(),
                "surfaceId": surface_id,
                "message": self.message,
            })
        };
        Some(json!({ "version": "1.0", "error": error }))
    }
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = if self.path.is_empty() {
            "the payload"
        } else {
            &self.path
        };
        write!(f, "{} at {}", self.code, at)?;
        if let Some(surface) = &self.surface_id {
            write!(f, " (surface \"{surface}\")")?;
        }
        write!(f, ": {}", self.message)
    }
}

/// How many problems a tool error lists before it summarises the rest.
pub const MAX_REPORTED: usize = 20;

/// All the problems found in one payload. Nothing in a rejected payload is applied.
#[derive(Debug, Clone, PartialEq)]
pub struct UiErrors(Vec<UiError>);

impl UiErrors {
    pub(crate) fn new(mut errors: Vec<UiError>) -> Self {
        if errors.is_empty() {
            errors.push(UiError::new(
                ErrorCode::Parse,
                "",
                "The payload was rejected for an unknown reason.",
            ));
        }
        UiErrors(errors)
    }

    pub(crate) fn one(error: UiError) -> Self {
        UiErrors(vec![error])
    }

    pub fn errors(&self) -> &[UiError] {
        &self.0
    }

    /// The first problem. Never `None` for errors this crate returns.
    pub fn first(&self) -> Option<&UiError> {
        self.0.first()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// True if any problem has this code.
    pub fn has(&self, code: ErrorCode) -> bool {
        self.0.iter().any(|e| e.code == code)
    }

    /// The text to return to the agent as an MCP tool error (`isError: true`).
    pub fn to_tool_error(&self) -> String {
        self.to_string()
    }

    /// A2UI `error` messages for the problems that name a surface.
    pub fn to_a2ui(&self) -> Vec<Value> {
        self.0.iter().filter_map(UiError::to_a2ui).collect()
    }
}

impl fmt::Display for UiErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.0.len();
        let noun = if n == 1 { "problem" } else { "problems" };
        writeln!(
            f,
            "mindmirror rejected this A2UI payload ({n} {noun}). Nothing in it was applied."
        )?;
        for e in self.0.iter().take(MAX_REPORTED) {
            writeln!(f, "- {e}")?;
        }
        if n > MAX_REPORTED {
            writeln!(f, "- ...and {} more.", n - MAX_REPORTED)?;
        }
        write!(f, "Fix these and send the whole payload again.")
    }
}

impl std::error::Error for UiErrors {}

impl From<UiError> for UiErrors {
    fn from(e: UiError) -> Self {
        UiErrors::one(e)
    }
}

/// Builds a child JSON Pointer, escaping `~` and `/` as RFC 6901 says.
pub(crate) fn ptr(base: &str, key: impl fmt::Display) -> String {
    let key = key.to_string().replace('~', "~0").replace('/', "~1");
    format!("{base}/{key}")
}

/// Collects problems while a payload is parsed, and knows which surface it is about.
pub(crate) struct Cx {
    pub errors: Vec<UiError>,
    pub surface: Option<String>,
}

impl Cx {
    pub fn new() -> Self {
        Cx {
            errors: Vec::new(),
            surface: None,
        }
    }

    pub fn push(&mut self, code: ErrorCode, path: impl Into<String>, message: impl Into<String>) {
        let mut e = UiError::new(code, path, message);
        e.surface_id = self.surface.clone();
        self.errors.push(e);
    }

    pub fn invalid(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.push(ErrorCode::ValidationFailed, path, message);
    }

    pub fn finish<T>(self, value: T) -> Result<T, UiErrors> {
        if self.errors.is_empty() {
            Ok(value)
        } else {
            Err(UiErrors::new(self.errors))
        }
    }
}

/// A short name for a JSON value's type, for error messages.
pub(crate) fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}
