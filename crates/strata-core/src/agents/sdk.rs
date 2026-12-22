//! Agent SDK messages, as the agent host forwards them, mapped onto the
//! shared state machine: the second source of agent state, beside the hook
//! adapters.
//!
//! The host (the sidecar, `sidecar/strata_sidecar/wire.py`) sends every
//! message the SDK yields for a hosted session, as JSON: the SDK's message
//! object with a `type` (`system`, `assistant`, `user`, `result`, ...) and
//! its fields under their SDK names, content blocks tagged the same way
//! (`text`, `tool_use`, `tool_result`, ...). docs/protocol.md has the shape.
//! Like an adapter this is a pure function of one message, so it is tested
//! with nothing but fixtures.

use serde_json::Value;

use super::adapter::util::{one_line, str_field, tool_key};
use super::claude_code::{ask_user_question, summarize_tool, DETAIL_MAX};
use super::machine::Activity;

/// What one SDK message means for its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkObservation {
    pub activity: Activity,
    pub detail: Option<String>,
    /// From a helper agent inside the session (`parent_tool_use_id` set).
    pub subagent: bool,
}

/// One usage limit window, as a `rate_limit_event` reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct RateLimit {
    /// `five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet`,
    /// `overage`.
    pub kind: String,
    /// `allowed`, `allowed_warning` or `rejected`.
    pub status: String,
    /// 0 to 1, when the event says.
    pub utilization: Option<f64>,
    /// Unix milliseconds (the SDK sends seconds).
    pub resets_at: Option<i64>,
}

/// The window a `rate_limit_event` reports, if `message` is one. The
/// state machine ignores these ([`interpret`]); the limits are the
/// account's, not the agent's (`super::limits`).
pub fn rate_limit(message: &Value) -> Option<RateLimit> {
    if str_field(message, "type")? != "rate_limit_event" {
        return None;
    }
    let info = message.get("rate_limit_info")?;
    let kind = str_field(info, "rate_limit_type")?;
    let status = str_field(info, "status")?;
    Some(RateLimit {
        kind: kind.to_owned(),
        status: status.to_owned(),
        utilization: info
            .get("utilization")
            .and_then(Value::as_f64)
            .map(|u| u.clamp(0.0, 1.0)),
        resets_at: info
            .get("resets_at")
            .and_then(Value::as_f64)
            .filter(|s| *s > 0.0)
            .map(|s| (s * 1000.0) as i64),
    })
}

