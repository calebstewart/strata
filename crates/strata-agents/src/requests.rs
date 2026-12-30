//! Hosted agents' permission requests and questions, and "always allow"
//! rules.
//!
//! When Claude Code wants to use a tool its settings do not already allow,
//! the Agent SDK calls the host's permission callback; a question for the
//! user (`AskUserQuestion`) goes the same way. The host forwards each call
//! here (`agent.host.request`) and waits. The request is stored, shown in
//! the `agentRequests` part and answered by any client (`agent.request.answer`):
//! the agent window, the inbox, a toast or the CLI. The first answer wins;
//! the request leaves the part at once, so every surface sees it go, and a
//! later answer is a no-op. The answer goes back to the host
//! (`agent.host.answer`), which unblocks the agent.
//!
//! - **Nothing is allowed automatically**, except by an "always allow" rule
//!   the user made by answering. A rule is one tool name, compared exactly,
//!   in one project; it covers every input to that tool, for hosted agents
//!   whose working directory belongs to that project. Questions are never
//!   answered by a rule. The user's own Claude Code settings still apply
//!   before any of this, as in a terminal: what they allow never asks.
//! - **Restarts.** Requests are stored until their answer reaches the host.
//!   The host lists the requests it still waits on whenever it attaches, so
//!   after a restart of strata-core they are matched up again (and an
//!   answer given while the host was away is delivered then). A request the
//!   host no longer waits on (its session ended with the host) is dropped.
//! - **Input from the host is checked:** a known hosted session, a tool name
//!   of plain characters, bounded sizes and counts. A request that fails is
//!   refused, and the host denies the tool call.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use super::adapter::util::tool_key;
use super::claude_code::summarize_tool;
use super::machine::{Activity, ToolKey};
use super::{now_ms, AgentService, Inner};

/// The tool whose permission request is really a question for the user.
pub const QUESTION_TOOL: &str = "AskUserQuestion";
/// The tool whose permission request is a plan for the user to approve
/// (`plan`): it is shown as a design ([`super::plan`]), approved only with
/// [`Decision::ApprovePlan`], and denied ("Keep planning") with the plan's
/// notes.
pub const PLAN_TOOL: &str = "ExitPlanMode";
/// A design request's tool: the agent's `design_open`, when strata asks the
/// user before showing the design (`design`).
pub const DESIGN_TOOL: &str = "mcp__strata__design_open";
/// A design request's `toolUseId`. It names no tool call (the agent is not
/// kept waiting), and the host may not use it: an agent has one design
/// request at most.
pub const DESIGN_REQUEST_ID: &str = "strata-design-open";
/// At most this many requests wait at once, and this many per agent: the
/// host is a client of the socket like any other, and the part is
/// republished with every change.
pub const MAX_REQUESTS: usize = 256;
pub const MAX_REQUESTS_PER_AGENT: usize = 32;
const MAX_TOOL_LEN: usize = 128;
const MAX_TOOL_USE_ID_LEN: usize = 256;
const MAX_INPUT_LEN: usize = 256 * 1024;
/// Titles, descriptions, paths and reasons, in bytes.
const MAX_TEXT_LEN: usize = 4096;
/// One answer to a question, or a reason for a denial, in bytes.
const MAX_ANSWER_LEN: usize = 16 * 1024;
const MAX_QUESTIONS: usize = 16;

/// What a client may answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Allow,
    /// Allow, and make a rule: this tool in this project is allowed from
    /// now on.
    AllowAlways,
    Deny,
    /// Approve a plan (an `ExitPlanMode` request), the only way one is
    /// allowed: the agent window's card and `strata agent answer
    /// --approve-plan` send it. Not from the phone.
    ApprovePlan,
}

/// What the host is told: allow or deny, with the message the agent reads
/// on a denial and, for a question, one answer per question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostAnswer {
    /// `allow` or `deny`.
    pub decision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<Vec<String>>,
    /// Deny and also stop the turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupt: bool,
    /// An approved plan's addition (`approvePlan`): the host allows
    /// `ExitPlanMode` with this after the plan, which the agent reads in
    /// the tool's result as the plan the user edited ("Approved Plan
    /// (edited by user)"): the approval's message, the user's words, the
    /// design's notes and the `<design-approved>` marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_append: Option<String>,
}

impl HostAnswer {
    fn allow() -> Self {
        Self {
            decision: "allow".into(),
            message: None,
            answers: None,
            interrupt: false,
            plan_append: None,
        }
    }

    fn deny(message: String, interrupt: bool) -> Self {
        Self {
            decision: "deny".into(),
            message: Some(message),
            answers: None,
            interrupt,
            plan_append: None,
        }
    }
}

/// One permission callback, as the host reports it (`agent.host.request`,
/// and `agent.host.attach`'s waiting requests).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostRequest {
    /// The SDK's id for the tool call; the host names the request by it.
    pub tool_use_id: String,
    pub tool: String,
    /// The tool's input, strings cut short by the host.
    pub input: Value,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub blocked_path: Option<String>,
    #[serde(default)]
    pub decision_reason: Option<String>,
    /// Set when a helper agent inside the session asks.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// The host cut `input` short: the tool runs with more than is shown.
    #[serde(default)]
    pub truncated: bool,
}

/// What `agent.host.request` returns: the request's id, and its answer if
/// there is one already (a rule allowed it).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HostRequestResult {
    pub id: Option<i64>,
    pub answer: Option<HostAnswer>,
}

/// What `agent.request.answer` returns: `false` when the request had been
/// answered already (or never existed), which changes nothing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answered {
    pub answered: bool,
}

/// A client's answer (`agent.request.answer`'s params).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerParams {
    pub id: i64,
    #[serde(default)]
    pub decision: Option<Decision>,
    /// Why, with `deny`: sent to the agent.
    #[serde(default)]
    pub reason: Option<String>,
    /// The answer to a question that asks one thing.
    #[serde(default)]
    pub text: Option<String>,
    /// One answer per question, in order.
    #[serde(default)]
    pub answers: Option<Vec<String>>,
    /// Where the answer was given, when not at the desk: the conversation
    /// says so.
    #[serde(default)]
    pub via: Option<Via>,
    /// `approvePlan`'s follow-ups (the card's chips): a pull request, code
    /// review. Absent, the defaults (`agent.design.approval`).
    #[serde(default)]
    pub pull_request: Option<bool>,
    #[serde(default)]
    pub code_review: Option<bool>,
    /// `approvePlan`: the ids of the design's unsent notes the user saw,
    /// which go with the approval. Refused unless they are the unsent
    /// notes still; absent, refused while there are any.
    #[serde(default)]
    pub notes: Option<Vec<i64>>,
}

/// Where an answer came from, when not at the desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Via {
    /// The phone bridge (`strata-remote`, see `remote`).
    Phone,
}

