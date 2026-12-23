//! Hyprland's `hyprland_global_shortcuts_v1`: strata-core registers each
//! approved shortcut (app id [`APP`], id its name), and Hyprland sends
//! `pressed` and `released` when a `global` bind for it goes down and up.
//! The same protocol the shell's overlay key uses, through Quickshell.
//!
//! A thread of its own holds the Wayland connection and blocks reading
//! events; requests are sent from any thread (wayland-client's proxies are
//! thread-safe) and flushed at once. When the connection goes (Hyprland
//! restarted, or no Wayland yet) it tries again every few seconds and
//! registers everything again.
//!
//! The socket is `WAYLAND_DISPLAY`'s; strata-core may start before the
//! session has exported it, so without it the socket Hyprland wrote in its
//! instance's `hyprland.lock` (pid, then socket name) is used.

use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::mpsc;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_hyprland::global_shortcuts::v1::client::hyprland_global_shortcut_v1::{
    self, HyprlandGlobalShortcutV1,
};
use wayland_protocols_hyprland::global_shortcuts::v1::client::hyprland_global_shortcuts_manager_v1::HyprlandGlobalShortcutsManagerV1;

use super::{Keys, APP};
use crate::hypr::Locator;

const RETRY: Duration = Duration::from_secs(3);

/// What the thread sends out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A key going down (`true`) or up, for the shortcut `name`, at a
    /// monotonic time in milliseconds.
    Key(u64, bool, u64),
    /// Registered with Hyprland (`true`), or the connection went.
    Registered(bool),
}

struct Registered {
    description: String,
    trigger: String,
    proxy: Option<HyprlandGlobalShortcutV1>,
}

#[derive(Default)]
struct Shared {
    live: Option<(
        Connection,
        HyprlandGlobalShortcutsManagerV1,
        QueueHandle<State>,
    )>,
    registered: BTreeMap<u64, Registered>,
}

struct State {
    tx: mpsc::UnboundedSender<Event>,
}

pub struct Wayland {
    shared: Arc<Mutex<Shared>>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn send(
    live: &(
        Connection,
        HyprlandGlobalShortcutsManagerV1,
        QueueHandle<State>,
    ),
    name: u64,
    r: &Registered,
) -> HyprlandGlobalShortcutV1 {
    let (_, manager, qh) = live;
    manager.register_shortcut(
        name.to_string(),
        APP.to_owned(),
        r.description.clone(),
        r.trigger.clone(),
        qh,
        name,
    )
}

impl Wayland {
    /// Starts the thread. Key events, and the connection coming and
    /// going, come out of the receiver.
    pub fn start(locator: Locator) -> (Arc<Self>, mpsc::UnboundedReceiver<Event>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let thread_shared = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("strata-shortcuts".into())
            .spawn(move || run(thread_shared, tx, locator));
        if let Err(err) = spawned {
            tracing::warn!("shortcuts: cannot start the Wayland thread: {err}; app shortcuts get no key presses");
        }
        (Arc::new(Self { shared }), rx)
    }
}

impl Keys for Wayland {
    fn register(&self, name: u64, description: &str, trigger: &str) {
        let mut shared = lock(&self.shared);
        if let Some(old) = shared.registered.remove(&name) {
            if let Some(p) = old.proxy {
                p.destroy();
            }
        }
        let mut r = Registered {
            description: description.to_owned(),
            trigger: trigger.to_owned(),
            proxy: None,
        };
        if let Some(live) = &shared.live {
            r.proxy = Some(send(live, name, &r));
            let _ = live.0.flush();
        }
        shared.registered.insert(name, r);
    }

    fn unregister(&self, name: u64) {
        let mut shared = lock(&self.shared);
        if let Some(old) = shared.registered.remove(&name) {
            if let Some(p) = old.proxy {
                p.destroy();
                if let Some(live) = &shared.live {
                    let _ = live.0.flush();
                }
            }
        }
    }

