//! XDG activation tokens (`xdg_activation_v1`, #339), for the app a
//! notification click goes to. An app that presents its window with the
//! token it was given is focused by Hyprland when `misc:focus_on_activate`
//! is on (the hm module turns it on). Without a token it may not be: the
//! window stays on its workspace, perhaps marked urgent.
//!
//! The portal passes the token in `platform-data` (`activation-token`, and
//! `desktop-startup-id` for GTK 3), and the fdo server emits it as
//! `ActivationToken` before `ActionInvoked` (Notifications spec 1.3).
//!
//! strata-core has no surface and no input serial to give, so the token
//! names only the app. Hyprland does not ask for either. A compositor that
//! does may hand out a token it then ignores, which is no worse than none.
//!
//! A thread of its own holds the Wayland connection, as the app shortcuts'
//! does ([`crate::portal::shortcuts::wayland`], whose socket lookup it
//! shares). The connection stays open, as a compositor may drop a client's
//! tokens when it disconnects. When the connection goes,
//! the thread tries again every few seconds. Until it is back there are no
//! tokens, and activations go out without one.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::oneshot;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

use crate::hypr::Locator;
use crate::portal::shortcuts::wayland::open;

/// Gets a token for the app with this id (if known). `None` when there is
/// none to be had: no compositor, or no answer in time.
pub type Tokens = Arc<
    dyn Fn(Option<String>) -> Pin<Box<dyn Future<Output = Option<String>> + Send>> + Send + Sync,
>;

const RETRY: Duration = Duration::from_secs(3);
/// How long a click waits for its token before going on without one. The
/// fdo server's signals wait behind it, so it is short: Hyprland answers
/// in one round trip.
const WAIT: Duration = Duration::from_millis(200);

/// Where a token's `done` goes.
type Pending = Mutex<Option<oneshot::Sender<String>>>;

struct Live {
    conn: Connection,
    manager: XdgActivationV1,
    qh: QueueHandle<State>,
}

type Shared = Arc<Mutex<Option<Live>>>;

struct State;

fn lock(shared: &Mutex<Option<Live>>) -> MutexGuard<'_, Option<Live>> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the thread, and gives what asks it for tokens.
pub fn start(locator: Locator) -> Tokens {
    let shared: Shared = Arc::default();
    let thread_shared = shared.clone();
    let spawned = std::thread::Builder::new()
        .name("strata-activation".into())
        .spawn(move || run(thread_shared, locator));
    if let Err(err) = spawned {
        tracing::warn!(
            "activation: cannot start the Wayland thread: {err}; notification clicks carry no activation token"
        );
    }
    Arc::new(move |app_id| {
        let shared = shared.clone();
        Box::pin(async move { token(&shared, app_id.as_deref()).await })
    })
}

async fn token(shared: &Mutex<Option<Live>>, app_id: Option<&str>) -> Option<String> {
    let rx = {
        let live = lock(shared);
        let live = live.as_ref()?;
        let (tx, rx) = oneshot::channel();
        let token = live
            .manager
            .get_activation_token(&live.qh, Mutex::new(Some(tx)));
        if let Some(app_id) = app_id.filter(|a| !a.is_empty()) {
            token.set_app_id(app_id.to_owned());
        }
        token.commit();
        live.conn.flush().ok()?;
        rx
    };
    match tokio::time::timeout(WAIT, rx).await {
        Ok(Ok(token)) => Some(token),
        _ => {
            tracing::debug!("activation: no token from the compositor in time");
            None
        }
    }
}

fn run(shared: Shared, locator: Locator) {
    let mut logged = false;
    loop {
        if Arc::strong_count(&shared) == 1 {
            // Nobody can ask any more.
            return;
        }
        match connect(&locator) {
            Ok((live, mut queue)) => {
                logged = false;
                tracing::info!("activation: connected to the compositor's xdg_activation_v1");
                *lock(&shared) = Some(live);
                let mut state = State;
                let err = loop {
                    if let Err(err) = queue.blocking_dispatch(&mut state) {
                        break err;
                    }
                };
                tracing::warn!("activation: Wayland connection lost: {err}; retrying");
                *lock(&shared) = None;
            }
            Err(err) => {
                if !logged {
                    tracing::warn!(
                        "activation: no xdg_activation_v1 ({err}); notification clicks carry no activation token until it is there"
                    );
                    logged = true;
                }
            }
        }
        std::thread::sleep(RETRY);
    }
}

