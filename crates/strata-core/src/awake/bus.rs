//! The bus side of the awake part's other sources: logind's inhibitors
//! (`ListInhibitors`, read again each time `NCurrentInhibitors` changes)
//! and strata-idled's state (`art.calebstew.Strata.Idle` on the session
//! bus). [`idle_json`] and [`super::logind`] are the pure parts.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use serde_json::{json, Value};
use zbus::fdo::{DBusProxy, PropertiesProxy};
use zbus::names::{BusName, InterfaceName};
use zbus::zvariant::OwnedValue;

use super::Awake;

/// strata-idled's well-known name, object and interface.
pub const IDLE_NAME: &str = "art.calebstew.Strata.Idle";
pub const IDLE_PATH: &str = "/art/calebstew/Strata/Idle";

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Inhibitors {
    fn list_inhibitors(&self) -> zbus::Result<Vec<super::logind::Row>>;

    #[zbus(property)]
    fn n_current_inhibitors(&self) -> zbus::Result<u64>;
}

/// strata-idled's state as the part shows it: each step's timeout in
/// seconds (null for a step that is off: 0 on the bus), the step it last
/// ran in this idle stretch (`""` while there is someone there), whether
/// suspend is waiting on a block, and what logind blocks now.
pub fn idle_json(props: &HashMap<String, OwnedValue>) -> Value {
    let seconds = |key: &str| {
        props
            .get(key)
            .and_then(|v| u32::try_from(&**v).ok())
            .filter(|s| *s > 0)
    };
    let step = props
        .get("Step")
        .and_then(|v| <&str>::try_from(&**v).ok())
        .unwrap_or_default();
    let waiting = props
        .get("SuspendWaiting")
        .and_then(|v| bool::try_from(&**v).ok())
        .unwrap_or(false);
    let blocked: Vec<String> = props
        .get("Blocked")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .unwrap_or_default();
    json!({
        "lockAfter": seconds("LockAfter"),
        "screenOffAfter": seconds("ScreenOffAfter"),
        "suspendAfter": seconds("SuspendAfter"),
        "step": step,
        "suspendWaiting": waiting,
        "blocked": blocked,
    })
}

/// Follows strata-idled for the daemon's lifetime: its state while it is
/// on the bus, null while it is not.
pub async fn follow_idled(awake: Arc<Awake>) {
    if let Err(err) = idled(&awake).await {
        tracing::warn!("cannot follow strata-idled ({err}); the tile cannot say what idling does");
        awake.set_idle(Value::Null);
    }
}

