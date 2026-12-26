//! strata's own sound level and mute (#425): how loud the sounds strata
//! plays are (0 to 1, a `pw-play` stream volume, so under the system
//! volume), and whether they play at all. Set from the overlay's Sounds
//! slider and the Shift+Volume keys (`sound.level`), kept in the store,
//! and published as the `sound` part.
//!
//! The player reads the level of the moment from a [`watch`] channel each
//! time it starts a sound ([`Level::subscribe`]); muted, it plays nothing.
//! Mute is about sounds only: toasts, the history and focus mode do not
//! change.
//!
//! With no stored row the level is `notifications.sound.volume`, unmuted:
//! the row is written only on a change, so a host that never touches the
//! slider follows its Nix option.
//!
//! A level change (or unmuting) plays a preview at the new level. How
//! often depends on who asks (#477):
//!
//! - A key (`press` in the call: the Shift+Volume keys, `strata sound`)
//!   sounds at once, as the plain volume keys do, and through the same
//!   pacing ([`super::volume::Paced`]): a held key sounds every
//!   [`super::volume::VOLUME_GAP`], and once more after the last press, so
//!   the last sound is at the final level.
//! - The slider (no `press`) plays one,
//!   [`super::volume::DRAG_DELAY`] after its last change: a drag sends
//!   many changes a second, and gives one sound at the final level. The
//!   overlay's volume slider does the same.
//!
//! No caller waits for a sound, and the player reads the level as each
//! one starts, so none plays at an older level.

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{Arc, Mutex, OnceLock};
use strata_ipc::RpcError;
use tokio::sync::watch;

use super::volume::Paced;
use crate::rpc::Registry;
use crate::state::StateHub;
use crate::store::Store;

/// The level and the mute.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Setting {
    /// 0 to 1, in hundredths.
    pub level: f64,
    pub muted: bool,
}

/// What a `sound.level` call asks for. `level` and `step` exclude each
/// other, as do `muted` and `toggle_mute`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Change {
    /// The new level, 0 to 1.
    pub level: Option<f64>,
    /// Added to the level (negative lowers it), then clamped to 0..1.
    pub step: Option<f64>,
    pub muted: Option<bool>,
    pub toggle_mute: bool,
    /// A key press: its preview plays at once (a held key's kept apart),
    /// not once after the changes stop.
    pub press: bool,
}

/// What plays the preview: `Notifications::feedback` for
/// [`super::sound::Event::Preview`], which knows the lock and screencasts.
pub type Preview = super::volume::Play;

pub struct Level {
    store: Option<Store>,
    hub: Arc<StateHub>,
    /// `notifications.sound.enable`: with it off there is no player, and
    /// the overlay leaves the slider out.
    enabled: bool,
    tx: watch::Sender<Setting>,
    /// Serialises changes, so a step reads the level the last one left.
    change: Mutex<()>,
    /// The preview, paced as the volume keys' and slider's sound is.
    preview: OnceLock<Arc<Paced>>,
}

/// A level clamped to 0..1 and rounded to a hundredth; 1 if not a number.
fn clean(level: f64) -> f64 {
    if !level.is_finite() {
        return 1.0;
    }
    (level.clamp(0.0, 1.0) * 100.0).round() / 100.0
}

impl Level {
    /// The stored level, else `start` (the Nix `volume`) unmuted.
    pub fn new(store: Option<Store>, hub: Arc<StateHub>, start: f64, enabled: bool) -> Arc<Self> {
        let stored = store.as_ref().and_then(load);
        let setting = stored.unwrap_or(Setting {
            level: clean(start),
            muted: false,
        });
        let level = Arc::new(Self {
            store,
            hub,
            enabled,
            tx: watch::channel(setting).0,
            change: Mutex::new(()),
            preview: OnceLock::new(),
        });
        level.publish();
        level
    }

    pub fn get(&self) -> Setting {
        *self.tx.borrow()
    }

