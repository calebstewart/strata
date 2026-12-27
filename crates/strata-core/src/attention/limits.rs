//! Usage limits and spend (#241) → toasts.
//!
//! - **An agent stopped by a usage limit** (`AgentInfo::limit`): one
//!   notification, sent as its project, saying when the limit resets. A
//!   hosted agent's has **Resume at reset** (`agent.resumeAtReset`) when the
//!   reset time is known. It is closed (kept in the history) when the agent
//!   moves on.
//! - **A limit window nearly used up** (the `limits` part: the SDK's
//!   `allowed_warning`, or [`WARN_AT`] used): once per window and reset,
//!   account-wide ("Agents"), so it comes before agents start stopping.
//! - **The week's estimated spend past `spend.weeklyAlertUsd`** (the
//!   `spend` part), when that is set: once per week.
//!
//! What already stands when strata-core starts is not news: a limited
//! agent, a window already past its warning, a week already over the
//! threshold. Each is only toasted when it happens afterwards.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rusqlite::Connection;
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};

use crate::agents::limits::window_name;
use crate::agents::{now_ms, AgentInfo, AgentService};
use crate::notifications::{Action, Incoming, Notifications, Outcome, Sink};
use crate::state::StateHub;

/// A window this used is nearly out, whatever the SDK's status says.
pub const WARN_AT: f64 = 0.8;

/// What a click on one of ours asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Open the agent's window.
    Open(String),
    /// Resume the agent when its limit resets.
    Resume(String),
}

/// Which limit: its window and reset.
type LimitKey = (Option<String>, Option<i64>);

struct Limited {
    key: LimitKey,
    notification: Option<u32>,
}

pub struct Bridge {
    router: Arc<Notifications>,
    sink: Sink,
    /// `spend.weeklyAlertUsd`.
    threshold: Option<f64>,
    /// Limited agents, by id. `None` until the first sync.
    limited: Option<HashMap<String, Limited>>,
    /// The last limit each agent was toasted for (or had at startup), kept
    /// while it moves on, so the same limit is told once: a resume the
    /// host refused fails the agent again on the same limit.
    told: HashMap<String, LimitKey>,
    /// Windows warned about, by type and reset. `None` until the first.
    warned: Option<HashSet<(String, Option<i64>)>>,
    /// The open warning, by window type, to replace in place.
    warnings: HashMap<String, u32>,
    /// The week (its Monday) whose spend was over the threshold. `None`
    /// until the first spend part.
    spent_week: Option<Option<String>>,
    /// For local clock times (sqlite's `localtime`).
    clock: Option<Connection>,
}

impl Bridge {
    pub fn new(router: Arc<Notifications>, sink: Sink, threshold: Option<f64>) -> Self {
        Self {
            router,
            sink,
            threshold: threshold.filter(|t| *t > 0.0),
            limited: None,
            told: HashMap::new(),
            warned: None,
            warnings: HashMap::new(),
            spent_week: None,
            clock: Connection::open_in_memory().ok(),
        }
    }

    fn notify(&self, n: Incoming) -> Option<u32> {
        match self.router.notify(n, Some(self.sink.clone())) {
            Ok(id) => Some(id),
            Err(err) => {
                tracing::warn!("cannot notify about usage limits: {}", err.message);
                None
            }
        }
    }

    /// When a limit resets, as the toasts say it: "at 14:30 (in 48m)".
    fn resets(&self, at: i64, now: i64) -> String {
        let clock = self
            .clock
            .as_ref()
            .and_then(|c| local_clock(c, at, now).ok())
            .unwrap_or_default();
        let left = span(at - now);
        match (clock.is_empty(), left.is_empty()) {
            (false, false) => format!("at {clock} (in {left})"),
            (false, true) => format!("at {clock}"),
            (true, false) => format!("in {left}"),
            (true, true) => "soon".into(),
        }
    }

