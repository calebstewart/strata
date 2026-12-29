use std::sync::atomic::{AtomicI64, Ordering};

use super::*;

const T0: i64 = 1_798_000_000_000;
const MIN: i64 = 60_000;

/// Keeps what rang, newest first; ids count from 1.
#[derive(Default)]
struct Rang {
    all: Mutex<Vec<Ring>>,
    refuse: AtomicBool,
}

impl Ringer for Rang {
    fn ring(&self, ring: Ring) -> Result<u32, RpcError> {
        if self.refuse.load(Ordering::SeqCst) {
            return Err(RpcError::internal("refused"));
        }
        let mut all = self.all.lock().unwrap();
        all.insert(0, ring);
        Ok(all.len() as u32)
    }
}

struct Fixture {
    hub: Arc<StateHub>,
    ringer: Arc<Rang>,
    store: Store,
    now: Arc<AtomicI64>,
    timers: Arc<Timers>,
}

impl Fixture {
    fn new() -> Self {
        let hub = Arc::new(StateHub::new());
        let store = Store::open_in_memory().unwrap();
        let ringer = Arc::new(Rang::default());
        let now = Arc::new(AtomicI64::new(T0));
        let timers = Self::timers(&hub, &ringer, &store, &now);
        Self {
            hub,
            ringer,
            store,
            now,
            timers,
        }
    }

    fn timers(
        hub: &Arc<StateHub>,
        ringer: &Arc<Rang>,
        store: &Store,
        now: &Arc<AtomicI64>,
    ) -> Arc<Timers> {
        let clock = now.clone();
        Timers::with_clock(
            hub.clone(),
            ringer.clone(),
            store.clone(),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
        .unwrap()
    }

    /// A strata-core started again on the same store and ringer.
    fn restart(&mut self) {
        self.timers = Self::timers(&self.hub, &self.ringer, &self.store, &self.now);
    }

    fn advance(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }

    fn part(&self) -> Value {
        self.hub.snapshot().parts[PART].clone()
    }

    fn history(&self) -> Vec<Ring> {
        self.ringer.all.lock().unwrap().clone()
    }

    fn timer(&self, seconds: i64, label: &str) -> Value {
        self.timers
            .start(Start {
                seconds: Some(seconds),
                label: Some(label.into()),
                ..Start::default()
            })
            .unwrap()
    }
}

#[tokio::test]
async fn a_timer_rings_once_its_time_is_up() {
    let f = Fixture::new();
    let t = f.timer(600, "tea");
    assert_eq!(t["kind"], json!("timer"));
    assert_eq!(t["until"], json!(T0 + 10 * MIN));
    assert_eq!(f.part(), json!([t]));

    f.advance(10 * MIN - 1);
    assert!(f.timers.ring_due().is_empty());
    assert_eq!(f.part().as_array().unwrap().len(), 1);

    f.advance(1);
    let ids = f.timers.ring_due();
    assert_eq!(ids.len(), 1);
    assert_eq!(f.part(), json!([]));
    assert!(f.timers.list().is_empty());
    // Gone from the store too: a restart does not ring it again.
    assert!(load(&f.store.conn()).unwrap().is_empty());

    let history = f.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].summary, "tea");
    assert_eq!(history[0].body, "10 min timer");
}

#[tokio::test]
async fn an_alarm_rings_at_its_time() {
    let f = Fixture::new();
    let a = f
        .timers
        .start(Start {
            at: Some(T0 + 90 * MIN),
            ..Start::default()
        })
        .unwrap();
    assert_eq!(a["kind"], json!("alarm"));
    assert_eq!(a["seconds"], Value::Null);
    assert_eq!(a["label"], Value::Null);
    f.advance(90 * MIN);
    assert_eq!(f.timers.ring_due().len(), 1);
    let n = &f.history()[0];
    assert_eq!(n.summary, "Alarm");
    let body = n.body.as_str();
    assert!(body.starts_with("Alarm for "), "{body}");
    assert_eq!(body.len(), "Alarm for 07:30".len(), "{body}");
}

#[tokio::test]
async fn several_ring_soonest_first_and_the_rest_wait() {
    let f = Fixture::new();
    f.timer(300, "b");
    f.timer(60, "a");
    f.timer(3600, "c");
    let labels: Vec<Value> = f
        .part()
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["label"].clone())
        .collect();
    assert_eq!(labels, [json!("a"), json!("b"), json!("c")]);
    f.advance(5 * MIN);
    assert_eq!(f.timers.ring_due().len(), 2);
    assert_eq!(f.part().as_array().unwrap().len(), 1);
    assert_eq!(f.part()[0]["label"], json!("c"));
}

