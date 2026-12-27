//! A session's conversation from Claude Code's transcript.
//!
//! The transcript is a JSON Lines file Claude Code appends to as the
//! session goes: one entry per prompt, per content block of each reply, per
//! tool result, plus bookkeeping of its own (titles, API requests, file
//! snapshots). Only `user` and `assistant` entries of the main thread are
//! read here; everything else, and any field not named below, is ignored,
//! since the format is Claude Code's own and changes between versions.
//! The fixtures under `agents/fixtures/claude-code/transcript/` are
//! synthetic.
//!
//! Also read: `attachment` entries of `attachment.type` `queued_command`:
//! a prompt sent while a turn ran, which the turn took in (Claude Code
//! writes no `user` entry for it). Its `prompt` is the text, `source_uuid`
//! the uuid it was sent with, and `commandMode` `task-notification` marks a
//! background task's notification. A prompt's `uuid`
//! (`Body::Prompt::uuid`) is that `source_uuid`, or a user entry's own
//! `uuid`, which is the one it was sent with.
//!
//! Also read: `origin.kind` of a user entry (a background task's
//! `<task-notification>` is told by it, not by its text; another
//! session's message or a subagent's report is `peer`, read with the rest
//! of `origin` by [`peer`]), the text of a meta user entry that starts
//! `[Cross-session ` (Claude Code's news of a message the agent sent,
//! [`peer::notice`]), and `system`
//! entries of `subtype` `local_command` (a slash command's output, as
//! `content`, in `<local-command-stdout>`/`<local-command-stderr>`).
//!
//! Also read: a compaction's summary, a user entry marked
//! `isCompactSummary`, shown as one folded line ([`compact_summary`]).
//! Claude Code writes a `system` entry of `subtype` `compact_boundary` just
//! before it; with no marker, the first user entry after a boundary is the
//! summary if it opens with Claude Code's sentence for one.
//!
//! Also read: what the user answered to a plan, from its `ExitPlanMode`
//! result (#530): strata answers the call for them, so no prompt of
//! theirs is written ([`plan_reply`]).
//!
//! Read: `type`, `uuid`, `timestamp`, `isSidechain`, `isMeta`, and
//! `message.content`: a string, or blocks of type `text`, `tool_use` (`id`,
//! `name`, `input`) and `tool_result` (`tool_use_id`, `content`,
//! `is_error`).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::super::approve::after_message;
use super::super::archive::split_strata;
use super::super::attachment::{self, Sent};
use super::super::claude_code::describe_tool;
use super::super::design::split_block;
use super::super::receipts;
use super::super::requests::KEEP_PLANNING;
use super::super::review_notes::split_block as split_review_block;
use super::super::spend::transcript::parse_timestamp;
use super::code::{self, Call, Calls};
use super::highlight::Span;
use super::markdown;
use super::peer;
use super::text::{bounded_value, clean_value, cut_bytes, cut_input, cut_text, hides_text};
use super::{Body, Item, HISTORY_HIGHLIGHT, INPUT_MAX_BYTES, OUTPUT_MAX, TEXT_MAX};

/// The most a full tool call (`agent.messages.full`) sends of its output,
/// and of its input, in bytes: under the socket's 1 MiB line together.
const FULL_OUTPUT_MAX: usize = 512 * 1024;
const FULL_INPUT_MAX: usize = 256 * 1024;

/// Where a session's transcript is: the path its hooks named, or Claude
/// Code's own place for it, `<config>/projects/<cwd, every character but
/// letters and digits made ->/<session>.jsonl`, or failing that any
/// `<config>/projects/*/<session>.jsonl` (a cwd Claude Code shortened or
/// resolved differently). `<config>` is `$CLAUDE_CONFIG_DIR`, then
/// `~/.claude`.
#[derive(Debug, Clone, Default)]
pub struct Locator {
    pub session: String,
    pub cwd: Option<String>,
    pub recorded: Option<PathBuf>,
    pub config_dirs: Vec<PathBuf>,
}

