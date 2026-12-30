//! What a hosted agent is doing right now (#86), for the agent window's
//! status strip and anything else that shows it: the tool it is running,
//! the turn's time, tokens and estimated cost, and its sub-agents and
//! background tasks (`AgentInfo.live`).
//!
//! All of it comes from the Agent SDK messages the host forwards
//! (`agent.host.message`), read here as they pass:
//!
//! - **The current tool**: the main loop's tool calls (`assistant` messages
//!   without `parent_tool_use_id`) that have no result yet; the newest one
//!   shows.
//! - **The turn**: it begins when the agent becomes busy and ends when it
//!   stops being busy (`AgentService::apply_locked`). Its tokens and cost
//!   add up every API response in it, sub-agents' included, counted once per
//!   response id: the tokens are the ones it wrote (output, as Claude Code's
//!   own spinner counts them), the cost is estimated with [`prices`].
//! - **Tasks**: `system` messages `task_started`, `task_progress`,
//!   `task_notification` and `task_updated` (a background task can end with
//!   that alone). A task that ended stays until the next turn begins.
//!
//! - **The context** (#245): how full the session's context is, against the
//!   point Claude Code compacts it at (its window, while auto-compact is
//!   off). The host asks Claude Code (`get_context_usage`) after each turn's
//!   result and each compaction, and sends the answer on as a
//!   `strata_context` message; between asks, each main-loop response's
//!   usage (its input, cache reads and cache writes) is the fill. A
//!   compaction's boundary clears it until the next answer, and so does a
//!   main-loop response from another model than the one answering when it
//!   was said (a switch: the window may differ). Unknown until the first
//!   answer.
//! - **Todos** (#245): the session's todo list, from the main loop's calls of
//!   either todo tool Claude Code may give it: `TodoWrite` (the whole list,
//!   each call) or `TaskCreate` and `TaskUpdate` (one item per call; a
//!   created item's id is in its result, `Task #3 created successfully`).
//!   A call takes effect when its result comes, unless Claude Code refused
//!   it (`is_error`). A list whose items are all completed goes when the
//!   next turn begins.
//!
//! - **Queued prompts**: prompts sent (`agent.prompt`) that the session has
//!   not finished with: waiting behind the running turn, or taken
//!   (`taken`), until the turn that took them ends. Each is sent with a uuid
//!   ([`Live::queue`]), which Claude Code reports `command_lifecycle`
//!   messages under (`queued`, `started`, `completed`, `cancelled`) and keeps
//!   in its transcript: the prompt's conversation item carries it
//!   (`Body::Prompt::uuid`), so a client can tell a queued prompt that has
//!   reached the conversation from one that has not.
//!
//! - **Held prompts** (#388): queued prompts withdrawn from Claude Code to
//!   be edited (`agent.prompt.hold`): one, and every one after it, wait in
//!   the host (`held`), in their places, until they are sent again under
//!   new uuids (`agent.prompt.release`, [`Live::rename`]). Their
//!   `cancelled` is no news. A session that ends leaves them unsent, as
//!   any it never took.
//!
//! - **Unsent prompts**: queued prompts the session never took, because it
//!   ended first (stopped, closed by itself, lost with the host). Claude
//!   Code does not keep them, so they would be lost: they move to `unsent`
//!   with their whole text, until a client takes them back
//!   ([`Live::take_unsent`], `agent.prompt.unsent`) to put in its reply box.
//!
//! - **Held messages**: messages from other sessions that the session's
//!   inbound policy holds rather than gives to Claude (`system` messages
//!   `peer_message_hold`, [`HoldFrame`]), from `state` `held` until
//!   `released` or `dropped`. While one is held, the agent needs you
//!   (`AgentInfo.live.held`); `agent.deliverHeld` releases it.
//!
//! It is live state: not stored, and a restart of strata-core starts it
//! empty, except for the tasks still running and the queued prompts: the
//! host lists them when it attaches ([`RunningTask`], [`Live::sync_running`],
//! [`HostQueued`], [`Live::sync_queued`]), so a background task that
//! outlives its turn, or a prompt still waiting, is known after a restart of
//! strata-core.
//! Everything in it the agent wrote is cleaned to one line of plain text
//! ([`title::clean_line`]).
//!
//! [`prices`]: super::spend::prices
//! [`title::clean_line`]: super::title::clean_line

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::adapter::util::str_field;
use super::attachment::Sent;
use super::claude_code::summarize_tool;
use super::idea::{IDLE_PARK_PROMPT, PARK_PROMPT};
use super::messages::text::cut_text;
use super::spend::prices;
use super::title::clean_line;

/// At most this many tasks are kept; past it the oldest that ended (else
/// the oldest) goes.
pub const MAX_TASKS: usize = 32;
/// Longest description, tool or type kept, in characters.
pub const MAX_LABEL: usize = 160;
/// Responses remembered per turn, so a repeated one is not counted twice.
const MAX_COUNTED: usize = 4096;
/// At most this many queued (and unsent) prompts are kept; past it the
/// oldest goes.
pub const MAX_QUEUED: usize = 32;
/// At most this many todo items are kept.
pub const MAX_TODOS: usize = 32;
/// How much of a queued prompt is shown, in characters.
pub const MAX_QUEUED_TEXT: usize = 2048;
/// At most this many held messages are kept; past it the oldest goes.
pub const MAX_HELD: usize = 16;
/// Why a message is held, where Claude Code drops it after its
/// `dialogExpiry` (about five minutes) unless it is delivered: the holds
/// between sessions in different permission modes. A setting's hold lasts.
const EXPIRING_CAUSES: [&str; 4] = [
    "mode-mismatch",
    "no-mode-asserted",
    "bypass-default",
    "mode-unknown",
];

/// A hosted agent's live status, as `AgentInfo.live` has it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    /// The tool call it is running: "Bash: cargo test". `null` between
    /// calls and outside a turn.
    pub tool: Option<String>,
    /// When the current (or last) turn began and ended, unix milliseconds;
    /// `turnEndedAt` is `null` while it runs.
    pub turn_started_at: Option<i64>,
    pub turn_ended_at: Option<i64>,
    /// The turn's output tokens and estimated cost, sub-agents included.
    pub tokens: u64,
    pub cost_usd: f64,
    /// Its sub-agents and background tasks, oldest first.
    pub tasks: Vec<Task>,
    /// How full its context is; `null` until Claude Code has said, and
    /// from a compaction until it says again.
    pub context: Option<Context>,
    /// Its todo list, in the agent's order.
    pub todos: Vec<Todo>,
    /// Prompts sent that the session is not done with, oldest first.
    pub queued: Vec<Queued>,
    /// Queued prompts the session ended without taking, oldest first.
    pub unsent: Vec<Queued>,
    /// Messages from other sessions held back from Claude, oldest first.
    /// While there is one, the agent needs you.
    pub held: Vec<Held>,
    /// Tool calls without a result yet: (call id, summary).
    #[serde(skip)]
    calls: Vec<(String, String)>,
    /// The responses counted this turn: (output tokens, cost) by id.
    #[serde(skip)]
    counted: HashMap<String, (u64, f64)>,
    /// The context's limit, as Claude Code last said it, and the model the
    /// main loop answered with then: the limit is that model's.
    #[serde(skip)]
    context_limit: Option<(Option<String>, u64)>,
    /// Todo tool calls without a result yet: (call id, the call).
    #[serde(skip)]
    todo_calls: Vec<(String, TodoCall)>,
    /// The model of the main loop's newest response.
    #[serde(skip)]
    response_model: Option<String>,
    /// Prompts that left the queue without the session taking them
    /// (withdrawn, cancelled, or the session ended first), by uuid, until
    /// the review notes they carried are put back ([`Self::was_untaken`]).
    #[serde(skip)]
    untaken: Vec<String>,
    /// The last `command_lifecycle` state of prompts not (yet) queued here,
    /// by uuid: a held prompt sent again under a new uuid can be reported
    /// before the host's answer names it (#388), and [`Self::rename`] takes
    /// it then.
    #[serde(skip)]
    unknown: Unknown,
    /// The session has reported a prompt (`command_lifecycle`), so it
    /// reports every one: a host older than uuids reports none.
    #[serde(skip)]
    reports: bool,
}

/// [`Live::unknown`]: bookkeeping, never a change worth publishing.
#[derive(Debug, Clone, Default)]
struct Unknown(Vec<(String, String)>);

impl PartialEq for Unknown {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Unknown {}

/// Untaken prompts remembered, at most.
const MAX_UNTAKEN: usize = 64;
/// Lifecycle states of unknown prompts remembered, at most.
const MAX_UNKNOWN: usize = 16;

/// How full a session's context is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Context {
    /// The tokens in it.
    pub tokens: u64,
    /// Where Claude Code compacts it (`autoCompactThreshold`), or its whole
    /// window while auto-compact is off.
    pub limit: u64,
}

/// One item of a session's todo list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    /// `TaskCreate`'s id for it; `None` for a `TodoWrite` item.
    #[serde(skip)]
    pub id: Option<String>,
    /// What is to be done ("Run the tests").
    pub text: String,
    /// The same, as it is being done ("Running the tests"), where given.
    pub active_form: Option<String>,
    pub status: TodoStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

