//! The keys just pressed (#495): while a recording or a share shows them,
//! the `keys` part carries each of strata's binds as it runs, so the shell's
//! pill (shell/osd/KeysOsd.qml) puts the chord in the video.
//!
//! Hyprland takes its binds before any client, so the keys come from the
//! binds themselves: the home-manager module renders each
//! `programs.strata.binds` entry with a Super, Alt or Ctrl modifier as a
//! Lua function that first sends Hyprland's `event` dispatcher, which
//! Hyprland writes to its event socket as
//! `custom>>strata-key>>ALT+SHIFT+H>>move-column-left`: the combo and the
//! bind's name (nix/hm/hyprland.nix). Plain typing never reaches a bind, so
//! it is never seen; a bind with no such modifier (the volume keys) sends
//! nothing.
//!
//! What shows them is a pick: the share picker's Keys chip
//! ([`crate::share::Shares::on_keys`]), for a recording's pick or an app's.
//! A pick that chose a screen, a project or a region with the chip on
//! starts a showing, placed there. A window is never one: a window capture
//! takes the window's own buffer, not the pill over it. A share an app
//! remembered (a restore token) skips the picker, so it never shows keys.
//!
//! A showing lasts as long as its screencast. Hyprland says only that a
//! screencast started or stopped (`screencast>>STATE,OWNER`), not whose, so
//! each showing notes how many ran when it was picked: it is live once
//! more run, and over once no more than that run again. One whose
//! screencast does not start within [`LIVE_WAIT`] (the app or the recorder
//! gave up) is over too. Two shares at once can end the wrong one's
//! showing first: that errs towards hiding.
//!
//! Nothing is shown while the session is locked, and a lock clears the
//! chord shown. The shell merges repeats and times each chord out.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::hypr::events::Signal;
use crate::logind::LockSink;
use crate::state::StateHub;

/// How long a showing waits for its screencast to start.
pub const LIVE_WAIT: Duration = Duration::from_secs(30);
/// The custom event's tag.
const TAG: &str = "strata-key";
/// The longest combo or name taken from an event.
const MAX_LEN: usize = 64;

/// A pressed bind, as the custom event gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    /// Hyprland's modifiers and key, `+`-joined: `ALT+SHIFT+H`.
    pub combo: String,
    /// The bind's name in `programs.strata.binds`.
    pub name: String,
}

impl Chord {
    /// The chord in `data` (`strata-key>>COMBO>>NAME`, a `custom` event's
    /// data), if it is one. Anything local can send a custom event, so
    /// only a short combo and name of plain characters are taken.
    pub fn parse(data: &str) -> Option<Self> {
        let rest = data.strip_prefix(TAG)?.strip_prefix(">>")?;
        let (combo, name) = rest.split_once(">>")?;
        let plain = |s: &str, extra: &[char]| {
            !s.is_empty()
                && s.len() <= MAX_LEN
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
        };
        if !plain(combo, &['+', '_']) || !plain(name, &['-', '_', '.']) {
            return None;
        }
        Some(Self {
            combo: combo.to_owned(),
            name: name.to_owned(),
        })
    }
}

/// Where a pick shows the keys, for the shell: `{"screen": NAME}`,
/// `{"project": ID}`, or a region, `{"screen", "x", "y", "width",
/// "height"}` (relative to the screen).
pub type Place = Value;

struct Showing {
    id: u64,
    place: Place,
    recording: bool,
    /// Screencasts running when it was picked.
    base: u32,
    /// Its screencast has started.
    live: bool,
}

#[derive(Default)]
struct Inner {
    locked: bool,
    casts: u32,
    next: u64,
    showings: Vec<Showing>,
    /// Counts the chords shown, so the shell sees a repeat.
    seq: u64,
    chord: Option<Chord>,
}

/// The keys service. Publishes the `keys` part:
/// `{"place": Place|null, "seq": N, "chord": {"combo", "name"}|null}`.
pub struct Keys {
    hub: Arc<StateHub>,
    inner: Mutex<Inner>,
    live_wait: Duration,
}

impl Keys {
    pub fn new(hub: Arc<StateHub>) -> Arc<Self> {
        Self::with_wait(hub, LIVE_WAIT)
    }

