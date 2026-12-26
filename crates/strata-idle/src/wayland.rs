//! Idle from Hyprland: one `ext_idle_notifier_v1.get_idle_notification`
//! (version 1) per enabled step. Version 1's notification honours Wayland
//! idle inhibitors: while one counts, Hyprland resets it (sending `resumed`
//! if it had fired) and runs no timer, and when the last one goes it counts
//! again from zero (Hyprland 0.57.2, `src/protocols/IdleNotify.cpp`).
//!
//! The connection is followed on the runtime with an `AsyncFd`, so "make
//! the notifications again" ([`Command::Recreate`]) needs no second thread.
//! Every new set of notifications has a generation, sent first as
//! [`Event::Fresh`], so the daemon ignores events still queued from the set
//! before it. A lost connection is tried again every 3 s; meanwhile no step
//! runs.

use std::io::ErrorKind;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::io::unix::AsyncFd;
use tokio::io::Interest;
use tokio::sync::mpsc;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

use crate::policy::Step;

const RETRY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A new set of notifications: none is idled.
    Fresh(u64),
    Idled(u64, Step),
    Resumed(u64, Step),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Recreate,
}

struct State {
    tx: mpsc::UnboundedSender<Event>,
    generation: u64,
}

/// Follows Hyprland for the daemon's lifetime.
pub async fn run(
    steps: Vec<(Step, u32)>,
    tx: mpsc::UnboundedSender<Event>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    if steps.is_empty() {
        tracing::info!("idle: every step is off; not following Hyprland");
        return;
    }
    let mut generation = 0u64;
    let mut logged = false;
    loop {
        match connect() {
            Ok(conn) => {
                logged = false;
                tracing::info!("idle: following Hyprland's idle notifications");
                let err = follow(&conn, &steps, &tx, &mut commands, &mut generation).await;
                tracing::warn!("idle: Wayland connection lost: {err}; retrying");
            }
            Err(err) => {
                if !logged {
                    tracing::warn!(
                        "idle: cannot reach Hyprland ({err}); nothing runs on idle until it can"
                    );
                    logged = true;
                }
            }
        }
        if tx.is_closed() {
            return;
        }
        tokio::time::sleep(RETRY).await;
        // Commands sent while disconnected are moot: a connection starts fresh.
        while commands.try_recv().is_ok() {}
    }
}

struct Fd(RawFd);

impl AsRawFd for Fd {
    fn as_raw_fd(&self) -> RawFd {
        self.0
    }
}

/// Makes a set of notifications, one per step.
fn make(
    queue: &EventQueue<State>,
    notifier: &ExtIdleNotifierV1,
    seat: &WlSeat,
    steps: &[(Step, u32)],
) -> Vec<ExtIdleNotificationV1> {
    let qh = queue.handle();
    steps
        .iter()
        .map(|(step, seconds)| {
            let ms = seconds.saturating_mul(1000);
            notifier.get_idle_notification(ms, seat, &qh, *step)
        })
        .collect()
}

async fn follow(
    conn: &Connection,
    steps: &[(Step, u32)],
    tx: &mpsc::UnboundedSender<Event>,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    generation: &mut u64,
) -> String {
    let (globals, mut queue) = match registry_queue_init::<State>(conn) {
        Ok(v) => v,
        Err(e) => return e.to_string(),
    };
    let qh = queue.handle();
    let notifier: ExtIdleNotifierV1 = match globals.bind(&qh, 1..=1, ()) {
        Ok(n) => n,
        Err(e) => return format!("no ext_idle_notifier_v1: {e}"),
    };
    let seat: WlSeat = match globals.bind(&qh, 1..=1, ()) {
        Ok(s) => s,
        Err(e) => return format!("no wl_seat: {e}"),
    };
    *generation += 1;
    let mut state = State {
        tx: tx.clone(),
        generation: *generation,
    };
    let _ = tx.send(Event::Fresh(*generation));
    let mut notifications = make(&queue, &notifier, &seat, steps);
    let raw = Fd(conn.backend().poll_fd().as_raw_fd());
    // SAFETY: the fd is the connection's socket, which `conn` keeps open
    // for longer than `fd` lives: both end with this function, `fd` first.
    let fd = match unsafe { AsyncFd::register_with_interest(raw, Interest::READABLE) } {
        Ok(fd) => fd,
        Err(e) => return e.to_string(),
    };
    loop {
        if let Err(e) = queue.dispatch_pending(&mut state) {
            return e.to_string();
        }
        if let Err(e) = conn.flush() {
            if !matches!(&e, wayland_client::backend::WaylandError::Io(io) if io.kind() == ErrorKind::WouldBlock)
            {
                return e.to_string();
            }
        }
        let Some(guard) = conn.prepare_read() else {
            continue;
        };
        tokio::select! {
            ready = fd.readable() => {
                let mut ready = match ready {
                    Ok(r) => r,
                    Err(e) => return e.to_string(),
                };
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(io)) if io.kind() == ErrorKind::WouldBlock => {
                        ready.clear_ready();
                    }
                    Err(e) => return e.to_string(),
                }
            }
            command = commands.recv() => {
                drop(guard);
                match command {
                    Some(Command::Recreate) => {
                        for n in notifications.drain(..) {
                            n.destroy();
                        }
                        *generation += 1;
                        state.generation = *generation;
                        let _ = tx.send(Event::Fresh(*generation));
                        notifications = make(&queue, &notifier, &seat, steps);
                    }
                    None => return "the daemon is stopping".into(),
                }
            }
        }
    }
}

/// `$WAYLAND_DISPLAY`, else the socket in Hyprland's `hyprland.lock` (a
/// user service may start before the session's environment is imported).
fn connect() -> Result<Connection, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Connection::connect_to_env().map_err(|e| e.to_string());
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("no XDG_RUNTIME_DIR")?;
    let dir = hypr_dir(Path::new(&runtime)).ok_or("no Hyprland instance")?;
    let lock = std::fs::read_to_string(dir.join("hyprland.lock"))
        .map_err(|e| format!("no WAYLAND_DISPLAY, and no hyprland.lock: {e}"))?;
    let name = socket_name(&lock).ok_or("no WAYLAND_DISPLAY, and no socket in hyprland.lock")?;
    let stream =
        UnixStream::connect(Path::new(&runtime).join(name)).map_err(|e| format!("{name}: {e}"))?;
    Connection::from_socket(stream).map_err(|e| e.to_string())
}

/// `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE`, else the newest
/// instance there.
fn hypr_dir(runtime: &Path) -> Option<PathBuf> {
    let base = runtime.join("hypr");
    if let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        return Some(base.join(sig));
    }
    std::fs::read_dir(&base)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("hyprland.lock").exists())
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// The socket name in a `hyprland.lock`: its second line.
fn socket_name(lock: &str) -> Option<&str> {
    let name = lock.lines().nth(1)?.trim();
    (!name.is_empty() && !name.contains('/')).then_some(name)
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

impl Dispatch<ExtIdleNotificationV1, Step> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        step: &Step,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            ext_idle_notification_v1::Event::Idled => Event::Idled(state.generation, *step),
            ext_idle_notification_v1::Event::Resumed => Event::Resumed(state.generation, *step),
            _ => return,
        };
        let _ = state.tx.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_is_the_lock_files_second_line() {
        assert_eq!(socket_name("1234\nwayland-1\n"), Some("wayland-1"));
        assert_eq!(socket_name("1234\n"), None);
        assert_eq!(socket_name("1234\n../x\n"), None);
    }
}
