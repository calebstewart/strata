//! Power plugged in or unplugged (#420): the edge in the battery's readings
//! that plays `power-plug` or `power-unplug`, the same edge as the shell's
//! charging pill (`shell/osd/PowerState.qml`). Both read "plugged in" the
//! same way ([`crate::attention::battery::power`]): UPower's `OnBattery`
//! first, which flips with the cable, then the battery's state (charging,
//! full or pending charge), which can lag seconds behind it. So the sound
//! comes with the pill.
//!
//! UPower's Unknown state (the display device passes through it while it
//! recomputes) says nothing about the cable and is skipped. The first
//! reading after strata-core starts is only where things stand. After a
//! sleep signal ([`Plug::sleeping`], logind's `PrepareForSleep` both
//! ways), the first change only moves the baseline, however late UPower
//! re-reads the line power, so a cable plugged or pulled while asleep
//! makes no sound on waking (KDE bug 511455 is that mistake). `OnBattery`
//! and the battery's state may change at different moments on waking, but
//! either one alone reads as plugged in, so they make one change between
//! them, not two. That holds
//! for at most [`SETTLE`]. The baseline itself is kept: UPower sends
//! nothing on waking if nothing changed, and a real plug or unplug after
//! the window still sounds.
//!
//! This is the rule alone, without I/O; [`super::feed`] plays the sound.

use std::time::Duration;

use tokio::time::Instant;

use crate::attention::battery::Power;
use crate::notifications::sound::Event;

/// The longest a sleep signal keeps the next change silent: UPower's
/// reading after waking usually comes within seconds, on a slow embedded
/// controller later. A real plug or unplug this soon after waking (with
/// nothing changed while asleep) is silent too, the cost of the rule.
pub const SETTLE: Duration = Duration::from_secs(30);

/// See the module docs.
#[derive(Debug, Default)]
pub struct Plug {
    /// Where the power came from at the last known reading; `None` before
    /// the first one.
    last: Option<Power>,
    /// The next change before this is silent (after a sleep signal).
    quiet_until: Option<Instant>,
}

impl Plug {
    /// The sound a reading of `power` at `now` calls for, if any.
    pub fn reading(&mut self, power: Power, now: Instant) -> Option<Event> {
        if power == Power::Unknown {
            return None;
        }
        let was = self.last.replace(power)?;
        if was == power {
            return None;
        }
        if self.quiet_until.take().is_some_and(|q| now < q) {
            // What changed while asleep: only the new baseline.
            return None;
        }
        Some(match power {
            Power::Plugged => Event::PowerPlug,
            _ => Event::PowerUnplug,
        })
    }

    /// The machine is about to sleep, or woke, at `now`: the next change
    /// within [`SETTLE`] only moves the baseline. Both signals count, so a
    /// monotonic clock stopped while asleep, or a lost resume signal,
    /// changes nothing.
    pub fn sleeping(&mut self, now: Instant) {
        self.quiet_until = Some(now + SETTLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_only_after_a_first_reading() {
        let t = Instant::now();
        let mut p = Plug::default();
        // Starting plugged in, or on battery: nothing.
        assert_eq!(p.reading(Power::Plugged, t), None);
        assert_eq!(p.reading(Power::Plugged, t), None);
        assert_eq!(p.reading(Power::Battery, t), Some(Event::PowerUnplug));
        assert_eq!(p.reading(Power::Battery, t), None);
        // A blip through Unknown is neither.
        assert_eq!(p.reading(Power::Unknown, t), None);
        assert_eq!(p.reading(Power::Battery, t), None);
        assert_eq!(p.reading(Power::Unknown, t), None);
        assert_eq!(p.reading(Power::Plugged, t), Some(Event::PowerPlug));

        let mut p = Plug::default();
        assert_eq!(p.reading(Power::Unknown, t), None);
        assert_eq!(p.reading(Power::Battery, t), None);
        assert_eq!(p.reading(Power::Plugged, t), Some(Event::PowerPlug));
    }

    #[test]
    fn nothing_for_a_change_while_asleep() {
        let t = Instant::now();
        let mut p = Plug::default();
        p.reading(Power::Battery, t);
        p.sleeping(t);
        // Plugged in while asleep: the reading on waking is silent, before
        // logind's resume signal or after it.
        assert_eq!(p.reading(Power::Plugged, t + Duration::from_secs(1)), None);
        p.sleeping(t + Duration::from_secs(2));
        assert_eq!(p.reading(Power::Battery, t + Duration::from_secs(3)), None);
        // Only the first change: a real plug-in next sounds.
        assert_eq!(
            p.reading(Power::Plugged, t + Duration::from_secs(4)),
            Some(Event::PowerPlug)
        );
    }

    #[test]
    fn a_late_reading_on_waking_is_still_silent() {
        let t = Instant::now();
        let mut p = Plug::default();
        p.reading(Power::Battery, t);
        p.sleeping(t);
        p.sleeping(t + Duration::from_millis(10));
        // The percent changes first, on the old state: the window holds.
        assert_eq!(p.reading(Power::Battery, t + Duration::from_secs(2)), None);
        // UPower re-reads the line power seconds later.
        assert_eq!(p.reading(Power::Plugged, t + Duration::from_secs(9)), None);
        assert_eq!(
            p.reading(Power::Battery, t + Duration::from_secs(20)),
            Some(Event::PowerUnplug)
        );
    }

    #[test]
    fn a_wake_with_no_change_keeps_the_baseline() {
        let t = Instant::now();
        let mut p = Plug::default();
        p.reading(Power::Plugged, t);
        // Asleep and awake again, and UPower sends nothing (no change).
        p.sleeping(t);
        p.sleeping(t + Duration::from_millis(10));
        // The cable pulled a minute later still sounds.
        assert_eq!(
            p.reading(Power::Battery, t + Duration::from_secs(60)),
            Some(Event::PowerUnplug)
        );
    }
}