#[tokio::test]
async fn late_after_a_suspend_says_by_how_much() {
    let f = Fixture::new();
    f.timer(600, "tea");
    // The machine slept through it.
    f.advance(22 * MIN);
    f.timers.ring_due();
    assert_eq!(
        f.history()[0].body,
        "10 min timer\nLate by 12 min: the machine was asleep"
    );
}

#[tokio::test]
async fn a_few_seconds_late_is_on_time() {
    let f = Fixture::new();
    f.timer(600, "tea");
    f.advance(10 * MIN + 59_000);
    f.timers.ring_due();
    assert_eq!(f.history()[0].body, "10 min timer");
}

#[tokio::test]
async fn timers_come_back_after_a_restart() {
    let mut f = Fixture::new();
    f.timer(600, "tea");
    f.timer(7200, "laundry");
    let before = f.part();

    f.advance(MIN);
    f.restart();
    assert_eq!(f.part(), before);
    assert_eq!(f.timers.list().len(), 2);

    // Down past the first one's time (a reboot overnight): it rings on
    // start, late, and says why.
    f.advance(30 * MIN);
    f.restart();
    assert_eq!(f.timers.ring_due().len(), 1);
    assert_eq!(
        f.history()[0].body,
        "10 min timer\nLate by 21 min: strata-core was not running"
    );
    assert_eq!(f.part()[0]["label"], json!("laundry"));
}

#[tokio::test]
async fn cancel_takes_a_timer_out() {
    let mut f = Fixture::new();
    let id = f.timer(600, "tea")["id"].as_i64().unwrap();
    f.timers.cancel(id).unwrap();
    assert_eq!(f.part(), json!([]));
    assert_eq!(
        f.timers.cancel(id).unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );
    f.restart();
    f.advance(20 * MIN);
    assert!(f.timers.ring_due().is_empty());
    assert!(f.history().is_empty());
}

#[tokio::test]
async fn snooze_sets_it_again_for_five_minutes() {
    let f = Fixture::new();
    f.timer(600, "tea");
    f.advance(10 * MIN);
    let id = f.timers.ring_due()[0];

    f.advance(MIN);
    f.timers.answer(id, Answer::Snooze).unwrap();
    let part = f.part();
    assert_eq!(part.as_array().unwrap().len(), 1);
    assert_eq!(part[0]["label"], json!("tea"));
    assert_eq!(part[0]["kind"], json!("timer"));
    assert_eq!(part[0]["snoozed"], json!(true));
    assert_eq!(part[0]["until"], json!(T0 + 16 * MIN));

    // A second snooze of the same one does nothing.
    f.timers.answer(id, Answer::Snooze).unwrap();
    assert_eq!(f.part().as_array().unwrap().len(), 1);

    f.advance(5 * MIN);
    f.timers.ring_due();
    let n = &f.history()[0];
    assert_eq!(n.summary, "tea");
    assert_eq!(n.body, "Snoozed for 5 min");
}

#[tokio::test]
async fn a_snooze_that_fails_can_be_tried_again() {
    let f = Fixture::new();
    f.timer(60, "tea");
    f.advance(MIN);
    let id = f.timers.ring_due()[0];
    for i in 0..MAX_TIMERS {
        f.timer(3600, &i.to_string());
    }
    assert!(f.timers.answer(id, Answer::Snooze).is_err());
    let one = f.timers.list()[0].id;
    f.timers.cancel(one).unwrap();
    f.timers.answer(id, Answer::Snooze).unwrap();
    assert!(f.timers.list().iter().any(|t| t.snoozed));
}

#[tokio::test]
async fn dismissing_forgets_it() {
    let f = Fixture::new();
    f.timer(60, "tea");
    f.advance(MIN);
    let id = f.timers.ring_due()[0];
    f.timers.answer(id, Answer::Dismiss).unwrap();
    f.timers.answer(id, Answer::Snooze).unwrap();
    assert_eq!(f.part(), json!([]));
}

