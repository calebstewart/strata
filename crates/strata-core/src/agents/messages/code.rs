//! Code in tool calls, coloured by syntax: the code a tool is given (a
//! command, an edit, a file written) and the file a Read returns.
//!
//! **Inputs.** A fixed table says which of a tool's input fields are code
//! and in which language ([`fields`]): `Bash.command` is `sh`; Edit's
//! `old_string` and `new_string`, MultiEdit's `edits.N.old_string` and
//! `edits.N.new_string`, and Write's `content` are in the language of
//! `file_path`'s extension; `NotebookEdit.new_source` is `python`. Other
//! tools have no code. Each field is a [`Code`]: its path into the input, its
//! language, and spans for the string actually sent (the stream's cut string
//! with its `…`, or the whole string in `agent.messages.full`).
//!
//! **Read output.** The transcript reader remembers each Read call's
//! language by its tool use id ([`Calls`], bounded), so the Read's result
//! gets spans for its output ([`read_spans`]): each line's number prefix
//! (`   12→` or `   12\t`) is a `gutter` run and the rest of the line is
//! highlighted, the lines together as one text. The text itself does not
//! change.
//!
//! **Bounded.** As a reply's code: at most [`MAX_HIGHLIGHT`] bytes of code
//! per item, and a history highlights only the items it sends, newest first,
//! within [`HISTORY_HIGHLIGHT`](super::HISTORY_HIGHLIGHT) in all. An item's
//! spans are at most [`MAX_ITEM_RUNS`] runs, so a whole tool call stays
//! under the socket's line limit. Highlighting can take a second or more on
//! hostile code: call it off the async runtime, as transcripts are read.

use std::collections::VecDeque;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::highlight::{self, Role, Span};
use super::markdown::{self, MAX_HIGHLIGHT};
use super::peer;
use super::Body;

/// The most runs of spans one item carries, all its fields together.
pub const MAX_ITEM_RUNS: usize = 3 * highlight::MAX_RUNS;
/// Read calls remembered while a transcript is read, waiting for results.
const CALLS_MAX: usize = 256;
/// A language named by a file's extension, in characters.
const LANG_MAX: usize = 16;
/// The most code fields one tool call lists. Without it, a MultiEdit of
/// thousands of tiny edits would list more bytes of `code` than its input
/// holds, and a whole call would pass the socket's 1 MiB line.
pub const MAX_FIELDS: usize = 256;

/// One field of a tool's input that is code.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Code {
    /// Its path into `input`: keys and array indexes joined by `.`
    /// (`command`, `edits.0.new_string`).
    pub field: String,
    /// A language name or file extension; left out when the file has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Its syntax colours, as a reply's code block has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spans: Option<Vec<Span>>,
}

/// The language of a file, by its extension: `rs` for `src/main.rs`.
pub fn file_lang(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_str()?;
    let ok = !ext.is_empty()
        && ext.chars().count() <= LANG_MAX
        && ext
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'));
    ok.then(|| ext.to_owned())
}

/// The string at `field` (keys and indexes joined by `.`) in `input`.
pub fn field_text<'a>(input: &'a Value, field: &str) -> Option<&'a str> {
    let mut at = input;
    for key in field.split('.') {
        at = match at {
            Value::Array(items) => items.get(key.parse::<usize>().ok()?)?,
            Value::Object(map) => map.get(key)?,
            _ => return None,
        };
    }
    at.as_str()
}

/// The fields of `tool`'s `input` that are code, without spans yet: at
/// most [`MAX_FIELDS`], the first ones; the rest stay in the input's dump.
pub fn fields(tool: &str, input: &Value) -> Vec<Code> {
    let file = || {
        input
            .get("file_path")
            .and_then(Value::as_str)
            .and_then(file_lang)
    };
    let named: Vec<(String, Option<String>)> = match tool {
        "Bash" => vec![("command".into(), Some("sh".into()))],
        "Edit" => ["old_string", "new_string"]
            .map(|f| (f.to_owned(), file()))
            .into(),
        "Write" => vec![("content".into(), file())],
        "NotebookEdit" => vec![("new_source".into(), Some("python".into()))],
        "MultiEdit" => {
            let lang = file();
            let edits = input.get("edits").and_then(Value::as_array);
            (0..edits.map_or(0, Vec::len))
                .flat_map(|i| {
                    ["old_string", "new_string"].map(|f| (format!("edits.{i}.{f}"), lang.clone()))
                })
                .collect()
        }
        _ => Vec::new(),
    };
    named
        .into_iter()
        .filter(|(field, _)| field_text(input, field).is_some())
        .take(MAX_FIELDS)
        .map(|(field, lang)| Code {
            field,
            lang,
            spans: None,
        })
        .collect()
}

