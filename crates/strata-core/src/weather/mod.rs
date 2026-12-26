//! The desktop's weather card (#406): the forecast from Open-Meteo, in the
//! `weather` part (docs/protocol.md).
//!
//! Opt-in: unless `weather.enable` is on and a `location` is set
//! (programs.strata.weather.enable, programs.strata.location) the part is
//! null and nothing is ever fetched; main.rs passes no location then. With one, a request carries only the
//! coordinates rounded to 0.1° and the unit ([`forecast::url`]), no key and
//! no account. There is no time-zone fallback, unlike night light's: a
//! forecast for a city 400 km away is worse than none.
//!
//! It is fetched only while the weather card shows. The shell says which
//! monitors show it (`desktop.shown`); a connection that closes counts as showing
//! none. While one shows, a reading [`EVERY`] old is fetched again,
//! checked each [`TICK`] by the wall clock (a suspend counts), and a
//! failed fetch is tried again after [`RETRY`]. A failure keeps the last
//! reading. The last good reading is in the store, so a restart neither
//! fetches early nor shows nothing while offline; it is deleted at start
//! when the location or unit no longer match it.
//!
//! With `location = "geoclue"` (#431) the place comes from GeoClue
//! ([`Weather::locate`], crate::location), hourly. Until the first answer
//! the last reading's place stands, so a restart shows the forecast it
//! had; a new place drops a reading for another one.
//!
//! The part is rebuilt every [`TICK`] from the reading, so past hours drop
//! off and a new day's high and low show without the network.

pub mod fetch;
pub mod forecast;
pub mod rpc;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::params;
use serde_json::Value;
use strata_ipc::RpcError;
use tokio::sync::{Mutex, Notify};

use crate::config::{LocationConfig, Units};
use crate::rpc::Peer;
use crate::state::StateHub;
use crate::store::Store;
use fetch::Fetcher;
use forecast::Reading;

/// The part's name.
pub const PART: &str = "weather";
/// How old a reading is fetched again, in milliseconds.
pub const EVERY: i64 = 30 * 60 * 1000;
/// How soon a failed fetch is tried again, in milliseconds.
pub const RETRY: i64 = 5 * 60 * 1000;
const TICK: Duration = Duration::from_secs(60);
/// At most this many monitor names per connection, each this long.
const MAX_MONITORS: usize = 16;
const MAX_MONITOR_NAME: usize = 64;

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// What weather needs from the outside, faked in tests.
pub struct Parts {
    pub fetcher: Box<dyn Fetcher>,
    pub store: Option<Store>,
    pub clock: Clock,
}

impl Parts {
    pub fn system(store: Store) -> Self {
        Self {
            fetcher: Box::new(fetch::Http::new()),
            store: Some(store),
            clock: Arc::new(|| jiff::Timestamp::now().as_millisecond()),
        }
    }
}

#[derive(Default)]
struct Inner {
    /// The monitors showing a desktop, by connection.
    shown: HashMap<usize, Vec<String>>,
    reading: Option<Reading>,
    /// When the last fetch started, in ms.
    attempted: Option<i64>,
    error: Option<String>,
}

impl Inner {
    fn showing(&self) -> bool {
        self.shown.values().any(|m| !m.is_empty())
    }
}

pub struct Weather {
    hub: Arc<StateHub>,
    parts: Parts,
    /// The rounded coordinates; `None` without a location.
    place: std::sync::Mutex<Option<(f64, f64)>>,
    /// The place comes from GeoClue ([`Self::locate`]).
    geoclue: bool,
    units: Units,
    inner: Mutex<Inner>,
    /// One fetch at a time.
    fetching: Mutex<()>,
    wake: Notify,
}

impl Weather {
    pub fn new(
        hub: Arc<StateHub>,
        location: Option<LocationConfig>,
        geoclue: bool,
        units: Units,
        parts: Parts,
    ) -> Arc<Self> {
        let mut place = location.and_then(|l| {
            let place = forecast::round(l.latitude, l.longitude);
            if place.is_none() {
                tracing::warn!("location is out of range: no weather");
            }
            place
        });
        // A forecast for no place, another place or another unit is
        // deleted, so coordinates no longer set don't stay on disk.
        let reading = parts.store.as_ref().and_then(|store| {
            let kept = load(store).filter(|r| {
                // From GeoClue, the last place stands until it answers.
                (Some(r.place) == place || (geoclue && place.is_none()))
                    && r.units == units.as_str()
            });
            if kept.is_none() {
                forget(store);
            }
            kept
        });
        if geoclue && place.is_none() {
            place = reading.as_ref().map(|r| r.place);
        }
        let service = Arc::new(Self {
            hub,
            parts,
            place: std::sync::Mutex::new(place),
            geoclue,
            units,
            inner: Mutex::new(Inner {
                reading,
                ..Inner::default()
            }),
            fetching: Mutex::new(()),
            wake: Notify::new(),
        });
        let value = service.render(&service.inner.try_lock().expect("new"));
        service.hub.set(PART, value);
        service
    }

    /// Fetches when due, and rebuilds the part every [`TICK`].
    pub async fn run(self: Arc<Self>) {
        loop {
            if self.due().await {
                self.fetch().await;
            }
            self.publish().await;
            tokio::select! {
                _ = tokio::time::sleep(TICK) => {}
                _ = self.wake.notified() => {}
            }
        }
    }

