//! The volume keys' sound (#422): a sound when the system volume changes,
//! so the user hears the new level (`notifications.sound.events.volume`,
//! on by default). The volume keys' script calls `sound.volumeChanged`
//! with `press` after `wpctl` returns (nix/hm/keymap.nix), only when the
//! option is on. The overlay's volume slider calls it without `press`
//! (#477).
//!
//! This is not [`super::level`]'s preview: that one is for strata's own
//! sound level, with its own switch and name. Both keep a held key's
//! sounds apart the same way ([`Paced`]; the Shift+Volume keys since
//! #477): a press sounds at once, since the key was the whole gesture. A
//! held key sounds every [`VOLUME_GAP`], and a press inside the gap is not
//! lost: one more sound plays when the gap ends, so the last one heard is
//! at the level the key was let go at. A slider (no `press`) plays one
//! sound, [`DRAG_DELAY`] after its last move: a drag sends many changes a
//! second, and gives one sound at the final level.
//!
//! The sound is feedback ([`super::sound::feedback`]): the lock, a
//! screencast, strata's own level and mute count as for any other, and the
//! player gives it no target, so it plays on the default sink, the one the
//! keys change. With that sink muted nothing is heard, so the mute key
//! sounds when it unmutes and not when it mutes.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;
use tokio::time::Instant;

use crate::rpc::Registry;

/// The least time between two of these sounds. Longer than
/// [`super::sound::FEEDBACK_GAP`], so the player's own gap (counted from
/// when its player started, a little later) never drops the one that
/// follows a held key.
pub const VOLUME_GAP: Duration = Duration::from_millis(200);

/// How long after a slider's last move its sound plays.
pub const DRAG_DELAY: Duration = Duration::from_millis(350);

/// What plays the sound: `Notifications::feedback` for
/// [`super::sound::Event::Volume`] (or `Preview`, for [`super::level`]).
pub type Play = Arc<dyn Fn() + Send + Sync>;

/// A level's sound: a key's kept [`VOLUME_GAP`] apart while it is held
/// ([`Paced::changed`]), a slider's once after the drag ([`Paced::dragged`]).
pub struct Paced {
    play: Play,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// When the last sound was asked for.
    last: Option<Instant>,
    /// A sound is due when the gap ends.
    waiting: bool,
    /// The sound due after a slider's last move.
    drag: Option<tokio::task::JoinHandle<()>>,
}

impl Paced {
    pub fn new(play: Play) -> Arc<Self> {
        Arc::new(Self {
            play,
            state: Mutex::new(State::default()),
        })
    }

    /// A key just changed the level: plays now, or when the gap since the
    /// last sound ends (once, however many changes come before then). It
    /// stands in for a sound a slider still had coming.
    pub fn changed(self: &Arc<Self>) {
        let now = Instant::now();
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(drag) = state.drag.take() {
                drag.abort();
            }
            if state.waiting {
                return;
            }
            let due = state.last.map(|last| last + VOLUME_GAP);
            if let Some(due) = due.filter(|due| *due > now) {
                let Ok(runtime) = tokio::runtime::Handle::try_current() else {
                    return;
                };
                state.waiting = true;
                let this = self.clone();
                runtime.spawn(async move {
                    tokio::time::sleep_until(due).await;
                    {
                        let mut state = this.state.lock().unwrap_or_else(|e| e.into_inner());
                        state.waiting = false;
                        state.last = Some(Instant::now());
                    }
                    (this.play)();
                });
                return;
            }
            state.last = Some(now);
        }
        (self.play)();
    }

    /// A slider just moved the level: plays once, [`DRAG_DELAY`] after the
    /// last move.
    pub fn dragged(self: &Arc<Self>) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(drag) = state.drag.take() {
            drag.abort();
        }
        let this = self.clone();
        state.drag = Some(runtime.spawn(async move {
            tokio::time::sleep(DRAG_DELAY).await;
            this.state.lock().unwrap_or_else(|e| e.into_inner()).last = Some(Instant::now());
            (this.play)();
        }));
    }
}

/// What a `sound.volumeChanged` call says about the change.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Changed {
    /// A key press: heard at once (a held key's kept apart). Without it,
    /// a slider: heard once after the changes stop.
    press: bool,
}