impl Via {
    fn as_str(self) -> &'static str {
        match self {
            Via::Phone => "phone",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Request {
    pub id: i64,
    pub agent: String,
    pub session: String,
    pub tool_use_id: String,
    pub tool: String,
    pub input: Value,
    pub title: Option<String>,
    pub description: Option<String>,
    pub blocked_path: Option<String>,
    pub decision_reason: Option<String>,
    pub subagent: bool,
    pub asked_at: i64,
    /// `input` was cut short by the host.
    pub truncated: bool,
    /// Given, but not yet received by the host.
    pub answer: Option<HostAnswer>,
    /// A plan's own design, closed while it waits
    /// ([`RequestInfo::closed_design`]). Not stored.
    pub closed_design: Option<ClosedDesign>,
}

impl Request {
    fn is_question(&self) -> bool {
        self.tool == QUESTION_TOOL
    }

    /// A plan to approve (`ExitPlanMode`).
    pub fn is_plan(&self) -> bool {
        self.tool == PLAN_TOOL
    }

    /// A plan's markdown, if it has any.
    pub fn plan_text(&self) -> Option<&str> {
        self.is_plan()
            .then(|| self.input.get("plan").and_then(Value::as_str))
            .flatten()
            .filter(|p| !p.trim().is_empty())
    }

    /// The agent asked to show a design. Strata made this request, not the
    /// host: nothing waits on its answer, and none is delivered.
    pub fn is_design(&self) -> bool {
        self.tool == DESIGN_TOOL && self.tool_use_id == DESIGN_REQUEST_ID
    }

    /// The design file a design request is for.
    pub fn design_path(&self) -> Option<&str> {
        self.is_design()
            .then(|| self.input.get("path").and_then(Value::as_str))
            .flatten()
    }

    /// The host waits on it (a permission or a question, not yet
    /// answered).
    pub fn waits(&self) -> bool {
        self.answer.is_none() && !self.is_design()
    }

    pub fn key(&self) -> ToolKey {
        tool_key(&self.tool, Some(&self.input), Some(&self.tool_use_id))
    }

    pub fn activity(&self) -> Activity {
        let tool = Some(self.key());
        if self.is_question() {
            Activity::WaitingInput { tool }
        } else {
            Activity::NeedsPermission { tool }
        }
    }

    pub fn summary(&self) -> String {
        if let Some(path) = self.design_path() {
            return format!("Open design {}", file_name(path));
        }
        if self.is_plan() {
            return match self.plan_text() {
                Some(plan) => format!("Plan: {}", super::plan::title(plan)),
                None => "Plan".to_owned(),
            };
        }
        if self.is_question() {
            if let Some(q) = super::claude_code::ask_user_question(&self.input) {
                return q;
            }
        }
        let mut summary = summarize_tool(&self.tool, &self.input);
        // The summary keeps the first line only. A surface that shows just
        // it (a toast, the CLI) must not pass `git status\nrm -rf ~` off as
        // `git status`: mark that there is more.
        let more_lines = self
            .target()
            .is_some_and(|t| t.lines().filter(|l| !l.trim().is_empty()).count() > 1);
        if more_lines && !summary.ends_with('…') {
            summary.push('…');
        }
        summary
    }

    /// What the call acts on: the command, file path, URL or search.
    fn target(&self) -> Option<String> {
        if self.is_design() {
            return self.design_path().map(str::to_owned);
        }
        if self.is_plan() {
            return self.plan_text().map(|_| super::plan::PLAN_PATH.to_owned());
        }
        let field = |f: &str| self.input.get(f).and_then(Value::as_str);
        match self.tool.as_str() {
            "Bash" => field("command"),
            "Read" | "Write" | "Edit" | "MultiEdit" => field("file_path"),
            "NotebookEdit" => field("notebook_path"),
            "WebFetch" => field("url"),
            "WebSearch" => field("query"),
            "Grep" | "Glob" => field("pattern"),
            _ => None,
        }
        .map(str::to_owned)
    }

    /// The questions an `AskUserQuestion` call asks.
    fn questions(&self) -> Vec<&Value> {
        if !self.is_question() {
            return Vec::new();
        }
        self.input
            .get("questions")
            .and_then(Value::as_array)
            .map(|q| q.iter().collect())
            .unwrap_or_default()
    }
}

/// A design that was closed while the plan it belongs to waits.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedDesign {
    /// Its record, which `agent.design.open` takes.
    pub design: i64,
    pub path: String,
    /// The revision it was closed at.
    pub rev: i64,
}

/// One request as clients see it: an element of the `agentRequests` part
/// and of `agent.request.list`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestInfo {
    pub id: i64,
    pub agent: String,
    /// The agent's title (`AgentInfo::title`): its session's title, else its
    /// repository or worktree directory's name.
    pub agent_name: String,
    pub session: String,
    /// The tool call's id: `agent.messages.full` takes it, for the input
    /// in full.
    pub tool_use_id: String,
    /// `permission`, `question`, `plan` or `design`. A design request: the
    /// agent asked to show a design (its path is `target`, relative to its
    /// worktree), answered with `allow` (open it) or `deny` (dismiss it);
    /// the agent does not wait on it. A plan (`ExitPlanMode`): its page is
    /// `target` (`.strata/design/plan.html`, when it has a plan), answered
    /// with `approvePlan` or `deny` (keep planning), never `allow`.
    pub kind: &'static str,
    pub tool: String,
    pub input: Value,
    /// `input` was cut short (strings to 4096 characters, or more when it
    /// was large): the tool runs with more than is shown. A surface should
    /// say so, and offer the input in full before Allow.
    pub truncated: bool,
    /// One line: `Bash: cargo test`, or the first question.
    pub summary: String,
    /// The command, file path, URL or search the call acts on; a design's
    /// or a plan's page. A plan made in design mode (`ownDesign`) is the
    /// agent's shown design.
    pub target: Option<String>,
    /// A plan whose page is the agent's own shown design (design mode), not
    /// `.strata/design/plan.html`: approving it approves that design.
    pub own_design: bool,
    /// A plan whose own design was the one shown, and was closed while the
    /// plan waits (`ownDesign` is false then). An approval would leave that
    /// design out, so a surface offers to show it again first. `null` once
    /// any design is open, and after strata-core restarts.
    pub closed_design: Option<ClosedDesign>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub blocked_path: Option<String>,
    pub decision_reason: Option<String>,
    /// For a question: what it asks (`question`, `header`, `options`,
    /// `multiSelect` each), in order. Empty for a permission.
    pub questions: Vec<Value>,
    pub subagent: bool,
    /// Unix milliseconds.
    pub asked_at: i64,
    pub project: Option<String>,
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
    /// "Always allow" can be offered: a permission, from an agent in a
    /// project.
    pub can_always_allow: bool,
    /// Some text in `input` has characters that draw as nothing or out of
    /// order (`text::draws_whole`: zero-width, bidi, controls but newline,
    /// tab and CRLF): what is shown is not all of what runs, so no surface
    /// offers Allow for it.
    pub hidden_chars: bool,
}