#[tokio::test]
async fn start_checks_what_it_is_given() {
    let f = Fixture::new();
    let bad = |s: Start| f.timers.start(s).unwrap_err().code;
    let invalid = strata_ipc::codes::INVALID_PARAMS;
    assert_eq!(bad(Start::default()), invalid);
    assert_eq!(
        bad(Start {
            seconds: Some(60),
            at: Some(T0 + MIN),
            ..Start::default()
        }),
        invalid
    );
    for seconds in [0, -5, MAX_SECONDS + 1] {
        assert_eq!(
            bad(Start {
                seconds: Some(seconds),
                ..Start::default()
            }),
            invalid
        );
    }
    for at in [T0, T0 - MIN, T0 + MAX_SECONDS * 1000 + 1] {
        assert_eq!(
            bad(Start {
                at: Some(at),
                ..Start::default()
            }),
            invalid
        );
    }
    assert!(f.timers.list().is_empty());

    // Labels: trimmed, control characters gone, bounded; blank is none.
    assert_eq!(f.timer(60, "  tea\n\ttime  ")["label"], json!("tea time"));
    assert_eq!(f.timer(60, "   ")["label"], Value::Null);
    let long = f.timer(60, &"x".repeat(200));
    assert_eq!(long["label"].as_str().unwrap().chars().count(), LABEL_MAX);
}

#[tokio::test]
async fn at_most_so_many_run() {
    let f = Fixture::new();
    for i in 0..MAX_TIMERS {
        f.timer(60, &i.to_string());
    }
    assert!(f
        .timers
        .start(Start {
            seconds: Some(60),
            ..Start::default()
        })
        .is_err());
}

#[tokio::test]
async fn it_looks_at_the_clock_at_least_once_a_minute() {
    let f = Fixture::new();
    assert_eq!(f.timers.next_wait(), None);
    f.timer(3600, "long");
    assert_eq!(
        f.timers.next_wait(),
        Some(Duration::from_millis(TICK_MS as u64))
    );
    f.timer(10, "short");
    assert_eq!(f.timers.next_wait(), Some(Duration::from_secs(10)));
    f.advance(MIN);
    assert_eq!(f.timers.next_wait(), Some(Duration::ZERO));
}

#[tokio::test(start_paused = true)]
async fn the_task_rings_on_its_own_and_on_waking() {
    let f = Fixture::new();
    f.timers.lock_known();
    tokio::spawn(f.timers.clone().run());
    f.timer(30, "tea");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(f.history().is_empty());

    // The wall clock jumps (a suspend, where tokio's clock stood still);
    // waking makes it look at once.
    f.advance(10 * MIN);
    f.timers.wake();
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(f.history().len(), 1);
    assert_eq!(f.part(), json!([]));
}

#[tokio::test(start_paused = true)]
async fn the_first_ring_waits_for_the_lock_state() {
    let mut f = Fixture::new();
    f.timer(60, "alarm");
    // Restarted, locked, after its time.
    f.advance(10 * MIN);
    f.restart();
    tokio::spawn(f.timers.clone().run());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        f.history().is_empty(),
        "rang before the lock state was known"
    );

    f.timers.lock_known();
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(f.history().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn without_a_lock_state_the_first_ring_waits_a_little() {
    let mut f = Fixture::new();
    f.timer(60, "tea");
    f.advance(10 * MIN);
    f.restart();
    tokio::spawn(f.timers.clone().run());
    tokio::time::sleep(LOCK_WAIT - Duration::from_millis(10)).await;
    assert!(f.history().is_empty());
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(f.history().len(), 1);
}

#[tokio::test]
async fn a_refused_ring_keeps_the_timer_and_tries_again() {
    let f = Fixture::new();
    f.timer(60, "tea");
    f.advance(MIN);
    f.ringer.refuse.store(true, Ordering::SeqCst);
    assert!(f.timers.ring_due().is_empty());
    assert_eq!(f.part().as_array().unwrap().len(), 1);
    assert_eq!(load(&f.store.conn()).unwrap().len(), 1);
    // Not again at once (the task would spin), but after a while.
    assert_eq!(
        f.timers.next_wait(),
        Some(Duration::from_millis(RETRY_MS as u64))
    );
    f.ringer.refuse.store(false, Ordering::SeqCst);
    assert!(f.timers.ring_due().is_empty());
    f.advance(RETRY_MS);
    assert_eq!(f.timers.ring_due().len(), 1);
    assert_eq!(f.part(), json!([]));
    assert!(load(&f.store.conn()).unwrap().is_empty());
    assert_eq!(f.history()[0].summary, "tea");
}

#[test]
fn spans_in_words() {
    assert_eq!(span(0), "0 s");
    assert_eq!(span(45_000), "45 s");
    assert_eq!(span(90_000), "1 min 30 s");
    assert_eq!(span(10 * MIN), "10 min");
    assert_eq!(span(90 * MIN), "1 h 30 min");
    assert_eq!(span(3 * 60 * MIN + 2 * MIN + 7_000), "3 h 2 min");
    assert_eq!(span(26 * 60 * MIN), "1 d 2 h");
}
