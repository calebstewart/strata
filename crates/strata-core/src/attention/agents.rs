//! Agents → the attention router.
//!
//! When an agent starts waiting for the user (`needs_permission`,
//! `waiting_input`), it gets a notification through
//! [`Notifications::notify`], which applies focus mode and lock suppression
//! like for anything else. When it stops waiting, or is forgotten, the
//! notification is withdrawn. Each agent has at most one open notification:
//! a new prompt from an agent that already has one replaces it in place
//! (same id, one toast), rather than stacking another.
//!
//! An agent that flaps (`running` and back to waiting every few seconds) would
//! otherwise get a toast every cycle. Within [`COOLDOWN`] of an agent's last
//! toast, a new prompt still takes over that notification (one history row,
//! shown in the history as open; the same id while it is still open, a new
//! one if it was withdrawn and so left the history) but is raised at low urgency,
//! which keeps it out of the toasts. The state is kept, and the interruption is
//! deferred, not dropped: when the cooldown ends and the agent still waits on
//! that prompt, the notification is raised again at normal urgency, so it
//! toasts (Claude Code asks for permissions back to back, and the second must
//! not go unseen). A withdrawal or a new state before then cancels it.
//!
//! Clicking the notification (its `default` action) focuses the agent's
//! project. Dismissing it only silences that prompt: the agent gets a new
//! notification when it next starts waiting, not before.
//!
//! The bridge follows [`AgentService::subscribe`]. If it falls behind, it
//! reconciles with the full agent list instead.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, mpsc};

use crate::agents::machine::AgentState;
use crate::agents::{AgentInfo, AgentService, Transition};
use crate::notifications::{Action, Incoming, Notifications, Outcome, Sink, Urgency};

/// How long after an agent's toast its further prompts stay quiet.
pub const COOLDOWN: Duration = Duration::from_secs(5);

/// Focuses an agent: the scratch terminal its process (its pid, for a
/// terminal agent) runs in, or else its project, by id.
pub type FocusProject = Arc<
    dyn Fn(Option<String>, Option<i64>) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync,
>;

/// One agent that is waiting for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    id: u32,
    state: AgentState,
    /// Where a click goes.
    project: Option<String>,
    /// The agent's process, for a terminal agent.
    pid: Option<i64>,
    /// The notification is still open. A dismissed one is not raised again
    /// until the agent starts waiting anew.
    open: bool,
}

pub struct Bridge {
    router: Arc<Notifications>,
    sink: Sink,
    /// Agent id -> its notification, for agents that wait for the user.
    entries: HashMap<String, Entry>,
    /// Agent id -> the notification it last toasted, and when. Kept after the
    /// agent stops waiting, so a prompt that comes back soon can take it over.
    recent: HashMap<String, (u32, Instant)>,
    /// Agent id -> a quiet prompt to toast when its cooldown ends, and when.
    deferred: HashMap<String, (AgentInfo, Instant)>,
    cooldown: Duration,
}

/// The notification for an agent that needs the user.
fn incoming(agent: &AgentInfo, replaces: Option<u32>, quiet: bool) -> Incoming {
    let summary = match agent.state {
        AgentState::NeedsPermission => format!("{} needs permission", agent.title),
        _ => format!("{} is waiting for input", agent.title),
    };
    let mut n = Incoming::agent(
        agent.project.clone(),
        agent.project_name.as_deref(),
        summary,
        agent.detail.clone().unwrap_or_default(),
    );
    // Somewhere to go: an agent's project, or the scratch terminal a
    // terminal agent outside every project may run in.
    if agent.project.is_some() || agent.pid.is_some() {
        n.actions.push(Action {
            key: "default".into(),
            label: "Show".into(),
        });
    }
    n.replaces = replaces;
    if quiet {
        n.urgency = Urgency::Low;
    }
    n
}

impl Bridge {
    pub fn new(router: Arc<Notifications>, sink: Sink) -> Self {
        Self {
            router,
            sink,
            entries: HashMap::new(),
            recent: HashMap::new(),
            deferred: HashMap::new(),
            cooldown: COOLDOWN,
        }
    }

