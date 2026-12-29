//! strata's xdg-desktop-portal backend (#286):
//! `org.freedesktop.impl.portal.desktop.strata` on the session bus.
//!
//! The portal frontend (`xdg-desktop-portal`) reads `strata.portal` (shipped
//! in the package's `share/xdg-desktop-portal/portals`) and routes to this
//! backend whatever `strata-portals.conf` names it for. It reads that file
//! because the session's `XDG_CURRENT_DESKTOP` is `strata:Hyprland`; see
//! `docs/design.md`, Portals. This module is what every interface shares:
//!
//! - [`request`]: the `impl.portal.Request` object a method call exports at
//!   the handle the frontend passes, so the frontend can `Close` it, and
//!   [`Response`], the 0/1/2 a call answers with.
//! - [`session`]: `impl.portal.Session` objects for the interfaces that
//!   have sessions, with `Close` and `Closed`.
//! - [`dialog`]: dialogs the shell shows, through the `portalDialogs` part
//!   and answered with `portal.dialog.answer`.
//!
//! Interfaces are served at [`PATH`] on the connection [`start`] makes, and
//! listed in `strata.portal`'s `Interfaces` (nix/package.nix):
//!
//! - [`settings`]: `Settings`, strata's palette for apps (#287).
//! - [`inhibit`]: `Inhibit` (#290), apps' inhibitors held through logind,
//!   and the session-state monitor.
//! - [`screenshot`]: `Screenshot`, apps' screenshots with strata's own
//!   capture, and PickColor with hyprpicker (#292).
//! - [`access`]: `Access`, the "may this app…?" card (#291).
//! - [`shortcuts`]: `GlobalShortcuts`, apps' keys, approved and bound in
//!   Hyprland at runtime (#293).
//! - [`background`]: `Background`, which apps have windows, the card for an
//!   app running without one, and the apps in the background (#297).
//! - [`notification`]: `Notification` v2, apps' notifications into the
//!   attention router (#295).
//! - [`chooser`]: `AppChooser`, "Open … with…" in the palette (#294).
//! - [`files`]: `FileChooser`, apps' open and save dialogs in the palette
//!   (#299).
//!
//! Not interfaces: [`callers`] keeps the app id the frontend gave each
//! connection, learnt from the calls above (#587); [`permissions`] reads and
//! edits the frontend's permission store for the palette (#317), on a
//! connection of its own.
//!
//! **Owning the name.** As the notification server does: the objects are
//! served before the name is requested (the frontend may already be waiting
//! on D-Bus activation, and a call must not find no object), and the name is
//! requested once with `DoNotQueue`. Taken, strata-core logs it, publishes
//! `server: "taken"` in the `portals` part, and runs without the backend.

pub mod access;
pub mod background;
pub mod callers;
pub mod chooser;
pub mod dialog;
pub mod files;
pub mod inhibit;
pub mod notification;
pub mod permissions;
pub mod request;
pub mod screenshot;
pub mod session;
pub mod settings;
pub mod shortcuts;
#[cfg(test)]
pub(crate) mod tests;

use std::sync::Arc;

use serde_json::json;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::Connection;

use crate::state::StateHub;
// The interfaces to come use these; only the tests do for now.
#[allow(unused_imports)]
pub use request::Response;

/// The backend's bus name. `strata.portal` and the D-Bus activation file
/// carry it too.
pub const NAME: &str = "org.freedesktop.impl.portal.desktop.strata";
/// Where the frontend calls every backend interface.
pub const PATH: &str = "/org/freedesktop/portal/desktop";

/// The `portals` part's `server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    Starting,
    /// strata-core owns [`NAME`].
    Owned,
    /// Something else owns it; strata left it alone.
    Taken,
    /// No session bus, or it failed.
    Unavailable,
}

impl ServerStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Owned => "owned",
            Self::Taken => "taken",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Publishes the `portals` part.
pub fn publish(hub: &StateHub, status: ServerStatus) {
    hub.set("portals", json!({ "server": status.as_str() }));
}

/// What interfaces are served with: the connection (and its object
/// server), the shell's dialogs and the sessions.
#[allow(dead_code)] // The interfaces to come hold it; nothing does yet.
#[derive(Clone)]
pub struct Backend {
    pub connection: Connection,
    pub dialogs: Arc<dialog::Dialogs>,
    pub sessions: Arc<session::Sessions>,
    pub callers: Arc<callers::Callers>,
}

