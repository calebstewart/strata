use std::collections::{HashMap, HashSet};
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::fdstore::FdStore;
use crate::logind::{Held, Hold};

// ---- fakes ----

/// logind: records every inhibitor taken (what, who, why) and how many are
/// held; refuses the kinds in `refuse`.
#[derive(Clone, Default)]
struct FakeLogind {
    taken: Arc<Mutex<Vec<(Kind, String, String)>>>,
    held: Arc<Mutex<HashMap<Kind, usize>>>,
    refuse: Arc<Mutex<HashSet<Kind>>>,
}

struct Guard(Arc<Mutex<HashMap<Kind, usize>>>, Kind);

impl Hold for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        *self.0.lock().unwrap().entry(self.1).or_default() -= 1;
    }
}

impl FakeLogind {
    fn held(&self, kind: Kind) -> usize {
        self.held.lock().unwrap().get(&kind).copied().unwrap_or(0)
    }

    fn takes(&self) -> usize {
        self.taken.lock().unwrap().len()
    }
}

impl Logind for FakeLogind {
    fn take<'a>(
        &'a self,
        what: Kind,
        who: &'a str,
        why: &'a str,
    ) -> BoxFuture<'a, Result<Held, String>> {
        Box::pin(async move {
            if self.refuse.lock().unwrap().contains(&what) {
                return Err("access denied".into());
            }
            self.taken
                .lock()
                .unwrap()
                .push((what, who.to_owned(), why.to_owned()));
            *self.held.lock().unwrap().entry(what).or_default() += 1;
            Ok(Box::new(Guard(self.held.clone(), what)) as Held)
        })
    }
}

/// The D-Bus side: records StateChanged and the Requests taken down.
#[derive(Default)]
struct FakePortal {
    told: Mutex<Vec<(String, bool, u32)>>,
    forgotten: Mutex<Vec<String>>,
}

impl Portal for FakePortal {
    fn state_changed(&self, session: String, active: bool, state: u32) -> BoxFuture<'static, ()> {
        self.told.lock().unwrap().push((session, active, state));
        Box::pin(async {})
    }

    fn forget_request(&self, handle: String) -> BoxFuture<'static, ()> {
        self.forgotten.lock().unwrap().push(handle);
        Box::pin(async {})
    }
}

/// The fd store: what was stored and removed, by name.
#[derive(Clone, Default)]
struct FakeStore {
    stored: Arc<Mutex<Vec<String>>>,
    removed: Arc<Mutex<Vec<String>>>,
}

impl FdStore for FakeStore {
    fn store(&self, name: &str, _: &Held) {
        self.stored.lock().unwrap().push(name.to_owned());
    }

    fn remove(&self, name: &str) {
        self.removed.lock().unwrap().push(name.to_owned());
    }
}

/// The bus: who is on it.
struct FakeBus(HashSet<String>);

impl Bus for FakeBus {
    fn has_owner<'a>(&'a self, name: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async move { self.0.contains(name) })
    }
}

struct Setup {
    core: Arc<Inhibits>,
    logind: FakeLogind,
    portal: Arc<FakePortal>,
    holders: Arc<Mutex<Value>>,
}

const START: i64 = 1_797_000_000_000;
const FRONTEND: &str = ":1.100";

fn setup_with(query_wait: Duration) -> Setup {
    let s = setup_bare(query_wait);
    s.core.set_portal(s.portal.clone());
    s
}

/// Without the fake portal, for the real one (`dbus::serve`).
fn setup_bare(query_wait: Duration) -> Setup {
    let logind = FakeLogind::default();
    let holders = Arc::new(Mutex::new(json!([])));
    let h = holders.clone();
    let core = Inhibits::for_tests(
        Box::new(logind.clone()),
        Box::new(move |v| *h.lock().unwrap() = v),
        Arc::new(|| START),
        query_wait,
    );
    let portal = Arc::new(FakePortal::default());
    Setup {
        core,
        logind,
        portal,
        holders,
    }
}

fn setup() -> Setup {
    setup_with(Duration::from_secs(1))
}

fn handle(n: u32) -> String {
    format!("/org/freedesktop/portal/desktop/request/1_{n}/t{n}")
}

