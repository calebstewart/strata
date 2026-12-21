//! The Claude Code adapter: hook input JSON → [`Observation`].
//!
//! Claude Code runs `strata agent hook` for each hook event configured in
//! its settings, with the event's JSON on stdin; the hook forwards it here
//! unchanged (see docs/agents.md for the hook configuration and the full
//! table). Every event carries `session_id`, `cwd` and `hook_event_name`.
//!
//! | Hook event | Activity |
//! |---|---|
//! | `SessionStart` | started (idle); `source: compact` only touches |
//! | `UserPromptSubmit` | working (new turn, resolves any dialog) |
//! | `PreToolUse` | working on the call; `AskUserQuestion` waits for input |
//! | `PermissionRequest` | needs permission for the call |
//! | `PostToolUse`, `PostToolUseFailure`, `PermissionDenied` | working; resolves that call's dialog |
//! | `Notification` | `permission_prompt` needs permission; elicitations and `agent_needs_input` wait for input; `elicitation_complete`/`_response` working; `idle_prompt`/`agent_completed` touch |
//! | `Elicitation` / `ElicitationResult` | waiting for input / working |
//! | `Stop` | turn done |
//! | `StopFailure` | failed |
//! | `Interrupt` | interrupted (idle) |
//! | `PreCompact` | working (compacting) |
//! | `PostCompact` | `manual`: idle (a /compact between turns); `auto`: touch |
//! | `CwdChanged` | touch, with the new directory |
//! | `SessionEnd` | ended |
//! | `SubagentStart`, `SubagentStop` | touch |
//! | anything else | ignored |

use serde_json::Value;

use super::adapter::util::{one_line, str_field, tool_key};
use super::adapter::{AdapterError, AgentAdapter, Observation};
use super::machine::Activity;

pub struct ClaudeCode;

/// Longest detail line, in characters. The overlay truncates further; this
/// only keeps a pasted essay out of the state stream.
pub(super) const DETAIL_MAX: usize = 120;

