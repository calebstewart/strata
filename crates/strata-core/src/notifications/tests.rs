use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};

use super::*;
use crate::state::{Event, StateHub};
use crate::store::Store;

struct Fixture {
    router: Arc<Notifications>,
    hub: Arc<StateHub>,
    events: broadcast::Receiver<Event>,
    sink: Sink,
    outcomes: mpsc::UnboundedReceiver<(u32, Outcome)>,
}

impl Fixture {
    fn new() -> Self {
        Self::with_store(Store::open_in_memory().unwrap())
    }

    fn with_store(store: Store) -> Self {
        let hub = Arc::new(StateHub::new());
        hub.set(
            "projects",
            json!([
                {"id": 1, "name": "strata", "workspace": "strata", "path": "/src/strata"},
                {"id": 2, "name": "notes", "workspace": "notes", "path": "/src/notes"},
            ]),
        );
        let events = hub.events();
        let router = Notifications::new(store, hub.clone()).unwrap();
        let (sink, outcomes) = mpsc::unbounded_channel();
        Self {
            router,
            hub,
            events,
            sink,
            outcomes,
        }
    }

    fn focus_project(&self, id: Option<i64>) {
        self.hub
            .set("hyprland", json!({"connected": true, "activeProject": id}));
    }

    fn notify(&self, n: Incoming) -> u32 {
        self.router.notify(n, Some(self.sink.clone())).unwrap()
    }

    fn part(&self) -> Value {
        self.hub.snapshot().parts["notifications"].clone()
    }

    fn event(&mut self) -> Option<(String, Value)> {
        self.events.try_recv().ok().map(|e| (e.method, e.params))
    }

    fn outcome(&mut self) -> Option<(u32, Outcome)> {
        self.outcomes.try_recv().ok()
    }
}

fn app(summary: &str, urgency: Urgency) -> Incoming {
    Incoming {
        app: "test".into(),
        summary: summary.into(),
        urgency,
        ..Incoming::default()
    }
}

/// The ids in the history the part publishes, newest first.
fn history_ids(part: &Value) -> Vec<u32> {
    part["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].as_u64().unwrap() as u32)
        .collect()
}

fn with_actions(mut n: Incoming, keys: &[&str]) -> Incoming {
    n.actions = keys
        .iter()
        .map(|k| Action {
            key: (*k).into(),
            label: k.to_uppercase(),
        })
        .collect();
    n
}

#[test]
fn agents_send_as_their_project() {
    let n = Incoming::agent(Some("1".into()), Some("strata"), "needs you", "");
    assert_eq!(n.app, "strata agents");
    assert_eq!(n.project.as_deref(), Some("1"));
    assert_eq!(Incoming::agent(None, None, "x", "").app, "Agents");
    assert_eq!(Incoming::agent(None, Some("  "), "x", "").app, "Agents");
    // In a project whose name is not known: not one of the agents in no
    // project.
    assert_eq!(
        Incoming::agent(Some("7".into()), None, "x", "").app,
        "project 7 agents"
    );
}

#[test]
fn routing_rules() {
    let normal = app("n", Urgency::Normal);
    let low = app("l", Urgency::Low);
    let critical = app("c", Urgency::Critical);
    let here = Incoming::agent(Some("1".into()), Some("strata"), "needs you", "");
    let elsewhere = Incoming::agent(Some("2".into()), Some("notes"), "needs you", "");
    let nowhere = Incoming::agent(None, None, "needs you", "");

    let free = Context {
        current: Some("1"),
        ..Context::default()
    };
    let focus = Context {
        focus_mode: true,
        ..free
    };
    let locked = Context {
        locked: true,
        ..free
    };
    let toast = |ms| Route::Toast { timeout_ms: ms };
    let history = |unread| Route::History { unread };

    assert_eq!(route(&normal, &free), toast(Some(TOAST_MS)));
    assert_eq!(route(&low, &free), history(false));
    assert_eq!(route(&critical, &free), toast(None));
    assert_eq!(route(&elsewhere, &free), toast(Some(TOAST_MS)));

    assert_eq!(route(&normal, &focus), history(true));
    assert_eq!(route(&critical, &focus), toast(None));
    assert_eq!(route(&here, &focus), toast(Some(TOAST_MS)));
    assert_eq!(route(&elsewhere, &focus), history(true));
    assert_eq!(route(&nowhere, &focus), history(true));

    assert_eq!(route(&critical, &locked), history(true));
    assert_eq!(route(&here, &locked), history(true));
    assert_eq!(route(&low, &locked), history(false));

    // Sharing hides every toast, critical and agent ones included, and
    // composes with focus mode and the lock.
    let shared = Context {
        sharing: true,
        ..free
    };
    for ctx in [
        shared,
        Context {
            focus_mode: true,
            ..shared
        },
        Context {
            locked: true,
            ..shared
        },
    ] {
        assert_eq!(route(&normal, &ctx), history(true));
        assert_eq!(route(&critical, &ctx), history(true));
        assert_eq!(route(&here, &ctx), history(true));
        assert_eq!(route(&elsewhere, &ctx), history(true));
        assert_eq!(route(&low, &ctx), history(false));
    }

    let mut timed = normal.clone();
    timed.timeout = Timeout::Ms(10_000);
    assert_eq!(route(&timed, &free), toast(Some(10_000)));
    timed.timeout = Timeout::Never;
    assert_eq!(route(&timed, &free), toast(None));
}

#[tokio::test]
async fn oversized_fields_are_cut_down() {
    let mut f = Fixture::new();
    let mut n = with_actions(
        app(&"s".repeat(SUMMARY_MAX + 10), Urgency::Normal),
        &["a"; 40],
    );
    n.app = "a".repeat(APP_MAX * 4);
    // A multi-byte character across the limit is dropped whole.
    n.body = format!("{}\u{e9}{}", "b".repeat(BODY_MAX - 1), "b".repeat(1000));
    n.actions[0].label = "l".repeat(FIELD_MAX * 2);
    f.notify(n);

    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["app"].as_str().unwrap().len(), APP_MAX);
    assert_eq!(toast["summary"].as_str().unwrap().len(), SUMMARY_MAX);
    assert_eq!(toast["body"].as_str().unwrap().len(), BODY_MAX - 1);
    assert_eq!(toast["actions"].as_array().unwrap().len(), ACTIONS_MAX);
    assert_eq!(
        toast["actions"][0]["label"].as_str().unwrap().len(),
        FIELD_MAX
    );
    let row = &f.part()["history"][0];
    assert_eq!(row["body"].as_str().unwrap().len(), BODY_MAX - 1);
}

#[tokio::test(start_paused = true)]
async fn the_timer_of_a_hidden_toast_is_stopped() {
    let f = Fixture::new();
    let mut n = app("long", Urgency::Normal);
    n.timeout = Timeout::Ms(u32::MAX);
    let id = f.notify(n);
    let timer = f.router.lock().toasts[&id].timer.clone().unwrap();
    assert!(!timer.is_finished());
    f.router.dismiss(id).unwrap();
    tokio::task::yield_now().await;
    assert!(timer.is_finished());
}

#[tokio::test(start_paused = true)]
async fn normal_toasts_expire_into_unread_history() {
    let mut f = Fixture::new();
    let id = f.notify(with_actions(app("hello", Urgency::Normal), &["default"]));

    let (method, params) = f.event().unwrap();
    assert_eq!(method, "notifications.toast");
    assert_eq!(params["id"], json!(id));
    assert_eq!(params["summary"], json!("hello"));
    assert_eq!(params["timeoutMs"], json!(TOAST_MS));
    assert_eq!(params["transient"], json!(false));
    assert_eq!(
        params["actions"],
        json!([{"key": "default", "label": "DEFAULT"}])
    );
    assert_eq!(f.part()["unread"], json!(1));

    tokio::time::sleep(Duration::from_millis(u64::from(TOAST_MS) + 10)).await;
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );
    // The toast went, the notification did not: still unread, still open,
    // and the sender was not told it closed.
    let part = f.part();
    assert_eq!(part["unread"], json!(1));
    assert_eq!(part["history"][0]["open"], json!(true));
    assert_eq!(part["history"][0]["read"], json!(false));
    assert!(f.outcome().is_none());

    // Clicking it in the history afterwards still reaches the app, and
    // takes it out of the history: it has been dealt with.
    f.router.invoke(id, "default").unwrap();
    assert_eq!(f.outcome(), Some((id, Outcome::Action("default".into()))));
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Dismissed)))
    );
    assert_eq!(f.part()["unread"], json!(0));
    assert_eq!(f.part()["history"], json!([]));
}

