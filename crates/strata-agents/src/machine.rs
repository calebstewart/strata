//! The agent state machine every CLI adapter feeds.
//!
//! ```text
//! spawn → idle ⇄ running ⇄ needs_permission
//!                        ⇄ waiting_input
//!                running → done → (next prompt) running
//!         any → failed
//! ```
//!
//! The machine is *level-triggered*: every [`Activity`] says what the agent
//! is doing now, not how it got there, so an event that was missed (the
//! daemon restarted, a hook timed out) heals with the next one instead of
//! wedging the agent in a stale state. The one exception is leaving a
//! prompt that is waiting for the user: only something that answers *that*
//! prompt clears it (see [`Activity::Working`]), because tool calls run in
//! parallel and an unrelated tool finishing says nothing about the dialog
//! still on screen.

use serde::{Deserialize, Serialize};

/// What the UI shows. Part of the `agents` state part's fixed schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// The session is open and nothing has been asked of it yet (or the
    /// user interrupted the last turn).
    Idle,
    /// Working on a turn.
    Running,
    /// Blocked on a permission dialog.
    NeedsPermission,
    /// Blocked on a question for the user (not a permission).
    WaitingInput,
    /// Finished its turn; its output is there to read.
    Done,
    /// The turn ended in an error, or the process died mid-turn.
    Failed,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::NeedsPermission => "needs_permission",
            Self::WaitingInput => "waiting_input",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "idle" => Self::Idle,
            "running" => Self::Running,
            "needs_permission" => Self::NeedsPermission,
            "waiting_input" => Self::WaitingInput,
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => return None,
        })
    }

    /// The agent is blocked on the user: the status line pulses and the
    /// attention router is told.
    pub fn needs_attention(self) -> bool {
        matches!(self, Self::NeedsPermission | Self::WaitingInput)
    }

    /// Mid-turn: if the process disappears now, the turn was lost.
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Running | Self::NeedsPermission | Self::WaitingInput
        )
    }
}

/// Identifies one tool call, so the event that resolves a permission dialog
/// can be told apart from other tool calls finishing meanwhile. Claude Code
/// gives `PreToolUse`/`PostToolUse` a call id but not `PermissionRequest`,
/// so calls also compare by tool name and input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolKey {
    pub id: Option<String>,
    pub name: String,
    /// A hash of the tool input's canonical JSON.
    pub input: u64,
}

impl ToolKey {
    pub fn same_call(&self, other: &ToolKey) -> bool {
        match (&self.id, &other.id) {
            (Some(a), Some(b)) if a == b => true,
            _ => self.name == other.name && self.input == other.input,
        }
    }
}

/// An adapter-neutral event: what one raw CLI event means for the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activity {
    /// The session began or was resumed.
    Started,
    /// The agent is doing something: a prompt arrived, a tool is starting or
    /// just finished, the context is being compacted. `tool` is the tool
    /// call concerned; `None` means the agent itself moved on (a new prompt),
    /// which also resolves any dialog.
    Working { tool: Option<ToolKey> },
    /// A permission dialog is up. `tool` is the call it is for, when known.
    NeedsPermission { tool: Option<ToolKey> },
    /// A question for the user is up (a question tool, an MCP elicitation).
    WaitingInput { tool: Option<ToolKey> },
    /// The turn finished normally.
    TurnDone,
    /// The user (or something on their behalf) stopped the turn.
    Interrupted,
    /// The turn ended in an error.
    Failed,
    /// The session ended cleanly. The agent is forgotten.
    Ended,
    /// Proof of life only: refreshes the working directory, no state change.
    Touch,
}