impl AgentAdapter for ClaudeCode {
    fn name(&self) -> &'static str {
        "claude-code"
    }

    fn label(&self) -> &'static str {
        "Claude Code"
    }

    fn interpret(&self, payload: &Value) -> Result<Option<Observation>, AdapterError> {
        let event = str_field(payload, "hook_event_name")
            .ok_or_else(|| AdapterError("hook_event_name is missing".into()))?;
        let session = str_field(payload, "session_id")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AdapterError("session_id is missing".into()))?;
        let mut cwd = str_field(payload, "cwd").map(str::to_owned);
        // Inside a subagent (or a session started with --agent) Claude Code
        // adds agent_id. Only tool and dialog events honour this, and the
        // events that only the main thread sends ignore it, so a --agent
        // session is not mistaken for a helper.
        let in_subagent = payload.get("agent_id").is_some_and(|v| !v.is_null());

        let tool = || {
            let name = str_field(payload, "tool_name").unwrap_or("tool");
            tool_key(
                name,
                payload.get("tool_input"),
                str_field(payload, "tool_use_id"),
            )
        };
        let message = |field: &str| str_field(payload, field).and_then(|m| one_line(m, DETAIL_MAX));
        let is_question = str_field(payload, "tool_name") == Some("AskUserQuestion");

        let (activity, detail, subagent) = match event {
            "SessionStart" => match str_field(payload, "source") {
                // After compaction the session goes on with whatever it was
                // doing.
                Some("compact") => (Activity::Touch, None, false),
                _ => (Activity::Started, None, false),
            },
            "UserPromptSubmit" => (Activity::Working { tool: None }, message("prompt"), false),
            "PreToolUse" if is_question => (
                Activity::WaitingInput { tool: Some(tool()) },
                question(payload),
                in_subagent,
            ),
            "PreToolUse" => (
                Activity::Working { tool: Some(tool()) },
                Some(tool_summary(payload)),
                in_subagent,
            ),
            "PermissionRequest" if is_question => (
                Activity::WaitingInput { tool: Some(tool()) },
                question(payload),
                in_subagent,
            ),
            "PermissionRequest" => (
                Activity::NeedsPermission { tool: Some(tool()) },
                Some(tool_summary(payload)),
                in_subagent,
            ),
            "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" => {
                (Activity::Working { tool: Some(tool()) }, None, in_subagent)
            }
            "Notification" => match str_field(payload, "notification_type") {
                Some("permission_prompt") => (
                    Activity::NeedsPermission { tool: None },
                    message("message"),
                    false,
                ),
                Some("elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input") => (
                    Activity::WaitingInput { tool: None },
                    message("message"),
                    false,
                ),
                Some("elicitation_complete" | "elicitation_response") => {
                    (Activity::Working { tool: None }, None, false)
                }
                Some("idle_prompt" | "agent_completed") => (Activity::Touch, None, false),
                // Login, quota and plugin notices say nothing about the
                // agent.
                _ => return Ok(None),
            },
            "Elicitation" => (
                Activity::WaitingInput { tool: None },
                message("message"),
                false,
            ),
            "ElicitationResult" => (Activity::Working { tool: None }, None, false),
            "Stop" => (Activity::TurnDone, message("last_assistant_message"), false),
            "StopFailure" => {
                let error = str_field(payload, "error").unwrap_or("unknown");
                let detail = match message("error_details") {
                    Some(details) => format!("{error}: {details}"),
                    None => error.to_owned(),
                };
                (Activity::Failed, one_line(&detail, DETAIL_MAX), false)
            }
            "Interrupt" => (Activity::Interrupted, None, false),
            "PreCompact" => (
                Activity::Working { tool: None },
                Some("Compacting the conversation".into()),
                false,
            ),
            "PostCompact" => match str_field(payload, "trigger") {
                Some("manual") => (Activity::Interrupted, None, false),
                _ => (Activity::Touch, None, false),
            },
            "CwdChanged" => {
                if let Some(new) = str_field(payload, "new_cwd") {
                    cwd = Some(new.to_owned());
                }
                (Activity::Touch, None, false)
            }
            "SessionEnd" => (Activity::Ended, None, false),
            "SubagentStart" | "SubagentStop" => (Activity::Touch, None, true),
            _ => return Ok(None),
        };

        Ok(Some(Observation {
            session: session.to_owned(),
            cwd,
            activity,
            detail,
            subagent,
            transcript: str_field(payload, "transcript_path").map(str::to_owned),
        }))
    }
}

fn tool_summary(payload: &Value) -> String {
    summarize_tool(
        str_field(payload, "tool_name").unwrap_or("tool"),
        payload.get("tool_input").unwrap_or(&Value::Null),
    )
}

/// "Bash: cargo test", "Edit: main.rs", "github: create_issue": one tool
/// call as a detail. Shared with the Agent SDK messages of hosted agents
/// (`sdk`), which name tools the same way.
pub(super) fn summarize_tool(name: &str, input: &Value) -> String {
    let field = |f: &str| input.get(f).and_then(Value::as_str);
    let file = |f: &str| {
        field(f).map(|p| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_owned())
        })
    };
    let arg = match name {
        "Bash" => field("command").map(str::to_owned),
        "Read" | "Write" | "Edit" | "MultiEdit" => file("file_path"),
        "NotebookEdit" => file("notebook_path"),
        "Grep" | "Glob" => field("pattern").map(str::to_owned),
        "WebFetch" => field("url").map(str::to_owned),
        "WebSearch" => field("query").map(str::to_owned),
        "Task" | "Agent" => field("description").map(str::to_owned),
        "SendMessage" => field("to").map(str::to_owned),
        _ => None,
    };
    let text = match (arg, name.strip_prefix("mcp__")) {
        (Some(arg), _) => format!("{name}: {arg}"),
        // mcp__<server>__<tool>
        (None, Some(rest)) => match rest.split_once("__") {
            Some((server, tool)) => format!("{server}: {tool}"),
            None => rest.to_owned(),
        },
        (None, None) => name.to_owned(),
    };
    one_line(&text, DETAIL_MAX).unwrap_or_else(|| name.to_owned())
}

