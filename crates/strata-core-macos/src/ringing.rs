//! Timers that rang, until they are answered: Strata.app draws a card for
//! each and sounds it (docs/protocol.md, the `ringing` part).
//!
//! Kept in memory: a restart of the daemon drops the cards still open.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};
use strata_base::rpc::Registry;
use strata_base::state::StateHub;
use strata_base::timers::{Answer, Ring, Ringer, Timers};
use strata_ipc::RpcError;

const PART: &str = "ringing";

pub struct Ringing {
    hub: Arc<StateHub>,
    /// Oldest first, with the last id given.
    open: Mutex<(u32, Vec<(u32, Ring)>)>,
}

impl Ringing {
    pub fn new(hub: Arc<StateHub>) -> Arc<Self> {
        hub.set(PART, json!([]));
        Arc::new(Self {
            hub,
            // Not from 1: the app may still show a card of the last run.
            open: Mutex::new((
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as u32),
                Vec::new(),
            )),
        })
    }

    fn publish(&self, open: &[(u32, Ring)]) {
        let cards = open
            .iter()
            .map(|(id, r)| json!({"id": id, "summary": r.summary, "body": r.body}))
            .collect();
        self.hub.set(PART, Value::Array(cards));
    }

    fn is_open(&self, id: u32) -> bool {
        let open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.1.iter().any(|(other, _)| *other == id)
    }

    fn close(&self, id: u32) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.1.retain(|(other, _)| *other != id);
        self.publish(&open.1);
    }
}

impl Ringer for Ringing {
    fn ring(&self, ring: Ring) -> Result<u32, RpcError> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.0 += 1;
        let id = open.0;
        open.1.push((id, ring));
        self.publish(&open.1);
        Ok(id)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerParams {
    id: u32,
    #[serde(default)]
    snooze: bool,
}

pub fn register(registry: &mut Registry, ringing: Arc<Ringing>, timers: Arc<Timers>) {
    registry.register("timer.answer", move |p: AnswerParams| {
        let (ringing, timers) = (ringing.clone(), timers.clone());
        async move {
            if !ringing.is_open(p.id) {
                return Err(RpcError::not_found(format!("no timer {} rang", p.id)));
            }
            timers.answer(
                p.id,
                if p.snooze {
                    Answer::Snooze
                } else {
                    Answer::Dismiss
                },
            )?;
            // Only now: one that cannot be snoozed stays.
            ringing.close(p.id);
            Ok::<_, RpcError>(json!({}))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_stay_until_answered() {
        let hub = Arc::new(StateHub::new());
        let ringing = Ringing::new(hub.clone());
        let ring = |s: &str| Ring {
            summary: s.into(),
            body: "10 min timer".into(),
        };
        let tea = ringing.ring(ring("tea")).unwrap();
        let eggs = ringing.ring(ring("eggs")).unwrap();
        let part = || hub.snapshot().parts[PART].clone();
        assert_eq!(part()[0]["summary"], json!("tea"));
        assert!(ringing.is_open(tea));
        ringing.close(tea);
        assert!(!ringing.is_open(tea));
        assert_eq!(
            part(),
            json!([{"id": eggs, "summary": "eggs", "body": "10 min timer"}])
        );
        // An id is not given again, by the next run neither.
        assert!(ringing.ring(ring("tea")).unwrap() > eggs);
        assert!(tea > 1_700_000_000);
    }
}
