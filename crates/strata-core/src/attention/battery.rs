//! Battery warnings: one notification when the battery falls to the low
//! threshold, and a critical one (a toast that stays until dismissed) at
//! the critical threshold, optionally followed by a suspend or hibernate.
//!
//! The charge comes from UPower's display device on the system bus
//! ([`follow_upower`]). [`Watch`] decides, from each reading, what to say:
//! nothing while charging (or full, or with no battery), and at most one
//! warning per threshold per discharge. Plugging in starts a new
//! discharge, and withdraws the warning, which no longer applies.
//!
//! The critical action is off by default. When it is on, it runs
//! [`ACTION_GRACE`] after the critical warning, and only if the battery is
//! still discharging and at or below the critical threshold then: plugging
//! in meanwhile calls it off. It never runs while charging.
//!
//! The warnings go through the attention router like any notification, so
//! the router's other rules hold: while the screen is shared or locked the
//! critical warning goes to the history, unread, instead of a toast.
//!
//! The status line's battery segment is separate: the shell reads UPower
//! itself and colours the segment on its own thresholds (shell/Battery.qml).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::config::{BatteryConfig, CriticalAction};
use crate::notifications::{Incoming, Notifications, Source, Urgency};

/// How long after the critical warning the critical action runs, so there
/// is time to plug in.
pub const ACTION_GRACE: Duration = Duration::from_secs(60);

/// The battery as UPower last reported it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// The machine has a battery.
    pub present: bool,
    /// Running on the battery: not charging, full or waiting to charge.
    pub discharging: bool,
    /// Charge, 0 to 100.
    pub percent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Low,
    Critical,
}

/// What [`Watch::update`] asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Warn at this level, with the charge rounded to a whole percent.
    Warn(Level, u8),
    /// The battery charges again: the warning no longer applies.
    Withdraw,
    /// Start the critical action's grace period.
    Arm,
    /// Call off the critical action.
    Disarm,
}

/// The warning rules, without I/O.
#[derive(Debug)]
pub struct Watch {
    config: BatteryConfig,
    /// The highest level warned about in this discharge.
    warned: Option<Level>,
    /// The critical action is waiting for its grace period.
    armed: bool,
    last: Option<Reading>,
}

impl Watch {
    pub fn new(config: BatteryConfig) -> Self {
        Self {
            config,
            warned: None,
            armed: false,
            last: None,
        }
    }

    fn level(&self, percent: f64) -> Option<Level> {
        if percent <= f64::from(self.config.critical) {
            Some(Level::Critical)
        } else if percent <= f64::from(self.config.low) {
            Some(Level::Low)
        } else {
            None
        }
    }

    pub fn update(&mut self, reading: Reading) -> Vec<Step> {
        self.last = Some(reading);
        let mut steps = Vec::new();
        if !reading.present || !reading.discharging {
            // A new discharge starts when the battery runs down again.
            if self.warned.take().is_some() {
                steps.push(Step::Withdraw);
            }
            if std::mem::take(&mut self.armed) {
                steps.push(Step::Disarm);
            }
            return steps;
        }
        let Some(level) = self.level(reading.percent) else {
            return steps;
        };
        // Once per threshold: a reading that climbs back over it and falls
        // again (UPower's estimate wobbles) does not warn twice, and the
        // critical warning stands in for a low one it skipped.
        if self.warned.is_some_and(|w| w >= level) {
            return steps;
        }
        self.warned = Some(level);
        steps.push(Step::Warn(
            level,
            reading.percent.round().clamp(0.0, 100.0) as u8,
        ));
        if level == Level::Critical && self.config.critical_action != CriticalAction::None {
            self.armed = true;
            steps.push(Step::Arm);
        }
        steps
    }

    /// The grace period ran out: the action to take, if the battery is
    /// still discharging at or below the critical threshold.
    pub fn due(&mut self) -> Option<CriticalAction> {
        if !std::mem::take(&mut self.armed) {
            return None;
        }
        let last = self.last?;
        let still =
            last.present && last.discharging && self.level(last.percent) == Some(Level::Critical);
        still.then_some(self.config.critical_action)
    }
}

