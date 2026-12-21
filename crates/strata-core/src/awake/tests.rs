use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{Awake, Inhibitor, PART};
use crate::logind::Held;
use crate::state::StateHub;

/// Counts the inhibitors held; refuses while `refuse` is set.
#[derive(Clone, Default)]
struct Fake {
    held: Arc<AtomicUsize>,
    refuse: Arc<AtomicBool>,
}

struct Guard(Arc<AtomicUsize>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Inhibitor for Fake {
    fn take(&self) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>> {
        Box::pin(async move {
            if self.refuse.load(Ordering::SeqCst) {
                return Err("access denied".into());
            }
            self.held.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Guard(self.held.clone())) as Held)
        })
    }
}

fn setup() -> (Arc<Awake>, Fake, Arc<StateHub>) {
    let hub = Arc::new(StateHub::new());
    let fake = Fake::default();
    (Awake::new(hub.clone(), Box::new(fake.clone())), fake, hub)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot().parts[PART].clone()
}

fn held(fake: &Fake) -> usize {
    fake.held.load(Ordering::SeqCst)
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
async fn locking_lets_go_and_unlocking_takes_it_back() {
    let (awake, fake, hub) = setup();
    awake.set(true, None).await.unwrap();
    awake.clone().set_locked(true).await;
    assert_eq!(held(&fake), 0);
    // Locking never turns it off.
    assert_eq!(part(&hub)["on"], true);
    assert_eq!(part(&hub)["locked"], true);
    assert_eq!(part(&hub)["inhibiting"], false);

    awake.clone().set_locked(false).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(part(&hub)["inhibiting"], true);
}

#[tokio::test]
async fn on_while_locked_waits_for_the_unlock() {
    let (awake, fake, hub) = setup();
    awake.clone().set_locked(true).await;
    awake.set(true, Some(30)).await.unwrap();
    assert_eq!(held(&fake), 0);
    assert_eq!(part(&hub)["on"], true);
    awake.clone().set_locked(false).await;
    assert_eq!(held(&fake), 1);
}

#[tokio::test(start_paused = true)]
async fn a_timed_one_runs_out() {
    let (awake, fake, hub) = setup();
    let before = super::now_ms();
    awake.set(true, Some(30)).await.unwrap();
    let until = part(&hub)["until"].as_i64().unwrap();
    assert_eq!(part(&hub)["minutes"], 30);
    assert!(until >= before + 30 * 60_000);

    tokio::time::sleep(Duration::from_secs(29 * 60)).await;
    assert_eq!(held(&fake), 1);
    tokio::time::sleep(Duration::from_secs(2 * 60)).await;
    assert_eq!(held(&fake), 0);
    assert_eq!(part(&hub)["on"], false);
    assert_eq!(part(&hub)["until"], Value::Null);
    assert_eq!(part(&hub)["minutes"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn a_new_switch_cancels_the_old_timer() {
    let (awake, fake, hub) = setup();
    awake.set(true, Some(30)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    // Until turned off now: the 30 min timer must not end it.
    awake.set(true, None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    assert_eq!(held(&fake), 1);
    assert_eq!(part(&hub)["on"], true);

    // A fresh 60 min restarts the clock.
    awake.set(true, Some(60)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(59 * 60)).await;
    assert_eq!(part(&hub)["on"], true);
    tokio::time::sleep(Duration::from_secs(2 * 60)).await;
    assert_eq!(part(&hub)["on"], false);
}

#[tokio::test(start_paused = true)]
async fn it_runs_out_behind_the_lock() {
    let (awake, fake, hub) = setup();
    awake.set(true, Some(30)).await.unwrap();
    awake.clone().set_locked(true).await;
    tokio::time::sleep(Duration::from_secs(31 * 60)).await;
    assert_eq!(part(&hub)["on"], false);
    awake.clone().set_locked(false).await;
    assert_eq!(held(&fake), 0);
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
    awake.clone().set_locked(true).await;
    fake.refuse.store(true, Ordering::SeqCst);
    awake.clone().set_locked(false).await;
    assert_eq!(part(&hub)["on"], true);
    assert_eq!(part(&hub)["inhibiting"], false);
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
