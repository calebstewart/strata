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
//! Only a change counts: the mode an agent is first seen in (the one it was
//! spawned in, from its project's default or a pick at spawn, or the one it
//! was in when strata-core started) is not announced. The user chose it;
//! the toast is for an agent that moves into such a mode afterwards.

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
            // The mode it is first seen in is where it started: not news.
            let fresh = known.is_some();
            let old = known.and_then(|e| e.notification);
            let mut notification = None;
            match mode.as_deref().and_then(about) {
                Some((label, body)) if fresh => {
                    let mut n = Incoming::agent(
                        agent.adapter_label.clone(),
                        agent.project.clone(),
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

    fn agent(id: &str, mode: Option<&str>) -> AgentInfo {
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
            title: "Fix the bug".into(),
            suggestion: None,
            live: None,
            model: None,
            permission_mode: mode.map(String::from),
            intake: false,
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
        let mut f = Fixture::new();
        // Where things stand at startup is not news.
        f.bridge.sync(&[agent("a", Some("auto")), agent("b", None)]);
        assert!(f.history().is_empty());

        f.bridge.sync(&[
            agent("a", Some("auto")),
            agent("b", Some("bypassPermissions")),
        ]);
        assert_eq!(f.open(), ["Fix the bug is in Bypass mode"]);
        // The same again: nothing new.
        f.bridge.sync(&[
            agent("a", Some("auto")),
            agent("b", Some("bypassPermissions")),
        ]);
        assert_eq!(f.history().len(), 1);
        // Bypass to auto: the toast says so, in place.
        f.bridge
            .sync(&[agent("a", Some("auto")), agent("b", Some("auto"))]);
        assert_eq!(f.open(), ["Fix the bug is in Auto mode"]);
        assert_eq!(f.history().len(), 1);
        // Leaving it closes it, but it stays in the history, read; so does
        // going away.
        f.bridge
            .sync(&[agent("a", Some("default")), agent("b", Some("plan"))]);
        assert!(f.open().is_empty());
        let history = f.history();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["summary"], "Fix the bug is in Auto mode");
        assert_eq!(history[0]["read"], true);
        f.bridge.sync(&[agent("b", Some("bypassPermissions"))]);
        assert_eq!(f.open().len(), 1);
        f.bridge.sync(&[]);
        assert!(f.open().is_empty());
        assert_eq!(f.history().len(), 2);

        // Agents in terminals are not ours.
        let mut terminal = agent("c", Some("bypassPermissions"));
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
            agent("a", Some("bypassPermissions")),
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
        f.bridge.sync(&[agent("a", Some("auto"))]);
        assert_eq!(f.open(), ["Fix the bug is in Auto mode"]);
    }

    #[tokio::test]
    async fn a_click_opens_the_agent() {
        let mut f = Fixture::new();
        f.bridge.sync(&[agent("a", None)]);
        f.bridge.sync(&[agent("a", Some("bypassPermissions"))]);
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