/// Suspends or hibernates the machine (logind in the daemon).
pub type Sleeper =
    Arc<dyn Fn(CriticalAction) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

fn warning(level: Level, percent: u8, action: CriticalAction) -> Incoming {
    let (summary, urgency, icon, body) = match level {
        Level::Low => (
            "Battery low",
            Urgency::Normal,
            "battery-low",
            format!("{percent}% left."),
        ),
        Level::Critical => (
            "Battery critical",
            Urgency::Critical,
            "battery-caution",
            match action {
                CriticalAction::None => format!("{percent}% left. Plug in now."),
                CriticalAction::Suspend => {
                    format!("{percent}% left. Suspending in a minute unless plugged in.")
                }
                CriticalAction::Hibernate => {
                    format!("{percent}% left. Hibernating in a minute unless plugged in.")
                }
            },
        ),
    };
    Incoming {
        app: "Battery".into(),
        summary: summary.into(),
        body,
        urgency,
        source: Source::System,
        app_icon: Some(icon.into()),
        ..Incoming::default()
    }
}

/// Turns `readings` into warnings through `router` until the readings end.
pub async fn run(
    config: BatteryConfig,
    router: Arc<Notifications>,
    mut readings: mpsc::Receiver<Reading>,
    sleeper: Sleeper,
) {
    let action = config.critical_action;
    let mut watch = Watch::new(config);
    // The warning up for this discharge: a critical one replaces the low
    // one, so the history holds one battery warning at a time.
    let mut shown: Option<u32> = None;
    let mut deadline: Option<Instant> = None;
    loop {
        let grace = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            reading = readings.recv() => {
                let Some(reading) = reading else { return };
                for step in watch.update(reading) {
                    match step {
                        Step::Warn(level, percent) => {
                            let mut n = warning(level, percent, action);
                            n.replaces = shown;
                            match router.notify(n, None) {
                                Ok(id) => shown = Some(id),
                                Err(err) => tracing::warn!("cannot warn about the battery: {}", err.message),
                            }
                            tracing::info!("battery at {percent}%: {level:?} warning");
                        }
                        Step::Withdraw => {
                            if let Some(id) = shown.take() {
                                router.withdraw(id);
                            }
                        }
                        Step::Arm => deadline = Some(Instant::now() + ACTION_GRACE),
                        Step::Disarm => {
                            tracing::info!("battery charging: critical action called off");
                            deadline = None;
                        }
                    }
                }
            }
            () = grace => {
                deadline = None;
                if let Some(action) = watch.due() {
                    tracing::warn!("battery critical: {action:?}");
                    sleeper(action).await;
                }
            }
        }
    }
}

/// UPower's battery, as the display device sums it up.
#[zbus::proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait Device {
    #[zbus(property)]
    fn is_present(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    /// 1 charging, 2 discharging, 3 empty, 4 fully charged, 5 pending
    /// charge, 6 pending discharge, 0 unknown.
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
}

/// Whether UPower's device `state` means running on the battery. Unknown
/// counts as not, so nothing warns (or suspends) on a guess.
pub fn discharging(state: u32) -> bool {
    matches!(state, 2 | 3 | 6)
}

/// Sends a [`Reading`] to `tx` at the start and on every change, for the
/// daemon's lifetime. Without UPower (or a system bus), it logs once and
/// returns: no battery warnings.
pub async fn follow_upower(tx: mpsc::Sender<Reading>) {
    if let Err(err) = follow(&tx).await {
        tracing::warn!("cannot follow the battery ({err}); no battery warnings");
    }
}

