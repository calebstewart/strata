//! Media (#567): pausing the players when the output that was playing goes
//! away ([`unplug`]), published as the `media` part for the shell's pill.
//!
//! [`run`] takes the outputs crate::capture's `pw-dump` gives, and on an
//! unplug pauses every MPRIS player that says it is playing ([`Mpris`]):
//! `Pause`, never `PlayPause`. Bluetooth's AVRCP often pauses a player
//! first, as the headset goes; a toggle sent after it would start playback
//! again. playerctld's own name is skipped: it stands for one of the
//! others, which is paused under its own name.
//!
//! The part: `{"unplugPaused": null}` until something was paused, then
//! `{"unplugPaused": {"seq", "device", "reason", "players"}}`, `seq`
//! counting up from 1 for each pause since strata-core started.
//! `reason` is `"disconnected"` for a Bluetooth device, else
//! `"unplugged"`; `players` are the paused players' names for people.
//! An unplug with nothing playing changes nothing.

pub mod unplug;

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::capture::{BoxFuture, Outputs};
use crate::state::StateHub;
use unplug::{Unplugged, Watch};

/// Pauses whatever is playing; the names of what it paused.
pub type PausePlaying = Arc<dyn Fn() -> BoxFuture<Vec<String>> + Send + Sync>;

/// Watches `outputs` and pauses with `pause` on an unplug.
pub async fn run(
    hub: Arc<StateHub>,
    mut outputs: mpsc::UnboundedReceiver<Option<Outputs>>,
    pause: PausePlaying,
) {
    hub.set("media", json!({ "unplugPaused": null }));
    let mut watch = Watch::default();
    let mut seq = 0u64;
    loop {
        let deadline = watch.deadline();
        let unplugged = tokio::select! {
            got = outputs.recv() => match got {
                Some(now) => watch.step(now, Instant::now()),
                None => return,
            },
            () = sleep_until(deadline), if deadline.is_some() => watch.tick(Instant::now()),
        };
        let Some(unplugged) = unplugged else {
            continue;
        };
        let players = pause().await;
        tracing::info!("media: {} went away; paused {players:?}", unplugged.device);
        if players.is_empty() {
            continue;
        }
        seq += 1;
        hub.set("media", part(seq, &unplugged, &players));
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    }
}

fn part(seq: u64, unplugged: &Unplugged, players: &[String]) -> Value {
    json!({
        "unplugPaused": {
            "seq": seq,
            "device": unplugged.device,
            "reason": if unplugged.bluetooth { "disconnected" } else { "unplugged" },
            "players": players,
        }
    })
}

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const MPRIS_ROOT: &str = "org.mpris.MediaPlayer2";
const MPRIS_PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// The longest wait on one player: a hung one must not hold up the rest.
const PLAYER_TIMEOUT: Duration = Duration::from_secs(2);

/// The MPRIS players on the session bus.
pub struct Mpris {
    connection: zbus::Connection,
}

/// The bus names to pause: MPRIS players, not playerctld (as the media
/// card, shell/overlay/MediaSelection.js `isProxy`).
fn players(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut players: Vec<String> = names
        .into_iter()
        .filter(|n| n.starts_with(MPRIS_PREFIX))
        .filter(|n| {
            let proxy = format!("{MPRIS_PREFIX}playerctld");
            *n != proxy && !n.starts_with(&format!("{proxy}."))
        })
        .collect();
    players.sort();
    players
}

impl Mpris {
    pub fn new(connection: zbus::Connection) -> Arc<Self> {
        Arc::new(Self { connection })
    }

    /// Pauses every player that says it is playing; their names.
    pub async fn pause_playing(&self) -> Vec<String> {
        let names = match zbus::fdo::DBusProxy::new(&self.connection).await {
            Ok(bus) => match bus.list_names().await {
                Ok(names) => names.into_iter().map(|n| n.to_string()),
                Err(err) => {
                    tracing::warn!("media: cannot list players: {err}");
                    return Vec::new();
                }
            },
            Err(err) => {
                tracing::warn!("media: no bus proxy: {err}");
                return Vec::new();
            }
        };
        let paused = join_all(players(names).into_iter().map(|name| async move {
            match tokio::time::timeout(PLAYER_TIMEOUT, self.pause_one(&name)).await {
                Ok(Ok(paused)) => paused,
                Ok(Err(err)) => {
                    tracing::warn!("media: {name}: {err}");
                    None
                }
                Err(_) => {
                    tracing::warn!("media: {name} did not answer");
                    None
                }
            }
        }))
        .await;
        paused.into_iter().flatten().collect()
    }

