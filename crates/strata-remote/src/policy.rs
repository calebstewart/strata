//! When a card on the phone offers Allow (docs/proposals/phone-approvals.md,
//! "When Allow is offered").
//!
//! The rule the toast keeps (attention/requests.rs) holds here too: Allow is
//! offered only for what the card shows whole. The phone has more room than
//! a toast, so the limits are larger. With `allow-oversized` on, an input
//! too long for the card is also allowable once the whole of it is attached
//! as a file. Nothing relaxes the first two rules: a tool whose input the
//! card does not spell out, and characters that draw as nothing.

use serde_json::Value;

use crate::request::{Full, Request};

/// The most characters of an input a card shows whole.
pub const FIT_CHARS: usize = 2500;
/// The most lines.
pub const FIT_LINES: usize = 40;
/// The longest line: a phone may scroll a longer one out of view.
pub const FIT_LINE_CHARS: usize = 200;

/// The tools whose input a card spells out, and the input fields that are
/// not what the call does. The same list as the toast's `shown_fields`.
fn shown_fields(tool: &str) -> Option<&'static [&'static str]> {
    match tool {
        "Bash" => Some(&["command", "description", "timeout", "run_in_background"]),
        "Read" => Some(&["file_path", "offset", "limit"]),
        "WebFetch" => Some(&["url", "prompt"]),
        "WebSearch" => Some(&["query"]),
        _ => None,
    }
}

/// What the tool acts on, for the tools above.
fn target_of(tool: &str, input: &Value) -> Option<String> {
    let field = match tool {
        "Bash" => "command",
        "Read" => "file_path",
        "WebFetch" => "url",
        "WebSearch" => "query",
        _ => return None,
    };
    input.get(field).and_then(Value::as_str).map(str::to_owned)
}

/// What a permission card offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allow {
    /// The card shows the whole input: **Allow** and **Deny**.
    Shown,
    /// Too long for the card, and `allow-oversized` is on: the whole input
    /// is this file's contents, and the card offers **Allow (see file)**.
    InFile(String),
    /// No Allow, and why: **Deny** and **Open at desk**.
    Withheld(&'static str),
}

/// Whether `text` fits a card whole and is drawn as written there: within
/// the limits, and with no run of backticks that could close its code
/// block.
pub fn fits(text: &str) -> bool {
    text.chars().count() <= FIT_CHARS
        && text.lines().count() <= FIT_LINES
        && text.lines().all(|l| l.chars().count() <= FIT_LINE_CHARS)
        && !text.contains("```")
}

/// What a permission card for `r` offers. `full` is the input in full when
/// the part's is cut short and it could be had.
pub fn allow(r: &Request, allow_oversized: bool, full: Option<&Full>) -> Allow {
    // strata-core takes a plan's approval only at the desk (#378).
    if r.kind == "plan" {
        return Allow::Withheld("Approve plans at your desk. Deny keeps it planning.");
    }
    let Some(fields) = shown_fields(&r.tool) else {
        return Allow::Withheld("Open it at your desk to see the whole request.");
    };
    let plain = r
        .input
        .as_object()
        .is_some_and(|input| input.keys().all(|k| fields.contains(&k.as_str())));
    let Some(target) = target_of(&r.tool, &r.input).filter(|_| plain) else {
        return Allow::Withheld("Open it at your desk to see the whole request.");
    };
    if r.hidden_chars {
        return Allow::Withheld("It has characters that don't show. Open it at your desk.");
    }
    if !r.truncated && fits(&target) {
        return Allow::Shown;
    }
    if !allow_oversized {
        return Allow::Withheld("Too long to show here. Allow it at your desk.");
    }
    if !r.truncated {
        return Allow::InFile(target);
    }
    // Cut short in the part: only the input in full can go in the file, and
    // only if it is plain too.
    match full {
        Some(f) if !f.truncated && !f.hidden_chars => {
            let plain = f
                .input
                .as_object()
                .is_some_and(|input| input.keys().all(|k| fields.contains(&k.as_str())));
            match target_of(&r.tool, &f.input).filter(|_| plain) {
                Some(whole) => Allow::InFile(whole),
                None => Allow::Withheld("Open it at your desk to see the whole request."),
            }
        }
        Some(f) if f.hidden_chars => {
            Allow::Withheld("It has characters that don't show. Open it at your desk.")
        }
        _ => Allow::Withheld("Too long to send whole. Allow it at your desk."),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::request::bash;

    #[test]
    fn a_short_plain_command_is_shown_whole() {
        assert_eq!(allow(&bash(1, "cargo test"), false, None), Allow::Shown);
        let lines = vec!["echo hi"; FIT_LINES].join("\n");
        assert_eq!(allow(&bash(1, &lines), false, None), Allow::Shown);
        let long = format!("echo {}", "x".repeat(FIT_CHARS - 5));
        assert_eq!(
            allow(&bash(1, &long), true, None),
            Allow::InFile(long.clone())
        );
    }

    #[test]
    fn what_never_gets_allow_from_the_phone() {
        let mut hidden = bash(1, "git push origin main\u{200B}");
        hidden.hidden_chars = true;
        let mut extra = bash(2, "ls");
        extra.input = json!({"command": "ls", "dangerouslyDisableSandbox": true});
        let mut write = bash(3, "x");
        write.tool = "Write".into();
        write.input = json!({"file_path": "/tmp/x", "content": "rm -rf ~"});
        // A plan, even one dressed as a Bash call.
        let mut plan = bash(4, "ls");
        plan.kind = "plan".into();
        for r in [hidden, extra, write, plan] {
            // Not even with allow-oversized.
            assert!(matches!(allow(&r, true, None), Allow::Withheld(_)), "{r:?}");
        }
    }

    #[test]
    fn too_long_is_withheld_unless_allow_oversized_and_the_whole_is_had() {
        let cases = [
            "x".repeat(FIT_CHARS + 1),
            vec!["echo"; FIT_LINES + 1].join("\n"),
            format!("echo {}", "y".repeat(FIT_LINE_CHARS)),
            "echo ```; rm -rf ~".to_owned(),
        ];
        for command in cases {
            let r = bash(1, &command);
            assert!(matches!(allow(&r, false, None), Allow::Withheld(_)));
            assert_eq!(allow(&r, true, None), Allow::InFile(command.clone()));
        }

        // Cut short in the part: the file needs the input in full.
        let mut cut = bash(2, "echo start…");
        cut.truncated = true;
        assert!(matches!(allow(&cut, true, None), Allow::Withheld(_)));
        let whole = format!("echo start {}", "z".repeat(5000));
        let full = Full {
            input: json!({ "command": whole }),
            truncated: false,
            hidden_chars: false,
        };
        assert_eq!(allow(&cut, true, Some(&full)), Allow::InFile(whole));
        assert!(matches!(
            allow(&cut, false, Some(&full)),
            Allow::Withheld(_)
        ));
        for full in [
            Full {
                truncated: true,
                ..full.clone()
            },
            Full {
                hidden_chars: true,
                ..full.clone()
            },
            Full {
                input: json!({"command": "x", "other": 1}),
                ..full.clone()
            },
        ] {
            assert!(matches!(allow(&cut, true, Some(&full)), Allow::Withheld(_)));
        }
    }
}
