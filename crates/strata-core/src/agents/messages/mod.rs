//! Each agent's conversation, for clients to show and follow live
//! (`agent.messages.*`).
//!
//! A client subscribes to one agent. It first gets the conversation so far
//! (`agent.messages.history`), then every new item as it happens
//! (`agent.message`), on that connection, until it unsubscribes or closes.
//!
//! **Where items come from.** The conversation (prompts, replies, tool calls
//! and their results) comes from the session's transcript, Claude Code's
//! own JSON Lines file ([`transcript`]): read from the start for the
//! history, then followed as it grows. That one source serves hosted agents,
//! terminal agents and agents handed off between them alike, survives
//! restarts of strata-core and of the agent host, and is not copied into
//! sqlite. History and the live part meet exactly: both are cut from the
//! same file at the same byte offset. What the transcript does not hold
//! comes from strata-core itself: hosted agents' turn results (cost and
//! tokens, from the agent host's SDK messages) and permission requests and
//! questions (asked, then closed). Those are live only; a client that
//! subscribes later sees the requests still waiting at the end of its
//! history, and no earlier results.
//!
//! **One follower per agent.** While anyone subscribes to an agent, one
//! task follows its transcript ([`POLL`]), and every item, from the file or
//! pushed by the service, goes through it, so all subscribers see one
//! order. A subscriber that falls behind, or a transcript that is replaced,
//! gets the history again. The follower stops when its last subscriber
//! goes, and with its agent.
//!
//! **Untrusted text.** Everything shown is cleaned ([`text`]: no control,
//! escape or bidi characters) and bounded: long tool output and inputs are
//! cut short with `truncated` set, and `agent.messages.full` fetches one
//! tool call whole from the transcript.

pub mod code;
pub mod compose;
pub mod highlight;
pub mod markdown;
pub mod peer;
pub mod text;
pub mod transcript;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::AbortHandle;

use super::attachment::Sent;
use super::design::SentNotes;
use super::live::Held;
use super::receipts::SentReceipt;
use super::requests::RequestInfo;
use super::review_notes::SentReviewNotes;
use super::{now_ms, AgentService};
use crate::rpc::{Peer, Registry};
use text::{clean_value, cut_text};
use transcript::Locator;

/// How often a followed transcript is checked for new lines.
pub const POLL: Duration = Duration::from_millis(250);
/// How often a transcript not found yet is searched for in every project
/// directory.
const SEARCH_EVERY: Duration = Duration::from_secs(2);
/// Prompts and replies, in characters.
pub const TEXT_MAX: usize = 32 * 1024;
/// A tool's output in the stream, in characters.
pub const OUTPUT_MAX: usize = 4096;
/// A tool call's input in the stream, as JSON (its strings are cut to 4096
/// characters first).
pub const INPUT_MAX_BYTES: usize = 16 * 1024;
/// History: items by default, at most, and bytes at most.
pub const HISTORY_DEFAULT: usize = 200;
pub const HISTORY_MAX: usize = 2000;
const HISTORY_BYTES: usize = 512 * 1024;
/// Bytes of code highlighted in one history, at most, newest replies first:
/// two replies at [`markdown::MAX_HIGHLIGHT`]. However long the session, a
/// join costs at most this much highlighting; older replies' code stays
/// plain.
pub const HISTORY_HIGHLIGHT: usize = 2 * markdown::MAX_HIGHLIGHT;
/// Items a subscriber may fall behind by before it gets the history again.
const BUS: usize = 1024;