impl TodoStatus {
    fn read(status: &str) -> Option<Self> {
        match status {
            "pending" => Some(Self::Pending),
            "in_progress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }
}

/// `TodoWrite`'s list: its `todos`, `{content, status, activeForm}` each.
/// `None` without one.
fn todo_list(input: &Value) -> Option<Vec<Todo>> {
    let items = input.get("todos")?.as_array()?;
    let list = items
        .iter()
        .filter_map(|item| {
            Some(Todo {
                id: None,
                text: text_field(item, "content")?,
                active_form: text_field(item, "activeForm"),
                status: str_field(item, "status")
                    .and_then(TodoStatus::read)
                    .unwrap_or(TodoStatus::Pending),
            })
        })
        .take(MAX_TODOS)
        .collect();
    Some(list)
}

/// A todo tool call, until its result.
#[derive(Debug, Clone, PartialEq)]
enum TodoCall {
    /// `TodoWrite`: the whole list.
    Write(Vec<Todo>),
    /// `TaskCreate`: an item, its id to come in the result.
    Create(Todo),
    /// `TaskUpdate`: changes to the item with that id.
    Update {
        task: String,
        status: Option<String>,
        text: Option<String>,
        active_form: Option<String>,
    },
}

/// The id in `TaskCreate`'s result: `Task #3 created successfully: ...`.
fn created_id(result: &Value) -> Option<String> {
    let text = match result.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => return None,
    };
    let rest = &text[text.find("Task #")? + "Task #".len()..];
    let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!id.is_empty() && rest[id.len()..].starts_with(" created")).then_some(id)
}

/// A message from another session that the session holds rather than
/// gives to Claude.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    /// The message's id in Claude Code's frames (`message_uuid`, else
    /// `hold_id`): its conversation items' id.
    pub key: String,
    /// Claude Code's handle for answering it (`decide_held_peer_message`),
    /// where its frames carry one. Not shown.
    #[serde(skip)]
    pub hold_id: Option<String>,
    /// Who sent it: its name, else its address, else "another session".
    pub from: String,
    /// Why it is held (`mode-mismatch`, `explicit-setting`, ...), as Claude
    /// Code says; `null` when it does not.
    pub cause: Option<String>,
    /// Claude Code drops it after a few minutes unless it is delivered.
    pub expires: bool,
    /// Whether it can be delivered from here: false where a setting holds
    /// it (Claude Code's `can_deliver`).
    pub can_deliver: bool,
    /// When it was held, unix milliseconds.
    pub held_at: i64,
}

/// One `peer_message_hold` frame, read: what became of a held message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldFrame {
    pub key: String,
    pub hold_id: Option<String>,
    pub from: String,
    /// `held`, `released` or `dropped`.
    pub state: String,
    pub cause: Option<String>,
    /// `dropped`: why (`expired`, `refused`, `dropped`, `discarded`).
    pub outcome: Option<String>,
    pub can_deliver: bool,
}

impl HoldFrame {
    /// `message` read as a `system` message of subtype
    /// `peer_message_hold`, its fields at the top level or in `data`.
    /// `None` for any other message, or one with no id.
    pub fn read(message: &Value) -> Option<Self> {
        if str_field(message, "type") != Some("system")
            || str_field(message, "subtype") != Some("peer_message_hold")
        {
            return None;
        }
        let text = |name: &str| {
            field(message, name)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        };
        let label = |name: &str| text(name).and_then(|s| clean_line(s, 64));
        let key = text("message_uuid")
            .or_else(|| text("hold_id"))
            .map(|k| cut_text(k, 128).0)?;
        let from = text("from_name")
            .or_else(|| text("from"))
            .and_then(|s| clean_line(s, MAX_LABEL))
            .unwrap_or_else(|| "another session".to_owned());
        Some(Self {
            key,
            hold_id: text("hold_id").map(|h| cut_text(h, 256).0),
            from,
            state: label("state").unwrap_or_else(|| "held".to_owned()),
            cause: label("cause"),
            outcome: label("outcome"),
            can_deliver: field(message, "can_deliver").and_then(Value::as_bool) != Some(false),
        })
    }
}

/// One sub-agent or background task.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub kind: TaskKind,
    /// A sub-agent's type (`Explore`), or what runs in the background
    /// (`Bash`, `Monitor`, ...). `null` when unknown.
    #[serde(rename = "type")]
    pub kind_type: Option<String>,
    pub description: String,
    pub status: TaskStatus,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    /// Tool calls it has made, where known (sub-agents report them).
    pub tools: Option<u64>,
    /// The tool it used last, where known.
    pub last_tool: Option<String>,
}

/// A prompt sent that the session is not done with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    /// The uuid it was sent with: its conversation item's `uuid` once the
    /// session has taken it.
    pub uuid: String,
    /// What the user wrote (or what was sent, after a restart of
    /// strata-core), cleaned and cut to [`MAX_QUEUED_TEXT`] characters.
    pub text: String,
    pub truncated: bool,
    /// When it was sent, unix milliseconds.
    pub sent_at: i64,
    /// The session took it: into the running turn, or as a turn of its own.
    /// Until then it waits, and can be withdrawn.
    pub taken: bool,
    /// It was sent while a turn ran, so it waits behind it. One sent to an
    /// idle agent is taken at once: clients need not show it as waiting.
    pub mid_turn: bool,
    /// Withdrawn from Claude Code to be edited, it waits in the host
    /// (`agent.prompt.hold`) until it is sent again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// What was attached to it ([`super::attachment`]): names, kinds and
    /// sizes, and the staged ids that give it back to the reply box.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Sent>,
    /// What to give back if it is never sent: the user's whole text (what
    /// the host kept, after a restart of strata-core). Not shown.
    #[serde(skip)]
    pub whole: String,
    /// `whole` is cut short (the host keeps only the start).
    #[serde(skip)]
    pub whole_truncated: bool,
    /// Held, Claude Code has said it is withdrawn (`cancelled`): out of its
    /// queue whatever the host's answer.
    #[serde(skip)]
    pub withdrawn: bool,
    /// Claude Code has reported it (`command_lifecycle`): it knows it, so
    /// it can be withdrawn, and is given back if never taken. One never
    /// reported (a host older than uuids) goes when the turn ends.
    #[serde(skip)]
    pub seen: bool,
    /// The host has not answered the call that sends it yet: a stop
    /// meanwhile does not end it, since the call goes on to resume the
    /// session with it.
    #[serde(skip)]
    pub in_flight: bool,
}

/// A queued prompt, as `agent.host.attach` reports it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostQueued {
    pub uuid: String,
    /// What the user wrote (the host keeps its start; a host older than
    /// that keeps what was sent).
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub sent_at: Option<i64>,
    #[serde(default)]
    pub taken: bool,
    /// `prompt` is cut short.
    #[serde(default)]
    pub truncated: bool,
    /// What strata-core said was attached to it (`attachments` on
    /// `agent.host.prompt`).
    #[serde(default)]
    pub attachments: Vec<Sent>,
    /// Held, to be edited (`agent.host.hold`).
    #[serde(default)]
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    /// A sub-agent (Claude Code's Agent tool), in the foreground or not.
    Agent,
    /// A background shell command, monitor or other task.
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    Done,
    Failed,
    Stopped,
}

impl TaskStatus {
    /// A status as `task_notification` (`completed`, `failed`, `stopped`)
    /// or `task_updated` (those, and `killed`, `pending`, `running`,
    /// `paused`) reports it; `None` for one that is not an end.
    fn ended(status: &str) -> Option<Self> {
        match status {
            "completed" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            "stopped" | "killed" => Some(Self::Stopped),
            _ => None,
        }
    }
}

/// A task still running in a session, as `agent.host.attach` reports it
/// (the host follows the same task messages).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningTask {
    pub task_id: String,
    /// Its `task_type` (`local_bash`, `local_agent`, ...).
    #[serde(default)]
    pub task_type: Option<String>,
    #[serde(default)]
    pub subagent_type: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// When the host saw it start, unix milliseconds.
    #[serde(default)]
    pub started_at: Option<i64>,
}

/// A field of a task message: at its top level (as the SDK's typed message
/// has it), else in its raw `data`.
fn field<'a>(message: &'a Value, name: &str) -> Option<&'a Value> {
    message
        .get(name)
        .filter(|v| !v.is_null())
        .or_else(|| message.get("data")?.get(name).filter(|v| !v.is_null()))
}

fn text_field(message: &Value, name: &str) -> Option<String> {
    field(message, name)
        .and_then(Value::as_str)
        .and_then(|s| clean_line(s, MAX_LABEL))
}

fn tool_uses(message: &Value) -> Option<u64> {
    field(message, "usage")?.get("tool_uses")?.as_u64()
}

fn blocks(message: &Value) -> &[Value] {
    match message.get("content") {
        Some(Value::Array(blocks)) => blocks,
        _ => &[],
    }
}

impl Live {
    /// The agent became busy: a new turn, its counts from zero. Tasks that
    /// ended go; running ones (background work) stay.
    pub fn begin_turn(&mut self, now: i64) {
        self.turn_started_at = Some(now);
        self.turn_ended_at = None;
        self.tokens = 0;
        self.cost_usd = 0.0;
        self.counted.clear();
        self.calls.clear();
        self.tool = None;
        self.tasks.retain(|t| t.status == TaskStatus::Running);
        self.todo_calls.clear();
        if self.todos.iter().all(|t| t.status == TodoStatus::Completed) {
            self.todos.clear();
        }
    }

