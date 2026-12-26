//! The `org.freedesktop.Notifications` server (spec 1.3), a front end to
//! the attention router.
//!
//! **Owning the name.** The name is requested once, at startup, with
//! `DoNotQueue` and without `ReplaceExisting`: if another notification
//! daemon (Caelestia, mako, ...) owns it, strata-core logs that, publishes
//! `server: "taken"` in the `notifications` part, and runs without the D-Bus
//! side (the router, history and agent attention keep working). It never
//! queues for the name and never retries on its own: a retry when the other
//! daemon restarts would quietly steal the name from a shell that was only
//! reloading. Restart strata-core once the other daemon is gone. (zbus's
//! `connection::Builder::name` requests without `DoNotQueue`, hence the
//! manual request.)
//!
//! **Projects.** A notification belongs to a project when its sender runs
//! inside one of the project's windows: the sender's PID (from the bus) or
//! one of its ancestors is the PID of a window on (or hidden from) a
//! project's workspace. That catches `notify-send` in a project terminal,
//! build tools, editors and agents. Anything else (a chat app, the browser,
//! system daemons) belongs to no project. The focused project at arrival is
//! deliberately not used: a message arriving while you work on a project is
//! not about that project, and tagging it so would misfile the history.
//!
//! **Hints.** `urgency`, `desktop-entry`, `transient`, `resident`, KDE's
//! `x-kde-reply-placeholder-text`, and the image: `image-data` (or
//! `image_data`, `icon_data`), else `image-path` (or `image_path`), else
//! `app_icon`, made safe by [`super::image`] (a file is only stat'ed here;
//! remote URLs are dropped). A themed `app_icon` name is kept as the app
//! icon as well. Sounds: `suppress-sound`, `sound-file` and `sound-name`
//! ([`super::sound`]), and the `sound` capability is advertised. Without
//! them, KNotifications' `x-kde-eventId` means the app plays its own
//! ([`super::sound::Hint::Own`]).
//!
//! **Markup.** `body-markup` is advertised: bodies may use `<b>`, `<i>`,
//! `<u>` and `<a href>`. The router never publishes them as sent: it
//! publishes the plain text and a sanitised subset ([`super::markup`]).
//!
//! **Activation.** An action is signalled with `ActivationToken` first,
//! carrying an XDG activation token ([`super::activation`]), so the app can
//! bring its window forward. The token is asked for without an app id,
//! because the sender's desktop entry is not known here. If there is no
//! token, only `ActionInvoked` is sent.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use strata_ipc::WindowInfo;
use tokio::sync::mpsc;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::activation::Tokens;
use super::image::Named;
use super::{
    Action, Incoming, Notifications, Outcome, Reply, ServerStatus, Sink, Timeout, Urgency,
};

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";

/// Finds the project of a sender from its PID (see the module docs).
pub type Resolver =
    Arc<dyn Fn(u32) -> Pin<Box<dyn Future<Output = Option<String>> + Send>> + Send + Sync>;

struct Server {
    router: Arc<Notifications>,
    sink: Sink,
    resolver: Option<Resolver>,
    /// The bus daemon's proxy, for `GetConnectionUnixProcessID`: made on
    /// the first `Notify` (the connection does not exist yet when the
    /// server is built), then reused.
    bus: tokio::sync::OnceCell<zbus::fdo::DBusProxy<'static>>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec![
            "actions",
            "body",
            "body-hyperlinks",
            "body-markup",
            "inline-reply",
            "persistence",
            // Senders may leave the sound to us (sound-name, sound-file).
            "sound",
        ]
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        let mut n = incoming(
            app_name,
            replaces_id,
            app_icon,
            summary,
            body,
            &actions,
            &hints,
            expire_timeout,
        );
        if let (Some(resolver), Some(sender)) = (&self.resolver, header.sender()) {
            let bus = self
                .bus
                .get_or_try_init(|| zbus::fdo::DBusProxy::new(connection))
                .await;
            let pid = match bus {
                Ok(bus) => bus
                    .get_connection_unix_process_id(sender.clone().into())
                    .await
                    .ok(),
                Err(_) => None,
            };
            if let Some(pid) = pid {
                n.project = resolver(pid).await;
            }
        }
        self.router
            .notify(n, Some(self.sink.clone()))
            .map_err(|e| zbus::fdo::Error::Failed(e.message))
    }

    fn close_notification(&self, id: u32) {
        self.router.withdraw(id);
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "strata".into(),
            "strata".into(),
            env!("CARGO_PKG_VERSION").into(),
            "1.3".into(),
        )
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;

    /// Spec 1.3: sent just before `ActionInvoked`.
    #[zbus(signal)]
    async fn activation_token(
        emitter: &SignalEmitter<'_>,
        id: u32,
        activation_token: &str,
    ) -> zbus::Result<()>;

    /// KDE's inline reply.
    #[zbus(signal)]
    async fn notification_replied(
        emitter: &SignalEmitter<'_>,
        id: u32,
        text: &str,
    ) -> zbus::Result<()>;
}

