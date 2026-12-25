//! Power (#244): the power profile, from power-profiles-daemon, and the
//! battery's charge limit, from UPower, for the shade, the palette and the
//! status line's peek.
//!
//! Both daemons run as root and do the privileged part themselves: the
//! profile through the platform's drivers, the limit by writing
//! `charge_control_end_threshold` (and the start threshold, where there is
//! one) from UPower's hwdb value. Their polkit actions allow the active
//! session without a password, so strata-core only asks over the system
//! bus ([`dbus`]) and never writes sysfs. The limit's value is UPower's
//! `CHARGE_LIMIT` (80% unless the NixOS module sets another); strata only
//! turns it on and off, and UPower remembers that across reboots.
//!
//! "Charge to 100% once" turns the limit off until the battery is next
//! unplugged, then turns it back on. That is kept in the store, so a
//! restart in between does not leave the limit off for good; it ends too
//! if the limit is turned back on some other way (GNOME's settings, the
//! tile). While strata-core is down nothing turns it back on: the first
//! reading on battery after a plug-in does, once it is back.
//!
//! Power saver at low battery (#412) is [`auto`]'s rule; the battery's
//! readings come from the warnings' UPower follower ([`feed`]), which sees
//! any battery, not only one with a charge limit. So do the plug and
//! unplug sounds (#420), [`plug`]'s rule.
//!
//! Publishes the `power` part; `power.setProfile` and
//! `power.setChargeLimit` change it (docs/protocol.md).

pub mod auto;
pub mod dbus;
pub mod plug;
pub mod rpc;

#[cfg(test)]
mod tests;

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{mpsc, Mutex};

use self::auto::{Act, AutoSaver, Why};
use crate::attention::battery::{Power as Source, Reading};
use crate::state::StateHub;
use crate::store::Store;

/// The part's name.
pub const PART: &str = "power";

/// The profile the round button turns on and off.
pub const POWER_SAVER: &str = "power-saver";

/// power-profiles-daemon's state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profiles {
    /// The profile in use ("power-saver", "balanced", "performance").
    pub active: String,
    /// The profiles the machine offers, in the daemon's order.
    pub available: Vec<String>,
    /// Why performance runs slower than it could ("lap-detected",
    /// "high-operating-temperature"), or "".
    pub degraded: String,
    /// Apps holding a profile.
    pub holds: Vec<Hold>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    /// The app's id, as it gave it ("org.gnome.Settings", "steam").
    pub application: String,
    pub profile: String,
    pub reason: String,
}

/// The battery's charge limit, as UPower reports it, for a battery that
/// supports one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Charge {
    pub enabled: bool,
    /// The end threshold, in percent.
    pub end: u32,
    /// Where the power comes from, from the battery's state.
    pub power: Source,
}

/// What `power.setChargeLimit` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChargeMode {
    /// Limit the charge.
    On,
    /// Charge to 100%, for good.
    Off,
    /// Charge to 100% until the battery is next unplugged.
    Once,
}

type Reply<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

/// The daemons' setters (the system bus in the daemon, a fake in tests).
pub trait Backend: Send + Sync {
    fn set_profile(&self, profile: &str) -> Reply<'_>;
    fn enable_charge_limit(&self, on: bool) -> Reply<'_>;
}

/// The follower and the service share one bus handle, which knows the
/// battery's path once found.
impl<T: Backend> Backend for Arc<T> {
    fn set_profile(&self, profile: &str) -> Reply<'_> {
        (**self).set_profile(profile)
    }

    fn enable_charge_limit(&self, on: bool) -> Reply<'_> {
        (**self).enable_charge_limit(on)
    }
}

/// A one-time full charge in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Once {
    /// The battery has been plugged in since it was asked for: the next
    /// unplug ends it.
    plugged: bool,
}

