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
    use crate::store::Store;
    use serde_json::json;
    use std::path::Path;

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

    /// Records the sounds asked for, by first name.
    #[derive(Default)]
    struct HeardTurns(std::sync::Mutex<Vec<String>>);

    impl crate::notifications::sound::Chime for HeardTurns {
        fn chime(&self, request: crate::notifications::sound::Request) {
            self.0
                .lock()
                .unwrap()
                .extend(request.names.into_iter().take(1));
        }
    }

    impl HeardTurns {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    /// An agent host that agrees to everything.
    struct Host;

    impl crate::agents::host::HostConnection for Host {
        fn call(&self, _: &'static str, _: serde_json::Value) -> crate::rpc::HandlerFuture {
            Box::pin(async { Ok(json!({})) })
        }
    }

    /// Runs git in `dir` for a test, apart from the user's own git config.
    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn scratch_repo() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().canonicalize().unwrap().join("proj");
        std::fs::create_dir(&repo).unwrap();
        run_git(&repo, &["init", "--quiet", "--initial-branch", "main"]);
        std::fs::write(repo.join("README"), "hello\n").unwrap();
        run_git(&repo, &["add", "README"]);
        run_git(&repo, &["commit", "--quiet", "--message", "init"]);
        (dir, repo.to_str().unwrap().to_owned())
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    /// #421: a hosted turn that ran long and ended is heard (done, or failed),
    /// a short one is not, and one a usage limit ended is left to its toast.
    #[tokio::test]
    async fn long_hosted_turns_are_heard_when_they_end() {
        let proc_root = tempfile::tempdir().unwrap();
        let hub = Arc::new(crate::state::StateHub::new());
        let service = AgentService::new(
            Store::open_in_memory().unwrap(),
            hub.clone(),
            crate::agents::adapter::Adapters::builtin(),
            proc_root.path(),
        );
        let router =
            crate::notifications::Notifications::new(Store::open_in_memory().unwrap(), hub)
                .unwrap();
        let heard = Arc::new(HeardTurns::default());
        router.set_chime(heard.clone());
        let task = tokio::spawn(run(service.clone(), router.clone()));
        settle().await;
        service
            .host_attach(Arc::new(Host), vec![], None, crate::agents::now_ms())
            .unwrap();
        let (_dir, repo) = scratch_repo();
        let spawned = service.spawn(repo, Some("go".into()), None).await.unwrap();
        let id = spawned.agent.clone();
        let started = service
            .list()
            .into_iter()
            .find(|a| a.id == id)
            .and_then(|a| a.live?.turn_started_at)
            .expect("the turn's start");
        let done = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "Done.", "terminal_reason": "completed"});
        let failed = json!({"type": "result", "subtype": "error_during_execution",
        "is_error": true, "errors": ["boom"]});
        let limited = json!({"type": "result", "subtype": "success", "is_error": true,
        "api_error_status": 429, "result": null});
        // A turn of a minute that ends well: heard.
        service
            .host_message(&spawned.session, &done, started + 60_000)
            .unwrap();
        settle().await;
        assert_eq!(heard.take(), ["complete"]);

        // The next turn, short: not heard.
        // A reply's text starts the next turn when it arrives.
        let reply = json!({"type": "assistant", "content": [{"type": "text", "text": "On it."}]});
        let prompt = |at: i64| {
            service.host_message(&spawned.session, &reply, at).unwrap();
        };
        prompt(started + 100_000);
        service
            .host_message(&spawned.session, &failed, started + 105_000)
            .unwrap();
        settle().await;
        assert!(heard.take().is_empty());

        // A long one that fails: heard.
        prompt(started + 200_000);
        service
            .host_message(&spawned.session, &failed, started + 300_000)
            .unwrap();
        settle().await;
        assert_eq!(heard.take(), ["dialog-error"]);

        // A long one a usage limit ends: left to the limit's toast.
        prompt(started + 400_000);
        service
            .host_message(&spawned.session, &limited, started + 500_000)
            .unwrap();
        settle().await;
        let state = service
            .list()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap()
            .state;
        assert_eq!(state, AgentState::Failed);
        assert!(heard.take().is_empty());
        task.abort();
    }
}