/// One tool call as the conversation shows it, folded: like
/// [`summarize_tool`], but a call that says what it does in its own words
/// (Bash's `description`: "Bash: Run the tests") reads as that rather than
/// as its script. The command stays in the call's input, shown expanded.
///
/// Only for display beside the full input: a permission request or a status
/// line must name what will run, not what the agent says it does, so those
/// keep [`summarize_tool`].
pub(super) fn describe_tool(name: &str, input: &Value) -> String {
    let description = match name {
        "Bash" | "PowerShell" | "Monitor" => input
            .get("description")
            .and_then(Value::as_str)
            .and_then(|d| one_line(d, DETAIL_MAX)),
        _ => None,
    };
    match description {
        Some(d) => one_line(&format!("{name}: {d}"), DETAIL_MAX).unwrap_or(d),
        None => summarize_tool(name, input),
    }
}

fn question(payload: &Value) -> Option<String> {
    ask_user_question(payload.get("tool_input")?)
}

/// The first question an `AskUserQuestion` call (its input) asks.
pub(super) fn ask_user_question(input: &Value) -> Option<String> {
    let text = input
        .get("questions")
        .and_then(|q| q.get(0))
        .and_then(|q| q.get("question"))
        .or_else(|| input.get("question"))
        .and_then(Value::as_str)?;
    one_line(text, DETAIL_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::machine::{Agent, AgentState};

    /// Recorded hook payloads, shaped as Claude Code's hook reference
    /// documents them (one JSON object per line).
    const SESSION: &str = include_str!("fixtures/claude-code/session.jsonl");

    fn fixtures() -> Vec<Value> {
        SESSION
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("fixture line is JSON"))
            .collect()
    }

    fn interpret(payload: &Value) -> Option<Observation> {
        ClaudeCode.interpret(payload).expect("fixture is valid")
    }

    #[test]
    fn a_recorded_session_walks_the_machine() {
        let mut agent = Agent::new("claude-code", "8f2c", 0);
        let mut trace = Vec::new();
        for (i, payload) in fixtures().iter().enumerate() {
            let Some(obs) = interpret(payload) else {
                trace.push(format!("{}: ignored", payload["hook_event_name"]));
                continue;
            };
            assert_eq!(obs.session, "8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a");
            if obs.activity == Activity::Ended {
                trace.push("SessionEnd: ended".into());
                continue;
            }
            agent.apply(&obs.activity, obs.detail, obs.subagent, i as i64 + 1);
            if obs.cwd.is_some() {
                agent.cwd = obs.cwd;
            }
            trace.push(format!(
                "{}: {} {}",
                payload["hook_event_name"].as_str().unwrap(),
                agent.state.as_str(),
                agent.detail.as_deref().unwrap_or("-")
            ));
        }
        let expected = [
            "SessionStart: idle -",
            "UserPromptSubmit: running Add a --verbose flag to the CLI",
            "PreToolUse: running Read: main.rs",
            "PostToolUse: running Read: main.rs",
            "PreToolUse: running Bash: cargo test",
            "PermissionRequest: needs_permission Bash: cargo test",
            // A read in parallel does not close the dialog.
            "PreToolUse: needs_permission Bash: cargo test",
            "PostToolUse: needs_permission Bash: cargo test",
            "Notification: needs_permission Bash: cargo test",
            // The approved call ran.
            "PostToolUse: running -",
            "PreToolUse: waiting_input Which flag name do you prefer?",
            "PostToolUse: running -",
            "PreToolUse: running Task: Explore the CLI parser",
            "SubagentStart: running Task: Explore the CLI parser",
            "PreToolUse: running Grep: fn main",
            "SubagentStop: running Grep: fn main",
            "PreCompact: running Compacting the conversation",
            "SessionStart: running Compacting the conversation",
            "Stop: done Added --verbose; tests pass.",
            "Notification: done Added --verbose; tests pass.",
            "Notification: ignored",
            "CwdChanged: done Added --verbose; tests pass.",
            "UserPromptSubmit: running Now update the docs",
            "Interrupt: idle -",
            "UserPromptSubmit: running try again",
            "StopFailure: failed rate_limit: 429 Too Many Requests",
            "SessionEnd: ended",
        ];
        let trace: Vec<String> = trace.into_iter().map(|t| t.replace('"', "")).collect();
        assert_eq!(trace, expected);
        assert_eq!(agent.cwd.as_deref(), Some("/home/me/src/strata/docs"));
    }

    #[test]
    fn malformed_payloads_are_errors_and_unknown_events_ignored() {
        assert!(ClaudeCode.interpret(&serde_json::json!({})).is_err());
        assert!(ClaudeCode
            .interpret(&serde_json::json!({"hook_event_name": "Stop"}))
            .is_err());
        assert_eq!(
            ClaudeCode
                .interpret(&serde_json::json!({
                    "hook_event_name": "InstructionsLoaded",
                    "session_id": "x"
                }))
                .unwrap(),
            None
        );
    }

    #[test]
    fn permission_for_a_question_is_waiting_for_input() {
        let payload = serde_json::json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "s",
            "cwd": "/x",
            "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [{"question": "Ship it?\nReally?", "options": []}]}
        });
        let obs = interpret(&payload).unwrap();
        assert!(matches!(
            obs.activity,
            Activity::WaitingInput { tool: Some(_) }
        ));
        assert_eq!(obs.detail.as_deref(), Some("Ship it?"));
        let mut agent = Agent::new("claude-code", "s", 0);
        agent.apply(&obs.activity, obs.detail, obs.subagent, 1);
        assert_eq!(agent.state, AgentState::WaitingInput);
    }

    #[test]
    fn tool_summaries() {
        let summary = |name: &str, input: Value| {
            tool_summary(&serde_json::json!({"tool_name": name, "tool_input": input}))
        };
        assert_eq!(
            summary("Edit", serde_json::json!({"file_path": "/a/b/main.rs"})),
            "Edit: main.rs"
        );
        assert_eq!(
            summary("Bash", serde_json::json!({"command": "ls\nrm -rf x"})),
            "Bash: ls"
        );
        assert_eq!(
            summary("mcp__github__create_issue", serde_json::json!({})),
            "github: create_issue"
        );
        assert_eq!(summary("TodoWrite", serde_json::json!({})), "TodoWrite");
        let long = "x".repeat(500);
        assert_eq!(
            summary("Bash", serde_json::json!({"command": long}))
                .chars()
                .count(),
            DETAIL_MAX + 1
        );
    }

    #[test]
    fn conversation_summaries_prefer_the_description() {
        use serde_json::json;
        assert_eq!(
            describe_tool(
                "Bash",
                &json!({"command": "cargo test 2>&1 | tail", "description": "Run the tests"})
            ),
            "Bash: Run the tests"
        );
        // None, or only blanks: the command.
        assert_eq!(describe_tool("Bash", &json!({"command": "ls"})), "Bash: ls");
        assert_eq!(
            describe_tool("Bash", &json!({"command": "ls", "description": " \n "})),
            "Bash: ls"
        );
        assert_eq!(
            describe_tool(
                "Monitor",
                &json!({"command": "tail -f log", "description": "Watch the log"})
            ),
            "Monitor: Watch the log"
        );
        // An MCP tool's `description` is an argument, not a summary.
        assert_eq!(
            describe_tool("mcp__github__create_issue", &json!({"description": "Body"})),
            "github: create_issue"
        );
        // One line, cut like the rest.
        let long = format!("Run\nthen {}", "x".repeat(500));
        assert_eq!(
            describe_tool("Bash", &json!({"command": "ls", "description": long})),
            "Bash: Run"
        );
        let long = "x".repeat(500);
        assert_eq!(
            describe_tool("Bash", &json!({"command": "ls", "description": long}))
                .chars()
                .count(),
            DETAIL_MAX + 1
        );
        // The status line and permission requests keep naming the command.
        assert_eq!(
            summarize_tool("Bash", &json!({"command": "ls", "description": "List"})),
            "Bash: ls"
        );
    }
}