/// The last thing power saver at low battery did, for the shell's pill.
#[derive(Debug, Clone, PartialEq)]
struct AutoEvent {
    /// Counts up from 1 for each event since strata-core started.
    seq: u64,
    /// Switched to power saver (else restored `profile`).
    on: bool,
    profile: String,
    why: Option<Why>,
    /// The charge then, rounded.
    percent: u8,
}

struct Inner {
    /// None without power-profiles-daemon.
    profiles: Option<Profiles>,
    /// The last profile other than power saver, for the round button to go
    /// back to.
    previous: Option<String>,
    /// None without a battery that supports a limit (or without UPower).
    charge: Option<Charge>,
    once: Option<Once>,
    auto: AutoSaver,
    /// The rule's state as last kept in the store.
    auto_saved: (Option<String>, bool),
    auto_event: Option<AutoEvent>,
    /// The last battery reading, for the event's percentage.
    percent: f64,
}

impl Inner {
    fn active(&self) -> Option<&str> {
        self.profiles.as_ref().map(|p| p.active.as_str())
    }

    fn offers(&self, profile: &str) -> bool {
        self.profiles
            .as_ref()
            .is_some_and(|p| p.available.iter().any(|a| a == profile))
    }

    fn to_json(&self) -> Value {
        json!({
            "profiles": self.profiles.as_ref().map(|p| json!({
                "active": p.active,
                "available": p.available,
                "degraded": p.degraded,
                "holds": p.holds.iter().map(|h| json!({
                    "application": h.application,
                    "profile": h.profile,
                    "reason": h.reason,
                })).collect::<Vec<_>>(),
                "previous": self.previous,
                "auto": self.auto.restore,
            })),
            "charge": self.charge.map(|c| json!({
                "enabled": c.enabled,
                "end": c.end,
                "once": self.once.is_some(),
            })),
            "autoSaver": self.auto_event.as_ref().map(|e| json!({
                "seq": e.seq,
                "event": if e.on { "on" } else { "restored" },
                "profile": e.profile,
                "reason": match e.why {
                    None => "low",
                    Some(Why::Plugged) => "plugged",
                    Some(Why::Recovered) => "recovered",
                },
                "percent": e.percent,
            })),
        })
    }
}

pub struct PowerService {
    hub: Arc<StateHub>,
    store: Store,
    backend: Box<dyn Backend>,
    inner: Mutex<Inner>,
    /// Bumped after each change strata asks UPower for, so a reading taken
    /// before it (and applied after, behind the lock) is known for stale.
    generation: AtomicU64,
    /// The same for the profile, which strata sets for the battery while a
    /// reading of the daemon may be on its way.
    profile_generation: AtomicU64,
}

impl PowerService {
    /// `power_saver` is the threshold for power saver at low battery (0:
    /// off).
    pub fn new(
        hub: Arc<StateHub>,
        store: Store,
        backend: Box<dyn Backend>,
        power_saver: u8,
    ) -> Arc<Self> {
        let (restore, armed) = load_auto(&store);
        let inner = Inner {
            profiles: None,
            previous: None,
            charge: None,
            once: load_once(&store),
            auto: AutoSaver::new(power_saver, restore.clone(), armed),
            auto_saved: (restore, armed),
            auto_event: None,
            percent: 0.0,
        };
        hub.set(PART, inner.to_json());
        Arc::new(Self {
            hub,
            store,
            backend,
            inner: Mutex::new(inner),
            generation: AtomicU64::new(0),
            profile_generation: AtomicU64::new(0),
        })
    }

    pub async fn get(&self) -> Value {
        self.inner.lock().await.to_json()
    }

    /// power-profiles-daemon's state changed (None: it went away), as read
    /// just now.
    #[cfg(test)]
    pub async fn set_profiles(&self, profiles: Option<Profiles>) {
        self.set_profiles_read(profiles, self.profile_generation())
            .await;
    }

