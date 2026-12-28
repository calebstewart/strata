//! Whether a session is really working, for keep awake's agent hold
//! (`crate::awake::agents`): while one is, strata-core holds a logind
//! `sleep` block, so the machine does not suspend mid-turn.
//!
//! A session works while it runs a turn (`running`: a tool call, a
//! compaction, the model answering), or while a background task or
//! sub-agent of a hosted session that is open in the host still runs, even
//! after its turn ended. It does not work while it waits on the user (a
//! permission, a question), nor once done, idle or failed: a forgotten
//! question must not keep a laptop up all night. A held message from
//! another session does not stop a running turn, so it changes nothing.
//!
//! A `running` session not heard from for [`STALL_MS`] is stale, not
//! working: a missed `Stop` or `Interrupt` hook (a terminal session) leaves
//! it running for ever. No single tool call runs that long in the
//! foreground (Bash's longest timeout is 10 minutes). A running background
//! task is exempt: it is quiet by nature, and the host says when it ends.
//!
//! Terminal sessions report no background tasks, so only their turns count.

use super::live::{Live, TaskStatus};
use super::machine::{Agent, AgentState};

/// How long a `running` session may go unheard before it no longer counts.
pub const STALL_MS: i64 = 30 * 60_000;

/// A session that is working now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Working {
    pub id: String,
    /// What surfaces call it (`AgentInfo.title`).
    pub title: String,
    /// What it is doing, as one line: the tool it runs, or its newest
    /// running background task. `None`: working, nothing more to say.
    pub reason: Option<String>,
    /// When its current state began (`Agent.since`): a new prompt or an
    /// answer moves it.
    pub state_since: i64,
    /// It is running a turn (not only a background task).
    pub running: bool,
}

/// Why `agent` is working at `now`, if it is: `Some(reason)`, the reason
/// as [`Working::reason`].
pub fn working(agent: &Agent, live: Option<&Live>, now: i64) -> Option<Option<String>> {
    if agent.ended_at.is_some() {
        return None;
    }
    if agent.hosted && agent.loaded {
        let task = live.and_then(|l| {
            l.tasks
                .iter()
                .rev()
                .find(|t| t.status == TaskStatus::Running)
        });
        if let Some(task) = task {
            let what = if task.description.is_empty() {
                task.kind_type.clone().unwrap_or_else(|| "a task".into())
            } else {
                task.description.clone()
            };
            return Some(Some(format!("background: {what}")));
        }
    }
    if agent.state != AgentState::Running || now - agent.seen_at > STALL_MS {
        return None;
    }
    Some(live.and_then(|l| l.tool.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::live::{Task, TaskKind};

    const NOW: i64 = 100 * 60_000;

    fn agent(state: AgentState) -> Agent {
        let mut a = Agent::new("claude-code", "s", 0);
        a.state = state;
        a.seen_at = NOW - 1000;
        a
    }

    fn hosted(state: AgentState) -> Agent {
        let mut a = agent(state);
        a.hosted = true;
        a.loaded = true;
        a
    }

    fn task(status: TaskStatus, description: &str) -> Task {
        Task {
            id: description.into(),
            kind: TaskKind::Background,
            kind_type: Some("Bash".into()),
            description: description.into(),
            status,
            started_at: 0,
            ended_at: None,
            tools: None,
            last_tool: None,
        }
    }

    fn with_tasks(tasks: Vec<Task>) -> Live {
        let mut live = Live::default();
        live.tasks = tasks;
        live
    }

    #[test]
    fn a_running_turn_works() {
        assert_eq!(working(&agent(AgentState::Running), None, NOW), Some(None));
        let mut live = Live::default();
        live.tool = Some("Bash: cargo test".into());
        assert_eq!(
            working(&hosted(AgentState::Running), Some(&live), NOW),
            Some(Some("Bash: cargo test".into()))
        );
    }

    #[test]
    fn waiting_on_the_user_does_not() {
        for state in [
            AgentState::NeedsPermission,
            AgentState::WaitingInput,
            AgentState::Done,
            AgentState::Idle,
            AgentState::Failed,
        ] {
            assert_eq!(working(&agent(state), None, NOW), None, "{state:?}");
            assert_eq!(
                working(&hosted(state), Some(&Live::default()), NOW),
                None,
                "{state:?}"
            );
        }
    }

    #[test]
    fn a_held_message_leaves_a_running_turn_working() {
        let mut live = Live::default();
        live.held = vec![crate::agents::live::Held {
            key: "k".into(),
            hold_id: None,
            from: "another session".into(),
            cause: None,
            expires: false,
            can_deliver: true,
            held_at: 0,
        }];
        assert_eq!(
            working(&hosted(AgentState::Running), Some(&live), NOW),
            Some(None)
        );
        assert_eq!(working(&hosted(AgentState::Done), Some(&live), NOW), None);
    }

    #[test]
    fn a_background_task_works_after_the_turn() {
        let live = with_tasks(vec![
            task(TaskStatus::Running, "dev build"),
            task(TaskStatus::Done, "lint"),
        ]);
        for state in [
            AgentState::Done,
            AgentState::Idle,
            AgentState::NeedsPermission,
        ] {
            assert_eq!(
                working(&hosted(state), Some(&live), NOW),
                Some(Some("background: dev build".into())),
                "{state:?}"
            );
        }
        // Ended tasks hold nothing.
        let ended = with_tasks(vec![task(TaskStatus::Done, "lint")]);
        assert_eq!(working(&hosted(AgentState::Done), Some(&ended), NOW), None);
    }

    #[test]
    fn a_task_counts_only_while_open_in_the_host() {
        let live = with_tasks(vec![task(TaskStatus::Running, "dev build")]);
        let mut closed = hosted(AgentState::Done);
        closed.loaded = false;
        assert_eq!(working(&closed, Some(&live), NOW), None);
    }

    #[test]
    fn a_silent_running_session_is_stale() {
        let mut a = agent(AgentState::Running);
        a.seen_at = NOW - STALL_MS;
        assert_eq!(working(&a, None, NOW), Some(None));
        a.seen_at = NOW - STALL_MS - 1;
        assert_eq!(working(&a, None, NOW), None);
        // A background task is quiet by nature.
        let mut h = hosted(AgentState::Running);
        h.seen_at = NOW - 2 * STALL_MS;
        let live = with_tasks(vec![task(TaskStatus::Running, "")]);
        assert_eq!(
            working(&h, Some(&live), NOW),
            Some(Some("background: Bash".into()))
        );
    }

    #[test]
    fn a_session_that_died_does_not() {
        let mut a = agent(AgentState::Running);
        a.ended_at = Some(NOW);
        assert_eq!(working(&a, None, NOW), None);
    }
}