/// An "always allow" rule (`agent.rule.list`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleInfo {
    pub id: i64,
    pub project_id: i64,
    pub project_name: String,
    pub project_path: String,
    pub tool: String,
    pub created_at: i64,
}

/// An answer on its way to the host.
#[derive(Debug, Clone)]
pub struct Delivery {
    id: i64,
    session: String,
    tool_use_id: String,
    answer: HostAnswer,
    /// The design notes the answer carries (a plan kept planning with
    /// them): the agent's, marked sent once the host has the answer.
    notes: Option<(String, Vec<i64>)>,
    /// The design an approved plan approves: the agent's, its id and
    /// revision, recorded approved once the host has the answer.
    approves: Option<(String, i64, i64)>,
}

/// The last part of a path.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn too_long(what: &str, value: &str, max: usize) -> Result<(), RpcError> {
    if value.len() > max {
        return Err(RpcError::invalid_params(format!(
            "{what} is over {max} bytes"
        )));
    }
    Ok(())
}

fn check_tool(tool: &str) -> Result<(), RpcError> {
    // Rules compare names exactly, so these characters only keep names
    // printable: nothing invisible or look-alike reaches a prompt.
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':');
    if tool.is_empty() || tool.len() > MAX_TOOL_LEN || !tool.chars().all(plain) {
        return Err(RpcError::invalid_params(
            "a tool name is 1 to 128 letters, digits, `_`, `-`, `.` or `:`",
        ));
    }
    Ok(())
}

fn check_request(r: &HostRequest) -> Result<(), RpcError> {
    check_tool(&r.tool)?;
    if r.tool_use_id.is_empty() {
        return Err(RpcError::invalid_params("toolUseId is empty"));
    }
    too_long("toolUseId", &r.tool_use_id, MAX_TOOL_USE_ID_LEN)?;
    if r.tool_use_id == DESIGN_REQUEST_ID {
        return Err(RpcError::invalid_params(format!(
            "toolUseId {DESIGN_REQUEST_ID} is strata's own"
        )));
    }
    if !r.input.is_object() {
        return Err(RpcError::invalid_params("input must be an object"));
    }
    too_long("input", &r.input.to_string(), MAX_INPUT_LEN)?;
    if r.tool == QUESTION_TOOL {
        let asked = r.input.get("questions").and_then(Value::as_array);
        if asked.is_some_and(|q| q.len() > MAX_QUESTIONS) {
            return Err(RpcError::invalid_params(format!(
                "at most {MAX_QUESTIONS} questions at once"
            )));
        }
    }
    for (what, value) in [
        ("title", &r.title),
        ("description", &r.description),
        ("blockedPath", &r.blocked_path),
        ("decisionReason", &r.decision_reason),
        ("agentId", &r.agent_id),
    ] {
        if let Some(value) = value {
            too_long(what, value, MAX_TEXT_LEN)?;
        }
    }
    Ok(())
}

/// How [`keep_planning`]'s message opens: the conversation reads the
/// user's reply back from after it (`messages::transcript`, #530).
pub const KEEP_PLANNING: &str = "The user wants to keep planning and has not approved the plan.";

/// What the agent reads when the user keeps planning: that the plan is
/// not approved, the user's reply if any, and the plan's notes (a
/// `<design-notes>` block) if any.
pub(super) fn keep_planning(reason: Option<&str>, notes: Option<&str>) -> String {
    let mut message = KEEP_PLANNING.to_owned();
    if let Some(reason) = reason.map(str::trim).filter(|r| !r.is_empty()) {
        message.push_str("\n\n");
        message.push_str(reason);
    }
    if let Some(notes) = notes {
        message.push_str("\n\n");
        message.push_str(notes);
    }
    message
}

/// The answer to send the host for a client's answer to `request`.
fn host_answer(request: &Request, p: &AnswerParams) -> Result<HostAnswer, RpcError> {
    if let Some(reason) = &p.reason {
        too_long("reason", reason, MAX_ANSWER_LEN)?;
        if p.decision != Some(Decision::Deny) {
            return Err(RpcError::invalid_params("a reason goes with deny"));
        }
    }
    if p.decision == Some(Decision::ApprovePlan) && !request.is_plan() {
        return Err(RpcError::invalid_params("approvePlan answers only a plan"));
    }
    if !request.is_plan()
        && (p.pull_request.is_some() || p.code_review.is_some() || p.notes.is_some())
    {
        return Err(RpcError::invalid_params(
            "pullRequest, codeReview and notes go with approvePlan",
        ));
    }
    if request.is_plan() {
        let approving = p.decision == Some(Decision::ApprovePlan);
        if p.answers.is_some() || (p.text.is_some() && !approving) {
            return Err(RpcError::invalid_params(
                "a plan is answered with approvePlan (and text) or deny (keep planning, with a reason)",
            ));
        }
        if let Some(text) = &p.text {
            too_long("text", text, MAX_ANSWER_LEN)?;
        }
        if !approving && (p.pull_request.is_some() || p.code_review.is_some() || p.notes.is_some())
        {
            return Err(RpcError::invalid_params(
                "pullRequest, codeReview and notes go with approvePlan",
            ));
        }
        return match p.decision {
            Some(Decision::ApprovePlan) => Ok(HostAnswer::allow()),
            Some(Decision::Deny) => Ok(HostAnswer::deny(
                keep_planning(p.reason.as_deref(), None),
                false,
            )),
            Some(Decision::Allow | Decision::AllowAlways) => Err(RpcError::invalid_params(
                "a plan is approved with approvePlan, from the agent window or `strata agent answer --approve-plan`",
            )),
            None => Err(RpcError::invalid_params(
                "a plan is answered with approvePlan or deny (keep planning)",
            )),
        };
    }
    if p.decision == Some(Decision::Deny) {
        if p.text.is_some() || p.answers.is_some() {
            return Err(RpcError::invalid_params("deny takes a reason, not answers"));
        }
        let message = match p.reason.as_deref().map(str::trim) {
            Some(reason) if !reason.is_empty() => {
                format!("The user denied this tool call: {reason}")
            }
            _ if request.is_question() => "The user declined to answer.".to_owned(),
            _ => "The user denied this tool call.".to_owned(),
        };
        return Ok(HostAnswer::deny(message, false));
    }
    if !request.is_question() {
        if p.text.is_some() || p.answers.is_some() {
            return Err(RpcError::invalid_params(
                "a permission request is answered with allow, allowAlways or deny",
            ));
        }
        return match p.decision {
            Some(Decision::Allow | Decision::AllowAlways) => Ok(HostAnswer::allow()),
            _ => Err(RpcError::invalid_params(
                "decision must be allow, allowAlways or deny",
            )),
        };
    }

    // A question.
    let count = request.questions().len();
    if matches!(p.decision, Some(Decision::AllowAlways)) {
        return Err(RpcError::invalid_params(
            "a question cannot be always allowed",
        ));
    }
    let answers = match (&p.text, &p.answers) {
        (Some(text), None) if count <= 1 => vec![text.clone()],
        (Some(_), None) => {
            return Err(RpcError::invalid_params(format!(
                "this request asks {count} questions: give one answer each in `answers`"
            )))
        }
        (None, Some(answers)) if answers.len() == count.max(1) => answers.clone(),
        (None, Some(_)) => {
            return Err(RpcError::invalid_params(format!(
                "this request asks {} question(s): give one answer each",
                count.max(1)
            )))
        }
        (Some(_), Some(_)) => {
            return Err(RpcError::invalid_params("give text or answers, not both"))
        }
        (None, None) => {
            return Err(RpcError::invalid_params(
                "a question is answered with text (or answers), or denied",
            ))
        }
    };
    for answer in &answers {
        too_long("an answer", answer, MAX_ANSWER_LEN)?;
    }
    Ok(HostAnswer {
        answers: Some(answers),
        ..HostAnswer::allow()
    })
}

