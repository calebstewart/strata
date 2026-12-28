use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{Awake, Inhibitor, Kind, PART};
use crate::logind::{Held, Hold};
use crate::state::StateHub;

/// Counts the inhibitors held, and the `sleep` ones among them; refuses
/// while `refuse` is set, and takes `delay` seconds to answer (a slow
/// system bus).
#[derive(Clone, Default)]
struct Fake {
    held: Arc<AtomicUsize>,
    sleep: Arc<AtomicUsize>,
    refuse: Arc<AtomicBool>,
    delay: Arc<AtomicU64>,
    /// The kinds taken, in order.
    taken: Arc<std::sync::Mutex<Vec<Kind>>>,
}

struct Guard(Arc<AtomicUsize>, Option<Arc<AtomicUsize>>);

impl Hold for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        if let Some(sleep) = &self.1 {
            sleep.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Inhibitor for Fake {
    fn take(&self, kind: Kind) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>> {
        Box::pin(async move {
            let delay = self.delay.load(Ordering::SeqCst);
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay)).await;
            }
            if self.refuse.load(Ordering::SeqCst) {
                return Err("access denied".into());
            }
            self.held.fetch_add(1, Ordering::SeqCst);
            self.taken.lock().unwrap().push(kind);
            let sleep = (kind.as_str() == "sleep").then(|| {
                self.sleep.fetch_add(1, Ordering::SeqCst);
                self.sleep.clone()
            });
            Ok(Box::new(Guard(self.held.clone(), sleep)) as Held)
        })
    }
}

/// The wall clock, in unix ms, moved by hand.
static START: i64 = 1_797_000_000_000;

struct Setup {
    awake: Arc<Awake>,
    fake: Fake,
    hub: Arc<StateHub>,
    wall: Arc<AtomicI64>,
}