/// A failed `result` that says a usage limit ended the turn: an HTTP 429,
/// or Claude Code's message about the limit.
pub fn limited_result(message: &Value) -> bool {
    if str_field(message, "type") != Some("result")
        || message.get("is_error").and_then(Value::as_bool) != Some(true)
    {
        return false;
    }
    if message.get("api_error_status").and_then(Value::as_i64) == Some(429) {
        return true;
    }
    let errors = message
        .get("errors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    str_field(message, "result")
        .into_iter()
        .chain(errors)
        .any(says_limited)
}

/// Text from Claude Code about a usage limit ("Claude AI usage limit
/// reached", "You've hit your limit", `rate_limit`).
pub fn says_limited(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["usage limit", "hit your limit", "rate_limit", "rate limit"]
        .iter()
        .any(|s| text.contains(s))
}

/// Maps one message. `None`: it says nothing about the agent's state
/// (partial stream events, rate limit notices, system messages other than
/// `init`, a message of a type this build does not know).
pub fn interpret(message: &Value) -> Option<SdkObservation> {
    let subagent = message
        .get("parent_tool_use_id")
        .is_some_and(|v| !v.is_null());
    let observe = |activity, detail| {
        Some(SdkObservation {
            activity,
            detail,
            subagent,
        })
    };
    match str_field(message, "type")? {
        "system" => match str_field(message, "subtype")? {
            "init" => observe(Activity::Started, None),
            _ => None,
        },
        "assistant" => {
            let blocks = blocks(message);
            // The last call is the one the agent is busy with: parallel
            // calls arrive together, and the detail is one line.
            match blocks.iter().rev().find(|b| is_type(b, "tool_use")) {
                Some(call) => {
                    let name = str_field(call, "name").unwrap_or("tool");
                    let input = call.get("input").unwrap_or(&Value::Null);
                    let tool = Some(tool_key(name, Some(input), str_field(call, "id")));
                    if name == "AskUserQuestion" {
                        observe(Activity::WaitingInput { tool }, ask_user_question(input))
                    } else {
                        observe(
                            Activity::Working { tool },
                            Some(summarize_tool(name, input)),
                        )
                    }
                }
                // Text or thinking: still on the turn.
                None if !blocks.is_empty() => observe(Activity::Working { tool: None }, None),
                None => None,
            }
        }
        "user" => {
            // A tool's result: that call is over, and with it any dialog
            // about it. Plain user text is a prompt strata sent itself, and
            // already counted when it was sent.
            let result = blocks(message)
                .into_iter()
                .rev()
                .find(|b| is_type(b, "tool_result"))?;
            let id = str_field(result, "tool_use_id")?;
            observe(
                Activity::Working {
                    tool: Some(tool_key("", None, Some(id))),
                },
                None,
            )
        }
        "result" => {
            let reason = str_field(message, "terminal_reason").unwrap_or("");
            if reason.starts_with("aborted") {
                return observe(Activity::Interrupted, None);
            }
            let is_error = message
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !is_error {
                let text = str_field(message, "result").and_then(|r| one_line(r, DETAIL_MAX));
                return observe(Activity::TurnDone, text);
            }
            let first_error = message
                .get("errors")
                .and_then(|e| e.get(0))
                .and_then(Value::as_str);
            let status = message.get("api_error_status").and_then(Value::as_i64);
            let subtype = str_field(message, "subtype").unwrap_or("error");
            let text = match (first_error, status) {
                (Some(error), _) => error.to_owned(),
                (None, Some(status)) => format!("API error {status}"),
                (None, None) => match str_field(message, "result") {
                    Some(result) if !result.trim().is_empty() => result.to_owned(),
                    _ => subtype.to_owned(),
                },
            };
            observe(Activity::Failed, one_line(&text, DETAIL_MAX))
        }
        _ => None,
    }
}

fn blocks(message: &Value) -> Vec<&Value> {
    match message.get("content") {
        Some(Value::Array(blocks)) => blocks.iter().collect(),
        _ => Vec::new(),
    }
}

fn is_type(block: &Value, kind: &str) -> bool {
    str_field(block, "type") == Some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::machine::{Agent, AgentState};
    use serde_json::json;

    /// One hosted turn as the host forwards it: init, a tool call and its
    /// result, the reply and the result message.
    const TURN: &str = include_str!("fixtures/agent-sdk/turn.jsonl");

    fn fixtures() -> Vec<Value> {
        TURN.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn a_recorded_turn_walks_the_machine() {
        let mut agent = Agent::new("claude-code", "s", 0);
        // strata marks the agent running when it sends the prompt.
        agent.apply(
            &Activity::Working { tool: None },
            Some("fix it".into()),
            false,
            1,
        );
        let mut seen = Vec::new();
        for (i, message) in fixtures().iter().enumerate() {
            if let Some(obs) = interpret(message) {
                agent.apply(&obs.activity, obs.detail, obs.subagent, i as i64 + 2);
            }
            seen.push(format!(
                "{}: {} {}",
                message["type"].as_str().unwrap(),
                agent.state.as_str(),
                agent.detail.as_deref().unwrap_or("-")
            ));
        }
        assert_eq!(
            seen,
            [
                "system: running fix it",
                "assistant: running fix it",
                "assistant: running Bash: cargo test",
                "user: running Bash: cargo test",
                "assistant: running Bash: cargo test",
                "rate_limit_event: running Bash: cargo test",
                "result: done All 12 tests pass.",
            ]
        );
    }

    #[test]
    fn a_tool_result_resolves_its_own_dialog_only() {
        let mut agent = Agent::new("claude-code", "s", 0);
        // A permission request for call t1 (#61 raises these).
        agent.apply(
            &Activity::NeedsPermission {
                tool: Some(tool_key(
                    "Bash",
                    Some(&json!({"command": "rm -r x"})),
                    Some("t1"),
                )),
            },
            None,
            false,
            1,
        );
        let result = |id: &str| json!({"type": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]});
        let obs = interpret(&result("t2")).unwrap();
        agent.apply(&obs.activity, obs.detail, obs.subagent, 2);
        assert_eq!(agent.state, AgentState::NeedsPermission);
        let obs = interpret(&result("t1")).unwrap();
        agent.apply(&obs.activity, obs.detail, obs.subagent, 3);
        assert_eq!(agent.state, AgentState::Running);
    }

    #[test]
    fn results() {
        let interpret = |m: Value| interpret(&m).map(|o| (o.activity, o.detail));
        assert_eq!(
            interpret(
                json!({"type": "result", "subtype": "success", "is_error": false, "result": "\nDone.\nMore", "terminal_reason": "completed"})
            ),
            Some((Activity::TurnDone, Some("Done.".into())))
        );
        assert_eq!(
            interpret(
                json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "terminal_reason": "aborted_streaming"})
            ),
            Some((Activity::Interrupted, None))
        );
        assert_eq!(
            interpret(
                json!({"type": "result", "subtype": "success", "is_error": true, "api_error_status": 429, "result": null})
            ),
            Some((Activity::Failed, Some("API error 429".into())))
        );
        assert_eq!(
            interpret(
                json!({"type": "result", "subtype": "error_max_turns", "is_error": true, "errors": ["Reached the maximum number of turns"]})
            ),
            Some((
                Activity::Failed,
                Some("Reached the maximum number of turns".into())
            ))
        );
        assert_eq!(
            interpret(
                json!({"type": "result", "subtype": "error_max_budget_usd", "is_error": true})
            ),
            Some((Activity::Failed, Some("error_max_budget_usd".into())))
        );
    }

    #[test]
    fn rate_limits() {
        let event = fixtures()
            .into_iter()
            .find(|m| m["type"] == "rate_limit_event")
            .unwrap();
        assert_eq!(
            rate_limit(&event),
            Some(RateLimit {
                kind: "five_hour".into(),
                status: "allowed".into(),
                utilization: Some(0.2),
                resets_at: Some(1_797_650_000_000),
            })
        );
        assert_eq!(
            rate_limit(&json!({"type": "rate_limit_event", "rate_limit_info":
                {"status": "rejected", "rate_limit_type": "seven_day", "resets_at": null}})),
            Some(RateLimit {
                kind: "seven_day".into(),
                status: "rejected".into(),
                utilization: None,
                resets_at: None,
            })
        );
        assert_eq!(rate_limit(&json!({"type": "result"})), None);
        assert_eq!(
            rate_limit(&json!({"type": "rate_limit_event", "rate_limit_info": {}})),
            None
        );

        let failed = |extra: Value| {
            let mut m = json!({"type": "result", "subtype": "success", "is_error": true});
            m.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            m
        };
        assert!(limited_result(&failed(json!({"api_error_status": 429}))));
        assert!(limited_result(&failed(
            json!({"result": "Claude AI usage limit reached|1797650000"})
        )));
        assert!(limited_result(&failed(
            json!({"errors": ["You've hit your limit · resets 3pm"]})
        )));
        assert!(!limited_result(&failed(json!({"api_error_status": 500}))));
        assert!(!limited_result(
            &json!({"type": "result", "is_error": false,
            "result": "I checked the usage limit code."})
        ));
    }

    #[test]
    fn questions_subagents_and_noise() {
        let question = json!({"type": "assistant", "content": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion",
            "input": {"questions": [{"question": "Which branch?"}]}}]});
        let obs = interpret(&question).unwrap();
        assert!(matches!(obs.activity, Activity::WaitingInput { .. }));
        assert_eq!(obs.detail.as_deref(), Some("Which branch?"));

        let helper = json!({"type": "assistant", "parent_tool_use_id": "task1",
            "content": [{"type": "tool_use", "id": "g", "name": "Grep", "input": {"pattern": "fn main"}}]});
        assert!(interpret(&helper).unwrap().subagent);

        for ignored in [
            json!({"type": "system", "subtype": "compact_boundary", "data": {}}),
            json!({"type": "stream_event", "event": {}}),
            json!({"type": "user", "content": "a prompt"}),
            json!({"type": "assistant", "content": []}),
            json!({"type": "something_new"}),
            json!({"no": "type"}),
        ] {
            assert_eq!(interpret(&ignored), None, "{ignored}");
        }
    }
}
