//! Battery warnings: one notification when the battery falls to the low
//! threshold, and a critical one (a toast that stays until dismissed) at
//! the critical threshold, optionally followed by a suspend or hibernate.
//!
//! The charge comes from UPower's display device on the system bus, and
//! whether it is plugged in from UPower's `OnBattery` too ([`follow_upower`],
//! [`power`]). [`Watch`] decides, from each reading, what to say: nothing
//! while plugged in (or with no battery), and at most one warning per
//! threshold per discharge. Plugging in (line power, or charging, full or
//! about to charge) starts a new discharge, and withdraws the warning, which
//! no longer applies. A state UPower does not know, or a battery missing for
//! a moment, is no new discharge: the warning stands, but a pending
//! critical action is called off until the battery is back on battery. A
//! threshold of 0 is off.
//!
//! The critical action is off by default. When it is on, it runs
//! [`ACTION_GRACE`] after the critical warning, and only if the battery is
//! still on battery and at or below the critical threshold then: plugging
//! in meanwhile calls it off. It never runs while plugged in.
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
use crate::notifications::{sound, Incoming, Notifications, Source, Urgency};

/// How long after the critical warning the critical action runs, so there
/// is time to plug in.
pub const ACTION_GRACE: Duration = Duration::from_secs(60);

/// Where the power comes from, as UPower last reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    /// Running on the battery: `OnBattery`, and the battery discharging,
    /// empty or about to discharge.
    Battery,
    /// Plugged in: line power (not `OnBattery`), or the battery charging,
    /// full or about to charge. A weak charger whose battery still drains
    /// counts too, as for UPower's own warnings and the shell's.
    Plugged,
    /// No battery, or UPower does not know (state 0, which the display
    /// device passes through while it recomputes).
    Unknown,
}

/// The battery as UPower last reported it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub power: Power,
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
    /// The critical action ran in this discharge.
    acted: bool,
    last: Option<Reading>,
}

impl Watch {
    pub fn new(config: BatteryConfig) -> Self {
        Self {
            config,
            warned: None,
            armed: false,
            acted: false,
            last: None,
        }
    }

    /// A threshold of 0 is off, even for a battery reading 0%.
    fn level(&self, percent: f64) -> Option<Level> {
        let at = |threshold: u8| threshold > 0 && percent <= f64::from(threshold);
        if at(self.config.critical) {
            Some(Level::Critical)
        } else if at(self.config.low) {
            Some(Level::Low)
        } else {
            None
        }
    }

    pub fn update(&mut self, reading: Reading) -> Vec<Step> {
        self.last = Some(reading);
        let mut steps = Vec::new();
        match reading.power {
            Power::Battery => {}
            Power::Plugged => {
                // Only a real plug-in ends the discharge: the next one
                // warns again.
                self.acted = false;
                if self.warned.take().is_some() {
                    steps.push(Step::Withdraw);
                }
                if std::mem::take(&mut self.armed) {
                    steps.push(Step::Disarm);
                }
                return steps;
            }
            Power::Unknown => {
                // Not a new discharge: the warning stands and is not
                // repeated. Nothing suspends on a guess, though; back on
                // battery, the action is armed again.
                if std::mem::take(&mut self.armed) {
                    steps.push(Step::Disarm);
                }
                return steps;
            }
        }
        let Some(level) = self.level(reading.percent) else {
            return steps;
        };
        // Once per threshold: a reading that climbs back over it and falls
        // again (UPower's estimate wobbles) does not warn twice, and the
        // critical warning stands in for a low one it skipped.
        if self.warned.is_none_or(|w| w < level) {
            self.warned = Some(level);
            steps.push(Step::Warn(
                level,
                reading.percent.round().clamp(0.0, 100.0) as u8,
            ));
        }
        if level == Level::Critical
            && self.config.critical_action != CriticalAction::None
            && !self.armed
            && !self.acted
        {
            self.armed = true;
            steps.push(Step::Arm);
        }
        steps
    }