impl AgentService {
    /// The requests waiting for an answer, oldest first.
    pub(super) fn request_infos(&self, inner: &mut Inner) -> Vec<RequestInfo> {
        let pending: Vec<Request> = inner
            .requests
            .values()
            .filter(|r| r.answer.is_none())
            .cloned()
            .collect();
        pending
            .into_iter()
            .filter_map(|r| self.request_info(inner, r))
            .collect()
    }

    /// One request as clients see it; `None` if its agent is gone.
    pub(super) fn request_info(&self, inner: &mut Inner, r: Request) -> Option<RequestInfo> {
        let agent = inner.agents.get(&r.agent)?.clone();
        let info = self.info(inner, &agent);
        let questions = r.questions().into_iter().cloned().collect();
        let question = r.is_question();
        let design = r.is_design();
        let plan = r.is_plan();
        let hidden_chars = super::messages::text::hides_text(&r.input);
        // Design mode: the plan is the design the agent shows.
        let own = plan
            .then(|| inner.designs.get(&r.agent))
            .flatten()
            .map(|d| d.path.clone())
            .filter(|path| path != super::plan::PLAN_PATH);
        Some(RequestInfo {
            id: r.id,
            agent: r.agent.clone(),
            agent_name: info.title,
            session: r.session.clone(),
            tool_use_id: r.tool_use_id.clone(),
            truncated: r.truncated,
            kind: if design {
                "design"
            } else if plan {
                "plan"
            } else if question {
                "question"
            } else {
                "permission"
            },
            summary: r.summary(),
            closed_design: r.closed_design.clone().filter(|_| own.is_none()),
            own_design: own.is_some(),
            target: own.or_else(|| r.target()),
            tool: r.tool,
            input: r.input,
            title: r.title,
            description: r.description,
            blocked_path: r.blocked_path,
            decision_reason: r.decision_reason,
            questions,
            subagent: r.subagent,
            asked_at: r.asked_at,
            can_always_allow: info.project_id.is_some() && !question && !design && !plan,
            hidden_chars,
            project: info.project,
            project_id: info.project_id,
            project_name: info.project_name,
        })
    }

    pub fn list_requests(&self) -> Vec<RequestInfo> {
        let mut inner = self.lock();
        self.request_infos(&mut inner)
    }

    /// After a request was answered or went away: the agent waits on the
    /// newest request it still has, or, with none left, the dialog for
    /// `key` is over.
    pub(super) fn settle_locked(
        &self,
        inner: &mut Inner,
        agent: &str,
        key: Option<ToolKey>,
        now: i64,
    ) {
        let next = inner
            .requests
            .values()
            .filter(|r| r.agent == agent && r.waits())
            .max_by_key(|r| r.id)
            .cloned();
        match next {
            Some(r) => {
                let detail = Some(r.summary());
                self.apply_locked(inner, agent, &r.activity(), detail, false, now);
            }
            None => {
                let waiting = inner
                    .agents
                    .get(agent)
                    .is_some_and(|a| a.state.needs_attention());
                if waiting {
                    let activity = Activity::Working { tool: key };
                    self.apply_locked(inner, agent, &activity, None, false, now);
                } else {
                    self.publish(inner);
                }
            }
        }
    }

    fn delete_request_row(&self, id: i64) {
        if let Err(err) = store::delete(&self.store.conn(), id) {
            tracing::warn!("cannot delete agent request {id}: {err}");
        }
    }

    /// Tells the agent's conversation that request `id` left the part, if
    /// it was still waiting there.
    fn closed(&self, inner: &mut Inner, id: i64, outcome: &'static str, via: Option<Via>) {
        if let Some(r) = inner.requests.get(&id).filter(|r| r.answer.is_none()) {
            let via = via.map(Via::as_str);
            let item = super::messages::Item::request_closed(id, outcome, via, now_ms());
            self.messages.push(&r.agent, item);
            inner.remote.note_closed(id, outcome, via);
        }
    }

    /// Drops every request of `agent` (it was forgotten, stopped, or its
    /// session ended). Does not publish.
    pub(super) fn drop_requests_locked(&self, inner: &mut Inner, agent: &str) {
        let ids: Vec<i64> = inner
            .requests
            .values()
            .filter(|r| r.agent == agent)
            .map(|r| r.id)
            .collect();
        for id in ids {
            self.closed(inner, id, "dropped", None);
            inner.requests.remove(&id);
            self.delete_request_row(id);
        }
        // So did the messages it held from other sessions.
        let held = inner
            .live
            .get_mut(agent)
            .map(|live| live.take_held())
            .unwrap_or_default();
        let now = now_ms();
        for h in held {
            let item = super::messages::Item::held_closed(&h.key, &h.from, "ended", now);
            self.messages.push(agent, item);
        }
    }

    /// Whether an "always allow" rule covers `tool` for `agent`.
    fn rule_allows(&self, inner: &mut Inner, agent: &str, tool: &str) -> bool {
        // A plan is approved by someone looking at it, never by a rule.
        if tool == QUESTION_TOOL || tool == PLAN_TOOL {
            return false;
        }
        let Some(a) = inner.agents.get(agent).cloned() else {
            return false;
        };
        let Some(project) = self.info(inner, &a).project_id else {
            return false;
        };
        match store::rule_exists(&self.store.conn(), project, tool) {
            Ok(found) => found,
            Err(err) => {
                tracing::warn!("cannot read agent rules: {err}");
                false
            }
        }
    }