impl Locator {
    /// The transcript's path, if it exists. `search` also looks through
    /// every project directory, which costs a directory listing.
    pub fn locate(&self, search: bool) -> Option<PathBuf> {
        if let Some(p) = self.recorded.as_ref().filter(|p| p.is_file()) {
            return Some(p.clone());
        }
        // The session id names a file: nothing that could climb out.
        let safe = !self.session.is_empty()
            && self.session.len() <= 128
            && self
                .session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !safe {
            return None;
        }
        let file = format!("{}.jsonl", self.session);
        for dir in &self.config_dirs {
            let projects = dir.join("projects");
            if let Some(cwd) = &self.cwd {
                let name: String = cwd
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                let p = projects.join(name).join(&file);
                if p.is_file() {
                    return Some(p);
                }
            }
            if !search {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&projects) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path().join(&file);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }
}

/// The configuration directories Claude Code may use, as this process's
/// environment says.
pub fn config_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(home).join(".claude");
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

/// What a user entry's text is: a prompt, an interruption, or Claude Code's
/// own bookkeeping (a local command's output), which is not shown.
fn prompt(text: &str) -> Option<Body> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if t.starts_with("[Request interrupted by user") {
        return Some(Body::Interrupted {});
    }
    // A slash command: `/compact keep the tests`.
    // A resumed idea's snapshot goes after its arguments.
    if let Some(name) = between(t, "<command-name>", "</command-name>") {
        let args = between(t, "<command-args>", "</command-args>").unwrap_or("");
        let (args, receipts) = receipts::split(args);
        let (args, strata) = split_strata(&args);
        let (text, truncated) =
            cut_text(format!("{} {}", name.trim(), args.trim()).trim(), TEXT_MAX);
        return Some(Body::Prompt {
            text,
            truncated,
            blocks: Vec::new(),
            design_notes: None,
            design_approved: None,
            review_notes: None,
            strata,
            receipts,
            via: None,
            uuid: None,
            attachments: Vec::new(),
            session_refs: Vec::new(),
        });
    }
    if t.starts_with("<local-command-")
        || t.starts_with("<command-message>")
        || t.starts_with("<bash-stdout>")
        || t.starts_with("<bash-stderr>")
    {
        return None;
    }
    // A shell command run with `!`.
    if let Some(command) = between(t, "<bash-input>", "</bash-input>") {
        let (command, receipts) = receipts::split(command);
        let (command, strata) = split_strata(&command);
        let (text, truncated) = cut_text(&format!("!{}", command.trim_end()), TEXT_MAX);
        return Some(Body::Prompt {
            text,
            truncated,
            blocks: Vec::new(),
            design_notes: None,
            design_approved: None,
            review_notes: None,
            strata,
            receipts,
            via: None,
            uuid: None,
            attachments: Vec::new(),
            session_refs: Vec::new(),
        });
    }
    // strata's notes on intake's cards (`agents/receipts.rs`) and what
    // else strata added (a resumed idea's snapshot, a request to park),
    // shown as lines, not text; then design and review notes strata
    // added (`agents/design.rs`, `agents/review_notes.rs`), split off to
    // show as cards; a block that does not read back stays in the text.
    let (text, receipts) = receipts::split(text);
    let (text, session_refs) = crate::agents::session_refs::split(&text);
    let (text, strata) = split_strata(&text);
    // An approval (agents/approve.rs) carries its marker last.
    let (text, design_approved) = match crate::agents::approve::split_marker(text) {
        Some((rest, approved)) => (rest, Some(Box::new(approved))),
        None => (text.to_owned(), None),
    };
    let (text, design_notes) = match split_block(&text) {
        Some((rest, notes)) => (rest, Some(notes)),
        None => (text, None),
    };
    let (text, review_notes) = match split_review_block(&text) {
        Some((rest, notes)) => (rest, Some(notes)),
        None => (text, None),
    };
    let (text, phone) = crate::agents::phone::split(&text);
    let (text, truncated) = cut_text(&text, TEXT_MAX);
    let blocks = markdown::render_prompt(&text);
    Some(Body::Prompt {
        text,
        truncated,
        blocks,
        design_notes,
        design_approved,
        review_notes,
        strata,
        receipts,
        via: phone.then_some(crate::agents::phone::Via::Phone),
        uuid: None,
        attachments: Vec::new(),
        session_refs,
    })
}

/// The most attachments one prompt item lists (a prompt from elsewhere
/// may carry any number of images).
const MAX_CHIPS: usize = 32;

/// A user entry's attachments ([`super::super::attachment`]): each
/// `<attachment>` marker block, and each image block that no image marker
/// named just before it; and which blocks they were, so they are not
/// read as text too. At most [`MAX_CHIPS`] are kept; the rest are still
/// not read as text.
fn attachments_in(blocks: &[Value]) -> (Vec<Sent>, Vec<bool>) {
    let mut found = Vec::new();
    let keep = |found: &mut Vec<Sent>, sent: Sent| {
        if found.len() < MAX_CHIPS {
            found.push(sent);
        }
    };
    let mut taken = vec![false; blocks.len()];
    let mut named_image = false;
    for (i, block) in blocks.iter().enumerate() {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                let marker = block
                    .get("text")
                    .and_then(Value::as_str)
                    .and_then(attachment::parse_marker);
                named_image = false;
                if let Some(sent) = marker {
                    named_image = sent.kind == attachment::Kind::Image;
                    keep(&mut found, sent);
                    taken[i] = true;
                }
            }
            Some("image") => {
                if !named_image {
                    keep(&mut found, attachment::unnamed_image(block));
                }
                named_image = false;
                taken[i] = true;
            }
            _ => named_image = false,
        }
    }
    (found, taken)
}