/// One agent as the daemon tracks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    /// `<adapter>:<session id>`.
    pub id: String,
    pub adapter: String,
    pub session: String,
    pub cwd: Option<String>,
    pub state: AgentState,
    pub detail: Option<String>,
    /// The call whose dialog is up, while `needs_attention()`.
    pub pending: Option<ToolKey>,
    /// The agent's process (pid, start time in clock ticks), when the hook
    /// could tell. Used to notice an agent that died without saying so.
    pub process: Option<(i64, u64)>,
    /// Unix milliseconds.
    pub started_at: i64,
    /// When the current state began.
    pub since: i64,
    /// When state or detail last changed.
    pub updated_at: i64,
    /// When the agent was last heard from (any event at all).
    pub seen_at: i64,
    /// Set when the agent's process went away mid-turn; it is kept for a
    /// while so the failure can be seen, then forgotten.
    pub ended_at: Option<i64>,
    /// strata runs this agent itself, through the agent host (the Agent
    /// SDK sidecar), rather than watching it through hooks. Its state comes
    /// from the host alone: hook events for its session are ignored, so no
    /// turn is counted twice.
    pub hosted: bool,
    /// When strata handed this agent's session over to a terminal (it was
    /// hosted until then; see `AgentService::hand_off`). Unix milliseconds.
    pub handed_off_at: Option<i64>,
    /// Its title (cleaned, see `super::title`): also its Claude Code
    /// session's name. `None` until it has one.
    pub title: Option<String>,
    /// A hosted agent's model and permission mode (`super::model`): what
    /// its session starts with. `None`: Claude Code's settings decide.
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// The permission mode its session started in, as far as strata knows:
    /// the one picked at spawn or the project's default, else the first its
    /// session reports (Claude Code's settings), else, for an agent loaded
    /// from the store, the one stored. Not stored. The Auto and Bypass toast
    /// (`attention::modes`) announces only a change from it.
    pub start_mode: Option<String>,
    /// The user approved its plan (`approvePlan`) and its session has not
    /// reported a mode since: the next change out of plan is the plan's
    /// exit. Not stored.
    pub plan_approved: bool,
    /// The mode an approved plan took it out of plan mode into, while it is
    /// still in it (never bypass): the Auto toast leaves it out, as the
    /// user's own act. Not stored.
    pub approved_mode: Option<String>,
    /// For an intake agent (`super::intake`): the project it takes in work
    /// for. It runs in the project's main checkout, with no worktree.
    pub intake: Option<i64>,
    /// A hosted agent's requests also go to the phone ([`super::remote`]).
    pub remote: bool,
    /// A remote agent's conversation also goes to the phone (the
    /// Conversation level, [`super::remote`]). Only with `remote`.
    pub relay: bool,
    /// For a hosted agent: its session is open in the host right now. Not
    /// stored; the host says which sessions it has when it attaches.
    pub loaded: bool,
    /// The usage limit that ended its last turn (`super::limits`), while it
    /// is failed on it.
    pub limit: Option<Limit>,
    /// When strata is to prompt it to go on (`resume at reset`), unix
    /// milliseconds. Only while `limit` is set.
    pub resume_at: Option<i64>,
}

/// A usage limit an agent's turn ran into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    /// The window (`five_hour`, `seven_day`, ...), if strata knows it.
    pub kind: Option<String>,
    /// When it resets, unix milliseconds, if strata knows.
    pub resets_at: Option<i64>,
}

impl Agent {
    pub fn new(adapter: &str, session: &str, now: i64) -> Self {
        Self {
            id: format!("{adapter}:{session}"),
            adapter: adapter.to_owned(),
            session: session.to_owned(),
            cwd: None,
            state: AgentState::Idle,
            detail: None,
            pending: None,
            process: None,
            started_at: now,
            since: now,
            updated_at: now,
            seen_at: now,
            ended_at: None,
            hosted: false,
            handed_off_at: None,
            title: None,
            model: None,
            permission_mode: None,
            start_mode: None,
            plan_approved: false,
            approved_mode: None,
            intake: None,
            remote: false,
            relay: false,
            loaded: false,
            limit: None,
            resume_at: None,
        }
    }

