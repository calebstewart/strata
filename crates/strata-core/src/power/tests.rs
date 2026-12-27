use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use zbus::zvariant::{OwnedValue, Value as ZValue};

use super::dbus::{after_signal, parse_charge, parse_profiles};
use super::{Backend, Charge, ChargeMode, PowerService, Profiles, Reading, Reply, Source, PART};
use crate::state::StateHub;
use crate::store::Store;

/// Records what was asked of the daemons; refuses while `refuse` is set.
#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<String>>>,
    refuse: Arc<AtomicBool>,
}

impl Fake {
    fn answer(&self, call: String) -> Reply<'_> {
        let refuse = self.refuse.load(Ordering::SeqCst);
        self.calls.lock().unwrap().push(call);
        Box::pin(async move {
            if refuse {
                Err("not authorized".into())
            } else {
                Ok(())
            }
        })
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl Backend for Fake {
    fn set_profile(&self, profile: &str) -> Reply<'_> {
        self.answer(format!("profile {profile}"))
    }

    fn enable_charge_limit(&self, on: bool) -> Reply<'_> {
        self.answer(format!("limit {on}"))
    }
}

fn setup(store: &Store) -> (Arc<PowerService>, Fake, Arc<StateHub>) {
    let fake = Fake::default();
    let hub = Arc::new(StateHub::new());
    let service = PowerService::new(hub.clone(), store.clone(), Box::new(fake.clone()), 20);
    (service, fake, hub)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot().parts[PART].clone()
}

fn charge(enabled: bool, power: Source) -> Option<Charge> {
    Some(Charge {
        enabled,
        end: 80,
        power,
    })
}

fn profiles(active: &str) -> Option<Profiles> {
    Some(Profiles {
        active: active.into(),
        available: vec![
            "power-saver".into(),
            "balanced".into(),
            "performance".into(),
        ],
        ..Profiles::default()
    })
}

#[tokio::test]
async fn starts_with_neither_daemon() {
    let store = Store::open_in_memory().unwrap();
    let (_, _, hub) = setup(&store);
    assert_eq!(
        part(&hub),
        json!({"profiles": null, "charge": null, "autoSaver": null})
    );
}

#[tokio::test]
async fn publishes_the_profile_and_remembers_the_one_before_power_saver() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("performance")).await;
    assert_eq!(part(&hub)["profiles"]["active"], "performance");
    assert_eq!(part(&hub)["profiles"]["previous"], "performance");

    service.set_profile("power-saver").await.unwrap();
    assert_eq!(fake.take(), ["profile power-saver"]);
    let p = &part(&hub)["profiles"];
    assert_eq!(p["active"], "power-saver");
    assert_eq!(p["previous"], "performance");
    assert_eq!(
        p["available"],
        json!(["power-saver", "balanced", "performance"])
    );

    service.set_profiles(None).await;
    assert_eq!(part(&hub)["profiles"], Value::Null);
}

#[tokio::test]
async fn refuses_a_profile_the_machine_lacks_or_without_the_daemon() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, _) = setup(&store);
    assert!(service.set_profile("balanced").await.is_err());
    service.set_profiles(profiles("balanced")).await;
    assert!(service.set_profile("turbo").await.is_err());
    assert!(fake.take().is_empty());

    fake.refuse.store(true, Ordering::SeqCst);
    let err = service.set_profile("performance").await.unwrap_err();
    assert!(err.message.contains("not authorized"), "{}", err.message);
    assert_eq!(service.get().await["profiles"]["active"], "balanced");
}

#[tokio::test]
async fn turns_the_limit_on_and_off() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    assert!(service.set_charge_limit(ChargeMode::On).await.is_err());

    service.set_charge(charge(false, Source::Plugged)).await;
    assert_eq!(
        part(&hub)["charge"],
        json!({"enabled": false, "end": 80, "once": false})
    );
    service.set_charge_limit(ChargeMode::On).await.unwrap();
    assert_eq!(part(&hub)["charge"]["enabled"], true);
    service.set_charge_limit(ChargeMode::Off).await.unwrap();
    assert_eq!(fake.take(), ["limit true", "limit false"]);
    assert_eq!(part(&hub)["charge"]["enabled"], false);
}