    /// Where the profile changes strata asked for are: a reader takes it
    /// before reading the daemon and hands it to
    /// [`Self::set_profiles_read`].
    pub fn profile_generation(&self) -> u64 {
        self.profile_generation.load(Ordering::SeqCst)
    }

    /// The daemon as read when [`Self::profile_generation`] was `read_at`.
    /// A reading from before a change strata asked for may still show the
    /// profile before it: its `active` is not believed (the daemon's
    /// notice of the change brings a fresh one), so it is not taken for
    /// the user's pick.
    pub async fn set_profiles_read(&self, profiles: Option<Profiles>, read_at: u64) {
        let mut inner = self.inner.lock().await;
        let stale = read_at != self.profile_generation();
        let profiles = match (profiles, &inner.profiles) {
            (Some(p), Some(w)) if stale => Some(Profiles {
                active: w.active.clone(),
                ..p
            }),
            (p, _) => p,
        };
        if let Some(p) = &profiles {
            if p.active != POWER_SAVER && !p.active.is_empty() {
                inner.previous = Some(p.active.clone());
            }
        }
        if inner.profiles == profiles {
            return;
        }
        let returned = inner.profiles.is_none();
        let was = inner.active().map(str::to_owned);
        inner.profiles = profiles;
        if let Some(active) = inner.active().map(str::to_owned) {
            if returned || was.as_deref() != Some(&active) {
                let saver = inner.offers(POWER_SAVER);
                let act = inner.auto.profile(&active, returned, saver);
                self.act(&mut inner, act).await;
            }
        }
        self.publish(&inner);
    }

    /// A battery reading from UPower, for power saver at low battery.
    pub async fn set_battery(&self, reading: Reading) {
        let mut inner = self.inner.lock().await;
        if reading.power != Source::Unknown {
            inner.percent = reading.percent;
        }
        let saver = inner.offers(POWER_SAVER);
        let active = inner.active().map(str::to_owned);
        let act = inner.auto.reading(reading, active.as_deref(), saver);
        self.act(&mut inner, act).await;
        self.publish(&inner);
    }

    /// Does what the low-battery rule asks, and keeps its state.
    async fn act(&self, inner: &mut Inner, act: Option<Act>) {
        let again = act == Some(Act::Again);
        let (profile, why) = match act {
            None => (None, None),
            Some(Act::Switch | Act::Again) => (Some(POWER_SAVER.to_owned()), None),
            Some(Act::Restore(back, why)) if inner.offers(&back) => (Some(back), Some(why)),
            Some(Act::Restore(back, _)) => {
                tracing::info!("power profile {back} no longer offered: nothing restored");
                inner.auto.restored();
                (None, None)
            }
        };
        if let Some(profile) = profile {
            match self.backend.set_profile(&profile).await {
                Ok(()) => {
                    self.profile_generation.fetch_add(1, Ordering::SeqCst);
                    let percent = inner.percent.round().clamp(0.0, 100.0) as u8;
                    match why {
                        None => tracing::info!("battery at {percent}%: power saver"),
                        Some(why) => tracing::info!("power profile {profile} back ({why:?})"),
                    }
                    if let Some(p) = &mut inner.profiles {
                        p.active = profile.clone();
                    }
                    if why.is_some() {
                        inner.auto.restored();
                    }
                    let seq = inner.auto_event.as_ref().map_or(1, |e| e.seq + 1);
                    inner.auto_event = Some(AutoEvent {
                        seq,
                        on: why.is_none(),
                        profile,
                        why,
                        percent,
                    });
                }
                Err(err) => {
                    tracing::warn!("cannot set the power profile {profile} for the battery: {err}");
                    if again {
                        // Still held: the next reading tries again.
                        inner.auto.again_failed();
                    } else if why.is_none() {
                        // Not switched: nothing to restore, and the next
                        // reading tries again.
                        inner.auto.restore = None;
                        inner.auto.armed = true;
                    }
                    // A failed restore keeps `restore`: the next reading
                    // tries again.
                }
            }
        }
        let now = (inner.auto.restore.clone(), inner.auto.armed);
        if now != inner.auto_saved {
            self.save_auto(&now);
            inner.auto_saved = now;
        }
    }