#[tokio::test]
async fn low_urgency_is_history_only() {
    let mut f = Fixture::new();
    f.notify(app("quiet", Urgency::Low));
    assert!(f.event().is_none());
    let part = f.part();
    assert_eq!(part["unread"], json!(0));
    assert_eq!(part["history"][0]["summary"], json!("quiet"));
    assert_eq!(part["history"][0]["urgency"], json!("low"));
    assert_eq!(part["history"][0]["read"], json!(true));
}

#[tokio::test(start_paused = true)]
async fn critical_toasts_stay_until_dismissed() {
    let mut f = Fixture::new();
    let id = f.notify(app("battery", Urgency::Critical));
    let (_, params) = f.event().unwrap();
    assert_eq!(params["timeoutMs"], Value::Null);
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(f.event().is_none());

    f.router.dismiss(id).unwrap();
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Dismissed)))
    );
    assert_eq!(f.part()["unread"], json!(0));
    assert_eq!(
        f.router.dismiss(9999).unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );
}

#[tokio::test]
async fn dismissing_drops_the_history_entry() {
    let mut f = Fixture::new();
    let kept = f.notify(app("kept", Urgency::Low));
    let id = f.notify(app("gone", Urgency::Critical));
    while f.event().is_some() {}

    f.router.dismiss(id).unwrap();
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Dismissed)))
    );
    assert_eq!(history_ids(&f.part()), [kept]);
    assert_eq!(f.part()["unread"], json!(0));

    f.router.dismiss(kept).unwrap();
    assert_eq!(f.part()["history"], json!([]));
    assert_eq!(
        f.router.dismiss(kept).unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );
}

fn on(project: &str) -> FocusChange {
    FocusChange {
        project: project.into(),
        enabled: true,
        until: None,
    }
}

#[tokio::test]
async fn focus_mode_is_per_project() {
    let mut f = Fixture::new();
    // No project focused: nothing to toggle.
    assert_eq!(
        f.router.set_focus(None, None, None).unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );

    f.focus_project(Some(1));
    assert_eq!(f.router.set_focus(None, None, None).unwrap(), on("1"));
    assert_eq!(f.part()["focus"], json!(["1"]));

    f.notify(app("mail", Urgency::Normal));
    assert!(f.event().is_none(), "normal toasts go to history");
    assert_eq!(f.part()["unread"], json!(1));

    f.notify(app("disk full", Urgency::Critical));
    assert_eq!(f.event().unwrap().0, "notifications.toast");

    f.notify(Incoming::agent(
        Some("1".into()),
        Some("strata"),
        "approve?",
        "",
    ));
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["source"], json!("agent"));
    assert_eq!(toast["projectName"], json!("strata"));
    f.notify(Incoming::agent(
        Some("2".into()),
        Some("notes"),
        "approve?",
        "",
    ));
    assert!(
        f.event().is_none(),
        "other projects' agents do not interrupt"
    );

    // Another project, not in focus mode, gets toasts again.
    f.focus_project(Some(2));
    f.notify(app("mail", Urgency::Normal));
    assert_eq!(f.event().unwrap().0, "notifications.toast");

    // By key, explicit, and toggled back off.
    assert_eq!(
        f.router.set_focus(Some("notes"), Some(true), None).unwrap(),
        on("2")
    );
    assert_eq!(f.part()["focus"], json!(["1", "2"]));
    assert_eq!(
        f.router.set_focus(Some("/src/strata"), None, None).unwrap(),
        FocusChange {
            project: "1".into(),
            enabled: false,
            until: None
        }
    );
    assert_eq!(
        f.router
            .set_focus(Some("nope"), None, None)
            .unwrap_err()
            .code,
        strata_ipc::codes::NOT_FOUND
    );
}

#[tokio::test]
async fn focus_mode_survives_a_restart() {
    let store = Store::open_in_memory().unwrap();
    let f = Fixture::with_store(store.clone());
    f.router.set_focus(Some("2"), Some(true), None).unwrap();
    let id = f.notify(app("one", Urgency::Normal));
    drop(f);

    let f = Fixture::with_store(store);
    assert_eq!(f.part()["focus"], json!(["2"]));
    // Ids continue after the history's, never reusing one.
    assert!(f.notify(app("two", Urgency::Normal)) > id);
    // The old notification is history, no longer open.
    assert_eq!(f.part()["history"][1]["open"], json!(false));
}

/// A wall clock the test moves (unix ms).
fn fake_clock(f: &Fixture, start: i64) -> Arc<std::sync::atomic::AtomicI64> {
    let now = Arc::new(std::sync::atomic::AtomicI64::new(start));
    let read = now.clone();
    f.router.set_clock(Arc::new(move || {
        read.load(std::sync::atomic::Ordering::SeqCst)
    }));
    now
}

/// Lets spawned tasks run, with tokio's clock moved on by `ms`.
async fn run_for(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn timed_focus_ends_on_its_own() {
    let mut f = Fixture::new();
    let now = fake_clock(&f, 1_000_000);
    f.focus_project(Some(1));
    let change = f.router.set_focus(None, None, Some(60)).unwrap();
    let until = 1_000_000 + 60 * 60_000;
    assert_eq!(
        change,
        FocusChange {
            project: "1".into(),
            enabled: true,
            until: Some(until)
        }
    );
    assert_eq!(f.part()["focus"], json!(["1"]));
    assert_eq!(f.part()["focusUntil"], json!({"1": until}));
    f.notify(app("mail", Urgency::Normal));
    assert!(f.event().is_none(), "focus mode holds it back");

    // tokio's clock moves an hour but the wall clock does not (a suspend
    // the other way round): still on.
    run_for(61 * 60_000).await;
    assert_eq!(f.part()["focus"], json!(["1"]));

    // The wall clock reaches the end: off within a minute.
    now.store(until, std::sync::atomic::Ordering::SeqCst);
    run_for(60_000).await;
    assert_eq!(f.part()["focus"], json!([]));
    assert_eq!(f.part()["focusUntil"], json!({}));
    f.notify(app("mail", Urgency::Normal));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
}

#[tokio::test(start_paused = true)]
async fn focus_timers_restart_and_clear() {
    let f = Fixture::new();
    let now = fake_clock(&f, 0);
    f.focus_project(Some(1));
    f.router.set_focus(None, None, Some(30)).unwrap();
    // Again: the clock starts again from now.
    now.store(20 * 60_000, std::sync::atomic::Ordering::SeqCst);
    let change = f.router.set_focus(None, Some(true), Some(30)).unwrap();
    assert_eq!(change.until, Some(50 * 60_000));
    // Turned on without minutes: the timer is gone, on until turned off.
    let change = f.router.set_focus(None, Some(true), None).unwrap();
    assert_eq!(change, on("1"));
    now.store(i64::MAX / 2, std::sync::atomic::Ordering::SeqCst);
    run_for(120_000).await;
    assert_eq!(f.part()["focus"], json!(["1"]));
    // Timed, then toggled: off, and no timer left to turn it off again.
    f.router.set_focus(None, None, Some(5)).unwrap();
    assert!(!f.router.set_focus(None, None, None).unwrap().enabled);
    // Bad minutes.
    for (enabled, minutes) in [
        (Some(false), Some(5)),
        (None, Some(0)),
        (None, Some(FOCUS_MAX_MINUTES + 1)),
    ] {
        assert_eq!(
            f.router.set_focus(None, enabled, minutes).unwrap_err().code,
            strata_ipc::codes::INVALID_PARAMS
        );
    }
}

#[tokio::test]
async fn a_timed_focus_that_ran_out_while_down_is_off() {
    let store = Store::open_in_memory().unwrap();
    {
        let conn = store.conn();
        store::set_focus(&conn, "1", Some(Some(1))).unwrap();
        store::set_focus(&conn, "2", Some(Some(i64::MAX))).unwrap();
    }
    let f = Fixture::with_store(store.clone());
    assert_eq!(f.part()["focus"], json!(["2"]));
    assert_eq!(f.part()["focusUntil"], json!({"2": i64::MAX}));
    assert_eq!(
        store::focus(&store.conn()).unwrap(),
        [("2".to_owned(), Some(i64::MAX))]
    );
}

#[test]
fn app_rules_route() {
    let ctx = |rule| Context {
        rule,
        ..Context::default()
    };
    let mute = ctx(Some(Rule::Mute));
    let quiet = ctx(Some(Rule::NoToasts));
    for urgency in [Urgency::Low, Urgency::Normal, Urgency::Critical] {
        assert_eq!(
            route(&app("x", urgency), &mute),
            Route::History { unread: false }
        );
        assert_eq!(
            route(&app("x", urgency), &quiet),
            Route::History {
                unread: urgency != Urgency::Low
            }
        );
    }
    // Muted while locked or shared: still read, so the lock's count
    // leaves it out.
    let locked = Context {
        locked: true,
        sharing: true,
        rule: Some(Rule::Mute),
        ..Context::default()
    };
    assert_eq!(
        route(&app("x", Urgency::Normal), &locked),
        Route::History { unread: false }
    );
    // Agents and strata's own notices follow no app rule.
    let agent = Incoming::agent(None, None, "needs you", "");
    assert!(matches!(route(&agent, &mute), Route::Toast { .. }));
    let system = Incoming {
        source: Source::System,
        ..app("battery", Urgency::Critical)
    };
    assert_eq!(route(&system, &mute), Route::Toast { timeout_ms: None });
}

#[tokio::test]
async fn app_rules_from_the_centre_and_the_config() {
    let store = Store::open_in_memory().unwrap();
    let mut f = Fixture::with_store(store.clone());
    f.router.set_config_rules(
        &["Spotify".into(), " ".into()],
        &["Steam".into(), "spotify".into()],
        &[],
    );
    f.router.set_rule("Slack", Some(Rule::NoToasts)).unwrap();
    assert_eq!(
        f.part()["rules"],
        json!([
            {"app": "Spotify", "rule": "mute", "config": true},
            {"app": "Steam", "rule": "noToasts", "config": true},
            {"app": "Slack", "rule": "noToasts", "config": false},
        ])
    );
    // The config's cannot be changed, whatever the case.
    let err = f.router.set_rule("SPOTIFY", None).unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    assert!(
        err.message.contains("programs.strata.notifications.mute"),
        "{}",
        err.message
    );
    assert_eq!(
        f.router.set_rule("", Some(Rule::Mute)).unwrap_err().code,
        strata_ipc::codes::INVALID_PARAMS
    );

    let sent = |f: &Fixture, name: &str, urgency| {
        f.notify(Incoming {
            app: name.into(),
            ..app("hi", urgency)
        })
    };
    // Muted, matched by any case: history, read.
    let before = f.part()["unread"].clone();
    sent(&f, "spotify", Urgency::Critical);
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], before);
    assert_eq!(f.part()["history"][0]["app"], json!("spotify"));
    // No toasts: history, unread.
    sent(&f, "slack", Urgency::Normal);
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], json!(before.as_u64().unwrap() + 1));
    // Cleared: toasts again.
    f.router.set_rule("SLACK", None).unwrap();
    sent(&f, "Slack", Urgency::Normal);
    assert_eq!(f.event().unwrap().0, "notifications.toast");

    // A stored rule survives a restart; the config's come from the config.
    f.router.set_rule("Firefox", Some(Rule::Mute)).unwrap();
    drop(f);
    let f = Fixture::with_store(store);
    assert_eq!(
        f.part()["rules"],
        json!([{"app": "Firefox", "rule": "mute", "config": false}])
    );
}