/// Connects with `builder` (the session bus, or a test bus), serves the
/// interface and requests the name without queueing. On success the
/// connection lives on in a task that turns router outcomes into signals,
/// with activation tokens from `tokens`.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    router: Arc<Notifications>,
    resolver: Option<Resolver>,
    tokens: Option<Tokens>,
) -> ServerStatus {
    let (tx, rx) = mpsc::unbounded_channel();
    let server = Server {
        router: router.clone(),
        sink: tx,
        resolver,
        bus: tokio::sync::OnceCell::new(),
    };
    let connection = match builder.serve_at(PATH, server) {
        Ok(builder) => builder.build().await,
        Err(err) => Err(err),
    };
    let connection = match connection {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(
                "notifications: no session bus ({err}); running without the D-Bus server"
            );
            router.set_server(ServerStatus::Unavailable);
            return ServerStatus::Unavailable;
        }
    };
    let status = match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("notifications: serving {NAME}");
            tokio::spawn(signals(connection, rx, tokens));
            ServerStatus::Owned
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!(
                "notifications: another notification daemon owns {NAME}; \
                 leaving it alone and running without the D-Bus server \
                 (restart strata-core once it is gone)"
            );
            ServerStatus::Taken
        }
        Err(err) => {
            tracing::warn!("notifications: cannot request {NAME}: {err}");
            ServerStatus::Unavailable
        }
    };
    router.set_server(status);
    status
}

/// Emits the signals for router outcomes, for as long as the daemon runs.
async fn signals(
    connection: Connection,
    mut rx: mpsc::UnboundedReceiver<(u32, Outcome)>,
    tokens: Option<Tokens>,
) {
    let emitter = match SignalEmitter::new(&connection, PATH) {
        Ok(e) => e,
        Err(err) => {
            tracing::error!("notifications: cannot emit signals: {err}");
            return;
        }
    };
    while let Some((id, outcome)) = rx.recv().await {
        let result = match &outcome {
            Outcome::Action(key) => {
                // In order: the token goes before the action, and the next
                // outcome (often the close) after it.
                let token = match &tokens {
                    Some(tokens) => tokens(None).await,
                    None => None,
                };
                if let Some(token) = token {
                    if let Err(err) = Server::activation_token(&emitter, id, &token).await {
                        tracing::warn!("notifications: cannot signal the token for {id}: {err}");
                    }
                }
                Server::action_invoked(&emitter, id, key).await
            }
            Outcome::Replied(text) => Server::notification_replied(&emitter, id, text).await,
            Outcome::Closed(reason) => {
                Server::notification_closed(&emitter, id, *reason as u32).await
            }
        };
        if let Err(err) = result {
            tracing::warn!("notifications: cannot signal {outcome:?} for {id}: {err}");
        }
    }
}

fn hint<'a>(hints: &'a HashMap<String, OwnedValue>, names: &[&str]) -> Option<&'a Value<'static>> {
    names.iter().find_map(|n| hints.get(*n)).map(|v| &**v)
}