/// One item of a conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    /// Unique in the agent's stream: `<transcript entry>:<block>`,
    /// `result:<uuid>`, `request:<id>`, `request:<id>:closed`.
    pub id: String,
    /// Unix milliseconds.
    pub at: i64,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Body {
    /// What the user (or strata, for them) asked. `designNotes`: the
    /// design notes it carried, read back from its `<design-notes>` block
    /// (no longer in `text`), when it had one; `reviewNotes` the same for
    /// its `<review-notes>` block, and `designApproved` for an approval's
    /// marker. `uuid` is the one it was
    /// sent with, where the transcript has it: the `uuid` of a queued
    /// prompt (`AgentInfo.live.queued`) once the session has taken it.
    /// `attachments`: what it carried, read from its `<attachment>`
    /// markers and image blocks, shown as chips and never drawn.
    /// `strata`: what strata added to it, no longer in `text`
    /// ([`archive::split_strata`](super::archive::split_strata)), when it
    /// added anything: `resumed`, `parked` or `idle`. A prompt strata sent
    /// on its own has empty `text`. `blocks`: the text as markdown made
    /// safe to draw, as a reply's ([`markdown::render_prompt`], which keeps
    /// its line breaks); none for a slash command or a `!` shell command,
    /// which are shown as typed.
    Prompt {
        text: String,
        truncated: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        blocks: Vec<markdown::Block>,
        #[serde(skip_serializing_if = "Option::is_none")]
        design_notes: Option<SentNotes>,
        /// The design it approved (`agent.design.approve`, #386), read
        /// back from its `<design-approved>` marker (no longer in `text`).
        /// Boxed: few prompts have one, and the variant stays small.
        #[serde(skip_serializing_if = "Option::is_none")]
        design_approved: Option<Box<crate::agents::approve::Approved>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        review_notes: Option<SentReviewNotes>,
        #[serde(skip_serializing_if = "Option::is_none")]
        strata: Option<&'static str>,
        /// strata's notes on the user's answers to intake's cards
        /// ([`super::receipts`]), shown as lines under the prompt.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        receipts: Vec<SentReceipt>,
        /// `phone`: typed on the phone ([`crate::agents::phone`]).
        #[serde(skip_serializing_if = "Option::is_none")]
        via: Option<crate::agents::phone::Via>,
        uuid: Option<String>,
        /// What was attached to it ([`super::attachment`]): name, kind and
        /// size only. An image's data never leaves the transcript.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Sent>,
        /// The sessions its `@session:` references named when it was
        /// sent ([`crate::agents::session_refs`]), read back from the
        /// blocks strata added (no longer in `text`).
        #[serde(skip_serializing_if = "Vec::is_empty")]
        session_refs: Vec<crate::agents::session_refs::SessionRef>,
    },
    /// The agent's text, and the same as markdown made safe to draw
    /// ([`markdown`]).
    Reply {
        text: String,
        truncated: bool,
        blocks: Vec<markdown::Block>,
    },
    /// A tool call: its input with strings cut short, and one line. `code`
    /// names the input's fields that are code, with their syntax colours
    /// ([`code`]). A `SendMessage` also has its `message` as markdown made
    /// safe to draw (`messageBlocks`).
    ToolCall {
        tool_use_id: String,
        tool: String,
        input: Value,
        summary: String,
        truncated: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        code: Vec<code::Code>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message_blocks: Option<Vec<markdown::Block>>,
    },
    /// A tool call's result (matched by `toolUseId`), cut short. A Read's
    /// output has `spans` in its file's language ([`code::read_spans`]).
    ToolResult {
        tool_use_id: String,
        output: String,
        is_error: bool,
        truncated: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        spans: Option<Vec<highlight::Span>>,
        /// The language of the file a Read returned, for `spans`; not sent.
        #[serde(skip)]
        lang: Option<String>,
    },
    /// The user interrupted the turn.
    Interrupted {},
    /// Something Claude Code reports of its own, not the user's or the
    /// agent's: a background task that finished (`status` `done` or
    /// `failed`), a subagent's report (`handback`), news of a message the
    /// agent sent (`idle`, `warn`, `failed`: [`peer::notice`]), a
    /// compaction's summary (`compacted`), or a message from another
    /// origin (`info`). `detail` is what an expanded
    /// line shows (the task's id and output file, the report); `blocks`,
    /// when set, is the same as markdown made safe to draw.
    Notice {
        text: String,
        status: &'static str,
        detail: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        blocks: Option<Vec<markdown::Block>>,
        truncated: bool,
    },
    /// A message from another Claude Code session ([`peer`]): who sent it
    /// (`from`, its name), the address a reply goes to, and the message,
    /// also as markdown made safe to draw. `midTurn`: the agent took it in
    /// while working; otherwise it began a turn. `viaIntake`: the project's
    /// intake sent it, on the user's Send.
    PeerMessage {
        from: String,
        address: Option<String>,
        text: String,
        truncated: bool,
        blocks: Vec<markdown::Block>,
        mid_turn: bool,
        /// Sent by the project's intake orchestrator on the user's Send
        /// ([`super::intake_message`]).
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        via_intake: bool,
    },
    /// What a local slash command (`/model`, `/cost`, `/context`) printed,
    /// as plain text; `is_error` when it went to stderr.
    CommandOutput {
        output: String,
        is_error: bool,
        truncated: bool,
    },
    /// A permission request or question, as in the `agentRequests` part.
    Request { request: Box<RequestInfo> },
    /// The request left the part: `allowed`, `denied`, `answered`,
    /// `withdrawn` (the agent stopped waiting) or `dropped` (its session
    /// ended).
    RequestClosed {
        request_id: i64,
        outcome: &'static str,
        /// Where it was answered, when not at the desk: `phone`.
        #[serde(skip_serializing_if = "Option::is_none")]
        via: Option<&'static str>,
    },
    /// A message from another session was held back from Claude, as in
    /// `AgentInfo.live.held`: it waits for you (`agent.deliverHeld`).
    /// Live only, like a request.
    PeerHeld { held: Held },
    /// The held message `key` is no longer: `delivered`, or dropped
    /// (`expired`, `refused`, `dropped`, `discarded`, or `ended` with its
    /// session).
    PeerHeldClosed {
        key: String,
        from: String,
        outcome: String,
    },
    /// A hosted agent's turn ended (the Agent SDK's result).
    Result {
        subtype: Option<String>,
        is_error: bool,
        text: Option<String>,
        truncated: bool,
        duration_ms: Option<i64>,
        num_turns: Option<i64>,
        /// The SDK's estimate for the session so far, US dollars.
        cost_usd: Option<f64>,
        input_tokens: u64,
        output_tokens: u64,
        cache_read_tokens: u64,
        cache_write_tokens: u64,
    },
}

