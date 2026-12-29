//! `org.freedesktop.impl.portal.Notification` (#295), version 2: the
//! attention router's second intake, beside `org.freedesktop.Notifications`
//! ([`crate::notifications::dbus`]).
//!
//! Before this, the portal went to gtk, which forwarded each notification to
//! the fdo server at version 1. That lost v2 (categories, button purposes,
//! markup bodies, display hints, icons by file descriptor) and turned the
//! app id into a `desktop-entry` hint.
//!
//! **The app.** The frontend passes the app id: a Flatpak's, or for a host
//! app the one it reads off the systemd scope. The router's `app` is the
//! desktop entry's `Name` ([`super::inhibit::names`]), so the centre groups
//! these where gtk's forwarding put them, and `desktop_entry` is the id, which
//! app rules match too. An app with no id is "An app".
//!
//! **Ids.** The app's id for a notification is its own string; the router's
//! is a `u32`. [`Intake`] keeps `(app id, id) → router id` while the
//! notification is open. `AddNotification` with an id still open replaces it.
//! Without `show-as-new` that is a quiet update ([`Incoming::quiet_update`]).
//! `RemoveNotification` withdraws it.
//!
//! **Mapping** (docs/design.md, Portals):
//!
//! | v2                                        | router                          |
//! |-------------------------------------------|---------------------------------|
//! | `markup-body`, else `body`                | body (markup only for the first)|
//! | priority low / normal / high / urgent     | low / normal / normal through focus mode / critical |
//! | `icon` themed                             | `app_icon`                      |
//! | `icon` file descriptor or bytes, PNG/JPEG | image (a PNG `data:` URL)       |
//! | `default-action`                          | `default`                       |
//! | `buttons`                                 | `b0`, `b1`, …                   |
//! | purpose `im.reply-with-text`              | the inline reply                |
//! | category `call.incoming`, `alarm.ringing` | sticky                          |
//! | category `call.ongoing`                   | resident, never a toast         |
//! | hint `transient` / `tray` / `persistent`  | transient / tray / resident     |
//! | `sound` `default` / `silent` / fd         | [`router::sound::Hint`]          |
//!
//! `sound`: `default`, `silent` or a file descriptor
//! ([`router::sound`]). `system.custom-alert` buttons are never
//! invoked: strata does not run an app's action unasked. The lock screen
//! shows only a count, so the lock-screen hints need nothing.
//!
//! **Actions** go back the way xdg-desktop-portal-gtk sends them, because
//! GLib's portal client never listens to `ActionInvoked`. An `app.` action
//! is `org.freedesktop.Application.ActivateAction` on the app's bus name (its
//! id). Any other is `Activate` there, then `ActionInvoked` to the frontend,
//! with `[target?, platform-data, response?]`. An app whose id is no bus
//! name (a host app's one-word id, `firefox`) only gets `ActionInvoked`. A reply's text is the
//! response, after the target. `platform-data` carries an XDG activation
//! token for the app's id ([`router::activation`]) as `activation-token`,
//! and as `desktop-startup-id` for GTK 3, so the app's window can come
//! forward. With no token to be had it is empty.
//!
//! **Only the frontend may call.** Any session client could otherwise name
//! another app's id, and a click would then activate that app's action. A
//! call is refused unless its sender owns `org.freedesktop.portal.Desktop`.

use std::collections::HashMap;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::mpsc;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use crate::notifications::activation::Tokens;
use crate::notifications::{self as router, Action, Incoming, Outcome, Reply, Timeout, Urgency};

/// The interface version served.
pub const VERSION: u32 = 2;
/// The frontend's bus name: only its owner may call.
pub const FRONTEND: &str = "org.freedesktop.portal.Desktop";
/// The categories strata does something with (`SupportedOptions`).
pub const CATEGORIES: [&str; 4] = [
    "im.received",
    "alarm.ringing",
    "call.incoming",
    "call.ongoing",
];
/// The button purposes strata understands: a button with one of these may
/// leave its label off.
pub const PURPOSES: [&str; 4] = [
    "im.reply-with-text",
    "call.accept",
    "call.decline",
    "call.hang-up",
];
/// The most of an icon's file read.
const ICON_MAX: u64 = 4 * 1024 * 1024;
/// How long an activation call to the app may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Which [`APP_ID_MAX`] and [`ID_MAX`] bound: a key strata holds.
const APP_ID_MAX: usize = 255;
const ID_MAX: usize = 1024;

/// What the app asked to happen for an action.
#[derive(Debug)]
pub struct Act {
    /// The action's name (`app.open`, or one the app handles itself).
    pub name: String,
    pub target: Option<OwnedValue>,
}

impl PartialEq for Act {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.target == other.target
    }
}

/// A notification as the router takes it, with what its actions do.
#[derive(Debug)]
pub struct Parsed {
    pub incoming: Incoming,
    /// The click.
    pub default: Option<Act>,
    /// `b<n>`.
    pub buttons: Vec<Act>,
    /// The `im.reply-with-text` button's.
    pub reply: Option<Act>,
    /// Replace without `show-as-new`.
    pub quiet: bool,
}

type Key = (String, String);

struct Entry {
    router_id: u32,
    default: Option<Act>,
    buttons: Vec<Act>,
    reply: Option<Act>,
}

#[derive(Default)]
struct Map {
    by_key: HashMap<Key, Entry>,
    by_router: HashMap<u32, Key>,
}

