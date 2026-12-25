//! Power saver at low battery (#412): on battery at or below the threshold,
//! switch to power saver, and go back to the profile before it on plugging
//! in or once the charge is [`HYSTERESIS`] points above the threshold.
//!
//! The rule acts on changes, not on every reading, so a profile picked by
//! hand after the switch is kept: [`AutoSaver::armed`] says a switch may
//! happen, and only a plug-in or unplug, or the charge climbing back past
//! the threshold and the hysteresis, arms it again. A switch disarms it, as
//! does finding power saver already on (then nothing is restored either).
//! It starts armed, so starting (or logging in) already low switches.
//!
//! [`AutoSaver::restore`] is the profile to go back to while the switch
//! holds. Any other profile than power saver showing up meanwhile (the
//! tile, the palette, another app or GNOME's settings) is the user's
//! choice: nothing is restored then. Both are kept in the store by
//! [`super::PowerService`], so a restart in between neither strands power
//! saver nor overrides a choice. UPower's Unknown state (and no battery)
//! changes nothing, as for the battery warnings.
//!
//! This is the rule alone, without I/O; the service sets the profiles.

use crate::attention::battery::{Power, Reading};

use super::POWER_SAVER;

/// How far above the threshold the charge has to climb to count as
/// recovered: well clear of the display device's wobble of a point or so.
pub const HYSTERESIS: f64 = 5.0;

/// What [`AutoSaver::reading`] asks of the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Set power saver (the profile in use is kept in `restore`).
    Switch,
    /// Set power saver again, `restore` already kept: a daemon back on
    /// another profile, or a restart, while still low. A failure keeps
    /// `restore` and tries again at the next reading.
    Again,
    /// Set this profile back, because of `Why`.
    Restore(String, Why),
}

/// Why a profile is restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Plugged,
    Recovered,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AutoSaver {
    /// The percentage; 0 is off (nothing switches, a pending restore still
    /// happens).
    threshold: u8,
    /// The profile to go back to while the switch holds.
    pub restore: Option<String>,
    /// A switch may happen.
    pub armed: bool,
    /// The last reading with a known power source.
    last: Option<Reading>,
    /// Look again at the next reading whether power saver should be set
    /// for a kept `restore` (after a start, or a failed [`Act::Again`]).
    recheck: bool,
}

impl AutoSaver {
    pub fn new(threshold: u8, restore: Option<String>, armed: bool) -> Self {
        Self {
            threshold,
            restore,
            armed,
            last: None,
            recheck: true,
        }
    }

    /// On battery at or below the threshold, as last read.
    pub fn low(&self) -> bool {
        self.last.is_some_and(|r| self.is_low(r))
    }

    fn is_low(&self, r: Reading) -> bool {
        self.threshold > 0 && r.power == Power::Battery && r.percent <= f64::from(self.threshold)
    }

    /// Why the last reading asks for the profile back, if it does.
    fn back(&self) -> Option<Why> {
        let r = self.last?;
        if r.power == Power::Plugged {
            Some(Why::Plugged)
        } else if r.percent >= f64::from(self.threshold) + HYSTERESIS {
            Some(Why::Recovered)
        } else {
            None
        }
    }

    /// A failed [`Act::Again`]: try at the next reading.
    pub fn again_failed(&mut self) {
        self.recheck = true;
    }

    /// A reading from UPower, with the profile in use (None without
    /// power-profiles-daemon) and whether it offers power saver.
    pub fn reading(&mut self, r: Reading, active: Option<&str>, saver: bool) -> Option<Act> {
        if r.power == Power::Unknown {
            return None;
        }
        let was = self.last.replace(r);
        if was.is_some_and(|w| w.power != r.power) {
            self.armed = true;
        }
        if let Some(why) = self.back() {
            if why == Why::Recovered {
                self.armed = true;
            }
            let back = self.restore.clone()?;
            // `restore` is cleared once the profile is set (the service's
            // part), so a failure, or the daemon away, tries again.
            return match active {
                Some(POWER_SAVER) => Some(Act::Restore(back, why)),
                Some(other) if !other.is_empty() => {
                    // Moved meanwhile (a notice missed): nothing over it.
                    self.restore = None;
                    None
                }
                _ => None,
            };
        }
        if std::mem::take(&mut self.recheck) {
            let held = active.filter(|a| !a.is_empty() && *a != POWER_SAVER);
            if self.restore.is_some() && held.is_some() && saver && self.low() {
                return Some(Act::Again);
            }
        }
        self.low_now(active, saver)
    }

    /// The profile was set back: nothing is held any more.
    pub fn restored(&mut self) {
        self.restore = None;
    }

    /// Switches if low, armed and nothing is held already.
    fn low_now(&mut self, active: Option<&str>, saver: bool) -> Option<Act> {
        if !self.armed || self.restore.is_some() || !self.low() {
            return None;
        }
        // Without the daemon (or power saver), nothing yet: armed, it acts
        // at the next reading once there is one.
        let active = active.filter(|a| !a.is_empty())?;
        if !saver {
            return None;
        }
        self.armed = false;
        if active == POWER_SAVER {
            return None;
        }
        self.restore = Some(active.to_owned());
        Some(Act::Switch)
    }