async fn idled(awake: &Awake) -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    let dbus = DBusProxy::new(&connection).await?;
    // Subscribed before reading, so a start in between is not missed.
    let mut owners = dbus
        .receive_name_owner_changed_with_args(&[(0, IDLE_NAME)])
        .await?;
    let name = BusName::try_from(IDLE_NAME)?;
    loop {
        let owned = dbus.get_name_owner(name.clone()).await.is_ok();
        if !owned {
            awake.set_idle(Value::Null);
            // Wait for it to come.
            while let Some(change) = owners.next().await {
                if change.args().is_ok_and(|a| a.new_owner().is_some()) {
                    break;
                }
            }
            continue;
        }
        match follow_props(awake, &connection, &mut owners).await {
            Ok(()) => {}
            Err(err) => {
                tracing::debug!("strata-idled: {err}");
                awake.set_idle(Value::Null);
                // Not answering yet (just started): look again soon.
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
    }
}

/// Publishes strata-idled's properties and their changes until its owner
/// changes.
async fn follow_props(
    awake: &Awake,
    connection: &zbus::Connection,
    owners: &mut zbus::fdo::NameOwnerChangedStream,
) -> zbus::Result<()> {
    let proxy = PropertiesProxy::builder(connection)
        .destination(IDLE_NAME)?
        .path(IDLE_PATH)?
        .build()
        .await?;
    let mut changes = proxy.receive_properties_changed().await?;
    let mut props = proxy.get_all(InterfaceName::try_from(IDLE_NAME)?).await?;
    awake.set_idle(idle_json(&props));
    loop {
        tokio::select! {
            change = changes.next() => {
                let Some(change) = change else { return Ok(()) };
                let Ok(args) = change.args() else { continue };
                if args.interface_name().as_str() != IDLE_NAME {
                    continue;
                }
                for (key, value) in args.changed_properties() {
                    if let Ok(value) = OwnedValue::try_from(value.try_clone()?) {
                        props.insert((*key).to_owned(), value);
                    }
                }
                awake.set_idle(idle_json(&props));
            }
            owner = owners.next() => {
                // Gone or replaced: read it again from the start.
                let _ = owner;
                return Ok(());
            }
        }
    }
}

/// Follows logind's inhibitors for the daemon's lifetime: read at the
/// start, again whenever their count changes, and when strata-idled comes
/// or goes (its pid says which are ScreenSaver callers).
pub async fn follow_logind(awake: Arc<Awake>) {
    if let Err(err) = inhibitors(&awake).await {
        tracing::warn!(
            "cannot follow logind's inhibitors ({err}); the tile names only strata's own"
        );
    }
}

async fn inhibitors(awake: &Awake) -> zbus::Result<()> {
    let system = zbus::Connection::system().await?;
    let manager = InhibitorsProxy::new(&system).await?;
    let session = zbus::Connection::session().await.ok();
    let dbus = match &session {
        Some(session) => DBusProxy::new(session).await.ok(),
        None => None,
    };
    let mut owners = match &dbus {
        Some(dbus) => dbus
            .receive_name_owner_changed_with_args(&[(0, IDLE_NAME)])
            .await
            .ok(),
        None => None,
    };
    // Subscribed before reading, so a change in between is not lost.
    let mut counts = manager.receive_n_current_inhibitors_changed().await;
    // Ours since login: inhibitors kept across a restart name the pid
    // before. strata-idled notes its own the same way.
    let own = strata_ipc::fdstore::note_pid("core");
    loop {
        let mut idled = strata_ipc::fdstore::read_pids("idled");
        if let Some(dbus) = &dbus {
            if let Ok(pid) = dbus
                .get_connection_unix_process_id(BusName::try_from(IDLE_NAME)?)
                .await
            {
                idled.push(pid);
            }
        }
        match manager.list_inhibitors().await {
            Ok(rows) => awake.set_logind(super::logind::group(&rows, &own, &idled)),
            Err(err) => tracing::warn!("logind: cannot list inhibitors: {err}"),
        }
        tokio::select! {
            change = counts.next() => {
                if change.is_none() {
                    return Ok(());
                }
            }
            _ = async {
                match owners.as_mut() {
                    Some(owners) => { owners.next().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value as ZValue;

    fn props(pairs: Vec<(&str, ZValue<'static>)>) -> HashMap<String, OwnedValue> {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_owned(), OwnedValue::try_from(v).unwrap()))
            .collect()
    }

    #[test]
    fn idle_state_as_the_part_shows_it() {
        let p = props(vec![
            ("LockAfter", ZValue::U32(180)),
            ("ScreenOffAfter", ZValue::U32(0)),
            ("SuspendAfter", ZValue::U32(600)),
            ("Step", ZValue::from("lock")),
            ("SuspendWaiting", ZValue::Bool(true)),
            ("Blocked", ZValue::from(vec!["sleep".to_owned()])),
        ]);
        assert_eq!(
            idle_json(&p),
            json!({
                "lockAfter": 180, "screenOffAfter": null, "suspendAfter": 600,
                "step": "lock", "suspendWaiting": true, "blocked": ["sleep"],
            })
        );
    }

    #[test]
    fn missing_properties_read_as_off() {
        assert_eq!(
            idle_json(&HashMap::new()),
            json!({
                "lockAfter": null, "screenOffAfter": null, "suspendAfter": null,
                "step": "", "suspendWaiting": false, "blocked": [],
            })
        );
    }
}