    /// Adds one request from the host (or finds it again: the host may
    /// report a request twice around an attach). Returns its id and its
    /// answer, if it has one already.
    pub(super) fn add_request_locked(
        &self,
        inner: &mut Inner,
        agent: &str,
        session: &str,
        r: &HostRequest,
        now: i64,
    ) -> Result<HostRequestResult, RpcError> {
        check_request(r)?;
        if let Some(existing) = inner
            .requests
            .values()
            .find(|x| x.session == session && x.tool_use_id == r.tool_use_id)
        {
            return Ok(HostRequestResult {
                id: Some(existing.id),
                answer: existing.answer.clone(),
            });
        }
        if self.rule_allows(inner, agent, &r.tool) {
            tracing::info!("{agent}: {} allowed by a rule", r.tool);
            return Ok(HostRequestResult {
                id: None,
                answer: Some(HostAnswer::allow()),
            });
        }
        let per_agent = inner.requests.values().filter(|x| x.agent == agent).count();
        if inner.requests.len() >= MAX_REQUESTS || per_agent >= MAX_REQUESTS_PER_AGENT {
            return Err(RpcError::invalid_params("too many requests are waiting"));
        }
        let mut request = Request {
            id: 0,
            agent: agent.to_owned(),
            session: session.to_owned(),
            tool_use_id: r.tool_use_id.clone(),
            tool: r.tool.clone(),
            input: r.input.clone(),
            title: r.title.clone(),
            description: r.description.clone(),
            blocked_path: r.blocked_path.clone(),
            decision_reason: r.decision_reason.clone(),
            subagent: r.agent_id.is_some(),
            asked_at: now,
            truncated: r.truncated,
            answer: None,
            closed_design: None,
        };
        request.id = store::insert(&self.store.conn(), &request)
            .map_err(|e| RpcError::internal(format!("cannot store the request: {e}")))?;
        let detail = Some(request.summary());
        let activity = request.activity();
        let id = request.id;
        if let Some(info) = self.request_info(inner, request.clone()) {
            let item = super::messages::Item::request(info, now);
            self.messages.push(agent, item);
        }
        inner.requests.insert(id, request);
        self.apply_locked(inner, agent, &activity, detail, false, now);
        Ok(HostRequestResult {
            id: Some(id),
            answer: None,
        })
    }

    /// `agent.host.request`: a hosted session waits on the user.
    pub fn host_request(
        &self,
        session: &str,
        request: &HostRequest,
        now: i64,
    ) -> Result<HostRequestResult, RpcError> {
        let id = super::host::hosted_id(session);
        let mut inner = self.lock();
        Self::hosted(&mut inner, &id)?;
        let result = self.add_request_locked(&mut inner, &id, session, request, now)?;
        // An answer the host now has needs no delivery.
        if let (Some(rid), Some(_)) = (result.id, &result.answer) {
            inner.requests.remove(&rid);
            self.delete_request_row(rid);
        }
        Ok(result)
    }

    /// `agent.host.withdraw`: the host stopped waiting (the turn was
    /// interrupted, the session closed). Withdrawing one that is gone
    /// already is not an error.
    pub fn host_withdraw(
        &self,
        session: &str,
        tool_use_id: &str,
        now: i64,
    ) -> Result<(), RpcError> {
        let id = super::host::hosted_id(session);
        let mut inner = self.lock();
        Self::hosted(&mut inner, &id)?;
        let found = inner
            .requests
            .values()
            .find(|r| r.session == session && r.tool_use_id == tool_use_id)
            .map(|r| (r.id, r.key()));
        if let Some((rid, key)) = found {
            self.closed(&mut inner, rid, "withdrawn", None);
            inner.requests.remove(&rid);
            self.delete_request_row(rid);
            self.settle_locked(&mut inner, &id, Some(key), now);
        }
        Ok(())
    }

    /// The requests the host reported on attaching for one of its open
    /// sessions: they are the ones still waiting. Others of that session
    /// are dropped; new ones are added.
    pub(super) fn reconcile_requests_locked(
        &self,
        inner: &mut Inner,
        agent: &str,
        session: &str,
        waiting: &[HostRequest],
        now: i64,
    ) -> Vec<Delivery> {
        let stale: Vec<i64> = inner
            .requests
            .values()
            .filter(|r| r.agent == agent && !r.is_design())
            .filter(|r| !waiting.iter().any(|w| w.tool_use_id == r.tool_use_id))
            .map(|r| r.id)
            .collect();
        for &rid in &stale {
            self.closed(inner, rid, "dropped", None);
            inner.requests.remove(&rid);
            self.delete_request_row(rid);
        }
        if !stale.is_empty() && waiting.is_empty() {
            // Nothing is waiting any more: neither is the agent.
            self.settle_locked(inner, agent, None, now);
        }
        let mut deliveries = Vec::new();
        for w in waiting {
            match self.add_request_locked(inner, agent, session, w, now) {
                Ok(HostRequestResult {
                    id,
                    answer: Some(answer),
                }) => deliveries.push(Delivery {
                    id: id.unwrap_or(0),
                    session: session.to_owned(),
                    tool_use_id: w.tool_use_id.clone(),
                    answer,
                    notes: None,
                    approves: None,
                }),
                Ok(_) => {}
                Err(err) => {
                    // The host must not wait forever on what it cannot ask.
                    tracing::warn!("{agent}: refusing a request: {}", err.message);
                    deliveries.push(Delivery {
                        id: 0,
                        session: session.to_owned(),
                        tool_use_id: w.tool_use_id.clone(),
                        answer: HostAnswer::deny(
                            format!("strata refused this request: {}", err.message),
                            false,
                        ),
                        notes: None,
                        approves: None,
                    });
                }
            }
        }
        deliveries
    }

    /// Sends answers to the host. One it took (or no longer waits on) is
    /// done with; one that could not be sent stays stored and goes again
    /// when the host next attaches.
    pub(super) async fn deliver(&self, deliveries: Vec<Delivery>) {
        let Ok(conn) = self.connection() else {
            return;
        };
        for d in deliveries {
            let mut params = serde_json::to_value(&d.answer).unwrap_or_else(|_| json!({}));
            if let Some(p) = params.as_object_mut() {
                p.insert("session".into(), json!(d.session));
                p.insert("toolUseId".into(), json!(d.tool_use_id));
            }
            match Self::call_host(&conn, "agent.host.answer", params).await {
                Ok(_) => {
                    if let Some((agent, ids)) = &d.notes {
                        self.mark_notes_sent(agent, ids, now_ms());
                    }
                    if let Some((agent, design, rev)) = &d.approves {
                        self.record_approval(agent, *design, *rev);
                    }
                }
                Err(err) if err.code == codes::INTERNAL_ERROR => {
                    tracing::warn!(
                        "cannot send the answer to request {}: {}",
                        d.id,
                        err.message
                    );
                    continue;
                }
                // The host has no such request any more (or refused it):
                // nothing is waiting.
                Err(err) => {
                    tracing::info!("the host dropped request {}: {}", d.id, err.message);
                }
            }
            if d.id != 0 {
                let mut inner = self.lock();
                inner.requests.remove(&d.id);
                self.delete_request_row(d.id);
            }
        }
    }

