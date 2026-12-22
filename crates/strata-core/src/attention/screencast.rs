//! Screen sharing: while a screencast runs, the attention router shows no
//! toasts (`Notifications::screencast`).
//!
//! Hyprland reports each share on its event socket as
//! `screencast>>STATE,OWNER` (`STATE` 1 when it starts and 0 when it stops,
//! `OWNER` 0 for a monitor and 1 for a window). Each capturing client
//! reports its own start and stop, so two shares at once give two starts,
//! and the router counts the screen as shared until both have stopped.
//!
//! Hyprland cannot be asked whether a share runs, so what is not known
//! errs towards hiding toasts:
//!
//! - The event socket dropping and coming back (a read error, Hyprland
//!   dropping a slow reader) keeps the count: the same compositor may well
//!   still be capturing. Only a connection to another Hyprland instance (a
//!   new socket directory: the compositor restarted) ends every share.
//! - A stop that never comes (the capturing client died without one)
//!   keeps toasts hidden until `strata notifications end-sharing`
//!   (`notifications.endSharing`).
//! - A share already running when strata-core starts goes unseen until it
//!   stops and starts again; its stop alone changes nothing.
//!
//! The project service owns the event stream; [`run`] sits in front of it,
//! reading screencast events and passing everything on untouched, so
//! neither feature has to know about the other.

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::hypr::events::Signal;
use crate::hypr::Locator;
use crate::notifications::{Notifications, Screencast};

/// Turns Hyprland's signals into screencast changes.
#[derive(Debug, Default)]
pub struct Watch {
    /// The socket directory of the Hyprland last connected to.
    instance: Option<PathBuf>,
}

impl Watch {
    /// The change `signal` makes, if any. `instance` gives the socket
    /// directory of the Hyprland just connected to (asked only on
    /// `Connected`; `None` if it cannot be told).
    pub fn change(
        &mut self,
        signal: &Signal,
        instance: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<Screencast> {
        match signal {
            Signal::Connected => {
                let now = instance()?;
                let before = self.instance.replace(now.clone());
                // Another compositor has none of the old one's shares.
                before.filter(|b| *b != now).map(|_| Screencast::AllEnded)
            }
            // The compositor may still be capturing: keep the count.
            Signal::Disconnected => None,
            Signal::Event(event) if event.name == "screencast" => {
                match event.data.split(',').next().map(str::trim) {
                    Some("1") => Some(Screencast::Started),
                    Some("0") => Some(Screencast::Stopped),
                    _ => {
                        tracing::debug!("unknown screencast event {:?}", event.data);
                        None
                    }
                }
            }
            Signal::Event(_) => None,
        }
    }
}

/// Relays Hyprland's signals from `signals` to `forward`, telling `router`
/// when screencasts start and stop. Returns when either side goes away.
pub async fn run(
    mut signals: mpsc::Receiver<Signal>,
    forward: mpsc::Sender<Signal>,
    router: Arc<Notifications>,
    locator: Locator,
) {
    let mut watch = Watch::default();
    while let Some(signal) = signals.recv().await {
        if let Some(change) = watch.change(&signal, || locator.dir().ok()) {
            router.screencast(change);
        }
        if forward.send(signal).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hypr::events::Event;

    fn cast(data: &str) -> Signal {
        Signal::Event(Event {
            name: "screencast".into(),
            data: data.into(),
        })
    }

    fn dir(name: &str) -> impl FnOnce() -> Option<PathBuf> + '_ {
        move || Some(PathBuf::from(name))
    }

    fn no_dir() -> Option<PathBuf> {
        panic!("asked for the instance on a signal other than Connected")
    }

    #[test]
    fn events_become_changes() {
        let mut w = Watch::default();
        assert_eq!(w.change(&cast("1,0"), no_dir), Some(Screencast::Started));
        assert_eq!(w.change(&cast("1,1"), no_dir), Some(Screencast::Started));
        assert_eq!(w.change(&cast("0,1"), no_dir), Some(Screencast::Stopped));
        let other = Signal::Event(Event {
            name: "openwindow".into(),
            data: "1,0".into(),
        });
        assert_eq!(w.change(&other, no_dir), None);
        assert_eq!(w.change(&cast(""), no_dir), None);
        assert_eq!(w.change(&cast("yes,0"), no_dir), None);
    }

    #[test]
    fn reconnecting_to_the_same_compositor_keeps_its_shares() {
        let mut w = Watch::default();
        assert_eq!(w.change(&Signal::Connected, dir("/hypr/a")), None);
        assert_eq!(w.change(&Signal::Disconnected, no_dir), None);
        assert_eq!(w.change(&Signal::Connected, dir("/hypr/a")), None);
        // Not knowing where it connected is no reason to end them either.
        assert_eq!(w.change(&Signal::Connected, || None), None);
        assert_eq!(w.change(&Signal::Connected, dir("/hypr/a")), None);
    }

    #[test]
    fn a_new_compositor_ends_every_share() {
        let mut w = Watch::default();
        w.change(&Signal::Connected, dir("/hypr/a"));
        assert_eq!(
            w.change(&Signal::Connected, dir("/hypr/b")),
            Some(Screencast::AllEnded)
        );
        assert_eq!(w.change(&Signal::Connected, dir("/hypr/b")), None);
    }

    #[tokio::test]
    async fn relays_everything_and_tells_the_router() {
        let hub = Arc::new(crate::state::StateHub::new());
        let router =
            Notifications::new(crate::store::Store::open_in_memory().unwrap(), hub.clone())
                .unwrap();
        let socket = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel(8);
        let (forward, mut out) = mpsc::channel(8);
        let task = tokio::spawn(run(
            rx,
            forward,
            router,
            Locator::Dir(socket.path().to_owned()),
        ));
        let sharing = || hub.snapshot().parts["notifications"]["sharing"].clone();

        tx.send(Signal::Connected).await.unwrap();
        tx.send(cast("1,0")).await.unwrap();
        assert_eq!(out.recv().await, Some(Signal::Connected));
        assert_eq!(out.recv().await, Some(cast("1,0")));
        assert_eq!(sharing(), serde_json::json!(true));

        // The socket drops and comes back: still shared.
        tx.send(Signal::Disconnected).await.unwrap();
        tx.send(Signal::Connected).await.unwrap();
        assert_eq!(out.recv().await, Some(Signal::Disconnected));
        assert_eq!(out.recv().await, Some(Signal::Connected));
        assert_eq!(sharing(), serde_json::json!(true));

        tx.send(cast("0,0")).await.unwrap();
        assert_eq!(out.recv().await, Some(cast("0,0")));
        assert_eq!(sharing(), serde_json::json!(false));

        drop(tx);
        task.await.unwrap();
    }
}
