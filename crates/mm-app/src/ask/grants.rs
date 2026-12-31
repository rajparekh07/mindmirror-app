//! What a permission card says about a request: the tool call it names, put together from the
//! request and the updates before it, and, where the call's input asks for more access itself,
//! that access spelled out line by line.

use std::path::PathBuf;

use mm_acp::ToolCallPatch;

use super::link::{PermissionAsk, PermissionId};

/// Fills in `patch`'s blanks from what came before it.
pub(super) fn merge_patch(into: &mut ToolCallPatch, patch: &ToolCallPatch) {
    if patch.title.is_some() {
        into.title.clone_from(&patch.title);
    }
    if patch.kind.is_some() {
        into.kind.clone_from(&patch.kind);
    }
    if patch.locations.as_ref().is_some_and(|l| !l.is_empty()) {
        into.locations.clone_from(&patch.locations);
    }
    if patch.raw_input.as_ref().is_some_and(|v| !v.is_null()) {
        into.raw_input.clone_from(&patch.raw_input);
    }
}

/// `v` as JSON with every object's keys sorted, so the same input always reads the same,
/// whatever order the agent wrote it in.
fn canonical(v: &serde_json::Value) -> String {
    use serde_json::Value;
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(o) => {
                let mut keys: Vec<&String> = o.keys().collect();
                keys.sort();
                Value::Object(
                    keys.into_iter()
                        .map(|k| (k.clone(), sorted(&o[k])))
                        .collect(),
                )
            }
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    sorted(v).to_string()
}

/// The longest path or access word a grant line shows, in characters; a longer one is cut.
const GRANT_TEXT_MAX: usize = 200;

/// `text` on one line, as a grant line shows it: line breaks, line and paragraph separators and
/// other control characters written out (so a path can't draw a line of its own), cut to
/// [`GRANT_TEXT_MAX`].
pub(crate) fn one_line(text: &str) -> String {
    escaped(text, GRANT_TEXT_MAX)
}