#[tokio::test]
async fn locking_hides_toasts_and_suppresses_new_ones() {
    let mut f = Fixture::new();
    let id = f.notify(app("before", Urgency::Critical));
    f.event();
    f.router.set_locked(true);
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );
    assert_eq!(f.part()["locked"], json!(true));

    f.notify(app("during", Urgency::Critical));
    f.notify(app("during", Urgency::Normal));
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], json!(3));

    f.router.set_locked(false);
    f.notify(app("after", Urgency::Normal));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
}

#[tokio::test]
async fn sharing_hides_toasts_and_sends_new_ones_to_the_history() {
    let mut f = Fixture::new();
    let critical = f.notify(app("before", Urgency::Critical));
    let agent = f.notify(Incoming::agent(None, None, "needs you", ""));
    let mut volume = app("volume", Urgency::Normal);
    volume.transient = true;
    let transient = f.notify(volume);
    while f.event().is_some() {}

    assert!(f.router.screencast(Screencast::Started));
    let mut closed: Vec<u32> = std::iter::from_fn(|| f.event())
        .map(|(method, params)| {
            assert_eq!(method, "notifications.closed");
            params["id"].as_u64().unwrap() as u32
        })
        .collect();
    closed.sort();
    assert_eq!(closed, vec![critical, agent, transient]);
    assert_eq!(f.part()["toasts"], json!([]));
    assert_eq!(f.part()["sharing"], json!(true));
    // Hidden, still open and unread; the transient one was only a toast.
    assert!(f.router.is_open(critical) && f.router.is_open(agent));
    assert!(!f.router.is_open(transient));
    assert_eq!(f.part()["unread"], json!(2));

    // Nothing toasts while shared, and everything reaches the history.
    f.notify(app("during", Urgency::Critical));
    f.notify(app("during", Urgency::Normal));
    f.notify(Incoming::agent(None, None, "during", ""));
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], json!(5));

    // A second share on top changes nothing, and the screen stays shared
    // until both have stopped.
    assert!(f.router.screencast(Screencast::Started));
    assert!(f.event().is_none());
    assert!(f.router.screencast(Screencast::Stopped));
    f.notify(app("still", Urgency::Critical));
    assert!(f.event().is_none());

    assert!(!f.router.screencast(Screencast::Stopped));
    assert_eq!(f.part()["sharing"], json!(false));
    // Nothing is replayed, and new toasts show again.
    assert!(f.event().is_none());
    f.notify(app("after", Urgency::Normal));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
}

#[tokio::test]
async fn ending_every_share_recovers_from_a_lost_stop() {
    let mut f = Fixture::new();
    f.router.screencast(Screencast::Started);
    f.router.screencast(Screencast::Started);
    // One stop never came.
    f.router.screencast(Screencast::Stopped);
    assert_eq!(f.part()["sharing"], json!(true));
    assert!(!f.router.screencast(Screencast::AllEnded));
    assert_eq!(f.part()["sharing"], json!(false));
    f.notify(app("x", Urgency::Normal));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
    // A stray stop afterwards does not go below zero.
    assert!(!f.router.screencast(Screencast::Stopped));
    assert!(f.router.screencast(Screencast::Started));
}

#[tokio::test]
async fn sharing_and_the_lock_are_separate_rules() {
    let mut f = Fixture::new();
    f.router.screencast(Screencast::Started);
    f.router.set_locked(true);
    f.router.set_locked(false);
    // Unlocking does not undo sharing.
    f.notify(app("x", Urgency::Critical));
    assert!(f.event().is_none());
    // Nor stopping sharing the lock.
    f.router.set_locked(true);
    f.router.screencast(Screencast::Stopped);
    f.notify(app("y", Urgency::Critical));
    assert!(f.event().is_none());
    f.router.set_locked(false);
    f.notify(app("z", Urgency::Critical));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
}

#[tokio::test]
async fn replacing_keeps_the_id_and_updates_the_toast() {
    let mut f = Fixture::new();
    let id = f.notify(app("10%", Urgency::Normal));
    f.event();
    let mut next = app("50%", Urgency::Normal);
    next.replaces = Some(id);
    assert_eq!(f.notify(next), id);
    let (method, params) = f.event().unwrap();
    assert_eq!(
        (method.as_str(), params["summary"].clone()),
        ("notifications.toast", json!("50%"))
    );
    let history = f.part()["history"].clone();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["summary"], json!("50%"));
    // Replacement is not a close.
    assert!(f.outcome().is_none());

    // An unknown id to replace is a new notification.
    let mut stray = app("x", Urgency::Normal);
    stray.replaces = Some(4242);
    assert_ne!(f.notify(stray), 4242);
}

#[tokio::test(start_paused = true)]
async fn transient_notifications_skip_the_history() {
    let mut f = Fixture::new();
    let mut n = app("volume", Urgency::Normal);
    n.transient = true;
    let id = f.notify(n);
    let (method, params) = f.event().unwrap();
    assert_eq!(method, "notifications.toast");
    // So a UI that shows the history instead (the notification centre)
    // knows this one is nowhere else.
    assert_eq!(params["transient"], json!(true));
    assert_eq!(f.part()["history"], json!([]));
    tokio::time::sleep(Duration::from_millis(u64::from(TOAST_MS) + 10)).await;
    assert_eq!(f.event().unwrap().0, "notifications.closed");
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Expired)))
    );

    // With nowhere to show it, it closes at once.
    let mut n = app("volume", Urgency::Low);
    n.transient = true;
    let id = f.notify(n);
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Expired)))
    );
}