impl Item {
    /// A request, as it is asked. Its strings are cleaned (the part keeps
    /// them as the agent sent them).
    pub fn request(mut info: RequestInfo, at: i64) -> Self {
        let mut cut = false;
        info.input = clean_value(&info.input, usize::MAX, &mut cut);
        info.questions = info
            .questions
            .iter()
            .map(|q| clean_value(q, usize::MAX, &mut cut))
            .collect();
        // Character by character: the command it shows is the one that runs.
        info.summary = text::clean_input(&info.summary);
        let clean = |s: &mut Option<String>| *s = s.as_deref().map(text::clean_input);
        clean(&mut info.target);
        clean(&mut info.title);
        clean(&mut info.description);
        clean(&mut info.blocked_path);
        clean(&mut info.decision_reason);
        Self {
            id: format!("request:{}", info.id),
            at,
            body: Body::Request {
                request: Box::new(info),
            },
        }
    }

    /// A held message, as it is held.
    pub fn held(held: Held, at: i64) -> Self {
        Self {
            id: format!("held:{}", held.key),
            at,
            body: Body::PeerHeld { held },
        }
    }

    /// A held message delivered or dropped (`outcome`).
    pub fn held_closed(key: &str, from: &str, outcome: &str, at: i64) -> Self {
        Self {
            id: format!("held:{key}:closed"),
            at,
            body: Body::PeerHeldClosed {
                key: key.to_owned(),
                from: from.to_owned(),
                outcome: cut_text(outcome, 64).0,
            },
        }
    }