    /// A held message's news: held (again, perhaps for another cause), or
    /// no longer.
    fn hold(&mut self, frame: HoldFrame, now: i64) {
        let at = self.held.iter().position(|h| h.key == frame.key);
        if frame.state != "held" {
            if let Some(at) = at {
                self.held.remove(at);
            }
            return;
        }
        let expires = frame
            .cause
            .as_deref()
            .is_some_and(|c| EXPIRING_CAUSES.contains(&c));
        match at {
            Some(at) => {
                let held = &mut self.held[at];
                held.cause = frame.cause;
                held.expires = expires;
                held.can_deliver = frame.can_deliver;
                if frame.hold_id.is_some() {
                    held.hold_id = frame.hold_id;
                }
            }
            None => {
                if self.held.len() >= MAX_HELD {
                    self.held.remove(0);
                }
                self.held.push(Held {
                    key: frame.key,
                    hold_id: frame.hold_id,
                    from: frame.from,
                    cause: frame.cause,
                    expires,
                    can_deliver: frame.can_deliver,
                    held_at: now,
                });
            }
        }
    }

    /// The messages held, taken: the session ended, and with it what it
    /// held.
    pub fn take_held(&mut self) -> Vec<Held> {
        std::mem::take(&mut self.held)
    }

    /// The agent stopped being busy: the turn is over, and so are its calls.
    pub fn end_turn(&mut self, now: i64) {
        if self.turn_started_at.is_some() && self.turn_ended_at.is_none() {
            self.turn_ended_at = Some(now);
        }
        self.calls.clear();
        self.tool = None;
        // A prompt Claude Code never reported is not followed: nothing
        // will say it is done.
        self.queued.retain(|q| q.seen || q.in_flight);
    }

    /// The session closed: nothing in it runs any more, and what it had
    /// queued will not run. What Claude Code had queued and not taken is
    /// kept as unsent; one still on its way stays queued, as the call
    /// sending it resumes the session. Returns the unsent ones past
    /// [`MAX_QUEUED`], oldest first, which are no longer kept.
    #[must_use = "what was attached to those dropped is still staged"]
    pub fn end_session(&mut self, now: i64) -> Vec<Queued> {
        // One sent behind the running turn that the session has not
        // reported yet: it had no time to, so it did not take it either. One
        // that began the turn was taken, reported or not.
        if std::mem::take(&mut self.reports) {
            for q in self
                .queued
                .iter_mut()
                .filter(|q| q.mid_turn && !q.in_flight)
            {
                q.seen = true;
            }
        }
        self.end_turn(now);
        for q in std::mem::take(&mut self.queued) {
            if q.in_flight {
                self.queued.push(q);
                continue;
            }
            if !q.taken {
                self.note_untaken(&q.uuid);
            }
            // strata's own prompt to park the conversation is not the
            // user's to have back.
            let own = [PARK_PROMPT, IDLE_PARK_PROMPT].contains(&q.whole.as_str());
            let empty = q.whole.trim().is_empty() && q.attachments.is_empty();
            if q.seen && !q.taken && !own && !empty {
                self.unsent.push(q);
            }
        }
        let skip = self.unsent.len().saturating_sub(MAX_QUEUED);
        let dropped = self.unsent.drain(..skip).collect();
        for task in self
            .tasks
            .iter_mut()
            .filter(|t| t.status == TaskStatus::Running)
        {
            task.status = TaskStatus::Stopped;
            task.ended_at = Some(now);
        }
        dropped
    }

    /// What the host says still runs when it attaches: those tasks run (one
    /// strata did not see start, as after a restart of strata-core, is
    /// added), and any other strata thought was running ended while it was
    /// not listening. Returns whether anything changed.
    pub fn sync_running(&mut self, running: &[RunningTask], now: i64) -> bool {
        let before = self.clone();
        for task in self
            .tasks
            .iter_mut()
            .filter(|t| t.status == TaskStatus::Running)
        {
            if !running.iter().any(|r| r.task_id == task.id) {
                task.end(TaskStatus::Done, now);
            }
        }
        for r in running.iter().take(MAX_TASKS) {
            let known = self
                .tasks
                .iter()
                .any(|t| t.id == r.task_id && t.status == TaskStatus::Running);
            if r.task_id.is_empty() || known {
                continue;
            }
            self.task(
                &json!({"type": "system", "subtype": "task_started", "task_id": r.task_id,
                    "task_type": r.task_type, "subagent_type": r.subagent_type,
                    "description": r.description}),
                now,
            );
            let started = r.started_at.filter(|&at| at > 0 && at <= now);
            if let (Some(at), Some(task)) =
                (started, self.tasks.iter_mut().find(|t| t.id == r.task_id))
            {
                task.started_at = at;
            }
        }
        *self != before
    }

    /// A prompt sent with `uuid`: queued until the session reports it done.
    /// `text` is what to show of it, `whole` what to give back if it is
    /// never sent (the user's text; empty for notes alone, which
    /// are not given back), `mid_turn` whether a turn ran when it was sent.
    pub fn queue(&mut self, uuid: &str, text: &str, whole: &str, mid_turn: bool, now: i64) {
        let (text, truncated) = cut_text(text, MAX_QUEUED_TEXT);
        self.queued.retain(|q| q.uuid != uuid);
        self.queued.push(Queued {
            uuid: uuid.to_owned(),
            text,
            truncated,
            sent_at: now,
            taken: false,
            mid_turn,
            held: false,
            whole: whole.to_owned(),
            whole_truncated: false,
            withdrawn: false,
            attachments: Vec::new(),
            seen: false,
            in_flight: true,
        });
        if self.queued.len() > MAX_QUEUED {
            self.queued.remove(0);
        }
    }

    /// The host has the prompt `uuid` (its call returned).
    pub fn sent(&mut self, uuid: &str) {
        if let Some(q) = self.queued.iter_mut().find(|q| q.uuid == uuid) {
            q.in_flight = false;
        }
    }

    /// Whether a prompt waits that the session has not taken (it would be
    /// lost with the session).
    pub fn waiting(&self) -> bool {
        self.queued.iter().any(|q| q.seen && !q.taken)
    }

    /// Notes what was attached to the queued prompt `uuid`.
    pub fn attach(&mut self, uuid: &str, attachments: Vec<Sent>) {
        if let Some(q) = self.queued.iter_mut().find(|q| q.uuid == uuid) {
            q.attachments = attachments;
        }
    }

    /// The unsent prompts, for a client to put back in its reply box: they
    /// are no longer kept.
    pub fn take_unsent(&mut self) -> Vec<Queued> {
        std::mem::take(&mut self.unsent)
    }

    /// Marks the prompt `uuid` and every one after it not taken as held,
    /// before the host is asked to hold them: their `cancelled` may come
    /// first. Returns whether `uuid` waits (is there, and not taken).
    pub fn hold_from(&mut self, uuid: &str) -> bool {
        let Some(at) = self.queued.iter().position(|q| q.uuid == uuid) else {
            return false;
        };
        if self.queued[at].taken {
            return false;
        }
        for q in self.queued[at..].iter_mut().filter(|q| !q.taken && !q.held) {
            q.held = true;
            q.withdrawn = false;
        }
        true
    }

    /// Where moving the prompt `uuid` to place `to` among those not taken
    /// (past the end, the last) starts: `None` when it is taken or not
    /// here, `Some(None)` when it is there already, else the prompt at the
    /// earlier of its place and `to`, from which every one not taken is
    /// withdrawn and sent again (#389).
    pub fn move_from(&self, uuid: &str, to: usize) -> Option<Option<String>> {
        let waiting: Vec<&Queued> = self.queued.iter().filter(|q| !q.taken).collect();
        let at = waiting.iter().position(|q| q.uuid == uuid)?;
        let to = to.min(waiting.len() - 1);
        if to == at {
            return Some(None);
        }
        Some(Some(waiting[at.min(to)].uuid.clone()))
    }

    /// The prompts `order` names, in that order, in the places they had
    /// between them; the others stay where they are. One `order` does not
    /// name stays too, and a name not here is passed over.
    pub fn reorder(&mut self, order: &[String]) {
        let slots: Vec<usize> = (0..self.queued.len())
            .filter(|&i| order.contains(&self.queued[i].uuid))
            .collect();
        let mut moved: Vec<Queued> = order
            .iter()
            .filter_map(|u| self.queued.iter().find(|q| &q.uuid == u).cloned())
            .collect();
        // A uuid named twice is taken once.
        let mut seen = std::collections::HashSet::new();
        moved.retain(|q| seen.insert(q.uuid.clone()));
        if moved.len() != slots.len() {
            return;
        }
        for (slot, q) in slots.into_iter().zip(moved) {
            self.queued[slot] = q;
        }
    }

    /// The host's hold call failed: what it holds is not known. Those
    /// Claude Code said it withdrew are held; the others are not.
    pub fn hold_unknown(&mut self) {
        for q in &mut self.queued {
            q.held = q.held && q.withdrawn;
        }
    }

    /// The prompts the host holds are `uuids`, exactly.
    pub fn set_held(&mut self, uuids: &[String]) {
        for q in &mut self.queued {
            q.held = uuids.contains(&q.uuid);
        }
    }

    /// The prompt `uuid` waits held behind others (sent while they were).
    pub fn mark_held(&mut self, uuid: &str) {
        if let Some(q) = self.queued.iter_mut().find(|q| q.uuid == uuid) {
            q.held = true;
            q.mid_turn = true;
            q.seen = true;
        }
    }

