//! Screen sharing: while a screencast runs, the attention router shows no
//! toasts (`Notifications::set_sharing`).
//!
//! Hyprland reports each share on its event socket as
//! `screencast>>STATE,OWNER` (`STATE` 1 when it starts and 0 when it stops,
//! `OWNER` 0 for a monitor and 1 for a window). Each capturing client
//! reports its own start and stop, so two shares at once give two starts,
//! and the screen counts as shared until both have stopped: [`Screencasts`]
//! counts them. Losing the socket (the compositor going away) ends every
//! share, and so does reconnecting, since a new compositor has none.
//!
//! The project service owns the event stream; [`run`] sits in front of it,
//! reading screencast events and passing everything on untouched, so
//! neither feature has to know about the other.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::hypr::events::Signal;
use crate::notifications::Notifications;

/// How many screencasts run, from Hyprland's events.
#[derive(Debug, Default)]
pub struct Screencasts {
    active: u32,
}

impl Screencasts {
    /// Whether the screen is shared now.
    pub fn sharing(&self) -> bool {
        self.active > 0
    }

    /// Takes one signal into account. Returns the new sharing state if it
    /// changed.
    pub fn apply(&mut self, signal: &Signal) -> Option<bool> {
        let before = self.sharing();
        match signal {
            Signal::Connected | Signal::Disconnected => self.active = 0,
            Signal::Event(event) if event.name == "screencast" => {
                match event.data.split(',').next().map(str::trim) {
                    Some("1") => self.active = self.active.saturating_add(1),
                    // A stop with no start counted (strata-core started
                    // during a share) cannot take the count below zero.
                    Some("0") => self.active = self.active.saturating_sub(1),
                    _ => tracing::debug!("unknown screencast event {:?}", event.data),
                }
            }
            Signal::Event(_) => {}
        }
        (self.sharing() != before).then_some(self.sharing())
    }
}

/// Relays Hyprland's signals from `signals` to `forward`, telling `router`
/// when sharing starts and stops. Returns when either side goes away.
pub async fn run(
    mut signals: mpsc::Receiver<Signal>,
    forward: mpsc::Sender<Signal>,
    router: Arc<Notifications>,
) {
    let mut casts = Screencasts::default();
    while let Some(signal) = signals.recv().await {
        if let Some(sharing) = casts.apply(&signal) {
            router.set_sharing(sharing);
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

    #[test]
    fn one_share_starts_and_stops() {
        let mut c = Screencasts::default();
        assert_eq!(c.apply(&cast("1,0")), Some(true));
        assert_eq!(c.apply(&cast("0,0")), Some(false));
        assert!(!c.sharing());
    }

    #[test]
    fn overlapping_shares_end_with_the_last() {
        let mut c = Screencasts::default();
        assert_eq!(c.apply(&cast("1,0")), Some(true));
        // A window share on top of the monitor share.
        assert_eq!(c.apply(&cast("1,1")), None);
        assert_eq!(c.apply(&cast("0,0")), None);
        assert!(c.sharing());
        assert_eq!(c.apply(&cast("0,1")), Some(false));
    }

    #[test]
    fn a_stray_stop_does_not_hide_the_next_share() {
        let mut c = Screencasts::default();
        // strata-core started during a share: its stop has no start.
        assert_eq!(c.apply(&cast("0,0")), None);
        assert_eq!(c.apply(&cast("1,0")), Some(true));
        assert_eq!(c.apply(&cast("0,0")), Some(false));
    }

    #[test]
    fn losing_the_compositor_ends_every_share() {
        let mut c = Screencasts::default();
        c.apply(&cast("1,0"));
        c.apply(&cast("1,1"));
        assert_eq!(c.apply(&Signal::Disconnected), Some(false));
        assert_eq!(c.apply(&Signal::Connected), None);
        c.apply(&cast("1,0"));
        assert_eq!(c.apply(&Signal::Connected), Some(false));
    }

    #[test]
    fn other_events_and_garbage_change_nothing() {
        let mut c = Screencasts::default();
        let other = Signal::Event(Event {
            name: "openwindow".into(),
            data: "1,0".into(),
        });
        assert_eq!(c.apply(&other), None);
        assert_eq!(c.apply(&cast("")), None);
        assert_eq!(c.apply(&cast("yes,0")), None);
        assert!(!c.sharing());
    }

    #[tokio::test]
    async fn relays_everything_and_tells_the_router() {
        let hub = Arc::new(crate::state::StateHub::new());
        let router =
            Notifications::new(crate::store::Store::open_in_memory().unwrap(), hub.clone())
                .unwrap();
        let (tx, rx) = mpsc::channel(8);
        let (forward, mut out) = mpsc::channel(8);
        let task = tokio::spawn(run(rx, forward, router));
        let sharing = || hub.snapshot().parts["notifications"]["sharing"].clone();

        tx.send(Signal::Connected).await.unwrap();
        tx.send(cast("1,0")).await.unwrap();
        assert_eq!(out.recv().await, Some(Signal::Connected));
        assert_eq!(out.recv().await, Some(cast("1,0")));
        assert_eq!(sharing(), serde_json::json!(true));

        tx.send(Signal::Disconnected).await.unwrap();
        assert_eq!(out.recv().await, Some(Signal::Disconnected));
        assert_eq!(sharing(), serde_json::json!(false));

        drop(tx);
        task.await.unwrap();
    }
}