#[tokio::test]
async fn a_full_charge_once_ends_at_the_next_unplug() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Plugged)).await;
    service.set_charge_limit(ChargeMode::Once).await.unwrap();
    assert_eq!(fake.take(), ["limit false"]);
    assert_eq!(
        part(&hub)["charge"],
        json!({"enabled": false, "end": 80, "once": true})
    );

    // UPower confirms; the battery charges, then is unplugged.
    service.set_charge(charge(false, Source::Plugged)).await;
    assert!(fake.take().is_empty());
    service.set_charge(charge(false, Source::Battery)).await;
    assert_eq!(fake.take(), ["limit true"]);
    assert_eq!(
        part(&hub)["charge"],
        json!({"enabled": true, "end": 80, "once": false})
    );

    // The confirmation changes nothing more.
    service.set_charge(charge(true, Source::Battery)).await;
    assert!(fake.take().is_empty());
}

#[tokio::test]
async fn a_full_charge_asked_for_on_battery_waits_for_a_plug_in_first() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Battery)).await;
    service.set_charge_limit(ChargeMode::Once).await.unwrap();
    fake.take();
    service.set_charge(charge(false, Source::Battery)).await;
    assert!(fake.take().is_empty(), "not plugged in yet");
    assert_eq!(part(&hub)["charge"]["once"], true);

    service.set_charge(charge(false, Source::Plugged)).await;
    service.set_charge(charge(false, Source::Battery)).await;
    assert_eq!(fake.take(), ["limit true"]);
}

#[tokio::test]
async fn a_full_charge_survives_a_restart() {
    let store = Store::open_in_memory().unwrap();
    {
        let (service, _, _) = setup(&store);
        service.set_charge(charge(true, Source::Plugged)).await;
        service.set_charge_limit(ChargeMode::Once).await.unwrap();
    }
    // Restarted; unplugged while it was down.
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(false, Source::Battery)).await;
    assert_eq!(fake.take(), ["limit true"]);
    assert_eq!(part(&hub)["charge"]["once"], false);

    // And it is over for good: the next restart has nothing to do.
    let (service, fake, _) = setup(&store);
    service.set_charge(charge(true, Source::Plugged)).await;
    service.set_charge(charge(true, Source::Battery)).await;
    assert!(fake.take().is_empty());
}

#[tokio::test]
async fn a_full_charge_ends_when_the_limit_comes_back_on_elsewhere() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Plugged)).await;
    service.set_charge_limit(ChargeMode::Once).await.unwrap();
    service.set_charge(charge(false, Source::Plugged)).await;
    // GNOME's settings turn it back on.
    service.set_charge(charge(true, Source::Plugged)).await;
    assert_eq!(part(&hub)["charge"]["once"], false);
    fake.take();
    service.set_charge(charge(true, Source::Battery)).await;
    assert!(fake.take().is_empty());
}

#[tokio::test]
async fn a_refused_restore_tries_again_on_the_next_reading() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Plugged)).await;
    service.set_charge_limit(ChargeMode::Once).await.unwrap();
    fake.take();
    fake.refuse.store(true, Ordering::SeqCst);
    service.set_charge(charge(false, Source::Battery)).await;
    assert_eq!(part(&hub)["charge"]["once"], true);
    fake.refuse.store(false, Ordering::SeqCst);
    service.set_charge(charge(false, Source::Battery)).await;
    assert_eq!(fake.take(), ["limit true", "limit true"]);
    assert_eq!(part(&hub)["charge"]["once"], false);
}

#[tokio::test]
async fn turning_the_limit_on_or_off_cancels_a_full_charge() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Plugged)).await;
    service.set_charge_limit(ChargeMode::Once).await.unwrap();
    service.set_charge_limit(ChargeMode::Off).await.unwrap();
    assert_eq!(part(&hub)["charge"]["once"], false);
    fake.take();
    service.set_charge(charge(false, Source::Battery)).await;
    assert!(fake.take().is_empty());
}

fn owned(v: ZValue<'_>) -> OwnedValue {
    v.try_to_owned().unwrap()
}

