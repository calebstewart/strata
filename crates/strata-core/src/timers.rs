//! Timers and alarms (#436): `strata_base::timers`, rung here by one
//! critical notification through the attention router (app "Timers"), with
//! the freedesktop `alarm-clock-elapsed` sound: a sticky toast until
//! dismissed, through focus mode as any critical one. While locked the sound
//! plays and the notification waits in the history, unread; while the screen
//! is shared it goes to the history only (the router's rules, unchanged).

use std::sync::Arc;

pub use strata_base::timers::{rpc, Timers};
use strata_base::timers::{span, Answer, Ring, Ringer, SNOOZE_SECONDS};
use strata_ipc::RpcError;
use tokio::sync::mpsc;

use crate::logind::LockSink;
use crate::notifications::sound::Hint;
use crate::notifications::{
    Action, Incoming, Notifications, Outcome, Sink, Source, Timeout, Urgency,
};
use crate::state::StateHub;
use crate::store::Store;

/// The notifications' app.
const APP: &str = "Timers";

/// The freedesktop sound theme's name for it (sound-theme-freedesktop has
/// it, so the bundled fallback does too).
const SOUND: &str = "alarm-clock-elapsed";

const SNOOZE: &str = "snooze";
const DISMISS: &str = "dismiss";

/// What became of the timers' notifications.
pub type Outcomes = mpsc::UnboundedReceiver<(u32, Outcome)>;

struct Notify {
    router: Arc<Notifications>,
    sink: Sink,
}

impl Ringer for Notify {
    fn ring(&self, ring: Ring) -> Result<u32, RpcError> {
        let incoming = Incoming {
            app: APP.to_owned(),
            summary: ring.summary,
            body: ring.body,
            urgency: Urgency::Critical,
            source: Source::System,
            actions: vec![
                Action {
                    key: SNOOZE.to_owned(),
                    label: format!("Snooze {}", span(SNOOZE_SECONDS * 1000)),
                },
                Action {
                    key: DISMISS.to_owned(),
                    label: "Dismiss".to_owned(),
                },
            ],
            timeout: Timeout::Never,
            sound: Hint::Named {
                file: None,
                name: Some(SOUND.to_owned()),
            },
            ..Default::default()
        };
        self.router.notify(incoming, Some(self.sink.clone()))
    }
}

/// The timers kept in `store`, published at once; none rings before [`run`].
pub fn new(
    hub: Arc<StateHub>,
    router: Arc<Notifications>,
    store: Store,
) -> Result<(Arc<Timers>, Outcomes), String> {
    let (sink, outcomes) = mpsc::unbounded_channel();
    let timers = Timers::new(hub, Arc::new(Notify { router, sink }), store)?;
    Ok((timers, outcomes))
}

/// Rings timers as they come due, and hears what is done with their
/// notifications, for the daemon's lifetime.
pub async fn run(timers: Arc<Timers>, mut outcomes: Outcomes) {
    let answers = async {
        while let Some((id, outcome)) = outcomes.recv().await {
            if let Some(answer) = answer(&outcome) {
                // A failure is logged there. The notification is gone.
                let _ = timers.answer(id, answer);
            }
        }
    };
    tokio::join!(timers.clone().run(), answers);
}

fn answer(outcome: &Outcome) -> Option<Answer> {
    match outcome {
        Outcome::Action(key) if key == SNOOZE => Some(Answer::Snooze),
        Outcome::Action(_) | Outcome::Closed(_) => Some(Answer::Dismiss),
        Outcome::Replied(_) => None,
    }
}

/// A sink for the session's lock state (`logind::watch`), placed after the
/// router's: the first ring waits for it, so one that came due while
/// strata-core was down is routed as locked if it is.
pub fn lock_sink(timers: &Arc<Timers>) -> LockSink {
    let timers = timers.clone();
    Box::new(move |_| timers.lock_known())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{json, Value};
    use strata_base::timers::Start;

    use super::*;

    struct Fixture {
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        timers: Arc<Timers>,
    }

    impl Fixture {
        /// Running, once the lock state is told.
        fn new() -> Self {
            let hub = Arc::new(StateHub::new());
            let store = Store::open_in_memory().unwrap();
            let router = Notifications::new(store.clone(), hub.clone()).unwrap();
            let (timers, outcomes) = new(hub.clone(), router.clone(), store).unwrap();
            tokio::spawn(run(timers.clone(), outcomes));
            Self {
                hub,
                router,
                timers,
            }
        }

        fn notifications(&self) -> Value {
            self.hub.snapshot().parts["notifications"].clone()
        }

        /// Sets a timer for a second and waits for it to ring.
        async fn ring(&self) -> u32 {
            self.timers
                .start(Start {
                    seconds: Some(1),
                    label: Some("tea".into()),
                    ..Start::default()
                })
                .unwrap();
            for _ in 0..300 {
                if let Some(id) = self.notifications()["history"][0]["id"].as_u64() {
                    return id as u32;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("it never rang");
        }
    }

    #[tokio::test]
    async fn it_rings_as_a_critical_notification_and_snoozes() {
        let f = Fixture::new();
        lock_sink(&f.timers)(false);
        let id = f.ring().await;
        let n = &f.notifications()["history"][0];
        assert_eq!(n["app"], json!("Timers"));
        assert_eq!(n["summary"], json!("tea"));
        assert_eq!(n["body"], json!("1 s timer"));
        assert_eq!(n["urgency"], json!("critical"));
        let actions = n["actions"].as_array().unwrap();
        let keys: Vec<_> = actions.iter().map(|a| a["key"].clone()).collect();
        assert_eq!(keys, [json!("snooze"), json!("dismiss")]);
        assert!(f.router.is_open(id));

        f.router.invoke(id, "snooze").unwrap();
        for _ in 0..300 {
            if !f.timers.list().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let again = f.timers.list();
        assert!(again.len() == 1 && again[0].snoozed);
        assert!(!f.router.is_open(id));
    }

    #[tokio::test]
    async fn behind_the_lock_it_waits_in_the_history() {
        let f = Fixture::new();
        // logind::watch tells the router first, then the timers.
        f.router.set_locked(true);
        lock_sink(&f.timers)(true);
        f.ring().await;
        assert_eq!(f.notifications()["toasts"], json!([]));
    }

    #[test]
    fn only_snooze_sets_it_again() {
        use crate::notifications::CloseReason;
        assert_eq!(
            answer(&Outcome::Action("snooze".into())),
            Some(Answer::Snooze)
        );
        assert_eq!(
            answer(&Outcome::Action("dismiss".into())),
            Some(Answer::Dismiss)
        );
        assert_eq!(
            answer(&Outcome::Closed(CloseReason::Dismissed)),
            Some(Answer::Dismiss)
        );
        assert_eq!(answer(&Outcome::Replied("hi".into())), None);
    }
}