    /// Where the changes strata asked UPower for are: a reader takes it
    /// before reading the battery and hands it to [`Self::set_charge_read`].
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// The battery's charge limit or state changed (None: no battery that
    /// supports a limit), as read just now.
    #[cfg(test)]
    pub async fn set_charge(&self, charge: Option<Charge>) {
        self.set_charge_read(charge, self.generation()).await;
    }

    /// The battery as read when [`Self::generation`] was `read_at`. A
    /// reading from before a change strata asked for may still show the
    /// limit as it was: its `enabled` is not believed, so it can neither
    /// undo the change nor end a full charge just asked for. UPower's
    /// notice of the change brings a fresh reading.
    pub async fn set_charge_read(&self, charge: Option<Charge>, read_at: u64) {
        let mut inner = self.inner.lock().await;
        let was = inner.charge;
        let stale = read_at != self.generation();
        let charge = match (charge, was) {
            (Some(c), Some(w)) if stale => Some(Charge {
                enabled: w.enabled,
                ..c
            }),
            _ => charge,
        };
        inner.charge = charge;
        if let (Some(c), Some(once)) = (charge, inner.once) {
            if c.enabled && !stale && was.is_none_or(|w| !w.enabled) {
                // Turned back on some other way (or never turned off): the
                // full charge is over.
                tracing::info!("charge limit on again: one full charge over");
                self.end_once(&mut inner);
            } else {
                match c.power {
                    Source::Plugged if !once.plugged => {
                        inner.once = Some(Once { plugged: true });
                        self.save_once(inner.once);
                    }
                    Source::Battery if once.plugged => match self
                        .backend
                        .enable_charge_limit(true)
                        .await
                    {
                        Ok(()) => {
                            tracing::info!("unplugged after a full charge: charge limit on again");
                            self.generation.fetch_add(1, Ordering::SeqCst);
                            self.end_once(&mut inner);
                            if let Some(c) = &mut inner.charge {
                                c.enabled = true;
                            }
                        }
                        // The next reading tries again.
                        Err(err) => tracing::warn!("cannot turn the charge limit back on: {err}"),
                    },
                    _ => {}
                }
            }
        }
        // The hub ignores an unchanged part (most readings are the
        // battery's charge, which is not in it).
        self.publish(&inner);
    }

    /// Switches to `profile`, one the daemon offers.
    pub async fn set_profile(&self, profile: &str) -> Result<Value, RpcError> {
        let mut inner = self.inner.lock().await;
        let Some(profiles) = &inner.profiles else {
            return Err(RpcError::internal("power-profiles-daemon is not running"));
        };
        if !profiles.available.iter().any(|p| p == profile) {
            return Err(RpcError::invalid_params(format!(
                "no profile `{profile}`: this machine offers {}",
                profiles.available.join(", ")
            )));
        }
        self.backend
            .set_profile(profile)
            .await
            .map_err(|e| RpcError::internal(format!("power-profiles-daemon refused: {e}")))?;
        tracing::info!("power profile: {profile}");
        self.profile_generation.fetch_add(1, Ordering::SeqCst);
        // The daemon's change notice follows; until then, show what was
        // asked for.
        if profile != POWER_SAVER {
            inner.previous = Some(profile.to_owned());
        }
        if let Some(p) = &mut inner.profiles {
            p.active = profile.to_owned();
        }
        // Picked by hand: it wins over power saver for the battery.
        let act = inner.auto.profile(profile, false, true);
        self.act(&mut inner, act).await;
        self.publish(&inner);
        Ok(inner.to_json())
    }