fn dict(pairs: &[(&str, ZValue<'static>)]) -> HashMap<String, OwnedValue> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), owned(v.try_clone().unwrap())))
        .collect()
}

#[test]
fn parses_power_profiles_daemon() {
    let profile = |name: &str| {
        HashMap::from([
            ("Profile".to_owned(), ZValue::from(name.to_owned())),
            ("Driver".to_owned(), ZValue::from("multiple")),
        ])
    };
    let hold = HashMap::from([
        ("ApplicationId".to_owned(), ZValue::from("steam")),
        ("Profile".to_owned(), ZValue::from("performance")),
        ("Reason".to_owned(), ZValue::from("game")),
    ]);
    let props = dict(&[
        ("ActiveProfile", ZValue::from("balanced")),
        (
            "Profiles",
            ZValue::from(vec![profile("power-saver"), profile("balanced")]),
        ),
        ("PerformanceDegraded", ZValue::from("lap-detected")),
        ("ActiveProfileHolds", ZValue::from(vec![hold])),
    ]);
    let p = parse_profiles(&props);
    assert_eq!(p.active, "balanced");
    assert_eq!(p.available, ["power-saver", "balanced"]);
    assert_eq!(p.degraded, "lap-detected");
    assert_eq!(p.holds.len(), 1);
    assert_eq!(p.holds[0].application, "steam");
    assert_eq!(p.holds[0].profile, "performance");
}

#[test]
fn parses_a_battery_with_a_threshold_and_nothing_else() {
    let battery = |kind: u32, supported: bool| {
        dict(&[
            ("Type", ZValue::from(kind)),
            ("PowerSupply", ZValue::from(true)),
            ("IsPresent", ZValue::from(true)),
            ("State", ZValue::from(5u32)),
            ("ChargeThresholdSupported", ZValue::from(supported)),
            ("ChargeThresholdEnabled", ZValue::from(true)),
            ("ChargeEndThreshold", ZValue::from(80u32)),
        ])
    };
    assert_eq!(
        parse_charge(&battery(2, true)),
        Some(Charge {
            enabled: true,
            end: 80,
            power: Source::Plugged
        })
    );
    assert_eq!(parse_charge(&battery(2, false)), None);
    // A headset's battery (type 17) is not the machine's.
    assert_eq!(parse_charge(&battery(17, true)), None);
    // UPower before 1.90 has no threshold properties.
    assert_eq!(parse_charge(&dict(&[("Type", ZValue::from(2u32))])), None);
}

#[tokio::test]
async fn a_reading_from_before_a_full_charge_does_not_end_it() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Plugged)).await;
    // The follower reads the battery (limit still on), then waits on the
    // lock while the button's call goes through.
    let read_at = service.generation();
    service.set_charge_limit(ChargeMode::Once).await.unwrap();
    service
        .set_charge_read(charge(true, Source::Plugged), read_at)
        .await;
    assert_eq!(
        part(&hub)["charge"],
        json!({"enabled": false, "end": 80, "once": true})
    );

    // UPower's notice of the change, read afresh; then the unplug.
    service.set_charge(charge(false, Source::Plugged)).await;
    fake.take();
    service.set_charge(charge(false, Source::Battery)).await;
    assert_eq!(fake.take(), ["limit true"]);
}

#[tokio::test]
async fn a_stale_reading_still_brings_the_power_source() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_charge(charge(true, Source::Battery)).await;
    let read_at = service.generation();
    service.set_charge_limit(ChargeMode::Off).await.unwrap();
    // Plugged in meanwhile: the source is believed, `enabled` is not.
    service
        .set_charge_read(charge(true, Source::Plugged), read_at)
        .await;
    assert_eq!(part(&hub)["charge"]["enabled"], false);
    assert_eq!(fake.take(), ["limit false"]);
}

#[test]
fn looks_for_the_battery_again_until_it_has_one() {
    let bat = "/org/freedesktop/UPower/devices/battery_BAT1";
    let headset = "/org/freedesktop/UPower/devices/headset_dev_44";
    // Following a battery: its own changes are read, others ignored.
    assert_eq!(after_signal(Some(bat), Some(bat)), Some(false));
    assert_eq!(after_signal(Some(headset), Some(bat)), None);
    // Without one, any device's change looks again (a battery listed late).
    assert_eq!(after_signal(Some(bat), None), Some(true));
    assert_eq!(after_signal(Some(headset), None), Some(true));
    // UPower's DeviceAdded/Removed and its owner changing look again.
    assert_eq!(
        after_signal(Some("/org/freedesktop/UPower"), Some(bat)),
        Some(true)
    );
    assert_eq!(
        after_signal(Some("/org/freedesktop/DBus"), Some(bat)),
        Some(true)
    );
    assert_eq!(after_signal(None, Some(bat)), Some(true));
}

fn on_battery(percent: f64) -> Reading {
    Reading {
        power: Source::Battery,
        percent,
    }
}