fn connect(locator: &Locator) -> Result<(Live, wayland_client::EventQueue<State>), String> {
    let conn = open(locator)?;
    let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let manager: XdgActivationV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    conn.flush().map_err(|e| e.to_string())?;
    Ok((Live { conn, manager, qh }, queue))
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: <XdgActivationV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationTokenV1, Pending> for State {
    fn event(
        _: &mut Self,
        proxy: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        pending: &Pending,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            if let Some(tx) = pending.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = tx.send(token);
            }
            // The token outlives the object that asked for it.
            proxy.destroy();
        }
    }
}

/// How long a token handed to an app counts as the user's click, for
/// Projects1's `Show` and `OpenTerminal` ([`crate::project::bus`]).
pub const GIVEN_FOR: Duration = Duration::from_secs(10);
/// Tokens remembered at once; the oldest goes first.
const GIVEN_MAX: usize = 64;

/// The tokens handed to apps, each with the app it was made for: what an
/// app may show as proof that the user just clicked something of its.
#[derive(Default)]
pub struct Given {
    list: Mutex<std::collections::VecDeque<(String, String, std::time::Instant)>>,
}

impl Given {
    pub fn record(&self, token: &str, app: &str) {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if list.len() >= GIVEN_MAX {
            list.pop_front();
        }
        list.push_back((token.to_owned(), app.to_owned(), std::time::Instant::now()));
    }

    /// Whether `token` was handed to `app` within [`GIVEN_FOR`]. A token is
    /// good once: its own app spends it here. Another app's try leaves it,
    /// so it cannot spend the click of the app it was made for.
    pub fn take(&self, token: &str, app: &str) -> bool {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = list.iter().position(|(t, a, _)| t == token && a == app) else {
            return false;
        };
        let (_, _, when) = list.remove(at).expect("the position is in the list");
        when.elapsed() < GIVEN_FOR
    }
}

/// `tokens`, recording in `given` each token made for an app.
pub fn recorded(tokens: Tokens, given: Arc<Given>) -> Tokens {
    Arc::new(move |app_id: Option<String>| {
        let tokens = tokens.clone();
        let given = given.clone();
        Box::pin(async move {
            let token = tokens(app_id.clone()).await;
            if let (Some(t), Some(app)) = (&token, app_id.filter(|a| !a.is_empty())) {
                given.record(t, &app);
            }
            token
        })
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    #[test]
    fn a_given_token_is_good_once_and_only_for_its_app() {
        let given = super::Given::default();
        given.record("t1", "org.example.A");
        given.record("t2", "org.example.A");
        assert!(!given.take("t1", "org.example.B"));
        // Another app's try does not spend it.
        assert!(given.take("t1", "org.example.A"));
        assert!(!given.take("t1", "org.example.A"));
        assert!(given.take("t2", "org.example.A"));
        assert!(!given.take("t2", "org.example.A"));
        assert!(!given.take("never", "org.example.A"));
    }

    #[tokio::test]
    async fn recorded_tokens_name_their_app() {
        let given = Arc::new(super::Given::default());
        let tokens: super::Tokens =
            Arc::new(|app| Box::pin(async move { app.map(|a| format!("tok-{a}")) }));
        let tokens = super::recorded(tokens, given.clone());
        assert_eq!(tokens(Some("a.b".into())).await.as_deref(), Some("tok-a.b"));
        assert_eq!(tokens(None).await, None);
        assert!(given.take("tok-a.b", "a.b"));
    }

    #[tokio::test]
    async fn no_compositor_no_token() {
        let shared = super::Shared::default();
        assert_eq!(super::token(&shared, Some("org.example.App")).await, None);
    }
}