    fn raise(&mut self, agent: &AgentInfo) {
        let now = Instant::now();
        self.recent
            .retain(|_, (_, at)| now.duration_since(*at) < self.cooldown);
        self.deferred.remove(&agent.id);
        let open = self.entries.get(&agent.id).filter(|e| e.open).map(|e| e.id);
        match self.recent.get(&agent.id).copied() {
            // Within the cooldown of its last toast, the prompt takes over that
            // notification quietly (even if it was withdrawn meanwhile), and
            // is toasted when the cooldown ends.
            Some((last, at)) => {
                if self.send(agent, open.or(Some(last)), true, at) {
                    self.deferred
                        .insert(agent.id.clone(), (agent.clone(), at + self.cooldown));
                }
            }
            None => {
                self.send(agent, open, false, now);
            }
        }
    }

    /// Notifies for `agent`, quietly or as a toast. `since` starts the
    /// cooldown: a quiet raise keeps the old one, or an agent that keeps
    /// flapping would never toast again.
    fn send(
        &mut self,
        agent: &AgentInfo,
        replaces: Option<u32>,
        quiet: bool,
        since: Instant,
    ) -> bool {
        match self
            .router
            .notify(incoming(agent, replaces, quiet), Some(self.sink.clone()))
        {
            Ok(id) => {
                self.recent.insert(agent.id.clone(), (id, since));
                self.entries.insert(
                    agent.id.clone(),
                    Entry {
                        id,
                        state: agent.state,
                        project: agent.project.clone(),
                        pid: agent.pid,
                        open: true,
                    },
                );
                true
            }
            Err(err) => {
                tracing::warn!("cannot notify for agent {}: {}", agent.id, err.message);
                false
            }
        }
    }

    /// When the next deferred toast is due.
    pub fn next_due(&self) -> Option<Instant> {
        self.deferred.values().map(|(_, at)| *at).min()
    }

    /// Toasts the quiet prompts whose cooldown has ended, if their agents
    /// still wait on them. (Withdrawing or changing state cancels them, see
    /// [`Self::settle`] and [`Self::raise`].)
    pub fn fire_due(&mut self, now: Instant) {
        let due: Vec<String> = self
            .deferred
            .iter()
            .filter(|(_, (_, at))| *at <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            let Some((agent, _)) = self.deferred.remove(&id) else {
                continue;
            };
            let replaces = self.entries.get(&id).filter(|e| e.open).map(|e| e.id);
            if replaces.is_some() {
                self.send(&agent, replaces, false, now);
            }
        }
    }

    fn settle(&mut self, agent_id: &str) {
        self.deferred.remove(agent_id);
        if let Some(entry) = self.entries.remove(agent_id) {
            if entry.open {
                self.router.withdraw(entry.id);
            }
        }
    }

    pub fn on_transition(&mut self, t: &Transition) {
        // Hosted agents toast through `attention::requests`, with buttons.
        if t.agent.hosted {
            return;
        }
        match t.to {
            Some(state) if state.needs_attention() => {
                let known = self.entries.get(&t.agent.id);
                // The same prompt seen again (a resync) is not news.
                if known.is_none_or(|e| e.state != state) {
                    self.raise(&t.agent);
                }
            }
            _ => {
                if t.to.is_none() {
                    self.recent.remove(&t.agent.id);
                }
                self.settle(&t.agent.id)
            }
        }
    }

    /// Brings the notifications in line with `agents` (at startup, and
    /// after missing transitions).
    pub fn reconcile(&mut self, agents: &[AgentInfo]) {
        let gone: Vec<String> = self
            .entries
            .keys()
            .filter(|id| {
                !agents
                    .iter()
                    .any(|a| &a.id == *id && a.state.needs_attention())
            })
            .cloned()
            .collect();
        for id in gone {
            self.settle(&id);
        }
        for agent in agents {
            self.on_transition(&Transition {
                agent: agent.clone(),
                from: None,
                to: Some(agent.state),
            });
        }
    }

    /// Handles what the router says about one of our notifications.
    /// Returns the project to focus and the agent's pid when the user
    /// clicked it: either may be missing (an agent in the shared scratch
    /// terminal has a pid but no project), not both.
    pub fn on_outcome(
        &mut self,
        id: u32,
        outcome: &Outcome,
    ) -> Option<(Option<String>, Option<i64>)> {
        let entry = self.entries.values_mut().find(|e| e.id == id)?;
        match outcome {
            Outcome::Action(key) if key == "default" => (entry.project.is_some()
                || entry.pid.is_some())
            .then(|| (entry.project.clone(), entry.pid)),
            Outcome::Action(_) | Outcome::Replied(_) => None,
            Outcome::Closed(_) => {
                // A close that crossed a replacement in the channel is for
                // the old content: the id is open again.
                if !self.router.is_open(id) {
                    entry.open = false;
                }
                None
            }
        }
    }
}

