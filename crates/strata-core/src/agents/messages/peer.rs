//! Messages between Claude Code sessions (`ListAgents`, `SendMessage`),
//! as a session's transcript has them, and what Claude Code reports of
//! their delivery.
//!
//! - **Incoming:** a `user` entry with `isMeta` when it reached an idle
//!   session (so it began a turn), or a `queued_command` attachment when the
//!   session took it in mid-turn; either way with `origin.kind` `peer`,
//!   `origin.name` (the sender's name), `origin.from` (its address, what a
//!   reply goes to) and `origin.body` (the message). The text around it is
//!   the envelope Claude Code wraps it in for the model,
//!   `<cross-session-message from="…" from-name="…">body</…>`, read only
//!   when `origin` lacks a field. A body that ends in strata's attribution
//!   (`intake_message::MARK`) came from a project's intake on the user's
//!   Send: it is taken out, and the message marked `viaIntake`.
//! - **Hand-backs:** a background subagent's final report comes back the
//!   same way, with `origin.handback` set, `origin.from` the subagent's id,
//!   `origin.name` its type and `handbackReportText` the report.
//! - **Notices:** `[Cross-session idle notice] …` (a session the agent sent
//!   to, and asked about, is idle) and `[Cross-session delivery notice] …`
//!   (it held or refused a message), meta user entries Claude Code writes
//!   for the model. Only that fixed prefix is read; the rest is shown.
//! - **Outgoing:** a `SendMessage` tool call, `{to, message, summary?}`:
//!   `to` is a session's name, a subagent's id, or an address
//!   (`uds:/…`) when it replies. Its result is JSON, `{success, message}`.
//!
//! Every string is untrusted: cleaned and cut like the rest of the stream.

use std::collections::VecDeque;

use serde_json::Value;

use super::markdown;
use super::text::cut_text;
use super::{Body, OUTPUT_MAX, TEXT_MAX};

/// Longest sender, recipient or subagent name kept, in characters.
pub const NAME_MAX: usize = 160;
/// Subagents remembered by id, for naming them ([`Names`]).
const NAMES_MAX: usize = 256;

/// The subagents a transcript launched: id → its `Agent` call's
/// description, so a message to or from one can say which. At most
/// [`NAMES_MAX`], the oldest forgotten first.
#[derive(Debug, Default)]
pub struct Names(VecDeque<(String, String)>);

impl Names {
    pub fn note(&mut self, id: &str, description: &str) {
        let description = one_line(description, NAME_MAX);
        if id.is_empty() || description.is_empty() {
            return;
        }
        self.0.retain(|(i, _)| i != id);
        if self.0.len() >= NAMES_MAX {
            self.0.pop_front();
        }
        self.0.push_back((id.to_owned(), description));
    }

    pub fn get(&self, id: &str) -> Option<&str> {
        self.0
            .iter()
            .rev()
            .find(|(i, _)| i == id)
            .map(|(_, d)| d.as_str())
    }
}

/// The agent id an `Agent` call's result names: `agentId: a1b2…` in its
/// text (Claude Code also has it in the entry's `toolUseResult`).
pub fn launched_agent(result: &str) -> Option<&str> {
    let rest = &result[result.find("agentId: ")? + "agentId: ".len()..];
    let id = &rest[..rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .unwrap_or(rest.len())];
    (!id.is_empty() && id.len() <= 128).then_some(id)
}

/// `text` on one line: whitespace runs made one space, cleaned, cut to
/// `max` characters (with "…").
fn one_line(text: &str, max: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cut_text(&joined, max).0
}

/// The first non-empty line of `text`, on one line, without a markdown
/// heading's marker; " …" when more follows.
fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let line = line.trim_start().trim_start_matches('#').trim_start();
    let more = text.trim().lines().count() > 1;
    let line = one_line(line, max);
    if more && !line.ends_with('…') {
        format!("{line} …")
    } else {
        line
    }
}

