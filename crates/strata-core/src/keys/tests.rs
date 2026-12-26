use super::*;

use crate::hypr::events::Event;

fn event(name: &str, data: &str) -> Signal {
    Signal::Event(Event {
        name: name.into(),
        data: data.into(),
    })
}

fn key(combo: &str, name: &str) -> Signal {
    event("custom", &format!("strata-key>>{combo}>>{name}"))
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot().parts["keys"].clone()
}

fn keys() -> (Arc<StateHub>, Arc<Keys>) {
    let hub = Arc::new(StateHub::new());
    let keys = Keys::new(hub.clone());
    (hub, keys)
}

#[test]
fn chords_parse() {
    assert_eq!(
        Chord::parse("strata-key>>ALT+SHIFT+H>>move-column-left"),
        Some(Chord {
            combo: "ALT+SHIFT+H".into(),
            name: "move-column-left".into()
        })
    );
    assert_eq!(
        Chord::parse("strata-key>>SUPER+XF86AudioMute>>a_b.c")
            .unwrap()
            .name,
        "a_b.c"
    );
    for bad in [
        "",
        "strata-key",
        "strata-key>>ALT+H",
        "other>>ALT+H>>x",
        "strata-key>>>>x",
        "strata-key>>ALT+H>>",
        "strata-key>>ALT H>>x",
        "strata-key>>ALT+H>>x>>y",
        "strata-key>>ALT+H>><b>",
    ] {
        assert_eq!(Chord::parse(bad), None, "{bad:?}");
    }
    let long = format!("strata-key>>{}>>x", "A".repeat(MAX_LEN + 1));
    assert_eq!(Chord::parse(&long), None);
}

#[tokio::test]
async fn nothing_shows_without_a_showing() {
    let (hub, keys) = keys();
    keys.signal(&key("ALT+H", "focus-left"));
    assert_eq!(
        part(&hub),
        json!({ "place": null, "seq": 0, "chord": null })
    );
}

#[tokio::test]
async fn a_share_shows_them_while_its_screencast_runs() {
    let (hub, keys) = keys();
    keys.show(json!({ "screen": "DP-1" }), false);
    // Not live yet: the app may still give up, and nothing is captured.
    assert_eq!(part(&hub)["place"], Value::Null);
    keys.signal(&key("ALT+H", "focus-left"));
    assert_eq!(part(&hub)["seq"], json!(0));

    keys.signal(&event("screencast", "1,0"));
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
    keys.signal(&key("ALT+H", "focus-left"));
    assert_eq!(
        part(&hub),
        json!({
            "place": { "screen": "DP-1" },
            "seq": 1,
            "chord": { "combo": "ALT+H", "name": "focus-left" },
        })
    );
    // The same chord again is a new one: the shell counts it.
    keys.signal(&key("ALT+H", "focus-left"));
    assert_eq!(part(&hub)["seq"], json!(2));

    keys.signal(&event("screencast", "0,0"));
    assert_eq!(part(&hub)["place"], Value::Null);
    assert_eq!(part(&hub)["chord"], Value::Null);
    keys.signal(&key("ALT+L", "focus-right"));
    assert_eq!(part(&hub)["seq"], json!(2));

    // The next showing starts without the last one's chord.
    keys.show(json!({ "screen": "DP-1" }), false);
    keys.signal(&event("screencast", "1,0"));
    assert_eq!(part(&hub)["chord"], Value::Null);
}

#[tokio::test]
async fn a_recording_follows_its_part_not_the_screencasts() {
    let (hub, keys) = keys();
    keys.recording_state("picking");
    keys.show(json!({ "screen": "DP-1" }), true);
    assert_eq!(part(&hub)["place"], Value::Null);
    keys.recording_state("recording");
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
    // An app's share, started and stopped meanwhile, changes nothing.
    keys.signal(&event("screencast", "1,0"));
    keys.signal(&event("screencast", "1,0"));
    keys.signal(&event("screencast", "0,0"));
    keys.signal(&event("screencast", "0,0"));
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
    keys.signal(&key("ALT+H", "focus-left"));
    assert_eq!(part(&hub)["chord"]["name"], json!("focus-left"));
    keys.recording_state("stopping");
    assert_eq!(part(&hub)["place"], Value::Null);
    assert_eq!(part(&hub)["chord"], Value::Null);
}