    /// The level as it changes, for the player.
    pub fn subscribe(&self) -> watch::Receiver<Setting> {
        self.tx.subscribe()
    }

    /// Installs what plays the preview. Only the first call counts.
    pub fn on_preview(&self, preview: Preview) {
        let _ = self.preview.set(Paced::new(preview));
    }

    /// Applies `c` and returns the result. A new level unmutes, as
    /// dragging the volume tile does; `muted` or `toggle_mute` in the same
    /// call wins. A level asked for (even the one already set: a key held
    /// at 100%) or an unmute plays the preview, unless the result is muted:
    /// now for a `press`, else once the changes stop.
    pub fn change(&self, c: Change) -> Result<Setting, RpcError> {
        if c.level.is_some() && c.step.is_some() {
            return Err(RpcError::invalid_params(
                "level and step exclude each other",
            ));
        }
        if c.muted.is_some() && c.toggle_mute {
            return Err(RpcError::invalid_params(
                "muted and toggleMute exclude each other",
            ));
        }
        if c.level.is_some_and(|l| !(0.0..=1.0).contains(&l)) {
            return Err(RpcError::invalid_params("level must be from 0 to 1"));
        }
        if c.step.is_some_and(|s| !(-1.0..=1.0).contains(&s)) {
            return Err(RpcError::invalid_params("step must be from -1 to 1"));
        }
        let _serial = self.change.lock().unwrap_or_else(|e| e.into_inner());
        let old = self.get();
        let mut new = old;
        let asked = c.level.or(c.step.map(|s| old.level + s));
        if let Some(level) = asked {
            new.level = clean(level);
            new.muted = false;
        }
        if let Some(muted) = c.muted {
            new.muted = muted;
        }
        if c.toggle_mute {
            new.muted = !old.muted;
        }
        if new != old {
            self.save(new);
            self.tx.send_replace(new);
            self.publish();
        }
        if !new.muted && (asked.is_some() || old.muted) {
            match self.preview.get() {
                Some(preview) if c.press => preview.changed(),
                Some(preview) => preview.dragged(),
                None => {}
            }
        }
        Ok(new)
    }

    fn publish(&self) {
        let s = self.get();
        self.hub.set(
            "sound",
            json!({ "enabled": self.enabled, "level": s.level, "muted": s.muted }),
        );
    }

    fn save(&self, s: Setting) {
        let Some(store) = &self.store else {
            return;
        };
        if let Err(err) = store.conn().execute(
            "INSERT OR REPLACE INTO sound_level (id, level, muted) VALUES (1, ?1, ?2)",
            rusqlite::params![s.level, s.muted],
        ) {
            tracing::warn!("sound level: cannot save it: {err}");
        }
    }
}