    /// `agent.request.answer`. The first answer wins: one given while
    /// another was on its way changes nothing and returns `answered:
    /// false`.
    pub async fn answer_request(&self, p: AnswerParams) -> Result<Answered, RpcError> {
        let now = now_ms();
        let design = self
            .lock()
            .requests
            .get(&p.id)
            .filter(|r| r.is_design())
            .cloned();
        if let Some(request) = design {
            return self.answer_design_request(&request, &p).await;
        }
        // An approved plan's follow-ups: the card's chips, else the
        // defaults, which may ask git (without the lock).
        let approving = (p.decision == Some(Decision::ApprovePlan))
            .then(|| {
                self.lock()
                    .requests
                    .get(&p.id)
                    .filter(|r| r.waits() && r.is_plan())
                    .map(|r| r.agent.clone())
            })
            .flatten();
        let follow_ups = match (approving, p.pull_request, p.code_review) {
            (Some(_), Some(pr), Some(review)) => (pr, review),
            (Some(agent), pr, review) => {
                let (dp, dr) = self.default_follow_ups(&agent).await?;
                (pr.unwrap_or(dp), review.unwrap_or(dr))
            }
            (None, ..) => (false, false),
        };
        let deliveries = {
            let mut inner = self.lock();
            let Some(request) = inner.requests.get(&p.id).filter(|r| r.waits()).cloned() else {
                return Ok(Answered { answered: false });
            };
            if p.via.is_some() && p.decision == Some(Decision::AllowAlways) {
                return Err(RpcError::invalid_params(
                    "\"always allow\" is only given at the desk",
                ));
            }
            if p.via.is_some() && p.decision == Some(Decision::ApprovePlan) {
                return Err(RpcError::invalid_params(
                    "a plan is only approved at the desk",
                ));
            }
            let mut answer = host_answer(&request, &p)?;
            // Keep planning: the design's unsent notes go with the denial.
            // Approved: they go with the plan, as the user saw them.
            let mut notes = None;
            let mut approves = None;
            if request.is_plan() && p.decision == Some(Decision::Deny) {
                if let Some((block, ids)) = self.design_notes_block_locked(&inner, &request.agent) {
                    answer.message = Some(keep_planning(p.reason.as_deref(), Some(&block)));
                    notes = Some((request.agent.clone(), ids));
                }
            }
            if request.is_plan() && p.decision == Some(Decision::ApprovePlan) {
                let approval = self.plan_approval_locked(
                    &mut inner,
                    &request.agent,
                    p.text.as_deref(),
                    p.notes.as_deref(),
                    follow_ups,
                )?;
                answer.plan_append = Some(approval.append);
                // Its session leaves plan next: the Auto toast keeps quiet
                // about that (`attention::modes`).
                if let Some(agent) = inner.agents.get_mut(&request.agent) {
                    agent.plan_approved = true;
                }
                // A design it asked to show is settled with the plan: its
                // request does not outlive the round.
                self.drop_design_request_locked(&mut inner, &request.agent, "approved");
                notes = approval.notes.map(|ids| (request.agent.clone(), ids));
                approves = approval
                    .design
                    .map(|(id, rev)| (request.agent.clone(), id, rev));
            }
            let mut answered = vec![(request.clone(), answer)];
            if p.decision == Some(Decision::AllowAlways) {
                let agent = inner.agents.get(&request.agent).cloned();
                let project = agent.and_then(|a| self.info(&mut inner, &a).project_id);
                let Some(project) = project else {
                    return Err(RpcError::invalid_params(
                        "the agent is in no project, and \"always allow\" is per project",
                    ));
                };
                store::insert_rule(&self.store.conn(), project, &request.tool, now)
                    .map_err(|e| RpcError::internal(format!("cannot store the rule: {e}")))?;
                tracing::info!("always allowing {} in project {project}", request.tool);
                // The rule covers what is already waiting, too.
                let others: Vec<Request> = inner
                    .requests
                    .values()
                    .filter(|r| r.id != request.id && r.waits() && r.tool == request.tool)
                    .cloned()
                    .collect();
                for other in others {
                    let a = inner.agents.get(&other.agent).cloned();
                    if a.and_then(|a| self.info(&mut inner, &a).project_id) == Some(project) {
                        answered.push((other, HostAnswer::allow()));
                    }
                }
            }
            let mut deliveries = Vec::new();
            for (r, answer) in answered {
                if let Err(err) = store::set_answer(&self.store.conn(), r.id, &answer) {
                    tracing::warn!("cannot store the answer to request {}: {err}", r.id);
                }
                let outcome = match (answer.decision.as_str(), r.is_question(), r.is_plan()) {
                    ("allow", true, _) => "answered",
                    ("allow", _, true) => "approved",
                    ("allow", _, _) => "allowed",
                    (_, _, true) => "keptPlanning",
                    _ => "denied",
                };
                self.closed(&mut inner, r.id, outcome, p.via);
                if let Some(stored) = inner.requests.get_mut(&r.id) {
                    stored.answer = Some(answer.clone());
                }
                deliveries.push(Delivery {
                    id: r.id,
                    session: r.session.clone(),
                    tool_use_id: r.tool_use_id.clone(),
                    answer,
                    notes: if r.id == request.id {
                        notes.take()
                    } else {
                        None
                    },
                    approves: if r.id == request.id {
                        approves.take()
                    } else {
                        None
                    },
                });
                self.settle_locked(&mut inner, &r.agent, Some(r.key()), now);
            }
            deliveries
        };
        self.deliver(deliveries).await;
        Ok(Answered { answered: true })
    }

    /// Denies everything `agent` waits on, as part of interrupting its
    /// turn.
    pub(super) async fn deny_all(&self, agent: &str, message: &str) {
        let deliveries = {
            let mut inner = self.lock();
            let ids: Vec<i64> = inner
                .requests
                .values()
                .filter(|r| r.agent == agent && r.waits())
                .map(|r| r.id)
                .collect();
            let mut deliveries = Vec::new();
            for id in ids {
                let answer = HostAnswer::deny(message.to_owned(), true);
                self.closed(&mut inner, id, "stopped", None);
                if let Some(r) = inner.requests.get_mut(&id) {
                    r.answer = Some(answer.clone());
                    deliveries.push(Delivery {
                        id,
                        session: r.session.clone(),
                        tool_use_id: r.tool_use_id.clone(),
                        answer: answer.clone(),
                        notes: None,
                        approves: None,
                    });
                }
                if let Err(err) = store::set_answer(&self.store.conn(), id, &answer) {
                    tracing::warn!("cannot store the answer to request {id}: {err}");
                }
            }
            self.publish(&mut inner);
            deliveries
        };
        self.deliver(deliveries).await;
    }