async fn follow(tx: &mpsc::Sender<Reading>) -> zbus::Result<()> {
    let connection = zbus::Connection::system().await?;
    let device = DeviceProxy::new(&connection).await?;
    // Subscribe before reading, so a change in between is not lost. The
    // values come from the proxy's cache, which the changes update.
    use futures_util::stream::select;
    let changes = select(
        select(
            device.receive_is_present_changed().await.map(|_| ()),
            device.receive_percentage_changed().await.map(|_| ()),
        ),
        device.receive_state_changed().await.map(|_| ()),
    );
    let read = || async {
        Ok::<_, zbus::Error>(Reading {
            present: device.is_present().await?,
            discharging: discharging(device.state().await?),
            percent: device.percentage().await?,
        })
    };
    let mut changes = std::pin::pin!(changes);
    let mut last = None;
    loop {
        match read().await {
            // Several properties often change at once.
            Ok(reading) if last != Some(reading) => {
                last = Some(reading);
                if tx.send(reading).await.is_err() {
                    return Ok(());
                }
            }
            Ok(_) => {}
            Err(err) => tracing::warn!("unreadable battery state: {err}"),
        }
        if changes.next().await.is_none() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::{json, Value};

    use super::*;
    use crate::state::StateHub;
    use crate::store::Store;

    fn config(action: CriticalAction) -> BatteryConfig {
        BatteryConfig {
            low: 20,
            critical: 10,
            critical_action: action,
        }
    }

    fn on_battery(percent: f64) -> Reading {
        Reading {
            present: true,
            discharging: true,
            percent,
        }
    }

    fn charging(percent: f64) -> Reading {
        Reading {
            discharging: false,
            ..on_battery(percent)
        }
    }

    #[test]
    fn warns_once_per_threshold_per_discharge() {
        let mut w = Watch::new(config(CriticalAction::None));
        assert_eq!(w.update(on_battery(50.0)), vec![]);
        assert_eq!(w.update(on_battery(20.0)), vec![Step::Warn(Level::Low, 20)]);
        assert_eq!(w.update(on_battery(19.0)), vec![]);
        // Wobbling back over the threshold and down again: still one.
        assert_eq!(w.update(on_battery(21.0)), vec![]);
        assert_eq!(w.update(on_battery(18.0)), vec![]);
        assert_eq!(
            w.update(on_battery(10.0)),
            vec![Step::Warn(Level::Critical, 10)]
        );
        assert_eq!(w.update(on_battery(5.0)), vec![]);
        // Plugging in withdraws it; the next discharge warns again.
        assert_eq!(w.update(charging(6.0)), vec![Step::Withdraw]);
        assert_eq!(w.update(charging(7.0)), vec![]);
        assert_eq!(
            w.update(on_battery(7.0)),
            vec![Step::Warn(Level::Critical, 7)]
        );
    }

    #[test]
    fn nothing_while_charging_or_without_a_battery() {
        let mut w = Watch::new(config(CriticalAction::Suspend));
        assert_eq!(w.update(charging(3.0)), vec![]);
        let none = Reading {
            present: false,
            discharging: true,
            percent: 0.0,
        };
        assert_eq!(w.update(none), vec![]);
        assert_eq!(w.due(), None);
    }

    #[test]
    fn starting_below_critical_skips_the_low_warning() {
        let mut w = Watch::new(config(CriticalAction::None));
        assert_eq!(
            w.update(on_battery(8.4)),
            vec![Step::Warn(Level::Critical, 8)]
        );
        assert_eq!(w.update(on_battery(8.0)), vec![]);
    }

    #[test]
    fn the_critical_action_waits_and_never_runs_while_charging() {
        let mut w = Watch::new(config(CriticalAction::Hibernate));
        assert_eq!(
            w.update(on_battery(9.0)),
            vec![Step::Warn(Level::Critical, 9), Step::Arm]
        );
        assert_eq!(w.due(), Some(CriticalAction::Hibernate));
        // Once.
        assert_eq!(w.due(), None);

        // Plugged in during the grace period: called off.
        w.update(charging(9.0));
        w.update(on_battery(9.0));
        assert_eq!(w.update(charging(9.0)), vec![Step::Withdraw, Step::Disarm]);
        assert_eq!(w.due(), None);

        // Even if the deadline fires before the disarm is seen.
        w.update(on_battery(9.0));
        w.last = Some(charging(9.0));
        assert_eq!(w.due(), None);
    }

    #[test]
    fn off_by_default() {
        let config = BatteryConfig::default();
        assert_eq!(config.critical_action, CriticalAction::None);
        let mut w = Watch::new(config);
        assert_eq!(
            w.update(on_battery(5.0)),
            vec![Step::Warn(Level::Critical, 5)]
        );
        assert_eq!(w.due(), None);
    }

    #[test]
    fn upower_states() {
        assert!(discharging(2) && discharging(3) && discharging(6));
        for state in [0, 1, 4, 5, 7] {
            assert!(!discharging(state));
        }
    }

    struct Fixture {
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        tx: mpsc::Sender<Reading>,
        slept: Arc<Mutex<Vec<CriticalAction>>>,
    }

    impl Fixture {
        fn new(action: CriticalAction) -> Self {
            let hub = Arc::new(StateHub::new());
            let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
            let (tx, rx) = mpsc::channel(8);
            let slept = Arc::new(Mutex::new(Vec::new()));
            let sleeper: Sleeper = {
                let slept = slept.clone();
                Arc::new(move |action| {
                    slept.lock().unwrap().push(action);
                    Box::pin(async {})
                })
            };
            tokio::spawn(run(config(action), router.clone(), rx, sleeper));
            Self {
                hub,
                router,
                tx,
                slept,
            }
        }

        async fn send(&self, reading: Reading) {
            self.tx.send(reading).await.unwrap();
            // Let the watch task take it.
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
        }

        fn part(&self) -> Value {
            self.hub.snapshot().parts["notifications"].clone()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn low_then_critical_is_one_notification_that_stays() {
        let f = Fixture::new(CriticalAction::None);
        f.send(on_battery(20.0)).await;
        let part = f.part();
        assert_eq!(part["history"].as_array().unwrap().len(), 1);
        assert_eq!(part["history"][0]["summary"], json!("Battery low"));
        assert_eq!(part["history"][0]["urgency"], json!("normal"));
        let id = part["toasts"][0].clone();
        assert_eq!(part["toastTimeouts"][id.to_string()], json!(4000));

        f.send(on_battery(10.0)).await;
        let part = f.part();
        // The critical warning replaced the low one, as a sticky toast.
        assert_eq!(part["history"].as_array().unwrap().len(), 1);
        assert_eq!(part["history"][0]["summary"], json!("Battery critical"));
        assert_eq!(part["history"][0]["body"], json!("10% left. Plug in now."));
        assert_eq!(part["toasts"], json!([id]));
        assert_eq!(part["toastTimeouts"][id.to_string()], Value::Null);
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(f.part()["toasts"], json!([id]));

        // Plugged in: withdrawn.
        f.send(charging(11.0)).await;
        assert_eq!(f.part()["history"], json!([]));
        assert_eq!(f.part()["toasts"], json!([]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_critical_warning_while_sharing_reaches_the_history() {
        let f = Fixture::new(CriticalAction::None);
        f.router.screencast(crate::notifications::Screencast::Started);
        f.send(on_battery(9.0)).await;
        let part = f.part();
        assert_eq!(part["toasts"], json!([]));
        assert_eq!(part["history"][0]["summary"], json!("Battery critical"));
        assert_eq!(part["unread"], json!(1));
    }

    #[tokio::test(start_paused = true)]
    async fn the_critical_action_runs_after_the_grace_unless_plugged_in() {
        let f = Fixture::new(CriticalAction::Suspend);
        f.send(on_battery(10.0)).await;
        assert_eq!(
            f.part()["history"][0]["body"],
            json!("10% left. Suspending in a minute unless plugged in.")
        );
        tokio::time::sleep(ACTION_GRACE - Duration::from_secs(1)).await;
        assert!(f.slept.lock().unwrap().is_empty());
        f.send(charging(10.0)).await;
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert!(f.slept.lock().unwrap().is_empty());

        f.send(on_battery(9.0)).await;
        tokio::time::sleep(ACTION_GRACE + Duration::from_secs(1)).await;
        assert_eq!(*f.slept.lock().unwrap(), vec![CriticalAction::Suspend]);
    }
}