impl Setup {
    /// Time passes, on the wall clock and on tokio's alike.
    async fn pass(&self, secs: u64) {
        self.wall.fetch_add(secs as i64 * 1000, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }

    /// The machine sleeps: the wall clock moves, tokio's does not.
    fn suspend(&self, secs: u64) {
        self.wall.fetch_add(secs as i64 * 1000, Ordering::SeqCst);
    }
}

fn setup_all() -> Setup {
    let hub = Arc::new(StateHub::new());
    let fake = Fake::default();
    let wall = Arc::new(AtomicI64::new(START));
    let clock = {
        let wall = wall.clone();
        Arc::new(move || wall.load(Ordering::SeqCst))
    };
    let awake = Awake::with_clock(hub.clone(), Box::new(fake.clone()), clock);
    Setup {
        awake,
        fake,
        hub,
        wall,
    }
}

fn setup() -> (Arc<Awake>, Fake, Arc<StateHub>) {
    let s = setup_all();
    (s.awake, s.fake, s.hub)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot().parts[PART].clone()
}

fn held(fake: &Fake) -> usize {
    fake.held.load(Ordering::SeqCst)
}

/// The `sleep` inhibitors held (keep awake's while locked).
fn sleeping(fake: &Fake) -> usize {
    fake.sleep.load(Ordering::SeqCst)
}

#[tokio::test]
async fn starts_off() {
    let (_awake, fake, hub) = setup();
    let p = part(&hub);
    assert_eq!(p["on"], false);
    assert_eq!(p["until"], Value::Null);
    assert_eq!(p["inhibiting"], false);
    assert_eq!(held(&fake), 0);
}

#[tokio::test]
async fn on_holds_the_inhibitor_until_off() {
    let (awake, fake, hub) = setup();
    awake.set(true, None).await.unwrap();
    assert_eq!(held(&fake), 1);
    assert_eq!(part(&hub)["on"], true);
    assert_eq!(part(&hub)["inhibiting"], true);
    assert_eq!(part(&hub)["until"], Value::Null);

    // On again keeps the one inhibitor.
    awake.set(true, None).await.unwrap();
    assert_eq!(held(&fake), 1);

    awake.set(false, None).await.unwrap();
    assert_eq!(held(&fake), 0);
    assert_eq!(part(&hub)["on"], false);
}

#[tokio::test]
async fn locking_swaps_idle_for_sleep_and_unlocking_swaps_back() {
    let (awake, fake, hub) = setup();
    awake.set(true, None).await.unwrap();
    assert_eq!(part(&hub)["inhibitor"], "idle");
    awake.set_locked(true).await;
    // The screens may go off behind the lock; the machine stays up.
    assert_eq!(held(&fake), 1);
    assert_eq!(sleeping(&fake), 1);
    // Locking never turns it off.
    assert_eq!(part(&hub)["on"], true);
    assert_eq!(part(&hub)["locked"], true);
    assert_eq!(part(&hub)["inhibiting"], true);
    assert_eq!(part(&hub)["inhibitor"], "sleep");

    awake.set_locked(false).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(sleeping(&fake), 0);
    assert_eq!(part(&hub)["inhibitor"], "idle");

    awake.set(false, None).await.unwrap();
    assert_eq!(held(&fake), 0);
    assert_eq!(part(&hub)["inhibitor"], Value::Null);
}

#[tokio::test]
async fn a_refused_swap_keeps_the_one_it_has() {
    let (awake, fake, hub) = setup();
    awake.set(true, None).await.unwrap();
    fake.refuse.store(true, Ordering::SeqCst);
    awake.set_locked(true).await;
    // No sleep inhibitor: the idle one stays, so the machine stays up.
    assert_eq!(held(&fake), 1);
    assert_eq!(sleeping(&fake), 0);
    assert_eq!(part(&hub)["inhibitor"], "idle");
    assert_eq!(part(&hub)["error"], "access denied");
}

#[tokio::test]
async fn on_while_locked_holds_sleep_until_the_unlock() {
    let (awake, fake, hub) = setup();
    awake.set_locked(true).await;
    awake.set(true, Some(30)).await.unwrap();
    assert_eq!(sleeping(&fake), 1);
    assert_eq!(part(&hub)["on"], true);
    awake.set_locked(false).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(sleeping(&fake), 0);
}

#[tokio::test(start_paused = true)]
async fn a_timed_one_runs_out() {
    let t = setup_all();
    t.awake.set(true, Some(30)).await.unwrap();
    assert_eq!(part(&t.hub)["until"], START + 30 * 60_000);
    assert_eq!(part(&t.hub)["minutes"], 30);

    t.pass(29 * 60).await;
    assert_eq!(held(&t.fake), 1);
    t.pass(2 * 60).await;
    assert_eq!(held(&t.fake), 0);
    assert_eq!(part(&t.hub)["on"], false);
    assert_eq!(part(&t.hub)["until"], Value::Null);
    assert_eq!(part(&t.hub)["minutes"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn it_runs_out_by_the_wall_clock_after_a_suspend() {
    let t = setup_all();
    t.awake.set(true, Some(30)).await.unwrap();
    t.pass(60).await;
    // Eight hours asleep: tokio's clock stood still.
    t.suspend(8 * 3600);
    assert_eq!(part(&t.hub)["on"], true);
    // Within a minute of waking it notices.
    t.pass(60).await;
    assert_eq!(part(&t.hub)["on"], false);
    assert_eq!(held(&t.fake), 0);
}

#[tokio::test(start_paused = true)]
async fn a_new_switch_cancels_the_old_timer() {
    let t = setup_all();
    t.awake.set(true, Some(30)).await.unwrap();
    t.pass(20 * 60).await;
    // Until turned off now: the 30 min timer must not end it.
    t.awake.set(true, None).await.unwrap();
    t.pass(20 * 60).await;
    assert_eq!(held(&t.fake), 1);
    assert_eq!(part(&t.hub)["on"], true);

    // A fresh 60 min restarts the clock.
    t.awake.set(true, Some(60)).await.unwrap();
    t.pass(59 * 60).await;
    assert_eq!(part(&t.hub)["on"], true);
    t.pass(2 * 60).await;
    assert_eq!(part(&t.hub)["on"], false);
}

#[tokio::test(start_paused = true)]
async fn it_runs_out_behind_the_lock() {
    let t = setup_all();
    t.awake.set(true, Some(30)).await.unwrap();
    t.awake.set_locked(true).await;
    t.pass(31 * 60).await;
    assert_eq!(part(&t.hub)["on"], false);
    t.awake.set_locked(false).await;
    assert_eq!(held(&t.fake), 0);
}

#[tokio::test(start_paused = true)]
async fn get_never_waits_on_logind() {
    let t = setup_all();
    t.awake.set(true, None).await.unwrap();
    t.awake.set_locked(true).await;
    // The unlock's Inhibit call takes 10 s.
    t.fake.delay.store(10, Ordering::SeqCst);
    let unlock = tokio::spawn({
        let awake = t.awake.clone();
        async move { awake.set_locked(false).await }
    });
    tokio::task::yield_now().await;
    // Meanwhile the tile asks: it is on, right away.
    assert_eq!(t.awake.get()["on"], true);
    unlock.await.unwrap();
    assert_eq!(t.awake.get()["inhibiting"], true);
}

#[tokio::test(start_paused = true)]
async fn lock_changes_apply_in_order() {
    let t = setup_all();
    t.awake.set(true, None).await.unwrap();
    let sink = t.awake.lock_sink();
    // A lock cancelled at once, then a slow bus for the unlock's take.
    t.fake.delay.store(1, Ordering::SeqCst);
    sink(true);
    sink(false);
    sink(true);
    sink(false);
    t.pass(10).await;
    assert_eq!(part(&t.hub)["locked"], false);
    assert_eq!(held(&t.fake), 1);
}

#[tokio::test(start_paused = true)]
async fn a_refusal_on_unlock_is_retried() {
    let t = setup_all();
    t.awake.set(true, None).await.unwrap();
    t.awake.set_locked(true).await;
    t.fake.refuse.store(true, Ordering::SeqCst);
    t.awake.set_locked(false).await;
    assert_eq!(part(&t.hub)["error"], "access denied");
    // Still refused at 5 s (the sleep one kept meanwhile), then logind is
    // back: taken by the 15 s retry.
    t.pass(6).await;
    assert_eq!(sleeping(&t.fake), 1);
    t.fake.refuse.store(false, Ordering::SeqCst);
    t.pass(10).await;
    assert_eq!(held(&t.fake), 1);
    assert_eq!(sleeping(&t.fake), 0);
    assert_eq!(part(&t.hub)["inhibitor"], "idle");
    assert_eq!(part(&t.hub)["error"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn a_new_duration_while_refused_keeps_it_on() {
    let t = setup_all();
    t.awake.set(true, None).await.unwrap();
    t.awake.set_locked(true).await;
    t.fake.refuse.store(true, Ordering::SeqCst);
    t.awake.set_locked(false).await;
    // Still refused: the user picks 2 h. It stays on, now timed.
    let reply = t.awake.set(true, Some(120)).await.unwrap();
    assert_eq!(reply["on"], true);
    assert_eq!(reply["minutes"], 120);
    assert_eq!(reply["error"], "access denied");
    assert_eq!(part(&t.hub)["on"], true);
    // The retry goes on and takes it once logind is back.
    t.fake.refuse.store(false, Ordering::SeqCst);
    t.pass(60).await;
    assert_eq!(held(&t.fake), 1);
    assert_eq!(sleeping(&t.fake), 0);
    assert_eq!(part(&t.hub)["error"], Value::Null);
    // And the new timer runs.
    t.pass(120 * 60).await;
    assert_eq!(part(&t.hub)["on"], false);
}

#[tokio::test(start_paused = true)]
async fn the_retry_stops_when_no_longer_wanted() {
    let t = setup_all();
    t.awake.set(true, None).await.unwrap();
    t.awake.set_locked(true).await;
    t.fake.refuse.store(true, Ordering::SeqCst);
    t.awake.set_locked(false).await;
    t.awake.set_locked(true).await;
    t.fake.refuse.store(false, Ordering::SeqCst);
    t.pass(120).await;
    // Locked again: the sleep one it kept is what it wants.
    assert_eq!(held(&t.fake), 1);
    assert_eq!(sleeping(&t.fake), 1);
    assert_eq!(part(&t.hub)["error"], Value::Null);
}

#[tokio::test]
async fn a_refused_inhibitor_leaves_it_off() {
    let (awake, fake, hub) = setup();
    fake.refuse.store(true, Ordering::SeqCst);
    let err = awake.set(true, None).await.unwrap_err();
    assert!(err.message.contains("access denied"), "{}", err.message);
    assert_eq!(part(&hub)["on"], false);
    assert_eq!(part(&hub)["error"], "access denied");
}

#[tokio::test]
async fn a_refusal_on_unlock_stays_on_and_says_why() {
    let (awake, fake, hub) = setup();
    awake.set(true, None).await.unwrap();
    awake.set_locked(true).await;
    fake.refuse.store(true, Ordering::SeqCst);
    awake.set_locked(false).await;
    assert_eq!(part(&hub)["on"], true);
    assert_eq!(part(&hub)["inhibitor"], "sleep");
    assert_eq!(part(&hub)["error"], "access denied");

    // Turning it off clears the error.
    awake.set(false, None).await.unwrap();
    assert_eq!(part(&hub)["error"], Value::Null);
}

#[tokio::test]
async fn rejects_bad_durations() {
    let (awake, _fake, _hub) = setup();
    assert!(awake.set(true, Some(0)).await.is_err());
    assert!(awake.set(true, Some(super::MAX_MINUTES + 1)).await.is_err());
    assert!(awake.set(false, Some(30)).await.is_err());
}

// ---- holders, and surviving a restart ----

#[tokio::test]
async fn the_part_lists_the_apps_holding_the_machine_up() {
    let (awake, _fake, hub) = setup();
    assert_eq!(part(&hub)["holders"], serde_json::json!([]));
    let holders = serde_json::json!([{ "app": "Files", "what": ["sleep"], "held": true }]);
    awake.set_holders(holders.clone());
    assert_eq!(part(&hub)["holders"], holders);
    assert_eq!(awake.get()["holders"], holders);
    // A switch keeps them.
    awake.set(true, None).await.unwrap();
    assert_eq!(part(&hub)["holders"], holders);
}

// Classes no desktop entry names, so each shows as itself.
const VIDEO: &str = "strata.test.Video";
const OTHER: &str = "strata.test.Other";

#[tokio::test]
async fn windows_holding_idle_off_are_listed_once_per_app() {
    let s = setup_all();
    s.awake
        .set_windows(vec![VIDEO.into(), VIDEO.into(), OTHER.into()]);
    let holders = part(&s.hub)["holders"].clone();
    assert_eq!(
        holders,
        serde_json::json!([
            {"id": format!("w:{OTHER}"), "source": "window", "app": OTHER, "appId": OTHER,
             "reason": null, "what": ["idle"], "since": START, "held": true},
            {"id": format!("w:{VIDEO}"), "source": "window", "app": VIDEO, "appId": VIDEO,
             "reason": null, "what": ["idle"], "since": START, "held": true},
        ])
    );
    assert_eq!(s.awake.get()["holders"], holders);
    // A switch keeps them.
    s.awake.set(true, None).await.unwrap();
    assert_eq!(part(&s.hub)["holders"], holders);
}

#[tokio::test]
async fn a_window_holder_keeps_when_it_was_first_seen() {
    let s = setup_all();
    s.awake.set_windows(vec![VIDEO.into()]);
    s.wall.fetch_add(60_000, Ordering::SeqCst);
    // Read again, and with another window of the same app: no change.
    s.awake.set_windows(vec![VIDEO.into(), VIDEO.into()]);
    s.awake.set_windows(vec![OTHER.into(), VIDEO.into()]);
    let holders = part(&s.hub)["holders"].clone();
    assert_eq!(holders[0]["appId"], VIDEO);
    assert_eq!(holders[0]["since"], START);
    assert_eq!(holders[1]["appId"], OTHER);
    assert_eq!(holders[1]["since"], START + 60_000);
    // Gone, then back: seen anew.
    s.awake.set_windows(vec![OTHER.into()]);
    s.awake.set_windows(vec![OTHER.into(), VIDEO.into()]);
    let holders = part(&s.hub)["holders"].clone();
    assert_eq!(holders[1]["appId"], VIDEO);
    assert_eq!(holders[1]["since"], START + 60_000);
    s.awake.set_windows(vec![]);
    assert_eq!(part(&s.hub)["holders"], serde_json::json!([]));
}

#[tokio::test]
async fn an_app_holding_through_the_portal_too_shows_once() {
    let (awake, _fake, hub) = setup();
    let files = serde_json::json!({
        "id": "h1", "source": "portal", "app": "Video", "appId": VIDEO.to_lowercase(),
        "reason": "playing", "what": ["idle"], "held": true
    });
    awake.set_windows(vec![VIDEO.into(), OTHER.into()]);
    awake.set_holders(serde_json::json!([files.clone()]));
    let holders = part(&hub)["holders"].clone();
    assert_eq!(holders.as_array().unwrap().len(), 2);
    assert_eq!(holders[0], files);
    assert_eq!(holders[1]["appId"], OTHER);
    // A portal holder that holds nothing awake (logging out only, or let
    // go while locked) does not hide the window.
    for portal in [
        serde_json::json!({"appId": VIDEO, "what": ["shutdown"], "held": true}),
        serde_json::json!({"appId": VIDEO, "what": ["idle"], "held": false}),
    ] {
        awake.set_holders(serde_json::json!([portal]));
        let holders = part(&hub)["holders"].clone();
        assert_eq!(holders.as_array().unwrap().len(), 3, "{portal}");
    }
    // Another id, the same name (a desktop entry's id, a short class).
    awake.set_holders(serde_json::json!([
        {"app": OTHER, "appId": "org.example.Other", "what": ["idle"], "held": true}
    ]));
    let holders = part(&hub)["holders"].clone();
    assert_eq!(holders.as_array().unwrap().len(), 2);
    assert_eq!(holders[1]["appId"], VIDEO);
}

/// The fd store: what was stored and removed, by name.
#[derive(Clone, Default)]
struct Store {
    stored: Arc<std::sync::Mutex<Vec<String>>>,
    removed: Arc<std::sync::Mutex<Vec<String>>>,
}

impl crate::fdstore::FdStore for Store {
    fn store(&self, name: &str, _: &Held) {
        self.stored.lock().unwrap().push(name.to_owned());
    }
    fn remove(&self, name: &str) {
        self.removed.lock().unwrap().push(name.to_owned());
    }
}

struct Kept {
    awake: Arc<Awake>,
    fake: Fake,
    hub: Arc<StateHub>,
    wall: Arc<AtomicI64>,
    store: Store,
    dir: std::path::PathBuf,
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Keep awake as the daemon runs it: a store, and a file in a fresh
/// directory, holding `saved` from before the "restart" when given.
fn kept(name: &str, saved: Option<Value>) -> Kept {
    let dir = std::env::temp_dir().join(format!("strata-awake-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("awake.json");
    if let Some(saved) = saved {
        std::fs::write(&path, saved.to_string()).unwrap();
    }
    let hub = Arc::new(StateHub::new());
    let fake = Fake::default();
    let wall = Arc::new(AtomicI64::new(START));
    let clock = {
        let wall = wall.clone();
        Arc::new(move || wall.load(Ordering::SeqCst))
    };
    let store = Store::default();
    let awake = Awake::build(
        hub.clone(),
        Box::new(fake.clone()),
        clock,
        Box::new(store.clone()),
        Some(path),
    );
    Kept {
        awake,
        fake,
        hub,
        wall,
        store,
        dir,
    }
}

/// An inhibitor systemd kept: counted by the fake, as if just taken.
fn kept_fd(fake: &Fake) -> Held {
    fake.held.fetch_add(1, Ordering::SeqCst);
    Box::new(Guard(fake.held.clone(), None))
}

#[tokio::test]
async fn the_inhibitor_goes_to_the_store_and_the_switch_to_the_file() {
    let k = kept("store", None);
    k.awake.set(true, Some(30)).await.unwrap();
    assert_eq!(*k.store.stored.lock().unwrap(), vec!["awake".to_owned()]);
    let saved: Value =
        serde_json::from_slice(&std::fs::read(k.dir.join("awake.json")).unwrap()).unwrap();
    assert_eq!(saved["on"], true);
    assert_eq!(saved["minutes"], 30);
    assert_eq!(saved["until"], START + 30 * 60_000);

    k.awake.set_locked(true).await;
    assert_eq!(
        *k.store.stored.lock().unwrap(),
        vec!["awake".to_owned(), "awake-sleep".to_owned()]
    );
    assert_eq!(*k.store.removed.lock().unwrap(), vec!["awake".to_owned()]);
    k.awake.set(false, None).await.unwrap();
    let saved: Value =
        serde_json::from_slice(&std::fs::read(k.dir.join("awake.json")).unwrap()).unwrap();
    assert_eq!(saved["on"], false);
}

#[tokio::test]
async fn after_a_restart_it_is_on_again_with_the_kept_inhibitor() {
    let k = kept(
        "forever",
        Some(serde_json::json!({ "on": true, "until": null, "minutes": null })),
    );
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Idle, fd)]).await;
    assert_eq!(part(&k.hub)["on"], true);
    assert_eq!(part(&k.hub)["inhibiting"], true);
    // The kept one, not a new one.
    assert_eq!(held(&k.fake), 1);
    assert!(k.store.stored.lock().unwrap().is_empty());
    k.awake.set(false, None).await.unwrap();
    assert_eq!(held(&k.fake), 0);
}

#[tokio::test(start_paused = true)]
async fn after_a_restart_a_timer_goes_on_with_the_time_left() {
    let k = kept(
        "timed",
        Some(serde_json::json!({ "on": true, "until": START + 10 * 60_000, "minutes": 30 })),
    );
    // No inhibitor was kept (strata-core ran by hand): taken again.
    k.awake.recover(vec![]).await;
    assert_eq!(part(&k.hub)["on"], true);
    assert_eq!(part(&k.hub)["minutes"], 30);
    assert_eq!(held(&k.fake), 1);
    assert_eq!(*k.store.stored.lock().unwrap(), vec!["awake".to_owned()]);

    for _ in 0..9 {
        k.wall.fetch_add(60_000, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
    assert_eq!(part(&k.hub)["on"], true);
    k.wall.fetch_add(60_000, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert_eq!(part(&k.hub)["on"], false);
    assert_eq!(held(&k.fake), 0);
}

#[tokio::test]
async fn after_a_restart_a_timer_that_ran_out_meanwhile_is_off() {
    let k = kept(
        "ran-out",
        Some(serde_json::json!({ "on": true, "until": START - 1, "minutes": 30 })),
    );
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Idle, fd)]).await;
    assert_eq!(part(&k.hub)["on"], false);
    assert_eq!(held(&k.fake), 0);
    assert_eq!(*k.store.removed.lock().unwrap(), vec!["awake".to_owned()]);
}

#[tokio::test]
async fn after_a_restart_with_nothing_saved_it_stays_off() {
    let k = kept("nothing", None);
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Idle, fd)]).await;
    assert_eq!(part(&k.hub)["on"], false);
    assert_eq!(held(&k.fake), 0);
    assert_eq!(*k.store.removed.lock().unwrap(), vec!["awake".to_owned()]);
}

#[tokio::test]
async fn after_a_restart_locked_the_sleep_one_is_kept_and_swapped_on_unlock() {
    let k = kept(
        "locked",
        Some(serde_json::json!({ "on": true, "until": null, "minutes": null })),
    );
    // Locked before the restart: systemd kept the sleep one. The new
    // daemon does not know it is locked yet, so it swaps to idle at once.
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Sleep, fd)]).await;
    assert_eq!(part(&k.hub)["inhibitor"], "idle");
    assert_eq!(held(&k.fake), 1);
    assert_eq!(*k.store.stored.lock().unwrap(), vec!["awake".to_owned()]);
    assert_eq!(
        *k.store.removed.lock().unwrap(),
        vec!["awake-sleep".to_owned()]
    );
}

#[tokio::test]
async fn after_a_restart_both_kept_keeps_the_one_wanted() {
    let k = kept(
        "both",
        Some(serde_json::json!({ "on": true, "until": null, "minutes": null })),
    );
    let sleep = kept_fd(&k.fake);
    let idle = kept_fd(&k.fake);
    k.awake
        .recover(vec![(Kind::Sleep, sleep), (Kind::Idle, idle)])
        .await;
    assert_eq!(held(&k.fake), 1);
    assert!(k.store.stored.lock().unwrap().is_empty());
    assert_eq!(
        *k.store.removed.lock().unwrap(),
        vec!["awake-sleep".to_owned()]
    );
}

// ---- logind's holders and strata-idled's state ----

fn group(pid: u32, who: &str, why: &str, what: &[&str], screensaver: bool) -> super::logind::Group {
    super::logind::Group {
        pid,
        who: who.into(),
        why: why.into(),
        what: what.iter().map(|w| (*w).to_owned()).collect(),
        screensaver,
    }
}

#[tokio::test]
async fn logind_holders_follow_the_portal_and_come_before_windows() {
    let s = setup_all();
    s.awake.set_windows(vec![VIDEO.into(), OTHER.into()]);
    s.awake.set_logind(vec![
        group(13, "restic", "backing up home", &["sleep"], false),
        // A ScreenSaver caller that is the window's app: shows once, as
        // the caller with its reason.
        group(20, VIDEO, "Playing video", &["idle"], true),
    ]);
    let holders = part(&s.hub)["holders"].clone();
    let sources: Vec<&str> = holders
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["logind", "screensaver", "window"]);
    assert_eq!(holders[1]["appId"], VIDEO);
    assert_eq!(holders[1]["reason"], "Playing video");
    assert_eq!(holders[2]["appId"], OTHER);