    pub fn request_closed(
        id: i64,
        outcome: &'static str,
        via: Option<&'static str>,
        at: i64,
    ) -> Self {
        Self {
            id: format!("request:{id}:closed"),
            at,
            body: Body::RequestClosed {
                request_id: id,
                outcome,
                via,
            },
        }
    }

    /// An SDK `result` message as an item; `None` for any other message.
    /// `cut`: the host cut the message short.
    pub fn result(message: &Value, cut: bool, at: i64) -> Option<Self> {
        if message.get("type").and_then(Value::as_str) != Some("result") {
            return None;
        }
        let s = |f: &str| message.get(f).and_then(Value::as_str);
        let i = |f: &str| message.get(f).and_then(Value::as_i64);
        let usage = |f: &str| {
            message
                .get("usage")
                .and_then(|u| u.get(f))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        let text = s("result").map(str::to_owned).or_else(|| {
            message
                .get("errors")
                .and_then(Value::as_array)
                .and_then(|e| e.first())
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
        let (text, truncated) = match text {
            Some(t) => {
                let (t, c) = cut_text(&t, TEXT_MAX);
                (Some(t), c || cut)
            }
            None => (None, cut),
        };
        let id = s("uuid")
            .map(|u| cut_text(u, 128).0)
            .unwrap_or_else(|| at.to_string());
        Some(Self {
            id: format!("result:{id}"),
            at,
            body: Body::Result {
                subtype: s("subtype").map(|t| cut_text(t, 64).0),
                is_error: message.get("is_error").and_then(Value::as_bool) == Some(true),
                text,
                truncated,
                duration_ms: i("duration_ms"),
                num_turns: i("num_turns"),
                cost_usd: message.get("total_cost_usd").and_then(Value::as_f64),
                input_tokens: usage("input_tokens"),
                output_tokens: usage("output_tokens"),
                cache_read_tokens: usage("cache_read_input_tokens"),
                cache_write_tokens: usage("cache_creation_input_tokens"),
            },
        })
    }
}

#[derive(Debug, Clone)]
enum Event {
    Item(Box<Item>),
    /// Start over: the transcript was replaced.
    Reset,
}

struct Joined {
    history: VecDeque<Item>,
    omitted: usize,
    rx: broadcast::Receiver<Event>,
}

enum Command {
    /// Joins, wanting the last `.1` items of history.
    Join(oneshot::Sender<Joined>, usize),
    Push(Box<Item>),
    End,
}

/// The followers, one per agent someone subscribes to, and the
/// subscriptions.
pub struct Streams {
    followers: Mutex<HashMap<String, (u64, mpsc::UnboundedSender<Command>)>>,
    /// Transcript paths hooks named, by agent.
    paths: Mutex<HashMap<String, PathBuf>>,
    config_dirs: Mutex<Vec<PathBuf>>,
    /// By connection and agent: the subscription's generation, and its task.
    subs: Mutex<HashMap<(usize, String), (u64, AbortHandle)>>,
    next: AtomicU64,
    /// The config's approve message, if it has one, to read the user's
    /// words back from after it in an approved plan
    /// ([`code::Calls::approve_message`]).
    approve_message: Mutex<Option<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for Streams {
    fn default() -> Self {
        Self {
            followers: Mutex::default(),
            paths: Mutex::default(),
            config_dirs: Mutex::new(transcript::config_dirs()),
            subs: Mutex::default(),
            next: AtomicU64::new(1),
            approve_message: Mutex::default(),
        }
    }
}

impl Streams {
    /// Where Claude Code keeps its transcripts, instead of the environment's
    /// (tests).
    #[cfg(test)]
    pub fn use_config_dirs(&self, dirs: Vec<PathBuf>) {
        *lock(&self.config_dirs) = dirs;
    }

    /// A follower runs for `agent` (tests).
    #[cfg(test)]
    pub fn following(&self, agent: &str) -> bool {
        lock(&self.followers).contains_key(agent)
    }

    /// The config's approve message (`design.approve.message`), trimmed.
    pub fn use_approve_message(&self, message: Option<String>) {
        *lock(&self.approve_message) = message;
    }

    /// A hook named the agent's transcript.
    pub fn note_path(&self, agent: &str, path: PathBuf) {
        let mut paths = lock(&self.paths);
        if paths.get(agent) == Some(&path) {
            return;
        }
        // Agents long gone pile up otherwise.
        if paths.len() >= 4 * super::MAX_AGENTS {
            paths.clear();
        }
        paths.insert(agent.to_owned(), path);
    }

    pub(crate) fn locator(&self, agent: &str, session: &str, cwd: Option<&str>) -> Locator {
        Locator {
            session: session.to_owned(),
            cwd: cwd.map(str::to_owned),
            recorded: lock(&self.paths).get(agent).cloned(),
            config_dirs: lock(&self.config_dirs).clone(),
        }
    }

    /// Sends `item` to the agent's subscribers, if it has any, after what
    /// its transcript holds so far.
    pub fn push(&self, agent: &str, item: Item) {
        if let Some((_, tx)) = lock(&self.followers).get(agent) {
            let _ = tx.send(Command::Push(Box::new(item)));
        }
    }

    /// The agent is gone: its subscribers are told, and its follower stops.
    pub fn end(&self, agent: &str) {
        lock(&self.paths).remove(agent);
        if let Some((_, tx)) = lock(&self.followers).remove(agent) {
            let _ = tx.send(Command::End);
        }
    }

    /// Joins the agent's follower (starting one): the history so far, and
    /// what comes after it.
    fn join(
        self: &Arc<Self>,
        agent: &str,
        locator: Locator,
        limit: usize,
    ) -> oneshot::Receiver<Joined> {
        let (reply, rx) = oneshot::channel();
        let mut followers = lock(&self.followers);
        let reply = match followers.get(agent) {
            Some((_, tx)) => match tx.send(Command::Join(reply, limit)) {
                Ok(()) => return rx,
                Err(mpsc::error::SendError(Command::Join(reply, _))) => reply,
                Err(_) => unreachable!(),
            },
            None => reply,
        };
        let (tx, cmds) = mpsc::unbounded_channel();
        let _ = tx.send(Command::Join(reply, limit));
        let generation = self.next.fetch_add(1, Ordering::Relaxed);
        followers.insert(agent.to_owned(), (generation, tx));
        tokio::spawn(follow(
            self.clone(),
            agent.to_owned(),
            generation,
            Follow::new(locator, lock(&self.approve_message).clone()),
            cmds,
        ));
        rx
    }

    /// Removes the follower `generation` of `agent`, if it is still the
    /// registered one.
    fn retire(
        followers: &mut HashMap<String, (u64, mpsc::UnboundedSender<Command>)>,
        agent: &str,
        generation: u64,
    ) {
        if followers.get(agent).is_some_and(|(g, _)| *g == generation) {
            followers.remove(agent);
        }
    }
}

/// A follower's place in its transcript.
struct Follow {
    locator: Locator,
    path: Option<PathBuf>,
    /// Lines before this are history; the next read starts here.
    offset: u64,
    searched: Option<Instant>,
    /// Read calls before `offset` still waiting for their results.
    calls: code::Calls,
}

impl Follow {
    fn new(locator: Locator, approve_message: Option<String>) -> Self {
        let mut calls = code::Calls::default();
        calls.approve_message = approve_message;
        Self {
            locator,
            path: None,
            offset: 0,
            searched: None,
            calls,
        }
    }

    /// What was added to the transcript since the last read (parsed only
    /// when `parse`), and whether it was replaced.
    fn read(&mut self, parse: bool) -> (Vec<Item>, bool) {
        if self.path.is_none() {
            let search = self.searched.is_none_or(|t| t.elapsed() >= SEARCH_EVERY);
            if search {
                self.searched = Some(Instant::now());
            }
            self.path = self.locator.locate(search);
        }
        let Some(path) = &self.path else {
            return (Vec::new(), false);
        };
        let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if len == self.offset {
            return (Vec::new(), false);
        }
        let reset = len < self.offset;
        let from = if reset { 0 } else { self.offset };
        match transcript::lines_from(path, from) {
            Ok((lines, end)) => {
                self.offset = end;
                let now = now_ms();
                let items = if parse && !reset {
                    lines
                        .iter()
                        .flat_map(|(at, line)| {
                            transcript::items_at(line, *at, now, &mut self.calls)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (items, reset)
            }
            Err(err) => {
                tracing::debug!("cannot read transcript {}: {err}", path.display());
                (Vec::new(), false)
            }
        }
    }
}

/// Reads what is new (off the runtime) and sends it.
async fn catch_up(follow: Follow, bus: &broadcast::Sender<Event>) -> Option<Follow> {
    let parse = bus.receiver_count() > 0;
    let (follow, items, reset) = tokio::task::spawn_blocking(move || {
        let mut follow = follow;
        let (items, reset) = follow.read(parse);
        (follow, items, reset)
    })
    .await
    .ok()?;
    if reset {
        let _ = bus.send(Event::Reset);
    }
    for item in items {
        let _ = bus.send(Event::Item(Box::new(item)));
    }
    Some(follow)
}

async fn follow(
    streams: Arc<Streams>,
    agent: String,
    generation: u64,
    mut state: Follow,
    mut cmds: mpsc::UnboundedReceiver<Command>,
) {
    let (bus, _) = broadcast::channel(BUS);
    let mut tick = tokio::time::interval(POLL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let command = tokio::select! {
            command = cmds.recv() => command,
            _ = tick.tick() => {
                let Some(s) = catch_up(state, &bus).await else { break };
                state = s;
                if bus.receiver_count() > 0 {
                    continue;
                }
                // Nobody listens. A join is only sent under this lock, so
                // none can slip in between the check and the removal.
                let mut followers = lock(&streams.followers);
                match cmds.try_recv() {
                    Ok(command) => Some(command),
                    Err(_) => {
                        Streams::retire(&mut followers, &agent, generation);
                        return;
                    }
                }
            }
        };
        match command {
            Some(Command::Push(item)) => {
                let Some(s) = catch_up(state, &bus).await else {
                    break;
                };
                state = s;
                let _ = bus.send(Event::Item(item));
            }
            Some(Command::Join(reply, limit)) => {
                let Some(s) = catch_up(state, &bus).await else {
                    break;
                };
                let rx = bus.subscribe();
                let read = tokio::task::spawn_blocking(move || {
                    let mut s = s;
                    // The history's Read calls are noted for the results
                    // that follow it: until now nobody may have listened,
                    // and nothing was parsed.
                    let (history, omitted) = match &s.path {
                        Some(path) => transcript::history(
                            path,
                            s.offset,
                            HISTORY_MAX,
                            limit,
                            now_ms(),
                            &mut s.calls,
                        ),
                        None => (VecDeque::new(), 0),
                    };
                    (s, history, omitted)
                })
                .await;
                let Ok((s, history, omitted)) = read else {
                    break;
                };
                state = s;
                let _ = reply.send(Joined {
                    history,
                    omitted,
                    rx,
                });
            }
            Some(Command::End) | None => break,
        }
    }
    Streams::retire(&mut lock(&streams.followers), &agent, generation);
}

/// `agent.messages.subscribe`'s params.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubscribeParams {
    id: String,
    /// How many items of history to send (default 200, at most 2000).
    #[serde(default)]
    limit: Option<usize>,
}

/// `agent.messages.get`'s params.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetParams {
    id: String,
    /// How many items (default 200, at most 2000).
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FullParams {
    id: String,
    tool_use_id: String,
}

/// The history a subscriber is sent: the last `limit` items, fewer if they
/// would pass [`HISTORY_BYTES`] (syntax spans included), and how many were
/// left out.
fn trim(mut items: VecDeque<Item>, mut omitted: usize, limit: usize) -> (Vec<Item>, usize) {
    while items.len() > limit {
        items.pop_front();
        omitted += 1;
    }
    let mut bytes = 0;
    let mut keep = 0;
    for item in items.iter().rev() {
        bytes += serde_json::to_string(item)
            .map(|s| s.len() + 1)
            .unwrap_or(0);
        if bytes > HISTORY_BYTES {
            break;
        }
        keep += 1;
    }
    let drop = items.len() - keep;
    omitted += drop;
    (items.into_iter().skip(drop).collect(), omitted)
}

impl AgentService {
    /// Joins `id`'s stream, with the requests it waits on now and the
    /// messages it holds (which follow the history). Under the service's
    /// lock, as pushes are, so a request or hold is either in the list or
    /// arrives after the history, never both or neither.
    #[allow(clippy::type_complexity)]
    fn join_messages(
        &self,
        id: &str,
        limit: usize,
    ) -> Result<(oneshot::Receiver<Joined>, Vec<RequestInfo>, Vec<Held>), RpcError> {
        let mut inner = self.lock();
        let agent = inner
            .agents
            .get(id)
            .cloned()
            .ok_or_else(|| RpcError::not_found(format!("no agent {id}")))?;
        let waiting: Vec<_> = inner
            .requests
            .values()
            .filter(|r| r.agent == id && r.answer.is_none())
            .cloned()
            .collect();
        let pending = waiting
            .into_iter()
            .filter_map(|r| self.request_info(&mut inner, r))
            .collect();
        let held = inner
            .live
            .get(id)
            .map(|live| live.held.clone())
            .unwrap_or_default();
        let locator = self
            .messages
            .locator(id, &agent.session, agent.cwd.as_deref());
        Ok((self.messages.join(id, locator, limit), pending, held))
    }

    async fn history(
        &self,
        id: &str,
        limit: usize,
    ) -> Result<(Value, broadcast::Receiver<Event>), RpcError> {
        let (joined, pending, held) = self.join_messages(id, limit)?;
        let joined = joined
            .await
            .map_err(|_| RpcError::not_found(format!("no agent {id}")))?;
        let mut items = joined.history;
        items.extend(pending.into_iter().map(|r| {
            let at = r.asked_at;
            Item::request(r, at)
        }));
        items.extend(held.into_iter().map(|h| {
            let at = h.held_at;
            Item::held(h, at)
        }));
        let (items, omitted) = trim(items, joined.omitted, limit);
        let history = json!({"agent": id, "items": items, "omitted": omitted});
        Ok((history, joined.rx))
    }

    /// `agent.messages.subscribe`: sends `peer` the agent's history, then
    /// each new item, until it unsubscribes or closes. Returns once the
    /// history is on its way.
    pub async fn subscribe_messages(
        self: &Arc<Self>,
        id: String,
        limit: usize,
        peer: Arc<Peer>,
    ) -> Result<(), RpcError> {
        let (history, rx) = self.history(&id, limit).await?;
        let key = (Arc::as_ptr(&peer) as usize, id.clone());
        let generation = self.messages.next.fetch_add(1, Ordering::Relaxed);
        let mut subs = lock(&self.messages.subs);
        let service = self.clone();
        let task = tokio::spawn(async move {
            let streams = service.messages.clone();
            let key = (Arc::as_ptr(&peer) as usize, id.clone());
            service.stream_to(&id, limit, &peer, history, rx).await;
            let mut subs = lock(&streams.subs);
            if subs.get(&key).is_some_and(|(g, _)| *g == generation) {
                subs.remove(&key);
            }
        });
        if let Some((_, old)) = subs.insert(key, (generation, task.abort_handle())) {
            old.abort();
        }
        Ok(())
    }

    async fn stream_to(
        &self,
        id: &str,
        limit: usize,
        peer: &Peer,
        mut history: Value,
        mut rx: broadcast::Receiver<Event>,
    ) {
        loop {
            if !peer.notify("agent.messages.history", history).await {
                return;
            }
            loop {
                let event = tokio::select! {
                    _ = peer.closed() => return,
                    event = rx.recv() => event,
                };
                match event {
                    Ok(Event::Item(item)) => {
                        let params = json!({"agent": id, "item": item});
                        if !peer.notify("agent.message", params).await {
                            return;
                        }
                    }
                    // Behind, or the transcript was replaced: start over.
                    Ok(Event::Reset) | Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(broadcast::error::RecvError::Closed) => {
                        peer.notify("agent.messages.ended", json!({"agent": id}))
                            .await;
                        return;
                    }
                }
            }
            match self.history(id, limit).await {
                Ok((h, r)) => (history, rx) = (h, r),
                Err(_) => {
                    peer.notify("agent.messages.ended", json!({"agent": id}))
                        .await;
                    return;
                }
            }
        }
    }

    /// `agent.messages.get`: the conversation so far, as a subscriber's
    /// history, without following it.
    pub async fn get_messages(&self, id: &str, limit: usize) -> Result<Value, RpcError> {
        if limit > HISTORY_MAX {
            return Err(RpcError::invalid_params(format!(
                "limit is at most {HISTORY_MAX}"
            )));
        }
        // The follower stops once nobody listens, so dropping the receiver
        // is all it takes not to follow.
        let (history, _rx) = self.history(id, limit).await?;
        Ok(history)
    }

    /// `agent.messages.unsubscribe`.
    pub fn unsubscribe_messages(&self, id: &str, peer: &Arc<Peer>) {
        let key = (Arc::as_ptr(peer) as usize, id.to_owned());
        if let Some((_, task)) = lock(&self.messages.subs).remove(&key) {
            task.abort();
        }
    }

    /// `agent.messages.full`: one tool call, input and output whole, from
    /// the transcript.
    pub async fn full_tool_call(
        &self,
        id: &str,
        tool_use_id: &str,
    ) -> Result<transcript::Full, RpcError> {
        let locator = {
            let inner = self.lock();
            let agent = inner
                .agents
                .get(id)
                .ok_or_else(|| RpcError::not_found(format!("no agent {id}")))?;
            self.messages
                .locator(id, &agent.session, agent.cwd.as_deref())
        };
        let call = tool_use_id.to_owned();
        let found = tokio::task::spawn_blocking(move || {
            let path = locator.locate(true)?;
            transcript::full(&path, &call).ok().flatten()
        })
        .await
        .map_err(|e| RpcError::internal(format!("agent.messages.full failed: {e}")))?;
        found.ok_or_else(|| {
            RpcError::not_found(format!("no tool call {tool_use_id} in {id}'s transcript"))
        })
    }
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    compose::register(registry);
    let s = service.clone();
    registry.register_peer(
        "agent.messages.subscribe",
        move |p: SubscribeParams, peer| {
            let s = s.clone();
            async move {
                let limit = p.limit.unwrap_or(HISTORY_DEFAULT);
                if limit > HISTORY_MAX {
                    return Err(RpcError::invalid_params(format!(
                        "limit is at most {HISTORY_MAX}"
                    )));
                }
                if peer.is_closed() {
                    return Err(RpcError::invalid_params(
                        "agent.messages.subscribe needs a connection to send to",
                    ));
                }
                s.subscribe_messages(p.id, limit, peer).await?;
                Ok::<_, RpcError>(Value::Null)
            }
        },
    );
    let s = service.clone();
    registry.register_peer("agent.messages.unsubscribe", move |p: IdParams, peer| {
        let s = s.clone();
        async move {
            s.unsubscribe_messages(&p.id, &peer);
            Ok::<_, RpcError>(Value::Null)
        }
    });
    let s = service.clone();
    registry.register("agent.messages.get", move |p: GetParams| {
        let s = s.clone();
        async move {
            s.get_messages(&p.id, p.limit.unwrap_or(HISTORY_DEFAULT))
                .await
        }
    });
    let s = service;
    registry.register("agent.messages.full", move |p: FullParams| {
        let s = s.clone();
        async move { s.full_tool_call(&p.id, &p.tool_use_id).await }
    });
}