fn load(store: &Store) -> Option<Setting> {
    store
        .conn()
        .query_row(
            "SELECT level, muted FROM sound_level WHERE id = 1",
            [],
            |row| {
                Ok(Setting {
                    level: clean(row.get(0)?),
                    muted: row.get(1)?,
                })
            },
        )
        .ok()
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

/// `sound.level` (a [`Change`]) and `sound.get`, each answering with the
/// level and the mute.
pub fn register(registry: &mut Registry, service: Arc<Level>) {
    let s = service.clone();
    registry.register("sound.level", move |c: Change| {
        let s = s.clone();
        async move { s.change(c) }
    });
    let s = service;
    registry.register("sound.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Setting, RpcError>(s.get()) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::volume::DRAG_DELAY as PREVIEW_DELAY;
    use serde_json::Value;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn change(level: Option<f64>, step: Option<f64>, muted: Option<bool>, toggle: bool) -> Change {
        Change {
            level,
            step,
            muted,
            toggle_mute: toggle,
            press: false,
        }
    }

    /// A key's step: `strata sound level +5`.
    fn press(step: f64) -> Change {
        Change {
            step: Some(step),
            press: true,
            ..Change::default()
        }
    }

    fn counted(start: f64) -> (Arc<Level>, Arc<AtomicUsize>) {
        let level = Level::new(None, Arc::new(StateHub::new()), start, true);
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        level.on_preview(Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        (level, count)
    }

    fn part(hub: &StateHub) -> Value {
        hub.snapshot().parts.get("sound").cloned().unwrap()
    }

    #[test]
    fn starts_at_the_nix_level_and_keeps_a_change() {
        let store = Store::open_in_memory().unwrap();
        let hub = Arc::new(StateHub::new());
        let level = Level::new(Some(store.clone()), hub.clone(), 0.8, true);
        assert_eq!(
            level.get(),
            Setting {
                level: 0.8,
                muted: false
            }
        );
        assert_eq!(
            part(&hub),
            json!({"enabled": true, "level": 0.8, "muted": false})
        );
        // Nothing stored until a change.
        assert!(load(&store).is_none());

        level
            .change(change(None, Some(-0.05), None, false))
            .unwrap();
        level.change(change(None, None, None, true)).unwrap();
        assert_eq!(
            part(&hub),
            json!({"enabled": true, "level": 0.75, "muted": true})
        );

        // A restart reads the row, not the Nix level.
        let again = Level::new(Some(store), Arc::new(StateHub::new()), 0.3, false);
        assert_eq!(
            again.get(),
            Setting {
                level: 0.75,
                muted: true
            }
        );
    }

    #[test]
    fn steps_clamp_round_and_unmute() {
        let level = Level::new(None, Arc::new(StateHub::new()), 0.98, true);
        let s = level.change(change(None, Some(0.05), None, false)).unwrap();
        assert_eq!(s.level, 1.0);
        level.change(change(Some(0.03), None, None, false)).unwrap();
        let s = level
            .change(change(None, Some(-0.05), None, false))
            .unwrap();
        assert_eq!(s.level, 0.0);
        // Repeated steps stay in hundredths.
        level.change(change(Some(0.1), None, None, false)).unwrap();
        for _ in 0..3 {
            level.change(change(None, Some(0.1), None, false)).unwrap();
        }
        assert_eq!(level.get().level, 0.4);

        // A new level unmutes; muted in the same call wins.
        level.change(change(None, None, Some(true), false)).unwrap();
        let s = level.change(change(None, Some(0.05), None, false)).unwrap();
        assert!(!s.muted);
        let s = level
            .change(change(Some(0.2), None, Some(true), false))
            .unwrap();
        assert_eq!(
            s,
            Setting {
                level: 0.2,
                muted: true
            }
        );
        // The receiver sees it.
        assert_eq!(*level.subscribe().borrow(), s);
    }

    #[test]
    fn bad_changes_are_refused() {
        let level = Level::new(None, Arc::new(StateHub::new()), 0.5, true);
        for c in [
            change(Some(0.5), Some(0.1), None, false),
            change(None, None, Some(true), true),
            change(Some(1.5), None, None, false),
            change(Some(-0.1), None, None, false),
            change(None, Some(-2.0), None, false),
            change(Some(f64::NAN), None, None, false),
        ] {
            assert!(level.change(c).is_err());
        }
        assert_eq!(level.get().level, 0.5);
        // The JSON names.
        let c: Change = serde_json::from_value(json!({"step": -0.05, "toggleMute": true})).unwrap();
        assert_eq!(c.step, Some(-0.05));
        assert!(c.toggle_mute);
        assert!(!c.press);
        let c: Change = serde_json::from_value(json!({"step": 0.05, "press": true})).unwrap();
        assert!(c.press);
        assert!(serde_json::from_value::<Change>(json!({"volume": 1})).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn the_slider_gets_one_preview_after_its_last_change() {
        let (level, count) = counted(0.5);
        // A drag: a change every 40 ms, then let go.
        for _ in 0..10 {
            level.change(change(None, Some(0.05), None, false)).unwrap();
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert_eq!(count.load(Ordering::SeqCst), 0);
        tokio::time::sleep(PREVIEW_DELAY).await;
        assert_eq!(count.load(Ordering::SeqCst), 1);

        // At the top already: still one, so a press there is heard.
        level.change(change(None, Some(0.05), None, false)).unwrap();
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(count.load(Ordering::SeqCst), 2);

        // Muting plays nothing; unmuting plays one.
        level.change(change(None, None, None, true)).unwrap();
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(count.load(Ordering::SeqCst), 2);
        level.change(change(None, None, None, true)).unwrap();
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(count.load(Ordering::SeqCst), 3);

        // A level set muted in the same call: nothing.
        level
            .change(change(Some(0.3), None, Some(true), false))
            .unwrap();
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_press_is_heard_at_once() {
        let (level, count) = counted(0.5);
        let heard = || count.load(Ordering::SeqCst);

        // A tap: at once, and nothing follows it.
        level.change(press(0.05)).unwrap();
        assert_eq!(heard(), 1);
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(heard(), 1);

        // At the top already: a press there is heard too.
        level.change(change(Some(1.0), None, None, false)).unwrap();
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(heard(), 2);
        level.change(press(0.05)).unwrap();
        assert_eq!(heard(), 3);
        tokio::time::sleep(PREVIEW_DELAY * 2).await;

        // The mute key: muting plays nothing, unmuting plays at once.
        let toggle = || Change {
            toggle_mute: true,
            press: true,
            ..Change::default()
        };
        level.change(toggle()).unwrap();
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(heard(), 3);
        level.change(toggle()).unwrap();
        assert_eq!(heard(), 4);
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(heard(), 4);

        // A press while the slider's preview is still due: the press is
        // the sound, and no second one trails it.
        level.change(change(Some(0.4), None, None, false)).unwrap();
        tokio::time::sleep(PREVIEW_DELAY / 2).await;
        level.change(press(0.05)).unwrap();
        assert_eq!(heard(), 5);
        tokio::time::sleep(PREVIEW_DELAY * 2).await;
        assert_eq!(heard(), 5);
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_key_sounds_at_each_gap_and_after_the_last_press() {
        use crate::notifications::volume::VOLUME_GAP;
        use tokio::time::Instant;
        // What each sound would play at: the level as it starts, as the
        // player reads it.
        let level = Level::new(None, Arc::new(StateHub::new()), 1.0, true);
        let start = Instant::now();
        let heard: Arc<Mutex<Vec<(Duration, f64)>>> = Arc::default();
        let (h, rx) = (heard.clone(), level.subscribe());
        level.on_preview(Arc::new(move || {
            h.lock().unwrap().push((start.elapsed(), rx.borrow().level));
        }));

        // Held down from 100%: a step every 40 ms for 600 ms.
        for _ in 0..15 {
            level.change(press(-0.05)).unwrap();
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let last_press = start.elapsed() - Duration::from_millis(40);
        tokio::time::sleep(VOLUME_GAP * 3).await;
        let heard = heard.lock().unwrap().clone();

        // The first at once, at the level it set; then one at each gap,
        // never closer, each at a lower level than the one before.
        assert_eq!(heard.first(), Some(&(Duration::ZERO, 0.95)));
        assert!(heard.windows(2).all(|w| w[1].0 - w[0].0 >= VOLUME_GAP));
        assert!(heard.windows(2).all(|w| w[1].1 < w[0].1), "{heard:?}");
        assert!((3..=4).contains(&heard.len()), "{heard:?}");
        // The last one follows the last press, at the level it left.
        let (at, played) = *heard.last().unwrap();
        assert!(at >= last_press && at <= last_press + VOLUME_GAP);
        assert_eq!(played, 0.25);
        assert_eq!(level.get().level, 0.25);
    }
}