    fn place(&self) -> Option<(f64, f64)> {
        *self.place.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// GeoClue's place (only with `location = "geoclue"`): a reading for
    /// another place is dropped, and the new one fetched when due.
    pub async fn locate(&self, latitude: f64, longitude: f64) {
        if !self.geoclue {
            return;
        }
        let Some(new) = forecast::round(latitude, longitude) else {
            return;
        };
        {
            let mut place = self.place.lock().unwrap_or_else(|e| e.into_inner());
            if *place == Some(new) {
                return;
            }
            *place = Some(new);
        }
        let mut inner = self.inner.lock().await;
        if inner.reading.as_ref().is_some_and(|r| r.place != new) {
            inner.reading = None;
            inner.attempted = None;
            if let Some(store) = &self.parts.store {
                forget(store);
            }
        }
        drop(inner);
        self.wake.notify_one();
    }

    /// A desktop shows, a location is set, the reading is [`EVERY`] old
    /// and no fetch started in the last [`RETRY`].
    async fn due(&self) -> bool {
        if self.place().is_none() {
            return false;
        }
        let now = (self.parts.clock)();
        let inner = self.inner.lock().await;
        // A clock set back counts as old.
        let old = |t: i64, age: i64| now - t >= age || now < t;
        inner.showing()
            && inner.reading.as_ref().is_none_or(|r| old(r.at, EVERY))
            && inner.attempted.is_none_or(|t| old(t, RETRY))
    }

    /// Fetches once for the location, keeping the last reading on failure.
    async fn fetch(&self) {
        let Some(place) = self.place() else {
            return;
        };
        let _one = self.fetching.lock().await;
        let started = (self.parts.clock)();
        self.inner.lock().await.attempted = Some(started);
        let result = self
            .parts
            .fetcher
            .get(&forecast::url(place, self.units))
            .await
            .and_then(|text| forecast::parse(&text, started, place, self.units));
        let mut inner = self.inner.lock().await;
        // GeoClue moved the place while this was asked: the answer is for
        // somewhere else, and the new place is fetched next.
        if self.place() != Some(place) {
            inner.attempted = None;
            drop(inner);
            self.wake.notify_one();
            return;
        }
        match result {
            Ok(reading) => {
                if let Some(store) = &self.parts.store {
                    save(store, &reading);
                }
                inner.reading = Some(reading);
                inner.error = None;
            }
            Err(err) => {
                tracing::warn!("weather: {err}");
                inner.error = Some(err);
            }
        }
    }

    /// `desktop.shown`: the monitors this connection shows a desktop on now
    /// (none to say it shows none). The first a connection names is
    /// forgotten when it closes.
    pub async fn shown(
        self: &Arc<Self>,
        peer: Arc<Peer>,
        monitors: Vec<String>,
    ) -> Result<(), RpcError> {
        if monitors.len() > MAX_MONITORS || monitors.iter().any(|m| m.len() > MAX_MONITOR_NAME) {
            return Err(RpcError::invalid_params("too many monitors"));
        }
        let key = Arc::as_ptr(&peer) as usize;
        let mut inner = self.inner.lock().await;
        let was = inner.showing();
        if inner.shown.insert(key, monitors).is_none() {
            // The task holds the peer, so its address is not reused while
            // the key is in the map.
            let me = self.clone();
            tokio::spawn(async move {
                peer.closed().await;
                me.forget(key).await;
            });
        }
        if inner.showing() != was {
            self.wake.notify_one();
        }
        Ok(())
    }

    async fn forget(&self, key: usize) {
        self.inner.lock().await.shown.remove(&key);
    }

    /// `weather.refresh`: fetches now, whatever the reading's age and
    /// whether a desktop shows. Returns the part after.
    pub async fn refresh(&self) -> Result<Value, RpcError> {
        if self.place().is_none() {
            return Err(if self.geoclue {
                RpcError::invalid_params("no place from GeoClue yet")
            } else {
                no_location()
            });
        }
        self.fetch().await;
        Ok(self.publish().await)
    }

    /// The part's current value.
    pub async fn get(&self) -> Value {
        let inner = self.inner.lock().await;
        self.render(&inner)
    }

    async fn publish(&self) -> Value {
        let value = self.get().await;
        self.hub.set(PART, value.clone());
        value
    }

    fn render(&self, inner: &Inner) -> Value {
        if self.place().is_none() {
            return Value::Null;
        }
        forecast::render(
            inner.reading.as_ref(),
            self.units,
            inner.error.as_deref(),
            (self.parts.clock)(),
        )
    }
}

fn no_location() -> RpcError {
    RpcError::invalid_params(
        "weather is off: set programs.strata.weather.enable and programs.strata.location",
    )
}

fn load(store: &Store) -> Option<Reading> {
    let body: String = store
        .conn()
        .query_row("SELECT body FROM weather_reading WHERE id = 1", [], |row| {
            row.get(0)
        })
        .ok()?;
    serde_json::from_str(&body).ok()
}

fn forget(store: &Store) {
    if let Err(err) = store.conn().execute("DELETE FROM weather_reading", []) {
        tracing::warn!("cannot forget the weather: {err}");
    }
}

fn save(store: &Store, reading: &Reading) {
    let Ok(body) = serde_json::to_string(reading) else {
        return;
    };
    if let Err(err) = store.conn().execute(
        "INSERT INTO weather_reading (id, body) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        params![body],
    ) {
        tracing::warn!("cannot save the weather: {err}");
    }
}
