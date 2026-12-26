//! Night light (#252): hyprsunset's warm tint, on a schedule or by hand, for
//! the shade's tile, the palette and the pill.
//!
//! hyprsunset runs as its own user service (nix/hm/nightlight.nix), started
//! untinted and with no profiles of its own. strata-core decides, and tells
//! it over its socket ([`hyprsunset`]): `temperature <K>` to tint, `identity`
//! to stop. hyprsunset holds the tint, so a restart of strata-core leaves the
//! screen as it was; strata-core asks it every few seconds whether it is
//! tinted (`identity get`) and puts it right, so a hyprsunset that restarted
//! is tinted again within [`POLL`].
//!
//! The schedule ([`schedule`]) is local times, sunset or sunrise. The sun is
//! reckoned for `location`, GeoClue's answer with `location = "geoclue"`
//! ([`NightLight::locate`], #431), or the time zone's main city
//! ([`location`]). It goes by the wall clock and the system time zone, read
//! again on every look, so a suspend, a clock change or a new time zone is
//! caught within [`POLL`].
//!
//! The switch (a plain on or off, or a hold against the schedule) is kept in
//! the store, so it survives restarts and logins.
//!
//! Publishes the `nightLight` part; `nightLight.set` turns it on or off
//! (docs/protocol.md).

pub mod hyprsunset;
pub mod location;
pub mod rpc;
pub mod schedule;
pub mod sun;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::tz::TimeZone;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{Mutex, Notify};

use crate::config::NightLightConfig;
use crate::state::StateHub;
use crate::store::Store;
use hyprsunset::Sunset;
use schedule::{End, Held, Schedule, Switch};
use sun::Place;

/// The part's name.
pub const PART: &str = "nightLight";

/// The longest between looks at the clock and at hyprsunset.
pub const POLL: Duration = Duration::from_secs(10);

/// The wall clock in unix ms (a fake in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
/// The local time zone, asked for on every look (a fixed one in tests).
pub type Zone = Arc<dyn Fn() -> TimeZone + Send + Sync>;
/// The place for a time zone's name, when no location is set.
pub type Locate = Arc<dyn Fn(&str) -> Option<Place> + Send + Sync>;

fn wall_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn system_zone() -> TimeZone {
    TimeZone::try_system().unwrap_or(TimeZone::UTC)
}

/// What the service runs on: the real ones in the daemon, fakes in tests.
pub struct Parts {
    pub sunset: Box<dyn Sunset>,
    pub clock: Clock,
    pub zone: Zone,
    pub locate: Locate,
    pub store: Option<Store>,
}

impl Parts {
    pub fn system(store: Store) -> Self {
        Self {
            sunset: Box::new(hyprsunset::Socket),
            clock: Arc::new(wall_clock),
            zone: Arc::new(system_zone),
            locate: Arc::new(location::from_zone),
            store: Some(store),
        }
    }
}

struct Inner {
    switch: Switch,
    /// hyprsunset answered the last request.
    available: bool,
    /// What hyprsunset was last told: tinted or not. None until it is told,
    /// and again after it went away.
    applied: Option<bool>,
    /// Why the last request failed, or why the schedule cannot be used.
    error: Option<String>,
    /// Places found for time zone names, so the table is read once a zone.
    located: HashMap<String, Option<Place>>,
    /// The part as last published.
    shown: Value,
}

pub struct NightLight {
    hub: Arc<StateHub>,
    parts: Parts,
    temperature: u32,
    /// The configured ends, or why they are wrong.
    ends: Result<Option<(End, End)>, String>,
    /// The configured ends as written, for the part.
    written: Option<(String, String)>,
    /// The configured place, or GeoClue's.
    place: std::sync::Mutex<Option<Place>>,
    inner: Mutex<Inner>,
    wake: Notify,
}