fn plugged(percent: f64) -> Reading {
    Reading {
        power: Source::Plugged,
        percent,
    }
}

#[tokio::test]
async fn power_saver_at_low_battery_and_back_on_plugging_in() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("balanced")).await;
    service.set_battery(on_battery(30.0)).await;
    assert!(fake.take().is_empty());
    assert_eq!(part(&hub)["autoSaver"], Value::Null);

    service.set_battery(on_battery(19.6)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    let p = part(&hub);
    assert_eq!(p["profiles"]["active"], "power-saver");
    assert_eq!(p["profiles"]["auto"], "balanced");
    assert_eq!(p["profiles"]["previous"], "balanced");
    assert_eq!(
        p["autoSaver"],
        json!({"seq": 1, "event": "on", "profile": "power-saver", "reason": "low", "percent": 20})
    );
    // The daemon's notice of it is no pick of the user's.
    service.set_profiles(profiles("power-saver")).await;
    service.set_battery(on_battery(18.0)).await;
    assert!(fake.take().is_empty());

    service.set_battery(plugged(18.0)).await;
    assert_eq!(fake.take(), ["profile balanced"]);
    let p = part(&hub);
    assert_eq!(p["profiles"]["active"], "balanced");
    assert_eq!(p["profiles"]["auto"], Value::Null);
    assert_eq!(
        p["autoSaver"],
        json!({"seq": 2, "event": "restored", "profile": "balanced", "reason": "plugged", "percent": 18})
    );
}

#[tokio::test]
async fn a_profile_picked_after_the_switch_is_kept() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("balanced")).await;
    service.set_battery(on_battery(20.0)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);

    // From the tile.
    service.set_profile("performance").await.unwrap();
    assert_eq!(fake.take(), ["profile performance"]);
    assert_eq!(part(&hub)["profiles"]["auto"], Value::Null);
    service.set_battery(on_battery(17.0)).await;
    service.set_battery(plugged(17.0)).await;
    assert!(fake.take().is_empty());

    // From elsewhere (GNOME's settings): the daemon's notice.
    service.set_battery(on_battery(17.0)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    service.set_profiles(profiles("balanced")).await;
    assert_eq!(part(&hub)["profiles"]["auto"], Value::Null);
    service.set_battery(plugged(17.0)).await;
    assert!(fake.take().is_empty());
}

#[tokio::test]
async fn a_reading_from_before_the_switch_is_no_pick() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("balanced")).await;
    let read_at = service.profile_generation();
    service.set_battery(on_battery(20.0)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    // Read before the switch, applied after.
    service
        .set_profiles_read(profiles("balanced"), read_at)
        .await;
    assert_eq!(part(&hub)["profiles"]["active"], "power-saver");
    assert_eq!(part(&hub)["profiles"]["auto"], "balanced");
}

#[tokio::test]
async fn already_on_power_saver_or_without_the_daemon_nothing() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_battery(on_battery(10.0)).await;
    assert!(fake.take().is_empty());
    assert_eq!(part(&hub)["autoSaver"], Value::Null);

    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("power-saver")).await;
    service.set_battery(on_battery(10.0)).await;
    service.set_battery(plugged(10.0)).await;
    assert!(fake.take().is_empty());
    assert_eq!(part(&hub)["autoSaver"], Value::Null);
}

#[tokio::test]
async fn a_refused_switch_is_tried_again() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("balanced")).await;
    fake.refuse.store(true, Ordering::SeqCst);
    service.set_battery(on_battery(20.0)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    assert_eq!(part(&hub)["profiles"]["active"], "balanced");
    assert_eq!(part(&hub)["profiles"]["auto"], Value::Null);
    fake.refuse.store(false, Ordering::SeqCst);
    service.set_battery(on_battery(19.0)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    assert_eq!(part(&hub)["profiles"]["auto"], "balanced");
}

#[tokio::test]
async fn the_switch_survives_a_restart_and_a_daemon_restart() {
    let store = Store::open_in_memory().unwrap();
    {
        let (service, fake, _) = setup(&store);
        service.set_profiles(profiles("performance")).await;
        service.set_battery(on_battery(15.0)).await;
        assert_eq!(fake.take(), ["profile power-saver"]);
    }
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("power-saver")).await;
    assert_eq!(part(&hub)["profiles"]["auto"], "performance");
    service.set_battery(on_battery(14.0)).await;
    assert!(fake.take().is_empty());

    // The daemon goes and comes back on another profile, still low.
    service.set_profiles(None).await;
    service.set_profiles(profiles("balanced")).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    assert_eq!(part(&hub)["profiles"]["auto"], "performance");

    service.set_battery(plugged(14.0)).await;
    assert_eq!(fake.take(), ["profile performance"]);
}

