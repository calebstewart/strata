//! Hosted agents in a permission mode that decides without the user
//! (#98) → a toast.
//!
//! When a hosted agent goes into `bypassPermissions` (every tool runs
//! without asking) or `auto` (Claude Code's classifier decides), a
//! notification says so, once per change: the user may not be looking at
//! its agent window, where the status strip shows the mode in the warning
//! colour. It is closed when the agent leaves the mode or is forgotten, but
//! stays in the history (read): an agent that ran without asking while the
//! user was away is still worth knowing about afterwards.
//! Clicking it opens the agent's window.
//!
//! Only a change after the start counts. The mode an agent's session
//! started in (`AgentInfo::start_mode`: a pick at spawn, its project's
//! default, or Claude Code's own settings when neither set one) is not
//! announced, nor is the mode of an agent already there when strata-core
//! starts. The toast is for an agent that moves into such a mode afterwards,
//! by hand or by the model: compared with the start mode, not with the
//! first mode this bridge sees, so a switch made before the bridge first
//! looks still counts.
//!
//! Nor is leaving plan mode when the user approves the plan: a session that
//! starts in plan leaves it, on **Approve plan**, into its project's default
//! mode (`planExitMode`, see `agents::model`) or Claude Code's settings, and
//! the user has just asked for that (`AgentInfo::approved_mode`). A later
//! switch into auto, or a switch out of plan made any other way, still
//! toasts; bypass always does.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{broadcast, mpsc};

use crate::agents::{AgentInfo, AgentService};
use crate::notifications::{Action, Incoming, Notifications, Outcome, Sink};
use crate::state::StateHub;

/// What the toast says about a mode that decides without asking; `None`
/// for the others.
fn about(mode: &str) -> Option<(&'static str, &'static str)> {
    match mode {
        "bypassPermissions" => Some((
            "Bypass",
            "Claude Code runs every tool without asking, including commands and edits, in this agent's worktree.",
        )),
        "auto" => Some((
            "Auto",
            "Claude Code's classifier approves or denies each tool call; strata is asked only about what it leaves to you.",
        )),
        _ => None,
    }
}

struct Entry {
    mode: Option<String>,
    /// Its notification, while one is up.
    notification: Option<u32>,
}

pub struct Bridge {
    router: Arc<Notifications>,
    sink: Sink,
    entries: HashMap<String, Entry>,
}

impl Bridge {
    pub fn new(router: Arc<Notifications>, sink: Sink) -> Self {
        Self {
            router,
            sink,
            entries: HashMap::new(),
        }
    }

    /// Brings the notifications in line with the hosted agents' modes.
    pub fn sync(&mut self, agents: &[AgentInfo]) {
        let hosted: Vec<&AgentInfo> = agents.iter().filter(|a| a.hosted).collect();
        let gone: Vec<String> = self
            .entries
            .keys()
            .filter(|id| !hosted.iter().any(|a| &a.id == *id))
            .cloned()
            .collect();
        for id in gone {
            if let Some(n) = self.entries.remove(&id).and_then(|e| e.notification) {
                self.router.retire(n);
            }
        }
        for agent in hosted {
            let mode = agent.permission_mode.clone();
            let known = self.entries.get(&agent.id);
            if known.is_some_and(|e| e.mode == mode) {
                continue;
            }
            // The mode its session started in is not news: whether first
            // seen in it, or seen with none until its session reported it.
            let started = mode == agent.start_mode;
            // Nor is the mode an approved plan left plan into: the user
            // just chose it, by approving. Never bypass.
            let approved = mode.is_some()
                && mode == agent.approved_mode
                && mode.as_deref() != Some("bypassPermissions");
            let fresh = !approved
                && match known {
                    None => !started,
                    Some(e) => !(e.mode.is_none() && started),
                };
            let old = known.and_then(|e| e.notification);
            let mut notification = None;
            match mode.as_deref().and_then(about) {
                Some((label, body)) if fresh => {
                    let mut n = Incoming::agent(
                        agent.project.clone(),
                        agent.project_name.as_deref(),
                        format!("{} is in {label} mode", agent.title),
                        body,
                    );
                    if agent.project.is_some() {
                        n.actions.push(Action {
                            key: "default".into(),
                            label: "Show".into(),
                        });
                    }
                    n.replaces = old;
                    match self.router.notify(n, Some(self.sink.clone())) {
                        Ok(id) => notification = Some(id),
                        Err(err) => {
                            tracing::warn!("cannot notify for agent {}: {}", agent.id, err.message)
                        }
                    }
                }
                _ => {
                    if let Some(old) = old {
                        self.router.retire(old);
                    }
                }
            }
            self.entries
                .insert(agent.id.clone(), Entry { mode, notification });
        }
    }