    // The same app through the portal: the portal's shows, not the caller.
    s.awake.set_holders(serde_json::json!([
        {"id": "h1", "source": "portal", "app": "Video", "appId": VIDEO,
         "reason": "playing", "what": ["idle"], "held": true}
    ]));
    let holders = part(&s.hub)["holders"].clone();
    let sources: Vec<&str> = holders
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["portal", "logind", "window"]);

    // Gone from logind: gone from the part.
    s.awake.set_logind(vec![]);
    assert_eq!(part(&s.hub)["holders"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn the_part_carries_strata_idleds_state() {
    let (awake, _fake, hub) = setup();
    assert_eq!(part(&hub)["idle"], Value::Null);
    let idle = serde_json::json!({"lockAfter": 180, "step": ""});
    awake.set_idle(idle.clone());
    assert_eq!(part(&hub)["idle"], idle);
    // A switch keeps it.
    awake.set(true, None).await.unwrap();
    assert_eq!(part(&hub)["idle"], idle);
    assert_eq!(awake.get()["idle"], idle);
    awake.set_idle(Value::Null);
    assert_eq!(part(&hub)["idle"], Value::Null);
}

// The agents' hold (`super::agents`).

fn working(id: &str) -> super::agents::Holder {
    super::agents::Holder {
        id: id.into(),
        title: format!("session {id}"),
        reason: Some("Bash: cargo test".into()),
        since: START,
    }
}

fn taken(fake: &Fake) -> Vec<Kind> {
    fake.taken.lock().unwrap().clone()
}

#[tokio::test]
async fn a_working_session_holds_sleep_until_it_stops() {
    let (awake, fake, hub) = setup();
    awake.set_agents(vec![working("a")], true).await;
    assert_eq!((held(&fake), sleeping(&fake)), (1, 1));
    assert_eq!(taken(&fake), [Kind::Agents]);
    let p = part(&hub);
    assert_eq!(p["on"], false);
    assert_eq!(p["agents"], true);
    assert_eq!(p["inhibitor"], "sleep");
    assert_eq!(p["holders"][0]["source"], "agent");
    assert_eq!(p["holders"][0]["id"], "a:a");
    assert_eq!(p["holders"][0]["app"], "session a");
    assert_eq!(p["holders"][0]["what"], serde_json::json!(["sleep"]));

    // Another session, then the first gone: the same one inhibitor.
    awake
        .set_agents(vec![working("a"), working("b")], true)
        .await;
    awake.set_agents(vec![working("b")], true).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(part(&hub)["holders"].as_array().unwrap().len(), 1);

    awake.set_agents(vec![], true).await;
    assert_eq!(held(&fake), 0);
    let p = part(&hub);
    assert_eq!(p["agents"], false);
    assert_eq!(p["holders"], serde_json::json!([]));
}

#[tokio::test]
async fn the_lock_leaves_the_agents_hold_alone() {
    let (awake, fake, _hub) = setup();
    awake.set_agents(vec![working("a")], true).await;
    awake.set_locked(true).await;
    awake.set_locked(false).await;
    assert_eq!(taken(&fake), [Kind::Agents]);
    assert_eq!(held(&fake), 1);
}

#[tokio::test]
async fn keep_awake_stands_for_the_agents_and_hands_back_without_a_gap() {
    let (awake, fake, _hub) = setup();
    awake.set_agents(vec![working("a")], true).await;
    // On: keep awake's idle, which holds suspend too, in place of it.
    awake.set(true, None).await.unwrap();
    assert_eq!(taken(&fake), [Kind::Agents, Kind::Idle]);
    assert_eq!((held(&fake), sleeping(&fake)), (1, 0));
    awake.set_locked(true).await;
    assert_eq!(taken(&fake).last(), Some(&Kind::Sleep));
    // Off while a session works: the agents' sleep again, taken before
    // keep awake's goes.
    awake.set(false, None).await.unwrap();
    assert_eq!(taken(&fake).last(), Some(&Kind::Agents));
    assert_eq!((held(&fake), sleeping(&fake)), (1, 1));
    // The session stopping while keep awake is on changes nothing held.
    awake.set(true, None).await.unwrap();
    awake.set_agents(vec![], true).await;
    assert_eq!(held(&fake), 1);
    awake.set(false, None).await.unwrap();
    assert_eq!(held(&fake), 0);
}

#[tokio::test]
async fn a_refused_keep_awake_leaves_the_agents_hold_and_no_error() {
    let (awake, fake, hub) = setup();
    awake.set_agents(vec![working("a")], true).await;
    fake.refuse.store(true, Ordering::SeqCst);
    let err = awake.set(true, None).await.unwrap_err();
    assert!(err.message.contains("idle"), "{}", err.message);
    assert_eq!(held(&fake), 1);
    let p = part(&hub);
    assert_eq!(
        (p["on"].clone(), p["agents"].clone()),
        (false.into(), true.into())
    );
    assert_eq!(p["error"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn a_refused_agents_hold_is_retried() {
    let (awake, fake, hub) = setup();
    fake.refuse.store(true, Ordering::SeqCst);
    awake.set_agents(vec![working("a")], true).await;
    assert_eq!(held(&fake), 0);
    assert_eq!(part(&hub)["error"], "access denied");
    fake.refuse.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(part(&hub)["error"], Value::Null);
}

#[tokio::test]
async fn the_agents_hold_goes_to_the_store_but_not_the_file() {
    let k = kept("agents-store", None);
    k.awake.set_agents(vec![working("a")], true).await;
    assert_eq!(
        *k.store.stored.lock().unwrap(),
        vec!["awake-agents".to_owned()]
    );
    let saved: Value =
        serde_json::from_slice(&std::fs::read(k.dir.join("awake.json")).unwrap()).unwrap();
    assert_eq!(saved["on"], false);
    k.awake.set_agents(vec![], true).await;
    assert_eq!(
        *k.store.removed.lock().unwrap(),
        vec!["awake-agents".to_owned()]
    );
}

#[tokio::test(start_paused = true)]
async fn after_a_restart_the_agents_hold_waits_for_the_host() {
    let k = kept("agents-kept", None);
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Agents, fd)]).await;
    assert_eq!(held(&k.fake), 1);
    assert_eq!(part(&k.hub)["agents"], true);
    // No session working yet, the host not back: kept.
    k.awake.set_agents(vec![], false).await;
    assert_eq!(held(&k.fake), 1);
    assert!(k.fake.taken.lock().unwrap().is_empty());
    // The host is back and says none works: it goes.
    k.awake.set_agents(vec![], true).await;
    assert_eq!(held(&k.fake), 0);
    assert_eq!(
        *k.store.removed.lock().unwrap(),
        vec!["awake-agents".to_owned()]
    );
}

#[tokio::test(start_paused = true)]
async fn after_a_restart_the_agents_hold_goes_after_its_grace() {
    let k = kept("agents-grace", None);
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Agents, fd)]).await;
    k.wall.fetch_add(30_000, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(held(&k.fake), 1);
    // No watcher at all (agents.keepAwake turned off): the grace ends it.
    k.wall.fetch_add(31_000, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(31)).await;
    assert_eq!(held(&k.fake), 0);
    assert_eq!(part(&k.hub)["agents"], false);
}