#[tokio::test]
async fn a_choice_after_the_switch_survives_a_restart() {
    let store = Store::open_in_memory().unwrap();
    {
        let (service, fake, _) = setup(&store);
        service.set_profiles(profiles("balanced")).await;
        service.set_battery(on_battery(15.0)).await;
        service.set_profile("balanced").await.unwrap();
        assert_eq!(fake.take(), ["profile power-saver", "profile balanced"]);
    }
    let (service, fake, _) = setup(&store);
    service.set_profiles(profiles("balanced")).await;
    service.set_battery(on_battery(14.0)).await;
    assert!(fake.take().is_empty());
}

#[tokio::test]
async fn a_refused_restore_is_tried_again() {
    let store = Store::open_in_memory().unwrap();
    let (service, fake, hub) = setup(&store);
    service.set_profiles(profiles("balanced")).await;
    service.set_battery(on_battery(20.0)).await;
    assert_eq!(fake.take(), ["profile power-saver"]);
    fake.refuse.store(true, Ordering::SeqCst);
    service.set_battery(plugged(20.0)).await;
    assert_eq!(fake.take(), ["profile balanced"]);
    assert_eq!(part(&hub)["profiles"]["auto"], "balanced");
    fake.refuse.store(false, Ordering::SeqCst);
    service.set_battery(plugged(21.0)).await;
    assert_eq!(fake.take(), ["profile balanced"]);
    assert_eq!(part(&hub)["profiles"]["auto"], Value::Null);
}

/// The plug sound's edge from UPower's raw values (`IsPresent`, `State`,
/// `OnBattery`), as the follower derives them.
fn plug_edges(
    plug: &mut super::plug::Plug,
    readings: &[(u32, bool)],
    at: tokio::time::Instant,
) -> Vec<Option<crate::notifications::sound::Event>> {
    readings
        .iter()
        .map(|&(state, on_battery)| {
            let power = crate::attention::battery::power(true, state, Some(on_battery));
            plug.reading(power, at)
        })
        .collect()
}

#[test]
fn the_plug_sound_comes_with_line_power_not_the_battery_state() {
    use crate::notifications::sound::Event;
    let t = tokio::time::Instant::now();
    let mut plug = super::plug::Plug::default();
    // On battery; plugged in: OnBattery flips while the battery still reads
    // discharging, then pending charge, then charging. One sound, at once.
    let edges = plug_edges(
        &mut plug,
        &[(2, true), (2, false), (5, false), (1, false), (4, false)],
        t,
    );
    assert_eq!(edges, [None, Some(Event::PowerPlug), None, None, None]);
    // Unplugged: the battery may read charging a moment longer.
    let edges = plug_edges(&mut plug, &[(1, true), (2, true)], t);
    assert_eq!(edges, [None, Some(Event::PowerUnplug)]);
}

#[test]
fn line_power_and_state_changing_apart_on_waking_stay_silent() {
    use std::time::Duration;
    let t = tokio::time::Instant::now();
    // Plugged in while asleep: OnBattery first on waking, the state later.
    let mut plug = super::plug::Plug::default();
    plug_edges(&mut plug, &[(2, true)], t);
    plug.sleeping(t);
    let edges = plug_edges(
        &mut plug,
        &[(2, false), (5, false), (1, false)],
        t + Duration::from_secs(2),
    );
    assert_eq!(edges, [None, None, None]);
    // Unplugged while asleep: the state first, OnBattery later, one change.
    let mut plug = super::plug::Plug::default();
    plug_edges(&mut plug, &[(1, false)], t);
    plug.sleeping(t);
    let edges = plug_edges(
        &mut plug,
        &[(2, false), (2, true)],
        t + Duration::from_secs(2),
    );
    assert_eq!(edges, [None, None]);
    // A real unplug afterwards still sounds.
    plug_edges(&mut plug, &[(1, false)], t + Duration::from_secs(60));
    let edges = plug_edges(&mut plug, &[(2, true)], t + Duration::from_secs(61));
    assert_eq!(
        edges,
        [Some(crate::notifications::sound::Event::PowerUnplug)]
    );
}