/// `sound.volumeChanged`: the volume keys (`press`) or the overlay's
/// slider changed the system volume.
pub fn register(registry: &mut Registry, service: Arc<Paced>) {
    registry.register("sound.volumeChanged", move |c: Changed| {
        let s = service.clone();
        async move {
            if c.press {
                s.changed();
            } else {
                s.dragged();
            }
            Ok::<Value, RpcError>(Value::Null)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counted() -> (Arc<Paced>, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let volume = Paced::new(Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        (volume, count)
    }

    #[tokio::test(start_paused = true)]
    async fn a_press_sounds_at_once_and_a_held_key_at_each_gap() {
        let (volume, count) = counted();
        let heard = || count.load(Ordering::SeqCst);

        // A tap: at once, and nothing follows it.
        volume.changed();
        assert_eq!(heard(), 1);
        tokio::time::sleep(VOLUME_GAP * 3).await;
        assert_eq!(heard(), 1);

        // Two taps further apart than the gap: both at once.
        volume.changed();
        assert_eq!(heard(), 2);
        tokio::time::sleep(VOLUME_GAP).await;
        volume.changed();
        assert_eq!(heard(), 3);
        tokio::time::sleep(VOLUME_GAP * 3).await;

        // A held key: a change every 40 ms for a second. The first sounds
        // at once, then one at each gap, never closer, and one after the
        // last change.
        let start = Instant::now();
        let mut times = Vec::new();
        let mut before = heard();
        let mut note = |times: &mut Vec<Duration>| {
            if heard() != before {
                assert_eq!(heard(), before + 1);
                before = heard();
                times.push(start.elapsed());
            }
        };
        for _ in 0..25 {
            volume.changed();
            for _ in 0..4 {
                note(&mut times);
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        let let_go = start.elapsed();
        for _ in 0..3 * VOLUME_GAP.as_millis() / 10 {
            note(&mut times);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(times.first(), Some(&Duration::ZERO));
        assert!(times.windows(2).all(|w| w[1] - w[0] >= VOLUME_GAP));
        assert!((5..=6).contains(&times.len()), "{times:?}");
        // The last change was 40 ms before letting go: a sound follows it.
        let last = *times.last().unwrap();
        assert!(last + Duration::from_millis(50) >= let_go, "{times:?}");
        assert!(last <= let_go + VOLUME_GAP, "{times:?}");
        let after_hold = heard();

        // A second press inside the gap is not lost: it sounds when the
        // gap ends, once, whatever came between.
        volume.changed();
        tokio::time::sleep(Duration::from_millis(50)).await;
        volume.changed();
        volume.changed();
        assert_eq!(heard(), after_hold + 1);
        tokio::time::sleep(VOLUME_GAP).await;
        assert_eq!(heard(), after_hold + 2);
        tokio::time::sleep(VOLUME_GAP * 3).await;
        assert_eq!(heard(), after_hold + 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_drag_sounds_once_after_its_last_move() {
        let (volume, count) = counted();
        let heard = || count.load(Ordering::SeqCst);

        // A drag: a move every 40 ms, then let go.
        for _ in 0..10 {
            volume.dragged();
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert_eq!(heard(), 0);
        tokio::time::sleep(DRAG_DELAY).await;
        assert_eq!(heard(), 1);
        tokio::time::sleep(DRAG_DELAY * 2).await;
        assert_eq!(heard(), 1);

        // A press while the drag's sound is still due: the press is the
        // sound, and no second one trails it.
        volume.dragged();
        tokio::time::sleep(DRAG_DELAY / 2).await;
        volume.changed();
        assert_eq!(heard(), 2);
        tokio::time::sleep(DRAG_DELAY * 2).await;
        assert_eq!(heard(), 2);

        // A press right after a drag's sound keeps the gap from it.
        volume.dragged();
        tokio::time::sleep(DRAG_DELAY + Duration::from_millis(10)).await;
        assert_eq!(heard(), 3);
        volume.changed();
        assert_eq!(heard(), 3);
        tokio::time::sleep(VOLUME_GAP).await;
        assert_eq!(heard(), 4);
    }

    #[test]
    fn the_call_tells_a_press_from_a_drag() {
        let c: Changed = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(!c.press);
        let c: Changed = serde_json::from_value(serde_json::json!({"press": true})).unwrap();
        assert!(c.press);
        assert!(serde_json::from_value::<Changed>(serde_json::json!({"drag": 1})).is_err());
    }

    #[test]
    fn the_gap_outlasts_the_players() {
        // The player's gap starts when its player does, a little after the
        // request: this one must still be longer.
        assert!(VOLUME_GAP >= super::super::sound::FEEDBACK_GAP + Duration::from_millis(50));
    }
}