    /// The agent whose window a click opens, if it was a click on ours.
    pub fn on_outcome(&mut self, id: u32, outcome: &Outcome) -> Option<String> {
        let (agent, entry) = self
            .entries
            .iter_mut()
            .find(|(_, e)| e.notification == Some(id))?;
        match outcome {
            Outcome::Action(key) if key == "default" => Some(agent.clone()),
            Outcome::Closed(_) => {
                if !self.router.is_open(id) {
                    entry.notification = None;
                }
                None
            }
            _ => None,
        }
    }
}

/// Runs the bridge for the daemon's lifetime.
pub async fn run(agents: Arc<AgentService>, hub: Arc<StateHub>, router: Arc<Notifications>) {
    let (mut updates, _) = hub.subscribe();
    let (sink, mut outcomes) = mpsc::unbounded_channel();
    let mut bridge = Bridge::new(router, sink);
    bridge.sync(&agents.list());
    loop {
        tokio::select! {
            biased;
            Some((id, outcome)) = outcomes.recv() => {
                if let Some(agent) = bridge.on_outcome(id, &outcome) {
                    if let Err(err) = agents.open_window(Some(&agent), None) {
                        tracing::warn!("cannot open agent {agent}: {}", err.message);
                    }
                }
            }
            update = updates.recv() => match update {
                Ok(u) if u.part == "agents" => bridge.sync(&agents.list()),
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => bridge.sync(&agents.list()),
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::agents::machine::AgentState;
    use crate::store::Store;

    /// An agent in `mode` that started in it.
    fn agent(id: &str, mode: Option<&str>) -> AgentInfo {
        started(id, mode, mode)
    }

    fn started(id: &str, mode: Option<&str>, start: Option<&str>) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            project: Some("1".into()),
            name: "feature".into(),
            state: AgentState::Done,
            detail: None,
            updated_at: 0,
            project_id: Some(1),
            project_name: None,
            adapter: "claude-code".into(),
            adapter_label: "Claude Code".into(),
            session: id.into(),
            cwd: None,
            pid: None,
            since: 0,
            started_at: 0,
            ended: false,
            hosted: true,
            handed_off_at: None,
            worktree: None,
            branch: None,
            reviewed_at: None,
            awaiting_review: false,
            pull_request: None,
            title: "Fix the bug".into(),
            suggestion: None,
            live: None,
            model: None,
            permission_mode: mode.map(String::from),
            start_mode: start.map(String::from),
            approved_mode: None,
            intake: false,
            limit: None,
            resume_at: None,
            proposal: None,
            remote: false,
            relay: false,
        }
    }

    struct Fixture {
        hub: Arc<StateHub>,
        bridge: Bridge,
        outcomes: mpsc::UnboundedReceiver<(u32, Outcome)>,
    }

    impl Fixture {
        fn new() -> Self {
            let hub = Arc::new(StateHub::new());
            let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
            let (sink, outcomes) = mpsc::unbounded_channel();
            Self {
                bridge: Bridge::new(router, sink),
                hub,
                outcomes,
            }
        }

        /// The open notifications' summaries.
        fn open(&self) -> Vec<String> {
            self.hub.snapshot().parts["notifications"]["history"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|n| n["open"] == true)
                .map(|n| n["summary"].as_str().unwrap().to_owned())
                .collect()
        }

        fn history(&self) -> Vec<Value> {
            self.hub.snapshot().parts["notifications"]["history"]
                .as_array()
                .unwrap()
                .clone()
        }
    }

    #[tokio::test]
    async fn entering_bypass_or_auto_toasts_once() {
        // `a` started in auto; `b` with no mode of its own.
        let a = |mode| started("a", mode, Some("auto"));
        let b = |mode| started("b", mode, None);
        let mut f = Fixture::new();
        // Where things stand at startup is not news.
        f.bridge.sync(&[a(Some("auto")), b(None)]);
        assert!(f.history().is_empty());

        f.bridge
            .sync(&[a(Some("auto")), b(Some("bypassPermissions"))]);
        assert_eq!(f.open(), ["Fix the bug is in Bypass mode"]);
        // The same again: nothing new.
        f.bridge
            .sync(&[a(Some("auto")), b(Some("bypassPermissions"))]);
        assert_eq!(f.history().len(), 1);
        // Bypass to auto: the toast says so, in place.
        f.bridge.sync(&[a(Some("auto")), b(Some("auto"))]);
        assert_eq!(f.open(), ["Fix the bug is in Auto mode"]);
        assert_eq!(f.history().len(), 1);
        // Leaving it closes it, but it stays in the history, read; so does
        // going away.
        f.bridge.sync(&[a(Some("default")), b(Some("plan"))]);
        assert!(f.open().is_empty());
        let history = f.history();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["summary"], "Fix the bug is in Auto mode");
        assert_eq!(history[0]["read"], true);
        // Back into the mode it started in, after leaving it: news.
        f.bridge.sync(&[a(Some("auto")), b(Some("plan"))]);
        assert_eq!(f.open().len(), 1);
        f.bridge.sync(&[]);
        assert!(f.open().is_empty());
        assert_eq!(f.history().len(), 2);

        // Agents in terminals are not ours.
        let mut terminal = started("c", Some("bypassPermissions"), None);
        terminal.hosted = false;
        f.bridge.sync(&[agent("c", None)]);
        f.bridge.sync(&[terminal]);
        assert!(f.open().is_empty());
    }

    #[tokio::test]
    async fn a_new_agent_that_starts_in_auto_or_bypass_does_not_toast() {
        // As one spawned in its project's default mode, or with a mode
        // picked at spawn, does.
        let mut f = Fixture::new();
        f.bridge.sync(&[]);
        f.bridge.sync(&[agent("a", Some("auto"))]);
        f.bridge.sync(&[
            agent("a", Some("auto")),
            agent("b", Some("bypassPermissions")),
        ]);
        assert!(f.history().is_empty());
        // A change afterwards still does.
        f.bridge.sync(&[
            started("a", Some("bypassPermissions"), Some("auto")),
            agent("b", Some("bypassPermissions")),
        ]);
        assert_eq!(f.open(), ["Fix the bug is in Bypass mode"]);
    }

    #[tokio::test]
    async fn a_new_agent_that_moves_into_auto_toasts() {
        let mut f = Fixture::new();
        f.bridge.sync(&[]);
        f.bridge.sync(&[agent("a", Some("default"))]);
        assert!(f.history().is_empty());
        f.bridge
            .sync(&[started("a", Some("auto"), Some("default"))]);
        assert_eq!(f.open(), ["Fix the bug is in Auto mode"]);
    }

    #[tokio::test]
    async fn a_switch_before_the_first_sync_toasts() {
        // Spawned in default and switched to bypass at once, or a lagged
        // update: the bridge first sees it already switched.
        let mut f = Fixture::new();
        f.bridge.sync(&[]);
        f.bridge
            .sync(&[started("a", Some("bypassPermissions"), Some("default"))]);
        assert_eq!(f.open(), ["Fix the bug is in Bypass mode"]);
    }

    #[tokio::test]
    async fn the_mode_claude_code_starts_it_in_does_not_toast() {
        // No mode of its own: Claude Code's settings put it in auto, which
        // its session reports.
        let mut f = Fixture::new();
        f.bridge.sync(&[]);
        f.bridge.sync(&[started("a", None, None)]);
        f.bridge.sync(&[agent("a", Some("auto"))]);
        assert!(f.history().is_empty());
        // Switched by hand before its session reported a mode: news.
        f.bridge.sync(&[started("b", None, None)]);
        f.bridge
            .sync(&[started("b", Some("bypassPermissions"), None)]);
        assert_eq!(f.open(), ["Fix the bug is in Bypass mode"]);
    }

    #[tokio::test]
    async fn leaving_plan_on_an_approved_plan_does_not_toast() {
        let mut f = Fixture::new();
        let plan = started("a", Some("plan"), Some("plan"));
        f.bridge.sync(std::slice::from_ref(&plan));
        // Approved: out of plan into the project's default, auto.
        let mut approved = started("a", Some("auto"), Some("plan"));
        approved.approved_mode = Some("auto".into());
        f.bridge.sync(&[approved]);
        assert!(f.history().is_empty());
        // Out of auto and back by hand afterwards: news.
        f.bridge
            .sync(&[started("a", Some("default"), Some("plan"))]);
        f.bridge.sync(&[started("a", Some("auto"), Some("plan"))]);
        assert_eq!(f.open(), ["Fix the bug is in Auto mode"]);

        // Out of plan into auto without an approval (a switch by hand):
        // news.
        let mut f = Fixture::new();
        f.bridge.sync(std::slice::from_ref(&plan));
        f.bridge.sync(&[started("a", Some("auto"), Some("plan"))]);
        assert_eq!(f.open(), ["Fix the bug is in Auto mode"]);

        // Bypass is never left out, whatever says it was approved.
        let mut f = Fixture::new();
        f.bridge.sync(&[plan]);
        let mut bypass = started("a", Some("bypassPermissions"), Some("plan"));
        bypass.approved_mode = Some("bypassPermissions".into());
        f.bridge.sync(&[bypass]);
        assert_eq!(f.open(), ["Fix the bug is in Bypass mode"]);
    }

    #[tokio::test]
    async fn a_click_opens_the_agent() {
        let mut f = Fixture::new();
        f.bridge.sync(&[agent("a", None)]);
        f.bridge
            .sync(&[started("a", Some("bypassPermissions"), None)]);
        let id = f.history()[0]["id"].as_u64().unwrap() as u32;
        assert_eq!(
            f.bridge.on_outcome(id, &Outcome::Action("default".into())),
            Some("a".into())
        );
        assert_eq!(
            f.bridge
                .on_outcome(id + 1, &Outcome::Action("default".into())),
            None
        );
        let _ = f.outcomes.try_recv();
    }
}
