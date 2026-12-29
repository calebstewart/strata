//! Keep awake: a switch that holds off the Mac's idle sleep until it is
//! turned off or its time runs out, and the hold of agents that work
//! (docs/protocol.md, "Keep awake").
//!
//! While it is on, the screens stay on too, until the screen is locked:
//! behind the lock they go off as usual and the Mac stays up. An agent that
//! works keeps the Mac up, never the screens. Both are power assertions,
//! which macOS drops when the daemon ends, so the switch is kept in a file
//! and taken up again by the next daemon, unless the user logged out.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_agents::keep_awake::Holder;
use strata_base::rpc::Registry;
use strata_base::state::StateHub;
use strata_ipc::RpcError;

use crate::power::{Kind, Power};

const PART: &str = "awake";

/// The longest it may be turned on for: a week.
const MAX_MINUTES: u32 = 7 * 24 * 60;

/// How long the agents' hold stays without one that works once the agent host
/// is gone. Its background tasks may run on, but are not known until it is
/// back.
const HOST_GRACE_MS: i64 = 60_000;

/// What is held, and as what `pmset -g assertions` shows it.
type Hold = (Kind, &'static str);

pub struct Awake {
    hub: Arc<StateHub>,
    power: Box<dyn Power>,
    /// Unix milliseconds.
    clock: fn() -> i64,
    file: PathBuf,
    inner: Mutex<Inner>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Switch {
    on: bool,
    /// When it runs out (unix ms); `None`: not until turned off.
    until: Option<i64>,
    minutes: Option<u32>,
}

/// The switch as kept for the next daemon, and the login it was made in.
#[derive(Serialize, Deserialize)]
struct Saved {
    session: Option<String>,
    #[serde(flatten)]
    switch: Switch,
}

#[derive(Default)]
struct Inner {
    switch: Switch,
    locked: bool,
    agents: Vec<Holder>,
    host_attached: bool,
    /// The host went away, and may come back until then (unix ms).
    host_awaited: Option<i64>,
    held: Option<(Hold, u32)>,
    /// Why macOS refused what should be held.
    error: Option<String>,
}

impl Inner {
    fn wanted(&self) -> Option<Hold> {
        match (self.switch.on, self.locked) {
            (true, false) => Some((Kind::Display, "Keep awake")),
            (true, true) => Some((Kind::Sleep, "Keep awake")),
            (false, _) if !self.agents.is_empty() => Some((Kind::Sleep, "Agent sessions working")),
            (false, _) => None,
        }
    }

    fn to_json(&self) -> Value {
        let held = self.held.map(|((kind, _), _)| kind);
        json!({
            "on": self.switch.on,
            "until": self.switch.until,
            "minutes": self.switch.minutes,
            "locked": self.locked,
            "inhibiting": held.is_some(),
            "inhibitor": held.map(|kind| match kind {
                Kind::Display => "idle",
                Kind::Sleep => "sleep",
            }),
            "agents": !self.agents.is_empty(),
            "error": self.error,
            "holders": self.agents.iter().map(|h| h.to_json(held.is_some())).collect::<Vec<_>>(),
            "idle": null,
        })
    }
}

fn wall_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Awake {
    /// With the switch as `file` has it.
    pub fn new(hub: Arc<StateHub>, power: Box<dyn Power>, file: PathBuf) -> Arc<Self> {
        Self::with_clock(hub, power, file, wall_clock)
    }

    fn with_clock(
        hub: Arc<StateHub>,
        power: Box<dyn Power>,
        file: PathBuf,
        clock: fn() -> i64,
    ) -> Arc<Self> {
        let saved: Option<Saved> = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        let session = power.session().id;
        let switch = saved
            .filter(|saved| session.is_some() && saved.session == session)
            .map_or_else(Switch::default, |saved| saved.switch);
        let awake = Arc::new(Self {
            hub,
            power,
            clock,
            file,
            inner: Mutex::new(Inner {
                switch,
                ..Inner::default()
            }),
        });
        awake.look();
        awake
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self) -> Value {
        self.lock().to_json()
    }

    /// Turns it on, for `minutes` from now or until turned off, or off.
    pub fn set(&self, on: bool, minutes: Option<u32>) -> Result<Value, RpcError> {
        if let Some(m) = minutes {
            if !on {
                return Err(RpcError::invalid_params(
                    "`minutes` only goes with `on: true`",
                ));
            }
            if m == 0 || m > MAX_MINUTES {
                return Err(RpcError::invalid_params(format!(
                    "`minutes` must be 1 to {MAX_MINUTES}"
                )));
            }
        }
        let mut inner = self.lock();
        let before = inner.switch;
        inner.switch = Switch {
            on,
            until: minutes.map(|m| (self.clock)() + i64::from(m) * 60_000),
            minutes,
        };
        inner.locked = self.power.session().locked;
        self.settle(&mut inner);
        if let Some(error) = inner.error.clone().filter(|_| on && !before.on) {
            inner.switch = before;
            self.settle(&mut inner);
            return Err(RpcError::internal(format!(
                "macOS refused to stay awake: {error}"
            )));
        }
        match minutes {
            Some(m) => tracing::info!("keep awake on for {m} min"),
            None => tracing::info!("keep awake {}", if on { "on" } else { "off" }),
        }
        self.save(&inner);
        Ok(inner.to_json())
    }

    /// The agent sessions that work now, as far as is known without the host
    /// if it is not attached. Told at least once a minute
    /// ([`strata_agents::keep_awake::TICK`]), which also ends the grace.
    pub fn set_agents(&self, agents: Vec<Holder>, host_attached: bool) {
        let mut inner = self.lock();
        let now = (self.clock)();
        if host_attached {
            inner.host_awaited = None;
        } else if inner.host_attached {
            inner.host_awaited = Some(now + HOST_GRACE_MS);
        }
        inner.host_attached = host_attached;
        if agents.is_empty() && inner.host_awaited.is_some_and(|until| now < until) {
            return;
        }
        inner.agents = agents;
        self.settle(&mut inner);
    }

    /// Looks at what changes without a word: the lock, and the time. Also
    /// asks again for what macOS refused.
    pub fn look(&self) {
        let mut inner = self.lock();
        inner.locked = self.power.session().locked;
        if inner.switch.until.is_some_and(|at| (self.clock)() >= at) {
            tracing::info!("keep awake ran out");
            inner.switch = Switch::default();
            self.save(&inner);
        }
        self.settle(&mut inner);
    }

    /// Holds what should be held, and publishes the part.
    fn settle(&self, inner: &mut Inner) {
        let wanted = inner.wanted();
        if inner.held.map(|(hold, _)| hold) != wanted {
            // The new one before the old one goes, so that nothing is let
            // go for a moment. Refused, the old one stays.
            let taken = wanted.map(|(kind, why)| self.power.take(kind, why));
            match taken.transpose() {
                Ok(id) => {
                    let before = std::mem::replace(&mut inner.held, wanted.zip(id));
                    if let Some((_, before)) = before {
                        self.power.release(before);
                    }
                    inner.error = None;
                }
                Err(error) => {
                    if inner.error.as_ref() != Some(&error) {
                        tracing::warn!("macOS refused to stay awake: {error}");
                    }
                    inner.error = Some(error);
                }
            }
        } else {
            inner.error = None;
        }
        self.hub.set(PART, inner.to_json());
    }

    fn save(&self, inner: &Inner) {
        let saved = Saved {
            session: self.power.session().id,
            switch: inner.switch,
        };
        let text = serde_json::to_vec(&saved).unwrap_or_default();
        if let Err(e) = std::fs::write(&self.file, text) {
            tracing::warn!("cannot write {}: {e}", self.file.display());
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    on: bool,
    #[serde(default)]
    minutes: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, awake: Arc<Awake>) {
    let service = awake.clone();
    registry.register("awake.set", move |p: SetParams| {
        std::future::ready(service.set(p.on, p.minutes))
    });
    registry.register("awake.get", move |_: NoParams| {
        std::future::ready(Ok::<_, RpcError>(awake.get()))
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tempfile::TempDir;

    use super::*;
    use crate::power::Session;

    thread_local! {
        static NOW: Cell<i64> = const { Cell::new(1_000_000) };
    }

    fn pass(minutes: i64) {
        NOW.set(NOW.get() + minutes * 60_000);
    }

    #[derive(Default)]
    struct Mac {
        session: Session,
        /// Those not released yet, by id.
        held: Vec<(u32, Kind, String)>,
        taken: u32,
        /// The fewest held since something first was.
        fewest: Option<usize>,
        refuses: bool,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Mac>>);

    impl Fake {
        fn mac(&self) -> MutexGuard<'_, Mac> {
            self.0.lock().unwrap()
        }
        fn held(&self) -> Vec<(Kind, String)> {
            let mac = self.mac();
            mac.held.iter().map(|(_, k, w)| (*k, w.clone())).collect()
        }
    }

    impl Power for Fake {
        fn take(&self, kind: Kind, why: &str) -> Result<u32, String> {
            let mut mac = self.mac();
            if mac.refuses {
                return Err("no".into());
            }
            mac.taken += 1;
            let id = mac.taken;
            mac.held.push((id, kind, why.into()));
            Ok(id)
        }
        fn release(&self, assertion: u32) {
            let mut mac = self.mac();
            let before = mac.held.len();
            mac.held.retain(|(id, ..)| *id != assertion);
            assert_eq!(mac.held.len(), before - 1);
            let left = mac.held.len();
            mac.fewest = Some(mac.fewest.map_or(left, |f| f.min(left)));
        }
        fn session(&self) -> Session {
            self.mac().session.clone()
        }
    }

    struct Kit {
        mac: Fake,
        hub: Arc<StateHub>,
        dir: TempDir,
        awake: Arc<Awake>,
    }

    fn start(mac: &Fake, dir: &TempDir) -> (Arc<StateHub>, Arc<Awake>) {
        let hub = Arc::new(StateHub::new());
        let file = dir.path().join("awake.json");
        let awake = Awake::with_clock(hub.clone(), Box::new(mac.clone()), file, || NOW.get());
        (hub, awake)
    }

    fn kit() -> Kit {
        let mac = Fake::default();
        mac.mac().session.id = Some("first".into());
        let dir = tempfile::tempdir().unwrap();
        let (hub, awake) = start(&mac, &dir);
        Kit {
            mac,
            hub,
            dir,
            awake,
        }
    }

    impl Kit {
        fn part(&self) -> Value {
            self.hub.snapshot().parts[PART].clone()
        }
        /// Another daemon, macOS having dropped what this one held.
        fn restart(&mut self) {
            self.mac.mac().held.clear();
            (self.hub, self.awake) = start(&self.mac, &self.dir);
        }
    }

    fn working(id: &str) -> Holder {
        Holder {
            id: id.into(),
            title: format!("session {id}"),
            reason: None,
            since: 5,
        }
    }

    fn keep(kind: Kind) -> Vec<(Kind, String)> {
        vec![(kind, "Keep awake".into())]
    }

    fn agents() -> Vec<(Kind, String)> {
        vec![(Kind::Sleep, "Agent sessions working".into())]
    }

    #[test]
    fn it_holds_until_turned_off() {
        let k = kit();
        assert_eq!(k.part()["on"], false);
        assert_eq!(k.part()["holders"], json!([]));
        let set = k.awake.set(true, None).unwrap();
        assert_eq!(set, k.part());
        assert_eq!(set["inhibitor"], "idle");
        assert_eq!(set["until"], Value::Null);
        assert_eq!(k.mac.held(), keep(Kind::Display));
        // On again: nothing to take.
        k.awake.set(true, None).unwrap();
        assert_eq!(k.mac.mac().taken, 1);
        k.awake.set(false, None).unwrap();
        assert!(k.mac.held().is_empty());
        assert_eq!(k.part()["inhibitor"], Value::Null);
    }

    #[test]
    fn a_time_runs_out_by_the_wall_clock() {
        let k = kit();
        k.awake.set(true, Some(60)).unwrap();
        pass(30);
        // Again: the hour starts over.
        let set = k.awake.set(true, Some(60)).unwrap();
        assert_eq!(set["until"], NOW.get() + 60 * 60_000);
        assert_eq!(set["minutes"], 60);
        pass(59);
        k.awake.look();
        assert_eq!(k.part()["on"], true);
        pass(1);
        k.awake.look();
        assert_eq!(k.part()["on"], false);
        assert_eq!(k.part()["minutes"], Value::Null);
        assert!(k.mac.held().is_empty());
    }

    #[test]
    fn locked_only_the_mac_stays_up() {
        let k = kit();
        k.awake.set(true, None).unwrap();
        k.mac.mac().session.locked = true;
        k.awake.look();
        assert_eq!(k.mac.held(), keep(Kind::Sleep));
        assert_eq!(k.part()["locked"], true);
        assert_eq!(k.part()["inhibitor"], "sleep");
        k.mac.mac().session.locked = false;
        k.awake.look();
        assert_eq!(k.mac.held(), keep(Kind::Display));
        // Never let go on the way.
        assert_eq!(k.mac.mac().fewest, Some(1));
    }

    #[test]
    fn working_agents_keep_the_mac_up_but_not_the_screens() {
        let k = kit();
        k.awake.set_agents(vec![working("a")], true);
        assert_eq!(k.mac.held(), agents());
        let part = k.part();
        assert_eq!(part["on"], false);
        assert_eq!(part["agents"], true);
        assert_eq!(part["holders"][0]["app"], "session a");
        assert_eq!(part["holders"][0]["held"], true);
        // The switch holds more, and gives way to them again.
        k.awake.set(true, Some(1)).unwrap();
        assert_eq!(k.mac.held(), keep(Kind::Display));
        pass(1);
        k.awake.look();
        assert_eq!(k.mac.held(), agents());
        assert_eq!(k.mac.mac().fewest, Some(1));
        k.awake.set_agents(Vec::new(), true);
        assert!(k.mac.held().is_empty());
    }

    #[test]
    fn the_agents_hold_waits_a_while_for_the_host() {
        let k = kit();
        k.awake.set_agents(vec![working("a")], true);
        // Its background task is not known without the host.
        k.awake.set_agents(Vec::new(), false);
        assert_eq!(k.mac.held(), agents());
        assert_eq!(k.part()["holders"][0]["app"], "session a");
        // Back, and it works on.
        k.awake.set_agents(vec![working("a")], true);
        assert_eq!(k.mac.mac().taken, 1);

        // Back, and it does not.
        k.awake.set_agents(Vec::new(), false);
        k.awake.set_agents(Vec::new(), true);
        assert!(k.mac.held().is_empty());

        // Not back in time.
        k.awake.set_agents(vec![working("a")], true);
        k.awake.set_agents(Vec::new(), false);
        pass(1);
        k.awake.set_agents(Vec::new(), false);
        assert!(k.mac.held().is_empty());

        // One in a terminal needs no host.
        k.awake.set_agents(vec![working("b")], false);
        assert_eq!(k.mac.held(), agents());
        k.awake.set_agents(Vec::new(), false);
        assert!(k.mac.held().is_empty());
    }

    #[test]
    fn a_restart_keeps_the_switch_but_a_login_does_not() {
        let mut k = kit();
        k.awake.set(true, Some(60)).unwrap();
        pass(10);
        k.restart();
        assert_eq!(k.part()["until"], NOW.get() + 50 * 60_000);
        assert_eq!(k.mac.held(), keep(Kind::Display));
        // It ran out meanwhile.
        pass(50);
        k.restart();
        assert_eq!(k.part()["on"], false);

        k.awake.set(true, None).unwrap();
        k.mac.mac().session.id = Some("second".into());
        k.restart();
        assert_eq!(k.part()["on"], false);
        assert!(k.mac.held().is_empty());

        // Nor does it hold where the login is not known.
        k.mac.mac().session.id = None;
        k.awake.set(true, None).unwrap();
        k.restart();
        assert_eq!(k.part()["on"], false);

        // A file it cannot read is as none.
        std::fs::write(k.dir.path().join("awake.json"), "{").unwrap();
        k.restart();
        assert_eq!(k.part()["on"], false);
    }

    #[test]
    fn refused_it_stays_off_or_tries_again() {
        let k = kit();
        k.mac.mac().refuses = true;
        assert!(k.awake.set(true, None).is_err());
        assert_eq!(k.part()["on"], false);
        assert_eq!(k.part()["error"], Value::Null);

        k.awake.set_agents(vec![working("a")], true);
        assert_eq!(k.part()["error"], "no");
        assert_eq!(k.part()["holders"][0]["held"], false);
        k.mac.mac().refuses = false;
        k.awake.look();
        assert_eq!(k.part()["error"], Value::Null);
        assert_eq!(k.mac.held(), agents());

        // Refused at the lock, it keeps what it has and stays on.
        k.awake.set(true, None).unwrap();
        k.mac.mac().refuses = true;
        k.mac.mac().session.locked = true;
        k.awake.look();
        assert_eq!(k.part()["on"], true);
        assert_eq!(k.part()["error"], "no");
        assert_eq!(k.mac.held(), keep(Kind::Display));
        k.mac.mac().refuses = false;
        k.awake.look();
        assert_eq!(k.mac.held(), keep(Kind::Sleep));
    }

    #[test]
    fn minutes_have_limits() {
        let k = kit();
        for (on, minutes) in [(false, 5), (true, 0), (true, MAX_MINUTES + 1)] {
            assert!(k.awake.set(on, Some(minutes)).is_err());
        }
        assert_eq!(k.part()["on"], false);
        k.awake.set(true, Some(MAX_MINUTES)).unwrap();
    }
}
