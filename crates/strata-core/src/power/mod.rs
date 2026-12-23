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
//! Publishes the `power` part; `power.setProfile` and
//! `power.setChargeLimit` change it (docs/protocol.md).

pub mod dbus;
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
use tokio::sync::Mutex;

use crate::attention::battery::Power as Source;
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

#[derive(Default)]
struct Inner {
    /// None without power-profiles-daemon.
    profiles: Option<Profiles>,
    /// The last profile other than power saver, for the round button to go
    /// back to.
    previous: Option<String>,
    /// None without a battery that supports a limit (or without UPower).
    charge: Option<Charge>,
    once: Option<Once>,
}

impl Inner {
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
            })),
            "charge": self.charge.map(|c| json!({
                "enabled": c.enabled,
                "end": c.end,
                "once": self.once.is_some(),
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
}

impl PowerService {
    pub fn new(hub: Arc<StateHub>, store: Store, backend: Box<dyn Backend>) -> Arc<Self> {
        let inner = Inner {
            once: load_once(&store),
            ..Inner::default()
        };
        hub.set(PART, inner.to_json());
        Arc::new(Self {
            hub,
            store,
            backend,
            inner: Mutex::new(inner),
            generation: AtomicU64::new(0),
        })
    }

    pub async fn get(&self) -> Value {
        self.inner.lock().await.to_json()
    }

    /// power-profiles-daemon's state changed (None: it went away).
    pub async fn set_profiles(&self, profiles: Option<Profiles>) {
        let mut inner = self.inner.lock().await;
        if let Some(p) = &profiles {
            if p.active != POWER_SAVER && !p.active.is_empty() {
                inner.previous = Some(p.active.clone());
            }
        }
        if inner.profiles == profiles {
            return;
        }
        inner.profiles = profiles;
        self.publish(&inner);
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
        // The daemon's change notice follows; until then, show what was
        // asked for.
        if profile != POWER_SAVER {
            inner.previous = Some(profile.to_owned());
        }
        if let Some(p) = &mut inner.profiles {
            p.active = profile.to_owned();
        }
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