    /// Whether the prompt `uuid` had attachments.
    pub fn attachments_of(&self, uuid: &str) -> bool {
        self.queued
            .iter()
            .any(|q| q.uuid == uuid && !q.attachments.is_empty())
    }

    /// Whether the prompt `uuid` is held.
    pub fn is_held(&self, uuid: &str) -> bool {
        self.queued.iter().any(|q| q.uuid == uuid && q.held)
    }

    /// The held prompt `uuid` was sent again as `new`, in its place; with
    /// `text` (the user's own, edited), shown as `shown`. Returns whether
    /// it was there.
    pub fn rename(&mut self, uuid: &str, new: &str, text: Option<(&str, &str)>) -> bool {
        let Some(q) = self.queued.iter_mut().find(|q| q.uuid == uuid) else {
            return false;
        };
        q.uuid = new.to_owned();
        q.held = false;
        q.withdrawn = false;
        q.taken = false;
        // The host has it, and Claude Code will report it under `new`.
        q.seen = true;
        q.in_flight = false;
        if let Some((whole, shown)) = text {
            let (cut, truncated) = cut_text(shown, MAX_QUEUED_TEXT);
            q.text = cut;
            q.truncated = truncated;
            q.whole = whole.to_owned();
            q.whole_truncated = false;
        }
        // Reported already, before the host's answer named it.
        if let Some(at) = self.unknown.0.iter().position(|(u, _)| u == new) {
            let (_, state) = self.unknown.0.remove(at);
            self.lifecycle(&json!({"command_uuid": new, "state": state}));
        }
        true
    }

    /// The prompt `uuid`: what the user wrote of it, whole (or its start,
    /// `true`, after a restart of strata-core).
    pub fn whole(&self, uuid: &str) -> Option<(String, bool)> {
        self.queued
            .iter()
            .find(|q| q.uuid == uuid)
            .map(|q| (q.whole.clone(), q.whole_truncated))
    }

    /// The user withdrew the prompt `uuid` before the session took it.
    /// Returns whether it was there.
    pub fn withdraw(&mut self, uuid: &str) -> bool {
        let gone = self.unqueue(uuid);
        if gone {
            self.note_untaken(uuid);
        }
        gone
    }

    fn note_untaken(&mut self, uuid: &str) {
        self.untaken.push(uuid.to_owned());
        let skip = self.untaken.len().saturating_sub(MAX_UNTAKEN);
        self.untaken.drain(..skip);
    }

    /// Whether the prompt `uuid` left the queue untaken; it is forgotten
    /// once asked.
    pub fn was_untaken(&mut self, uuid: &str) -> bool {
        let before = self.untaken.len();
        self.untaken.retain(|u| u != uuid);
        self.untaken.len() != before
    }

    /// Whether the session has taken the prompt `uuid`: it says so, or the
    /// prompt has left the queue (done, or never reported by an older
    /// host). Whether one left untaken is [`Self::was_untaken`], which the
    /// caller asks first.
    pub fn taken(&self, uuid: &str) -> bool {
        self.queued
            .iter()
            .find(|q| q.uuid == uuid)
            .is_none_or(|q| q.taken)
    }

    /// The prompt `uuid` is gone: done, or never sent. Returns whether it
    /// was there.
    pub fn unqueue(&mut self, uuid: &str) -> bool {
        let before = self.queued.len();
        self.queued.retain(|q| q.uuid != uuid);
        self.queued.len() != before
    }

    /// What the host says is still queued when it attaches: those prompts
    /// (with the text strata-core kept, where it has one), and no others.
    /// Returns whether anything changed.
    pub fn sync_queued(&mut self, reported: &[HostQueued], now: i64) -> bool {
        let before = self.queued.clone();
        let mut queued = Vec::new();
        for r in reported.iter().filter(|r| !r.uuid.is_empty()) {
            let mut q = match self.queued.iter().find(|q| q.uuid == r.uuid) {
                Some(known) => known.clone(),
                None => {
                    let shown = if r.prompt.trim().is_empty() && !r.attachments.is_empty() {
                        ""
                    } else if r.prompt.trim().is_empty() {
                        "Notes"
                    } else {
                        &r.prompt
                    };
                    let (text, truncated) = cut_text(shown, MAX_QUEUED_TEXT);
                    Queued {
                        uuid: r.uuid.clone(),
                        text,
                        truncated,
                        sent_at: r.sent_at.filter(|&at| at > 0 && at <= now).unwrap_or(now),
                        taken: false,
                        // Still waiting when strata-core came back.
                        mid_turn: true,
                        held: false,
                        whole: r.prompt.clone(),
                        whole_truncated: r.truncated,
                        withdrawn: false,
                        attachments: r.attachments.clone(),
                        seen: true,
                        in_flight: false,
                    }
                }
            };
            q.taken = r.taken;
            q.held = r.held;
            q.seen = true;
            queued.push(q);
        }
        let skip = queued.len().saturating_sub(MAX_QUEUED);
        self.queued = queued.split_off(skip);
        self.queued != before
    }

    /// A `command_lifecycle` message: a prompt `started` is taken, one
    /// `completed` or `cancelled` is done, one `queued` again (an interrupt
    /// put it back) waits again.
    fn lifecycle(&mut self, message: &Value) {
        let Some(uuid) = str_field(message, "command_uuid") else {
            return;
        };
        self.reports = true;
        // Not queued here (yet): kept, for [`Self::rename`].
        if !self.queued.iter().any(|q| q.uuid == uuid) {
            if let Some(state) = str_field(message, "state") {
                let unknown = &mut self.unknown.0;
                unknown.retain(|(u, _)| u != uuid);
                unknown.push((uuid.to_owned(), state.to_owned()));
                let skip = unknown.len().saturating_sub(MAX_UNKNOWN);
                unknown.drain(..skip);
            }
        }
        match str_field(message, "state") {
            Some("started") | Some("queued") => {
                let taken = str_field(message, "state") == Some("started");
                if let Some(q) = self.queued.iter_mut().find(|q| q.uuid == uuid) {
                    q.taken = taken;
                    q.seen = true;
                }
            }
            Some("completed") => {
                self.unqueue(uuid);
            }
            // Withdrawn to be held: it waits in the host.
            Some("cancelled") if self.queued.iter().any(|q| q.uuid == uuid && q.held) => {
                if let Some(q) = self.queued.iter_mut().find(|q| q.uuid == uuid) {
                    q.withdrawn = true;
                }
            }
            Some("cancelled") => {
                let taken = self.queued.iter().any(|q| q.uuid == uuid && q.taken);
                if self.unqueue(uuid) && !taken {
                    self.note_untaken(uuid);
                }
            }
            _ => {}
        }
    }

    /// Reads one SDK message. Returns whether anything changed.
    pub fn observe(&mut self, message: &Value, now: i64) -> bool {
        let before = self.clone();
        match str_field(message, "type") {
            Some("assistant") => self.assistant(message),
            Some("user") if !is_subagent(message) => {
                for block in blocks(message) {
                    if str_field(block, "type") == Some("tool_result") {
                        if let Some(id) = str_field(block, "tool_use_id") {
                            self.calls.retain(|(call, _)| call != id);
                            self.todo_result(id, block);
                        }
                    }
                }
            }
            Some("strata_context") => self.context_said(message),
            Some("system") if str_field(message, "subtype") == Some("compact_boundary") => {
                self.context = None;
            }
            Some("system") => {
                self.task(message, now);
                if let Some(frame) = HoldFrame::read(message) {
                    self.hold(frame, now);
                }
            }
            Some("command_lifecycle") => self.lifecycle(message),
            _ => {}
        }
        self.tool = self.calls.last().map(|(_, s)| s.clone());
        *self != before
    }

    /// The host's `strata_context`: what Claude Code says of the context.
    fn context_said(&mut self, message: &Value) {
        let int = |name| message.get(name).and_then(Value::as_u64);
        let (Some(tokens), Some(window)) = (int("total_tokens"), int("raw_max_tokens")) else {
            return;
        };
        let limit = int("auto_compact_threshold").unwrap_or(window);
        if limit == 0 {
            return;
        }
        self.context_limit = Some((self.response_model.clone(), limit));
        self.context = Some(Context { tokens, limit });
    }