fn request(n: u32, app_id: &str, flags: u32, reason: &str) -> Request {
    Request {
        handle: handle(n),
        frontend: Some(FRONTEND.into()),
        app_id: app_id.into(),
        flags,
        reason: reason.into(),
    }
}

impl Setup {
    fn holders(&self) -> Value {
        self.holders.lock().unwrap().clone()
    }

    fn told(&self) -> Vec<(String, bool, u32)> {
        self.portal.told.lock().unwrap().clone()
    }
}

/// Lets spawned tasks (the StateChanged calls) run.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

// ---- requests ----

#[test]
fn flags_map_to_logind_kinds() {
    assert_eq!(Kind::from_flags(FLAG_IDLE), vec![Kind::Idle]);
    assert_eq!(Kind::from_flags(FLAG_SUSPEND), vec![Kind::Sleep]);
    assert_eq!(Kind::from_flags(FLAG_LOGOUT), vec![Kind::Shutdown]);
    assert_eq!(Kind::from_flags(FLAG_USER_SWITCH), vec![Kind::Shutdown]);
    assert_eq!(
        Kind::from_flags(FLAG_LOGOUT | FLAG_USER_SWITCH),
        vec![Kind::Shutdown]
    );
    assert_eq!(
        Kind::from_flags(15),
        vec![Kind::Idle, Kind::Sleep, Kind::Shutdown]
    );
    assert_eq!(Kind::from_flags(0), vec![]);
}

#[tokio::test]
async fn a_request_holds_one_inhibitor_per_kind_named_for_the_app() {
    let s = setup();
    s.core
        .inhibit(request(
            1,
            "org.gnome.Nautilus",
            FLAG_SUSPEND | FLAG_LOGOUT,
            "Copying 3 files",
        ))
        .await
        .unwrap();
    assert_eq!(s.logind.held(Kind::Sleep), 1);
    assert_eq!(s.logind.held(Kind::Shutdown), 1);
    assert_eq!(s.logind.held(Kind::Idle), 0);
    let taken = s.logind.taken.lock().unwrap().clone();
    assert_eq!(
        taken,
        vec![
            (
                Kind::Sleep,
                "org.gnome.Nautilus".into(),
                "Copying 3 files".into()
            ),
            (
                Kind::Shutdown,
                "org.gnome.Nautilus".into(),
                "Copying 3 files".into()
            ),
        ]
    );
    assert_eq!(
        s.holders(),
        json!([{
            "id": "h1",
            "source": "portal",
            "app": "org.gnome.Nautilus",
            "appId": "org.gnome.Nautilus",
            "reason": "Copying 3 files",
            "what": ["sleep", "shutdown"],
            "since": START,
            "held": true,
        }])
    );

    s.core.close(&handle(1)).await;
    assert_eq!(s.logind.held(Kind::Sleep), 0);
    assert_eq!(s.logind.held(Kind::Shutdown), 0);
    assert_eq!(s.holders(), json!([]));
}

#[tokio::test]
async fn an_app_without_an_id_is_an_app() {
    let s = setup();
    s.core
        .inhibit(request(1, "", FLAG_IDLE, "Playing video"))
        .await
        .unwrap();
    assert_eq!(s.holders()[0]["app"], "An app");
}

#[tokio::test]
async fn a_refusal_keeps_nothing() {
    let s = setup();
    s.logind.refuse.lock().unwrap().insert(Kind::Shutdown);
    let err = s
        .core
        .inhibit(request(1, "a", FLAG_SUSPEND | FLAG_LOGOUT, ""))
        .await
        .unwrap_err();
    assert!(err.contains("shutdown"), "{err}");
    assert_eq!(s.logind.held(Kind::Sleep), 0);
    assert_eq!(s.holders(), json!([]));
}

#[tokio::test]
async fn a_handle_is_held_once() {
    let s = setup();
    s.core
        .inhibit(request(1, "a", FLAG_IDLE, ""))
        .await
        .unwrap();
    assert!(s
        .core
        .inhibit(request(1, "a", FLAG_IDLE, ""))
        .await
        .is_err());
    assert_eq!(s.logind.held(Kind::Idle), 1);
}