#[tokio::test]
async fn actions_replies_and_withdrawal() {
    let mut f = Fixture::new();
    let id = f.notify(with_actions(app("call", Urgency::Normal), &["accept"]));
    assert_eq!(
        f.router.invoke(id, "nope").unwrap_err().code,
        strata_ipc::codes::INVALID_PARAMS
    );

    // Resident notifications stay open after an action.
    let mut resident = with_actions(app("player", Urgency::Normal), &["pause"]);
    resident.resident = true;
    let rid = f.notify(resident);
    f.router.invoke(rid, "pause").unwrap();
    assert_eq!(f.outcome(), Some((rid, Outcome::Action("pause".into()))));
    assert!(f.outcome().is_none());

    let mut chat = app("Ann", Urgency::Normal);
    chat.reply = Some(Reply {
        placeholder: "Reply".into(),
        label: "Send".into(),
    });
    let cid = f.notify(chat);
    assert_eq!(
        f.router.reply(id, "hi").unwrap_err().code,
        strata_ipc::codes::INVALID_PARAMS
    );
    f.router.reply(cid, "hi").unwrap();
    assert_eq!(f.outcome(), Some((cid, Outcome::Replied("hi".into()))));
    assert_eq!(
        f.outcome(),
        Some((cid, Outcome::Closed(CloseReason::Dismissed)))
    );
    assert!(!history_ids(&f.part()).contains(&cid));

    // The sender closing it: it no longer applies, so it leaves the history.
    f.router.withdraw(id);
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Closed)))
    );
    assert_eq!(
        f.router.invoke(id, "accept").unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );
    // Only the resident one is left, open and read.
    assert_eq!(history_ids(&f.part()), [rid]);
    assert_eq!(f.part()["unread"], json!(0));
    let open: Vec<Value> = f.part()["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["open"] == json!(true))
        .map(|h| h["id"].clone())
        .collect();
    assert_eq!(open, [json!(rid)]);

    f.router.clear(Clear::All).unwrap();
    assert_eq!(
        f.outcome(),
        Some((rid, Outcome::Closed(CloseReason::Dismissed)))
    );
    assert_eq!(f.part()["history"], json!([]));
    while f.event().is_some() {}
}

#[tokio::test]
async fn mark_read_clears_the_unread_count() {
    let f = Fixture::new();
    let first = f.notify(app("a", Urgency::Normal));
    f.notify(app("b", Urgency::Normal));
    assert_eq!(f.router.mark_read(Some(first)).unwrap(), 1);
    assert_eq!(f.part()["unread"], json!(1));
    assert_eq!(f.router.mark_read(None).unwrap(), 1);
    assert_eq!(f.part()["unread"], json!(0));
    assert_eq!(f.router.list(10).unwrap().len(), 2);
}

#[tokio::test]
async fn mark_read_until_leaves_newer_ones_unread() {
    let f = Fixture::new();
    let seen = f.notify(app("seen", Urgency::Normal));
    let until = f.part()["history"][0]["time"].as_i64().unwrap();
    // Times are wall-clock milliseconds: make sure the next one is later.
    std::thread::sleep(Duration::from_millis(5));
    f.notify(app("later", Urgency::Normal));
    assert_eq!(f.router.mark_read_until(until).unwrap(), 1);
    assert_eq!(f.part()["unread"], json!(1));
    // A replacement is re-dated, so it counts as unseen again.
    std::thread::sleep(Duration::from_millis(5));
    let mut n = app("seen, updated", Urgency::Normal);
    n.replaces = Some(seen);
    f.notify(n);
    assert_eq!(f.part()["unread"], json!(2));
    assert_eq!(f.router.mark_read_until(until).unwrap(), 0);
}

#[tokio::test]
async fn the_oldest_open_notifications_are_closed_past_the_limit() {
    let mut f = Fixture::new();
    let first = f.notify(app("0", Urgency::Low));
    for i in 0..OPEN_MAX {
        f.notify(app(&i.to_string(), Urgency::Low));
    }
    assert_eq!(
        f.outcome(),
        Some((first, Outcome::Closed(CloseReason::Expired)))
    );
    assert!(f.outcome().is_none());

    // Closed, but not dealt with: it stays in the history (past the part's
    // newest 50, so listed). Its sender can no longer take it out (nor can a
    // stray CloseNotification); the user can.
    let listed = |f: &Fixture| {
        f.router
            .list(usize::MAX)
            .unwrap()
            .iter()
            .any(|h| h["id"] == json!(first))
    };
    assert!(listed(&f));
    f.router.withdraw(first);
    assert!(listed(&f));
    f.router.dismiss(first).unwrap();
    assert!(!listed(&f));
}

/// A private dbus-daemon with a config of its own (so it does not depend on
/// a system session.conf), or None where there is no dbus-daemon: the test
/// is then skipped. The nix package build provides one. Locally:
/// `nix shell nixpkgs#dbus -c cargo test`.
pub(crate) async fn private_bus() -> Option<(tempfile::TempDir, tokio::process::Child, String)> {
    use tokio::io::AsyncBufReadExt;
    let dir = tempfile::tempdir().ok()?;
    let config = dir.path().join("bus.conf");
    std::fs::write(
        &config,
        format!(
            r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}/bus</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
            dir.path().display()
        ),
    )
    .ok()?;
    let mut child = tokio::process::Command::new("dbus-daemon")
        .arg(format!("--config-file={}", config.display()))
        .args(["--nofork", "--print-address=1"])
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let mut line = String::new();
    tokio::io::BufReader::new(stdout)
        .read_line(&mut line)
        .await
        .ok()?;
    let address = line.trim().to_owned();
    // An empty line means it started but could not listen: a real failure.
    assert!(!address.is_empty(), "dbus-daemon printed no address");
    Some((dir, child, address))
}

pub(crate) async fn connect(address: &str) -> zbus::Connection {
    zbus::connection::Builder::address(address)
        .unwrap()
        .build()
        .await
        .unwrap()
}

#[tokio::test]
async fn a_taken_name_is_left_alone() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let other = connect(&address).await;
    // The other owner allows replacement, so only a request without
    // ReplaceExisting leaves it in place: this fails if strata asks to replace.
    other
        .request_name_with_flags(
            dbus::NAME,
            zbus::fdo::RequestNameFlags::AllowReplacement | zbus::fdo::RequestNameFlags::DoNotQueue,
        )
        .await
        .unwrap();

    let f = Fixture::new();
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    let status = dbus::start(builder, f.router.clone(), None, None).await;
    assert_eq!(status, ServerStatus::Taken);
    assert_eq!(f.part()["server"], json!("taken"));

    // Not queued either: when the other daemon lets go, nobody owns it.
    other.release_name(dbus::NAME).await.unwrap();
    let probe = connect(&address).await;
    let dbus = zbus::fdo::DBusProxy::new(&probe).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!dbus
        .name_has_owner(dbus::NAME.try_into().unwrap())
        .await
        .unwrap());
}

