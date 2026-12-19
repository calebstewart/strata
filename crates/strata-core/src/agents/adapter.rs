//! The seam between one agent CLI and the shared state machine.
//!
//! An adapter turns the raw events its CLI emits (Claude Code's hook JSON,
//! another tool's webhook, ...) into [`Observation`]s: which session, where
//! it runs, and what the event means as an [`Activity`]. It holds no state
//! and does no I/O, so it can be tested with nothing but fixtures; the
//! service (`agents::AgentService`) owns sessions, projects, persistence and
//! the state stream.
//!
//! Adding a CLI is: implement [`AgentAdapter`], add it in
//! [`Adapters::builtin`], and have the CLI's hooks run
//! `strata agent hook --adapter <name>`.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde_json::Value;

use super::machine::{Activity, ToolKey};

/// One raw event, interpreted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The CLI's own session id, unique per adapter.
    pub session: String,
    /// The agent's working directory, if the event says.
    pub cwd: Option<String>,
    pub activity: Activity,
    /// A one-line description for the UI ("Bash: cargo test").
    pub detail: Option<String>,
    /// The event came from a helper agent inside the session rather than
    /// the session's main thread.
    pub subagent: bool,
}

/// Why a payload could not be read. Reported to the hook as invalid params;
/// the hook ignores it, so this only shows up in the daemon's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterError(pub String);

impl std::fmt::Display for AdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Maps one CLI's events onto the shared machine.
///
/// Read-only for now: an adapter observes. Answering a permission prompt
/// from the inbox (phase 2) will add a method that turns a user's decision
/// into the CLI's reply format (for Claude Code, the `PermissionRequest`
/// hook's `decision` JSON), returned to the waiting hook in the
/// `agent.event` response. Nothing in this trait has to change for that.
pub trait AgentAdapter: Send + Sync {
    /// Stable identifier, used in `agent.event {adapter}` and agent ids.
    fn name(&self) -> &'static str;

    /// For people: "Claude Code".
    fn label(&self) -> &'static str;

    /// Interprets one raw event. `Ok(None)` means the event carries nothing
    /// for strata (and must not create an agent); an error means the payload
    /// is not what this CLI sends.
    fn interpret(&self, payload: &Value) -> Result<Option<Observation>, AdapterError>;
}

/// The adapters the daemon knows, by name.
pub struct Adapters(BTreeMap<&'static str, Box<dyn AgentAdapter>>);

impl Adapters {
    pub fn new(adapters: Vec<Box<dyn AgentAdapter>>) -> Self {
        Self(adapters.into_iter().map(|a| (a.name(), a)).collect())
    }

    pub fn builtin() -> Self {
        Self::new(vec![Box::new(super::claude_code::ClaudeCode)])
    }

    pub fn get(&self, name: &str) -> Option<&dyn AgentAdapter> {
        self.0.get(name).map(|a| a.as_ref())
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.0.keys().copied().collect()
    }
}

/// Helpers for adapters.
pub mod util {
    use super::*;

    /// A tool call's key from its name, input and (optional) call id.
    pub fn tool_key(name: &str, input: Option<&Value>, id: Option<&str>) -> ToolKey {
        // serde_json's maps are sorted, so equal inputs serialize equally.
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        input
            .map(Value::to_string)
            .unwrap_or_default()
            .hash(&mut hasher);
        ToolKey {
            id: id.map(Into::into),
            name: name.to_owned(),
            input: hasher.finish(),
        }
    }

    /// The first line of `text`, at most `max` characters, for a detail.
    pub fn one_line(text: &str, max: usize) -> Option<String> {
        let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
        let mut out: String = line.chars().take(max).collect();
        if line.chars().count() > max {
            out.push('…');
        }
        Some(out)
    }

    pub fn str_field<'a>(payload: &'a Value, field: &str) -> Option<&'a str> {
        payload.get(field).and_then(Value::as_str)
    }
}