/// XML's entities, as Claude Code escapes the envelope's attributes and body.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // By byte: the 12th may fall inside a character, and ';' is ASCII.
        let Some(end) = rest.as_bytes()[..rest.len().min(12)]
            .iter()
            .position(|&b| b == b';')
        else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let c = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The envelope in `text`: its attributes and body, unescaped.
struct Envelope {
    from: Option<String>,
    from_name: Option<String>,
    body: String,
}

fn envelope(text: &str) -> Option<Envelope> {
    for tag in ["cross-session-message", "agent-message"] {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let Some(start) = text.find(&open) else {
            continue;
        };
        let after = &text[start + open.len()..];
        let head_end = after.find('>')?;
        let head = &after[..head_end];
        let body = &after[head_end + 1..];
        let body = &body[..body.rfind(&close).unwrap_or(body.len())];
        let attr = |name: &str| {
            let key = format!(" {name}=\"");
            let at = head.find(&key)? + key.len();
            let end = head[at..].find('"')? + at;
            Some(unescape(&head[at..end]))
        };
        return Some(Envelope {
            from: attr("from"),
            from_name: attr("from-name"),
            body: unescape(body.trim()),
        });
    }
    None
}

/// What a peer `origin` (with the entry's `text`, the envelope) is: a
/// message from another session, or a subagent's hand-back. `mid_turn`:
/// it was taken into a running turn (a `queued_command`), else it began
/// one.
pub fn incoming(origin: &Value, text: &str, mid_turn: bool, names: &Names) -> Option<Body> {
    let field = |f: &str| {
        origin
            .get(f)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    let wrapped = envelope(text);
    if origin.get("handback").and_then(Value::as_bool) == Some(true) {
        let report = field("handbackReportText")
            .map(str::to_owned)
            .or_else(|| field("body").map(str::to_owned))
            .or_else(|| wrapped.as_ref().map(|e| e.body.clone()))
            .unwrap_or_else(|| text.to_owned());
        let who = field("from")
            .or_else(|| field("senderTaskId"))
            .and_then(|id| names.get(id))
            .map(str::to_owned)
            .or_else(|| field("name").map(|n| one_line(n, NAME_MAX)))
            .unwrap_or_else(|| "A subagent".to_owned());
        let (report, truncated) = cut_text(report.trim(), TEXT_MAX);
        let about = first_line(&report, 240);
        let text = if about.is_empty() {
            format!("↩ {who} finished")
        } else {
            format!("↩ {who} finished · {about}")
        };
        let blocks = markdown::render_plain(&report);
        return Some(Body::Notice {
            text,
            status: "handback",
            detail: Some(report).filter(|r| !r.is_empty()),
            blocks: Some(blocks),
            truncated,
        });
    }
    let body = field("body")
        .map(str::to_owned)
        .or_else(|| wrapped.as_ref().map(|e| e.body.clone()))
        .unwrap_or_else(|| text.to_owned());
    let address = field("from")
        .map(str::to_owned)
        .or_else(|| wrapped.as_ref().and_then(|e| e.from.clone()));
    let from = field("name")
        .map(str::to_owned)
        .or_else(|| wrapped.as_ref().and_then(|e| e.from_name.clone()))
        .or_else(|| address.clone())
        .unwrap_or_else(|| "another session".to_owned());
    // Sent from a project's intake on the user's Send: strata's
    // attribution after the text says so (`intake_message`).
    let (body, via_intake) = crate::agents::intake_message::split(&body);
    let (text, truncated) = cut_text(body.trim(), TEXT_MAX);
    let blocks = markdown::render_plain(&text);
    Some(Body::PeerMessage {
        from: one_line(&from, NAME_MAX),
        address: address.map(|a| one_line(&a, 512)),
        text,
        truncated,
        blocks,
        mid_turn,
        via_intake,
    })
}

/// What Claude Code tells a session about the messages it sent, when
/// `text` is one of those notices: a quiet line, and the whole notice
/// behind it. `started`: it began a turn.
pub fn notice(text: &str, started: bool) -> Option<Body> {
    let t = text.trim_start();
    let rest = t.strip_prefix("[Cross-session ")?;
    let close = rest.find(']')?;
    let kind = &rest[..close];
    let said = rest[close + 1..].trim();
    let (status, mark) = match kind {
        "idle notice" => ("idle", "◦"),
        _ if said.to_lowercase().contains("refuse") => ("failed", "✗"),
        _ => ("warn", "⚠"),
    };
    // `"Name", which you asked to be notified about, is idle now — …`
    let idle_name = (status == "idle")
        .then(|| {
            let name = said.strip_prefix('"')?;
            let end = name.find('"')?;
            name[end..]
                .contains("is idle now")
                .then(|| name[..end].to_owned())
        })
        .flatten();
    let line = match idle_name {
        Some(name) => format!("{} is idle now", one_line(&name, NAME_MAX)),
        None => {
            // Worded for the model: the first sentence says what happened,
            // without the address it was sent to.
            let mut s = said.to_owned();
            if let Some(at) = s.find(" (recipient: ") {
                if let Some(end) = s[at..].find(')') {
                    s.replace_range(at..at + end + 1, "");
                }
            }
            let end = s
                .find(". ")
                .map(|i| i + 1)
                .or_else(|| s.find(".\n").map(|i| i + 1))
                .unwrap_or(s.len());
            one_line(&s[..end], 240)
        }
    };
    let started = if started { " · started a turn" } else { "" };
    let (line, _) = cut_text(&format!("{mark} {line}{started}"), 1024);
    let (detail, truncated) = cut_text(t, OUTPUT_MAX);
    Some(Body::Notice {
        text: line,
        status,
        detail: Some(detail),
        blocks: None,
        truncated,
    })
}

/// A `SendMessage` call's line: `→ recipient · what about`, or `↩ reply ·
/// …` when it answers an address. A subagent is named by its `Agent`
/// call's description when `names` knows it.
pub fn send_line(input: &Value, names: &Names) -> String {
    let field = |f: &str| {
        input
            .get(f)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    let to = field("to").unwrap_or("");
    let reply = to.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic())
    });
    let recipient = if reply {
        "↩ reply".to_owned()
    } else if let Some(name) = names.get(to) {
        format!("→ {name}")
    } else if is_agent_id(to) {
        format!("→ subagent {}", &to[..9.min(to.len())])
    } else {
        format!("→ {}", one_line(to, NAME_MAX))
    };
    let about = field("summary")
        .map(|s| one_line(s, 240))
        .or_else(|| field("message").map(|m| first_line(m, 240)));
    match about {
        Some(about) => format!("{recipient} · {about}"),
        None => recipient,
    }
}