/// `text` with line breaks, separators and control characters written out, cut at `max`
/// characters.
fn escaped(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i == max {
            out.push('…');
            break;
        }
        if hidden_char(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// A key as a grant key is compared: lower case, without `-` or `_`.
fn grant_key(key: &str) -> String {
    key.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A character that would break a line, change the text's direction or not show at all: a grant
/// line writes it out (`\u{2028}`).
pub(crate) fn hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{85}' | '\u{061C}' | '\u{180E}'
            | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// What a request for more access would grant, for its card, or `None` when the input asks
/// for none. Where a grant is found: [`find_grants`].
///
/// One line for each file system entry (`write: everywhere`, `read: /Users/me/notes`) and one
/// for the network, from Codex's own types (app-server protocol v2 `AdditionalPermissionProfile`):
/// `fileSystem` with `read` and `write` lists and `entries` whose `path` is
/// `{type: "path", path}`, `{type: "glob_pattern", pattern}` or `{type: "special", value: {kind}}`,
/// and `network.enabled`. When any part isn't understood (a key mindmirror doesn't read, an
/// unknown special path, a sub-path, a line cut for length), the whole grant follows as JSON,
/// so the card never says less than the request asks.
pub(crate) fn grant_summary(input: &serde_json::Value) -> Option<String> {
    let mut grants = Vec::new();
    find_grants(input, &mut grants);
    if grants.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for grant in grants {
        let mut read = GrantReader::default();
        read.grant(grant);
        if !read.understood || read.lines.is_empty() {
            // Whole, never cut: the card's Show all gate covers a long one.
            read.lines.push(format!(
                "The whole request: {}",
                escaped(&canonical(grant), usize::MAX)
            ));
        }
        lines.extend(read.lines);
    }
    Some(format!("Asks for more access:\n{}", lines.join("\n")))
}

/// The grants in a request's input. At its top level: `permissions` holding an object
/// (codex-acp's request for additional sandbox permissions sends `{permissions, cwd}`) or
/// `additionalPermissions` (its command approvals). Deeper in, only `additionalPermissions`,
/// so an ordinary tool argument named `permissions` (a repository's, say) isn't taken for one.
/// Keys match whatever their case or `-` and `_`.
fn find_grants<'a>(input: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
    if let Some(fields) = input.as_object() {
        for (key, v) in fields {
            if grant_key(key) == "permissions" && v.is_object() {
                out.push(v);
            }
        }
    }
    find_additional(input, out);
}

/// Every non-null value under an `additionalPermissions` key in `value`, however deep.
fn find_additional<'a>(value: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
    match value {
        serde_json::Value::Object(fields) => {
            for (key, v) in fields {
                if grant_key(key) == "additionalpermissions" && !v.is_null() {
                    out.push(v);
                } else {
                    find_additional(v, out);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| find_additional(v, out)),
        _ => {}
    }
}

/// Reads one grant into card lines, keeping track of whether every part was understood.
#[derive(Default)]
struct GrantReader {
    lines: Vec<String>,
    understood: bool,
}

impl GrantReader {
    fn grant(&mut self, grant: &serde_json::Value) {
        self.understood = true;
        let Some(fields) = grant.as_object() else {
            self.understood = false;
            return;
        };
        for (key, value) in fields {
            match key.as_str() {
                "fileSystem" | "file_system" => self.file_system(value),
                "network" => self.network(value),
                _ => self.understood = false,
            }
        }
    }

    /// `text` on one line; a cut one isn't understood, so the whole request follows.
    fn text(&mut self, text: &str) -> String {
        if text.chars().count() > GRANT_TEXT_MAX {
            self.understood = false;
        }
        one_line(text)
    }

    /// The object's keys are all in `known`; any other leaves the grant not understood.
    fn only(&mut self, value: &serde_json::Value, known: &[&str]) {
        if let Some(fields) = value.as_object()
            && fields.keys().any(|k| !known.contains(&k.as_str()))
        {
            self.understood = false;
        }
    }

    fn file_system(&mut self, value: &serde_json::Value) {
        use serde_json::Value;
        if value.is_null() {
            return;
        }
        let Some(fields) = value.as_object() else {
            self.understood = false;
            return;
        };
        for (key, v) in fields {
            match (key.as_str(), v) {
                (_, Value::Null) => {}
                ("read" | "write", Value::Array(paths)) => {
                    for p in paths {
                        match p.as_str() {
                            Some(p) => {
                                let p = self.text(p);
                                self.lines.push(format!("{key}: {p}"));
                            }
                            None => self.understood = false,
                        }
                    }
                }
                ("entries", Value::Array(entries)) => {
                    for e in entries {
                        self.entry(e);
                    }
                }
                // How deep a glob is searched: it grants nothing itself.
                ("globScanMaxDepth" | "glob_scan_max_depth", Value::Number(_)) => {}
                _ => self.understood = false,
            }
        }
    }

    fn entry(&mut self, entry: &serde_json::Value) {
        use serde_json::Value;
        self.only(
            entry,
            &[
                "path",
                "access",
                "missingPathBehavior",
                "missing_path_behavior",
            ],
        );
        if entry
            .get("missingPathBehavior")
            .or_else(|| entry.get("missing_path_behavior"))
            .is_some_and(|m| !m.is_string() && !m.is_null())
        {
            self.understood = false;
        }
        let access = match entry.get("access").and_then(Value::as_str) {
            Some(a @ ("read" | "write" | "deny")) => a.to_owned(),
            Some("none") => "deny".to_owned(),
            Some(other) => {
                self.understood = false;
                self.text(other)
            }
            None => {
                self.understood = false;
                return;
            }
        };
        match entry.get("path").and_then(|p| self.target(p)) {
            Some(to) => self.lines.push(format!("{access}: {to}")),
            None => self.understood = false,
        }
    }

    /// An entry's path, as Codex writes it.
    fn target(&mut self, path: &serde_json::Value) -> Option<String> {
        use serde_json::Value;
        match path.get("type").and_then(Value::as_str)? {
            "path" => {
                self.only(path, &["type", "path"]);
                let p = path.get("path")?.as_str()?;
                Some(self.text(p))
            }
            "glob_pattern" => {
                self.only(path, &["type", "pattern"]);
                let p = path.get("pattern")?.as_str()?;
                Some(format!("files matching {}", self.text(p)))
            }
            "special" => {
                self.only(path, &["type", "value"]);
                let value = path.get("value")?;
                let kind = value.get("kind")?.as_str()?;
                let named = |what: &str| Some(what.to_owned());
                match kind {
                    "root" => {
                        self.only(value, &["kind"]);
                        named("everywhere")
                    }
                    "minimal" => {
                        self.only(value, &["kind"]);
                        named("the system files programs need")
                    }
                    "tmpdir" => {
                        self.only(value, &["kind"]);
                        named("the temporary folder")
                    }
                    "slash_tmp" => {
                        self.only(value, &["kind"]);
                        named("/tmp")
                    }
                    "project_roots" | "current_working_directory" => {
                        self.only(value, &["kind", "subpath"]);
                        match value.get("subpath") {
                            None | Some(Value::Null) => named("the project folder"),
                            // A sub-path can climb out of the project: show it, and the whole
                            // request.
                            Some(sub) => {
                                self.understood = false;
                                let sub = sub.as_str().map(|s| self.text(s)).unwrap_or_default();
                                Some(format!("the project folder, then {sub}"))
                            }
                        }
                    }
                    other => {
                        self.understood = false;
                        let what = value
                            .get("path")
                            .and_then(Value::as_str)
                            .unwrap_or(other)
                            .to_owned();
                        Some(format!("special {}", self.text(&what)))
                    }
                }
            }
            _ => None,
        }
    }

    fn network(&mut self, value: &serde_json::Value) {
        use serde_json::Value;
        match value {
            Value::Null | Value::Bool(false) => {}
            Value::Bool(true) => self.lines.push("network access".into()),
            Value::Object(_) => {
                self.only(value, &["enabled"]);
                match value.get("enabled") {
                    None | Some(Value::Null) | Some(Value::Bool(false)) => {}
                    Some(Value::Bool(true)) => self.lines.push("network access".into()),
                    Some(_) => self.understood = false,
                }
            }
            _ => self.understood = false,
        }
    }
}

/// What a request's card shows, from the request and the tool call it names.
pub(crate) fn describe(
    id: PermissionId,
    call: &ToolCallPatch,
    seen: Option<&ToolCallPatch>,
    can_allow: bool,
) -> PermissionAsk {
    let mut full = seen.cloned().unwrap_or_default();
    merge_patch(&mut full, call);
    let kind = full
        .kind
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty());
    let input = full.raw_input.as_ref();
    let field = |names: &[&str]| {
        input.and_then(|v| {
            names
                .iter()
                .find_map(|n| v.get(*n).and_then(|x| x.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
    };
    // What actually runs or is fetched. Without the usual field, the whole input: never just
    // the title, which the agent writes.
    let whole = || {
        input
            .filter(|v| !v.is_null() && v.as_object().is_none_or(|o| !o.is_empty()))
            .map(|v| v.to_string())
    };
    let mut paths = full.locations.unwrap_or_default();
    if paths.is_empty()
        && let Some(p) = field(&["file_path", "path", "notebook_path"])
    {
        paths.push(PathBuf::from(p));
    }
    let command = match kind.as_deref() {
        Some("execute") => field(&["command", "cmd"]).or_else(whole),
        Some("fetch") => field(&["url", "uri"]).or_else(whole),
        // A request of no known kind that names an address and no files (an MCP server asking
        // to open one, say): show it, so the card says where it goes. With files, the card
        // shows the files.
        None | Some("other") if paths.is_empty() => field(&["url", "uri"]),
        _ => None,
    };
    // A request for more access says what it would grant, under what it runs.
    let grant = input.and_then(grant_summary);
    let grants = grant.is_some();
    let command = match (command, grant) {
        (Some(c), Some(g)) => Some(format!("{c}\n{g}")),
        (c, g) => c.or(g),
    };
    let title = full
        .title
        // On one line wherever it's shown (the card, "You allowed: …" under the answer), so the
        // agent's words can't draw lines of their own.
        .map(|t| escaped(t.trim(), usize::MAX))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "a tool".into());
    PermissionAsk {
        id,
        title,
        kind,
        paths,
        command,
        can_allow,
        input: input
            .filter(|v| !v.is_null() && v.as_object().is_none_or(|o| !o.is_empty()))
            .map(canonical),
        // The caller knows the options; a card described without them never repeats.
        once: false,
        grants,
    }
}