    /// A main-loop todo tool call: held until its result says Claude Code
    /// took it, since a refused call changes nothing.
    fn todo_call(&mut self, id: &str, name: &str, input: &Value) {
        let call = match name {
            // Without a list, there is nothing to replace the list with.
            "TodoWrite" => match todo_list(input) {
                Some(list) => TodoCall::Write(list),
                None => return,
            },
            "TaskCreate" => {
                let Some(text) = text_field(input, "subject") else {
                    return;
                };
                TodoCall::Create(Todo {
                    id: None,
                    text,
                    active_form: text_field(input, "activeForm"),
                    status: TodoStatus::Pending,
                })
            }
            "TaskUpdate" => {
                let task = match input.get("taskId") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Number(n)) => n.to_string(),
                    _ => return,
                };
                TodoCall::Update {
                    task,
                    status: str_field(input, "status").map(str::to_owned),
                    text: text_field(input, "subject"),
                    active_form: text_field(input, "activeForm"),
                }
            }
            _ => return,
        };
        self.todo_calls.retain(|(c, _)| c != id);
        self.todo_calls.push((id.to_owned(), call));
        if self.todo_calls.len() > MAX_TODOS {
            self.todo_calls.remove(0);
        }
    }

    /// A main-loop tool result: a todo call it answers takes effect unless
    /// it was refused. A `TaskCreate`'s adds its item under the id the
    /// result reports.
    fn todo_result(&mut self, call: &str, result: &Value) {
        let Some(at) = self.todo_calls.iter().position(|(c, _)| c == call) else {
            return;
        };
        let (_, call) = self.todo_calls.remove(at);
        if result.get("is_error").and_then(Value::as_bool) == Some(true) {
            return;
        }
        match call {
            TodoCall::Write(list) => self.todos = list,
            TodoCall::Create(mut todo) => {
                let Some(id) = created_id(result) else {
                    return;
                };
                self.todos.retain(|t| t.id.as_deref() != Some(id.as_str()));
                if self.todos.len() >= MAX_TODOS {
                    match self
                        .todos
                        .iter()
                        .position(|t| t.status == TodoStatus::Completed)
                    {
                        Some(done) => {
                            self.todos.remove(done);
                        }
                        None => return,
                    }
                }
                todo.id = Some(id);
                self.todos.push(todo);
            }
            TodoCall::Update {
                task,
                status,
                text,
                active_form,
            } => {
                let Some(at) = self
                    .todos
                    .iter()
                    .position(|t| t.id.as_deref() == Some(task.as_str()))
                else {
                    return;
                };
                if status.as_deref() == Some("deleted") {
                    self.todos.remove(at);
                    return;
                }
                let todo = &mut self.todos[at];
                if let Some(status) = status.as_deref().and_then(TodoStatus::read) {
                    todo.status = status;
                }
                if let Some(text) = text {
                    todo.text = text;
                }
                if let Some(form) = active_form {
                    todo.active_form = Some(form);
                }
            }
        }
    }

    fn assistant(&mut self, message: &Value) {
        let usage = message
            .get("usage")
            .filter(|u| u.is_object())
            .map(prices::Usage::from_json);
        if !is_subagent(message) {
            // Another model than the limit was said for (a switch): its
            // window may differ, so nothing shows until Claude Code says
            // again. `<synthetic>` is Claude Code's own placeholder reply.
            if let Some(model) = str_field(message, "model").filter(|m| !m.starts_with('<')) {
                if matches!(&self.context_limit, Some((Some(was), _)) if was != model) {
                    self.context_limit = None;
                    self.context = None;
                }
                self.response_model = Some(model.to_owned());
            }
            // The main loop's response is what the context now holds.
            if let (Some(u), Some((_, limit))) = (&usage, &self.context_limit) {
                let tokens = u.input + u.cache_read + u.cache_write;
                if tokens > 0 {
                    self.context = Some(Context {
                        tokens,
                        limit: *limit,
                    });
                }
            }
        }
        if let Some(usage) = usage {
            let cost = str_field(message, "model")
                .and_then(prices::lookup)
                .map(|p| prices::cost(p, &usage))
                .unwrap_or(0.0);
            // Claude Code sends one message per content block of a
            // response, each with the response's usage: the largest counts.
            let key = str_field(message, "message_id").or_else(|| str_field(message, "uuid"));
            let (tokens, cost) = match key {
                Some(key) => {
                    let seen = self.counted.get(key).copied().unwrap_or((0, 0.0));
                    let now = (usage.output.max(seen.0), cost.max(seen.1));
                    if self.counted.len() < MAX_COUNTED || self.counted.contains_key(key) {
                        self.counted.insert(key.to_owned(), now);
                    }
                    (now.0 - seen.0, now.1 - seen.1)
                }
                None => (usage.output, cost),
            };
            self.tokens += tokens;
            self.cost_usd += cost;
        }
        if is_subagent(message) {
            return;
        }
        for block in blocks(message) {
            if str_field(block, "type") != Some("tool_use") {
                continue;
            }
            let (Some(id), Some(name)) = (str_field(block, "id"), str_field(block, "name")) else {
                continue;
            };
            let input = block.get("input").unwrap_or(&Value::Null);
            self.todo_call(id, name, input);
            let summary = clean_line(&summarize_tool(name, input), MAX_LABEL)
                .unwrap_or_else(|| "tool".into());
            self.calls.retain(|(call, _)| call != id);
            self.calls.push((id.to_owned(), summary));
            // Calls whose results never came (an interrupted batch) must
            // not pile up.
            if self.calls.len() > MAX_TASKS {
                self.calls.remove(0);
            }
        }
    }

    fn task(&mut self, message: &Value, now: i64) {
        let subtype = str_field(message, "subtype").unwrap_or("");
        if !subtype.starts_with("task_") {
            return;
        }
        let Some(id) = field(message, "task_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        match subtype {
            "task_started" => {
                let (kind, kind_type) = kind(message);
                let task = Task {
                    id: id.to_owned(),
                    kind,
                    kind_type,
                    description: text_field(message, "description").unwrap_or_default(),
                    status: TaskStatus::Running,
                    started_at: now,
                    ended_at: None,
                    tools: None,
                    last_tool: None,
                };
                match self.tasks.iter_mut().find(|t| t.id == id) {
                    // Another run of the same task (a resumed sub-agent).
                    Some(old) => {
                        let description = if task.description.is_empty() {
                            std::mem::take(&mut old.description)
                        } else {
                            task.description.clone()
                        };
                        *old = Task {
                            description,
                            ..task
                        };
                    }
                    None => self.add(task),
                }
            }
            "task_progress" => {
                let Some(task) = self.find(id, message, now) else {
                    return;
                };
                if let Some(n) = tool_uses(message) {
                    task.tools = Some(n);
                }
                if let Some(tool) = text_field(message, "last_tool_name") {
                    task.last_tool = Some(tool);
                }
            }
            "task_notification" => {
                let status = field(message, "status")
                    .and_then(Value::as_str)
                    .and_then(TaskStatus::ended)
                    .unwrap_or(TaskStatus::Done);
                let tools = tool_uses(message);
                if let Some(task) = self.find(id, message, now) {
                    task.end(status, now);
                    if tools.is_some() {
                        task.tools = tools;
                    }
                }
            }
            "task_updated" => {
                let status = message
                    .get("status")
                    .and_then(Value::as_str)
                    .or_else(|| field(message, "patch")?.get("status")?.as_str())
                    .and_then(TaskStatus::ended);
                if let Some(status) = status {
                    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                        task.end(status, now);
                    }
                }
            }
            _ => {}
        }
    }

    /// The task `id`; one whose start was missed is added from what this
    /// message says.
    fn find(&mut self, id: &str, message: &Value, now: i64) -> Option<&mut Task> {
        if !self.tasks.iter().any(|t| t.id == id) {
            let (kind, kind_type) = kind(message);
            self.add(Task {
                id: id.to_owned(),
                kind,
                kind_type,
                description: text_field(message, "description").unwrap_or_default(),
                status: TaskStatus::Running,
                started_at: now,
                ended_at: None,
                tools: None,
                last_tool: None,
            });
        }
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    fn add(&mut self, task: Task) {
        if self.tasks.len() >= MAX_TASKS {
            let at = self
                .tasks
                .iter()
                .position(|t| t.status != TaskStatus::Running)
                .unwrap_or(0);
            self.tasks.remove(at);
        }
        self.tasks.push(task);
    }
}

impl Task {
    fn end(&mut self, status: TaskStatus, now: i64) {
        // The first end counts: a notification after a `task_updated` says
        // nothing new.
        if self.status == TaskStatus::Running {
            self.status = status;
            self.ended_at = Some(now);
        }
    }
}

fn is_subagent(message: &Value) -> bool {
    message
        .get("parent_tool_use_id")
        .is_some_and(|v| !v.is_null())
}

