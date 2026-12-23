//! Idle, for project time ([`time`](super::time)): Hyprland's
//! `ext_idle_notifier_v1`, asked for an input-only notification
//! (`get_input_idle_notification`, version 2), so idle inhibitors (a
//! playing video) are ignored and only input counts as being there.
//!
//! A thread of its own holds the Wayland connection, as the app shortcuts'
//! does ([`crate::portal::shortcuts::wayland`], whose socket lookup it
//! shares). It sends `true` when there has been no input for
//! [`IDLE_AFTER_MS`](super::time::IDLE_AFTER_MS) and `false` on the next
//! input. When the connection goes it sends `false` (nobody is known to be
//! away) and tries again every few seconds.

use std::time::Duration;

use tokio::sync::mpsc;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

use crate::hypr::Locator;
use crate::portal::shortcuts::wayland::open;

const RETRY: Duration = Duration::from_secs(3);

struct State {
    tx: mpsc::UnboundedSender<bool>,
}

/// Starts the thread; idle (`true`) and back (`false`) come out of the
/// receiver.
pub fn start(locator: Locator) -> mpsc::UnboundedReceiver<bool> {
    let (tx, rx) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new()
        .name("strata-idle".into())
        .spawn(move || run(tx, locator));
    if let Err(err) = spawned {
        tracing::warn!(
            "project time: cannot start the idle thread: {err}; idle time counts until the lock"
        );
    }
    rx
}

fn run(tx: mpsc::UnboundedSender<bool>, locator: Locator) {
    let mut logged = false;
    loop {
        if tx.is_closed() {
            return;
        }
        match connect(&locator) {
            Ok((conn, mut queue, notification)) => {
                logged = false;
                tracing::info!("project time: following Hyprland's input idle notification");
                let mut state = State { tx: tx.clone() };
                let err = loop {
                    if let Err(err) = queue.blocking_dispatch(&mut state) {
                        break err;
                    }
                };
                tracing::warn!("project time: Wayland connection lost: {err}; retrying");
                drop(notification);
                drop(conn);
                let _ = tx.send(false);
            }
            Err(err) => {
                if !logged {
                    tracing::warn!(
                        "project time: no input idle notification ({err}); idle time counts until the lock"
                    );
                    logged = true;
                }
            }
        }
        std::thread::sleep(RETRY);
    }
}

fn connect(
    locator: &Locator,
) -> Result<
    (
        Connection,
        wayland_client::EventQueue<State>,
        ExtIdleNotificationV1,
    ),
    String,
> {
    let conn = open(locator)?;
    let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    // Version 2 is the first with the input-only notification.
    let notifier: ExtIdleNotifierV1 = globals
        .bind(&qh, 2..=2, ())
        .map_err(|e| format!("ext_idle_notifier_v1 version 2: {e}"))?;
    let seat: WlSeat = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| format!("wl_seat: {e}"))?;
    let timeout = super::time::IDLE_AFTER_MS as u32;
    let notification = notifier.get_input_idle_notification(timeout, &seat, &qh, ());
    conn.flush().map_err(|e| e.to_string())?;
    Ok((conn, queue, notification))
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: <WlSeat as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let idle = match event {
            ext_idle_notification_v1::Event::Idled => true,
            ext_idle_notification_v1::Event::Resumed => false,
            _ => return,
        };
        let _ = state.tx.send(idle);
    }
}