#[tokio::test]
async fn closing_an_unknown_handle_does_nothing() {
    let s = setup();
    s.core
        .inhibit(request(1, "a", FLAG_IDLE, ""))
        .await
        .unwrap();
    s.core.close(&handle(2)).await;
    assert_eq!(s.logind.held(Kind::Idle), 1);
}

#[tokio::test]
async fn a_frontend_that_leaves_takes_its_holders() {
    let s = setup();
    s.core
        .inhibit(request(1, "a", FLAG_IDLE, ""))
        .await
        .unwrap();
    let mut other = request(2, "b", FLAG_SUSPEND, "");
    other.frontend = Some(":1.9".into());
    s.core.inhibit(other).await.unwrap();
    let handles = s.core.forget_frontend(FRONTEND).await;
    assert_eq!(handles, vec![handle(1)]);
    assert_eq!(s.logind.held(Kind::Idle), 0);
    assert_eq!(s.logind.held(Kind::Sleep), 1);
    assert_eq!(s.holders().as_array().unwrap().len(), 1);
}

// ---- the lock ----

#[tokio::test]
async fn locked_idle_goes_and_comes_back_while_sleep_holds() {
    let s = setup();
    s.core
        .inhibit(request(1, "video", FLAG_IDLE, "Playing video"))
        .await
        .unwrap();
    s.core
        .inhibit(request(2, "files", FLAG_SUSPEND | FLAG_IDLE, "Copying"))
        .await
        .unwrap();
    assert_eq!(s.logind.held(Kind::Idle), 2);

    s.core.set_locked(true).await;
    assert_eq!(s.logind.held(Kind::Idle), 0);
    assert_eq!(s.logind.held(Kind::Sleep), 1);
    // Idle-only holds nothing while locked; the other still holds sleep.
    assert_eq!(s.holders()[0]["held"], false);
    assert_eq!(s.holders()[1]["held"], true);

    s.core.set_locked(false).await;
    assert_eq!(s.logind.held(Kind::Idle), 2);
    assert_eq!(s.holders()[0]["held"], true);
}

#[tokio::test]
async fn a_request_while_locked_takes_idle_on_unlock() {
    let s = setup();
    s.core.set_locked(true).await;
    s.core
        .inhibit(request(1, "video", FLAG_IDLE, ""))
        .await
        .unwrap();
    assert_eq!(s.logind.held(Kind::Idle), 0);
    assert_eq!(s.holders()[0]["held"], false);
    s.core.set_locked(false).await;
    assert_eq!(s.logind.held(Kind::Idle), 1);
}

#[tokio::test]
async fn monitors_are_told_the_lock() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(s.told(), vec![("/s/1".into(), false, 1)]);
    s.core.set_locked(true).await;
    settle().await;
    assert_eq!(s.told().last().unwrap(), &("/s/1".into(), true, 1));
}

// ---- query-end ----

#[tokio::test]
async fn with_no_monitors_the_query_answers_at_once() {
    let s = setup();
    s.core
        .inhibit(request(1, "chromium", FLAG_LOGOUT, "2 downloads"))
        .await
        .unwrap();
    s.core
        .inhibit(request(2, "video", FLAG_IDLE, ""))
        .await
        .unwrap();
    let reply = tokio::time::timeout(Duration::from_millis(100), s.core.query_end())
        .await
        .unwrap();
    let askers = reply["askers"].as_array().unwrap();
    assert_eq!(askers.len(), 1);
    assert_eq!(askers[0]["reason"], "2 downloads");
}

#[tokio::test(start_paused = true)]
async fn the_query_waits_for_every_answer_then_lists_who_asked() {
    let s = setup();
    for n in [1, 2] {
        s.core
            .add_monitor(format!("/s/{n}"), Some(FRONTEND.into()), "a".into())
            .await;
    }
    let core = s.core.clone();
    let query = tokio::spawn(async move { core.query_end().await });
    settle().await;
    assert!(s.told().iter().filter(|t| t.2 == 2).count() == 2);

    // One answers after adding a logout inhibit in its handler (GTK).
    s.core
        .inhibit(request(1, "chromium", FLAG_LOGOUT, "2 downloads"))
        .await
        .unwrap();
    s.core.query_end_response("/s/1", Some(FRONTEND)).await;
    settle().await;
    assert!(!query.is_finished());
    s.core.query_end_response("/s/2", Some(FRONTEND)).await;
    // Answered: only the grace for late inhibits is left.
    let reply = tokio::time::timeout(QUERY_END_GRACE + Duration::from_millis(10), query)
        .await
        .expect("answered before the wait ran out")
        .unwrap();
    assert_eq!(reply["askers"][0]["app"], "chromium");
}