    // ---- Design requests ----

    /// The design request of `agent`, if it has one.
    pub(super) fn design_request(inner: &Inner, agent: &str) -> Option<i64> {
        inner
            .requests
            .values()
            .find(|r| r.agent == agent && r.is_design())
            .map(|r| r.id)
    }

    /// Asks the user to open `path` (checked, relative to the worktree) as
    /// `agent`'s design. An agent has one design request at most: asking
    /// for the same file again keeps the one there is, another file
    /// replaces it. Returns the request's id. Publishes.
    pub(super) fn ask_design_locked(
        &self,
        inner: &mut Inner,
        agent: &str,
        session: &str,
        path: &str,
        now: i64,
    ) -> Result<i64, RpcError> {
        let existing = Self::design_request(inner, agent);
        if let Some(id) = existing {
            if inner.requests.get(&id).and_then(Request::design_path) == Some(path) {
                return Ok(id);
            }
        }
        // Checked before the one there is goes: a refusal leaves it. The one
        // replaced does not count.
        let replaced = usize::from(existing.is_some());
        let per_agent = inner.requests.values().filter(|x| x.agent == agent).count() - replaced;
        if inner.requests.len() - replaced >= MAX_REQUESTS || per_agent >= MAX_REQUESTS_PER_AGENT {
            return Err(RpcError::invalid_params("too many requests are waiting"));
        }
        if existing.is_some() {
            self.drop_design_request_locked(inner, agent, "replaced");
        }
        let mut request = Request {
            id: 0,
            agent: agent.to_owned(),
            session: session.to_owned(),
            tool_use_id: DESIGN_REQUEST_ID.to_owned(),
            tool: DESIGN_TOOL.to_owned(),
            input: json!({ "path": path }),
            title: None,
            description: None,
            blocked_path: None,
            decision_reason: None,
            subagent: false,
            asked_at: now,
            truncated: false,
            answer: None,
            closed_design: None,
        };
        request.id = store::insert(&self.store.conn(), &request)
            .map_err(|e| RpcError::internal(format!("cannot store the request: {e}")))?;
        let id = request.id;
        if let Some(info) = self.request_info(inner, request.clone()) {
            self.messages
                .push(agent, super::messages::Item::request(info, now));
        }
        inner.requests.insert(id, request);
        tracing::info!("{agent} asks to open the design {path} (request {id})");
        self.publish(inner);
        Ok(id)
    }

    /// Drops `agent`'s design request, if it has one, closing it in the
    /// conversation with `outcome`. Does not publish.
    pub(super) fn drop_design_request_locked(
        &self,
        inner: &mut Inner,
        agent: &str,
        outcome: &'static str,
    ) -> bool {
        let Some(id) = Self::design_request(inner, agent) else {
            return false;
        };
        self.closed(inner, id, outcome, None);
        inner.requests.remove(&id);
        self.delete_request_row(id);
        true
    }

    /// Answers a design request: `allow` opens the design (and so drops
    /// the request), `deny` dismisses it.
    async fn answer_design_request(
        &self,
        request: &Request,
        p: &AnswerParams,
    ) -> Result<Answered, RpcError> {
        if p.text.is_some() || p.answers.is_some() || p.reason.is_some() {
            return Err(RpcError::invalid_params(
                "a design request is answered with allow (open it) or deny",
            ));
        }
        match p.decision {
            Some(Decision::Allow) => {
                let agent = request.agent.as_str();
                let path = {
                    // The first answer wins: an Open claims the request
                    // until its file is checked, and a second one (or a
                    // Dismiss) meanwhile changes nothing.
                    let mut inner = self.lock();
                    let Some(path) = inner
                        .requests
                        .get(&request.id)
                        .and_then(Request::design_path)
                        .map(str::to_owned)
                    else {
                        return Ok(Answered { answered: false });
                    };
                    if !inner.design_opening.insert(request.id) {
                        return Ok(Answered { answered: false });
                    }
                    path
                };
                let _page = self.plan_page.lock().await;
                let resolved = self.resolve_to_show(agent, &path).await;
                let mut inner = self.lock();
                inner.design_opening.remove(&request.id);
                let rel = resolved?;
                // Replaced (the agent asked for another file) or dropped
                // while the file was checked: that is not what the user
                // opened, so nothing opens.
                let same = inner
                    .requests
                    .get(&request.id)
                    .and_then(Request::design_path)
                    == Some(path.as_str());
                if !same {
                    return Ok(Answered { answered: false });
                }
                // Opening drops the request; a design that cannot open
                // leaves it, to be dismissed.
                self.open_resolved_locked(&mut inner, agent, rel, now_ms())?;
                drop(inner);
                self.ensure_viewer(now_ms());
                Ok(Answered { answered: true })
            }
            Some(Decision::Deny) => {
                let mut inner = self.lock();
                if !inner.requests.contains_key(&request.id)
                    || inner.design_opening.contains(&request.id)
                {
                    return Ok(Answered { answered: false });
                }
                if let Some(path) = request.design_path() {
                    inner
                        .design_dismissed
                        .insert((request.agent.clone(), path.to_owned()), now_ms());
                }
                self.drop_design_request_locked(&mut inner, &request.agent, "dismissed");
                tracing::info!("{}: the design request was dismissed", request.agent);
                self.publish(&mut inner);
                Ok(Answered { answered: true })
            }
            _ => Err(RpcError::invalid_params(
                "a design request is answered with allow (open it) or deny",
            )),
        }
    }

    // ---- Rules ----

    pub fn list_rules(&self) -> Result<Vec<RuleInfo>, RpcError> {
        store::rules(&self.store.conn())
            .map_err(|e| RpcError::internal(format!("cannot read agent rules: {e}")))
    }

    pub fn revoke_rule(&self, id: i64) -> Result<(), RpcError> {
        match store::delete_rule(&self.store.conn(), id) {
            Ok(true) => Ok(()),
            Ok(false) => Err(RpcError::not_found(format!("no rule {id}"))),
            Err(e) => Err(RpcError::internal(format!("cannot revoke the rule: {e}"))),
        }
    }
}

/// Queries on `agent_requests` and `agent_rules`
/// (`store/migrations/0011_agent_requests.sql`).
pub(super) mod store {
    use super::*;

    const COLUMNS: &str = "id, agent, session, tool_use_id, tool, input, title, description, \
                           blocked_path, decision_reason, subagent, asked_at, answer, truncated";

    fn request(row: &Row) -> rusqlite::Result<Request> {
        let input: String = row.get(5)?;
        let answer: Option<String> = row.get(12)?;
        Ok(Request {
            id: row.get(0)?,
            agent: row.get(1)?,
            session: row.get(2)?,
            tool_use_id: row.get(3)?,
            tool: row.get(4)?,
            input: serde_json::from_str(&input).unwrap_or_else(|_| json!({})),
            title: row.get(6)?,
            description: row.get(7)?,
            blocked_path: row.get(8)?,
            decision_reason: row.get(9)?,
            subagent: row.get(10)?,
            asked_at: row.get(11)?,
            answer: answer.and_then(|a| serde_json::from_str(&a).ok()),
            truncated: row.get(13)?,
            closed_design: None,
        })
    }