    /// Brings the limited agents' notifications in line with `agents`.
    pub fn sync_agents(&mut self, agents: &[AgentInfo], limits: Option<&Value>, now: i64) {
        let first = self.limited.is_none();
        let mut known = self.limited.take().unwrap_or_default();
        let mut next = HashMap::new();
        for agent in agents {
            let Some(limit) = &agent.limit else {
                continue;
            };
            let key: LimitKey = (limit.kind.clone(), limit.resets_at);
            match known.remove(&agent.id) {
                Some(entry) if entry.key == key => {
                    next.insert(agent.id.clone(), entry);
                    continue;
                }
                Some(Limited {
                    notification: Some(old),
                    ..
                }) => self.router.retire(old),
                _ => {}
            }
            // Already limited when strata-core started, or on the limit it
            // was last told about: not news.
            let news = !first && self.told.get(&agent.id) != Some(&key);
            self.told.insert(agent.id.clone(), key.clone());
            let notification = if !news {
                None
            } else {
                // The agent's own reset, else the one in force now.
                let resets_at = limit.resets_at.or_else(|| {
                    limits
                        .and_then(|l| l["limited"]["resetsAt"].as_i64())
                        .filter(|_| limit.kind.is_none())
                });
                let window = limit
                    .kind
                    .as_deref()
                    .map(|k| format!("the {} limit", window_name(k)))
                    .unwrap_or_else(|| "a usage limit".into());
                let body = match resets_at {
                    Some(at) if !agent.hosted => format!(
                        "Usage resets {}. Prompt it in its terminal then.",
                        self.resets(at, now)
                    ),
                    Some(at) => format!("Usage resets {}.", self.resets(at, now)),
                    None => "When usage resets is unknown.".into(),
                };
                let mut n = Incoming::agent(
                    agent.project.clone(),
                    agent.project_name.as_deref(),
                    format!("{} hit {window}", agent.title),
                    body,
                );
                if agent.hosted && resets_at.is_some() && agent.resume_at.is_none() {
                    n.actions.push(Action {
                        key: "resume".into(),
                        label: "Resume at reset".into(),
                    });
                }
                if agent.project.is_some() && agent.hosted {
                    n.actions.push(Action {
                        key: "default".into(),
                        label: "Show".into(),
                    });
                }
                self.notify(n)
            };
            next.insert(agent.id.clone(), Limited { key, notification });
        }
        self.told.retain(|id, _| agents.iter().any(|a| &a.id == id));
        // Moved on, or gone: closed, and kept in the history.
        for entry in known.into_values() {
            if let Some(id) = entry.notification {
                self.router.retire(id);
            }
        }
        self.limited = Some(next);
    }

    /// Warns about windows nearly used up (the `limits` part).
    pub fn sync_limits(&mut self, part: &Value, now: i64) {
        let first = self.warned.is_none();
        let mut warned = self.warned.take().unwrap_or_default();
        let windows = part["windows"].as_array().cloned().unwrap_or_default();
        for w in &windows {
            let kind = w["type"].as_str().unwrap_or_default();
            let status = w["status"].as_str().unwrap_or_default();
            let used = w["utilization"].as_f64();
            let resets_at = w["resetsAt"].as_i64();
            let nearly = status == "allowed_warning" || used.is_some_and(|u| u >= WARN_AT);
            if kind.is_empty()
                || kind == "overage"
                || w["stale"] == true
                || status == "rejected"
                || !nearly
                || !warned.insert((kind.to_owned(), resets_at))
                || first
            {
                continue;
            }
            let name = window_name(kind);
            let mut name = name.to_owned();
            if let Some(c) = name.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            let summary = match used {
                Some(u) => format!("{name} usage at {:.0}%", u * 100.0),
                None => format!("{name} usage nearly used up"),
            };
            let body = match resets_at {
                Some(at) => format!(
                    "Resets {}. Agents stop when it runs out.",
                    self.resets(at, now)
                ),
                None => "Agents stop when it runs out.".into(),
            };
            let mut n = Incoming::agent(None, None, summary, body);
            n.replaces = self.warnings.get(kind).copied();
            if let Some(id) = self.notify(n) {
                self.warnings.insert(kind.to_owned(), id);
            }
        }
        // Forget resets long past, so the set stays small.
        warned.retain(|(kind, at)| {
            windows
                .iter()
                .any(|w| w["type"].as_str() == Some(kind) && w["resetsAt"].as_i64() == *at)
        });
        self.warned = Some(warned);
    }

    /// Alerts when the week's spend passes the threshold (the `spend`
    /// part).
    pub fn sync_spend(&mut self, part: &Value) {
        let Some(threshold) = self.threshold else {
            return;
        };
        let week = part["since"].as_str().map(String::from);
        let cost = part["costUsd"].as_f64().unwrap_or(0.0);
        let first = self.spent_week.is_none();
        let alerted = self.spent_week.clone().flatten();
        if cost < threshold || week.is_none() || alerted == week {
            if first {
                self.spent_week = Some(None);
            }
            return;
        }
        self.spent_week = Some(week);
        // Already over when strata-core started: not news.
        if first {
            return;
        }
        let top = part["projects"]
            .as_array()
            .and_then(|p| p.first())
            .and_then(|p| Some((p["projectName"].as_str()?, p["costUsd"].as_f64()?)));
        let mut body = format!("${cost:.2} est. since Monday");
        if let Some((name, spent)) = top {
            body.push_str(&format!(", most in {name} (${spent:.2})"));
        }
        body.push('.');
        self.notify(Incoming::agent(
            None,
            None,
            format!("Agents passed ${} this week", dollars(threshold)),
            body,
        ));
    }