/// Puts `found` on the first prompt in `items`, or, with none (a prompt of
/// attachments alone), on a new one with no text, at `id`.
fn attach_to_prompt(items: &mut Vec<Item>, found: Vec<Sent>, id: String, at: i64) {
    if found.is_empty() {
        return;
    }
    for item in items.iter_mut() {
        if let Body::Prompt { attachments, .. } = &mut item.body {
            *attachments = found;
            return;
        }
    }
    items.push(Item {
        id,
        at,
        body: Body::Prompt {
            text: String::new(),
            truncated: false,
            blocks: Vec::new(),
            design_notes: None,
            design_approved: None,
            review_notes: None,
            strata: None,
            receipts: Vec::new(),
            via: None,
            uuid: None,
            attachments: found,
            session_refs: Vec::new(),
        },
    });
}

/// What a user entry of a kind Claude Code itself wrote (its `origin.kind`,
/// when that is not you) is: a finished background task as a quiet line, or
/// any other origin labelled. Only the few fields a notification has are
/// read from the text, which is never trusted.
fn notice(origin: &str, text: &str) -> Option<Body> {
    let field = |name: &str| {
        between(text, &format!("<{name}>"), &format!("</{name}>"))
            .map(|v| cut_text(v.trim(), usize::MAX).0)
            .filter(|v| !v.is_empty())
    };
    if origin == "task-notification" {
        let status = field("status");
        let failed = status
            .as_deref()
            .is_some_and(|s| matches!(s, "failed" | "killed" | "error" | "stopped"));
        let line = field("summary").unwrap_or_else(|| {
            format!(
                "Background task {}",
                status.as_deref().unwrap_or("finished")
            )
        });
        let mut detail = Vec::new();
        for (label, name) in [
            ("Task", "task-id"),
            ("Status", "status"),
            ("Output", "output-file"),
        ] {
            if let Some(v) = field(name) {
                detail.push(format!("{label}: {v}"));
            }
        }
        let (text, cut) = cut_text(&format!("{} {line}", if failed { "✗" } else { "✓" }), 1024);
        let (detail, cut2) = cut_text(&detail.join("\n"), OUTPUT_MAX);
        return Some(Body::Notice {
            text,
            status: if failed { "failed" } else { "done" },
            detail: Some(detail).filter(|d| !d.is_empty()),
            blocks: None,
            truncated: cut || cut2,
        });
    }
    // Some other origin (a channel, a hook, a scheduled prompt): say so,
    // with what it said one click away.
    let (label, _) = cut_text(origin, 64);
    let (detail, truncated) = cut_text(text.trim(), OUTPUT_MAX);
    Some(Body::Notice {
        text: format!("Message from {label}"),
        status: "info",
        detail: Some(detail).filter(|d| !d.is_empty()),
        blocks: None,
        truncated,
    })
}

/// How Claude Code opens a compaction's summary.
const COMPACT_OPENING: &str = "This session is being continued from a previous conversation";

/// A compaction's summary: one folded line, opening to the summary as
/// markdown. The text is not trusted; all that is taken off is Claude
/// Code's opening paragraph and the `<system-reminder>` it wraps the tools
/// used in, when they lead.
fn compact_summary(text: &str) -> Body {
    let mut rest = text.trim_start();
    if rest.starts_with(COMPACT_OPENING) {
        // Its line only: a summary on one line stays whole.
        if let Some((_, r)) = rest.split_once('\n') {
            rest = r.trim_start();
        }
    }
    if rest.starts_with("<system-reminder>") {
        if let Some((_, r)) = rest.split_once("</system-reminder>") {
            rest = r.trim_start();
        }
    }
    let (detail, truncated) = cut_text(rest.trim_end(), TEXT_MAX);
    let blocks = Some(markdown::render_plain(&detail)).filter(|b| !b.is_empty());
    Body::Notice {
        text: "Conversation compacted".to_owned(),
        status: "compacted",
        detail: Some(detail).filter(|d| !d.is_empty()),
        blocks,
        truncated,
    }
}