    /// Applies one event. `subagent` marks events from a helper agent the
    /// session spawned: those keep the session's state (a background helper
    /// working does not make a finished session busy again) except to raise
    /// or resolve a dialog. Returns the previous state if it changed.
    ///
    /// [`Activity::Ended`] is not handled here: ending removes the agent,
    /// which is the service's business.
    pub fn apply(
        &mut self,
        activity: &Activity,
        detail: Option<String>,
        subagent: bool,
        now: i64,
    ) -> Option<AgentState> {
        let before = (self.state, self.detail.clone());
        self.seen_at = now;
        // Anything at all from a process we thought was gone means it is
        // not.
        self.ended_at = None;

        match activity {
            Activity::Started => {
                if !self.state.is_busy() {
                    self.set(AgentState::Idle, None);
                }
            }
            Activity::Working { tool } => {
                let resolves = match (&self.pending, tool) {
                    (_, None) => !subagent,
                    (None, Some(_)) => true,
                    (Some(pending), Some(tool)) => pending.same_call(tool),
                };
                if self.state.needs_attention() {
                    if resolves {
                        self.set(AgentState::Running, detail);
                    }
                } else if !subagent {
                    // A tool finishing has nothing new to say; keep what
                    // the turn was last doing, but not the previous turn's
                    // summary.
                    let keep = (self.state == AgentState::Running)
                        .then(|| self.detail.clone())
                        .flatten();
                    self.set(AgentState::Running, detail.or(keep));
                } else if self.state == AgentState::Running && detail.is_some() {
                    self.detail = detail;
                }
            }
            Activity::NeedsPermission { tool } | Activity::WaitingInput { tool } => {
                let state = if matches!(activity, Activity::NeedsPermission { .. }) {
                    AgentState::NeedsPermission
                } else {
                    AgentState::WaitingInput
                };
                // A late, less specific report of the dialog already shown
                // (Claude Code's 6-second permission notification) keeps
                // what the precise one recorded.
                if self.state == state && tool.is_none() {
                    // Nothing new.
                } else {
                    self.set(state, detail.or(self.detail.clone()));
                    self.pending = tool.clone();
                }
            }
            Activity::TurnDone => {
                if !subagent {
                    self.set(AgentState::Done, detail);
                }
            }
            Activity::Interrupted => self.set(AgentState::Idle, None),
            Activity::Failed => self.set(AgentState::Failed, detail),
            Activity::Ended | Activity::Touch => {}
        }
        if !self.state.needs_attention() {
            self.pending = None;
        }
        // A limit belongs to the failure it caused: the agent moving on (or
        // failing again, which may set it anew) clears it, and with it a
        // resume at its reset.
        if self.state != AgentState::Failed || *activity == Activity::Failed {
            self.limit = None;
            self.resume_at = None;
        }

        if (self.state, &self.detail) != (before.0, &before.1) {
            self.updated_at = now;
        }
        if self.state != before.0 {
            self.since = now;
            Some(before.0)
        } else {
            None
        }
    }

    fn set(&mut self, state: AgentState, detail: Option<String>) {
        self.state = state;
        self.detail = detail;
    }

    /// The process went away without ending the session. Returns whether the
    /// agent is worth keeping (it died mid-turn, which the user should see).
    pub fn process_gone(&mut self, now: i64) -> bool {
        if !self.state.is_busy() {
            return false;
        }
        self.state = AgentState::Failed;
        self.detail = Some("the agent exited in the middle of a turn".into());
        self.pending = None;
        self.since = now;
        self.updated_at = now;
        self.ended_at = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: Option<&str>, name: &str, input: u64) -> ToolKey {
        ToolKey {
            id: id.map(Into::into),
            name: name.into(),
            input,
        }
    }

    fn working(tool: Option<ToolKey>) -> Activity {
        Activity::Working { tool }
    }

    #[test]
    fn a_normal_turn() {
        let mut a = Agent::new("claude-code", "s", 0);
        assert_eq!(a.apply(&Activity::Started, None, false, 1), None);
        assert_eq!(a.state, AgentState::Idle);
        assert_eq!(
            a.apply(&working(None), Some("fix it".into()), false, 2),
            Some(AgentState::Idle)
        );
        assert_eq!(
            (a.state, a.detail.as_deref()),
            (AgentState::Running, Some("fix it"))
        );
        // A tool keeps it running and updates the detail.
        let bash = key(Some("t1"), "Bash", 7);
        a.apply(
            &working(Some(bash.clone())),
            Some("Bash: ls".into()),
            false,
            3,
        );
        assert_eq!(a.detail.as_deref(), Some("Bash: ls"));
        assert_eq!(a.since, 2);
        assert_eq!(a.updated_at, 3);
        a.apply(&Activity::TurnDone, Some("All done".into()), false, 4);
        assert_eq!((a.state, a.since), (AgentState::Done, 4));
        // The next prompt starts another turn.
        a.apply(&working(None), None, false, 5);
        assert_eq!(a.state, AgentState::Running);
    }