/// What a task is, from its `task_type` (`local_agent`, `local_bash`,
/// `local_workflow`, `monitor`, `mcp_task`, ...) and `subagent_type`.
fn kind(message: &Value) -> (TaskKind, Option<String>) {
    let task_type = field(message, "task_type")
        .and_then(Value::as_str)
        .unwrap_or("");
    let subagent = text_field(message, "subagent_type");
    if subagent.is_some() || task_type.ends_with("agent") {
        return (TaskKind::Agent, subagent);
    }
    let label = match task_type {
        "local_bash" => Some("Bash".to_owned()),
        "" => None,
        other => {
            let words = other
                .strip_prefix("local_")
                .unwrap_or(other)
                .replace('_', " ");
            clean_line(&words, MAX_LABEL)
        }
    };
    (TaskKind::Background, label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(id: &str, task_type: &str, subagent: Option<&str>, description: &str) -> Value {
        // As the host sends a TaskStartedMessage: its typed fields, and the
        // raw message in `data`.
        let mut data = json!({"type": "system", "subtype": "task_started", "task_id": id,
            "description": description, "task_type": task_type, "uuid": "u", "session_id": "s"});
        if let Some(s) = subagent {
            data["subagent_type"] = json!(s);
        }
        json!({"type": "system", "subtype": "task_started", "data": data, "task_id": id,
            "description": description, "uuid": "u", "session_id": "s",
            "tool_use_id": "toolu_x", "task_type": task_type})
    }

    #[test]
    fn the_current_tool_is_the_newest_call_without_a_result() {
        let mut live = Live::default();
        live.begin_turn(1);
        let call = |id: &str, cmd: &str| {
            json!({"type": "assistant", "model": "claude-opus-5-5", "content": [
                {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": cmd}}]})
        };
        let result = |id: &str| json!({"type": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]});
        assert!(live.observe(&call("t1", "cargo build"), 2));
        assert_eq!(live.tool.as_deref(), Some("Bash: cargo build"));
        live.observe(&call("t2", "cargo test\n-p x"), 3);
        assert_eq!(live.tool.as_deref(), Some("Bash: cargo test"));
        live.observe(&result("t2"), 4);
        assert_eq!(live.tool.as_deref(), Some("Bash: cargo build"));
        // A sub-agent's calls are its own.
        let helper = json!({"type": "assistant", "parent_tool_use_id": "t9", "content": [
            {"type": "tool_use", "id": "g1", "name": "Grep", "input": {"pattern": "x"}}]});
        live.observe(&helper, 5);
        assert_eq!(live.tool.as_deref(), Some("Bash: cargo build"));
        live.observe(&result("t1"), 6);
        assert_eq!(live.tool, None);
        live.observe(&call("t3", "ls"), 7);
        live.end_turn(8);
        assert_eq!(
            (
                live.tool.as_deref(),
                live.turn_started_at,
                live.turn_ended_at
            ),
            (None, Some(1), Some(8))
        );
    }

    #[test]
    fn the_context_is_what_claude_code_said_then_the_newest_response() {
        let mut live = Live::default();
        live.begin_turn(1);
        let response = |input: u64, read: u64, write: u64| {
            json!({"type": "assistant", "model": "claude-opus-5-5", "message_id": format!("m{input}"),
                "usage": {"input_tokens": input, "output_tokens": 5,
                    "cache_read_input_tokens": read, "cache_creation_input_tokens": write},
                "content": [{"type": "text", "text": "hi"}]})
        };
        // Unknown until Claude Code says where it compacts.
        live.observe(&response(10, 20_000, 30), 2);
        assert_eq!(live.context, None);
        let said = json!({"type": "strata_context", "total_tokens": 62_000,
            "raw_max_tokens": 200_000, "auto_compact_threshold": 100_000});
        assert!(live.observe(&said, 3));
        assert_eq!(
            live.context,
            Some(Context {
                tokens: 62_000,
                limit: 100_000
            })
        );
        // A main-loop response: all it sent; a sub-agent's has its own context.
        live.observe(&response(100, 70_000, 900), 4);
        assert_eq!(
            live.context,
            Some(Context {
                tokens: 71_000,
                limit: 100_000
            })
        );
        let mut sub = response(5, 1_000, 0);
        sub["parent_tool_use_id"] = json!("t9");
        live.observe(&sub, 5);
        assert_eq!(live.context.unwrap().tokens, 71_000);
        // It stays between turns.
        live.end_turn(6);
        live.begin_turn(7);
        assert_eq!(live.context.unwrap().tokens, 71_000);
        // A compaction clears it until Claude Code says again.
        live.observe(
            &json!({"type": "system", "subtype": "compact_boundary", "data": {}}),
            8,
        );
        assert_eq!(live.context, None);
        // Without auto-compact, the limit is the window.
        let off = json!({"type": "strata_context", "total_tokens": 9_000,
            "raw_max_tokens": 200_000, "auto_compact_threshold": null});
        live.observe(&off, 9);
        assert_eq!(
            live.context,
            Some(Context {
                tokens: 9_000,
                limit: 200_000
            })
        );
        let json = serde_json::to_value(&live).unwrap();
        assert_eq!(json["context"], json!({"tokens": 9_000, "limit": 200_000}));
    }

    fn call(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "assistant", "model": "claude-opus-5-5", "content": [
            {"type": "tool_use", "id": id, "name": name, "input": input}]})
    }

    fn tool_result(id: &str, content: Value, error: bool) -> Value {
        json!({"type": "user", "content": [
            {"type": "tool_result", "tool_use_id": id, "content": content, "is_error": error}]})
    }

    /// A todo call, and its result: taken.
    fn todo_taken(live: &mut Live, id: &str, name: &str, input: Value, now: i64) {
        live.observe(&call(id, name, input), now);
        live.observe(&tool_result(id, json!("ok"), false), now);
    }

    #[test]
    fn todo_write_replaces_the_list() {
        let mut live = Live::default();
        live.begin_turn(1);
        let list = json!({"todos": [
            {"content": "Read the strip", "status": "completed", "activeForm": "Reading the strip"},
            {"content": "Run the tests\n\u{202e}now", "status": "in_progress", "activeForm": "Running the tests"},
            {"content": "Write it", "status": "pending"},
            {"content": "", "status": "pending"}]});
        live.observe(&call("t1", "TodoWrite", list), 2);
        // Not until Claude Code takes it.
        assert!(live.todos.is_empty());
        assert!(live.observe(&tool_result("t1", json!("ok"), false), 2));
        let json = serde_json::to_value(&live).unwrap();
        assert_eq!(
            json["todos"],
            json!([
                {"text": "Read the strip", "activeForm": "Reading the strip", "status": "completed"},
                {"text": "Run the tests now", "activeForm": "Running the tests", "status": "in_progress"},
                {"text": "Write it", "activeForm": null, "status": "pending"}])
        );
        // A sub-agent's list is its own.
        let mut sub = call("t2", "TodoWrite", json!({"todos": []}));
        sub["parent_tool_use_id"] = json!("t9");
        live.observe(&sub, 3);
        let mut sub_result = tool_result("t2", json!("ok"), false);
        sub_result["parent_tool_use_id"] = json!("t9");
        live.observe(&sub_result, 3);
        assert_eq!(live.todos.len(), 3);
        // A refused call, or one without a list, changes nothing.
        live.observe(&call("t5", "TodoWrite", json!({"todos": []})), 3);
        live.observe(&tool_result("t5", json!("InputValidationError"), true), 3);
        todo_taken(&mut live, "t6", "TodoWrite", json!({"items": "x"}), 3);
        assert_eq!(live.todos.len(), 3);
        // Bounded.
        let many: Vec<Value> = (0..40)
            .map(|i| json!({"content": format!("item {i}"), "status": "pending"}))
            .collect();
        todo_taken(&mut live, "t3", "TodoWrite", json!({"todos": many}), 4);
        assert_eq!(live.todos.len(), MAX_TODOS);
        // An empty list clears it at once.
        todo_taken(&mut live, "t4", "TodoWrite", json!({"todos": []}), 5);
        assert!(live.todos.is_empty());
    }

    #[test]
    fn a_list_all_done_goes_when_the_next_turn_begins() {
        let mut live = Live::default();
        live.begin_turn(1);
        let list = |status: &str| {
            json!({"todos": [
                {"content": "a", "status": "completed"}, {"content": "b", "status": status}]})
        };
        todo_taken(&mut live, "t1", "TodoWrite", list("in_progress"), 2);
        live.end_turn(3);
        live.begin_turn(4);
        assert_eq!(live.todos.len(), 2);
        todo_taken(&mut live, "t2", "TodoWrite", list("completed"), 5);
        live.end_turn(6);
        assert_eq!(live.todos.len(), 2);
        live.begin_turn(7);
        assert!(live.todos.is_empty());
    }

    #[test]
    fn task_tools_add_and_update_items_by_id() {
        let mut live = Live::default();
        live.begin_turn(1);
        let create = |subject: &str| json!({"subject": subject, "description": "x", "activeForm": format!("{subject}ing")});
        live.observe(&call("c1", "TaskCreate", create("Test")), 2);
        // Not there until its result gives its id.
        assert!(live.todos.is_empty());
        live.observe(
            &tool_result("c1", json!("Task #1 created successfully: Test"), false),
            3,
        );
        live.observe(&call("c2", "TaskCreate", create("Build")), 4);
        let text = json!([{"type": "text", "text": "Task #2 created successfully: Build"}]);
        live.observe(&tool_result("c2", text, false), 5);
        // One refused is not added.
        live.observe(&call("c3", "TaskCreate", create("Nope")), 6);
        live.observe(
            &tool_result("c3", json!("Task #3 created successfully"), true),
            7,
        );
        let texts = |live: &Live| {
            live.todos
                .iter()
                .map(|t| (t.text.clone(), t.status))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            texts(&live),
            [
                ("Test".into(), TodoStatus::Pending),
                ("Build".into(), TodoStatus::Pending)
            ]
        );
        assert_eq!(live.todos[0].active_form.as_deref(), Some("Testing"));
        let update = |live: &mut Live, id: &str, input: Value| {
            todo_taken(live, id, "TaskUpdate", input, 8);
        };
        update(
            &mut live,
            "u1",
            json!({"taskId": "1", "status": "in_progress"}),
        );
        update(
            &mut live,
            "u2",
            json!({"taskId": "2", "subject": "Build it"}),
        );
        update(
            &mut live,
            "u3",
            json!({"taskId": "7", "status": "completed"}),
        );
        // A refused update changes nothing.
        live.observe(
            &call(
                "u5",
                "TaskUpdate",
                json!({"taskId": "2", "status": "completed"}),
            ),
            9,
        );
        live.observe(&tool_result("u5", json!("No such task"), true), 9);
        assert_eq!(
            texts(&live),
            [
                ("Test".into(), TodoStatus::InProgress),
                ("Build it".into(), TodoStatus::Pending)
            ]
        );
        update(&mut live, "u4", json!({"taskId": "1", "status": "deleted"}));
        assert_eq!(texts(&live), [("Build it".into(), TodoStatus::Pending)]);
        assert_eq!(
            created_id(&json!({"content": "Updated task #2 status"})),
            None
        );
    }

    #[test]
    fn another_model_hides_the_context_until_claude_code_says_again() {
        let mut live = Live::default();
        live.begin_turn(1);
        let response = |model: &str, input: u64| {
            json!({"type": "assistant", "model": model, "message_id": format!("{model}{input}"),
                "usage": {"input_tokens": input, "output_tokens": 5},
                "content": [{"type": "text", "text": "hi"}]})
        };
        let said = |tokens: u64, threshold: u64| {
            json!({"type": "strata_context", "total_tokens": tokens,
                "raw_max_tokens": threshold * 2, "auto_compact_threshold": threshold})
        };
        live.observe(&response("claude-opus-5-5", 10_000), 2);
        live.observe(&said(10_000, 900_000), 3);
        // Claude Code's own placeholder reply and a sub-agent on another
        // model are not a switch.
        live.observe(&response("<synthetic>", 0), 4);
        let mut sub = response("claude-haiku-5-5", 3_000);
        sub["parent_tool_use_id"] = json!("t9");
        live.observe(&sub, 4);
        live.observe(&response("claude-opus-5-5", 20_000), 4);
        assert_eq!(
            live.context,
            Some(Context {
                tokens: 20_000,
                limit: 900_000
            })
        );
        // Switched: the old limit is not this model's.
        live.observe(&response("claude-sonnet-5-5", 150_000), 5);
        assert_eq!(live.context, None);
        live.observe(&response("claude-sonnet-5-5", 151_000), 6);
        assert_eq!(live.context, None);
        // Said again, for the new model.
        live.observe(&said(152_000, 160_000), 7);
        live.observe(&response("claude-sonnet-5-5", 153_000), 8);
        assert_eq!(
            live.context,
            Some(Context {
                tokens: 153_000,
                limit: 160_000
            })
        );
    }

    #[test]
    fn a_turn_counts_each_response_once() {
        let mut live = Live::default();
        live.begin_turn(1);
        let block = |id: &str, output: u64| {
            json!({"type": "assistant", "model": "claude-opus-5-5", "message_id": id,
                "usage": {"input_tokens": 1000, "output_tokens": output, "cache_read_input_tokens": 0},
                "content": [{"type": "text", "text": "hi"}]})
        };
        live.observe(&block("m1", 100), 2);
        live.observe(&block("m1", 100), 3);
        live.observe(&block("m1", 150), 4);
        let mut sub = block("m2", 50);
        sub["parent_tool_use_id"] = json!("t9");
        live.observe(&sub, 5);
        assert_eq!(live.tokens, 200);
        // Opus 5.5: $4 in, $20 out per million.
        let expected = (2000.0 * 4.0 + 200.0 * 20.0) / 1e6;
        assert!(
            (live.cost_usd - expected).abs() < 1e-12,
            "{}",
            live.cost_usd
        );
        // An unknown model costs nothing, and still counts its tokens.
        let mut odd = block("m3", 10);
        odd["model"] = json!("someone-else");
        live.observe(&odd, 6);
        assert_eq!(live.tokens, 210);
        assert!((live.cost_usd - expected).abs() < 1e-12);
        live.begin_turn(7);
        assert_eq!((live.tokens, live.cost_usd), (0, 0.0));
    }

    #[test]
    fn tasks_start_progress_and_end() {
        let mut live = Live::default();
        live.begin_turn(1);
        live.observe(
            &started("a1", "local_agent", Some("Explore"), "Find the toasts"),
            2,
        );
        live.observe(
            &started("b1", "local_bash", None, "nix build .#strata-shell"),
            3,
        );
        live.observe(&started("w1", "monitor", None, "Watch the log"), 3);
        live.observe(
            &json!({"type": "system", "subtype": "task_progress", "task_id": "a1",
                "description": "Find the toasts", "usage": {"total_tokens": 10, "tool_uses": 6, "duration_ms": 1},
                "last_tool_name": "Grep", "uuid": "u", "session_id": "s"}),
            4,
        );
        live.observe(
            &json!({"type": "system", "subtype": "task_notification", "task_id": "a1",
                "status": "completed", "output_file": "", "summary": "found",
                "usage": {"total_tokens": 10, "tool_uses": 7, "duration_ms": 1}, "uuid": "u", "session_id": "s"}),
            5,
        );
        // A background task can end with task_updated alone.
        live.observe(
            &json!({"type": "system", "subtype": "task_updated", "task_id": "b1",
                "patch": {"status": "killed"}, "status": "killed"}),
            6,
        );
        let t = &live.tasks;
        assert_eq!(t.len(), 3);
        assert_eq!(
            (
                t[0].kind,
                t[0].kind_type.as_deref(),
                t[0].description.as_str()
            ),
            (TaskKind::Agent, Some("Explore"), "Find the toasts")
        );
        assert_eq!(
            (
                t[0].status,
                t[0].tools,
                t[0].last_tool.as_deref(),
                t[0].ended_at
            ),
            (TaskStatus::Done, Some(7), Some("Grep"), Some(5))
        );
        assert_eq!(
            (t[1].kind, t[1].kind_type.as_deref(), t[1].status),
            (TaskKind::Background, Some("Bash"), TaskStatus::Stopped)
        );
        assert_eq!(
            (t[2].kind, t[2].kind_type.as_deref(), t[2].status),
            (TaskKind::Background, Some("monitor"), TaskStatus::Running)
        );
        // A later notification does not change how it ended.
        live.observe(
            &json!({"type": "system", "subtype": "task_notification", "task_id": "b1",
                "status": "failed", "output_file": "", "summary": "", "uuid": "u", "session_id": "s"}),
            7,
        );
        assert_eq!(live.tasks[1].status, TaskStatus::Stopped);
        // The next turn keeps only what still runs.
        live.begin_turn(8);
        assert_eq!(
            live.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["w1"]
        );
        // And a closed session runs nothing.
        let _ = live.end_session(9);
        assert_eq!(
            (live.tasks[0].status, live.tasks[0].ended_at),
            (TaskStatus::Stopped, Some(9))
        );
    }

    #[test]
    fn a_task_whose_start_was_missed_is_still_shown() {
        let mut live = Live::default();
        live.observe(
            &json!({"type": "system", "subtype": "task_progress", "task_id": "a2",
                "description": "Plan it", "usage": {"tool_uses": 2}, "uuid": "u", "session_id": "s"}),
            3,
        );
        assert_eq!(live.tasks.len(), 1);
        assert_eq!(live.tasks[0].description, "Plan it");
        assert_eq!(live.tasks[0].tools, Some(2));
        // Nothing for messages without a task id, or other system messages.
        assert!(!live.observe(&json!({"type": "system", "subtype": "task_started"}), 4));
        assert!(!live.observe(&json!({"type": "system", "subtype": "init", "data": {}}), 4));
    }

    #[test]
    fn what_the_agent_wrote_is_one_plain_line() {
        let mut live = Live::default();
        live.observe(
            &started(
                "a1",
                "local_agent",
                Some("Ex\u{202e}plore\u{1b}[31m"),
                "line one\nline\u{200b} two\u{7}",
            ),
            1,
        );
        let t = &live.tasks[0];
        assert_eq!(t.kind_type.as_deref(), Some("Explore"));
        assert_eq!(t.description, "line one line two");
        live.observe(&started("a2", "local_agent", None, &"x".repeat(500)), 2);
        assert_eq!(live.tasks[1].description.chars().count(), MAX_LABEL + 1);
    }

    #[test]
    fn queued_prompts_follow_their_lifecycle() {
        let mut live = Live::default();
        let say = |live: &mut Live, uuid: &str, state: &str| {
            live.observe(
                &json!({"type": "command_lifecycle", "command_uuid": uuid, "state": state,
                    "uuid": "x", "session_id": "s"}),
                5,
            )
        };
        live.queue("u1", "first\u{1b}[31m", "first", true, 1);
        live.queue("u2", &"y".repeat(MAX_QUEUED_TEXT + 5), "y", true, 2);
        assert_eq!(live.queued[0].text, "first");
        assert!(live.queued[1].truncated);
        assert!(say(&mut live, "u1", "queued"));
        assert!(live.queued[0].seen);
        assert!(say(&mut live, "u1", "started"));
        assert!(live.queued[0].taken);
        // An interrupt put it back.
        assert!(say(&mut live, "u1", "queued"));
        assert!(!live.queued[0].taken);
        assert!(say(&mut live, "u1", "completed"));
        assert!(say(&mut live, "u2", "cancelled"));
        assert!(live.queued.is_empty());
        assert!(!say(&mut live, "u9", "completed"));
        // A new turn keeps them.
        live.queue("u3", "third", "third", true, 6);
        live.begin_turn(7);
        assert_eq!(live.queued.len(), 1);
        assert!(live.unqueue("u3"));
        assert!(!live.unqueue("u3"));
        for i in 0..MAX_QUEUED + 2 {
            live.queue(&format!("q{i}"), "x", "x", true, 10);
        }
        assert_eq!(live.queued.len(), MAX_QUEUED);
        assert_eq!(live.queued[0].uuid, "q2");
    }

    #[test]
    fn a_prompt_claude_code_never_reports_is_not_followed() {
        // A host older than uuids: no lifecycle comes. Answered, the turn
        // ends, and it is not given back when the session stops.
        let mut live = Live::default();
        live.queue("u1", "fix the tests", "fix the tests", true, 1);
        live.sent("u1");
        live.begin_turn(2);
        assert_eq!(live.queued.len(), 1);
        live.end_turn(3);
        assert!(live.queued.is_empty());
        assert!(live.end_session(4).is_empty());
        assert!(live.take_unsent().is_empty());
        // Nor when it is stopped in the turn: whether it was taken is not
        // known.
        live.queue("u2", "and lint", "and lint", true, 5);
        live.sent("u2");
        live.begin_turn(6);
        assert!(live.end_session(7).is_empty());
        assert!(live.take_unsent().is_empty());
    }

    #[test]
    fn one_not_reported_yet_is_given_back_by_a_session_that_reports() {
        let mut live = Live::default();
        let say = |live: &mut Live, uuid: &str, state: &str| {
            live.observe(
                &json!({"type": "command_lifecycle", "command_uuid": uuid, "state": state}),
                2,
            );
        };
        live.queue("u1", "first", "first", false, 1);
        live.sent("u1");
        live.begin_turn(1);
        say(&mut live, "u1", "started");
        live.queue("u2", "second", "second", true, 3);
        live.sent("u2");
        assert!(live.end_session(4).is_empty());
        let back = live.take_unsent();
        assert_eq!(
            back.iter().map(|q| q.uuid.as_str()).collect::<Vec<_>>(),
            ["u2"]
        );
        // The next session has reported nothing yet. What began its turn is
        // taken, whatever it reported before.
        live.queue("u3", "third", "third", false, 5);
        live.sent("u3");
        live.begin_turn(5);
        say(&mut live, "u9", "completed");
        assert!(live.end_session(6).is_empty());
        assert!(live.take_unsent().is_empty());
    }

    #[test]
    fn what_does_not_fit_is_returned() {
        let mut live = Live::default();
        for n in 0..MAX_QUEUED + 2 {
            let uuid = format!("u{n}");
            live.queue(&uuid, "x", "x", true, 1);
            live.sent(&uuid);
            live.observe(
                &json!({"type": "command_lifecycle", "command_uuid": uuid, "state": "queued"}),
                1,
            );
            if n == 1 {
                assert!(live.end_session(2).is_empty());
            }
        }
        let dropped = live.end_session(3);
        assert_eq!(
            dropped.iter().map(|q| q.uuid.as_str()).collect::<Vec<_>>(),
            ["u0", "u1"]
        );
        assert_eq!(live.take_unsent().len(), MAX_QUEUED);
    }

    #[test]
    fn what_the_session_never_took_is_kept_to_give_back() {
        let mut live = Live::default();
        let say = |live: &mut Live, uuid: &str, state: &str| {
            live.observe(
                &json!({"type": "command_lifecycle", "command_uuid": uuid, "state": state}),
                4,
            );
        };
        live.queue("u1", "taken", "taken", true, 1);
        live.queue("u2", "waiting", "waiting\nwhole", true, 2);
        live.queue("u3", "Design notes (2)", "", true, 3);
        live.queue("u4", "on its way", "on its way", true, 3);
        for uuid in ["u1", "u2", "u3"] {
            live.sent(uuid);
            say(&mut live, uuid, "queued");
        }
        say(&mut live, "u1", "started");
        assert!(live.waiting());
        let _ = live.end_session(5);
        // The one on its way stays: its call resumes the session.
        assert_eq!(
            live.queued
                .iter()
                .map(|q| q.uuid.as_str())
                .collect::<Vec<_>>(),
            ["u4"]
        );
        let unsent = serde_json::to_value(&live).unwrap()["unsent"].clone();
        assert_eq!(
            unsent,
            json!([{"uuid": "u2", "text": "waiting", "truncated": false, "sentAt": 2, "taken": false, "midTurn": true}])
        );
        // A new turn keeps them; taking them back does not.
        live.begin_turn(6);
        let taken = live.take_unsent();
        assert_eq!(
            taken
                .iter()
                .map(|q| (q.uuid.as_str(), q.whole.as_str()))
                .collect::<Vec<_>>(),
            [("u2", "waiting\nwhole")]
        );
        assert!(live.unsent.is_empty());
        // After a restart of strata-core, the host's text is what is given
        // back; notes alone show as such and are not.
        live.sync_queued(
            &[
                HostQueued {
                    uuid: "u9".into(),
                    prompt: "the start".into(),
                    truncated: true,
                    ..HostQueued::default()
                },
                HostQueued {
                    uuid: "u10".into(),
                    ..HostQueued::default()
                },
            ],
            7,
        );
        assert_eq!(live.queued[1].text, "Notes");
        let _ = live.end_session(8);
        let taken = live.take_unsent();
        assert_eq!(taken.len(), 1);
        assert_eq!(
            (taken[0].whole.as_str(), taken[0].whole_truncated),
            ("the start", true)
        );
    }
    #[test]
    fn the_host_says_what_is_still_queued() {
        let mut live = Live::default();
        live.queue("u1", "what I wrote", "", true, 1);
        live.queue("u2", "gone meanwhile", "", true, 2);
        let reported = [
            HostQueued {
                uuid: "u1".into(),
                prompt: "what I wrote\n\n<design-notes>".into(),
                sent_at: Some(1),
                taken: true,
                truncated: false,
                attachments: Vec::new(),
                held: false,
            },
            HostQueued {
                uuid: "u3".into(),
                prompt: "sent before a restart".into(),
                sent_at: Some(99),
                taken: false,
                truncated: false,
                attachments: Vec::new(),
                // Held to be edited when strata-core went away (#388).
                held: true,
            },
            HostQueued::default(),
        ];
        assert!(live.sync_queued(&reported, 50));
        let q = &live.queued;
        assert_eq!(q.iter().map(|q| q.held).collect::<Vec<_>>(), [false, true]);
        assert_eq!(
            q.iter()
                .map(|q| (q.uuid.as_str(), q.text.as_str(), q.sent_at, q.taken))
                .collect::<Vec<_>>(),
            [
                ("u1", "what I wrote", 1, true),
                ("u3", "sent before a restart", 50, false)
            ]
        );
        assert!(!live.sync_queued(&reported, 50));
    }

    #[test]
    fn tasks_are_bounded() {
        let mut live = Live::default();
        for i in 0..MAX_TASKS + 5 {
            live.observe(
                &started(&format!("t{i}"), "local_bash", None, "x"),
                i as i64,
            );
        }
        assert_eq!(live.tasks.len(), MAX_TASKS);
        assert_eq!(live.tasks[0].id, "t5");
    }
}

#[cfg(test)]
mod held_tests {
    use super::*;
    use serde_json::json;

    fn frame(fields: Value) -> Value {
        // As the sidecar forwards an SDK `SystemMessage`: its fields in `data`.
        json!({"type": "system", "subtype": "peer_message_hold", "data": fields})
    }

    #[test]
    fn a_held_message_waits_until_released_or_dropped() {
        let mut live = Live::default();
        let held = frame(
            json!({"state": "held", "message_uuid": "m1", "hold_id": "h1",
            "from": "uds:/run/x.sock", "from_name": "api-worker", "cause": "mode-mismatch"}),
        );
        assert!(live.observe(&held, 5));
        assert_eq!(
            live.held,
            [Held {
                key: "m1".into(),
                hold_id: Some("h1".into()),
                from: "api-worker".into(),
                cause: Some("mode-mismatch".into()),
                expires: true,
                can_deliver: true,
                held_at: 5,
            }]
        );
        // Held again for another cause: one, with the new cause.
        let again = frame(
            json!({"state": "held", "message_uuid": "m1", "cause": "explicit-setting",
            "can_deliver": false}),
        );
        assert!(live.observe(&again, 6));
        assert_eq!(live.held.len(), 1);
        assert_eq!(
            (
                live.held[0].cause.as_deref(),
                live.held[0].expires,
                live.held[0].can_deliver
            ),
            (Some("explicit-setting"), false, false)
        );
        assert_eq!(live.held[0].hold_id.as_deref(), Some("h1"));
        // Its fields may also be at the top level.
        let other = json!({"type": "system", "subtype": "peer_message_hold", "state": "held",
            "hold_id": "h2", "from": "uds:/run/y.sock"});
        assert!(live.observe(&other, 7));
        assert_eq!(
            (live.held[1].key.as_str(), live.held[1].from.as_str()),
            ("h2", "uds:/run/y.sock")
        );
        // Released, dropped: gone.
        assert!(live.observe(
            &frame(json!({"state": "released", "message_uuid": "m1"})),
            8
        ));
        assert!(live.observe(
            &frame(json!({"state": "dropped", "hold_id": "h2", "outcome": "expired"})),
            9
        ));
        assert!(live.held.is_empty());
        // A frame with no id is not one.
        assert_eq!(HoldFrame::read(&frame(json!({"state": "held"}))), None);
        assert_eq!(
            HoldFrame::read(&json!({"type": "system", "subtype": "init"})),
            None
        );
    }

    #[test]
    fn held_messages_are_bounded() {
        let mut live = Live::default();
        for n in 0..MAX_HELD + 3 {
            live.observe(
                &frame(json!({"state": "held", "message_uuid": format!("m{n}")})),
                0,
            );
        }
        assert_eq!(live.held.len(), MAX_HELD);
        assert_eq!(live.held[0].key, "m3");
        assert_eq!(live.take_held().len(), MAX_HELD);
        assert!(live.held.is_empty());
    }
}