    pub fn with_wait(hub: Arc<StateHub>, live_wait: Duration) -> Arc<Self> {
        let keys = Arc::new(Self {
            hub,
            inner: Mutex::new(Inner::default()),
            live_wait,
        });
        keys.publish(&keys.inner());
        keys
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A pick chose `place` with the Keys chip on: show the keys there
    /// while its screencast runs. `recording`: the pick is strata's own
    /// recording's, whose place wins over an app's.
    pub fn show(self: &Arc<Self>, place: Place, recording: bool) {
        let id = {
            let mut inner = self.inner();
            inner.next += 1;
            let id = inner.next;
            let base = inner.casts;
            // A chord from an earlier showing is not this one's.
            if inner.showings.is_empty() {
                inner.chord = None;
            }
            inner.showings.push(Showing {
                id,
                place,
                recording,
                base,
                live: false,
            });
            self.publish(&inner);
            id
        };
        let keys = Arc::downgrade(self);
        let wait = self.live_wait;
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            if let Some(keys) = keys.upgrade() {
                let mut inner = keys.inner();
                let before = inner.showings.len();
                inner.showings.retain(|s| s.id != id || s.live);
                if inner.showings.len() != before {
                    ended(&mut inner);
                    keys.publish(&inner);
                }
            }
        });
    }

    /// Follows one of Hyprland's signals: screencasts and pressed binds.
    pub fn signal(&self, signal: &Signal) {
        let Signal::Event(event) = signal else {
            return;
        };
        match event.name.as_str() {
            "screencast" => match event.data.split(',').next().map(str::trim) {
                Some("1") => self.cast_started(),
                Some("0") => self.cast_stopped(),
                _ => {}
            },
            "custom" => {
                if let Some(chord) = Chord::parse(&event.data) {
                    self.pressed(chord);
                }
            }
            _ => {}
        }
    }

    fn cast_started(&self) {
        let mut inner = self.inner();
        inner.casts += 1;
        let casts = inner.casts;
        for s in inner.showings.iter_mut() {
            if casts > s.base {
                s.live = true;
            }
        }
    }

    fn cast_stopped(&self) {
        let mut inner = self.inner();
        inner.casts = inner.casts.saturating_sub(1);
        let casts = inner.casts;
        let before = inner.showings.len();
        inner.showings.retain(|s| !(s.live && casts <= s.base));
        if inner.showings.len() != before {
            ended(&mut inner);
            self.publish(&inner);
        }
    }

    /// A bind ran: shown if something shows the keys and the session is
    /// not locked, else dropped.
    pub fn pressed(&self, chord: Chord) {
        let mut inner = self.inner();
        if inner.locked || inner.showings.is_empty() {
            return;
        }
        inner.seq += 1;
        inner.chord = Some(chord);
        self.publish(&inner);
    }

    /// Follows the lock: nothing is shown while locked.
    pub fn lock_sink(self: &Arc<Self>) -> LockSink {
        let keys = self.clone();
        Box::new(move |locked| {
            let mut inner = keys.inner();
            inner.locked = locked;
            if locked {
                inner.chord = None;
            }
            keys.publish(&inner);
        })
    }

    fn publish(&self, inner: &Inner) {
        // strata's own recording first, else the latest pick.
        let place = inner
            .showings
            .iter()
            .rev()
            .find(|s| s.recording)
            .or_else(|| inner.showings.last())
            .map(|s| s.place.clone());
        let chord = match (&place, &inner.chord) {
            (Some(_), Some(c)) if !inner.locked => {
                json!({ "combo": c.combo, "name": c.name })
            }
            _ => Value::Null,
        };
        self.hub.set(
            "keys",
            json!({
                "place": place.filter(|_| !inner.locked),
                "seq": inner.seq,
                "chord": chord,
            }),
        );
    }
}

/// After a showing ended: with none left, the last chord goes.
fn ended(inner: &mut Inner) {
    if inner.showings.is_empty() {
        inner.chord = None;
    }
}

/// Relays Hyprland's signals from `signals` to `forward`, telling `keys`
/// of each on the way. Returns when either side goes away.
pub async fn run(
    mut signals: mpsc::Receiver<Signal>,
    forward: mpsc::Sender<Signal>,
    keys: Arc<Keys>,
) {
    while let Some(signal) = signals.recv().await {
        keys.signal(&signal);
        if forward.send(signal).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