    #[test]
    fn a_dialog_is_resolved_only_by_its_own_call() {
        let mut a = Agent::new("claude-code", "s", 0);
        a.apply(&working(None), None, false, 1);
        let rm = key(None, "Bash", 1);
        a.apply(
            &Activity::NeedsPermission {
                tool: Some(rm.clone()),
            },
            Some("Bash: rm -r build".into()),
            false,
            2,
        );
        assert_eq!(a.state, AgentState::NeedsPermission);
        // A parallel read finishing does not close the dialog...
        a.apply(&working(Some(key(Some("t9"), "Read", 2))), None, false, 3);
        assert_eq!(a.state, AgentState::NeedsPermission);
        assert_eq!(a.detail.as_deref(), Some("Bash: rm -r build"));
        // ...nor does the late, generic permission notification change it...
        a.apply(
            &Activity::NeedsPermission { tool: None },
            Some("Claude needs your permission".into()),
            false,
            4,
        );
        assert_eq!(a.pending, Some(rm));
        assert_eq!(a.detail.as_deref(), Some("Bash: rm -r build"));
        // ...but the approved call running does.
        a.apply(&working(Some(key(Some("t2"), "Bash", 1))), None, false, 5);
        assert_eq!((a.state, a.pending.clone()), (AgentState::Running, None));
    }

    #[test]
    fn a_new_prompt_or_interrupt_resolves_any_dialog() {
        let mut a = Agent::new("claude-code", "s", 0);
        a.apply(
            &Activity::WaitingInput {
                tool: Some(key(Some("q"), "AskUserQuestion", 3)),
            },
            None,
            false,
            1,
        );
        assert_eq!(a.state, AgentState::WaitingInput);
        a.apply(&working(None), None, false, 2);
        assert_eq!(a.state, AgentState::Running);

        a.apply(&Activity::NeedsPermission { tool: None }, None, false, 3);
        // Without a known call, any tool activity resolves it.
        a.apply(&working(Some(key(Some("t"), "Edit", 4))), None, false, 4);
        assert_eq!(a.state, AgentState::Running);

        a.apply(
            &Activity::NeedsPermission {
                tool: Some(key(None, "Bash", 1)),
            },
            None,
            false,
            5,
        );
        a.apply(&Activity::Interrupted, None, false, 6);
        assert_eq!((a.state, a.detail.clone()), (AgentState::Idle, None));
    }

    #[test]
    fn subagents_do_not_revive_a_finished_turn() {
        let mut a = Agent::new("claude-code", "s", 0);
        a.apply(&Activity::TurnDone, None, false, 1);
        a.apply(
            &working(Some(key(Some("x"), "Grep", 1))),
            Some("Grep".into()),
            true,
            2,
        );
        a.apply(&Activity::TurnDone, None, true, 3);
        assert_eq!(a.state, AgentState::Done);
        // A subagent's permission dialog still needs the user.
        a.apply(
            &Activity::NeedsPermission {
                tool: Some(key(None, "Bash", 5)),
            },
            None,
            true,
            4,
        );
        assert_eq!(a.state, AgentState::NeedsPermission);
        a.apply(&working(Some(key(Some("y"), "Bash", 5))), None, true, 5);
        assert_eq!(a.state, AgentState::Running);
    }

    #[test]
    fn failure_and_recovery() {
        let mut a = Agent::new("claude-code", "s", 0);
        a.apply(&working(None), None, false, 1);
        a.apply(&Activity::Failed, Some("rate_limit".into()), false, 2);
        assert_eq!(a.state, AgentState::Failed);
        // Started again (resume) while not busy: idle.
        a.apply(&Activity::Started, None, false, 3);
        assert_eq!(a.state, AgentState::Idle);
        a.apply(&working(None), None, false, 4);
        // A resume notice mid-turn (compaction) changes nothing.
        a.apply(&Activity::Started, None, false, 5);
        assert_eq!(a.state, AgentState::Running);
    }

    #[test]
    fn a_process_that_vanishes_mid_turn_failed() {
        let mut a = Agent::new("claude-code", "s", 0);
        assert!(!a.process_gone(1), "an idle agent is just forgotten");
        a.apply(&working(None), None, false, 2);
        assert!(a.process_gone(3));
        assert_eq!((a.state, a.ended_at), (AgentState::Failed, Some(3)));
        // It was not gone after all.
        a.apply(&Activity::Touch, None, false, 4);
        assert_eq!(a.ended_at, None);
    }

    #[test]
    fn state_names_round_trip() {
        for s in [
            AgentState::Idle,
            AgentState::Running,
            AgentState::NeedsPermission,
            AgentState::WaitingInput,
            AgentState::Done,
            AgentState::Failed,
        ] {
            assert_eq!(AgentState::parse(s.as_str()), Some(s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
    }
}