#[tokio::test]
async fn serves_the_freedesktop_interface() {
    use futures_util::StreamExt;

    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let f = Fixture::new();
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    let tokens: super::activation::Tokens = Arc::new(|app_id| {
        Box::pin(async move {
            assert_eq!(app_id, None);
            Some("token".to_owned())
        })
    });
    assert_eq!(
        dbus::start(builder, f.router.clone(), None, Some(tokens)).await,
        ServerStatus::Owned
    );

    let client = connect(&address).await;
    let proxy = zbus::Proxy::new(&client, dbus::NAME, dbus::PATH, dbus::NAME)
        .await
        .unwrap();
    let caps: Vec<String> = proxy.call("GetCapabilities", &()).await.unwrap();
    for cap in ["actions", "body-markup", "body-hyperlinks"] {
        assert!(caps.contains(&cap.to_owned()), "{caps:?}");
    }
    // Images are not advertised: strata shows them as icons, not in bodies.
    assert!(!caps.contains(&"body-images".to_owned()), "{caps:?}");
    let info: (String, String, String, String) =
        proxy.call("GetServerInformation", &()).await.unwrap();
    assert_eq!((info.0.as_str(), info.3.as_str()), ("strata", "1.3"));

    let mut actions = proxy.receive_signal("ActionInvoked").await.unwrap();
    // Every signal, in the order sent: the token comes before the action.
    let mut all = proxy.receive_all_signals().await.unwrap();
    let mut closed = proxy.receive_signal("NotificationClosed").await.unwrap();

    let mut hints = std::collections::HashMap::new();
    hints.insert("urgency", zbus::zvariant::Value::U8(2));
    let id: u32 = proxy
        .call(
            "Notify",
            &(
                "test",
                0u32,
                "",
                "Build failed",
                "exit 1",
                vec!["default", "Open"],
                hints,
                -1i32,
            ),
        )
        .await
        .unwrap();
    assert!(id > 0);
    let entry = &f.part()["history"][0];
    assert_eq!(entry["summary"], json!("Build failed"));
    assert_eq!(entry["urgency"], json!("critical"));

    f.router.invoke(id, "default").unwrap();
    let signal = tokio::time::timeout(Duration::from_secs(5), actions.next())
        .await
        .unwrap()
        .unwrap();
    let (sid, key): (u32, String) = signal.body().deserialize().unwrap();
    assert_eq!((sid, key.as_str()), (id, "default"));
    let first = all.next().await.unwrap();
    assert_eq!(first.header().member().unwrap().as_str(), "ActivationToken");
    let (sid, token): (u32, String) = first.body().deserialize().unwrap();
    assert_eq!((sid, token.as_str()), (id, "token"));
    let second = all.next().await.unwrap();
    assert_eq!(second.header().member().unwrap().as_str(), "ActionInvoked");
    let signal = tokio::time::timeout(Duration::from_secs(5), closed.next())
        .await
        .unwrap()
        .unwrap();
    let (sid, reason): (u32, u32) = signal.body().deserialize().unwrap();
    assert_eq!((sid, reason), (id, 2));

    // CloseNotification from the sender: signalled with reason 3.
    let id: u32 = proxy
        .call(
            "Notify",
            &(
                "test",
                0u32,
                "",
                "s",
                "",
                Vec::<&str>::new(),
                std::collections::HashMap::<&str, zbus::zvariant::Value>::new(),
                -1i32,
            ),
        )
        .await
        .unwrap();
    let () = proxy.call("CloseNotification", &(id,)).await.unwrap();
    let signal = tokio::time::timeout(Duration::from_secs(5), closed.next())
        .await
        .unwrap()
        .unwrap();
    let (sid, reason): (u32, u32) = signal.body().deserialize().unwrap();
    assert_eq!((sid, reason), (id, 3));
}

#[tokio::test]
async fn agent_groups_are_named_after_their_project_as_it_is_now() {
    let f = Fixture::new();
    tokio::spawn(f.router.clone().follow_projects());
    f.notify(Incoming::agent(
        Some("2".into()),
        Some("old name"),
        "hi",
        "",
    ));
    f.notify(Incoming::agent(None, None, "hi", ""));
    let part = f.part();
    let (nowhere, notes) = (&part["history"][0], &part["history"][1]);
    assert_eq!(notes["app"], json!("old name agents"));
    assert_eq!(notes["group"], json!("agent:2"));
    assert_eq!(notes["groupName"], json!("notes"));
    assert_eq!(nowhere["group"], json!("agent:"));
    assert_eq!(nowhere["groupName"], json!("Agents"));
    let apps = &part["apps"];
    assert_eq!(apps[1]["group"], json!("agent:2"));
    assert_eq!(apps[1]["groupName"], json!("notes"));

    // A project since deleted: the name it was sent with; sent before its
    // name was known, its id, never "Agents" (the agents in no project).
    f.notify(Incoming::agent(Some("9".into()), Some("gone"), "hi", ""));
    assert_eq!(f.part()["history"][0]["groupName"], json!("gone"));
    f.notify(Incoming::agent(Some("8".into()), None, "hi", ""));
    assert_eq!(f.part()["history"][0]["groupName"], json!("project 8"));

    assert_eq!(f.router.clear(Clear::App("Agents")).unwrap(), 1);
    assert_eq!(f.router.clear(Clear::Group("agent:2")).unwrap(), 1);
    assert_eq!(f.part()["count"], json!(2));
}

