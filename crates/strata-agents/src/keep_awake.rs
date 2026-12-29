//! Agent sessions hold the machine up while they work
//! (`programs.strata.agents.keepAwake`).
//!
//! Which sessions are working is the agents' to say
//! ([`crate::working`]); this follows them and hands them to the daemon's
//! keep awake, which holds the machine up for them. It looks again on
//! every change to the `agents` part (a state, a tool, a background task)
//! and once a [`TICK`], since a session going silent (the stall rule) and
//! the cap are changes of time alone.
//!
//! **The cap**: one session holds for at most `max_hours` in a row. Past
//! it, the session stops holding until a turn starts after it (a new
//! prompt, an answer to a dialog), which says the user has been by. Its
//! own turn ending, with a background task still running, does not. That
//! bounds a background task that never ends, such as a dev server.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use strata_base::state::StateHub;
use tokio::sync::broadcast;

use crate::working::Working;
use crate::AgentService;

/// How often the sessions are looked at without a change.
pub const TICK: Duration = Duration::from_secs(60);

/// A working session as the awake part lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub id: String,
    pub title: String,
    pub reason: Option<String>,
    /// When it began holding (unix ms).
    pub since: i64,
}

impl Holder {
    /// `held`: suspend is held off for it now (on Linux, not while logind
    /// refuses the inhibitor, nor while let go for a suspend).
    pub fn to_json(&self, held: bool) -> Value {
        json!({
            "id": format!("a:{}", self.id),
            "source": "agent",
            "app": self.title,
            "appId": null,
            "reason": self.reason,
            "what": ["sleep"],
            "since": self.since,
            "held": held,
        })
    }
}

/// One session's hold, while it works.
#[derive(Debug, Clone, Copy)]
struct Track {
    /// When it began holding this time.
    since: i64,
    /// When it ran into the cap, if it has: it holds nothing until its
    /// state changes after that.
    capped_at: Option<i64>,
}

/// Which working sessions hold, under the cap.
#[derive(Debug, Default)]
pub struct Tracker {
    cap_ms: Option<i64>,
    tracks: HashMap<String, Track>,
}

impl Tracker {
    /// `max_hours`: the cap; `None` for none.
    pub fn new(max_hours: Option<u32>) -> Self {
        Self {
            cap_ms: max_hours.map(|h| i64::from(h) * 60 * 60_000),
            tracks: HashMap::new(),
        }
    }

    /// The holders among `working` at `now`, in its order. A session that
    /// stopped working is forgotten, so its next work holds afresh.
    pub fn holders(&mut self, working: Vec<Working>, now: i64) -> Vec<Holder> {
        self.tracks
            .retain(|id, _| working.iter().any(|w| &w.id == id));
        let mut holders = Vec::new();
        for w in working {
            let track = self.tracks.entry(w.id.clone()).or_insert(Track {
                since: now,
                capped_at: None,
            });
            if w.running && track.capped_at.is_some_and(|at| w.state_since > at) {
                *track = Track {
                    since: now,
                    capped_at: None,
                };
            }
            if track.capped_at.is_none() && self.cap_ms.is_some_and(|cap| now - track.since > cap) {
                tracing::info!(
                    "keep awake: {} has held the machine up for its {} h; it lets go \
                     until it is next prompted or answered",
                    w.id,
                    self.cap_ms.unwrap_or(0) / (60 * 60_000)
                );
                track.capped_at = Some(now);
            }
            if track.capped_at.is_none() {
                holders.push(Holder {
                    id: w.id,
                    title: w.title,
                    reason: w.reason,
                    since: track.since,
                });
            }
        }
        holders
    }
}

/// Follows the sessions for the daemon's lifetime, handing `hold` those that
/// hold the machine up and whether the agent host is attached
/// ([`AgentService::working`]).
pub async fn follow<F: Future<Output = ()>>(
    agents: Arc<AgentService>,
    hub: Arc<StateHub>,
    max_hours: Option<u32>,
    hold: impl Fn(Vec<Holder>, bool) -> F,
) {
    let mut tracker = Tracker::new(max_hours);
    let (mut updates, _) = hub.subscribe();
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            update = updates.recv() => match update {
                Ok(u) if u.part == "agents" || u.part == "agentHost" => {}
                Ok(_) => continue,
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = tick.tick() => {}
        }
        let now = crate::now_ms();
        let (working, attached) = agents.working(now);
        hold(tracker.holders(working, now), attached).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 60 * 60_000;

    fn w(id: &str, state_since: i64) -> Working {
        Working {
            id: id.into(),
            title: format!("title {id}"),
            reason: None,
            state_since,
            running: true,
        }
    }

    /// Done, its background task still running.
    fn task_only(id: &str, state_since: i64) -> Working {
        Working {
            running: false,
            ..w(id, state_since)
        }
    }

    fn ids(holders: &[Holder]) -> Vec<&str> {
        holders.iter().map(|h| h.id.as_str()).collect()
    }

    #[test]
    fn a_session_holds_from_when_it_began() {
        let mut t = Tracker::new(Some(4));
        let first = t.holders(vec![w("a", 0)], 10);
        assert_eq!(first[0].since, 10);
        assert_eq!(first[0].to_json(true)["id"], "a:a");
        assert_eq!(first[0].to_json(true)["source"], "agent");
        assert_eq!(first[0].to_json(true)["what"], json!(["sleep"]));
        // Still working: the same since.
        assert_eq!(t.holders(vec![w("a", 0), w("b", 5)], 20)[0].since, 10);
        // It stopped, and starts again: afresh.
        assert!(t.holders(vec![w("b", 5)], 30).iter().all(|h| h.id == "b"));
        assert_eq!(t.holders(vec![w("a", 35)], 40)[0].since, 40);
    }

    #[test]
    fn the_cap_lets_go_until_the_session_moves_on() {
        let mut t = Tracker::new(Some(4));
        assert_eq!(ids(&t.holders(vec![w("a", 0)], 0)), ["a"]);
        assert_eq!(ids(&t.holders(vec![w("a", 0)], 4 * H)), ["a"]);
        // Past four hours: it lets go, and stays let go.
        assert!(t.holders(vec![w("a", 0)], 4 * H + 1).is_empty());
        assert!(t.holders(vec![w("a", 0)], 6 * H).is_empty());
        // A new prompt (its state changed): it holds again, from now.
        let again = t.holders(vec![w("a", 6 * H + 5)], 6 * H + 10);
        assert_eq!(ids(&again), ["a"]);
        assert_eq!(again[0].since, 6 * H + 10);
    }

    #[test]
    fn its_own_turn_ending_keeps_the_cap() {
        let mut t = Tracker::new(Some(4));
        t.holders(vec![w("a", 0)], 0);
        assert!(t.holders(vec![w("a", 0)], 4 * H + 1).is_empty());
        // The turn ends by itself; the dev server runs on: still capped.
        assert!(t.holders(vec![task_only("a", 5 * H)], 5 * H).is_empty());
        assert!(t.holders(vec![task_only("a", 5 * H)], 9 * H + 2).is_empty());
        // You prompt it: it holds again.
        assert_eq!(ids(&t.holders(vec![w("a", 10 * H)], 10 * H)), ["a"]);
    }

    #[test]
    fn no_cap_holds_on() {
        let mut t = Tracker::new(None);
        t.holders(vec![w("a", 0)], 0);
        assert_eq!(ids(&t.holders(vec![w("a", 0)], 100 * H)), ["a"]);
    }
}