#[tokio::test(start_paused = true)]
async fn the_query_stops_waiting_after_a_second() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    let started = tokio::time::Instant::now();
    let reply = s.core.query_end().await;
    assert_eq!(started.elapsed(), Duration::from_secs(1) + QUERY_END_GRACE);
    assert_eq!(reply["askers"], json!([]));
}

/// GTK answers before its logout inhibit reaches strata (the frontend
/// forwards it after a permission check): it still counts.
#[tokio::test(start_paused = true)]
async fn an_inhibit_that_arrives_after_its_answer_still_counts() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    let core = s.core.clone();
    let query = tokio::spawn(async move { core.query_end().await });
    settle().await;
    s.core.query_end_response("/s/1", Some(FRONTEND)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    s.core
        .inhibit(request(1, "chromium", FLAG_LOGOUT, "2 downloads"))
        .await
        .unwrap();
    let reply = query.await.unwrap();
    assert_eq!(reply["askers"][0]["app"], "chromium");
}

/// The shell asked and then went away: the apps are not left in query-end.
#[tokio::test(start_paused = true)]
async fn a_query_nobody_follows_up_runs_again_after_a_minute() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.core.query_end().await;
    settle().await;
    assert_eq!(s.told().last().unwrap().2, 2);
    tokio::time::sleep(Duration::from_secs(61)).await;
    settle().await;
    assert_eq!(s.told().last().unwrap().2, 1);
}

/// A query backed out of and asked again: only the last one's timer counts.
#[tokio::test(start_paused = true)]
async fn an_old_querys_timer_leaves_a_new_one_alone() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.core.query_end().await;
    s.core.cancel_end().await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    s.core.query_end().await;
    tokio::time::sleep(Duration::from_secs(31)).await;
    settle().await;
    // The first query's minute is up; the second's is not.
    assert_eq!(s.told().last().unwrap().2, 2);
}

#[tokio::test(start_paused = true)]
async fn an_answer_from_another_connection_is_ignored() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    let core = s.core.clone();
    let query = tokio::spawn(async move { core.query_end().await });
    settle().await;
    s.core.query_end_response("/s/1", Some(":1.66")).await;
    settle().await;
    assert!(!query.is_finished());
    s.core.query_end_response("/s/1", Some(FRONTEND)).await;
    tokio::time::timeout(QUERY_END_GRACE + Duration::from_millis(10), query)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_monitor_that_goes_counts_as_answered() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    let core = s.core.clone();
    let query = tokio::spawn(async move { core.query_end().await });
    settle().await;
    s.core.remove_monitor("/s/1").await;
    tokio::time::timeout(QUERY_END_GRACE + Duration::from_millis(10), query)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn backing_out_tells_monitors_the_session_runs() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.core.query_end().await;
    s.core.cancel_end().await;
    settle().await;
    let states: Vec<u32> = s.told().iter().map(|t| t.2).collect();
    assert_eq!(states, vec![1, 2, 1]);
}

// ---- anyway ----

#[tokio::test(start_paused = true)]
async fn reboot_anyway_lets_go_of_shutdown_only() {
    let s = setup();
    s.core
        .add_monitor("/s/1".into(), Some(FRONTEND.into()), "a".into())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.core
        .inhibit(request(1, "chromium", FLAG_LOGOUT, "2 downloads"))
        .await
        .unwrap();
    s.core
        .inhibit(request(2, "files", FLAG_LOGOUT | FLAG_SUSPEND, "Copying"))
        .await
        .unwrap();
    let reply = s.core.end(EndAction::Reboot).await;
    assert_eq!(reply, json!({ "released": ["chromium", "files"] }));
    assert_eq!(s.logind.held(Kind::Shutdown), 0);
    assert_eq!(s.logind.held(Kind::Sleep), 1);
    // Chromium had nothing else, so its Request goes; Files keeps sleep.
    settle().await;
    assert_eq!(*s.portal.forgotten.lock().unwrap(), vec![handle(1)]);
    assert_eq!(s.holders()[0]["what"], json!(["sleep"]));
    assert_eq!(s.told().last().unwrap().2, 3);

    // The reboot never came: running again.
    tokio::time::sleep(Duration::from_secs(61)).await;
    settle().await;
    assert_eq!(s.told().last().unwrap().2, 1);
}