/// What one item may still spend on highlighting.
#[derive(Debug, Clone, Copy)]
struct Budget {
    /// Bytes of code.
    code: usize,
    /// Runs of spans.
    runs: usize,
}

impl Budget {
    fn new(code: usize) -> Self {
        Self {
            code: code.min(MAX_HIGHLIGHT),
            runs: MAX_ITEM_RUNS,
        }
    }

    /// Takes `bytes` of code; false (nothing taken) when they do not fit, or
    /// the highlighter would refuse them at once.
    fn take(&mut self, bytes: usize) -> bool {
        if bytes > highlight::MAX_BYTES || bytes > self.code {
            return false;
        }
        self.code -= bytes;
        true
    }

    /// Keeps `runs` if they fit in what is left.
    fn keep(&mut self, runs: Option<Vec<Span>>) -> Option<Vec<Span>> {
        let runs = runs?;
        if runs.len() > self.runs {
            return None;
        }
        self.runs -= runs.len();
        Some(runs)
    }
}

/// Colours `code`, fields of `input`, within `budget`.
fn highlight_fields(code: &mut [Code], input: &Value, budget: &mut Budget) {
    for c in code {
        let (Some(lang), None) = (&c.lang, &c.spans) else {
            continue;
        };
        let Some(text) = field_text(input, &c.field) else {
            continue;
        };
        if budget.take(text.len()) {
            c.spans = budget.keep(highlight::spans(lang, text));
        }
    }
}

/// Spans for a Read's `output` (`cat -n`'s lines) in `lang`: each line's
/// number a `gutter` run, the rest highlighted; lines without a number
/// (a note after the file) plain. `None` when no line has a number, or the
/// output is past the highlighter's bounds.
pub fn read_spans(lang: &str, output: &str) -> Option<Vec<Span>> {
    if output.len() > highlight::MAX_BYTES {
        return None;
    }
    let lines: Vec<(&str, Option<usize>)> = output
        .split_inclusive('\n')
        .map(|l| (l, gutter(l)))
        .collect();
    let mut code = String::with_capacity(output.len());
    for (line, prefix) in &lines {
        if let Some(p) = prefix {
            code.push_str(line[*p..].strip_suffix('\n').unwrap_or(&line[*p..]));
            code.push('\n');
        }
    }
    if code.is_empty() {
        return None;
    }
    let runs = highlight::spans(lang, &code)?;
    let mut cursor = Cursor {
        runs: &runs,
        at: 0,
        used: 0,
    };
    let mut out = Vec::new();
    for (line, prefix) in &lines {
        let Some(p) = *prefix else {
            push(&mut out, utf16(line), Role::Plain);
            continue;
        };
        push(&mut out, utf16(&line[..p]), Role::Gutter);
        let rest = &line[p..];
        let text = rest.strip_suffix('\n');
        cursor.take(utf16(text.unwrap_or(rest)), Some(&mut out))?;
        // The newline every line has in `code`, kept where the output has it.
        cursor.take(1, text.is_some().then_some(&mut out))?;
        if out.len() > MAX_ITEM_RUNS {
            return None;
        }
    }
    Some(out)
}

/// The length of `line`'s number prefix (spaces, digits, then `→` or a tab),
/// in bytes.
fn gutter(line: &str) -> Option<usize> {
    let digits = line.trim_start_matches(' ');
    let rest = digits.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == digits.len() {
        return None;
    }
    let mark = rest.chars().next().filter(|&c| c == '→' || c == '\t')?;
    Some(line.len() - rest.len() + mark.len_utf8())
}

fn utf16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Appends a run, merged into the last when they share a role.
fn push(out: &mut Vec<Span>, len: usize, role: Role) {
    if len == 0 {
        return;
    }
    match out.last_mut() {
        Some(Span(n, r)) if *r == role => *n += len,
        _ => out.push(Span(len, role)),
    }
}

/// A place in runs, taken from in order.
struct Cursor<'a> {
    runs: &'a [Span],
    at: usize,
    /// Units of `runs[at]` already taken.
    used: usize,
}

impl Cursor<'_> {
    /// Takes `n` units, appended to `out` if given; `None` past the end.
    fn take(&mut self, mut n: usize, mut out: Option<&mut Vec<Span>>) -> Option<()> {
        while n > 0 {
            let Span(len, role) = *self.runs.get(self.at)?;
            let k = (len - self.used).min(n);
            if let Some(out) = out.as_deref_mut() {
                push(out, k, role);
            }
            n -= k;
            self.used += k;
            if self.used == len {
                self.at += 1;
                self.used = 0;
            }
        }
        Some(())
    }
}