    pub fn load(conn: &Connection) -> rusqlite::Result<BTreeMap<i64, Request>> {
        let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM agent_requests"))?;
        let rows = stmt.query_map([], request)?;
        rows.map(|r| r.map(|r| (r.id, r))).collect()
    }

    pub fn insert(conn: &Connection, r: &Request) -> rusqlite::Result<i64> {
        conn.execute(
            "INSERT INTO agent_requests (agent, session, tool_use_id, tool, input, title,
                 description, blocked_path, decision_reason, subagent, asked_at, truncated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                r.agent,
                r.session,
                r.tool_use_id,
                r.tool,
                r.input.to_string(),
                r.title,
                r.description,
                r.blocked_path,
                r.decision_reason,
                r.subagent,
                r.asked_at,
                r.truncated
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn set_answer(conn: &Connection, id: i64, answer: &HostAnswer) -> rusqlite::Result<()> {
        let answer = serde_json::to_string(answer).unwrap_or_default();
        conn.execute(
            "UPDATE agent_requests SET answer = ?2 WHERE id = ?1",
            params![id, answer],
        )?;
        Ok(())
    }

    pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
        conn.execute("DELETE FROM agent_requests WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn rule_exists(conn: &Connection, project: i64, tool: &str) -> rusqlite::Result<bool> {
        conn.query_row(
            "SELECT 1 FROM agent_rules WHERE project_id = ?1 AND tool = ?2",
            params![project, tool],
            |_| Ok(()),
        )
        .optional()
        .map(|found| found.is_some())
    }

    pub fn insert_rule(
        conn: &Connection,
        project: i64,
        tool: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT OR IGNORE INTO agent_rules (project_id, tool, created_at) VALUES (?1, ?2, ?3)",
            params![project, tool, now],
        )?;
        Ok(())
    }

    pub fn rules(conn: &Connection) -> rusqlite::Result<Vec<RuleInfo>> {
        let mut stmt = conn.prepare(
            "SELECT r.id, r.project_id, p.name, p.path, r.tool, r.created_at
             FROM agent_rules r JOIN projects p ON p.id = r.project_id
             ORDER BY p.name, r.tool",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(RuleInfo {
                id: row.get(0)?,
                project_id: row.get(1)?,
                project_name: row.get(2)?,
                project_path: row.get(3)?,
                tool: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn delete_rule(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
        Ok(conn.execute("DELETE FROM agent_rules WHERE id = ?1", [id])? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(tool: &str, input: Value) -> Request {
        Request {
            id: 1,
            agent: "claude-code:s".into(),
            session: "s".into(),
            tool_use_id: "toolu_1".into(),
            tool: tool.into(),
            input,
            title: None,
            description: None,
            blocked_path: None,
            decision_reason: None,
            subagent: false,
            asked_at: 0,
            truncated: false,
            answer: None,
            closed_design: None,
        }
    }

    fn params(v: Value) -> AnswerParams {
        let mut v = v;
        v["id"] = json!(1);
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn tool_names_are_plain() {
        for ok in ["Bash", "mcp__github__create_issue", "Tool-2.x:y"] {
            assert!(check_tool(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "Bash ",
            "Ba\u{200b}sh",
            "Bash*",
            "*",
            "Bash\n",
            &"x".repeat(129),
        ] {
            assert!(check_tool(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn answers_to_a_permission() {
        let bash = request("Bash", json!({"command": "rm -r x"}));
        assert_eq!(
            host_answer(&bash, &params(json!({"decision": "allow"}))).unwrap(),
            HostAnswer::allow()
        );
        assert_eq!(
            host_answer(&bash, &params(json!({"decision": "allowAlways"}))).unwrap(),
            HostAnswer::allow()
        );
        let denied = host_answer(&bash, &params(json!({"decision": "deny"}))).unwrap();
        assert_eq!(denied.decision, "deny");
        let denied = host_answer(
            &bash,
            &params(json!({"decision": "deny", "reason": "use trash instead"})),
        )
        .unwrap();
        assert_eq!(
            denied.message.as_deref(),
            Some("The user denied this tool call: use trash instead")
        );
        for bad in [
            json!({}),
            json!({"decision": "allow", "reason": "x"}),
            json!({"text": "yes"}),
            json!({"decision": "allow", "answers": ["yes"]}),
        ] {
            assert!(host_answer(&bash, &params(bad.clone())).is_err(), "{bad}");
        }
    }

    #[test]
    fn answers_to_a_question() {
        let one = request(
            QUESTION_TOOL,
            json!({"questions": [{"question": "Which?", "header": "Pick", "options": [], "multiSelect": false}]}),
        );
        let a = host_answer(&one, &params(json!({"text": "the first"}))).unwrap();
        assert_eq!(
            (a.decision.as_str(), a.answers),
            ("allow", Some(vec!["the first".to_owned()]))
        );
        assert!(host_answer(
            &one,
            &params(json!({"decision": "allowAlways", "text": "x"}))
        )
        .is_err());
        assert!(host_answer(&one, &params(json!({"decision": "allow"}))).is_err());
        assert_eq!(
            host_answer(&one, &params(json!({"decision": "deny"})))
                .unwrap()
                .decision,
            "deny"
        );

        let two = request(
            QUESTION_TOOL,
            json!({"questions": [{"question": "A?"}, {"question": "B?"}]}),
        );
        assert!(host_answer(&two, &params(json!({"text": "x"}))).is_err());
        assert!(host_answer(&two, &params(json!({"answers": ["x"]}))).is_err());
        let a = host_answer(&two, &params(json!({"answers": ["x", "y"]}))).unwrap();
        assert_eq!(a.answers.unwrap().len(), 2);
    }

    #[test]
    fn targets() {
        let r = request("Bash", json!({"command": "cargo test"}));
        assert_eq!(r.target().as_deref(), Some("cargo test"));
        assert_eq!(r.summary(), "Bash: cargo test");
        let r = request("Edit", json!({"file_path": "/src/x/main.rs"}));
        assert_eq!(r.target().as_deref(), Some("/src/x/main.rs"));
        let r = request("WebFetch", json!({"url": "https://example.com"}));
        assert_eq!(r.target().as_deref(), Some("https://example.com"));
        assert_eq!(request("mcp__x__y", json!({})).target(), None);
        // A command of several lines is never summarized as its first.
        let r = request("Bash", json!({"command": "git status\nrm -rf ~"}));
        assert_eq!(r.summary(), "Bash: git status…");
    }
}
