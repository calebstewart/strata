//! `org.freedesktop.impl.portal.Settings` (#287): apps follow strata's
//! palette through the `org.freedesktop.appearance` namespace.
//!
//! The values are theme.json's `appearance` block, which the home-manager
//! module writes from the palette and `programs.strata.ui` (nix/theme.nix
//! `mkThemeJson`): the colour scheme (light when the background is brighter
//! than the text), the accent role, the contrast and whether motion is
//! reduced. Only that block is read; the rest of the file is the shell's.
//!
//! strata answers for `org.freedesktop.appearance` alone. The routing lists
//! gtk after strata for Settings, and the frontend merges every listed
//! backend's answers with earlier ones winning per key, so strata's
//! appearance overrides gtk's (read from dconf) while GTK's `org.gnome.*`
//! keys still come from gtk. `Read` of anything else is `NotFound`, which
//! sends the frontend on to gtk.
//!
//! **Changes.** strata-core reads the file when it starts, and again on
//! `theme.reload`, which the home-manager switch calls once the new file is
//! linked. A reload emits `SettingChanged` for each key whose value changed,
//! so apps already open switch without restarting. Without a readable file
//! strata serves nothing and gtk's values stand.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Deserialize;
use serde_json::{json, Value as Json};
use strata_ipc::RpcError;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::PATH;
use crate::rpc::Registry;

/// The one namespace strata serves.
pub const APPEARANCE: &str = "org.freedesktop.appearance";

/// What strata tells apps, in `org.freedesktop.appearance`'s terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Appearance {
    /// 1: prefer dark, 2: prefer light. Never 0 (no preference): a palette
    /// is always one or the other.
    pub color_scheme: u32,
    /// sRGB, each channel in [0, 1].
    pub accent: (f64, f64, f64),
    /// 0: normal, 1: higher.
    pub contrast: u32,
    /// 0: no preference, 1: reduced.
    pub reduced_motion: u32,
}

/// theme.json's `appearance` block.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AppearanceFile {
    color_scheme: Scheme,
    accent: String,
    contrast: Contrast,
    reduced_motion: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scheme {
    Dark,
    Light,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Contrast {
    Normal,
    High,
}

/// theme.json: only `appearance` is strata-core's.
#[derive(Deserialize)]
struct ThemeFile {
    appearance: AppearanceFile,
}

impl Appearance {
    /// Parses theme.json's text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: ThemeFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let a = file.appearance;
        Ok(Self {
            color_scheme: match a.color_scheme {
                Scheme::Dark => 1,
                Scheme::Light => 2,
            },
            accent: rgb(&a.accent)
                .ok_or_else(|| format!("accent {:?} is not #rrggbb", a.accent))?,
            contrast: match a.contrast {
                Contrast::Normal => 0,
                Contrast::High => 1,
            },
            reduced_motion: u32::from(a.reduced_motion),
        })
    }

    /// Reads and parses theme.json.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Every key, in the spec's order.
    pub fn values(&self) -> Vec<(&'static str, OwnedValue)> {
        let (r, g, b) = self.accent;
        vec![
            ("color-scheme", OwnedValue::from(self.color_scheme)),
            ("accent-color", owned(Value::from((r, g, b)))),
            ("contrast", OwnedValue::from(self.contrast)),
            ("reduced-motion", OwnedValue::from(self.reduced_motion)),
        ]
    }

    fn value(&self, key: &str) -> Option<OwnedValue> {
        self.values()
            .into_iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v)
    }
}

fn owned(value: Value<'_>) -> OwnedValue {
    // Only a value holding a file descriptor can fail to convert.
    OwnedValue::try_from(value).expect("a value without fds converts")
}

/// `#rrggbb` as sRGB channels in [0, 1].
fn rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |i: usize| {
        u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)
            .ok()
            .map(|c| f64::from(c) / 255.0)
    };
    Some((channel(0)?, channel(1)?, channel(2)?))
}

/// Whether `namespace` is asked for, as the frontend matches it: an empty
/// list or an empty pattern matches everything, a pattern ending in `*`
/// matches by prefix (`org.freedesktop.*`), anything else exactly.
pub fn matches(namespace: &str, patterns: &[String]) -> bool {
    patterns.is_empty()
        || patterns.iter().any(|p| match p.strip_suffix('*') {
            _ if p.is_empty() => true,
            Some(prefix) => namespace.starts_with(prefix),
            None => namespace == p,
        })
}

