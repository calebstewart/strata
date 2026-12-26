//! Joining a Wi-Fi network that is not saved (#432), for the palette's
//! "Join Wi-Fi network…" and the shade's list.
//!
//! `wifi.join` makes the profile from what the access point advertises,
//! without a password, and asks NetworkManager to add it in memory only
//! and bring it up. NetworkManager asks its secret agents for the password
//! (strata's is crate::secrets, which asks in the palette), and again after
//! a wrong one. Once the connection is up, the profile is written to disk;
//! if it fails or the password is cancelled, it is deleted, so a failed
//! join leaves nothing saved.
//!
//! **The profile** is this user's (`connection.permissions`), which needs
//! only NetworkManager's `settings.modify.own`, allowed for the active
//! session; the password is NetworkManager's to store (`psk-flags` 0, in
//! its root-only profile), so the network autoconnects with no agent.
//!
//! A saved network of the same name is brought up instead. Enterprise
//! (802.1x) networks are refused: setting one up needs more than a
//! password. Publishes the `wifi` part: the join under way and why the
//! last attempt on each network failed.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use strata_ipc::RpcError;

use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "wifi";

/// The longest SSID 802.11 allows, in bytes.
const MAX_SSID: usize = 32;

/// What an access point's flags say it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    Wep,
    /// WPA or WPA2 personal (and WPA3 transition).
    Psk,
    /// WPA3 personal only.
    Sae,
    /// Enhanced open: encrypted, no password.
    Owe,
    /// 802.1x.
    Enterprise,
}

// NetworkManager's NM80211ApFlags and NM80211ApSecurityFlags.
const AP_PRIVACY: u32 = 0x1;
const KEY_MGMT_PSK: u32 = 0x100;
const KEY_MGMT_802_1X: u32 = 0x200;
const KEY_MGMT_SAE: u32 = 0x400;
const KEY_MGMT_OWE: u32 = 0x800;
const KEY_MGMT_OWE_TM: u32 = 0x1000;
const KEY_MGMT_EAP_SUITE_B_192: u32 = 0x2000;

impl Security {
    /// From an access point's `Flags`, `WpaFlags` and `RsnFlags`.
    pub fn from_ap(flags: u32, wpa: u32, rsn: u32) -> Self {
        let both = wpa | rsn;
        if both & (KEY_MGMT_802_1X | KEY_MGMT_EAP_SUITE_B_192) != 0 {
            Self::Enterprise
        } else if both & KEY_MGMT_PSK != 0 {
            Self::Psk
        } else if both & KEY_MGMT_SAE != 0 {
            Self::Sae
        } else if both & (KEY_MGMT_OWE | KEY_MGMT_OWE_TM) != 0 {
            Self::Owe
        } else if flags & AP_PRIVACY != 0 {
            Self::Wep
        } else {
            Self::Open
        }
    }

    /// `802-11-wireless-security.key-mgmt`, or None for an open network.
    pub fn key_mgmt(self) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::Wep => Some("none"),
            Self::Psk => Some("wpa-psk"),
            Self::Sae => Some("sae"),
            Self::Owe => Some("owe"),
            Self::Enterprise => Some("wpa-eap"),
        }
    }
}

/// The profile `wifi.join` adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub ssid: String,
    pub security: Security,
    pub hidden: bool,
    /// The login name the profile is kept to.
    pub user: String,
}

/// An access point with the network's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    pub path: String,
    pub security: Security,
}

/// What NetworkManager has for a network's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The Wi-Fi device's object.
    pub device: String,
    /// The strongest access point with the name, if one is in range.
    pub access_point: Option<AccessPoint>,
    /// A saved profile for the name, if there is one.
    pub saved: Option<String>,
}

/// How an activation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Up,
    /// NetworkManager's `NMActiveConnectionStateReason`.
    Failed(u32),
}

pub type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// NetworkManager's calls (the system bus in the daemon, a fake in tests).
pub trait Backend: Send + Sync {
    fn find(&self, ssid: &str) -> Reply<'_, Found>;
    /// Adds `profile` in memory and brings it up: (settings object, active
    /// connection).
    fn add_and_activate(
        &self,
        profile: &Profile,
        device: &str,
        access_point: Option<&str>,
    ) -> Reply<'_, (String, String)>;
    /// Brings up the saved profile at `path` on `device`: the active
    /// connection.
    fn activate(&self, path: &str, device: &str) -> Reply<'_, String>;
    /// Waits for the active connection at `path` to come up or end.
    fn wait(&self, active: &str) -> Reply<'_, End>;
    /// Writes the in-memory profile at `path` to disk.
    fn save(&self, path: &str) -> Reply<'_, ()>;
    fn delete(&self, path: &str) -> Reply<'_, ()>;
}