    /// Pauses `name` if it is playing: its name for people, if it was.
    async fn pause_one(&self, name: &str) -> zbus::Result<Option<String>> {
        let player = zbus::Proxy::new(&self.connection, name, MPRIS_PATH, MPRIS_PLAYER).await?;
        let status: String = player.get_property("PlaybackStatus").await?;
        if status != "Playing" {
            return Ok(None);
        }
        player.call_method("Pause", &()).await?;
        let root = zbus::Proxy::new(&self.connection, name, MPRIS_PATH, MPRIS_ROOT).await?;
        let identity: Option<String> = root.get_property("Identity").await.ok();
        Ok(Some(identity.filter(|i| !i.is_empty()).unwrap_or_else(
            || {
                name.trim_start_matches(MPRIS_PREFIX)
                    .split('.')
                    .next()
                    .unwrap_or(name)
                    .to_owned()
            },
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn players_skip_playerctld_and_other_names() {
        let names = [
            "org.freedesktop.Notifications",
            "org.mpris.MediaPlayer2.spotify",
            "org.mpris.MediaPlayer2.playerctld",
            "org.mpris.MediaPlayer2.playerctld.instance42",
            "org.mpris.MediaPlayer2.firefox.instance_1_23",
            ":1.42",
        ]
        .map(String::from);
        assert_eq!(
            players(names),
            [
                "org.mpris.MediaPlayer2.firefox.instance_1_23",
                "org.mpris.MediaPlayer2.spotify"
            ]
        );
    }

    #[test]
    fn the_part_says_what_went_and_why() {
        let bt = Unplugged {
            device: "WH-1000XM4".into(),
            bluetooth: true,
        };
        assert_eq!(
            part(3, &bt, &["Spotify".into()]),
            json!({"unplugPaused": {"seq": 3, "device": "WH-1000XM4",
                                    "reason": "disconnected", "players": ["Spotify"]}})
        );
        let jack = Unplugged {
            device: "Headphones".into(),
            bluetooth: false,
        };
        assert_eq!(part(1, &jack, &[])["unplugPaused"]["reason"], "unplugged");
    }

    fn headset(sink_present: bool) -> Outputs {
        use crate::capture::graph::{OutputDevice, Sink};
        let mut sinks = vec![Sink {
            name: "speaker".into(),
            device: 1,
            port: None,
            unavailable: vec![],
        }];
        let mut devices = vec![OutputDevice {
            id: 1,
            description: Some("Built-in Audio".into()),
            bluetooth: false,
        }];
        if sink_present {
            sinks.push(Sink {
                name: "bt".into(),
                device: 2,
                port: None,
                unavailable: vec![],
            });
            devices.push(OutputDevice {
                id: 2,
                description: Some("Buds".into()),
                bluetooth: true,
            });
        }
        Outputs {
            policy: true,
            default: Some(if sink_present { "bt" } else { "speaker" }.into()),
            sinks,
            devices,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_unplug_pauses_and_sets_the_part_and_nothing_playing_shows_nothing() {
        let hub = Arc::new(StateHub::new());
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let pause: PausePlaying = Arc::new(move || {
            let n = c.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n == 0 {
                    vec!["Spotify".to_string()]
                } else {
                    vec![]
                }
            })
        });
        let (tx, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(hub.clone(), rx, pause));
        let unplugged = || hub.snapshot().parts["media"]["unplugPaused"].clone();

        tx.send(Some(headset(true))).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(unplugged(), Value::Null);
        tx.send(Some(headset(false))).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(unplugged()["seq"], 1);
        assert_eq!(unplugged()["device"], "Buds");
        assert_eq!(unplugged()["players"], json!(["Spotify"]));

        // Again, with nothing playing: the part stays as it was.
        tx.send(Some(headset(true))).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        tx.send(Some(headset(false))).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(unplugged()["seq"], 1);

        // Decided after the wait, with no more outputs coming.
        let mut kept = headset(true);
        kept.devices.pop();
        kept.sinks.pop();
        kept.devices.push(crate::capture::graph::OutputDevice {
            id: 2,
            description: Some("Buds".into()),
            bluetooth: true,
        });
        tx.send(Some(headset(true))).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        tx.send(Some(kept)).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        tokio::time::sleep(unplug::WAIT).await;
        // Its device is still there: a profile switch has longer.
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        tokio::time::sleep(unplug::DEVICE_WAIT).await;
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        drop(tx);
        task.await.unwrap();
    }
}
