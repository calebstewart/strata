//! Which app id the frontend gave a connection, learnt from its own calls
//! (#587).
//!
//! An app can register its id with the portal itself
//! (`org.freedesktop.host.portal.Registry`), and the frontend has no way to
//! ask for it. But each call it passes on for an app carries the app's id
//! and a request handle, which the frontend makes from the app's connection
//! (xdg-desktop-portal 1.22.1, `src/xdp-request.c`):
//! `/org/freedesktop/portal/desktop/request/1_42/<token>` for `:1.42`. So
//! the first call that reaches this backend tells the id of that connection.
//! It holds for as long as both ends stay on the bus: the frontend fixes a
//! connection's id at its first call or `Register`
//! (`src/xdp-app-info-registry.c`) and forgets them all when it restarts.
//!
//! [`crate::permissions1`] reads it, for the rows only the portal's own idea
//! of the app counts for. Nothing else may take it for a checked id: a host
//! app registers any id with a desktop entry.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use zbus::message::Header;
use zbus::names::{BusName, WellKnownName};
use zbus::Connection;

/// The frontend's name.
const FRONTEND: &str = "org.freedesktop.portal.Desktop";
/// What a request handle starts with. Background's `NotifyBackground` has a
/// handle of the frontend's own (`…/notify/background1`), not an app's.
const REQUESTS: &str = "/org/freedesktop/portal/desktop/request/";

/// App ids by the unique name of the connection that passed the call on,
/// and the app's connection as handles name it (`1_42`).
#[derive(Default)]
pub struct Callers(Mutex<HashMap<(String, String), String>>);

/// A unique name as a handle has it: `:1.42` is `1_42`.
fn escaped(unique: &str) -> Option<String> {
    Some(unique.strip_prefix(':')?.replace('.', "_"))
}

/// The app's connection in a request handle.
fn caller(handle: &str) -> Option<&str> {
    let (caller, token) = handle.strip_prefix(REQUESTS)?.split_once('/')?;
    (!caller.is_empty() && !token.is_empty()).then_some(caller)
}

impl Callers {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A call for `app_id` (empty: an app with no id) at `handle`.
    pub fn learn(&self, header: &Header<'_>, handle: &str, app_id: &str) {
        if let Some(from) = header.sender() {
            self.insert(from.as_str(), handle, app_id);
        }
    }

    fn insert(&self, from: &str, handle: &str, app_id: &str) {
        if let Some(caller) = caller(handle) {
            self.lock()
                .insert((from.to_owned(), caller.to_owned()), app_id.to_owned());
        }
    }

    /// The id a call from `frontend` gave the connection `app`; empty when
    /// the frontend found none.
    pub(crate) fn get(&self, frontend: &str, app: &str) -> Option<String> {
        self.lock()
            .get(&(frontend.to_owned(), escaped(app)?))
            .cloned()
    }

    /// The id the frontend now on the bus has for the connection `app`, if a
    /// call has told. Calls from any other connection count for nothing, so
    /// neither a stranger nor a frontend that has gone is believed.
    pub async fn id_of(&self, connection: &Connection, app: &str) -> Option<String> {
        let dbus = zbus::fdo::DBusProxy::new(connection).await.ok()?;
        let name = BusName::WellKnown(WellKnownName::from_static_str_unchecked(FRONTEND));
        let frontend = dbus.get_name_owner(name).await.ok()?;
        self.get(frontend.as_str(), app)
    }

    /// The connection `name` left the bus, an app's or the frontend's.
    fn gone(&self, name: &str) {
        let app = escaped(name);
        self.lock()
            .retain(|(from, caller), _| from != name && Some(caller) != app.as_ref());
    }

    /// Forgets connections as they leave the bus.
    pub async fn follow(self: Arc<Self>, connection: Connection) {
        let changes = async {
            let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
            dbus.receive_name_owner_changed().await
        }
        .await;
        let mut changes = match changes {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!("portal: cannot follow the bus ({err}); callers are not forgotten");
                return;
            }
        };
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.name().starts_with(':') && args.new_owner().is_none() {
                self.gone(args.name());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDLE: &str = "/org/freedesktop/portal/desktop/request/1_42/t";

    #[test]
    fn a_handle_names_the_apps_connection() {
        assert_eq!(caller(HANDLE), Some("1_42"));
        // A token in use gets another part (`xdp-request.c`).
        assert_eq!(caller(&format!("{HANDLE}/x7")), Some("1_42"));
        for other in [
            "/org/freedesktop/portal/desktop/notify/background1",
            "/org/freedesktop/portal/desktop/session/1_42/t",
            "/org/freedesktop/portal/desktop/request/1_42",
            "/org/freedesktop/portal/desktop/request/1_42/",
            "/org/freedesktop/portal/desktop/request//t",
        ] {
            assert_eq!(caller(other), None, "{other}");
        }
    }

    #[test]
    fn an_id_is_the_frontends_for_one_connection() {
        let c = Callers::default();
        c.insert(":1.5", HANDLE, "a.b");
        // Another connection's word stays its own.
        c.insert(":1.9", HANDLE, "c.d");
        assert_eq!(c.get(":1.5", ":1.42").as_deref(), Some("a.b"));
        assert_eq!(c.get(":1.5", ":1.4"), None);
        assert_eq!(c.get(":1.5", ":14.2"), None);
        assert_eq!(c.get(":1.6", ":1.42"), None);
        // No id is known, too.
        c.insert(":1.5", "/org/freedesktop/portal/desktop/request/1_43/t", "");
        assert_eq!(c.get(":1.5", ":1.43").as_deref(), Some(""));
    }

    #[test]
    fn connections_that_leave_are_forgotten() {
        let c = Callers::default();
        c.insert(":1.5", HANDLE, "a.b");
        c.insert(":1.6", HANDLE, "a.b");
        c.gone(":1.7");
        assert_eq!(c.lock().len(), 2);
        c.gone(":1.5");
        assert_eq!(c.get(":1.5", ":1.42"), None);
        assert!(c.get(":1.6", ":1.42").is_some());
        c.gone(":1.42");
        assert!(c.lock().is_empty());
    }
}