/// Whether `to` looks like a subagent's id (`a` and 16 hex digits), not a
/// session's name.
fn is_agent_id(to: &str) -> bool {
    to.len() == 17 && to.starts_with('a') && to[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// A `SendMessage` result as the stream shows it: the sentence it says,
/// and whether it failed (`success: false`). `None`: not its JSON.
pub fn send_result(output: &str) -> Option<(String, bool)> {
    let value: Value = serde_json::from_str(output.trim()).ok()?;
    let success = value.get("success").and_then(Value::as_bool)?;
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or(if success { "Sent." } else { "Not sent." });
    Some((message.to_owned(), !success))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unescapes_entities() {
        assert_eq!(
            unescape("a &lt;b&gt; &amp;&quot;c&#39;&#x41;"),
            "a <b> &\"c'A"
        );
        assert_eq!(unescape("AT&T &bogus; &"), "AT&T &bogus; &");
        // A multibyte character across the 12th byte after '&'.
        assert_eq!(unescape("a &b c d e f…"), "a &b c d e f…");
    }

    #[test]
    fn reads_the_envelope_when_origin_lacks_fields() {
        let text = "Another Claude session sent a message:\n<cross-session-message from=\"uds:/run/x.sock\" from-name=\"api &amp; worker\" from-mode=\"prompting\">\nHi &lt;there&gt;\n</cross-session-message>";
        let body = incoming(&json!({"kind": "peer"}), text, false, &Names::default()).unwrap();
        let Body::PeerMessage {
            from,
            address,
            text,
            mid_turn,
            ..
        } = body
        else {
            panic!("{body:?}")
        };
        assert_eq!(from, "api & worker");
        assert_eq!(address.as_deref(), Some("uds:/run/x.sock"));
        assert_eq!(text, "Hi <there>");
        assert!(!mid_turn);
    }

    #[test]
    fn hand_back_named_by_its_agent_call() {
        let mut names = Names::default();
        names.note("a8553ab5df7801ba5", "Review PR #42");
        let origin = json!({"kind": "peer", "from": "a8553ab5df7801ba5", "name": "general-purpose",
            "handback": true, "body": "[Subagent hand-back] …", "handbackReportText": "PR #42 is open.\n\nDetails."});
        let Some(Body::Notice {
            text,
            status,
            detail,
            blocks,
            ..
        }) = incoming(&origin, "", true, &names)
        else {
            panic!()
        };
        assert_eq!(text, "↩ Review PR #42 finished · PR #42 is open. …");
        assert_eq!(status, "handback");
        assert_eq!(detail.as_deref(), Some("PR #42 is open.\n\nDetails."));
        assert_eq!(blocks.map(|b| b.len()), Some(2));
        // Unknown: its type.
        let Some(Body::Notice { text, .. }) = incoming(&origin, "", true, &Names::default()) else {
            panic!()
        };
        assert!(text.starts_with("↩ general-purpose finished"), "{text}");
    }

    #[test]
    fn notices() {
        let idle = "[Cross-session idle notice] \"Overlay tiles\", which you asked to be notified about, is idle now — it finished a turn at 14:44. Its harness reports: «done».";
        let Some(Body::Notice {
            text,
            status,
            detail,
            ..
        }) = notice(idle, true)
        else {
            panic!()
        };
        assert_eq!(text, "◦ Overlay tiles is idle now · started a turn");
        assert_eq!(status, "idle");
        assert_eq!(detail.as_deref(), Some(idle));
        let held = "[Cross-session delivery notice] Your message to \"api\" (recipient: uds:/run/x.sock) is being held for its user's approval. Do not wait for a reply.";
        let Some(Body::Notice { text, status, .. }) = notice(held, false) else {
            panic!()
        };
        assert_eq!(
            text,
            "⚠ Your message to \"api\" is being held for its user's approval."
        );
        assert_eq!(status, "warn");
        let refused = "[Cross-session delivery notice] \"api\" refused your message.";
        assert!(matches!(
            notice(refused, false),
            Some(Body::Notice {
                status: "failed",
                ..
            })
        ));
        assert!(notice("Another message", false).is_none());
    }

    #[test]
    fn send_lines() {
        let mut names = Names::default();
        names.note("a5267eedef2ebe7cd", "Implement #3");
        let line = |v: Value| send_line(&v, &names);
        assert_eq!(
            line(json!({"to": "api-worker", "summary": "Migration landed", "message": "x"})),
            "→ api-worker · Migration landed"
        );
        assert_eq!(
            line(json!({"to": "uds:/run/x.sock", "message": "Done.\nMore."})),
            "↩ reply · Done. …"
        );
        assert_eq!(
            line(json!({"to": "a5267eedef2ebe7cd", "summary": "Fix it"})),
            "→ Implement #3 · Fix it"
        );
        assert_eq!(
            line(json!({"to": "a84683509d861ae73", "summary": "Rebase"})),
            "→ subagent a84683509 · Rebase"
        );
    }

    #[test]
    fn send_results_and_launches() {
        assert_eq!(
            send_result(r#"{"success":false,"message":"Agent a85 was stopped."}"#),
            Some(("Agent a85 was stopped.".to_owned(), true))
        );
        assert_eq!(send_result("plain"), None);
        assert_eq!(
            launched_agent(
                "Async agent launched successfully.\nagentId: a40f28a42f1454a69 (internal ID)"
            ),
            Some("a40f28a42f1454a69")
        );
        assert_eq!(launched_agent("nothing"), None);
    }
}