    /// The grace period ran out: the action to take, if the battery is
    /// still on battery at or below the critical threshold. It runs once
    /// per discharge.
    pub fn due(&mut self) -> Option<CriticalAction> {
        if !std::mem::take(&mut self.armed) {
            return None;
        }
        let last = self.last?;
        let still =
            last.power == Power::Battery && self.level(last.percent) == Some(Level::Critical);
        self.acted = still;
        still.then_some(self.config.critical_action)
    }
}

/// Suspends or hibernates the machine (logind in the daemon).
pub type Sleeper =
    Arc<dyn Fn(CriticalAction) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A warning, with the sound named for its level (#420): `battery-low` or
/// `battery-caution` by default, falling back to the notification sound;
/// none when that event's sound is off.
fn warning(
    level: Level,
    percent: u8,
    action: CriticalAction,
    sounds: &sound::Settings,
) -> Incoming {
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
    let event = match level {
        Level::Low => sound::Event::BatteryLow,
        Level::Critical => sound::Event::BatteryCritical,
    };
    Incoming {
        app: "Battery".into(),
        summary: summary.into(),
        body,
        urgency,
        source: Source::System,
        app_icon: Some(icon.into()),
        sound: sounds.named(event),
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
                            let mut n = warning(level, percent, action, &router.sound());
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

/// UPower itself, for its `OnBattery`: whether the machine runs on battery
/// power (no line power online). It flips as soon as the cable does.
#[zbus::proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait Manager {
    #[zbus(property)]
    fn on_battery(&self) -> zbus::Result<bool>;
}

/// Where the power comes from, from the battery's `IsPresent` and `State`
/// and UPower's `OnBattery` (`None` if it could not be read): the charging
/// pill's rule (`pluggedIn` in shell/Battery.qml).
///
/// `OnBattery` comes first. On plugging in it flips at once, while the
/// battery's state stays discharging (or pending) until the battery reports
/// charging, seconds later; above the charge limit (#244) a plugged-in
/// battery may read discharging for good. Charging, full or pending charge
/// count as plugged in too, should `OnBattery` be missing or lag. No
/// battery, or a state UPower does not know, is Unknown whatever the line
/// power says, as the pill skips those readings.
pub fn power(present: bool, state: u32, on_battery: Option<bool>) -> Power {
    match state {
        _ if !present => Power::Unknown,
        1..=6 if on_battery == Some(false) => Power::Plugged,
        1 | 4 | 5 => Power::Plugged,
        2 | 3 | 6 => Power::Battery,
        _ => Power::Unknown,
    }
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
    let manager = ManagerProxy::new(&connection).await?;
    // Subscribe before reading, so a change in between is not lost. The
    // values come from the proxies' caches, which the changes update.
    use futures_util::stream::select;
    let changes = select(
        select(
            select(
                device.receive_is_present_changed().await.map(|_| ()),
                device.receive_percentage_changed().await.map(|_| ()),
            ),
            device.receive_state_changed().await.map(|_| ()),
        ),
        manager.receive_on_battery_changed().await.map(|_| ()),
    );
    let read = || async {
        // An unreadable OnBattery leaves the battery's state to decide.
        let on_battery = manager.on_battery().await.ok();
        Ok::<_, zbus::Error>(Reading {
            power: power(
                device.is_present().await?,
                device.state().await?,
                on_battery,
            ),
            // 0 to 100 on the bus, as UPower's interface says. (Quickshell's
            // wrapper, which shell/Battery.qml reads, gives 0 to 1; scaling
            // here as it does would read a real 1% as 100%.)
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
            power_saver: 20,
        }
    }

    fn on_battery(percent: f64) -> Reading {
        Reading {
            power: Power::Battery,
            percent,
        }
    }

    fn charging(percent: f64) -> Reading {
        Reading {
            power: Power::Plugged,
            percent,
        }
    }

    fn unknown(percent: f64) -> Reading {
        Reading {
            power: Power::Unknown,
            percent,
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
        assert_eq!(w.update(unknown(0.0)), vec![]);
        assert_eq!(w.due(), None);
    }

    #[test]
    fn zero_turns_a_threshold_off() {
        let mut w = Watch::new(BatteryConfig {
            low: 0,
            critical: 0,
            critical_action: CriticalAction::Hibernate,
            power_saver: 0,
        });
        // UPower's "empty" state at 0% is on battery.
        assert_eq!(w.update(on_battery(0.0)), vec![]);
        assert_eq!(w.due(), None);

        let mut w = Watch::new(BatteryConfig {
            low: 20,
            critical: 0,
            critical_action: CriticalAction::Suspend,
            power_saver: 0,
        });
        assert_eq!(w.update(on_battery(0.0)), vec![Step::Warn(Level::Low, 0)]);
        assert_eq!(w.due(), None);
    }

    #[test]
    fn an_unknown_blip_is_not_a_new_discharge() {
        let mut w = Watch::new(config(CriticalAction::Suspend));
        assert_eq!(w.update(on_battery(15.0)), vec![Step::Warn(Level::Low, 15)]);
        // The display device passes through state 0, or loses the battery
        // for a moment: the warning stands and is not repeated.
        assert_eq!(w.update(unknown(15.0)), vec![]);
        assert_eq!(w.update(on_battery(15.0)), vec![]);
        assert_eq!(
            w.update(on_battery(9.0)),
            vec![Step::Warn(Level::Critical, 9), Step::Arm]
        );
        // Unknown calls the action off, and back on battery arms it again
        // without warning again.
        assert_eq!(w.update(unknown(9.0)), vec![Step::Disarm]);
        assert_eq!(w.due(), None);
        assert_eq!(w.update(on_battery(9.0)), vec![Step::Arm]);
        assert_eq!(w.update(on_battery(8.0)), vec![]);
        assert_eq!(w.due(), Some(CriticalAction::Suspend));
        // Once per discharge, even after a blip.
        w.update(unknown(8.0));
        assert_eq!(w.update(on_battery(8.0)), vec![]);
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
    fn warnings_name_their_sounds() {
        use crate::notifications::sound::Hint;
        let s = sound::Settings::default();
        let low = warning(Level::Low, 9, CriticalAction::None, &s);
        assert!(matches!(low.sound, Hint::Named { name: Some(n), .. } if n == "battery-low"));
        let critical = warning(Level::Critical, 4, CriticalAction::None, &s);
        assert!(
            matches!(critical.sound, Hint::Named { name: Some(n), .. } if n == "battery-caution")
        );
        let mut off = sound::Settings::default();
        off.events.battery_critical.enable = false;
        let critical = warning(Level::Critical, 4, CriticalAction::None, &off);
        assert!(matches!(critical.sound, Hint::Silent));
    }

    #[test]
    fn upower_states() {
        // Without OnBattery, or on battery: the battery's state decides.
        for on_battery in [None, Some(true)] {
            for state in [2, 3, 6] {
                assert_eq!(power(true, state, on_battery), Power::Battery);
            }
            for state in [1, 4, 5] {
                assert_eq!(power(true, state, on_battery), Power::Plugged);
            }
        }
        for on_battery in [None, Some(true), Some(false)] {
            assert_eq!(power(true, 0, on_battery), Power::Unknown);
            assert_eq!(power(true, 7, on_battery), Power::Unknown);
            assert_eq!(power(false, 2, on_battery), Power::Unknown);
            assert_eq!(power(false, 1, on_battery), Power::Unknown);
        }
    }

    #[test]
    fn line_power_counts_before_the_battery_charges() {
        // Just plugged in: OnBattery is false while the battery still reads
        // discharging, then pending charge, then charging.
        for state in [2, 6, 5, 1, 4] {
            assert_eq!(power(true, state, Some(false)), Power::Plugged);
        }
        // Held above the charge limit: plugged in, reading discharging.
        assert_eq!(power(true, 2, Some(false)), Power::Plugged);
        // Just unplugged: OnBattery is true while the battery still reads
        // charging. Plugged until the state follows, as the pill.
        assert_eq!(power(true, 1, Some(true)), Power::Plugged);
        assert_eq!(power(true, 2, Some(true)), Power::Battery);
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
        f.router
            .screencast(crate::notifications::Screencast::Started);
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