    /// The profile in use changed to `active` (as power-profiles-daemon
    /// reports it, or as picked through strata). `returned` is a daemon
    /// that was away: its profile is no one's choice, and power saver is
    /// set again if still low. Otherwise anything but power saver while
    /// the switch holds is the user's choice, and wins.
    ///
    /// A daemon found before the first battery reading (strata-core just
    /// started) is decided at that reading instead.
    pub fn profile(&mut self, active: &str, returned: bool, saver: bool) -> Option<Act> {
        let back = self.restore.clone().filter(|_| !active.is_empty())?;
        if returned {
            if self.last.is_none() {
                self.recheck = true;
                return None;
            }
            if active == POWER_SAVER {
                return self.back().map(|why| Act::Restore(back, why));
            }
            if self.low() && saver {
                return Some(Act::Again);
            }
        }
        if active == POWER_SAVER {
            return None;
        }
        tracing::info!("power profile {active} picked while on power saver for the battery: kept");
        self.restore = None;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: f64) -> Reading {
        Reading {
            power: Power::Battery,
            percent,
        }
    }

    fn plugged(percent: f64) -> Reading {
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

    fn fresh() -> AutoSaver {
        AutoSaver::new(20, None, true)
    }

    const BAL: Option<&str> = Some("balanced");
    const SAVER: Option<&str> = Some(POWER_SAVER);

    #[test]
    fn switches_at_the_threshold_and_restores_on_plugging_in() {
        let mut a = fresh();
        assert_eq!(a.reading(battery(40.0), BAL, true), None);
        assert_eq!(a.reading(battery(21.0), BAL, true), None);
        assert_eq!(a.reading(battery(20.0), BAL, true), Some(Act::Switch));
        assert_eq!(a.restore.as_deref(), Some("balanced"));
        assert!(!a.armed);
        // Once: lower readings do nothing more.
        assert_eq!(a.reading(battery(19.0), SAVER, true), None);
        assert_eq!(a.reading(battery(12.0), SAVER, true), None);
        assert_eq!(
            a.reading(plugged(12.0), SAVER, true),
            Some(Act::Restore("balanced".into(), Why::Plugged))
        );
        assert!(a.armed);
        a.restored();
        assert_eq!(a.restore, None);
    }

    #[test]
    fn a_wobble_neither_restores_nor_switches_again() {
        let mut a = fresh();
        a.reading(battery(30.0), Some("performance"), true);
        assert_eq!(
            a.reading(battery(20.0), Some("performance"), true),
            Some(Act::Switch)
        );
        // Within the hysteresis: held.
        assert_eq!(a.reading(battery(24.0), SAVER, true), None);
        assert_eq!(a.reading(battery(20.0), SAVER, true), None);
        // Recovered on battery: restored, and armed for the next fall.
        assert_eq!(
            a.reading(battery(25.0), SAVER, true),
            Some(Act::Restore("performance".into(), Why::Recovered))
        );
        a.restored();
        assert_eq!(
            a.reading(battery(20.0), Some("performance"), true),
            Some(Act::Switch)
        );
    }

    #[test]
    fn the_users_pick_wins_until_the_next_plug_or_recovery() {
        let mut a = fresh();
        a.reading(battery(25.0), BAL, true);
        assert_eq!(a.reading(battery(20.0), BAL, true), Some(Act::Switch));
        assert_eq!(a.profile("performance", false, true), None);
        assert_eq!(a.restore, None);
        // Not overridden again while low, wobble or not.
        assert_eq!(a.reading(battery(18.0), Some("performance"), true), None);
        assert_eq!(a.reading(battery(22.0), Some("performance"), true), None);
        assert_eq!(a.reading(battery(17.0), Some("performance"), true), None);
        // Plugging in restores nothing (there is nothing to restore)...
        assert_eq!(a.reading(plugged(17.0), Some("performance"), true), None);
        // ...and unplugging while low switches again.
        assert_eq!(
            a.reading(battery(17.0), Some("performance"), true),
            Some(Act::Switch)
        );
    }

    #[test]
    fn a_pick_of_power_saver_itself_changes_nothing() {
        let mut a = fresh();
        a.reading(battery(20.0), BAL, true);
        assert_eq!(a.profile(POWER_SAVER, false, true), None);
        assert_eq!(a.restore.as_deref(), Some("balanced"));
    }

    #[test]
    fn already_on_power_saver_does_nothing_and_restores_nothing() {
        let mut a = fresh();
        a.reading(battery(50.0), SAVER, true);
        assert_eq!(a.reading(battery(20.0), SAVER, true), None);
        assert!(!a.armed);
        assert_eq!(a.restore, None);
        assert_eq!(a.reading(plugged(20.0), SAVER, true), None);
    }

    #[test]
    fn unplugging_already_low_switches() {
        let mut a = fresh();
        a.reading(plugged(15.0), BAL, true);
        assert_eq!(a.reading(battery(15.0), BAL, true), Some(Act::Switch));
    }

    #[test]
    fn starting_low_switches() {
        let mut a = fresh();
        assert_eq!(a.reading(battery(12.0), BAL, true), Some(Act::Switch));
    }

    #[test]
    fn starting_disarmed_from_the_store_waits() {
        let mut a = AutoSaver::new(20, None, false);
        assert_eq!(a.reading(battery(12.0), Some("performance"), true), None);
        assert_eq!(a.reading(plugged(12.0), Some("performance"), true), None);
        assert_eq!(
            a.reading(battery(12.0), Some("performance"), true),
            Some(Act::Switch)
        );
    }

    #[test]
    fn a_restore_kept_across_a_restart_still_happens() {
        let mut a = AutoSaver::new(20, Some("balanced".into()), false);
        assert_eq!(a.reading(battery(14.0), SAVER, true), None);
        assert_eq!(
            a.reading(plugged(14.0), SAVER, true),
            Some(Act::Restore("balanced".into(), Why::Plugged))
        );
    }

    #[test]
    fn unknown_readings_change_nothing() {
        let mut a = fresh();
        a.reading(battery(25.0), BAL, true);
        assert_eq!(a.reading(unknown(10.0), BAL, true), None);
        assert_eq!(a.reading(battery(20.0), BAL, true), Some(Act::Switch));
        // A blip through Unknown is no plug-in.
        assert_eq!(a.reading(unknown(20.0), SAVER, true), None);
        assert_eq!(a.reading(battery(20.0), SAVER, true), None);
        assert_eq!(a.restore.as_deref(), Some("balanced"));
    }

    #[test]
    fn without_the_daemon_or_power_saver_nothing() {
        let mut a = fresh();
        assert_eq!(a.reading(battery(10.0), None, false), None);
        assert!(a.armed);
        assert_eq!(a.reading(battery(9.0), BAL, false), None);
        assert!(a.armed);
        // The daemon shows up: the next reading switches.
        assert_eq!(a.reading(battery(9.0), BAL, true), Some(Act::Switch));
    }

    #[test]
    fn zero_is_off() {
        let mut a = AutoSaver::new(0, None, true);
        assert_eq!(a.reading(battery(0.0), BAL, true), None);
        assert_eq!(a.reading(battery(3.0), BAL, true), None);
    }

    #[test]
    fn a_daemon_back_on_another_profile_while_low_is_switched_again() {
        let mut a = fresh();
        a.reading(battery(20.0), BAL, true);
        assert_eq!(a.profile("balanced", true, true), Some(Act::Again));
        assert_eq!(a.restore.as_deref(), Some("balanced"));
        // Not low any more (plugged): nothing to set, and not a user pick
        // either; the plug-in restores.
        let mut a = fresh();
        a.reading(battery(20.0), BAL, true);
        assert_eq!(a.profile("balanced", false, true), None);
        assert_eq!(a.restore, None);
    }

    #[test]
    fn restore_skipped_when_the_profile_already_moved() {
        // Missed the change notice (a reading arrives first): plugged with
        // another profile in use restores nothing over it.
        let mut a = fresh();
        a.reading(battery(20.0), BAL, true);
        assert_eq!(a.reading(plugged(20.0), Some("performance"), true), None);
        assert_eq!(a.restore, None);
    }

    #[test]
    fn a_restore_waits_for_the_daemon_and_a_failure_keeps_it() {
        let mut a = fresh();
        a.reading(battery(20.0), BAL, true);
        // Plugged in while the daemon is away: kept.
        assert_eq!(a.reading(plugged(20.0), None, false), None);
        assert_eq!(a.restore.as_deref(), Some("balanced"));
        // Back on power saver: restored at once.
        assert_eq!(
            a.profile(POWER_SAVER, true, true),
            Some(Act::Restore("balanced".into(), Why::Plugged))
        );
        // The call failed (restored() not called): the next reading asks
        // again.
        assert_eq!(
            a.reading(plugged(21.0), SAVER, true),
            Some(Act::Restore("balanced".into(), Why::Plugged))
        );
    }

    #[test]
    fn a_daemon_found_before_the_first_reading_is_decided_at_it() {
        // Restarted while holding power saver; the daemon now says
        // balanced and reports before UPower.
        let mut a = AutoSaver::new(20, Some("performance".into()), false);
        assert_eq!(a.profile("balanced", true, true), None);
        assert_eq!(a.restore.as_deref(), Some("performance"));
        assert_eq!(a.reading(battery(14.0), BAL, true), Some(Act::Again));
        assert_eq!(a.restore.as_deref(), Some("performance"));
        // Only once: a later pick is the user's.
        assert_eq!(a.profile("balanced", false, true), None);
        assert_eq!(a.restore, None);

        // Not low at that reading (and not back yet): kept, and the
        // plug-in finds it moved, so nothing is set over it.
        let mut a = AutoSaver::new(20, Some("performance".into()), false);
        a.profile("balanced", true, true);
        assert_eq!(a.reading(battery(22.0), BAL, true), None);
        assert_eq!(a.reading(plugged(22.0), BAL, true), None);
        assert_eq!(a.restore, None);
    }
}