/// The intake: the notifications open from the portal, and the router.
pub struct Intake {
    router: Arc<router::Notifications>,
    map: Mutex<Map>,
    sink: router::Sink,
    outcomes: Mutex<Option<mpsc::UnboundedReceiver<(u32, Outcome)>>>,
    /// Finds an app's name from its id.
    names: fn(&str) -> String,
    /// Activation tokens for the apps a click goes to.
    tokens: Option<Tokens>,
}

/// What happened, for the app: [`Intake::outcome`]'s answer.
#[derive(Debug, PartialEq)]
pub struct Activation {
    pub app_id: String,
    pub id: String,
    pub act: Act,
    /// A reply's text.
    pub response: Option<String>,
}

impl Intake {
    pub fn new(
        router: Arc<router::Notifications>,
        names: fn(&str) -> String,
        tokens: Option<Tokens>,
    ) -> Arc<Self> {
        let (sink, outcomes) = mpsc::unbounded_channel();
        Arc::new(Self {
            router,
            map: Mutex::new(Map::default()),
            sink,
            outcomes: Mutex::new(Some(outcomes)),
            names,
            tokens,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Map> {
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Routes an app's notification; returns its router id.
    pub fn add(
        &self,
        app_id: &str,
        id: &str,
        notification: &HashMap<String, OwnedValue>,
    ) -> Result<u32, String> {
        if app_id.len() > APP_ID_MAX || id.len() > ID_MAX {
            return Err("app id or notification id too long".into());
        }
        let Parsed {
            mut incoming,
            default,
            buttons,
            reply,
            quiet,
        } = parse(notification);
        incoming.app = (self.names)(app_id);
        incoming.desktop_entry = (!app_id.is_empty()).then(|| app_id.to_owned());
        let key = (app_id.to_owned(), id.to_owned());
        // Held across the router's call, so that an outcome for this id
        // (a transient one closes at once) finds its entry.
        let mut map = self.lock();
        let open = map
            .by_key
            .get(&key)
            .map(|e| e.router_id)
            .filter(|&r| self.router.is_open(r));
        incoming.replaces = open;
        incoming.quiet_update = quiet && open.is_some();
        let router_id = self
            .router
            .notify(incoming, Some(self.sink.clone()))
            .map_err(|e| e.message)?;
        if let Some(old) = map.by_key.get(&key).map(|e| e.router_id) {
            if old != router_id {
                map.by_router.remove(&old);
            }
        }
        map.by_router.insert(router_id, key.clone());
        map.by_key.insert(
            key,
            Entry {
                router_id,
                default,
                buttons,
                reply,
            },
        );
        Ok(router_id)
    }

    /// The app withdrew a notification. Unknown ids are ignored.
    pub fn remove(&self, app_id: &str, id: &str) {
        let router_id = self
            .lock()
            .by_key
            .get(&(app_id.to_owned(), id.to_owned()))
            .map(|e| e.router_id);
        if let Some(router_id) = router_id {
            self.router.withdraw(router_id);
        }
    }

    /// Takes the router's outcomes; only the first call gets them.
    pub fn outcomes(&self) -> Option<mpsc::UnboundedReceiver<(u32, Outcome)>> {
        self.outcomes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// What a router outcome means for the app, if anything. A close
    /// forgets the notification.
    pub fn outcome(&self, router_id: u32, outcome: Outcome) -> Option<Activation> {
        let mut map = self.lock();
        let key = map.by_router.get(&router_id)?.clone();
        if let Outcome::Closed(_) = outcome {
            map.by_router.remove(&router_id);
            if map
                .by_key
                .get(&key)
                .is_some_and(|e| e.router_id == router_id)
            {
                map.by_key.remove(&key);
            }
            return None;
        }
        let entry = map.by_key.get(&key)?;
        let (act, response) = match outcome {
            Outcome::Action(k) if k == "default" => (entry.default.as_ref()?, None),
            Outcome::Action(k) => {
                let n: usize = k.strip_prefix('b')?.parse().ok()?;
                (entry.buttons.get(n)?, None)
            }
            Outcome::Replied(text) => (entry.reply.as_ref()?, Some(text)),
            Outcome::Closed(_) => return None,
        };
        Some(Activation {
            app_id: key.0,
            id: key.1,
            act: Act {
                name: act.name.clone(),
                target: act.target.as_ref().and_then(|t| t.try_clone().ok()),
            },
            response,
        })
    }

    /// How many notifications are open from the portal (for tests).
    #[cfg(test)]
    pub fn open(&self) -> usize {
        self.lock().by_key.len()
    }
}

fn string(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    match map.get(key).map(|v| &**v) {
        Some(Value::Str(s)) => Some(s.to_string()),
        _ => None,
    }
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::Array(a) => a
            .iter()
            .filter_map(|v| match v {
                Value::Str(s) => Some(s.to_string()),
                _ => None,
            })
            .collect(),
        Value::Value(inner) => strings(inner),
        _ => Vec::new(),
    }
}

fn owned(value: &OwnedValue) -> Option<OwnedValue> {
    value.try_clone().ok()
}

/// The `icon` value: a themed name, or an image.
fn icon(value: &Value) -> (Option<String>, Option<String>) {
    match value {
        // Historical: one themed name as a plain string.
        Value::Str(s) => (router::image::icon_name(s), None),
        Value::Value(inner) => icon(inner),
        Value::Structure(s) => {
            let fields = s.fields();
            let (Some(Value::Str(kind)), Some(data)) = (fields.first(), fields.get(1)) else {
                return (None, None);
            };
            let data = match data {
                Value::Value(inner) => &**inner,
                other => other,
            };
            match kind.as_str() {
                "themed" => (
                    strings(data)
                        .iter()
                        .find_map(|n| router::image::icon_name(n)),
                    None,
                ),
                "bytes" => {
                    let bytes: Option<Vec<u8>> = match data {
                        Value::Array(a) if (a.len() as u64) <= ICON_MAX => a
                            .iter()
                            .map(|v| match v {
                                Value::U8(b) => Some(*b),
                                _ => None,
                            })
                            .collect(),
                        _ => None,
                    };
                    (
                        None,
                        bytes.and_then(|b| router::image::encoded_data_url(&b)),
                    )
                }
                "file-descriptor" => match data {
                    Value::Fd(fd) => (
                        None,
                        read_fd(fd).and_then(|b| router::image::encoded_data_url(&b)),
                    ),
                    _ => (None, None),
                },
                _ => (None, None),
            }
        }
        _ => (None, None),
    }
}

/// The `sound` value: `"default"`, `"silent"`, or `("file-descriptor", h)`
/// (checked and kept, see [`router::sound::checked_fd`]). Anything else,
/// like a missing one, leaves it to strata.
fn sound(value: &Value) -> router::sound::Hint {
    use router::sound::Hint;
    match value {
        Value::Value(inner) => sound(inner),
        Value::Str(s) if s.as_str() == "default" => Hint::Default,
        Value::Str(s) if s.as_str() == "silent" => Hint::Silent,
        Value::Structure(st) => match st.fields() {
            [Value::Str(kind), data] if kind.as_str() == "file-descriptor" => {
                let data = match data {
                    Value::Value(inner) => &**inner,
                    other => other,
                };
                match data {
                    Value::Fd(fd) => router::sound::checked_fd(fd)
                        .map(Hint::Fd)
                        .unwrap_or(Hint::Default),
                    _ => Hint::Unset,
                }
            }
            _ => Hint::Unset,
        },
        _ => Hint::Unset,
    }
}

/// An icon's file, from its start, if it is no bigger than [`ICON_MAX`].
fn read_fd(fd: &impl AsFd) -> Option<Vec<u8>> {
    let file = std::fs::File::from(fd.as_fd().try_clone_to_owned().ok()?);
    let size = file.metadata().ok()?.len();
    if size == 0 || size > ICON_MAX {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    file.read_exact_at(&mut bytes, 0).ok()?;
    Some(bytes)
}

/// A purpose's label, for a button that gave none.
fn purpose_label(purpose: &str) -> Option<&'static str> {
    match purpose {
        "im.reply-with-text" => Some("Reply"),
        "call.accept" => Some("Accept"),
        "call.decline" => Some("Decline"),
        "call.hang-up" => Some("Hang up"),
        _ => None,
    }
}

/// An `AddNotification` vardict as the router takes it. `app` and the
/// desktop entry are the caller's to set.
pub fn parse(n: &HashMap<String, OwnedValue>) -> Parsed {
    let (body, markup) = match string(n, "markup-body") {
        Some(markup) => (markup, true),
        None => (string(n, "body").unwrap_or_default(), false),
    };
    let priority = string(n, "priority");
    let urgency = match priority.as_deref() {
        Some("low") => Urgency::Low,
        Some("urgent") => Urgency::Critical,
        _ => Urgency::Normal,
    };
    let (app_icon, image) = n.get("icon").map(|v| icon(v)).unwrap_or_default();
    let hints = n
        .get("display-hint")
        .map(|v| strings(v))
        .unwrap_or_default();
    let hint = |h: &str| hints.iter().any(|x| x == h);
    let category = string(n, "category");

    let default = string(n, "default-action").map(|name| Act {
        name,
        target: n.get("default-action-target").and_then(owned),
    });
    let mut actions = Vec::new();
    if default.is_some() {
        actions.push(Action {
            key: "default".into(),
            label: String::new(),
        });
    }
    let mut buttons = Vec::new();
    let mut reply = None;
    let mut reply_act = None;
    let listed = match n.get("buttons").map(|v| &**v) {
        Some(Value::Array(a)) => a.iter().collect(),
        _ => Vec::new(),
    };
    for button in listed {
        let Ok(button) = HashMap::<String, OwnedValue>::try_from(match button.try_clone() {
            Ok(b) => b,
            Err(_) => continue,
        }) else {
            continue;
        };
        let Some(name) = string(&button, "action") else {
            continue;
        };
        let purpose = string(&button, "purpose");
        let label = string(&button, "label")
            .filter(|l| !l.is_empty())
            .or_else(|| {
                purpose
                    .as_deref()
                    .and_then(purpose_label)
                    .map(str::to_owned)
            });
        // Never run unasked; and a button nobody can read is no button.
        if purpose.as_deref() == Some("system.custom-alert") {
            continue;
        }
        let Some(label) = label else {
            continue;
        };
        let act = Act {
            name,
            target: button.get("target").and_then(owned),
        };
        if purpose.as_deref() == Some("im.reply-with-text") && reply.is_none() {
            reply = Some(Reply {
                placeholder: String::new(),
                label,
            });
            reply_act = Some(act);
            continue;
        }
        if buttons.len() >= 16 {
            continue;
        }
        actions.push(Action {
            key: format!("b{}", buttons.len()),
            label,
        });
        buttons.push(act);
    }

    let ringing = matches!(category.as_deref(), Some("call.incoming" | "alarm.ringing"));
    let ongoing = category.as_deref() == Some("call.ongoing");
    let incoming = Incoming {
        summary: string(n, "title").unwrap_or_default(),
        body,
        markup,
        urgency,
        through_focus: priority.as_deref() == Some("high"),
        image,
        app_icon,
        actions,
        reply,
        timeout: if ringing {
            Timeout::Never
        } else {
            Timeout::Default
        },
        transient: hint("transient") && !hint("tray"),
        tray: hint("tray") || ongoing,
        resident: hint("persistent") || ongoing,
        sound: n.get("sound").map(|v| sound(v)).unwrap_or_default(),
        ..Incoming::default()
    };
    Parsed {
        incoming,
        default,
        buttons,
        reply: reply_act,
        quiet: !hint("show-as-new"),
    }
}

/// The D-Bus interface, served at [`super::PATH`].
pub struct Interface {
    pub intake: Arc<Intake>,
    /// The bus daemon's proxy, for the frontend check: made on the first
    /// call, then reused.
    pub bus: tokio::sync::OnceCell<zbus::fdo::DBusProxy<'static>>,
}

impl Interface {
    pub fn new(intake: Arc<Intake>) -> Self {
        Self {
            intake,
            bus: tokio::sync::OnceCell::new(),
        }
    }

    /// Refuses a caller that is not the frontend.
    async fn check(&self, header: &Header<'_>, connection: &Connection) -> zbus::fdo::Result<()> {
        let bus = self
            .bus
            .get_or_try_init(|| zbus::fdo::DBusProxy::new(connection))
            .await?;
        let frontend = bus
            .get_name_owner(
                zbus::names::BusName::from_static_str(FRONTEND).expect("a valid bus name"),
            )
            .await
            .ok();
        match (header.sender(), frontend) {
            (Some(sender), Some(owner)) if sender.as_str() == owner.as_str() => Ok(()),
            _ => Err(zbus::fdo::Error::AccessDenied(format!(
                "only {FRONTEND} may send portal notifications"
            ))),
        }
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Notification")]
impl Interface {
    async fn add_notification(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
        id: String,
        notification: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        self.check(&header, connection).await?;
        self.intake
            .add(&app_id, &id, &notification)
            .map(|_| ())
            .map_err(zbus::fdo::Error::Failed)
    }

    async fn remove_notification(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
        id: String,
    ) -> zbus::fdo::Result<()> {
        self.check(&header, connection).await?;
        self.intake.remove(&app_id, &id);
        Ok(())
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_options(&self) -> HashMap<String, OwnedValue> {
        let list = |items: &[&str]| {
            OwnedValue::try_from(Value::from(items.to_vec())).expect("a string array has no fds")
        };
        HashMap::from([
            ("category".to_owned(), list(&CATEGORIES)),
            ("button-purpose".to_owned(), list(&PURPOSES)),
        ])
    }

    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        VERSION
    }

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        app_id: &str,
        id: &str,
        action: &str,
        parameter: Vec<OwnedValue>,
    ) -> zbus::Result<()>;
}

/// The object path of an app's `org.freedesktop.Application`, as GLib names
/// it: the id with `.` as `/` and `-` as `_`.
pub fn app_path(app_id: &str) -> String {
    format!("/{}", app_id.replace('.', "/").replace('-', "_"))
}

/// Tells the app, for as long as the daemon runs (see the module docs).
pub async fn follow(connection: Connection, intake: Arc<Intake>) {
    let Some(mut outcomes) = intake.outcomes() else {
        return;
    };
    let emitter = match SignalEmitter::new(&connection, super::PATH) {
        Ok(e) => e.into_owned(),
        Err(err) => {
            tracing::error!("portal: cannot emit notification signals: {err}");
            return;
        }
    };
    while let Some((router_id, outcome)) = outcomes.recv().await {
        let Some(activation) = intake.outcome(router_id, outcome) else {
            continue;
        };
        let connection = connection.clone();
        let emitter = emitter.clone();
        let tokens = intake.tokens.clone();
        // An app slow to answer holds up nobody else's.
        tokio::spawn(async move { activate(&connection, &emitter, tokens, activation).await });
    }
}

/// Calls a method of the app's `org.freedesktop.Application`, without
/// minding the answer.
async fn call_app<B>(connection: &Connection, app_id: &str, method: &str, body: &B)
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let path = app_path(app_id);
    let called = tokio::time::timeout(
        CALL_TIMEOUT,
        connection.call_method(
            Some(app_id),
            path.as_str(),
            Some("org.freedesktop.Application"),
            method,
            body,
        ),
    )
    .await;
    match called {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => tracing::debug!("portal: {method} on {app_id}: {err}"),
        Err(_) => tracing::debug!("portal: {method} on {app_id} timed out"),
    }
}

/// The `platform-data` of an activation: the token under both names apps
/// read it by, or nothing.
fn platform_data(token: Option<String>) -> HashMap<&'static str, Value<'static>> {
    let mut data = HashMap::new();
    if let Some(token) = token {
        data.insert("activation-token", Value::from(token.clone()));
        data.insert("desktop-startup-id", Value::from(token));
    }
    data
}

/// Whether strata can call the app on its id: a well-known bus name (a
/// host app's id off its scope may be one word, `firefox`, which is not).
pub fn callable(app_id: &str) -> bool {
    zbus::names::WellKnownName::try_from(app_id).is_ok()
}

async fn activate(
    connection: &Connection,
    emitter: &SignalEmitter<'_>,
    tokens: Option<Tokens>,
    a: Activation,
) {
    let token = match &tokens {
        Some(tokens) => tokens(Some(a.app_id.clone())).await,
        None => None,
    };
    let platform_data = platform_data(token);
    let callable = callable(&a.app_id);
    let response = a
        .response
        .map(|r| OwnedValue::try_from(Value::from(r)).expect("a string has no fds"));
    if let (Some(name), true) = (a.act.name.strip_prefix("app."), callable) {
        let mut parameter: Vec<OwnedValue> = Vec::new();
        parameter.extend(a.act.target);
        parameter.extend(response);
        call_app(
            connection,
            &a.app_id,
            "ActivateAction",
            &(name, parameter, platform_data),
        )
        .await;
        return;
    }
    if callable {
        call_app(connection, &a.app_id, "Activate", &(&platform_data,)).await;
    }
    let mut parameter: Vec<OwnedValue> = Vec::new();
    parameter.extend(a.act.target);
    parameter.push(
        OwnedValue::try_from(Value::from(platform_data)).expect("a dict of strings has no fds"),
    );
    parameter.extend(response);
    if let Err(err) =
        Interface::action_invoked(emitter, &a.app_id, &a.id, &a.act.name, parameter).await
    {
        tracing::warn!(
            "portal: cannot signal {} for {}: {err}",
            a.act.name,
            a.app_id
        );
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use futures_util::StreamExt;
    use serde_json::json;

    use super::*;
    use crate::notifications::tests::{connect, private_bus};
    use crate::notifications::CloseReason;
    use crate::state::StateHub;
    use crate::store::Store;

    fn v(value: Value<'_>) -> OwnedValue {
        OwnedValue::try_from(value).unwrap()
    }

    fn dict(pairs: Vec<(&str, OwnedValue)>) -> HashMap<String, OwnedValue> {
        pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
    }

    fn button(pairs: Vec<(&str, OwnedValue)>) -> Value<'static> {
        Value::from(dict(pairs))
    }

    fn buttons(list: Vec<Value<'static>>) -> OwnedValue {
        let mut array =
            zbus::zvariant::Array::new(&zbus::zvariant::Signature::try_from("a{sv}").unwrap());
        for b in list {
            array.append(b).unwrap();
        }
        v(Value::Array(array))
    }

    fn png() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    fn names(app_id: &str) -> String {
        match app_id {
            "org.example.Chat" => "Chat".into(),
            "" => "An app".into(),
            other => other.into(),
        }
    }

    fn router() -> (Arc<StateHub>, Arc<router::Notifications>) {
        let hub = Arc::new(StateHub::new());
        let router =
            router::Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
        (hub, router)
    }

    #[test]
    fn v2_maps_onto_the_router() {
        let parsed = parse(&dict(vec![
            ("title", v("Ann".into())),
            ("body", v("plain".into())),
            ("markup-body", v("<b>hi</b>".into())),
            ("priority", v("high".into())),
            ("category", v("im.received".into())),
            (
                "icon",
                v(Value::from((
                    "themed",
                    Value::from(vec!["bad/name", "chat-symbolic"]),
                ))),
            ),
            ("sound", v("default".into())),
            ("default-action", v("app.open".into())),
            ("default-action-target", v(Value::from(7u32))),
            ("display-hint", v(Value::from(vec!["persistent"]))),
            (
                "buttons",
                buttons(vec![
                    button(vec![
                        ("label", v("Mark read".into())),
                        ("action", v("app.read".into())),
                        ("target", v("room".into())),
                    ]),
                    button(vec![
                        ("action", v("app.reply".into())),
                        ("purpose", v("im.reply-with-text".into())),
                    ]),
                    // Never invoked unasked; no label and an unknown
                    // purpose; no action.
                    button(vec![
                        ("action", v("app.ring".into())),
                        ("purpose", v("system.custom-alert".into())),
                    ]),
                    button(vec![
                        ("action", v("app.x".into())),
                        ("purpose", v("x-other".into())),
                    ]),
                    button(vec![("label", v("Nothing".into()))]),
                    button(vec![
                        ("action", v("app.decline".into())),
                        ("purpose", v("call.decline".into())),
                    ]),
                ]),
            ),
        ]));
        let n = &parsed.incoming;
        assert_eq!(n.summary, "Ann");
        assert_eq!((n.body.as_str(), n.markup), ("<b>hi</b>", true));
        assert_eq!(n.urgency, Urgency::Normal);
        assert!(n.through_focus);
        assert_eq!(n.app_icon.as_deref(), Some("chat-symbolic"));
        assert!(n.resident && !n.tray && !n.transient);
        assert_eq!(n.timeout, Timeout::Default);
        let keys: Vec<_> = n
            .actions
            .iter()
            .map(|a| (a.key.as_str(), a.label.as_str()))
            .collect();
        assert_eq!(
            keys,
            [("default", ""), ("b0", "Mark read"), ("b1", "Decline")]
        );
        assert_eq!(
            n.reply,
            Some(Reply {
                placeholder: String::new(),
                label: "Reply".into()
            })
        );
        assert_eq!(parsed.default.as_ref().unwrap().name, "app.open");
        assert_eq!(
            parsed.default.as_ref().unwrap().target,
            Some(v(Value::from(7u32)))
        );
        assert_eq!(parsed.buttons[0].target, Some(v("room".into())));
        assert_eq!(parsed.buttons[1].name, "app.decline");
        assert_eq!(parsed.reply.as_ref().unwrap().name, "app.reply");
        assert!(parsed.quiet);
        assert!(matches!(n.sound, router::sound::Hint::Default));

        // Plain body; urgent; ringing is sticky; ongoing is resident tray.
        let parsed = parse(&dict(vec![
            ("body", v("a <b>".into())),
            ("priority", v("urgent".into())),
            ("category", v("call.incoming".into())),
            ("icon", v("phone".into())),
            (
                "display-hint",
                v(Value::from(vec!["transient", "show-as-new"])),
            ),
        ]));
        let n = &parsed.incoming;
        assert_eq!((n.body.as_str(), n.markup), ("a <b>", false));
        assert_eq!(n.urgency, Urgency::Critical);
        assert_eq!(n.timeout, Timeout::Never);
        assert_eq!(n.app_icon.as_deref(), Some("phone"));
        assert!(n.transient && n.actions.is_empty() && !parsed.quiet);
        let n = parse(&dict(vec![
            ("priority", v("low".into())),
            ("category", v("call.ongoing".into())),
        ]))
        .incoming;
        assert_eq!(n.urgency, Urgency::Low);
        assert!(n.tray && n.resident);
        let n = parse(&dict(vec![("display-hint", v(Value::from(vec!["tray"])))])).incoming;
        assert!(n.tray && !n.transient);
    }

    #[test]
    fn sounds() {
        use router::sound::Hint;
        let sound = |value: OwnedValue| parse(&dict(vec![("sound", value)])).incoming.sound;
        assert!(matches!(sound(v("default".into())), Hint::Default));
        assert!(matches!(sound(v("silent".into())), Hint::Silent));
        assert!(matches!(sound(v("loud".into())), Hint::Unset));
        assert!(matches!(parse(&dict(vec![])).incoming.sound, Hint::Unset));

        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"ogg").unwrap();
        let fd = zbus::zvariant::Fd::from(std::os::fd::OwnedFd::from(file));
        let value = v(Value::from(("file-descriptor", Value::Fd(fd))));
        assert!(matches!(sound(value), Hint::Fd(_)));
        // An empty file is refused: the default sound instead.
        let empty = tempfile::tempfile().unwrap();
        let fd = zbus::zvariant::Fd::from(std::os::fd::OwnedFd::from(empty));
        let value = v(Value::from(("file-descriptor", Value::Fd(fd))));
        assert!(matches!(sound(value), Hint::Default));
    }

    #[test]
    fn icons_by_descriptor_and_bytes() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&png()).unwrap();
        let fd = zbus::zvariant::Fd::from(std::os::fd::OwnedFd::from(file));
        let icon = v(Value::from(("file-descriptor", Value::Fd(fd))));
        let n = parse(&dict(vec![("icon", icon)])).incoming;
        assert!(n.image.unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(n.app_icon, None);

        let icon = v(Value::from(("bytes", Value::from(png()))));
        assert!(parse(&dict(vec![("icon", icon)])).incoming.image.is_some());

        // Not an image strata decodes (an SVG), or empty: no image.
        let mut svg = tempfile::tempfile().unwrap();
        svg.write_all(b"<svg xmlns='http://www.w3.org/2000/svg'/>")
            .unwrap();
        for file in [svg, tempfile::tempfile().unwrap()] {
            let fd = zbus::zvariant::Fd::from(std::os::fd::OwnedFd::from(file));
            let icon = v(Value::from(("file-descriptor", Value::Fd(fd))));
            assert_eq!(parse(&dict(vec![("icon", icon)])).incoming.image, None);
        }
    }

    #[tokio::test]
    async fn ids_replace_withdraw_and_act() {
        let (hub, router) = router();
        let intake = Intake::new(router.clone(), names, None);
        let mut outcomes = intake.outcomes().unwrap();
        let n = dict(vec![
            ("title", v("one".into())),
            ("default-action", v("open".into())),
            (
                "buttons",
                buttons(vec![
                    button(vec![
                        ("label", v("Read".into())),
                        ("action", v("app.read".into())),
                        ("target", v("r".into())),
                    ]),
                    button(vec![
                        ("action", v("app.reply".into())),
                        ("purpose", v("im.reply-with-text".into())),
                    ]),
                ]),
            ),
        ]);
        let id = intake.add("org.example.Chat", "m1", &n).unwrap();
        let history = &hub.snapshot().parts["notifications"]["history"][0];
        assert_eq!(history["app"], json!("Chat"));
        assert_eq!(history["desktopEntry"], json!("org.example.Chat"));
        assert_eq!(history["group"], json!("app:Chat"));

        // The same id replaces; another app's same id does not.
        assert_eq!(intake.add("org.example.Chat", "m1", &n).unwrap(), id);
        let other = intake.add("org.other.App", "m1", &n).unwrap();
        assert_ne!(other, id);
        assert_eq!(intake.open(), 2);

        // A click, a button and a reply, as the app named them.
        router.invoke(id, "b0").unwrap();
        let (rid, outcome) = outcomes.recv().await.unwrap();
        assert_eq!(rid, id);
        let a = intake.outcome(rid, outcome).unwrap();
        assert_eq!(
            (a.app_id.as_str(), a.id.as_str()),
            ("org.example.Chat", "m1")
        );
        assert_eq!(a.act.name, "app.read");
        assert_eq!(a.act.target, Some(v("r".into())));
        assert_eq!(a.response, None);
        // The action closed it, and closing forgets it.
        let (rid, outcome) = outcomes.recv().await.unwrap();
        assert_eq!(outcome, Outcome::Closed(CloseReason::Dismissed));
        assert!(intake.outcome(rid, outcome).is_none());
        assert_eq!(intake.open(), 1);

        // Closed: the same id is a new notification now.
        let again = intake.add("org.example.Chat", "m1", &n).unwrap();
        assert_ne!(again, id);
        router.reply(again, "on my way").unwrap();
        let (rid, outcome) = outcomes.recv().await.unwrap();
        let a = intake.outcome(rid, outcome).unwrap();
        assert_eq!(a.act.name, "app.reply");
        assert_eq!(a.response.as_deref(), Some("on my way"));
        let (rid, outcome) = outcomes.recv().await.unwrap();
        intake.outcome(rid, outcome);

        // A click on the other one; then the app withdraws it.
        router.invoke(other, "default").unwrap();
        let (rid, outcome) = outcomes.recv().await.unwrap();
        let a = intake.outcome(rid, outcome).unwrap();
        assert_eq!((a.act.name.as_str(), a.act.target), ("open", None));
        let (rid, outcome) = outcomes.recv().await.unwrap();
        intake.outcome(rid, outcome);
        let last = intake.add("org.other.App", "m2", &n).unwrap();
        intake.remove("org.other.App", "nope");
        assert!(router.is_open(last));
        intake.remove("org.other.App", "m2");
        assert!(!router.is_open(last));
        let (rid, outcome) = outcomes.recv().await.unwrap();
        assert_eq!(outcome, Outcome::Closed(CloseReason::Closed));
        intake.outcome(rid, outcome);
        assert_eq!(intake.open(), 0);
    }

    #[tokio::test]
    async fn no_app_id_is_an_app() {
        let (hub, router) = router();
        let intake = Intake::new(router, names, None);
        intake
            .add("", "1", &dict(vec![("title", v("t".into()))]))
            .unwrap();
        let history = &hub.snapshot().parts["notifications"]["history"][0];
        assert_eq!(history["app"], json!("An app"));
        assert_eq!(history["desktopEntry"], json!(null));
        assert!(intake.add(&"x".repeat(300), "1", &HashMap::new()).is_err());
    }

    #[test]
    fn only_bus_names_are_called() {
        assert!(callable("org.gnome.Fractal"));
        assert!(!callable("firefox"));
        assert!(!callable(""));
    }

    #[test]
    fn application_paths() {
        assert_eq!(app_path("org.gnome.Fractal"), "/org/gnome/Fractal");
        assert_eq!(app_path("com.example.my-app"), "/com/example/my_app");
    }

    /// A call to the app: method, action, parameter, activation token.
    type Call = (String, String, Vec<OwnedValue>, Option<String>);

    /// A GApplication's `org.freedesktop.Application`, recording calls.
    struct App(mpsc::UnboundedSender<Call>);

    /// The token in a `platform-data`, checking both names carry it.
    fn token_in(platform_data: &HashMap<String, OwnedValue>) -> Option<String> {
        let get = |key: &str| {
            platform_data
                .get(key)
                .map(|v| String::try_from(v.try_clone().unwrap()).unwrap())
        };
        let token = get("activation-token");
        assert_eq!(get("desktop-startup-id"), token);
        token
    }

    #[zbus::interface(name = "org.freedesktop.Application")]
    impl App {
        fn activate(&self, platform_data: HashMap<String, OwnedValue>) {
            let token = token_in(&platform_data);
            let _ = self
                .0
                .send(("Activate".into(), String::new(), Vec::new(), token));
        }

        fn activate_action(
            &self,
            name: String,
            parameter: Vec<OwnedValue>,
            platform_data: HashMap<String, OwnedValue>,
        ) {
            let token = token_in(&platform_data);
            let _ = self
                .0
                .send(("ActivateAction".into(), name, parameter, token));
        }
    }

    #[test]
    fn no_token_no_platform_data() {
        assert!(platform_data(None).is_empty());
    }

    #[tokio::test]
    async fn the_frontend_alone_calls_and_apps_hear_back() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let (notes, router) = router();
        let newest = || {
            notes.snapshot().parts["notifications"]["history"][0]["id"]
                .as_u64()
                .unwrap() as u32
        };
        // A token per click, naming the app it was asked for.
        let count = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let tokens: Tokens = Arc::new(move |app_id| {
            let n = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Box::pin(async move { Some(format!("{}-{n}", app_id.unwrap_or_default())) })
        });
        let intake = Intake::new(router.clone(), names, Some(tokens));
        let hub = Arc::new(StateHub::new());
        let dialogs = super::super::dialog::Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let _backend = super::super::start(
            zbus::connection::Builder::address(address.as_str()).unwrap(),
            hub,
            dialogs,
            super::super::settings::Settings::new("/nonexistent/theme.json".into()),
            None,
            Arc::new(NoCapture),
            None,
            None,
            Some(intake.clone()),
            Arc::new(super::super::chooser::Defaults { mimeapps: None }),
            None,
            crate::portal::tests::sandboxes(),
            Default::default(),
        )
        .await
        .unwrap();

        let frontend = connect(&address).await;
        let proxy = |c: &Connection| {
            zbus::Proxy::new_owned(
                c.clone(),
                super::super::NAME,
                super::super::PATH,
                "org.freedesktop.impl.portal.Notification",
            )
        };
        let stranger = connect(&address).await;
        let n = dict(vec![
            ("title", v("hi".into())),
            ("default-action", v("open".into())),
            ("default-action-target", v("t".into())),
            (
                "buttons",
                buttons(vec![button(vec![
                    ("label", v("Read".into())),
                    ("action", v("app.read".into())),
                    ("target", v("r".into())),
                ])]),
            ),
        ]);
        // Nobody owns the frontend's name yet, then someone else does.
        let refused = proxy(&stranger)
            .await
            .unwrap()
            .call::<_, _, ()>("AddNotification", &("org.example.Chat", "1", &n))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("AccessDenied"), "{refused}");
        frontend.request_name(FRONTEND).await.unwrap();
        assert!(proxy(&stranger)
            .await
            .unwrap()
            .call::<_, _, ()>("RemoveNotification", &("org.example.Chat", "1"))
            .await
            .is_err());

        let portal = proxy(&frontend).await.unwrap();
        let version: u32 = portal.get_property("version").await.unwrap();
        assert_eq!(version, 2);
        let options: HashMap<String, OwnedValue> =
            portal.get_property("SupportedOptions").await.unwrap();
        let categories = Vec::<String>::try_from(options["category"].try_clone().unwrap()).unwrap();
        assert!(categories.contains(&"im.received".to_owned()));
        let purposes =
            Vec::<String>::try_from(options["button-purpose"].try_clone().unwrap()).unwrap();
        assert!(purposes.contains(&"im.reply-with-text".to_owned()));

        // The app, on its own name.
        let app = connect(&address).await;
        let (calls_tx, mut calls) = mpsc::unbounded_channel();
        app.object_server()
            .at("/org/example/Chat", App(calls_tx))
            .await
            .unwrap();
        app.request_name("org.example.Chat").await.unwrap();

        let mut invoked = portal.receive_signal("ActionInvoked").await.unwrap();
        portal
            .call::<_, _, ()>("AddNotification", &("org.example.Chat", "1", &n))
            .await
            .unwrap();
        let id = newest();

        // An `app.` button: ActivateAction with the target and a token.
        router.invoke(id, "b0").unwrap();
        let (method, name, parameter, token) = calls.recv().await.unwrap();
        assert_eq!((method.as_str(), name.as_str()), ("ActivateAction", "read"));
        assert_eq!(parameter, [v("r".into())]);
        assert_eq!(token.as_deref(), Some("org.example.Chat-0"));

        // Any other: Activate, then ActionInvoked with the target and the
        // platform data.
        portal
            .call::<_, _, ()>("AddNotification", &("org.example.Chat", "2", &n))
            .await
            .unwrap();
        let id = newest();
        router.invoke(id, "default").unwrap();
        let (method, _, _, token) = calls.recv().await.unwrap();
        assert_eq!(method, "Activate");
        assert_eq!(token.as_deref(), Some("org.example.Chat-1"));
        let signal = invoked.next().await.unwrap();
        let (app_id, nid, action, parameter): (String, String, String, Vec<OwnedValue>) =
            signal.body().deserialize().unwrap();
        assert_eq!(
            (app_id.as_str(), nid.as_str(), action.as_str()),
            ("org.example.Chat", "2", "open")
        );
        assert_eq!(parameter.len(), 2);
        assert_eq!(parameter[0], v("t".into()));
        let platform =
            HashMap::<String, OwnedValue>::try_from(parameter[1].try_clone().unwrap()).unwrap();
        assert_eq!(token_in(&platform).as_deref(), Some("org.example.Chat-1"));

        // RemoveNotification withdraws.
        portal
            .call::<_, _, ()>("AddNotification", &("org.example.Chat", "3", &n))
            .await
            .unwrap();
        let id = newest();
        portal
            .call::<_, _, ()>("RemoveNotification", &("org.example.Chat", "3"))
            .await
            .unwrap();
        assert!(!router.is_open(id));
    }

    struct NoPlace;

    impl super::super::dialog::Placer for NoPlace {
        fn monitor<'a>(
            &'a self,
            _app_id: &'a str,
        ) -> super::super::dialog::BoxFuture<'a, Option<String>> {
            Box::pin(async { None })
        }
    }

    struct NoCapture;

    impl super::super::screenshot::Capture for NoCapture {
        fn screenshot(
            &self,
            _target: crate::screenshot::Target,
        ) -> crate::screenshot::BoxFuture<'_, Result<Option<String>, String>> {
            Box::pin(async { Ok(None) })
        }

        fn pick_color(
            &self,
        ) -> crate::screenshot::BoxFuture<'_, Result<Option<super::super::screenshot::Rgb>, String>>
        {
            Box::pin(async { Ok(None) })
        }
    }
}