/// Why an activation that ended failed, for people.
pub fn end_text(reason: u32) -> &'static str {
    match reason {
        // NO_SECRETS: no agent gave a password, or the user cancelled it.
        9 => "no password given",
        6 => "no answer",
        10 => "login failed",
        _ => "couldn't connect",
    }
}

#[derive(Default)]
struct Inner {
    /// The network being joined, or None.
    joining: Option<String>,
    /// Why the last attempt on each network failed, by name.
    errors: BTreeMap<String, String>,
    /// Joins started so far: `wifi.join` returns its join's, so a client
    /// can tell this join's end from an older one's.
    attempt: u64,
}

impl Inner {
    fn to_json(&self) -> Value {
        json!({
            "joining": self.joining.clone().unwrap_or_default(),
            "errors": self.errors,
            "attempt": self.attempt,
        })
    }
}

pub struct WifiService {
    hub: Arc<StateHub>,
    backend: Box<dyn Backend>,
    user: String,
    inner: Mutex<Inner>,
}

impl WifiService {
    pub fn new(hub: Arc<StateHub>, backend: Box<dyn Backend>, user: String) -> Arc<Self> {
        let inner = Inner::default();
        hub.set(PART, inner.to_json());
        Arc::new(Self {
            hub,
            backend,
            user,
            inner: Mutex::new(inner),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        self.hub.set(PART, inner.to_json());
    }

    /// Starts joining `ssid`; the join goes on after the call returns, in
    /// the part. One join at a time.
    pub fn join(self: &Arc<Self>, ssid: &str, hidden: bool) -> Result<Value, RpcError> {
        if ssid.is_empty() || ssid.len() > MAX_SSID {
            return Err(RpcError::invalid_params(format!(
                "a network's name is 1 to {MAX_SSID} bytes"
            )));
        }
        let attempt = {
            let mut inner = self.lock();
            if let Some(other) = &inner.joining {
                return Err(RpcError::internal(format!("already joining {other}")));
            }
            inner.attempt += 1;
            inner.joining = Some(ssid.to_owned());
            inner.errors.remove(ssid);
            self.publish(&inner);
            inner.attempt
        };
        let service = self.clone();
        let ssid = ssid.to_owned();
        tokio::spawn(async move {
            let result = service.run(&ssid, hidden).await;
            let mut inner = service.lock();
            inner.joining = None;
            match result {
                Ok(()) => tracing::info!("wifi: joined {ssid:?}"),
                Err(why) => {
                    tracing::info!("wifi: joining {ssid:?} failed: {why}");
                    inner.errors.insert(ssid, why);
                }
            }
            service.publish(&inner);
        });
        Ok(json!({ "joining": true, "attempt": attempt }))
    }

    async fn run(&self, ssid: &str, hidden: bool) -> Result<(), String> {
        let found = self.backend.find(ssid).await?;
        if let Some(saved) = &found.saved {
            let active = self.backend.activate(saved, &found.device).await?;
            return match self.backend.wait(&active).await? {
                End::Up => Ok(()),
                End::Failed(reason) => Err(end_text(reason).into()),
            };
        }
        let security = match (&found.access_point, hidden) {
            (Some(ap), _) => ap.security,
            // A hidden network that does not answer a scan: WPA personal,
            // by far the most common.
            (None, true) => Security::Psk,
            (None, false) => return Err("not in range".into()),
        };
        if security == Security::Enterprise {
            return Err("an enterprise network: set it up with nmcli".into());
        }
        let profile = Profile {
            ssid: ssid.to_owned(),
            security,
            hidden,
            user: self.user.clone(),
        };
        let ap = found.access_point.as_ref().map(|a| a.path.as_str());
        let (path, active) = self
            .backend
            .add_and_activate(&profile, &found.device, ap)
            .await?;
        let end = match self.backend.wait(&active).await {
            Ok(end) => end,
            Err(why) => {
                self.forget(&path).await;
                return Err(why);
            }
        };
        match end {
            End::Up => {
                if let Err(err) = self.backend.save(&path).await {
                    // Up, but only until NetworkManager restarts.
                    tracing::warn!("wifi: cannot save {ssid:?}: {err}");
                }
                Ok(())
            }
            End::Failed(reason) => {
                self.forget(&path).await;
                Err(end_text(reason).into())
            }
        }
    }

    async fn forget(&self, path: &str) {
        if let Err(err) = self.backend.delete(path).await {
            tracing::warn!("wifi: cannot delete the profile {path}: {err}");
        }
    }
}