#[tokio::test]
async fn suspend_anyway_lets_go_of_sleep_and_the_session_keeps_running() {
    let s = setup();
    s.core
        .inhibit(request(1, "video", FLAG_IDLE | FLAG_SUSPEND, ""))
        .await
        .unwrap();
    let reply = s.core.end(EndAction::Suspend).await;
    assert_eq!(reply, json!({ "released": ["video"] }));
    assert_eq!(s.logind.held(Kind::Sleep), 0);
    // Its idle inhibitor stays: the video still plays after resuming.
    assert_eq!(s.logind.held(Kind::Idle), 1);
    assert_eq!(s.holders()[0]["what"], json!(["idle"]));
}

#[tokio::test]
async fn logging_out_lets_go_of_nothing() {
    let s = setup();
    s.core
        .inhibit(request(1, "c", FLAG_LOGOUT, ""))
        .await
        .unwrap();
    let reply = s.core.end(EndAction::Logout).await;
    assert_eq!(reply, json!({ "released": [] }));
    assert_eq!(s.logind.held(Kind::Shutdown), 1);
}

#[tokio::test]
async fn a_critical_battery_lets_go_of_sleep() {
    let s = setup();
    s.core
        .inhibit(request(1, "files", FLAG_SUSPEND, ""))
        .await
        .unwrap();
    s.core.release_for_battery().await;
    assert_eq!(s.logind.held(Kind::Sleep), 0);
    assert_eq!(s.holders(), json!([]));
}

// ---- the store, and after a restart ----

fn with_store(store: FakeStore, logind: FakeLogind) -> Arc<Inhibits> {
    Inhibits::with(
        Parts {
            logind: Box::new(logind),
            store: Box::new(store),
            keep: None,
            names: Arc::new(names::fallback),
            publish: Box::new(|_| {}),
        },
        Arc::new(|| START),
        Duration::from_secs(1),
        Duration::from_secs(60),
    )
}

#[tokio::test]
async fn held_fds_go_to_the_store_and_out_again() {
    let store = FakeStore::default();
    let core = with_store(store.clone(), FakeLogind::default());
    core.inhibit(request(1, "a", FLAG_IDLE | FLAG_SUSPEND, ""))
        .await
        .unwrap();
    assert_eq!(
        *store.stored.lock().unwrap(),
        vec!["inhibit-1-idle".to_owned(), "inhibit-1-sleep".to_owned()]
    );
    core.set_locked(true).await;
    assert_eq!(
        *store.removed.lock().unwrap(),
        vec!["inhibit-1-idle".to_owned()]
    );
    core.close(&handle(1)).await;
    assert_eq!(
        *store.removed.lock().unwrap(),
        vec!["inhibit-1-idle".to_owned(), "inhibit-1-sleep".to_owned()]
    );
}

fn null_fd() -> OwnedFd {
    std::fs::File::open("/dev/null").unwrap().into()
}

fn saved_holder(id: u64, n: u32, kinds: Vec<Kind>) -> recover::SavedHolder {
    recover::SavedHolder {
        id,
        handle: handle(n),
        frontend: Some(FRONTEND.into()),
        app_id: format!("app{n}"),
        app: format!("App {n}"),
        reason: "busy".into(),
        kinds,
        since: START - 1000,
    }
}