/// A local command's output: stdout, then stderr, each without its
/// wrapper. `None` when it printed nothing.
fn command_output(content: &str) -> Option<Body> {
    let out = between(content, "<local-command-stdout>", "</local-command-stdout>");
    let err = between(content, "<local-command-stderr>", "</local-command-stderr>");
    let both;
    let text = match (out, err) {
        (None, None) => content,
        (Some(o), None) => o,
        (None, Some(e)) => e,
        (Some(o), Some(e)) => {
            both = format!("{}\n{}", o.trim_end(), e.trim_start());
            &both
        }
    };
    let text = text.trim_matches(|c| c == '\n' || c == '\r');
    if text.trim().is_empty() {
        return None;
    }
    let (output, truncated) = cut_text(text, OUTPUT_MAX);
    Some(Body::CommandOutput {
        output,
        is_error: err.is_some_and(|e| !e.trim().is_empty()),
        truncated,
    })
}

/// A tool result's content as text: a string, or its text blocks.
fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| match b.get("type").and_then(Value::as_str) {
                Some("text") => b.get("text").and_then(Value::as_str).map(str::to_owned),
                Some("image") => Some("[image]".to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The main thread's `user` or `assistant` entry in `line` (or a local
/// command's output, or a queued prompt the turn took in), or `None`.
fn entry(line: &str) -> Option<Value> {
    // Most lines are bookkeeping; skip them before parsing.
    if !line.contains("\"user\"")
        && !line.contains("\"assistant\"")
        && !line.contains("local_command")
        && !line.contains("\"queued_command\"")
        && !line.contains("\"compact_boundary\"")
    {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    let kind = entry.get("type")?.as_str()?;
    if !matches!(kind, "user" | "assistant" | "system" | "attachment") {
        return None;
    }
    if kind == "attachment"
        && entry
            .get("attachment")
            .and_then(|a| a.get("type"))
            .and_then(Value::as_str)
            != Some("queued_command")
    {
        return None;
    }
    // A system entry matters only as a local command's output, or as a
    // compaction's boundary.
    if kind == "system"
        && !matches!(
            entry.get("subtype").and_then(Value::as_str),
            Some("local_command" | "compact_boundary")
        )
    {
        return None;
    }
    let flag = |f: &str| entry.get(f).and_then(Value::as_bool) == Some(true);
    // Helper agents' threads, and text Claude Code adds for the model,
    // but for a task's notification, a message from another session (or
    // a subagent's report) and news of a message the agent sent, each of
    // which begins a turn, and a compaction's summary.
    let shown = matches!(
        entry
            .get("origin")
            .and_then(|o| o.get("kind"))
            .and_then(Value::as_str),
        Some("task-notification" | "peer")
    ) || flag("isCompactSummary")
        || first_text(&entry).is_some_and(|t| t.trim_start().starts_with("[Cross-session "));
    if flag("isSidechain") || (flag("isMeta") && !shown) {
        return None;
    }
    Some(entry)
}

/// A user entry's text: its content when that is a string, else its first
/// text block.
fn first_text(entry: &Value) -> Option<&str> {
    match entry.get("message")?.get("content")? {
        Value::String(s) => Some(s),
        Value::Array(blocks) => blocks
            .iter()
            .find(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .and_then(|b| b.get("text"))
            .and_then(Value::as_str),
        _ => None,
    }
}

/// The items one transcript line holds. `fallback_id` names an entry with
/// no `uuid`; `now` dates one with no `timestamp`. `calls` are the Read
/// calls read so far, for their results' colours ([`code`]). Code is
/// highlighted, which can be slow: call it off the async runtime.
pub fn items(line: &str, fallback_id: &str, now: i64, calls: &mut Calls) -> Vec<Item> {
    let mut items = parse(line, fallback_id, now, calls);
    for item in &mut items {
        code::highlight(&mut item.body, markdown::MAX_HIGHLIGHT);
    }
    items
}

/// [`items`] without highlighting: [`code::highlight`] adds it.
fn parse(line: &str, fallback_id: &str, now: i64, calls: &mut Calls) -> Vec<Item> {
    let Some(entry) = entry(line) else {
        return Vec::new();
    };
    let uuid = entry
        .get("uuid")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty() && u.len() <= 128)
        .unwrap_or(fallback_id);
    let at = entry
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_timestamp)
        .unwrap_or(now);
    let kind = entry.get("type").and_then(Value::as_str);
    // A compaction: its boundary shows nothing, and its summary one line.
    if kind == Some("system")
        && entry.get("subtype").and_then(Value::as_str) == Some("compact_boundary")
    {
        calls.after_compaction = true;
        return Vec::new();
    }
    if kind == Some("user") {
        let after_boundary = std::mem::take(&mut calls.after_compaction);
        let text = first_text(&entry);
        let marked = entry.get("isCompactSummary").and_then(Value::as_bool) == Some(true);
        let unmarked = after_boundary
            && entry.get("isCompactSummary").is_none()
            && text.is_some_and(|t| t.trim_start().starts_with(COMPACT_OPENING));
        if marked || unmarked {
            return vec![Item {
                id: format!("{uuid}:0"),
                at,
                body: compact_summary(text.unwrap_or("")),
            }];
        }
    }
    let content = if kind == Some("system") {
        entry.get("content")
    } else {
        entry.get("message").and_then(|m| m.get("content"))
    };
    let user = kind == Some("user");
    let meta = entry.get("isMeta").and_then(Value::as_bool) == Some(true);
    // Who wrote a user entry, if not you: `origin.kind`.
    let origin = entry
        .get("origin")
        .and_then(|o| o.get("kind"))
        .and_then(Value::as_str)
        .filter(|k| !matches!(*k, "" | "user" | "human"));
    // What a user entry's text is: a message from another session (which
    // began a turn), news of one the agent sent, Claude Code's notice, or
    // your prompt.
    let user_text = |text: &str, calls: &Calls| match origin {
        Some("peer") => peer::incoming(&entry["origin"], text, false, &calls.names),
        Some(o) => notice(o, text),
        None if meta => peer::notice(text, true),
        None => prompt(text),
    };
    let mut out = Vec::new();
    let mut push = |i: usize, mut body: Body| {
        if let Body::Prompt { uuid: sent, .. } = &mut body {
            *sent = Some(clean_id(Some(uuid)));
        }
        out.push(Item {
            id: format!("{uuid}:{i}"),
            at,
            body,
        })
    };
    if kind == Some("attachment") {
        if let Some(body) = queued_command(&entry, calls) {
            out.push(Item {
                id: format!("{uuid}:0"),
                at,
                body,
            });
        }
        return out;
    }
    match content {
        Some(Value::String(text)) if kind == Some("system") => {
            if let Some(body) = command_output(text) {
                push(0, body);
            }
        }
        Some(Value::String(text)) if user => {
            if let Some(body) = user_text(text, calls) {
                push(0, body);
            }
        }
        Some(Value::Array(blocks)) => {
            // What the user said in answer to a plan, each after its
            // result.
            let mut replies = Vec::new();
            // Only your prompts carry attachments.
            let (found, taken) = if user && origin.is_none() && !meta {
                attachments_in(blocks)
            } else {
                (Vec::new(), vec![false; blocks.len()])
            };
            let first = taken.iter().position(|&t| t).unwrap_or(0);
            for (i, block) in blocks.iter().enumerate() {
                if taken[i] {
                    continue;
                }
                let field = |f: &str| block.get(f).and_then(Value::as_str);
                match (user, field("type")) {
                    (true, Some("text")) => {
                        let body = field("text").and_then(|t| user_text(t, calls));
                        if let Some(body) = body {
                            push(i, body);
                        }
                    }
                    (true, Some("tool_result")) => {
                        let mut text = result_text(block.get("content"));
                        let mut is_error =
                            block.get("is_error").and_then(Value::as_bool) == Some(true);
                        let mut lang = None;
                        let mut plan = false;
                        match calls.take_call(field("tool_use_id").unwrap_or("")) {
                            Some(Call::Read(l)) => lang = Some(l),
                            Some(Call::Plan) => plan = true,
                            // A sub-agent's id, to name it in messages.
                            Some(Call::Agent(description)) => {
                                if let Some(id) = peer::launched_agent(&text) {
                                    calls.names.note(id, &description);
                                }
                            }
                            // What it says, not its JSON.
                            Some(Call::Send) => {
                                if let Some((said, failed)) = peer::send_result(&text) {
                                    text = said;
                                    is_error |= failed;
                                }
                            }
                            None => {}
                        }
                        let (output, truncated) = cut_text(&text, OUTPUT_MAX);
                        push(
                            i,
                            Body::ToolResult {
                                tool_use_id: clean_id(field("tool_use_id")),
                                output,
                                is_error,
                                truncated,
                                spans: None,
                                // An error is not the file.
                                lang: lang.filter(|_| !is_error),
                            },
                        );
                        let approve = calls.approve_message.as_deref();
                        if let Some(body) = plan_reply(&text, is_error, plan, approve) {
                            replies.push(Item {
                                id: format!("{uuid}:{i}:reply"),
                                at,
                                body,
                            });
                        }
                    }
                    (false, Some("text")) => {
                        let text = field("text").unwrap_or("");
                        if text.trim().is_empty() {
                            continue;
                        }
                        let (text, truncated) = cut_text(text, TEXT_MAX);
                        let blocks = markdown::render_plain(&text);
                        push(
                            i,
                            Body::Reply {
                                text,
                                truncated,
                                blocks,
                            },
                        );
                    }
                    (false, Some("tool_use")) => {
                        let tool = field("name").unwrap_or("tool");
                        let input = block.get("input").cloned().unwrap_or(Value::Null);
                        calls.note(field("id").unwrap_or(""), tool, &input);
                        let mut body = tool_call(field("id"), tool, &input);
                        if let Body::ToolCall {
                            summary,
                            message_blocks,
                            ..
                        } = &mut body
                        {
                            if tool == "SendMessage" {
                                *summary =
                                    cut_input(&peer::send_line(&input, &calls.names), 1024).0;
                                *message_blocks = input
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .map(|m| markdown::render_plain(&cut_text(m, TEXT_MAX).0));
                            }
                        }
                        push(i, body);
                    }
                    _ => {}
                }
            }
            attach_to_prompt(&mut out, found, format!("{uuid}:{first}"), at);
            for item in &mut out {
                if let Body::Prompt { uuid: sent, .. } = &mut item.body {
                    *sent = Some(clean_id(Some(uuid)));
                }
            }
            // Each reply after its result. It was sent with no prompt of
            // its own: it has no uuid.
            for reply in replies {
                let result = reply.id.strip_suffix(":reply").unwrap_or_default();
                let at = out
                    .iter()
                    .position(|i| i.id == result)
                    .map_or(out.len(), |a| a + 1);
                out.insert(at, reply);
            }
        }
        _ => {}
    }
    out
}

/// What the user said in answer to a plan (#530), as their prompt, from
/// the plan's tool result: strata answers `ExitPlanMode` (`plan`, as far
/// as the calls read tell) for them, and no prompt of theirs is in the
/// transcript. Keep planning denies it with their reply after
/// [`KEEP_PLANNING`]; Approve adds their words to the plan after the
/// approval's message (`approve`, the config's, else the one strata
/// builds: [`after_message`]). Either may carry the design's notes and
/// an approval's marker, split off as a prompt's are. `None` when it
/// carried nothing of the user's.
fn plan_reply(text: &str, is_error: bool, plan: bool, approve: Option<&str>) -> Option<Body> {
    let words = if is_error {
        text.strip_prefix(KEEP_PLANNING)
            .filter(|rest| rest.is_empty() || rest.starts_with("\n\n"))?
    } else if plan || text.starts_with("User has approved your plan") {
        &text[after_message(text, approve)?..]
    } else {
        return None;
    };
    match prompt(words.trim())? {
        // An approval's marker alone: the user said nothing.
        Body::Prompt {
            ref text,
            ref design_notes,
            ..
        } if text.is_empty() && design_notes.is_none() => None,
        body @ Body::Prompt { .. } => Some(body),
        // Text that reads as Claude Code's own (an interruption).
        _ => None,
    }
}

/// A queued prompt a turn took in (a `queued_command` attachment): a
/// prompt with the uuid it was sent with, a message from another session
/// (or a subagent's report), or a notice when Claude Code sent it.
fn queued_command(entry: &Value, calls: &Calls) -> Option<Body> {
    let attachment = entry.get("attachment")?;
    let mut found = Vec::new();
    let text = match attachment.get("prompt") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => {
            let (sent, taken) = attachments_in(blocks);
            found = sent;
            let rest: Vec<Value> = blocks
                .iter()
                .zip(&taken)
                .filter(|(_, &t)| !t)
                .map(|(b, _)| b.clone())
                .collect();
            result_text(Some(&Value::Array(rest)))
        }
        _ => return None,
    };
    let field = |f: &str| attachment.get(f).and_then(Value::as_str);
    let origin_value = attachment.get("origin").or_else(|| entry.get("origin"));
    let origin = origin_value
        .and_then(|o| o.get("kind"))
        .and_then(Value::as_str)
        .filter(|k| !matches!(*k, "" | "user" | "human"));
    let origin = match field("commandMode") {
        Some("task-notification") => Some("task-notification"),
        Some("prompt") | None => origin,
        // A mode not known here (bash, ...): not shown, as before.
        Some(_) => return None,
    };
    match origin {
        Some("peer") => peer::incoming(origin_value?, &text, true, &calls.names),
        Some(o) => notice(o, &text),
        None if text.trim_start().starts_with("[Cross-session ") => peer::notice(&text, false),
        None => {
            let mut body = match prompt(&text) {
                Some(body) => body,
                None if !found.is_empty() => Body::Prompt {
                    text: String::new(),
                    truncated: false,
                    blocks: Vec::new(),
                    design_notes: None,
                    design_approved: None,
                    review_notes: None,
                    strata: None,
                    receipts: Vec::new(),
                    via: None,
                    uuid: None,
                    attachments: Vec::new(),
                    session_refs: Vec::new(),
                },
                None => return None,
            };
            if let Body::Prompt {
                attachments: carried,
                ..
            } = &mut body
            {
                *carried = found;
            }
            if let Body::Prompt { uuid, .. } = &mut body {
                *uuid = field("source_uuid")
                    .filter(|u| !u.is_empty() && u.len() <= 128)
                    .map(|u| clean_id(Some(u)));
            }
            Some(body)
        }
    }
}

fn clean_id(id: Option<&str>) -> String {
    cut_text(id.unwrap_or(""), 256).0
}

/// One tool call as the stream shows it: its input's strings cut short,
/// and its code fields (not highlighted yet: [`code::highlight`]).
pub fn tool_call(id: Option<&str>, tool: &str, input: &Value) -> Body {
    let (shown, truncated) = bounded_value(input, INPUT_MAX_BYTES);
    let code = code::fields(tool, &shown);
    Body::ToolCall {
        tool_use_id: clean_id(id),
        tool: cut_text(tool, 256).0,
        summary: cut_input(&describe_tool(tool, input), 1024).0,
        input: shown,
        truncated,
        code,
        message_blocks: None,
    }
}

/// The complete lines of `path` from `offset` on, each with its offset, and
/// the offset after them. A line still being written is left for later.
pub fn lines_from(path: &Path, offset: u64) -> std::io::Result<(Vec<(u64, String)>, u64)> {
    let (text, end) = super::super::spend::transcript::read_from(path, offset)?;
    let mut at = offset;
    let mut lines = Vec::new();
    for line in text.split_inclusive('\n') {
        lines.push((at, line.trim_end().to_owned()));
        at += line.len() as u64;
    }
    Ok((lines, end))
}

/// The items of `path` before `end`: the last `keep`, and how many came
/// before them. Only the code among the newest `shown` items is highlighted
/// (what a subscriber asked to be sent: replies, tool calls, Read output),
/// newest first, and within [`HISTORY_HIGHLIGHT`] bytes of code in all;
/// older code stays plain. The Read calls read are noted in `calls`.
pub fn history(
    path: &Path,
    end: u64,
    keep: usize,
    shown: usize,
    now: i64,
    calls: &mut Calls,
) -> (VecDeque<Item>, usize) {
    let mut items = VecDeque::new();
    let mut omitted = 0;
    let Ok(mut file) = std::fs::File::open(path) else {
        return (items, 0);
    };
    let reader = BufReader::new((&mut file).take(end));
    let mut at = 0u64;
    for line in reader.split(b'\n') {
        let Ok(bytes) = line else { break };
        let len = bytes.len() as u64 + 1;
        let line = String::from_utf8_lossy(&bytes);
        for item in parse(&line, &format!("line-{at}"), now, calls) {
            items.push_back(item);
            if items.len() > keep {
                items.pop_front();
                omitted += 1;
            }
        }
        at += len;
    }
    let mut left = HISTORY_HIGHLIGHT;
    for item in items.iter_mut().rev().take(shown) {
        if left == 0 {
            break;
        }
        left -= code::highlight(&mut item.body, left);
    }
    (items, omitted)
}

/// A conversation's turns as text, from its transcript `path`: each
/// prompt (`true`) and reply (`false`), cleaned and cut as the stream has
/// them, in order. Tool calls and their output, notices and command output
/// are left out. What the intake archive keeps ([`super::super::archive`]).
pub fn turns(path: &Path) -> std::io::Result<Vec<(bool, String)>> {
    let file = std::fs::File::open(path)?;
    let mut calls = Calls::default();
    let mut out = Vec::new();
    for (n, line) in BufReader::new(file).split(b'\n').enumerate() {
        let line = String::from_utf8_lossy(&line?).into_owned();
        for item in parse(&line, &format!("line-{n}"), 0, &mut calls) {
            push_turn(&mut out, item.body);
        }
    }
    Ok(out)
}

/// A prompt's or a reply's turn, as [`turns`] lists them. strata's notes
/// on intake's cards that a prompt carried ([`super::super::receipts`])
/// follow it as turns of their own, not the user's: their archive lines
/// (`GitHub: Filed #352 "…" (url)`), so the archive and history search
/// keep them.
fn push_turn(out: &mut Vec<(bool, String)>, body: Body) {
    match body {
        Body::Prompt { text, receipts, .. } => {
            out.push((true, text));
            out.extend(receipts.iter().map(|r| (false, r.archive_line())));
        }
        Body::Reply { text, .. } => out.push((false, text)),
        _ => {}
    }
}

/// [`turns`] of the complete lines from byte `offset` on, and the offset
/// after them (a line still being written is left for later). For reading
/// a growing transcript a turn at a time (`conversations`).
pub fn turns_from(path: &Path, offset: u64) -> std::io::Result<(Vec<(bool, String)>, u64)> {
    let (lines, end) = lines_from(path, offset)?;
    let mut calls = Calls::default();
    let mut out = Vec::new();
    for (at, line) in lines {
        for item in parse(&line, &format!("line-{at}"), 0, &mut calls) {
            push_turn(&mut out, item.body);
        }
    }
    Ok((out, end))
}

/// [`items`] for the line at byte `offset`.
pub fn items_at(line: &str, offset: u64, now: i64, calls: &mut Calls) -> Vec<Item> {
    items(line, &format!("line-{offset}"), now, calls)
}

/// One tool call in full (`agent.messages.full`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Full {
    pub tool_use_id: String,
    pub tool: Option<String>,
    /// Its input, as the tool got it; `null` if the transcript does not
    /// have the call.
    pub input: Value,
    /// Its result, `null` until there is one.
    pub output: Option<String>,
    pub is_error: bool,
    /// Even so, something was cut: the output past 512 KiB, or the input's
    /// strings past 256 KiB in all.
    pub truncated: bool,
    /// The input as the tool got it has characters that draw as nothing or
    /// out of order (`text::hides_text`), which `input` no longer shows:
    /// no surface offers Allow for it.
    pub hidden_chars: bool,
    /// The input's fields that are code, with their colours, as a
    /// `toolCall` has them ([`code`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<code::Code>,
    /// A Read's output coloured in its file's language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spans: Option<Vec<Span>>,
}