impl NightLight {
    pub fn new(hub: Arc<StateHub>, config: &NightLightConfig, parts: Parts) -> Arc<Self> {
        let ends = match &config.schedule {
            None => Ok(None),
            Some(s) => End::parse(&s.from)
                .and_then(|from| Ok(Some((from, End::parse(&s.to)?))))
                .map_err(|e| format!("nightLight.schedule: {e}")),
        };
        let switch = parts.store.as_ref().and_then(load).unwrap_or_default();
        let written = config
            .schedule
            .as_ref()
            .map(|s| (s.from.clone(), s.to.clone()));
        let temperature = config.temperature.clamp(1000, 20000);
        // There from the start, so a shell that connects before the first
        // look (which waits on hyprsunset) knows night light is set up.
        // Not yet available: the pill and the tile wait for the first look.
        let placeholder = json!({
            "available": false,
            "on": false,
            "temperature": temperature,
            "schedule": written.as_ref().map(|(from, to)| json!({"from": from, "to": to})),
            "scheduled": false,
            "held": false,
            "next": null,
            "nextIfToggled": null,
            "error": null,
        });
        hub.set(PART, placeholder.clone());
        Arc::new(Self {
            hub,
            temperature,
            ends,
            written,
            place: std::sync::Mutex::new(config.location.map(|l| Place {
                latitude: l.latitude,
                longitude: l.longitude,
            })),
            parts,
            inner: Mutex::new(Inner {
                switch,
                available: false,
                applied: None,
                error: None,
                located: HashMap::new(),
                shown: placeholder,
            }),
            wake: Notify::new(),
        })
    }