#[tokio::test]
async fn project_names_follow_the_projects_part() {
    let f = Fixture::new();
    tokio::spawn(f.router.clone().follow_projects());
    f.notify(Incoming::agent(Some("2".into()), Some("notes"), "hi", ""));
    assert_eq!(f.part()["history"][0]["projectName"], json!("notes"));

    f.hub.set(
        "projects",
        json!([{"id": 2, "name": "renamed", "workspace": "notes"}]),
    );
    for _ in 0..100 {
        if f.part()["history"][0]["projectName"] == json!("renamed") {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the history did not follow the projects part");
}

#[test]
fn unlock_summaries() {
    assert_eq!(unlock_summary(0, 0), None);
    assert_eq!(unlock_summary(1, 0).as_deref(), Some("1 notification"));
    assert_eq!(unlock_summary(0, 2).as_deref(), Some("2 agents waiting"));
    assert_eq!(
        unlock_summary(3, 1).as_deref(),
        Some("3 notifications, 1 agent waiting")
    );
}

#[tokio::test]
async fn unlocking_shows_one_summary_toast() {
    let mut f = Fixture::new();
    // Unread from before the lock is not news on unlock.
    f.notify(app("before", Urgency::Normal));
    f.router.set_locked(true);
    while f.event().is_some() {}

    let read_later = f.notify(app("seen elsewhere", Urgency::Normal));
    f.notify(app("one", Urgency::Normal));
    f.notify(app("two", Urgency::Critical));
    f.notify(app("quiet", Urgency::Low));
    let mut agent = Incoming::agent(None, None, "waiting", "");
    agent.urgency = Urgency::Normal;
    f.notify(agent);
    f.hub.set(
        "agents",
        json!([{"state": "needs_permission"}, {"state": "running"}]),
    );
    f.router.mark_read(Some(read_later)).unwrap();
    assert!(f.event().is_none());

    f.router.set_locked(false);
    let (method, toast) = f.event().expect("a summary toast");
    assert_eq!(method, "notifications.toast");
    assert_eq!(toast["summary"], "2 notifications, 1 agent waiting");
    assert_eq!(toast["source"], "system");
    // Exactly one toast, and it is not added to the history.
    assert!(f.event().is_none());
    assert!(f.part()["history"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["source"] != "system"));

    // Nothing missed: no summary.
    f.hub.set("agents", json!([]));
    f.router.set_locked(true);
    while f.event().is_some() {}
    f.router.set_locked(false);
    assert!(f.event().is_none());

    // Muted and no-toast apps are not counted: the summary is a toast.
    f.router.set_rule("Slack", Some(Rule::NoToasts)).unwrap();
    f.router.set_rule("Spotify", Some(Rule::Mute)).unwrap();
    f.router.set_locked(true);
    while f.event().is_some() {}
    for name in ["Slack", "Spotify"] {
        f.notify(Incoming {
            app: name.into(),
            ..app("hi", Urgency::Normal)
        });
    }
    f.router.set_locked(false);
    assert!(f.event().is_none(), "no summary for them");
}

#[tokio::test]
async fn the_unlock_summary_reaches_a_focused_project_with_a_waiting_agent() {
    let mut f = Fixture::new();
    f.focus_project(Some(1));
    f.router.set_focus(None, None, None).unwrap();
    f.router.set_locked(true);
    f.notify(app("mail", Urgency::Normal));
    f.router.set_locked(false);
    assert!(
        f.event().is_none(),
        "focus mode holds the summary back with no agent waiting"
    );

    // An agent waiting in another project does not count.
    f.router.set_locked(true);
    f.notify(app("mail", Urgency::Normal));
    f.hub.set(
        "agents",
        json!([{"state": "needs_permission", "project": "2"}]),
    );
    f.router.set_locked(false);
    assert!(f.event().is_none());

    // One in the focused project does.
    f.router.set_locked(true);
    f.notify(app("mail", Urgency::Normal));
    f.hub.set(
        "agents",
        json!([
            {"state": "needs_permission", "project": "2"},
            {"state": "waiting_input", "project": "1"}
        ]),
    );
    f.router.set_locked(false);
    let (method, toast) = f.event().expect("a summary toast");
    assert_eq!(method, "notifications.toast");
    assert_eq!(toast["summary"], "1 notification, 2 agents waiting");
}

#[tokio::test]
async fn the_part_lists_the_toasts_up() {
    let f = Fixture::new();
    let mut n = app("chat", Urgency::Critical);
    n.reply = Some(Reply {
        placeholder: "Say".into(),
        label: "Send".into(),
    });
    let id = f.notify(n);
    let quiet = f.notify(app("quiet", Urgency::Low));
    assert_eq!(f.part()["toasts"], json!([id]));
    // Enough in the history to rebuild the toast from.
    let entry = &f.part()["history"][1];
    assert_eq!(entry["id"], json!(id));
    assert_eq!(
        entry["reply"],
        json!({"placeholder": "Say", "label": "Send"})
    );
    assert_eq!(f.part()["history"][0]["id"], json!(quiet));
    f.router.dismiss(id).unwrap();
    assert_eq!(f.part()["toasts"], json!([]));
    assert_eq!(f.part()["history"][1]["reply"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn the_part_says_which_toasts_time_out() {
    let f = Fixture::new();
    let sticky = f.notify(app("crit", Urgency::Critical));
    let mut n = app("timed", Urgency::Normal);
    n.timeout = Timeout::Ms(5000);
    let timed = f.notify(n);
    let expected = json!({ sticky.to_string(): null, timed.to_string(): 5000 });
    assert_eq!(f.part()["toastTimeouts"], expected);
    // A hold keeps it: the toast still times out once released.
    f.router.hold(timed, true).unwrap();
    f.router.hold(timed, false).unwrap();
    assert_eq!(f.part()["toastTimeouts"], expected);
    // A replacement brings its own.
    let mut n = app("again", Urgency::Normal);
    n.replaces = Some(timed);
    n.timeout = Timeout::Never;
    f.notify(n);
    assert_eq!(
        f.part()["toastTimeouts"],
        json!({ sticky.to_string(): null, timed.to_string(): null })
    );
    f.router.dismiss(sticky).unwrap();
    f.router.dismiss(timed).unwrap();
    assert_eq!(f.part()["toastTimeouts"], json!({}));
}

#[derive(Default)]
struct RecordingActivator {
    seen: std::sync::Mutex<Vec<Activated>>,
}

impl Activator for RecordingActivator {
    fn handles(&self, n: &Incoming) -> bool {
        n.app == "Signal"
    }

    fn activate(&self, n: Activated) {
        self.seen.lock().unwrap().push(n);
    }
}

#[tokio::test]
async fn an_activator_makes_notifications_clickable() {
    let mut f = Fixture::new();
    let activator = Arc::new(RecordingActivator::default());
    f.router.set_activator(activator.clone());

    // No default action from the sender: strata adds one, and the sender
    // hears only that its notification closed.
    let mut signal = app("Ann", Urgency::Normal);
    signal.app = "Signal".into();
    signal.desktop_entry = Some("signal".into());
    let id = f.notify(signal.clone());
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["actions"], json!([{"key": "default", "label": ""}]));
    f.router.invoke(id, "default").unwrap();
    assert_eq!(
        f.outcome(),
        Some((id, Outcome::Closed(CloseReason::Dismissed)))
    );
    assert_eq!(
        activator.seen.lock().unwrap().clone(),
        vec![Activated {
            id,
            app: "Signal".into(),
            desktop_entry: Some("signal".into()),
            source: Source::App,
            project: None,
        }]
    );

    // With the sender's own default, both hear of it, and the action is
    // listed once.
    let id = f.notify(with_actions(signal, &["default", "mute"]));
    assert_eq!(
        f.part()["history"][0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["key"] == "default")
            .count(),
        1
    );
    f.router.invoke(id, "default").unwrap();
    assert_eq!(f.outcome(), Some((id, Outcome::Action("default".into()))));
    assert_eq!(activator.seen.lock().unwrap().len(), 2);

    // Other apps are untouched.
    let other = f.notify(app("build done", Urgency::Normal));
    assert_eq!(
        f.router.invoke(other, "default").unwrap_err().code,
        strata_ipc::codes::INVALID_PARAMS
    );
    assert_eq!(activator.seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn markup_bodies_are_published_plain_and_sanitised() {
    let mut f = Fixture::new();
    let mut n = app("s", Urgency::Normal);
    n.body = "<b>hi</b> <a href=\"javascript:alert(1)\">x</a> <img src=y>&amp;".into();
    n.markup = true;
    f.notify(n);
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["body"], json!("hi x &"));
    assert_eq!(toast["bodyMarkup"], json!("<b>hi</b> x &amp;"));
    let row = &f.part()["history"][0];
    assert_eq!(row["body"], json!("hi x &"));
    assert_eq!(row["bodyMarkup"], json!("<b>hi</b> x &amp;"));

    // Agents and strata send plain text: shown as written, never as tags.
    let id = f.notify(Incoming::agent(None, None, "needs you", "<b>rm</b> -rf"));
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["id"], json!(id));
    assert_eq!(toast["body"], json!("<b>rm</b> -rf"));
    assert_eq!(toast["bodyMarkup"], json!("&lt;b&gt;rm&lt;/b&gt; -rf"));
}

#[tokio::test]
async fn rows_from_before_markup_get_escaped_markup() {
    let store = Store::open_in_memory().unwrap();
    store::put(
        &store.conn(),
        &HistoryRow {
            id: 1,
            app: "old".into(),
            summary: "s".into(),
            body: "a <b> & c".into(),
            body_markup: None,
            urgency: Urgency::Normal,
            source: Source::App,
            project: None,
            desktop_entry: None,
            image: None,
            app_icon: None,
            created_at: 1,
            read: true,
        },
        10,
    )
    .unwrap();
    let f = Fixture::with_store(store);
    let row = &f.part()["history"][0];
    assert_eq!(row["body"], json!("a <b> & c"));
    assert_eq!(row["bodyMarkup"], json!("a &lt;b&gt; &amp; c"));
}

#[tokio::test]
async fn images_and_icons_reach_the_toast() {
    let mut f = Fixture::new();
    let mut n = app("s", Urgency::Normal);
    n.image = Some("data:image/png;base64,AAAA".into());
    n.app_icon = Some("signal-desktop".into());
    f.notify(n);
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["image"], json!("data:image/png;base64,AAAA"));
    assert_eq!(toast["appIcon"], json!("signal-desktop"));
    assert!(toast["time"].as_i64().unwrap() > 0);
    // Pixels stay out of the history; the icon name does not.
    let row = &f.part()["history"][0];
    assert_eq!(row["image"], Value::Null);
    assert_eq!(row["appIcon"], json!("signal-desktop"));

    // Only file and PNG data URLs, and plain icon names, get through.
    let mut n = app("s", Urgency::Normal);
    n.image = Some("https://example.com/a.png".into());
    n.app_icon = Some("../../etc/passwd".into());
    f.notify(n);
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["image"], Value::Null);
    assert_eq!(toast["appIcon"], Value::Null);
    let mut n = app("s", Urgency::Normal);
    n.image = Some("file:///tmp/a.png".into());
    f.notify(n);
    let (_, toast) = f.event().unwrap();
    assert_eq!(toast["image"], json!("file:///tmp/a.png"));
    assert_eq!(f.part()["history"][0]["image"], json!("file:///tmp/a.png"));
}

#[tokio::test(start_paused = true)]
async fn holding_a_toast_pauses_its_timeout() {
    let mut f = Fixture::new();
    let id = f.notify(app("hello", Urgency::Normal));
    f.event();
    let ms = |n: u64| Duration::from_millis(n);

    tokio::time::sleep(ms(3000)).await;
    f.router.hold(id, true).unwrap();
    // Held: well past the timeout, still up.
    tokio::time::sleep(ms(60_000)).await;
    assert!(f.event().is_none());
    assert_eq!(f.part()["toasts"], json!([id]));
    // Holding twice changes nothing.
    f.router.hold(id, true).unwrap();

    // Released with 1 s left: it gets RESUME_MIN instead.
    f.router.hold(id, false).unwrap();
    tokio::time::sleep(RESUME_MIN - ms(10)).await;
    assert!(f.event().is_none());
    tokio::time::sleep(ms(20)).await;
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );
    // No toast: nothing to hold.
    assert_eq!(
        f.router.hold(id, true).unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );

    // A toast held for good still goes after HOLD_MAX.
    let id = f.notify(app("again", Urgency::Normal));
    f.event();
    f.router.hold(id, true).unwrap();
    tokio::time::sleep(HOLD_MAX + ms(10)).await;
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );

    // Sticky toasts have nothing to hold; releasing does not arm a timer.
    let id = f.notify(app("crit", Urgency::Critical));
    f.event();
    f.router.hold(id, true).unwrap();
    f.router.hold(id, false).unwrap();
    tokio::time::sleep(HOLD_MAX * 2).await;
    assert!(f.event().is_none());
    assert!(f.router.lock().toasts[&id].timer.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_replacement_under_the_pointer_stays_held() {
    let mut f = Fixture::new();
    let id = f.notify(app("one", Urgency::Normal));
    f.event();
    f.router.hold(id, true).unwrap();
    let mut n = app("two", Urgency::Normal);
    n.replaces = Some(id);
    n.timeout = Timeout::Ms(5000);
    f.notify(n);
    f.event();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(f.event().is_none());
    f.router.hold(id, false).unwrap();
    tokio::time::sleep(Duration::from_millis(4990)).await;
    assert!(f.event().is_none());
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(
        f.event(),
        Some(("notifications.closed".into(), json!({"id": id})))
    );
}

#[tokio::test]
async fn clearing_one_app_leaves_the_others() {
    let mut f = Fixture::new();
    let mut chat = app("Ann", Urgency::Normal);
    chat.app = "Signal".into();
    let signal = f.notify(chat.clone());
    let signal_old = f.notify(Incoming {
        urgency: Urgency::Low,
        ..chat
    });
    let other = f.notify(app("build done", Urgency::Critical));
    while f.event().is_some() {}
    while f.outcome().is_some() {}

    let part = f.part();
    assert_eq!(part["count"], json!(3));
    assert_eq!(
        part["apps"],
        json!([
            {"app": "test", "group": "app:test", "groupName": "test", "project": null,
             "count": 1, "unread": 1, "critical": true,
             "time": part["apps"][0]["time"], "source": "app", "desktopEntry": null, "appIcon": null},
            {"app": "Signal", "group": "app:Signal", "groupName": "Signal", "project": null,
             "count": 2, "unread": 1, "critical": false,
             "time": part["apps"][1]["time"], "source": "app", "desktopEntry": null, "appIcon": null},
        ])
    );

    assert_eq!(f.router.clear(Clear::App("Signal")).unwrap(), 2);
    // Its open notifications are closed (the toast with them); the other
    // app's are not.
    let mut closed: Vec<u32> = std::iter::from_fn(|| f.outcome())
        .map(|(id, outcome)| {
            assert_eq!(outcome, Outcome::Closed(CloseReason::Dismissed));
            id
        })
        .collect();
    closed.sort();
    assert_eq!(closed, [signal, signal_old]);
    assert!(f.router.is_open(other));
    let ids: Vec<Value> = f.part()["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].clone())
        .collect();
    assert_eq!(ids, [json!(other)]);
    assert_eq!(f.part()["count"], json!(1));
    assert_eq!(f.router.clear(Clear::App("Signal")).unwrap(), 0);
}

#[tokio::test]
async fn clear_takes_an_optional_app_over_rpc() {
    let f = Fixture::new();
    let mut registry = crate::rpc::Registry::new();
    rpc::register(&mut registry, f.router.clone());
    let mut chat = app("Ann", Urgency::Normal);
    chat.app = "Signal".into();
    f.notify(chat);
    f.notify(app("other", Urgency::Normal));

    let reply = registry
        .call("notifications.clear", json!({"app": "Signal"}))
        .await
        .unwrap();
    assert_eq!(reply, json!({"removed": 1}));
    assert!(registry
        .call("notifications.clear", json!({"app": 1}))
        .await
        .is_err());
    assert!(registry
        .call("notifications.clear", json!({"app": "a", "group": "app:a"}))
        .await
        .is_err());
    let reply = registry
        .call("notifications.clear", json!({"group": "app:other"}))
        .await
        .unwrap();
    assert_eq!(reply, json!({"removed": 0}));
    let reply = registry
        .call("notifications.clear", Value::Null)
        .await
        .unwrap();
    assert_eq!(reply, json!({"removed": 1}));
}

#[test]
fn tray_and_through_focus_routing() {
    let free = Context {
        current: Some("1"),
        ..Context::default()
    };
    let focus = Context {
        focus_mode: true,
        ..free
    };
    let locked = Context {
        locked: true,
        ..focus
    };
    let tray = |urgency| Incoming {
        tray: true,
        ..app("t", urgency)
    };
    // Never a toast, critical included; low is read.
    assert_eq!(
        route(&tray(Urgency::Normal), &free),
        Route::History { unread: true }
    );
    assert_eq!(
        route(&tray(Urgency::Critical), &free),
        Route::History { unread: true }
    );
    assert_eq!(
        route(&tray(Urgency::Low), &free),
        Route::History { unread: false }
    );

    let high = Incoming {
        through_focus: true,
        ..app("h", Urgency::Normal)
    };
    assert_eq!(
        route(&high, &focus),
        Route::Toast {
            timeout_ms: Some(TOAST_MS)
        }
    );
    assert_eq!(
        route(&app("n", Urgency::Normal), &focus),
        Route::History { unread: true }
    );
    // Not through the lock, nor a rule.
    assert_eq!(route(&high, &locked), Route::History { unread: true });
    let muted = Context {
        rule: Some(Rule::Mute),
        ..focus
    };
    assert_eq!(route(&high, &muted), Route::History { unread: false });
}

#[tokio::test(start_paused = true)]
async fn quiet_updates_toast_only_while_the_toast_is_up() {
    let mut f = Fixture::new();
    let id = f.notify(app("1%", Urgency::Normal));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
    let quiet = |summary: &str| Incoming {
        replaces: Some(id),
        quiet_update: true,
        ..app(summary, Urgency::Normal)
    };

    // Up: updated in place, as any replacement.
    assert_eq!(f.notify(quiet("2%")), id);
    let (method, params) = f.event().unwrap();
    assert_eq!(method, "notifications.toast");
    assert_eq!(params["summary"], json!("2%"));

    // Gone (expired, still open) and read: the row changes, nothing toasts,
    // and it stays read.
    tokio::time::sleep(Duration::from_millis(u64::from(TOAST_MS) + 10)).await;
    assert_eq!(f.event().unwrap().0, "notifications.closed");
    f.router.mark_read(Some(id)).unwrap();
    assert_eq!(f.notify(quiet("3%")), id);
    assert!(f.event().is_none());
    let part = f.part();
    assert_eq!(part["unread"], json!(0));
    assert_eq!(part["history"][0]["summary"], json!("3%"));
    assert!(f.router.is_open(id));

    // Unread stays unread.
    {
        let conn = f.router.store.conn();
        let row = store::recent(&conn, 1).unwrap().remove(0);
        let row = HistoryRow { read: false, ..row };
        store::put(&conn, &row, HISTORY_KEEP).unwrap();
    }
    f.router.publish();
    f.notify(quiet("4%"));
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], json!(1));

    // Not quiet: routed afresh, so it toasts again.
    f.notify(Incoming {
        replaces: Some(id),
        ..app("5%", Urgency::Normal)
    });
    assert_eq!(f.event().unwrap().0, "notifications.toast");
}

#[tokio::test]
async fn rules_match_the_desktop_entry_too() {
    let mut f = Fixture::new();
    f.router
        .set_config_rules(&["org.example.Chat".into()], &[], &[]);
    f.router
        .set_rule("org.example.quiet", Some(Rule::NoToasts))
        .unwrap();
    let from = |entry: &str| Incoming {
        app: "Chat".into(),
        desktop_entry: Some(entry.into()),
        ..app("hi", Urgency::Critical)
    };
    f.notify(from("org.example.Chat"));
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], json!(0));
    f.notify(from("ORG.EXAMPLE.QUIET"));
    assert!(f.event().is_none());
    assert_eq!(f.part()["unread"], json!(1));
    // Another app of the same name and no rule toasts.
    f.notify(from("org.other.Chat"));
    assert_eq!(f.event().unwrap().0, "notifications.toast");
}