#[tokio::test(start_paused = true)]
async fn after_a_restart_a_working_session_keeps_the_kept_hold() {
    let k = kept("agents-working", None);
    let fd = kept_fd(&k.fake);
    k.awake.recover(vec![(Kind::Agents, fd)]).await;
    k.awake.set_agents(vec![working("a")], false).await;
    k.wall.fetch_add(61_000, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(61)).await;
    // The kept one, still: never taken again.
    assert_eq!(held(&k.fake), 1);
    assert!(k.fake.taken.lock().unwrap().is_empty());
}

#[tokio::test]
async fn after_a_restart_keep_awake_on_and_the_agents_hold_kept() {
    let k = kept(
        "agents-and-on",
        Some(serde_json::json!({ "on": true, "until": null, "minutes": null })),
    );
    let idle = kept_fd(&k.fake);
    let agents = kept_fd(&k.fake);
    k.awake
        .recover(vec![(Kind::Agents, agents), (Kind::Idle, idle)])
        .await;
    // Keep awake's idle kept, the agents' let go.
    assert_eq!(held(&k.fake), 1);
    assert_eq!(
        *k.store.removed.lock().unwrap(),
        vec!["awake-agents".to_owned()]
    );
    assert_eq!(part(&k.hub)["inhibitor"], "idle");
}