/// The values served, and where they come from. Shared by the D-Bus
/// interface and `theme.reload`.
pub struct Settings {
    path: PathBuf,
    current: Mutex<Option<Appearance>>,
    /// Set once the backend owns its name: signals go out on it.
    connection: OnceLock<Connection>,
    /// Held through a whole reload (read, swap, signals), so reloads run
    /// one at a time: a slower one that read an older file can't finish
    /// last and leave apps on stale values.
    reloading: tokio::sync::Mutex<()>,
    /// Counts the reloads that read the file, for what else reads theme.json
    /// (the project hues of Projects1, [`crate::project::bus`]).
    reloads: tokio::sync::watch::Sender<u64>,
}

impl Settings {
    /// Reads `path` now. An unreadable file is logged and serves nothing
    /// until a reload reads one.
    pub fn new(path: PathBuf) -> Arc<Self> {
        let current = match Appearance::load(&path) {
            Ok(a) => Some(a),
            Err(err) => {
                tracing::warn!("portal settings: {err}; serving no appearance");
                None
            }
        };
        Arc::new(Self {
            path,
            current: Mutex::new(current),
            connection: OnceLock::new(),
            reloading: tokio::sync::Mutex::new(()),
            reloads: tokio::sync::watch::Sender::new(0),
        })
    }

    pub fn current(&self) -> Option<Appearance> {
        *self.current.lock().unwrap()
    }

    /// Changes after each reload that read theme.json.
    pub fn reloads(&self) -> tokio::sync::watch::Receiver<u64> {
        self.reloads.subscribe()
    }

    /// The connection `SettingChanged` goes out on.
    pub fn attach(&self, connection: Connection) {
        let _ = self.connection.set(connection);
    }

    /// Reads the file again and emits `SettingChanged` for each key that
    /// changed. Returns the keys. A file that cannot be read leaves the
    /// values as they were.
    pub async fn reload(&self) -> Result<Vec<&'static str>, String> {
        let _one_at_a_time = self.reloading.lock().await;
        let path = self.path.clone();
        let next = tokio::task::spawn_blocking(move || Appearance::load(&path))
            .await
            .map_err(|e| e.to_string())??;
        let previous = self.current.lock().unwrap().replace(next);
        self.reloads.send_modify(|n| *n = n.wrapping_add(1));
        let before: HashMap<_, _> = previous
            .map(|a| a.values())
            .unwrap_or_default()
            .into_iter()
            .collect();
        let changed: Vec<_> = next
            .values()
            .into_iter()
            .filter(|(key, value)| before.get(key) != Some(value))
            .collect();
        if let Some(connection) = self.connection.get() {
            let emitter = SignalEmitter::new(connection, PATH).map_err(|e| e.to_string())?;
            for (key, value) in &changed {
                if let Err(err) = Interface::setting_changed(
                    &emitter,
                    APPEARANCE,
                    key,
                    Value::from(value.clone()),
                )
                .await
                {
                    tracing::warn!("portal settings: cannot signal {key}: {err}");
                }
            }
        }
        let keys: Vec<_> = changed.into_iter().map(|(key, _)| key).collect();
        if !keys.is_empty() {
            tracing::info!("portal settings: {} changed", keys.join(", "));
        }
        Ok(keys)
    }
}

/// The error the frontend expects for a key no backend has, which sends it
/// on to the next backend.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.portal.Error")]
pub enum PortalError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotFound(String),
}

/// The D-Bus object, served at [`PATH`].
pub struct Interface(pub Arc<Settings>);

#[zbus::interface(name = "org.freedesktop.impl.portal.Settings")]
impl Interface {
    async fn read_all(
        &self,
        namespaces: Vec<String>,
    ) -> HashMap<String, HashMap<String, OwnedValue>> {
        let mut all = HashMap::new();
        if let Some(a) = self.0.current() {
            if matches(APPEARANCE, &namespaces) {
                all.insert(
                    APPEARANCE.to_owned(),
                    a.values()
                        .into_iter()
                        .map(|(k, v)| (k.to_owned(), v))
                        .collect(),
                );
            }
        }
        all
    }

    async fn read(&self, namespace: &str, key: &str) -> Result<OwnedValue, PortalError> {
        self.0
            .current()
            .filter(|_| namespace == APPEARANCE)
            .and_then(|a| a.value(key))
            .ok_or_else(|| PortalError::NotFound(format!("{namespace} {key} is not strata's")))
    }

    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Value<'_>,
    ) -> zbus::Result<()>;

    /// The backend interface has had one version. Lower case, as the
    /// spec names it (zbus would capitalise it).
    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

/// `theme.reload`: read theme.json again and tell apps what changed.
pub fn register(registry: &mut Registry, settings: Arc<Settings>) {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct NoParams {}

    registry.register("theme.reload", move |_: NoParams| {
        let settings = settings.clone();
        async move {
            let changed = settings.reload().await.map_err(RpcError::internal)?;
            Ok::<Json, RpcError>(json!({ "changed": changed }))
        }
    });
}