/// Finds the call `tool_use_id` in the transcript `path`, and its result.
pub fn full(path: &Path, tool_use_id: &str) -> std::io::Result<Option<Full>> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(0))?;
    let mut found: Option<Full> = None;
    let needle = serde_json::to_string(tool_use_id).unwrap_or_default();
    for line in BufReader::new(file).split(b'\n') {
        let line = String::from_utf8_lossy(&line?).into_owned();
        if !line.contains(&needle) {
            continue;
        }
        let Some(entry) = entry(&line) else { continue };
        let blocks = entry
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array);
        for block in blocks.into_iter().flatten() {
            let field = |f: &str| block.get(f).and_then(Value::as_str);
            let full = found.get_or_insert_with(|| Full {
                tool_use_id: tool_use_id.to_owned(),
                tool: None,
                input: Value::Null,
                output: None,
                is_error: false,
                truncated: false,
                hidden_chars: false,
                code: Vec::new(),
                spans: None,
            });
            match field("type") {
                Some("tool_use") if field("id") == Some(tool_use_id) => {
                    full.tool = field("name").map(|n| cut_text(n, 256).0);
                    let input = block.get("input").cloned().unwrap_or(Value::Null);
                    full.hidden_chars = hides_text(&input);
                    let mut cut = false;
                    let whole = clean_value(&input, usize::MAX, &mut cut);
                    if whole.to_string().len() <= FULL_INPUT_MAX {
                        full.input = whole;
                    } else {
                        let (input, _) = bounded_value(&input, FULL_INPUT_MAX);
                        full.input = input;
                        full.truncated = true;
                    }
                }
                Some("tool_result") if field("tool_use_id") == Some(tool_use_id) => {
                    let (text, _) = cut_text(&result_text(block.get("content")), usize::MAX);
                    let (output, cut) = cut_bytes(&text, FULL_OUTPUT_MAX);
                    full.output = Some(output);
                    full.truncated |= cut;
                    full.is_error = block.get("is_error").and_then(Value::as_bool) == Some(true);
                }
                _ => {}
            }
        }
    }
    let mut found = found.filter(|f| f.tool.is_some() || f.output.is_some());
    if let Some(full) = &mut found {
        let tool = full.tool.as_deref().unwrap_or("");
        let output = full.output.as_deref().filter(|_| !full.is_error);
        (full.code, full.spans) = code::highlight_full(tool, &full.input, output);
    }
    Ok(found)
}