#[tokio::test]
async fn a_cancelled_recording_never_shows_them() {
    let (hub, keys) = keys();
    keys.recording_state("picking");
    keys.show(json!({ "screen": "DP-1" }), true);
    keys.recording_state("idle");
    keys.recording_state("recording");
    assert_eq!(part(&hub)["place"], Value::Null);
}

#[tokio::test]
async fn follow_recording_reads_the_part() {
    let (hub, keys) = keys();
    tokio::spawn(keys.clone().follow_recording());
    tokio::task::yield_now().await;
    keys.show(json!({ "screen": "DP-1" }), true);
    hub.set("recording", json!({ "state": "recording" }));
    for _ in 0..100 {
        if part(&hub)["place"] != Value::Null {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
    hub.set("recording", json!({ "state": "idle" }));
    for _ in 0..100 {
        if part(&hub)["place"] == Value::Null {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(part(&hub)["place"], Value::Null);
}

#[tokio::test]
async fn two_shares_at_once_err_towards_hiding() {
    let (hub, keys) = keys();
    // An app shares already, without the keys.
    keys.signal(&event("screencast", "1,0"));
    keys.show(json!({ "project": 3 }), false);
    keys.signal(&event("screencast", "1,0"));
    assert_eq!(part(&hub)["place"], json!({ "project": 3 }));
    // Hyprland does not say whose stopped: it may be this one's.
    keys.signal(&event("screencast", "0,0"));
    assert_eq!(part(&hub)["place"], Value::Null);
}

#[tokio::test]
async fn a_stop_before_its_start_is_not_its_own() {
    let (hub, keys) = keys();
    keys.signal(&event("screencast", "1,0"));
    keys.show(json!({ "screen": "DP-1" }), false);
    keys.signal(&event("screencast", "0,0"));
    assert_eq!(part(&hub)["place"], Value::Null);
    // Its own, started after the other stopped.
    keys.signal(&event("screencast", "1,0"));
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
}

#[tokio::test]
async fn a_recording_wins_over_an_app() {
    let (hub, keys) = keys();
    keys.show(json!({ "screen": "DP-1" }), true);
    keys.recording_state("recording");
    keys.show(json!({ "screen": "eDP-1" }), false);
    keys.signal(&event("screencast", "1,0"));
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
}

#[tokio::test(start_paused = true)]
async fn a_screencast_that_never_starts_ends_the_showing() {
    let (hub, keys) = keys();
    keys.show(json!({ "screen": "DP-1" }), false);
    tokio::time::sleep(LIVE_WAIT + Duration::from_millis(1)).await;
    // Too late now: it was dropped.
    keys.signal(&event("screencast", "1,0"));
    assert_eq!(part(&hub)["place"], Value::Null);
    keys.signal(&event("screencast", "0,0"));

    // One that started is kept.
    keys.show(json!({ "screen": "DP-1" }), false);
    keys.signal(&event("screencast", "1,0"));
    tokio::time::sleep(LIVE_WAIT * 2).await;
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
}

#[tokio::test]
async fn nothing_shows_while_locked() {
    let (hub, keys) = keys();
    let lock = keys.lock_sink();
    keys.show(json!({ "screen": "DP-1" }), true);
    keys.recording_state("recording");
    keys.signal(&key("ALT+H", "focus-left"));
    lock(true);
    assert_eq!(
        part(&hub),
        json!({ "place": null, "seq": 1, "chord": null })
    );
    // A bind that also runs on the lock screen.
    keys.signal(&key("ALT+L", "focus-right"));
    assert_eq!(part(&hub)["seq"], json!(1));
    lock(false);
    assert_eq!(part(&hub)["place"], json!({ "screen": "DP-1" }));
    assert_eq!(part(&hub)["chord"], Value::Null);
}

#[tokio::test]
async fn run_passes_everything_on() {
    let (hub, keys) = keys();
    let (in_tx, in_rx) = mpsc::channel(8);
    let (out_tx, mut out_rx) = mpsc::channel(8);
    tokio::spawn(run(in_rx, out_tx, keys.clone()));
    keys.show(json!({ "screen": "DP-1" }), false);
    for s in [
        event("screencast", "1,0"),
        key("ALT+H", "focus-left"),
        event("openwindow", "x"),
    ] {
        in_tx.send(s.clone()).await.unwrap();
        assert_eq!(out_rx.recv().await, Some(s));
    }
    assert_eq!(part(&hub)["chord"]["name"], json!("focus-left"));
}