fn as_int(value: &Value) -> Option<i64> {
    match value {
        Value::U8(v) => Some((*v).into()),
        Value::I16(v) => Some((*v).into()),
        Value::U16(v) => Some((*v).into()),
        Value::I32(v) => Some((*v).into()),
        Value::U32(v) => Some((*v).into()),
        Value::I64(v) => Some(*v),
        Value::U64(v) => i64::try_from(*v).ok(),
        Value::Value(inner) => as_int(inner),
        _ => None,
    }
}

fn as_str(value: &Value) -> Option<String> {
    match value {
        Value::Str(s) if !s.is_empty() => Some(s.to_string()),
        Value::Value(inner) => as_str(inner),
        _ => None,
    }
}

fn as_bool(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Value(inner) => as_bool(inner),
        other => as_int(other).is_some_and(|v| v != 0),
    }
}

/// A `Notify` call as the router sees it.
#[allow(clippy::too_many_arguments)]
fn incoming(
    app_name: String,
    replaces_id: u32,
    app_icon: String,
    summary: String,
    body: String,
    actions: &[String],
    hints: &HashMap<String, OwnedValue>,
    expire_timeout: i32,
) -> Incoming {
    let mut parsed = Vec::new();
    let mut reply = None;
    // Pairs of key and label; a dangling key is ignored.
    for [key, label] in actions.as_chunks::<2>().0 {
        let (key, label) = (key.clone(), label.clone());
        if key == "inline-reply" {
            reply = Some(Reply {
                placeholder: hint(hints, &["x-kde-reply-placeholder-text"])
                    .and_then(as_str)
                    .unwrap_or_default(),
                label: if label.is_empty() {
                    "Reply".into()
                } else {
                    label
                },
            });
        } else {
            parsed.push(Action { key, label });
        }
    }
    let named = |raw: &str| super::image::classify(raw);
    let from_icon = (!app_icon.is_empty()).then(|| named(&app_icon)).flatten();
    let image = hint(hints, &["image-data", "image_data", "icon_data"])
        .and_then(pixels)
        .or_else(|| {
            hint(hints, &["image-path", "image_path"])
                .and_then(as_str)
                .and_then(|p| match named(&p) {
                    Some(Named::File(url)) => Some(url),
                    _ => None,
                })
        })
        .or_else(|| match &from_icon {
            Some(Named::File(url)) => Some(url.clone()),
            _ => None,
        });
    // An image-path naming a themed icon stands in for a missing app_icon.
    let app_icon = match from_icon {
        Some(Named::Icon(name)) => Some(name),
        _ => hint(hints, &["image-path", "image_path"])
            .and_then(as_str)
            .and_then(|p| match named(&p) {
                Some(Named::Icon(name)) => Some(name),
                _ => None,
            }),
    };
    Incoming {
        app: app_name,
        summary,
        body,
        markup: true,
        image,
        app_icon,
        urgency: hint(hints, &["urgency"])
            .and_then(as_int)
            .map(Urgency::from_level)
            .unwrap_or_default(),
        project: None,
        actions: parsed,
        reply,
        timeout: match expire_timeout {
            0 => Timeout::Never,
            ms if ms > 0 => Timeout::Ms(ms as u32),
            _ => Timeout::Default,
        },
        replaces: (replaces_id != 0).then_some(replaces_id),
        transient: hint(hints, &["transient"]).is_some_and(as_bool),
        resident: hint(hints, &["resident"]).is_some_and(as_bool),
        desktop_entry: hint(hints, &["desktop-entry"]).and_then(as_str),
        sound: match super::sound::Hint::fdo(
            hint(hints, &["suppress-sound"]).is_some_and(as_bool),
            hint(hints, &["sound-file"]).and_then(as_str),
            hint(hints, &["sound-name"]).and_then(as_str),
        ) {
            // KNotifications sets it on every popup of an event, and plays
            // the event's sound itself (#423).
            super::sound::Hint::Unset if hint(hints, &["x-kde-eventId"]).is_some() => {
                super::sound::Hint::Own
            }
            h => h,
        },
        ..Incoming::default()
    }
}