/// Colours the code `body` holds (a reply's or a prompt's code blocks, a tool call's
/// code fields, a Read's output) with at most `budget` bytes of code (and
/// never more than [`MAX_HIGHLIGHT`]); returns the bytes it spent.
pub fn highlight(body: &mut Body, budget: usize) -> usize {
    match body {
        Body::Reply { blocks, .. }
        | Body::Prompt { blocks, .. }
        | Body::PeerMessage { blocks, .. }
        | Body::Notice {
            blocks: Some(blocks),
            ..
        } => markdown::highlight_within(blocks, budget),
        Body::ToolCall {
            message_blocks: Some(blocks),
            ..
        } => markdown::highlight_within(blocks, budget),
        Body::ToolCall { input, code, .. } => {
            let mut left = Budget::new(budget);
            highlight_fields(code, input, &mut left);
            budget.min(MAX_HIGHLIGHT) - left.code
        }
        Body::ToolResult {
            output,
            lang: Some(lang),
            spans: spans @ None,
            ..
        } => {
            let mut left = Budget::new(budget);
            if left.take(output.len()) {
                *spans = left.keep(read_spans(lang, output));
            }
            budget.min(MAX_HIGHLIGHT) - left.code
        }
        _ => 0,
    }
}

/// A whole tool call's code (`agent.messages.full`): its input's code
/// fields and, for a Read, its output's spans, within one item's budget.
pub fn highlight_full(
    tool: &str,
    input: &Value,
    output: Option<&str>,
) -> (Vec<Code>, Option<Vec<Span>>) {
    let mut budget = Budget::new(MAX_HIGHLIGHT);
    let mut code = fields(tool, input);
    highlight_fields(&mut code, input, &mut budget);
    let lang = (tool == "Read")
        .then(|| input.get("file_path").and_then(Value::as_str))
        .flatten()
        .and_then(file_lang);
    let spans = match (lang, output) {
        (Some(lang), Some(output)) if budget.take(output.len()) => {
            budget.keep(read_spans(&lang, output))
        }
        _ => None,
    };
    (code, spans)
}

/// A call whose result is read differently ([`Calls`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// A Read of a file in this language: its output is coloured.
    Read(String),
    /// A sub-agent launched with this description: its result names it
    /// ([`peer::launched_agent`]).
    Agent(String),
    /// A `SendMessage`: its result is JSON ([`peer::send_result`]).
    Send,
    /// An `ExitPlanMode`: its result may carry the user's reply
    /// (`transcript::plan_reply`).
    Plan,
}

/// Calls seen while reading a transcript whose results are read
/// differently, by tool use id, until their result comes: Reads with their
/// file's language, sub-agents launched and messages sent. At most
/// [`CALLS_MAX`], the oldest forgotten first. Also the sub-agents launched
/// so far, by id ([`peer::Names`]), to name them in messages. And
/// whether a compaction boundary came since the last user entry, for a
/// summary with no marker of its own (`transcript::compact_summary`).
#[derive(Debug, Default)]
pub struct Calls {
    pending: VecDeque<(String, Call)>,
    pub names: peer::Names,
    pub after_compaction: bool,
    /// The config's approve message, if it has one: an approved plan's
    /// result has the user's words after it (`transcript::plan_reply`).
    pub approve_message: Option<String>,
}

impl Calls {
    /// Notes a call of `tool` with `input`, if it is a Read of a file with
    /// an extension, an `Agent` (or `Task`) call, a `SendMessage` or an
    /// `ExitPlanMode`.
    pub fn note(&mut self, id: &str, tool: &str, input: &Value) {
        if id.is_empty() {
            return;
        }
        let field = |f: &str| input.get(f).and_then(Value::as_str);
        let call = match tool {
            "Read" => field("file_path").and_then(file_lang).map(Call::Read),
            "Agent" | "Task" => field("description")
                .filter(|d| !d.trim().is_empty())
                .map(|d| Call::Agent(d.to_owned())),
            "SendMessage" => Some(Call::Send),
            crate::agents::requests::PLAN_TOOL => Some(Call::Plan),
            _ => None,
        };
        let Some(call) = call else { return };
        self.pending.retain(|(i, _)| i != id);
        if self.pending.len() >= CALLS_MAX {
            self.pending.pop_front();
        }
        self.pending.push_back((id.to_owned(), call));
    }

    /// The call `id`, forgetting it.
    pub fn take_call(&mut self, id: &str) -> Option<Call> {
        let at = self.pending.iter().position(|(i, _)| i == id)?;
        self.pending.remove(at).map(|(_, call)| call)
    }

    /// The language of the Read `id`'s file, forgetting the call.
    #[cfg(test)]
    pub fn take(&mut self, id: &str) -> Option<String> {
        match self.take_call(id)? {
            Call::Read(lang) => Some(lang),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
