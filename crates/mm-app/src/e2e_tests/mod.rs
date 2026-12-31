//! The whole app end to end, headless, against a real agent process.
//!
//! Each test starts the window the way `main` does ([`State::starting`]): settings read from a
//! settings file, a notes folder on disk, mindmirror's MCP server on its own socket, and the
//! agent in settings launched as a process. The agent is `mm-fake-agent` (its own crate), which
//! speaks ACP over stdio and follows a script; it calls mindmirror's tools through the `mm-app
//! mcp` server the session hands it, the way a real agent does. So these tests cross every seam
//! the unit tests stub out: settings to launch, the ACP link, the MCP server and socket, the
//! history file, and what lands on disk.
//!
//! The tests need both binaries built (`cargo build --workspace`, which CI runs before the
//! tests).

mod access;
mod answers;
mod card_changes;
mod cards;
mod commands;
mod edits_and_permissions;
mod guide;
mod harness;
mod history;
mod mentions;
mod models;
mod settings_close;
mod timing;
mod updates;
