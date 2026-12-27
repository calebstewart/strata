//! What the bridge reads from strata-core: requests (the `agentRequests`
//! part, docs/protocol.md) and the input of one in full
//! (`agent.messages.full`).

use serde::Deserialize;
use serde_json::Value;

/// One waiting request, as the `agentRequests` part has it. Only the fields
/// the bridge uses; the rest are ignored.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: i64,
    pub agent: String,
    pub agent_name: String,
    pub tool_use_id: String,
    /// `permission`, `question`, `plan` or `design`.
    pub kind: String,
    pub tool: String,
    pub input: Value,
    #[serde(default)]
    pub truncated: bool,
    pub summary: String,
    pub target: Option<String>,
    pub description: Option<String>,
    pub blocked_path: Option<String>,
    pub decision_reason: Option<String>,
    #[serde(default)]
    pub questions: Vec<Question>,
    pub asked_at: i64,
    pub project_name: Option<String>,
    /// Characters that draw as nothing or out of order somewhere in
    /// `input`, as strata-core sees it before cleaning.
    #[serde(default)]
    pub hidden_chars: bool,
}

impl Request {
    pub fn is_question(&self) -> bool {
        self.kind == "question"
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question: String,
    #[serde(default)]
    pub header: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A tool call's input in full (`agent.messages.full`), for a request whose
/// input the part has cut short.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Full {
    pub input: Value,
    /// Even the full input was cut (past 256 KiB).
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub hidden_chars: bool,
}

#[cfg(test)]
pub fn bash(id: i64, command: &str) -> Request {
    Request {
        id,
        agent: "claude-code:s".into(),
        agent_name: "flaky-test".into(),
        tool_use_id: format!("toolu_{id}"),
        kind: "permission".into(),
        tool: "Bash".into(),
        input: serde_json::json!({ "command": command }),
        truncated: false,
        summary: format!("Bash: {command}"),
        target: Some(command.into()),
        description: None,
        blocked_path: None,
        decision_reason: None,
        questions: Vec::new(),
        asked_at: 1_797_641_854_203,
        project_name: Some("strata".into()),
        hidden_chars: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_part_shape() {
        // docs/protocol.md's example, with fields the bridge does not use.
        let r: Request = serde_json::from_value(json!({
            "id": 12, "agent": "claude-code:8f2c", "agentName": "Fix the flaky test",
            "session": "8f2c", "toolUseId": "toolu_01", "kind": "permission", "tool": "Bash",
            "input": {"command": "rm -r target", "description": "Clean the build"},
            "truncated": false, "summary": "Bash: rm -r target", "target": "rm -r target",
            "title": "Claude wants to run rm -r target", "description": null,
            "blockedPath": null, "decisionReason": null, "questions": [], "subagent": false,
            "askedAt": 1797641854203i64, "project": "1", "projectId": 1,
            "projectName": "strata", "canAlwaysAllow": true, "hiddenChars": false
        }))
        .unwrap();
        assert_eq!(r.target.as_deref(), Some("rm -r target"));
        assert!(!r.is_question());
    }
}