#[tokio::test(start_paused = true)]
async fn a_suspend_by_hand_lets_the_agents_hold_go_for_a_minute() {
    let (awake, fake, _hub) = setup();
    awake.set_agents(vec![working("a")], true).await;
    awake.let_go_for_suspend("suspend anyway").await;
    assert_eq!(held(&fake), 0);
    // The session goes on working meanwhile: still let go.
    awake
        .set_agents(vec![working("a"), working("b")], true)
        .await;
    assert_eq!(held(&fake), 0);
    tokio::time::sleep(Duration::from_secs(30)).await;
    // A second suspend restarts the minute.
    awake.let_go_for_suspend("suspend anyway").await;
    tokio::time::sleep(Duration::from_secs(45)).await;
    assert_eq!(held(&fake), 0);
    tokio::time::sleep(Duration::from_secs(16)).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(taken(&fake), [Kind::Agents, Kind::Agents]);
}

#[tokio::test(start_paused = true)]
async fn a_suspend_by_hand_leaves_keep_awake_and_its_timer_alone() {
    let s = setup_all();
    s.awake.set(true, Some(2)).await.unwrap();
    s.awake.let_go_for_suspend("suspend anyway").await;
    assert_eq!(held(&s.fake), 1);
    assert_eq!(part(&s.hub)["on"], true);
    s.pass(121).await;
    assert_eq!(part(&s.hub)["on"], false);
}