#[tokio::test]
async fn after_a_restart_live_holders_come_back_with_their_fds() {
    let store = FakeStore::default();
    let logind = FakeLogind::default();
    let core = with_store(store.clone(), logind.clone());
    let saved = recover::Saved {
        next_id: 8,
        holders: vec![
            // Kept fd: nothing is taken.
            saved_holder(3, 3, vec![Kind::Sleep]),
            // No fd kept: taken again.
            saved_holder(4, 4, vec![Kind::Idle]),
            // Its app left the bus.
            saved_holder(5, 5, vec![Kind::Shutdown]),
        ],
        monitors: vec![
            recover::SavedMonitor {
                session: "/org/freedesktop/portal/desktop/session/1_3/m".into(),
                frontend: Some(FRONTEND.into()),
                app_id: "app3".into(),
            },
            recover::SavedMonitor {
                session: "/org/freedesktop/portal/desktop/session/1_5/m".into(),
                frontend: Some(FRONTEND.into()),
                app_id: "app5".into(),
            },
        ],
    };
    let mut fds = HashMap::new();
    fds.insert("inhibit-3-sleep".to_owned(), vec![null_fd()]);
    fds.insert("inhibit-5-shutdown".to_owned(), vec![null_fd()]);
    fds.insert("inhibit-99-idle".to_owned(), vec![null_fd()]);
    core.carry_over(saved, fds);

    let bus = FakeBus(
        [FRONTEND, ":1.3", ":1.4"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
    );
    let recovered = core.recover(&bus).await;

    assert_eq!(
        recovered.requests,
        vec![
            (handle(3), Some(FRONTEND.into())),
            (handle(4), Some(FRONTEND.into()))
        ]
    );
    assert_eq!(
        recovered.monitors,
        vec![(
            "/org/freedesktop/portal/desktop/session/1_3/m".into(),
            Some(FRONTEND.into())
        )]
    );
    // Only the holder without an fd took one again, and stored it.
    assert_eq!(
        *logind.taken.lock().unwrap(),
        vec![(Kind::Idle, "App 4".into(), "busy".into())]
    );
    assert_eq!(
        *store.stored.lock().unwrap(),
        vec!["inhibit-4-idle".to_owned()]
    );
    // The gone app's fd and the stray one are out of the store.
    let removed: HashSet<String> = store.removed.lock().unwrap().iter().cloned().collect();
    assert_eq!(
        removed,
        ["inhibit-5-shutdown", "inhibit-99-idle"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    );
    // New ids carry on after the saved ones.
    core.inhibit(request(9, "new", FLAG_IDLE, ""))
        .await
        .unwrap();
    assert!(store
        .stored
        .lock()
        .unwrap()
        .contains(&"inhibit-8-idle".to_owned()));
    // A recovered holder closes as any other.
    core.close(&handle(3)).await;
    assert!(store
        .removed
        .lock()
        .unwrap()
        .contains(&"inhibit-3-sleep".to_owned()));
}

#[tokio::test]
async fn after_a_restart_of_the_frontend_nothing_comes_back() {
    let store = FakeStore::default();
    let logind = FakeLogind::default();
    let core = with_store(store.clone(), logind.clone());
    let mut fds = HashMap::new();
    fds.insert("inhibit-3-sleep".to_owned(), vec![null_fd()]);
    core.carry_over(
        recover::Saved {
            next_id: 4,
            holders: vec![saved_holder(3, 3, vec![Kind::Sleep])],
            monitors: vec![],
        },
        fds,
    );
    // The app is still there, but under a new frontend.
    let bus = FakeBus([":1.77", ":1.3"].iter().map(|s| s.to_string()).collect());
    let recovered = core.recover(&bus).await;
    assert!(recovered.requests.is_empty());
    assert_eq!(logind.takes(), 0);
    assert_eq!(
        *store.removed.lock().unwrap(),
        vec!["inhibit-3-sleep".to_owned()]
    );
}

#[tokio::test]
async fn abandoning_lets_go_of_everything() {
    let store = FakeStore::default();
    let logind = FakeLogind::default();
    let core = with_store(store.clone(), logind.clone());
    core.inhibit(request(1, "a", FLAG_SUSPEND, ""))
        .await
        .unwrap();
    let mut fds = HashMap::new();
    fds.insert("inhibit-3-sleep".to_owned(), vec![null_fd()]);
    core.carry_over(recover::Saved::default(), fds);
    core.abandon().await;
    assert_eq!(logind.held(Kind::Sleep), 0);
    let removed: HashSet<String> = store.removed.lock().unwrap().iter().cloned().collect();
    assert_eq!(
        removed,
        ["inhibit-1-sleep", "inhibit-3-sleep"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    );
}

#[test]
fn a_handle_names_its_app() {
    assert_eq!(
        sender_of("/org/freedesktop/portal/desktop/request/1_42/token").as_deref(),
        Some(":1.42")
    );
    assert_eq!(
        sender_of("/org/freedesktop/portal/desktop/session/1_7/s").as_deref(),
        Some(":1.7")
    );
    assert_eq!(
        sender_of("/org/freedesktop/portal/desktop/request/1_42"),
        None
    );
    assert_eq!(sender_of("/elsewhere/request/1_42/t"), None);
}

#[test]
fn the_save_file_round_trips() {
    let dir = std::env::temp_dir().join(format!("strata-inhibit-{}", std::process::id()));
    let path = dir.join("inhibit.json");
    let saved = recover::Saved {
        next_id: 4,
        holders: vec![saved_holder(3, 3, vec![Kind::Sleep, Kind::Shutdown])],
        monitors: vec![],
    };
    recover::save(&path, &saved).unwrap();
    let back: recover::Saved = recover::load(&path).unwrap();
    assert_eq!(back.next_id, 4);
    assert_eq!(back.holders[0].kinds, vec![Kind::Sleep, Kind::Shutdown]);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- over a private bus (skipped without dbus-daemon) ----

mod bus {
    use std::collections::HashMap;
    use std::time::Duration;

    use futures_util::StreamExt;
    use zbus::zvariant::{ObjectPath, OwnedValue, Value};
    use zbus::Connection;

    use super::*;
    use crate::notifications::tests::{connect, private_bus};
    use crate::portal::callers::Callers;
    use crate::portal::session::Sessions;
    use crate::portal::PATH;

    const IFACE: &str = "org.freedesktop.impl.portal.Inhibit";
    const REQUEST: &str = "org.freedesktop.impl.portal.Request";

    async fn served(address: &str) -> (Connection, Setup) {
        let (server, s, _) = served_with_callers(address).await;
        (server, s)
    }

    async fn served_with_callers(address: &str) -> (Connection, Setup, Arc<Callers>) {
        let callers = Callers::new();
        let server = connect(address).await;
        let s = setup_bare(Duration::from_secs(1));
        let sessions = Sessions::new(server.clone());
        dbus::serve(&server, s.core.clone(), sessions, callers.clone())
            .await
            .unwrap();
        (server, s, callers)
    }

    async fn inhibit(
        frontend: &Connection,
        server: &Connection,
        handle: &str,
        flags: u32,
        reason: &str,
    ) -> zbus::Result<()> {
        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("reason", Value::from(reason));
        frontend
            .call_method(
                Some(server.unique_name().unwrap().as_str()),
                PATH,
                Some(IFACE),
                "Inhibit",
                &(
                    ObjectPath::try_from(handle).unwrap(),
                    "org.gnome.Nautilus",
                    "wayland:x",
                    flags,
                    options,
                ),
            )
            .await
            .map(|_| ())
    }

    async fn close(caller: &Connection, server: &Connection, handle: &str) -> zbus::Result<()> {
        caller
            .call_method(
                Some(server.unique_name().unwrap().as_str()),
                handle,
                Some(REQUEST),
                "Close",
                &(),
            )
            .await
            .map(|_| ())
    }

    /// The next StateChanged: (screensaver-active, session-state).
    async fn next(signals: &mut zbus::MessageStream, session: &str) -> (bool, u32) {
        let message = tokio::time::timeout(Duration::from_secs(5), signals.next())
            .await
            .expect("no StateChanged")
            .unwrap()
            .unwrap();
        let body = message.body();
        let (path, state): (ObjectPath<'_>, HashMap<String, OwnedValue>) =
            body.deserialize().unwrap();
        assert_eq!(path.as_str(), session);
        let active = bool::try_from(&state["screensaver-active"]).unwrap();
        let state = u32::try_from(&state["session-state"]).unwrap();
        (active, state)
    }

    /// Waits for a condition the server reaches on its own.
    async fn until(mut done: impl FnMut() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never happened");
    }

    #[tokio::test]
    async fn inhibit_holds_until_the_frontend_closes_it() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let (server, s, callers) = served_with_callers(&address).await;
        let frontend = connect(&address).await;
        let h = "/org/freedesktop/portal/desktop/request/1_42/a";
        inhibit(&frontend, &server, h, FLAG_SUSPEND, "Copying 3 files")
            .await
            .unwrap();
        assert_eq!(s.logind.held(Kind::Sleep), 1);
        assert_eq!(
            callers
                .get(frontend.unique_name().unwrap().as_str(), ":1.42")
                .as_deref(),
            Some("org.gnome.Nautilus")
        );
        assert_eq!(s.holders()[0]["reason"], "Copying 3 files");

        // Handles are predictable: only the frontend that asked closes it.
        let stranger = connect(&address).await;
        close(&stranger, &server, h).await.unwrap();
        assert_eq!(s.logind.held(Kind::Sleep), 1);

        close(&frontend, &server, h).await.unwrap();
        assert_eq!(s.logind.held(Kind::Sleep), 0);
        // The Request went with it.
        assert!(close(&frontend, &server, h).await.is_err());
    }

    #[tokio::test]
    async fn a_refused_inhibit_fails_the_call_and_leaves_no_request() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let (server, s) = served(&address).await;
        s.logind.refuse.lock().unwrap().insert(Kind::Sleep);
        let frontend = connect(&address).await;
        let h = "/org/freedesktop/portal/desktop/request/1_42/b";
        assert!(inhibit(&frontend, &server, h, FLAG_SUSPEND, "")
            .await
            .is_err());
        assert!(close(&frontend, &server, h).await.is_err());
        assert_eq!(s.holders(), json!([]));
    }

    #[tokio::test]
    async fn a_frontend_that_leaves_lets_go() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let (server, s) = served(&address).await;
        let frontend = connect(&address).await;
        inhibit(
            &frontend,
            &server,
            "/org/freedesktop/portal/desktop/request/1_42/c",
            FLAG_IDLE,
            "",
        )
        .await
        .unwrap();
        // Give the follower time to subscribe before the frontend goes.
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(frontend);
        let logind = s.logind.clone();
        until(move || logind.held(Kind::Idle) == 0).await;
        drop(server);
    }

    #[tokio::test]
    async fn a_monitor_is_told_the_state_and_answers_query_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let (server, s, callers) = served_with_callers(&address).await;
        let frontend = connect(&address).await;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(IFACE)
            .unwrap()
            .member("StateChanged")
            .unwrap()
            .build();
        let mut signals = zbus::MessageStream::for_match_rule(rule, &frontend, None)
            .await
            .unwrap();
        let session = "/org/freedesktop/portal/desktop/session/1_42/m";
        let reply = frontend
            .call_method(
                Some(server.unique_name().unwrap().as_str()),
                PATH,
                Some(IFACE),
                "CreateMonitor",
                &(
                    ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_42/m").unwrap(),
                    ObjectPath::try_from(session).unwrap(),
                    "org.gnome.Nautilus",
                    "",
                ),
            )
            .await
            .unwrap();
        assert_eq!(reply.body().deserialize::<u32>().unwrap(), 0);
        assert_eq!(
            callers
                .get(frontend.unique_name().unwrap().as_str(), ":1.42")
                .as_deref(),
            Some("org.gnome.Nautilus")
        );

        // Told once it is made.
        assert_eq!(next(&mut signals, session).await, (false, 1));

        let core = s.core.clone();
        let query = tokio::spawn(async move { core.query_end().await });
        assert_eq!(next(&mut signals, session).await, (false, 2));
        inhibit(
            &frontend,
            &server,
            "/org/freedesktop/portal/desktop/request/1_42/d",
            FLAG_LOGOUT,
            "2 downloads",
        )
        .await
        .unwrap();
        frontend
            .call_method(
                Some(server.unique_name().unwrap().as_str()),
                PATH,
                Some(IFACE),
                "QueryEndResponse",
                &(ObjectPath::try_from(session).unwrap(),),
            )
            .await
            .unwrap();
        let reply = tokio::time::timeout(Duration::from_secs(2), query)
            .await
            .expect("the answer ended the wait")
            .unwrap();
        assert_eq!(reply["askers"][0]["reason"], "2 downloads");
    }
}
