//! A hosted agent's suggested next prompt, for the agent window's reply box.
//!
//! After a turn Claude Code may predict what the user would send next, and
//! the host forwards it as a `prompt_suggestion` message (see
//! docs/agents.md). It is text the model wrote, so it is untrusted: one
//! plain paragraph, control and bidi characters removed, cut to
//! [`MAX_SUGGESTION`] characters. It is kept only for the turn it follows:
//! `AgentInfo.suggestion` is set while the agent is still in the `done`
//! state the message arrived in, and gone with the next turn.

use serde_json::Value;

use super::adapter::util::str_field;
use super::messages::text::cut_text;
use super::{AgentService, Inner};

/// The longest suggestion kept, in characters.
pub const MAX_SUGGESTION: usize = 500;

/// The suggestion in `message`, if it is a non-empty `prompt_suggestion`.
pub fn from_message(message: &Value) -> Option<String> {
    if str_field(message, "type")? != "prompt_suggestion" {
        return None;
    }
    let text = str_field(message, "suggestion")?;
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (clean, _) = cut_text(&joined, MAX_SUGGESTION);
    // Cleaning can leave only what separated the words.
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    (!clean.is_empty()).then_some(clean)
}

impl AgentService {
    /// Keeps the suggestion for agent `id`, tied to the state it is in.
    pub(super) fn set_suggestion_locked(&self, inner: &mut Inner, id: &str, text: String) {
        let Some(since) = inner.agents.get(id).map(|a| a.since) else {
            return;
        };
        inner.suggestions.insert(id.to_owned(), (text, since));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_suggestion_is_one_plain_paragraph() {
        let said = |s: &str| from_message(&json!({"type": "prompt_suggestion", "suggestion": s}));
        assert_eq!(said("run the tests"), Some("run the tests".into()));
        assert_eq!(
            said("fix it\n\nthen \u{1b}[31mpush\u{1b}[0m \u{202e}now\u{7}"),
            Some("fix it then push now".into())
        );
        assert_eq!(said("  \n\u{202e} "), None);
        assert_eq!(said(""), None);
        let long = said(&"word ".repeat(400)).unwrap();
        assert_eq!(long.chars().count(), MAX_SUGGESTION + 1);
        assert!(long.ends_with('…'));
        assert_eq!(
            from_message(&json!({"type": "result", "suggestion": "x"})),
            None
        );
        assert_eq!(from_message(&json!({"type": "prompt_suggestion"})), None);
        assert_eq!(
            from_message(&json!({"type": "prompt_suggestion", "suggestion": 3})),
            None
        );
    }
}
