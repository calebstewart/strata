//! Keeps Hyprland in a submap exactly while a special workspace is shown.
//!
//! `Esc` returns from comms or research, but a global `Escape` bind would
//! break every app, so the bind lives in a submap. Entering that submap from
//! the toggle binds would be fragile: a space can also be closed by clicking
//! a normal workspace, by the palette or by another bind, and every one of
//! those would leave the user in a submap whose binds do not match what is on
//! screen. Instead the daemon follows `activespecialv2` events, the one
//! signal that every way of opening and closing a space produces, and sets
//! the submap to match. The module also renders every strata bind inside the
//! submaps, so the keys keep working while one is active.

use std::collections::{BTreeMap, HashMap};

use tokio::sync::mpsc;

use crate::hypr::events::{Event, Signal};
use crate::hypr::{Dispatch, Hypr};

/// What the tracker wants Hyprland's submap to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    Enter(String),
    Reset,
}

/// Which special workspace is shown on each monitor, and the submap that
/// follows from it.
pub struct Tracker {
    submaps: BTreeMap<String, String>,
    /// Monitor -> its shown special workspace (only ones with a submap).
    shown: HashMap<String, String>,
    /// The submap last asked for; `None` when none of ours is active.
    current: Option<String>,
}

impl Tracker {
    pub fn new(submaps: BTreeMap<String, String>) -> Self {
        Self {
            submaps,
            shown: HashMap::new(),
            current: None,
        }
    }

    /// Whether `name` is one of the submaps this daemon manages.
    pub fn is_ours(&self, name: &str) -> bool {
        self.submaps.values().any(|s| s == name)
    }

    /// Forgets what was sent (after a reconnect Hyprland is a new instance).
    pub fn forget(&mut self) {
        self.shown.clear();
        self.current = None;
    }

    /// The submap that should be active, given what is shown. Deterministic
    /// when two monitors each show a space: the alphabetically first.
    fn desired(&self) -> Option<String> {
        self.shown
            .values()
            .filter_map(|ws| self.submaps.get(ws))
            .min()
            .cloned()
    }

    /// The change an event calls for, if any. `activespecialv2` carries
    /// `workspace id,workspace name,monitor`; the name is empty when the
    /// monitor's special workspace was hidden.
    pub fn on_event(&mut self, event: &Event) -> Option<Want> {
        if event.name != "activespecialv2" {
            return None;
        }
        let mut fields = event.data.splitn(3, ',');
        let (_id, name, monitor) = (fields.next()?, fields.next()?, fields.next()?);
        if self.submaps.contains_key(name) {
            self.shown.insert(monitor.to_owned(), name.to_owned());
        } else {
            // Hidden, or a special workspace without a submap (a project's
            // parked windows): either way this monitor shows none of ours.
            self.shown.remove(monitor);
        }
        let desired = self.desired();
        if desired == self.current {
            return None;
        }
        self.current = desired.clone();
        Some(desired.map_or(Want::Reset, Want::Enter))
    }

    /// Undoes a `Want` that could not be delivered, so the next event tries
    /// again instead of assuming it worked.
    pub fn undo(&mut self, previous: Option<String>) {
        self.current = previous;
    }
}

impl Want {
    fn dispatch(&self) -> Dispatch {
        Dispatch::Submap {
            name: match self {
                Self::Enter(name) => Some(name.clone()),
                Self::Reset => None,
            },
        }
    }
}

/// Follows Hyprland's events for the daemon's lifetime.
pub async fn run(
    hypr: Hypr,
    submaps: BTreeMap<String, String>,
    mut signals: mpsc::Receiver<Signal>,
) {
    let mut tracker = Tracker::new(submaps);
    while let Some(signal) = signals.recv().await {
        match signal {
            Signal::Connected => {
                tracker.forget();
                // A daemon restarted while Hyprland sits in a submap of ours
                // finds one that matches nothing it knows; leave it, and the
                // next event takes over.
                if let Ok(reply) = hypr.request("submap").await {
                    if tracker.is_ours(reply.trim()) {
                        send(&hypr, &Want::Reset).await;
                    }
                }
            }
            Signal::Disconnected => tracker.forget(),
            Signal::Event(event) => {
                let previous = tracker.current.clone();
                if let Some(want) = tracker.on_event(&event) {
                    if !send(&hypr, &want).await {
                        tracker.undo(previous);
                    }
                }
            }
        }
    }
}

async fn send(hypr: &Hypr, want: &Want) -> bool {
    match hypr.dispatch(&want.dispatch()).await {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!("cannot set the submap: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests;