/// Connects with `builder` (the session bus, or a test bus), serves the
/// backend's interfaces and requests [`NAME`] without queueing. Returns the
/// backend when the name is ours.
#[allow(clippy::too_many_arguments)] // One per interface.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    hub: Arc<StateHub>,
    dialogs: Arc<dialog::Dialogs>,
    settings: Arc<settings::Settings>,
    inhibits: Option<Arc<inhibit::Inhibits>>,
    capture: Arc<dyn screenshot::Capture>,
    shortcuts: Option<Arc<shortcuts::Shortcuts>>,
    background: Option<Arc<background::Background>>,
    notifications: Option<Arc<notification::Intake>>,
    defaults: Arc<chooser::Defaults>,
    files: Option<Arc<files::rpc::Files>>,
    sandbox_of: permissions::sandbox::SandboxOf,
    callers: Arc<callers::Callers>,
) -> Option<Backend> {
    publish(&hub, ServerStatus::Starting);
    // The interfaces, before the name.
    let built = builder
        .serve_at(PATH, settings::Interface(settings.clone()))
        .and_then(|b| b.serve_at(PATH, screenshot::Interface(capture, callers.clone())))
        .and_then(|b| {
            b.serve_at(
                PATH,
                access::Interface {
                    dialogs: dialogs.clone(),
                    sandbox_of,
                    callers: callers.clone(),
                },
            )
        })
        .and_then(|b| match &notifications {
            Some(intake) => b.serve_at(PATH, notification::Interface::new(intake.clone())),
            None => Ok(b),
        })
        .and_then(|b| {
            b.serve_at(
                PATH,
                chooser::Interface::new(dialogs.clone(), defaults.clone(), callers.clone()),
            )
        })
        .and_then(|b| match &files {
            Some(files) => b.serve_at(
                PATH,
                files::Interface {
                    files: files.clone(),
                    callers: callers.clone(),
                },
            ),
            None => Ok(b),
        })
        .map(|b| b.build());
    let connection = match built {
        Ok(build) => build.await,
        Err(err) => Err(err),
    };
    let connection = match connection {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("portal: no session bus ({err}); running without the portal backend");
            publish(&hub, ServerStatus::Unavailable);
            if let Some(core) = &inhibits {
                core.abandon().await;
            }
            return None;
        }
    };
    let sessions = session::Sessions::new(connection.clone());
    // The interfaces, before the name: the frontend may already be waiting
    // on D-Bus activation.
    if let Some(core) = &inhibits {
        if let Err(err) =
            inhibit::dbus::serve(&connection, core.clone(), sessions.clone(), callers.clone()).await
        {
            // Nobody could close what was carried over from before a
            // restart: let it go rather than hold it unseen.
            tracing::warn!("portal: cannot serve Inhibit: {err}; apps' inhibitors are not held");
            core.abandon().await;
        }
    }
    if let Some(core) = &shortcuts {
        let served = connection
            .object_server()
            .at(
                PATH,
                shortcuts::dbus::Interface {
                    core: core.clone(),
                    dialogs: dialogs.clone(),
                    sessions: sessions.clone(),
                    callers: callers.clone(),
                },
            )
            .await;
        if let Err(err) = served {
            tracing::warn!("portal: cannot serve GlobalShortcuts: {err}");
        }
    }
    if let Some(core) = &background {
        if let Err(err) = background::dbus::serve(&connection, core.clone(), dialogs.clone()).await
        {
            tracing::warn!("portal: cannot serve Background: {err}");
        }
    }
    let status = match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("portal: serving {NAME}");
            tokio::spawn(sessions.clone().follow_peers());
            tokio::spawn(callers.clone().follow(connection.clone()));
            settings.attach(connection.clone());
            if let Some(core) = &shortcuts {
                core.attach(Arc::new(shortcuts::dbus::Signals(connection.clone())));
            }
            if let Some(core) = &background {
                core.attach(Arc::new(background::dbus::Signals(connection.clone())));
                tokio::spawn(background::dbus::follow_monitor(
                    connection.clone(),
                    core.clone(),
                ));
            }
            if let Some(intake) = &notifications {
                tokio::spawn(notification::follow(connection.clone(), intake.clone()));
            }
            ServerStatus::Owned
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!(
                "portal: {NAME} is owned by another process; running without the portal backend"
            );
            ServerStatus::Taken
        }
        Err(err) => {
            tracing::warn!(
                "portal: cannot request {NAME} ({err}); running without the portal backend"
            );
            ServerStatus::Unavailable
        }
    };
    if status != ServerStatus::Owned {
        if let Some(core) = &inhibits {
            core.abandon().await;
        }
    }
    publish(&hub, status);
    (status == ServerStatus::Owned).then_some(Backend {
        connection,
        dialogs,
        sessions,
        callers,
    })
}