#[tokio::test]
async fn tray_notifications_are_not_missed_while_locked() {
    let f = Fixture::new();
    f.router.set_locked(true);
    f.notify(Incoming {
        tray: true,
        ..app("ongoing call", Urgency::Normal)
    });
    assert!(f.router.lock().missed.is_empty());
    f.notify(app("message", Urgency::Normal));
    assert_eq!(f.router.lock().missed.len(), 1);
}

/// A sound player that remembers what it was asked to play.
#[derive(Default)]
struct Heard(std::sync::Mutex<Vec<sound::Request>>);

impl sound::Chime for Heard {
    fn chime(&self, request: sound::Request) {
        self.0.lock().unwrap().push(request);
    }
}

impl Heard {
    /// What was played since the last call: each sound's first name.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
            .into_iter()
            .map(|r| r.names.first().cloned().unwrap_or_default())
            .collect()
    }
}

fn heard(f: &Fixture) -> Arc<Heard> {
    let heard = Arc::new(Heard::default());
    f.router.set_chime(heard.clone());
    heard
}

#[tokio::test]
async fn sounds_follow_the_toasts() {
    let f = Fixture::new();
    let heard = heard(&f);
    f.router
        .set_config_rules(&["Muted".into()], &["Quiet".into()], &["Spotify".into()]);
    f.notify(app("normal", Urgency::Normal));
    f.notify(app("critical", Urgency::Critical));
    assert_eq!(heard.take(), ["message-new-instant", "dialog-warning"]);

    // No toast, no sound.
    f.notify(app("low", Urgency::Low));
    let tray = Incoming {
        tray: true,
        ..app("tray", Urgency::Normal)
    };
    f.notify(tray);
    for name in ["Muted", "Quiet", "Spotify"] {
        f.notify(Incoming {
            app: name.into(),
            ..app("ruled", Urgency::Critical)
        });
    }
    assert!(heard.take().is_empty());

    // Focus mode on the current project: no toast, no sound; through it, both.
    f.focus_project(Some(1));
    f.router.set_focus(None, Some(true), None).unwrap();
    f.notify(app("focused", Urgency::Normal));
    assert!(heard.take().is_empty());
    let agent = Incoming {
        source: Source::Agent,
        project: Some("1".into()),
        ..app("agent", Urgency::Normal)
    };
    f.notify(agent);
    assert_eq!(heard.take(), ["message-attention"]);
    f.router.set_focus(None, Some(false), None).unwrap();

    // Off is off.
    f.router.set_sound(sound::Settings {
        enable: false,
        ..sound::Settings::default()
    });
    f.notify(app("off", Urgency::Critical));
    assert!(heard.take().is_empty());
}