/// The `image-data` hint, `(iiibiiay)`, as a small PNG data URL.
fn pixels(value: &Value) -> Option<String> {
    let fields = match value {
        Value::Value(inner) => return pixels(inner),
        Value::Structure(s) => s.fields(),
        _ => return None,
    };
    let int = |i: usize| match fields.get(i)? {
        Value::I32(v) => Some(*v),
        _ => None,
    };
    let has_alpha = match fields.get(3)? {
        Value::Bool(b) => *b,
        _ => return None,
    };
    let data: Vec<u8> = match fields.get(6)? {
        // At most a 4096-pixel square of RGBA: image::data_url refuses more.
        Value::Array(a) if a.len() > 4096 * 4096 * 4 => return None,
        Value::Array(a) => a
            .iter()
            .map(|v| match v {
                Value::U8(b) => Some(*b),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    super::image::data_url(&super::image::Pixels {
        width: int(0)?,
        height: int(1)?,
        rowstride: int(2)?,
        has_alpha,
        bits_per_sample: int(4)?,
        channels: int(5)?,
        data: &data,
    })
}

/// `pid`, its parent, and so on up to init, from /proc.
pub fn ancestry(pid: u32) -> Vec<u32> {
    let mut chain = vec![pid];
    let mut current = pid;
    // Bounded, in case /proc is odd.
    for _ in 0..64 {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{current}/stat")) else {
            break;
        };
        // "pid (comm) state ppid ...": comm may hold spaces or parentheses,
        // so read after the last ')'.
        let ppid = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(1))
            .and_then(|p| p.parse::<u32>().ok());
        match ppid {
            Some(ppid) if ppid > 1 && !chain.contains(&ppid) => {
                chain.push(ppid);
                current = ppid;
            }
            _ => break,
        }
    }
    chain
}

/// The project of the nearest window whose PID is in `ancestry`.
pub fn project_for(windows: &[WindowInfo], ancestry: &[u32]) -> Option<String> {
    ancestry.iter().find_map(|&pid| {
        windows
            .iter()
            .find(|w| w.pid == i64::from(pid) && w.project.is_some())
            .and_then(|w| w.project)
            .map(|p| p.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(pairs: &[(&str, Value<'static>)]) -> HashMap<String, OwnedValue> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.try_to_owned().unwrap()))
            .collect()
    }

    #[test]
    fn notify_arguments_map_to_the_router() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("a.png");
        std::fs::write(&avatar, b"png").unwrap();
        let canonical = std::fs::canonicalize(avatar).unwrap();
        let avatar = canonical.to_str().unwrap();
        let n = incoming(
            "Signal".into(),
            7,
            "signal-desktop".into(),
            "Ann".into(),
            "hi".into(),
            &[
                "default".into(),
                "Open".into(),
                "inline-reply".into(),
                "".into(),
                "dangling".into(),
            ],
            &hints(&[
                ("urgency", Value::U8(2)),
                ("desktop-entry", Value::from("signal")),
                ("image-path", Value::from(avatar.to_owned())),
                ("x-kde-reply-placeholder-text", Value::from("Reply to Ann")),
                ("resident", Value::Bool(true)),
            ]),
            0,
        );
        assert_eq!(n.urgency, Urgency::Critical);
        assert_eq!(n.replaces, Some(7));
        assert_eq!(n.timeout, Timeout::Never);
        assert_eq!(
            n.actions,
            [Action {
                key: "default".into(),
                label: "Open".into()
            }]
        );
        assert_eq!(
            n.reply,
            Some(Reply {
                placeholder: "Reply to Ann".into(),
                label: "Reply".into()
            })
        );
        assert!(n.resident && !n.transient);
        assert_eq!(n.desktop_entry.as_deref(), Some("signal"));
        // Both the image and the app's themed icon; bodies are markup.
        assert_eq!(n.image, Some(format!("file://{avatar}")));
        assert_eq!(n.app_icon.as_deref(), Some("signal-desktop"));
        assert!(matches!(n.sound, super::super::sound::Hint::Unset));
        assert!(n.markup);

        let n = incoming(
            "x".into(),
            0,
            "icon".into(),
            "s".into(),
            String::new(),
            &[],
            &hints(&[("urgency", Value::I32(0)), ("transient", Value::Bool(true))]),
            -1,
        );
        assert_eq!(n.urgency, Urgency::Low);
        assert_eq!(n.replaces, None);
        assert_eq!(n.timeout, Timeout::Default);
        assert!(n.transient);
        assert_eq!(n.image, None);
        assert_eq!(n.app_icon.as_deref(), Some("icon"));

        // Remote URLs, devices and odd names are dropped; image-data wins
        // over a path, and an image-path icon name stands in for app_icon.
        let structure = zbus::zvariant::StructureBuilder::new()
            .add_field(1i32)
            .add_field(1i32)
            .add_field(4i32)
            .add_field(true)
            .add_field(8i32)
            .add_field(4i32)
            .add_field(vec![1u8, 2, 3, 4])
            .build()
            .unwrap();
        let n = incoming(
            "x".into(),
            0,
            "https://example.com/i.png".into(),
            "s".into(),
            String::new(),
            &[],
            &hints(&[
                ("image-data", Value::from(structure)),
                ("image-path", Value::from(avatar.to_owned())),
            ]),
            -1,
        );
        assert!(n.image.unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(n.app_icon, None);
        let n = incoming(
            "x".into(),
            0,
            "/dev/zero".into(),
            "s".into(),
            String::new(),
            &[],
            &hints(&[("image-path", Value::from("dialog-warning"))]),
            -1,
        );
        assert_eq!(n.image, None);
        assert_eq!(n.app_icon.as_deref(), Some("dialog-warning"));
    }

    #[test]
    fn sound_hints() {
        use super::super::sound::Hint;
        let call = |pairs: &[(&str, Value<'static>)]| {
            incoming(
                "a".into(),
                0,
                String::new(),
                "s".into(),
                String::new(),
                &[],
                &hints(pairs),
                -1,
            )
            .sound
        };
        assert!(matches!(
            call(&[
                ("suppress-sound", Value::Bool(true)),
                ("sound-name", Value::from("bell")),
            ]),
            Hint::Silent
        ));
        match call(&[
            ("sound-name", Value::from("bell")),
            ("sound-file", Value::from("/tmp/a.oga")),
        ]) {
            Hint::Named { file, name } => {
                assert_eq!(file.as_deref(), Some("/tmp/a.oga"));
                assert_eq!(name.as_deref(), Some("bell"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            call(&[("sound-name", Value::from("../../etc/passwd"))]),
            Hint::Unset
        ));
        assert!(matches!(
            call(&[("suppress-sound", Value::Bool(false))]),
            Hint::Unset
        ));
        // KNotifications (seen from KTeaTime, #423): the app plays its own,
        // unless it asks for silence or names a sound.
        let kde = [
            ("desktop-entry", Value::from("org.kde.kteatime")),
            ("x-kde-appname", Value::from("kteatime")),
            ("x-kde-eventId", Value::from("ready")),
        ];
        assert!(matches!(call(&kde), Hint::Own));
        let mut quiet = kde.to_vec();
        quiet.push(("suppress-sound", Value::Bool(true)));
        assert!(matches!(call(&quiet), Hint::Silent));
        let mut named = kde.to_vec();
        named.push(("sound-name", Value::from("bell")));
        assert!(matches!(call(&named), Hint::Named { .. }));
    }

    #[test]
    fn senders_inherit_their_window_project() {
        let window = |pid, project| WindowInfo {
            address: "0x1".into(),
            class: "Alacritty".into(),
            title: String::new(),
            workspace: "w".into(),
            pid,
            project,
        };
        let windows = [window(10, None), window(20, Some(3))];
        assert_eq!(project_for(&windows, &[99, 20, 1]), Some("3".into()));
        assert_eq!(project_for(&windows, &[99, 10]), None);

        // Our own ancestry starts with us. (Under the nix build sandbox the
        // parent may be its PID 1, where the walk stops.)
        let chain = ancestry(std::process::id());
        assert_eq!(chain[0], std::process::id());
        assert!(!chain.contains(&1), "{chain:?}");
    }
}