    /// Turns the charge limit on or off, or off until the next unplug.
    pub async fn set_charge_limit(&self, mode: ChargeMode) -> Result<Value, RpcError> {
        let mut inner = self.inner.lock().await;
        let Some(charge) = inner.charge else {
            return Err(RpcError::internal(
                "no battery with a charge limit (needs UPower 1.90 or later)",
            ));
        };
        let enable = mode == ChargeMode::On;
        self.backend
            .enable_charge_limit(enable)
            .await
            .map_err(|e| RpcError::internal(format!("UPower refused: {e}")))?;
        // After the call, not before: a reading taken once it is bumped
        // comes after UPower made the change.
        self.generation.fetch_add(1, Ordering::SeqCst);
        tracing::info!("charge limit: {mode:?}");
        inner.once = (mode == ChargeMode::Once).then_some(Once {
            plugged: charge.power == Source::Plugged,
        });
        self.save_once(inner.once);
        if let Some(c) = &mut inner.charge {
            c.enabled = enable;
        }
        self.publish(&inner);
        Ok(inner.to_json())
    }

    fn end_once(&self, inner: &mut Inner) {
        inner.once = None;
        self.save_once(None);
    }

    fn save_once(&self, once: Option<Once>) {
        let conn = self.store.conn();
        let saved = match once {
            None => conn.execute("DELETE FROM power_charge_once", []),
            Some(o) => conn.execute(
                "INSERT OR REPLACE INTO power_charge_once (id, plugged) VALUES (1, ?1)",
                [o.plugged],
            ),
        };
        if let Err(err) = saved {
            tracing::warn!("cannot save the one full charge: {err}");
        }
    }

    fn save_auto(&self, (restore, armed): &(Option<String>, bool)) {
        let saved = self.store.conn().execute(
            "INSERT OR REPLACE INTO power_auto_saver (id, restore, armed) VALUES (1, ?1, ?2)",
            rusqlite::params![restore, armed],
        );
        if let Err(err) = saved {
            tracing::warn!("cannot save power saver for the battery: {err}");
        }
    }

    fn publish(&self, inner: &Inner) {
        self.hub.set(PART, inner.to_json());
    }
}

fn load_once(store: &Store) -> Option<Once> {
    store
        .conn()
        .query_row(
            "SELECT plugged FROM power_charge_once WHERE id = 1",
            [],
            |row| row.get::<_, bool>(0),
        )
        .ok()
        .map(|plugged| Once { plugged })
}

/// What power saver at low battery kept: the profile to restore, and
/// whether it may switch. Armed when nothing was kept.
fn load_auto(store: &Store) -> (Option<String>, bool) {
    store
        .conn()
        .query_row(
            "SELECT restore, armed FROM power_auto_saver WHERE id = 1",
            [],
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, bool>(1)?)),
        )
        .unwrap_or((None, true))
}

/// Passes the battery's readings on to the warnings (`warnings`) and to
/// power saver at low battery, and plays the plug and unplug sounds
/// (`plug`'s rule, through `feedback`), until they end. `plug` is shared
/// with the sleep watch, which calls [`plug::Plug::sleeping`].
pub async fn feed(
    mut readings: mpsc::Receiver<Reading>,
    warnings: mpsc::Sender<Reading>,
    power: Arc<PowerService>,
    plug: Arc<std::sync::Mutex<plug::Plug>>,
    feedback: impl Fn(crate::notifications::sound::Event) + Send,
) {
    // The power service takes its readings in a task of its own, in order:
    // a slow profile change (the daemon hung, the service's lock held) must
    // not hold back a critical warning. Readings are few and small.
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(reading) = rx.recv().await {
            power.set_battery(reading).await;
        }
    });
    while let Some(reading) = readings.recv().await {
        let event = plug
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reading(reading.power, tokio::time::Instant::now());
        if let Some(event) = event {
            feedback(event);
        }
        let _ = tx.send(reading);
        if warnings.send(reading).await.is_err() {
            return;
        }
    }
}