#[tokio::test]
async fn turning_keep_awake_off_ignores_the_agents_refusal() {
    let (awake, fake, hub) = setup();
    fake.refuse.store(true, Ordering::SeqCst);
    awake.set_agents(vec![working("a")], true).await;
    assert!(awake.set(false, None).await.is_ok());
    // Listed, but not held: the tile shows the refusal, not "Held".
    let p = part(&hub);
    assert_eq!(p["holders"][0]["held"], false);
    assert_eq!(p["error"], "access denied");
    fake.refuse.store(false, Ordering::SeqCst);
    awake.set(true, None).await.unwrap();
    awake.set(false, None).await.unwrap();
    assert_eq!(part(&hub)["holders"][0]["held"], true);
}

#[tokio::test(start_paused = true)]
async fn a_suspend_by_hand_shows_the_sessions_not_held() {
    let (awake, _fake, hub) = setup();
    awake.set_agents(vec![working("a")], true).await;
    assert_eq!(part(&hub)["holders"][0]["held"], true);
    awake.let_go_for_suspend("suspend anyway").await;
    assert_eq!(part(&hub)["holders"][0]["held"], false);
}

#[tokio::test(start_paused = true)]
async fn the_hold_waits_for_a_host_that_left() {
    let s = setup_all();
    s.awake.set_agents(vec![working("a")], true).await;
    // The host leaves: its sessions are not known to work any more.
    s.awake.set_agents(vec![], false).await;
    assert_eq!(held(&s.fake), 1);
    // Back within the minute, the task still running: held throughout.
    s.pass(20).await;
    s.awake.set_agents(vec![working("a")], true).await;
    assert_eq!(held(&s.fake), 1);
    assert_eq!(taken(&s.fake), [Kind::Agents]);
    // It leaves again and stays away: the hold goes after the minute.
    s.awake.set_agents(vec![], false).await;
    s.pass(59).await;
    assert_eq!(held(&s.fake), 1);
    s.pass(2).await;
    assert_eq!(held(&s.fake), 0);
}

#[tokio::test]
async fn a_session_ending_without_a_host_lets_go_at_once() {
    let (awake, fake, _hub) = setup();
    // No host at all (terminal sessions only).
    awake.set_agents(vec![working("a")], false).await;
    awake.set_agents(vec![], false).await;
    assert_eq!(held(&fake), 0);
}