#[tokio::test]
async fn feedback_sounds_through_focus_mode_but_not_a_share() {
    let f = Fixture::new();
    let heard = heard(&f);
    f.router.feedback(sound::Event::Screenshot);
    assert_eq!(heard.take(), ["screen-capture"]);

    // Focus mode does not silence it: the user caused it.
    f.focus_project(Some(1));
    f.router.set_focus(None, Some(true), None).unwrap();
    f.router.feedback(sound::Event::PowerPlug);
    assert_eq!(heard.take(), ["power-plug"]);
    f.router.set_focus(None, Some(false), None).unwrap();

    // Locked: heard (whileLocked); sharing: not (whileSharing off).
    f.router.set_locked(true);
    f.router.feedback(sound::Event::PowerUnplug);
    assert_eq!(heard.take(), ["power-unplug"]);
    f.router.set_locked(false);
    assert!(f.router.screencast(Screencast::Started));
    f.router.feedback(sound::Event::Screenshot);
    assert!(heard.take().is_empty());
}

#[tokio::test]
async fn agent_turns_sound_unless_its_agent_window_has_focus() {
    let f = Fixture::new();
    let heard = heard(&f);
    let long = Duration::from_secs(60);
    let window = |project: Option<i64>, title: &str| {
        f.hub.set(
            "hyprland",
            json!({"connected": true, "activeProject": project,
                   "activeWindow": {"address": "0x1", "class": "strata", "title": title}}),
        );
    };

    // Nothing focused: heard; a short turn is not.
    f.router
        .agent_turn(sound::Event::AgentDone, Some("1"), long);
    assert_eq!(heard.take(), ["complete"]);
    f.router
        .agent_turn(sound::Event::AgentDone, Some("1"), Duration::from_secs(5));
    assert!(heard.take().is_empty());

    // Its own project's agent window: quiet. Another project's: heard.
    window(Some(1), "Agents · strata");
    f.router
        .agent_turn(sound::Event::AgentFailed, Some("1"), long);
    assert!(heard.take().is_empty());
    f.router
        .agent_turn(sound::Event::AgentFailed, Some("2"), long);
    assert_eq!(heard.take(), ["dialog-error"]);
    // Its project, but an editor there: heard.
    window(Some(1), "main.rs - strata");
    f.router
        .agent_turn(sound::Event::AgentDone, Some("1"), long);
    assert_eq!(heard.take(), ["complete"]);

    // Behind the lock its window does not count.
    window(Some(1), "Agents · strata");
    f.router.set_locked(true);
    f.router
        .agent_turn(sound::Event::AgentDone, Some("1"), long);
    assert_eq!(heard.take(), ["complete"]);
    f.router.set_locked(false);

    // Focus mode on project 1: only project 1's agents.
    window(Some(1), "main.rs - strata");
    f.router.set_focus(None, Some(true), None).unwrap();
    f.router
        .agent_turn(sound::Event::AgentDone, Some("2"), long);
    assert!(heard.take().is_empty());
    f.router
        .agent_turn(sound::Event::AgentDone, Some("1"), long);
    assert_eq!(heard.take(), ["complete"]);
}

#[tokio::test]
async fn sounds_behind_the_lock_and_during_a_share() {
    let f = Fixture::new();
    let heard = heard(&f);

    // Locked: no toast, but a sound (unless the settings say not).
    f.router.set_locked(true);
    let id = f.notify(app("locked", Urgency::Normal));
    assert_eq!(f.part()["toasts"], json!([]));
    assert_eq!(heard.take(), ["message-new-instant"]);
    // A replacement behind the lock stays quiet: a progress bar must not
    // chirp.
    f.notify(Incoming {
        replaces: Some(id),
        ..app("locked again", Urgency::Normal)
    });
    assert!(heard.take().is_empty());
    f.router.set_sound(sound::Settings {
        while_locked: false,
        ..sound::Settings::default()
    });
    f.notify(app("locked, quiet", Urgency::Critical));
    assert!(heard.take().is_empty());
    f.router.set_locked(false);
    // The unlock summary toasts, but what it counts already sounded.
    assert_eq!(f.part()["toasts"].as_array().unwrap().len(), 1);
    assert!(heard.take().is_empty());

    // A share: silent unless the settings say otherwise.
    f.router.set_sound(sound::Settings::default());
    assert!(f.router.screencast(Screencast::Started));
    f.notify(app("shared", Urgency::Critical));
    assert!(heard.take().is_empty());
    f.router.set_sound(sound::Settings {
        while_sharing: true,
        ..sound::Settings::default()
    });
    f.notify(app("shared, heard", Urgency::Normal));
    assert_eq!(heard.take(), ["message-new-instant"]);
    // Still only when it would toast: low stays quiet.
    f.notify(app("shared, low", Urgency::Low));
    assert!(heard.take().is_empty());
}

#[tokio::test(start_paused = true)]
async fn replacements_sound_only_when_they_toast_anew() {
    let f = Fixture::new();
    let heard = heard(&f);
    let id = f.notify(app("0%", Urgency::Normal));
    assert_eq!(heard.take().len(), 1);
    // Its toast is still up: updated in place, quietly.
    for p in ["10%", "20%"] {
        f.notify(Incoming {
            replaces: Some(id),
            ..app(p, Urgency::Normal)
        });
    }
    assert!(heard.take().is_empty());
    // Gone: a replacement toasts again, and sounds.
    tokio::time::sleep(Duration::from_millis(u64::from(TOAST_MS) + 10)).await;
    f.notify(Incoming {
        replaces: Some(id),
        ..app("done", Urgency::Normal)
    });
    assert_eq!(heard.take().len(), 1);
    // A quiet update (the portal's, without show-as-new) never does.
    tokio::time::sleep(Duration::from_millis(u64::from(TOAST_MS) + 10)).await;
    f.notify(Incoming {
        replaces: Some(id),
        quiet_update: true,
        ..app("quietly", Urgency::Normal)
    });
    assert!(heard.take().is_empty());
}

#[tokio::test]
async fn silent_is_a_rule_of_its_own() {
    let f = Fixture::new();
    let heard = heard(&f);
    f.router.set_sound(sound::Settings {
        self_sounding: ["discord".to_owned()].into(),
        ..sound::Settings::default()
    });
    f.router.set_rule("Spotify", Some(Rule::Silent)).unwrap();
    assert_eq!(
        f.part()["rules"],
        json!([{"app": "Spotify", "rule": "silent", "config": false}])
    );
    // Toasts, unread, but no sound.
    f.notify(Incoming {
        app: "spotify".into(),
        ..app("track", Urgency::Normal)
    });
    assert_eq!(f.part()["toasts"].as_array().unwrap().len(), 1);
    assert_eq!(f.part()["unread"], json!(1));
    // Discord plays its own, unless it asks for ours.
    f.notify(Incoming {
        app: "Discord".into(),
        ..app("dm", Urgency::Normal)
    });
    assert!(heard.take().is_empty());
    f.notify(Incoming {
        app: "Discord".into(),
        sound: sound::Hint::fdo(false, None, Some("bell".into())),
        ..app("dm", Urgency::Normal)
    });
    assert_eq!(heard.take(), ["bell"]);

    // A config rule names the option it lives in when refused.
    f.router.set_config_rules(&[], &[], &["Steam".into()]);
    let err = f.router.set_rule("steam", Some(Rule::Mute)).unwrap_err();
    assert!(
        err.message.contains("notifications.silent"),
        "{}",
        err.message
    );
}