    /// What a click on one of ours asks for.
    pub fn on_outcome(&mut self, id: u32, outcome: &Outcome) -> Option<Request> {
        let limited = self.limited.as_mut()?;
        let (agent, entry) = limited
            .iter_mut()
            .find(|(_, e)| e.notification == Some(id))?;
        match outcome {
            Outcome::Action(key) if key == "default" => Some(Request::Open(agent.clone())),
            Outcome::Action(key) if key == "resume" => {
                // Done with: the agent's window and the inbox show it.
                self.router.retire(id);
                entry.notification = None;
                Some(Request::Resume(agent.clone()))
            }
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

/// "$50", "$12.50".
fn dollars(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}

/// "48m", "2h 10m", "3d 4h"; empty for no time at all.
fn span(ms: i64) -> String {
    let m = (ms.max(0) + 59_999) / 60_000;
    match m {
        0 => String::new(),
        m if m < 60 => format!("{m}m"),
        m if m < 24 * 60 => match m % 60 {
            0 => format!("{}h", m / 60),
            r => format!("{}h {r}m", m / 60),
        },
        m => match (m / 60) % 24 {
            0 => format!("{}d", m / (24 * 60)),
            h => format!("{}d {h}h", m / (24 * 60)),
        },
    }
}

/// `at` in local time: "14:30" today, "Mon 14:30" within the week, "Dec
/// 29" after.
fn local_clock(conn: &Connection, at: i64, now: i64) -> rusqlite::Result<String> {
    conn.query_row(
        "SELECT CASE
           WHEN date(?1 / 1000, 'unixepoch', 'localtime') = date(?2 / 1000, 'unixepoch', 'localtime')
             THEN strftime('%H:%M', ?1 / 1000, 'unixepoch', 'localtime')
           WHEN ?1 - ?2 < 6 * 86400000
             THEN substr('SunMonTueWedThuFriSat', 1 + 3 * strftime('%w', ?1 / 1000, 'unixepoch', 'localtime'), 3)
                  || ' ' || strftime('%H:%M', ?1 / 1000, 'unixepoch', 'localtime')
           ELSE substr('JanFebMarAprMayJunJulAugSepOctNovDec', 1 + 3 * (strftime('%m', ?1 / 1000, 'unixepoch', 'localtime') - 1), 3)
                || ' ' || ltrim(strftime('%d', ?1 / 1000, 'unixepoch', 'localtime'), '0')
         END",
        [at, now],
        |r| r.get(0),
    )
}

/// Runs the bridge for the daemon's lifetime.
pub async fn run(
    agents: Arc<AgentService>,
    hub: Arc<StateHub>,
    router: Arc<Notifications>,
    threshold: Option<f64>,
) {
    let (mut updates, snapshot) = hub.subscribe();
    let (sink, mut outcomes) = mpsc::unbounded_channel();
    let mut bridge = Bridge::new(router, sink, threshold);
    let now = now_ms();
    let limits = snapshot.parts.get("limits").cloned();
    bridge.sync_agents(&agents.list(), limits.as_ref(), now);
    if let Some(part) = &limits {
        bridge.sync_limits(part, now);
    }
    if let Some(part) = snapshot.parts.get("spend") {
        bridge.sync_spend(part);
    }
    loop {
        tokio::select! {
            biased;
            Some((id, outcome)) = outcomes.recv() => match bridge.on_outcome(id, &outcome) {
                Some(Request::Open(agent)) => {
                    if let Err(err) = agents.open_window(Some(&agent), None) {
                        tracing::warn!("cannot open agent {agent}: {}", err.message);
                    }
                }
                Some(Request::Resume(agent)) => {
                    if let Err(err) = agents.resume_at_reset(&agent, true, now_ms()) {
                        tracing::warn!("cannot resume {agent} at reset: {}", err.message);
                    }
                }
                None => {}
            },
            update = updates.recv() => match update {
                Ok(u) if u.part == "agents" => {
                    let limits = hub.snapshot().parts.get("limits").cloned();
                    bridge.sync_agents(&agents.list(), limits.as_ref(), now_ms());
                }
                Ok(u) if u.part == "limits" => bridge.sync_limits(&u.value, now_ms()),
                Ok(u) if u.part == "spend" => bridge.sync_spend(&u.value),
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let snapshot = hub.snapshot();
                    let limits = snapshot.parts.get("limits");
                    bridge.sync_agents(&agents.list(), limits, now_ms());
                    if let Some(part) = limits {
                        bridge.sync_limits(part, now_ms());
                    }
                    if let Some(part) = snapshot.parts.get("spend") {
                        bridge.sync_spend(part);
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agents::machine::AgentState;
    use crate::agents::LimitInfo;
    use crate::store::Store;

    const MIN: i64 = 60_000;

    fn agent(id: &str, since: i64, limit: Option<(&str, i64)>) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            project: Some("1".into()),
            name: "feature".into(),
            state: AgentState::Failed,
            detail: None,
            updated_at: 0,
            project_id: Some(1),
            project_name: Some("strata".into()),
            adapter: "claude-code".into(),
            adapter_label: "Claude Code".into(),
            session: id.into(),
            cwd: None,
            pid: None,
            since,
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
            permission_mode: None,
            start_mode: None,
            approved_mode: None,
            intake: false,
            limit: limit.map(|(kind, at)| LimitInfo {
                kind: Some(kind.into()),
                resets_at: Some(at),
            }),
            resume_at: None,
            proposal: None,
            remote: false,
            relay: false,
        }
    }

    struct Fixture {
        hub: Arc<StateHub>,
        bridge: Bridge,
        _outcomes: mpsc::UnboundedReceiver<(u32, Outcome)>,
    }

    impl Fixture {
        fn new(threshold: Option<f64>) -> Self {
            let hub = Arc::new(StateHub::new());
            let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
            let (sink, outcomes) = mpsc::unbounded_channel();
            Self {
                bridge: Bridge::new(router, sink, threshold),
                hub,
                _outcomes: outcomes,
            }
        }

        fn history(&self) -> Vec<Value> {
            self.hub.snapshot().parts["notifications"]["history"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        }

        fn open(&self) -> Vec<String> {
            self.history()
                .iter()
                .filter(|n| n["open"] == true)
                .map(|n| n["summary"].as_str().unwrap().to_owned())
                .collect()
        }
    }

    #[tokio::test]
    async fn a_limited_agent_toasts_once_with_resume() {
        let mut f = Fixture::new(None);
        // Limited before strata-core started: not news.
        f.bridge
            .sync_agents(&[agent("old", 1, Some(("five_hour", 99 * MIN)))], None, 0);
        assert!(f.history().is_empty());

        let a = agent("a", 5, Some(("five_hour", 48 * MIN)));
        f.bridge.sync_agents(std::slice::from_ref(&a), None, 0);
        f.bridge.sync_agents(std::slice::from_ref(&a), None, 0);
        assert_eq!(f.open(), ["Fix the bug hit the 5-hour limit"]);
        let n = &f.history()[0];
        assert!(n["body"].as_str().unwrap().contains("(in 48m)"), "{n}");
        assert_eq!(n["actions"][0]["key"], "resume");
        assert_eq!(n["actions"][1]["key"], "default");

        // Resume: the notification has done its job.
        let id = n["id"].as_u64().unwrap() as u32;
        assert_eq!(
            f.bridge.on_outcome(id, &Outcome::Action("resume".into())),
            Some(Request::Resume("a".into()))
        );
        assert!(f.open().is_empty());

        // The same limit again after a moment without it (a resume the host
        // refused): not news.
        f.bridge.sync_agents(&[agent("a", 6, None)], None, 0);
        f.bridge
            .sync_agents(&[agent("a", 7, Some(("five_hour", 48 * MIN)))], None, 0);
        assert_eq!(f.history().len(), 1);

        // Limited again later (a new failure): news again; moving on closes it.
        let again = agent("a", 9, Some(("seven_day", 3 * 24 * 60 * MIN)));
        f.bridge.sync_agents(&[again], None, 0);
        assert_eq!(f.open(), ["Fix the bug hit the weekly limit"]);
        f.bridge.sync_agents(&[agent("a", 10, None)], None, 0);
        assert!(f.open().is_empty());
        assert_eq!(f.history().len(), 2);
    }

    #[tokio::test]
    async fn terminal_agents_and_unknown_resets_have_no_resume() {
        let mut f = Fixture::new(None);
        f.bridge.sync_agents(&[], None, 0);
        let mut t = agent("t", 1, Some(("five_hour", 30 * MIN)));
        t.hosted = false;
        let mut u = agent("u", 1, None);
        u.limit = Some(LimitInfo {
            kind: None,
            resets_at: None,
        });
        f.bridge.sync_agents(&[t, u], None, 0);
        let history = f.history();
        assert_eq!(history.len(), 2);
        // Nothing to resume at: the terminal one has no buttons, the other
        // only Show.
        for n in &history {
            let keys: Vec<&str> = n["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["key"].as_str())
                .collect();
            assert!(!keys.contains(&"resume"), "{n}");
        }
        assert!(history
            .iter()
            .any(|n| n["summary"] == "Fix the bug hit a usage limit"
                && n["body"] == "When usage resets is unknown."));
        assert!(history
            .iter()
            .any(|n| n["body"].as_str().unwrap().contains("in its terminal")));
    }

    #[tokio::test]
    async fn a_window_nearly_used_up_warns_once_per_reset() {
        let mut f = Fixture::new(None);
        let part = |status: &str, used: f64, at: i64| {
            json!({"windows": [
                {"type": "five_hour", "status": status, "utilization": used, "resetsAt": at, "stale": false},
                {"type": "seven_day", "status": "allowed", "utilization": 0.4, "resetsAt": 999 * MIN, "stale": false},
            ], "limited": null})
        };
        // Already warning at startup: not news.
        f.bridge
            .sync_limits(&part("allowed_warning", 0.9, 10 * MIN), 0);
        assert!(f.history().is_empty());
        // The next window.
        f.bridge.sync_limits(&part("allowed", 0.5, 300 * MIN), 0);
        assert!(f.history().is_empty());
        f.bridge.sync_limits(&part("allowed", 0.86, 300 * MIN), 0);
        f.bridge
            .sync_limits(&part("allowed_warning", 0.9, 300 * MIN), 0);
        assert_eq!(f.open(), ["5-hour usage at 86%"]);
        assert!(f.history()[0]["body"].as_str().unwrap().contains("(in 5h)"));
        // Rejected is the agents' toast, not this one.
        f.bridge.sync_limits(&part("rejected", 1.0, 600 * MIN), 0);
        assert_eq!(f.history().len(), 1);
    }

    #[tokio::test]
    async fn weekly_spend_alerts_once_a_week() {
        let spend = |week: &str, cost: f64| {
            json!({"since": week, "costUsd": cost, "projects": [
                {"project": 1, "projectName": "strata", "costUsd": cost / 2.0}]})
        };
        let mut off = Fixture::new(None);
        off.bridge.sync_spend(&spend("2026-12-21", 10.0));
        off.bridge.sync_spend(&spend("2026-12-21", 500.0));
        assert!(off.history().is_empty());

        let mut f = Fixture::new(Some(50.0));
        f.bridge.sync_spend(&spend("2026-12-21", 10.0));
        f.bridge.sync_spend(&spend("2026-12-21", 50.8));
        f.bridge.sync_spend(&spend("2026-12-21", 60.0));
        assert_eq!(f.open(), ["Agents passed $50 this week"]);
        assert_eq!(
            f.history()[0]["body"],
            "$50.80 est. since Monday, most in strata ($25.40)."
        );
        f.bridge.sync_spend(&spend("2026-12-28", 70.0));
        assert_eq!(f.history().len(), 2);

        // Already over at startup: not news, that week.
        let mut g = Fixture::new(Some(50.0));
        g.bridge.sync_spend(&spend("2026-12-21", 80.0));
        g.bridge.sync_spend(&spend("2026-12-21", 90.0));
        assert!(g.history().is_empty());
    }

    #[test]
    fn spans_and_dollars() {
        assert_eq!(span(0), "");
        assert_eq!(span(48 * MIN), "48m");
        assert_eq!(span(130 * MIN), "2h 10m");
        assert_eq!(span(120 * MIN), "2h");
        assert_eq!(span((3 * 24 * 60 + 4 * 60) * MIN), "3d 4h");
        assert_eq!(dollars(50.0), "50");
        assert_eq!(dollars(12.5), "12.50");
        let conn = Connection::open_in_memory().unwrap();
        let clock = local_clock(&conn, 0, 0).unwrap();
        assert_eq!(clock.len(), 5, "{clock}");
        let later = local_clock(&conn, 30 * 24 * 60 * MIN, 0).unwrap();
        assert!(later.starts_with(char::is_alphabetic), "{later}");
    }
}