    fn connected(&self) -> bool {
        lock(&self.shared).live.is_some()
    }
}

fn run(shared: Arc<Mutex<Shared>>, tx: mpsc::UnboundedSender<Event>, locator: Locator) {
    let mut logged = false;
    loop {
        if tx.is_closed() {
            return;
        }
        match connect(&shared, &locator) {
            Ok((conn, mut queue)) => {
                logged = false;
                tracing::info!("shortcuts: registered with Hyprland's global shortcuts");
                let _ = tx.send(Event::Registered(true));
                let mut state = State { tx: tx.clone() };
                let err = loop {
                    if let Err(err) = queue.blocking_dispatch(&mut state) {
                        break err;
                    }
                };
                tracing::warn!("shortcuts: Wayland connection lost: {err}; retrying");
                let mut s = lock(&shared);
                s.live = None;
                for r in s.registered.values_mut() {
                    r.proxy = None;
                }
                drop(s);
                drop(conn);
                let _ = tx.send(Event::Registered(false));
            }
            Err(err) => {
                if !logged {
                    tracing::warn!(
                        "shortcuts: no Hyprland global shortcuts ({err}); app shortcuts get no key presses until it is there"
                    );
                    logged = true;
                }
            }
        }
        std::thread::sleep(RETRY);
    }
}

/// `WAYLAND_DISPLAY`'s socket, or else Hyprland's own. Project time's idle
/// watcher (`project::idle`) connects the same way.
pub(crate) fn open(locator: &Locator) -> Result<Connection, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Connection::connect_to_env().map_err(|e| e.to_string());
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("no XDG_RUNTIME_DIR")?;
    let dir = locator.dir().map_err(|e| e.to_string())?;
    let lock = std::fs::read_to_string(dir.join("hyprland.lock"))
        .map_err(|e| format!("no WAYLAND_DISPLAY, and no hyprland.lock: {e}"))?;
    let name = socket_name(&lock).ok_or("no WAYLAND_DISPLAY, and no socket in hyprland.lock")?;
    let stream =
        UnixStream::connect(Path::new(&runtime).join(name)).map_err(|e| format!("{name}: {e}"))?;
    Connection::from_socket(stream).map_err(|e| e.to_string())
}

/// The socket name in a `hyprland.lock`: its second line.
fn socket_name(lock: &str) -> Option<&str> {
    let name = lock.lines().nth(1)?.trim();
    (!name.is_empty() && !name.contains('/')).then_some(name)
}

fn connect(
    shared: &Mutex<Shared>,
    locator: &Locator,
) -> Result<(Connection, wayland_client::EventQueue<State>), String> {
    let conn = open(locator)?;
    let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let manager: HyprlandGlobalShortcutsManagerV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let mut s = lock(shared);
    let live = (conn.clone(), manager, qh);
    let names: Vec<u64> = s.registered.keys().copied().collect();
    for name in names {
        let proxy = send(&live, name, &s.registered[&name]);
        if let Some(r) = s.registered.get_mut(&name) {
            r.proxy = Some(proxy);
        }
    }
    conn.flush().map_err(|e| e.to_string())?;
    s.live = Some(live);
    Ok((conn, queue))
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

impl Dispatch<HyprlandGlobalShortcutsManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &HyprlandGlobalShortcutsManagerV1,
        _: <HyprlandGlobalShortcutsManagerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn millis(hi: u32, lo: u32, nsec: u32) -> u64 {
    let secs = ((hi as u64) << 32) | lo as u64;
    secs.saturating_mul(1000) + nsec as u64 / 1_000_000
}

impl Dispatch<HyprlandGlobalShortcutV1, u64> for State {
    fn event(
        state: &mut Self,
        _: &HyprlandGlobalShortcutV1,
        event: hyprland_global_shortcut_v1::Event,
        name: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let sent = match event {
            hyprland_global_shortcut_v1::Event::Pressed {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => Event::Key(*name, true, millis(tv_sec_hi, tv_sec_lo, tv_nsec)),
            hyprland_global_shortcut_v1::Event::Released {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => Event::Key(*name, false, millis(tv_sec_hi, tv_sec_lo, tv_nsec)),
            _ => return,
        };
        let _ = state.tx.send(sent);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_in_milliseconds() {
        assert_eq!(super::millis(0, 12, 345_678_901), 12_345);
        assert_eq!(super::millis(1, 0, 0), (1u64 << 32) * 1000);
    }

    #[test]
    fn socket_from_the_lock_file() {
        assert_eq!(super::socket_name("1952\nwayland-1\n"), Some("wayland-1"));
        assert_eq!(super::socket_name("1952\n"), None);
        assert_eq!(super::socket_name("1952\n../x/y\n"), None);
    }
}