/// Waits until `at`, or forever without one.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

/// Runs the bridge for the daemon's lifetime.
pub async fn run(agents: Arc<AgentService>, router: Arc<Notifications>, focus: FocusProject) {
    // Subscribe before listing, so no change falls in between.
    let mut transitions = agents.subscribe();
    let (sink, mut outcomes) = mpsc::unbounded_channel();
    let mut bridge = Bridge::new(router, sink);
    bridge.reconcile(&agents.list());
    loop {
        tokio::select! {
            // Outcomes first: a close sent before a transition is handled
            // before it.
            biased;
            Some((id, outcome)) = outcomes.recv() => {
                if let Some((project, pid)) = bridge.on_outcome(id, &outcome) {
                    tokio::spawn(focus(project, pid));
                }
            }
            transition = transitions.recv() => match transition {
                Ok(t) => bridge.on_transition(&t),
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("attention: missed {n} agent changes; resyncing");
                    bridge.reconcile(&agents.list());
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            // Last: a transition that cancels a deferred toast goes first.
            () = until(bridge.next_due()) => bridge.fire_due(Instant::now()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::agents::adapter::Adapters;
    use crate::notifications::CloseReason;
    use crate::state::{Event, StateHub};
    use crate::store::Store;

    struct Fixture {
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        bridge: Bridge,
        outcomes: mpsc::UnboundedReceiver<(u32, Outcome)>,
        events: broadcast::Receiver<Event>,
    }

    impl Fixture {
        fn new() -> Self {
            let hub = Arc::new(StateHub::new());
            let events = hub.events();
            let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
            let (sink, outcomes) = mpsc::unbounded_channel();
            let mut bridge = Bridge::new(router.clone(), sink);
            bridge.cooldown = Duration::ZERO;
            Self {
                bridge,
                hub,
                router,
                outcomes,
                events,
            }
        }

        fn history(&self) -> Vec<Value> {
            self.hub.snapshot().parts["notifications"]["history"]
                .as_array()
                .unwrap()
                .clone()
        }

        fn toasts(&mut self) -> Vec<(String, Value)> {
            std::iter::from_fn(|| self.events.try_recv().ok())
                .map(|e| (e.method, e.params))
                .collect()
        }

        /// Feeds the router's outcomes back, as the run loop does.
        fn pump(&mut self) -> Vec<String> {
            let mut focus = Vec::new();
            while let Ok((id, outcome)) = self.outcomes.try_recv() {
                focus.extend(
                    self.bridge
                        .on_outcome(id, &outcome)
                        .and_then(|(project, _)| project),
                );
            }
            focus
        }
    }

    fn agent(id: &str, state: AgentState, project: Option<&str>) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            project: project.map(String::from),
            name: "feature".into(),
            state,
            detail: Some("Bash: cargo test".into()),
            updated_at: 0,
            project_id: project.and_then(|p| p.parse().ok()),
            project_name: project.map(|_| "strata".into()),
            adapter: "claude-code".into(),
            adapter_label: "Claude Code".into(),
            session: id.into(),
            cwd: None,
            pid: None,
            since: 0,
            started_at: 0,
            ended: false,
            hosted: false,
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

    fn to(a: &AgentInfo, from: Option<AgentState>) -> Transition {
        Transition {
            agent: a.clone(),
            from,
            to: Some(a.state),
        }
    }

    #[tokio::test]
    async fn hosted_agents_are_left_to_the_request_toasts() {
        let mut f = Fixture::new();
        let mut waiting = agent("a", AgentState::NeedsPermission, Some("1"));
        waiting.hosted = true;
        f.bridge
            .on_transition(&to(&waiting, Some(AgentState::Running)));
        assert!(f.history().is_empty());
    }

    #[tokio::test]
    async fn one_notification_per_agent_withdrawn_when_it_moves_on() {
        let mut f = Fixture::new();
        let running = agent("a", AgentState::Running, Some("1"));
        f.bridge.on_transition(&to(&running, None));
        assert!(f.history().is_empty());

        let waiting = agent("a", AgentState::NeedsPermission, Some("1"));
        f.bridge
            .on_transition(&to(&waiting, Some(AgentState::Running)));
        let history = f.history();
        assert_eq!(history.len(), 1);
        let n = &history[0];
        assert_eq!(n["source"], "agent");
        assert_eq!(n["app"], "strata agents");
        assert_eq!(n["summary"], "Fix the bug needs permission");
        assert_eq!(n["body"], "Bash: cargo test");
        assert_eq!(n["project"], "1");
        assert_eq!(n["open"], true);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].0, "notifications.toast");

        // A second prompt (a question now) replaces it in place.
        let question = agent("a", AgentState::WaitingInput, Some("1"));
        f.bridge
            .on_transition(&to(&question, Some(AgentState::NeedsPermission)));
        let history = f.history();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["summary"], "Fix the bug is waiting for input");
        assert_eq!(history[0]["id"], n["id"]);
        // A resync that sees the same state again raises nothing.
        f.bridge.reconcile(std::slice::from_ref(&question));
        assert_eq!(f.history().len(), 1);
        f.toasts();

        // The agent moves on: withdrawn, closed and out of the history.
        f.bridge
            .on_transition(&to(&running, Some(AgentState::WaitingInput)));
        assert!(f.history().is_empty());
        assert_eq!(
            f.toasts(),
            vec![("notifications.closed".into(), json!({"id": n["id"]}))]
        );
        assert!(f.pump().is_empty());
        assert!(f.bridge.entries.is_empty());
    }

    #[tokio::test]
    async fn a_flapping_agent_toasts_once_per_cooldown() {
        let mut f = Fixture::new();
        f.bridge.cooldown = Duration::from_secs(3600);
        let running = agent("a", AgentState::Running, Some("1"));
        let waiting = agent("a", AgentState::NeedsPermission, Some("1"));

        f.bridge
            .on_transition(&to(&waiting, Some(AgentState::Running)));
        assert_eq!(f.toasts().len(), 1);

        for _ in 0..3 {
            f.bridge
                .on_transition(&to(&running, Some(AgentState::NeedsPermission)));
            f.bridge
                .on_transition(&to(&waiting, Some(AgentState::Running)));
        }
        // One history row (each withdrawal took the last one out), open and
        // current, and no new toast.
        let history = f.history();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["open"], true);
        assert_eq!(history[0]["summary"], "Fix the bug needs permission");
        assert!(
            f.toasts().iter().all(|(m, _)| m != "notifications.toast"),
            "no toast while flapping"
        );
        // Still tracked: clicking works, and moving on withdraws it.
        assert!(f.bridge.entries["a"].open);
        f.bridge
            .on_transition(&to(&running, Some(AgentState::NeedsPermission)));
        assert!(f.history().is_empty());
    }

    #[tokio::test]
    async fn a_prompt_inside_the_cooldown_toasts_when_it_ends() {
        let mut f = Fixture::new();
        f.bridge.cooldown = Duration::from_secs(3600);
        let running = agent("a", AgentState::Running, Some("1"));
        let waiting = agent("a", AgentState::NeedsPermission, Some("1"));

        // Tool A is asked for, and approved; tool B follows right away.
        f.bridge
            .on_transition(&to(&waiting, Some(AgentState::Running)));
        f.bridge
            .on_transition(&to(&running, Some(AgentState::NeedsPermission)));
        f.toasts();
        f.bridge
            .on_transition(&to(&waiting, Some(AgentState::Running)));
        assert!(f.toasts().iter().all(|(m, _)| m != "notifications.toast"));
        assert_eq!(f.history().len(), 1);
        assert_eq!(f.history()[0]["open"], true);
        let id = f.history()[0]["id"].clone();
        let due = f.bridge.next_due().expect("a deferred toast");

        // Not yet due: nothing.
        f.bridge.fire_due(due - Duration::from_secs(1));
        assert!(f.toasts().is_empty());

        // Due, and still waiting: toasted, under the same id.
        f.bridge.fire_due(due);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].0, "notifications.toast");
        assert_eq!(toasts[0].1["id"], id);
        assert_eq!(f.history().len(), 1);
        assert!(f.bridge.deferred.is_empty());
        assert!(f.bridge.next_due().is_none());
        assert!(f.bridge.entries["a"].open);
    }

    #[tokio::test]
    async fn a_prompt_that_resolves_inside_the_cooldown_is_never_toasted() {
        let mut f = Fixture::new();
        f.bridge.cooldown = Duration::from_secs(3600);
        let running = agent("a", AgentState::Running, Some("1"));
        let waiting = agent("a", AgentState::NeedsPermission, Some("1"));
        let question = agent("a", AgentState::WaitingInput, Some("1"));
        let far = Instant::now() + Duration::from_secs(7200);

        f.bridge.on_transition(&to(&waiting, None));
        f.bridge.on_transition(&to(&running, None));
        f.bridge.on_transition(&to(&waiting, None));
        assert!(f.bridge.next_due().is_some());
        // The agent moves on before the cooldown ends.
        f.bridge.on_transition(&to(&running, None));
        assert!(f.bridge.deferred.is_empty());
        f.toasts();
        f.bridge.fire_due(far);
        assert!(f.toasts().is_empty());
        assert!(f.history().is_empty());

        // Dismissed while deferred: not toasted either.
        f.bridge.on_transition(&to(&waiting, None));
        let id = f.bridge.entries["a"].id;
        f.router.dismiss(id).unwrap();
        f.pump();
        f.toasts();
        f.bridge.fire_due(far);
        assert!(f.toasts().is_empty());
        assert!(f.bridge.deferred.is_empty());

        // A new prompt (another state) restarts the deferral for that one.
        f.bridge.on_transition(&to(&running, None));
        f.bridge.on_transition(&to(&waiting, None));
        f.bridge.on_transition(&to(&question, None));
        f.toasts();
        f.bridge.fire_due(far);
        let toasts = f.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].1["summary"], "Fix the bug is waiting for input");
    }

    #[tokio::test]
    async fn forgetting_an_agent_drops_its_deferred_toast() {
        let mut f = Fixture::new();
        f.bridge.cooldown = Duration::from_secs(3600);
        let running = agent("a", AgentState::Running, Some("1"));
        let waiting = agent("a", AgentState::NeedsPermission, Some("1"));
        f.bridge.on_transition(&to(&waiting, None));
        f.bridge.on_transition(&to(&running, None));
        f.bridge.on_transition(&to(&waiting, None));
        assert!(!f.bridge.deferred.is_empty());
        f.bridge.on_transition(&Transition {
            agent: waiting.clone(),
            from: Some(AgentState::NeedsPermission),
            to: None,
        });
        assert!(f.bridge.deferred.is_empty());
        assert!(f.bridge.recent.is_empty());
        assert!(f.bridge.entries.is_empty());
    }

    #[tokio::test]
    async fn the_cooldown_is_per_agent_and_ends() {
        let mut f = Fixture::new();
        f.bridge.cooldown = Duration::from_secs(3600);
        let waiting = |id: &str| agent(id, AgentState::NeedsPermission, Some("1"));
        let running = agent("a", AgentState::Running, Some("1"));

        f.bridge.on_transition(&to(&waiting("a"), None));
        f.bridge.on_transition(&to(&running, None));
        // Another agent is not held back by the first one's cooldown.
        f.toasts();
        f.bridge.on_transition(&to(&waiting("b"), None));
        assert_eq!(f.toasts()[0].0, "notifications.toast");
        // a's was withdrawn: only b's is left.
        assert_eq!(f.history().len(), 1);

        // After the cooldown, a prompt toasts again, as a new row.
        let past = Instant::now() - Duration::from_secs(7200);
        f.bridge.recent.get_mut("a").unwrap().1 = past;
        f.bridge.on_transition(&to(&waiting("a"), None));
        assert_eq!(f.history().len(), 2);
        assert_eq!(f.toasts()[0].0, "notifications.toast");
    }

    #[tokio::test]
    async fn forgotten_agents_are_withdrawn() {
        let mut f = Fixture::new();
        let waiting = agent("a", AgentState::WaitingInput, None);
        f.bridge.on_transition(&to(&waiting, None));
        assert_eq!(f.history()[0]["open"], true);
        // Without a project there is nowhere to go: no default action.
        assert_eq!(f.history()[0]["actions"], json!([]));
        f.bridge.on_transition(&Transition {
            agent: waiting.clone(),
            from: Some(AgentState::WaitingInput),
            to: None,
        });
        assert!(f.history().is_empty());

        // So are agents a resync no longer finds.
        f.bridge.on_transition(&to(&waiting, None));
        assert_eq!(f.history()[0]["open"], true);
        f.bridge.reconcile(&[]);
        assert!(f.history().is_empty());
    }

    #[tokio::test]
    async fn a_terminal_agent_outside_every_project_can_still_be_shown() {
        // It may run in the shared scratch terminal, which its pid finds.
        let mut f = Fixture::new();
        let mut waiting = agent("a", AgentState::WaitingInput, None);
        waiting.pid = Some(4300);
        f.bridge.on_transition(&to(&waiting, None));
        assert_eq!(f.history()[0]["actions"][0]["key"], "default");
        let id = f.history()[0]["id"].as_u64().unwrap() as u32;
        f.router.invoke(id, "default").unwrap();
        let (_, outcome) = f.outcomes.try_recv().unwrap();
        assert_eq!(f.bridge.on_outcome(id, &outcome), Some((None, Some(4300))));
    }

    #[tokio::test]
    async fn clicking_focuses_the_project_and_dismissing_silences_the_prompt() {
        let mut f = Fixture::new();
        let waiting = agent("a", AgentState::NeedsPermission, Some("7"));
        f.bridge.on_transition(&to(&waiting, None));
        let id = f.history()[0]["id"].as_u64().unwrap() as u32;
        f.router.invoke(id, "default").unwrap();
        assert_eq!(f.pump(), vec!["7".to_owned()]);

        // Clicked (closed, out of the history): the same prompt seen again
        // stays quiet.
        f.bridge.reconcile(std::slice::from_ref(&waiting));
        assert!(f.history().is_empty());

        // A new prompt after the agent moved on raises a new one.
        let running = agent("a", AgentState::Running, Some("7"));
        f.bridge
            .on_transition(&to(&running, Some(AgentState::NeedsPermission)));
        f.bridge
            .on_transition(&to(&waiting, Some(AgentState::Running)));
        assert_eq!(f.history().len(), 1);
        let second = f.history()[0]["id"].as_u64().unwrap() as u32;
        assert_ne!(second, id);

        // Dismissed: closed, and not raised again for the same prompt.
        f.router.dismiss(second).unwrap();
        assert!(f.pump().is_empty());
        assert!(!f.bridge.entries["a"].open);
        f.bridge.reconcile(std::slice::from_ref(&waiting));
        assert!(f.history().is_empty());
    }

    #[tokio::test]
    async fn a_stale_close_does_not_orphan_a_replacement() {
        let mut f = Fixture::new();
        let waiting = agent("a", AgentState::NeedsPermission, Some("1"));
        f.bridge.on_transition(&to(&waiting, None));
        let id = f.history()[0]["id"].as_u64().unwrap() as u32;
        // The close of a notification that is open again by now (the
        // router reused the id for a replacement) changes nothing.
        f.bridge
            .on_outcome(id, &Outcome::Closed(CloseReason::Dismissed));
        assert!(f.bridge.entries["a"].open);
    }

    /// The bridge on a real agent service, fed by Claude Code hooks.
    #[tokio::test]
    async fn end_to_end_with_the_agent_service() {
        let hub = Arc::new(StateHub::new());
        let store = Store::open_in_memory().unwrap();
        let proc_root = tempfile::tempdir().unwrap();
        let agents = AgentService::new(
            store.clone(),
            hub.clone(),
            Adapters::builtin(),
            proc_root.path(),
        );
        let router = Notifications::new(store, hub.clone()).unwrap();
        let (focused_tx, mut focused) = mpsc::unbounded_channel();
        let focus: FocusProject = Arc::new(move |project, _pid| {
            let tx = focused_tx.clone();
            Box::pin(async move {
                let _ = tx.send(project);
            })
        });
        let task = tokio::spawn(run(agents.clone(), router.clone(), focus));
        tokio::task::yield_now().await;

        let hook = |event: &str, extra: Value| {
            let mut payload = json!({
                "session_id": "s1",
                "cwd": "/nonexistent/strata",
                "hook_event_name": event,
            });
            payload
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            payload
        };
        let tool = json!({"tool_name": "Bash", "tool_input": {"command": "cargo test"}});
        let history = || hub.snapshot().parts["notifications"]["history"].clone();
        let settle = || async {
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
        };

        agents
            .ingest(
                "claude-code",
                &hook("UserPromptSubmit", json!({"prompt": "go"})),
                None,
                1,
            )
            .unwrap();
        agents
            .ingest(
                "claude-code",
                &hook("PermissionRequest", tool.clone()),
                None,
                2,
            )
            .unwrap();
        settle().await;
        assert_eq!(history().as_array().unwrap().len(), 1);
        assert_eq!(history()[0]["open"], true);

        agents
            .ingest("claude-code", &hook("PostToolUse", tool), None, 3)
            .unwrap();
        settle().await;
        assert_eq!(history(), json!([]));
        assert!(focused.try_recv().is_err());
        task.abort();
    }
}