    /// Looks every [`POLL`] at most, and at each change the schedule makes.
    pub async fn run(self: Arc<Self>) {
        loop {
            let next = self.look().await;
            let now = (self.parts.clock)();
            let wait = next
                .map(|n| Duration::from_millis((n - now).max(0) as u64 + 50))
                .map_or(POLL, |w| w.min(POLL));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.wake.notified() => {}
            }
        }
    }

    /// The part's current value.
    pub async fn get(&self) -> Value {
        self.inner.lock().await.shown.clone()
    }

    fn place(&self) -> Option<Place> {
        *self.place.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// GeoClue's place (main.rs calls it only with `location =
    /// "geoclue"`): the sun is reckoned for it from the next look on.
    pub fn locate(&self, latitude: f64, longitude: f64) {
        let new = Some(Place {
            latitude,
            longitude,
        });
        let mut place = self.place.lock().unwrap_or_else(|e| e.into_inner());
        if *place != new {
            *place = new;
            drop(place);
            self.wake.notify_one();
        }
    }

    /// Turns night light on or off: against the schedule until its next
    /// change, or for good without one.
    pub async fn set(&self, on: bool) -> Result<Value, RpcError> {
        let mut inner = self.inner.lock().await;
        let now = (self.parts.clock)();
        let zone = (self.parts.zone)();
        let schedule = self.schedule(&mut inner, &zone);
        let schedule = schedule.as_ref().ok().and_then(Option::as_ref);
        let mut switch = inner.switch;
        switch.expire(now);
        inner.switch = switch.set(on, schedule, now, &zone);
        self.save(inner.switch);
        tracing::info!("night light {}", if on { "on" } else { "off" });
        self.refresh(&mut inner, now, &zone).await;
        self.wake.notify_one();
        Ok(inner.shown.clone())
    }

    /// One look: the schedule, hyprsunset, the part. Returns when the state
    /// next changes by itself.
    async fn look(&self) -> Option<i64> {
        let mut inner = self.inner.lock().await;
        let now = (self.parts.clock)();
        let zone = (self.parts.zone)();
        self.refresh(&mut inner, now, &zone).await
    }

    /// The schedule for `zone`, or why there is none to use.
    fn schedule(&self, inner: &mut Inner, zone: &TimeZone) -> Result<Option<Schedule>, String> {
        let Some((from, to)) = self.ends.clone()? else {
            return Ok(None);
        };
        let place = self.place().or_else(|| {
            let name = zone.iana_name()?.to_owned();
            *inner
                .located
                .entry(name.clone())
                .or_insert_with(|| (self.parts.locate)(&name))
        });
        Schedule::new(from, to, place).map(Some)
    }

    async fn refresh(&self, inner: &mut Inner, now: i64, zone: &TimeZone) -> Option<i64> {
        let schedule = self.schedule(inner, zone);
        let (schedule, schedule_error) = match schedule {
            Ok(s) => (s, None),
            Err(e) => (None, Some(e)),
        };
        let held = inner.switch.held;
        inner.switch.expire(now);
        if inner.switch.held != held {
            tracing::info!("night light: back on the schedule");
            self.save(inner.switch);
        }
        let switch = inner.switch;
        let on = switch.on(schedule.as_ref(), now, zone);
        let next = switch.next(schedule.as_ref(), now, zone);
        let next_if_toggled =
            switch
                .set(!on, schedule.as_ref(), now, zone)
                .next(schedule.as_ref(), now, zone);

        let sunset_error = self.apply(inner, on).await;
        inner.error = sunset_error.or(schedule_error);

        let value = json!({
            "available": inner.available,
            "on": on,
            "temperature": self.temperature,
            "schedule": self.written.as_ref().map(|(from, to)| json!({"from": from, "to": to})),
            "scheduled": schedule.is_some(),
            "held": switch.held.is_some(),
            "next": next,
            "nextIfToggled": next_if_toggled,
            "error": inner.error,
        });
        if value != inner.shown {
            inner.shown = value.clone();
            self.hub.set(PART, value);
        }
        next
    }

    /// Asks hyprsunset whether it is tinted and puts it right. Returns why
    /// it could not, if it could not.
    async fn apply(&self, inner: &mut Inner, on: bool) -> Option<String> {
        let identity = match self.parts.sunset.request("identity get".into()).await {
            Ok(reply) => reply == "true",
            Err(err) => {
                if inner.available {
                    tracing::warn!("night light: {err}");
                }
                inner.available = false;
                inner.applied = None;
                return Some(err);
            }
        };
        if !inner.available {
            tracing::info!("night light: hyprsunset is up");
        }
        inner.available = true;
        if identity != on && inner.applied == Some(on) {
            return None;
        }
        let line = if on {
            format!("temperature {}", self.temperature)
        } else {
            "identity".to_owned()
        };
        match self.parts.sunset.request(line).await {
            Ok(reply) if reply == "ok" => {
                inner.applied = Some(on);
                None
            }
            Ok(reply) => {
                inner.applied = None;
                Some(format!("hyprsunset refused: {reply}"))
            }
            Err(err) => {
                inner.available = false;
                inner.applied = None;
                Some(err)
            }
        }
    }

    fn save(&self, switch: Switch) {
        let Some(store) = &self.parts.store else {
            return;
        };
        let held = switch.held;
        if let Err(err) = store.conn().execute(
            "INSERT OR REPLACE INTO night_light (id, manual, held_on, held_until) \
             VALUES (1, ?1, ?2, ?3)",
            rusqlite::params![
                switch.manual,
                held.map(|h| h.on),
                held.and_then(|h| h.until)
            ],
        ) {
            tracing::warn!("night light: cannot save the switch: {err}");
        }
    }
}

fn load(store: &Store) -> Option<Switch> {
    store
        .conn()
        .query_row(
            "SELECT manual, held_on, held_until FROM night_light WHERE id = 1",
            [],
            |row| {
                let manual: bool = row.get(0)?;
                let held_on: Option<bool> = row.get(1)?;
                let held_until: Option<i64> = row.get(2)?;
                Ok(Switch {
                    manual,
                    held: held_on.map(|on| Held {
                        on,
                        until: held_until,
                    }),
                })
            },
        )
        .ok()
}
