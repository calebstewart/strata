//! Hosted agents' turns that end → a sound (#421).
//!
//! A hosted agent whose turn ends while the user is elsewhere plays a sound:
//! `events.agentDone` when it finished, `events.agentFailed` when it failed
//! (an error result, or the process died mid-turn). Only a turn that ran at
//! least `longTurn`, from its start (`live.turn_started_at`) to its end,
//! counts. Whether the user is elsewhere, and the lock, a screencast and
//! focus mode, are the router's to judge ([`Notifications::agent_turn`]).
//!
//! No sound for:
//! - a turn the user interrupted (the agent goes idle);
//! - a turn a usage limit ended: `attention::limits` toasts it, with the
//!   toast's sound;
//! - a turn that ends in a request (a permission, a question): the request
//!   toast sounds;
//! - agents in terminals (strata does not time their turns), and what stands
//!   when strata-core starts.
//!
//! This raises no notification and keeps no state: each transition decides
//! on its own.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;

use crate::agents::machine::AgentState;
use crate::agents::{AgentService, Transition};
use crate::notifications::{sound, Notifications};

/// The sound a transition calls for, and how long the turn ran, if it ended
/// a hosted agent's turn: from busy to done or failed.
pub fn ended(t: &Transition) -> Option<(sound::Event, Duration)> {
    if !t.agent.hosted || !t.from.is_some_and(AgentState::is_busy) {
        return None;
    }
    let event = match t.to? {
        AgentState::Done => sound::Event::AgentDone,
        AgentState::Failed => sound::Event::AgentFailed,
        _ => return None,
    };
    let live = t.agent.live.as_ref()?;
    let started = live.turn_started_at?;
    let ended = live
        .turn_ended_at
        .unwrap_or_else(crate::agents::now_ms)
        .max(started);
    Some((event, Duration::from_millis((ended - started) as u64)))
}

/// Whether the agent `id` is stopped by a usage limit now. The limit is set
/// just after the failed transition goes out, under the same lock, so a
/// fresh look sees it.
fn limited(agents: &AgentService, id: &str) -> bool {
    agents
        .list()
        .iter()
        .any(|a| a.id == id && a.limit.is_some())
}

/// Runs the bridge for the daemon's lifetime.
pub async fn run(agents: Arc<AgentService>, router: Arc<Notifications>) {
    let mut transitions = agents.subscribe();
    loop {
        match transitions.recv().await {
            Ok(t) => {
                let Some((event, ran)) = ended(&t) else {
                    continue;
                };
                if event == sound::Event::AgentFailed
                    && (t.agent.limit.is_some() || limited(&agents, &t.agent.id))
                {
                    continue;
                }
                router.agent_turn(event, t.agent.project.as_deref(), ran);
            }
            // Missed turns are old news by now: nothing to catch up on.
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tracing::debug!("turn sounds: missed {n} agent changes");
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::live::Live;
    use crate::agents::AgentInfo;

    fn agent(state: AgentState, hosted: bool, ran_ms: Option<i64>) -> AgentInfo {
        AgentInfo {
            id: "a".into(),
            project: Some("1".into()),
            name: "feature".into(),
            state,
            detail: None,
            updated_at: 0,
            project_id: Some(1),
            project_name: Some("strata".into()),
            adapter: "claude-code".into(),
            adapter_label: "Claude Code".into(),
            session: "a".into(),
            cwd: None,
            pid: None,
            since: 0,
            started_at: 0,
            ended: false,
            hosted,
            handed_off_at: None,
            worktree: None,
            branch: None,
            reviewed_at: None,
            awaiting_review: false,
            pull_request: None,
            title: "Fix the bug".into(),
            suggestion: None,
            live: ran_ms.map(|ms| {
                let mut live = Live::default();
                live.turn_started_at = Some(1_000);
                live.turn_ended_at = Some(1_000 + ms);
                live
            }),
            model: None,
            permission_mode: None,
            start_mode: None,
            approved_mode: None,
            intake: false,
            limit: None,
            resume_at: None,
            proposal: None,
            remote: false,
            relay: false,
        }
    }

    fn t(from: Option<AgentState>, a: AgentInfo) -> Transition {
        Transition {
            to: Some(a.state),
            agent: a,
            from,
        }
    }

    #[test]
    fn only_a_hosted_turn_that_ends_counts() {
        let run = Some(AgentState::Running);
        let ran = Duration::from_secs(45);
        assert_eq!(
            ended(&t(run, agent(AgentState::Done, true, Some(45_000)))),
            Some((sound::Event::AgentDone, ran))
        );
        assert_eq!(
            ended(&t(run, agent(AgentState::Failed, true, Some(45_000)))),
            Some((sound::Event::AgentFailed, ran))
        );
        // From a dialog inside the turn (the process died while it asked).
        assert_eq!(
            ended(&t(
                Some(AgentState::NeedsPermission),
                agent(AgentState::Failed, true, Some(45_000))
            ))
            .map(|(e, _)| e),
            Some(sound::Event::AgentFailed)
        );
        // Interrupted (idle), waiting on the user, a terminal agent, no
        // timing, a resync with no `from`, done again from failed: nothing.
        for (from, a) in [
            (run, agent(AgentState::Idle, true, Some(45_000))),
            (run, agent(AgentState::NeedsPermission, true, Some(45_000))),
            (run, agent(AgentState::Done, false, Some(45_000))),
            (run, agent(AgentState::Done, true, None)),
            (None, agent(AgentState::Done, true, Some(45_000))),
            (
                Some(AgentState::Failed),
                agent(AgentState::Done, true, Some(45_000)),
            ),
        ] {
            let to = a.state;
            assert_eq!(ended(&t(from, a)), None, "{from:?} -> {to:?}");
        }
    }
}
