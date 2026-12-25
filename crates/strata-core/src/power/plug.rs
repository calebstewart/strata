//! Power plugged in or unplugged (#420): the edge in the battery's readings
//! that plays `power-plug` or `power-unplug`, the same edge as the shell's
//! charging pill (`shell/osd/PowerState.qml`).
//!
//! UPower's Unknown state (the display device passes through it while it
//! recomputes) says nothing about the cable and is skipped. The first
//! reading after strata-core starts is only where things stand. Around
//! sleep ([`Plug::sleeping`], on logind's `PrepareForSleep` both ways) a
//! change only moves the baseline for [`SETTLE`], so a cable plugged or
//! pulled while asleep makes no sound on waking (KDE bug 511455 is that
//! mistake). The baseline itself is kept: UPower sends nothing on waking
//! if nothing changed, and the next real plug or unplug still sounds.
//!
//! This is the rule alone, without I/O; [`super::feed`] plays the sound.

use std::time::Duration;

use tokio::time::Instant;

use crate::attention::battery::Power;
use crate::notifications::sound::Event;

/// How long after a sleep signal a change in the power only moves the
/// baseline: UPower's reading after waking comes within a second or two.
pub const SETTLE: Duration = Duration::from_secs(5);

/// See the module docs.
#[derive(Debug, Default)]
pub struct Plug {
    /// Where the power came from at the last known reading; `None` before
    /// the first one.
    last: Option<Power>,
    /// Changes before this are silent (around sleep).
    quiet_until: Option<Instant>,
}

impl Plug {
    /// The sound a reading of `power` at `now` calls for, if any.
    pub fn reading(&mut self, power: Power, now: Instant) -> Option<Event> {
        if power == Power::Unknown {
            return None;
        }
        let was = self.last.replace(power)?;
        if was == power || self.quiet_until.is_some_and(|q| now < q) {
            return None;
        }
        Some(match power {
            Power::Plugged => Event::PowerPlug,
            _ => Event::PowerUnplug,
        })
    }

    /// The machine is about to sleep, or woke, at `now`: for [`SETTLE`], a
    /// change only moves the baseline. Both signals count, so a monotonic
    /// clock stopped while asleep, or a lost resume signal, changes nothing.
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
        assert_eq!(p.reading(Power::Plugged, t + SETTLE / 4), None);
        p.sleeping(t + SETTLE / 2);
        assert_eq!(p.reading(Power::Battery, t + SETTLE), None);
        assert_eq!(p.reading(Power::Plugged, t + SETTLE), None);
        // Then a real unplug sounds.
        assert_eq!(
            p.reading(Power::Battery, t + SETTLE * 2),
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
