//! The chain's rules, as a state machine with no bus and no Wayland: events
//! in, actions out.
//!
//! Each enabled step has its own idle notification (`ext_idle_notifier_v1`,
//! version 1, which Hyprland holds back while a Wayland idle inhibitor
//! counts). When one fires, the step runs unless logind blocks it: an `idle`
//! block holds every step, a `sleep` block holds suspend. A step whose time
//! comes while blocked does not run, with one exception: suspend waits
//! (`suspend_waiting`) and runs as soon as nothing blocks it, if the session
//! is still idle, so a refused suspend comes back. When an `idle` block
//! clears, the notifications are made again and the count starts over, so a
//! video that ends does not lock the screen that second. Not while idled
//! has the screens off, though: nobody is there to see a step run, and the
//! screens-off notification has to stay idled so that the next input turns
//! them on (a new notification is not idled, so it would never say
//! `resumed`). Then the steps that are due and have not run, run.
//!
//! Only input (`resumed`), a wake and `SimulateUserActivity` turn the
//! screens on: making the notifications again does not.
//!
//! idled has no rules of its own for a locked session: each holder decides
//! what it holds while locked (keep awake swaps `idle` for `sleep`, an app's
//! idle-only inhibitor is let go).

/// A step of the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Lock,
    ScreensOff,
    Suspend,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Lock, Step::ScreensOff, Step::Suspend];

    /// Its name on the bus (`Step`).
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Lock => "lock",
            Step::ScreensOff => "screens-off",
            Step::Suspend => "suspend",
        }
    }

    fn index(self) -> usize {
        match self {
            Step::Lock => 0,
            Step::ScreensOff => 1,
            Step::Suspend => 2,
        }
    }
}

/// What the daemon does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Lock,
    ScreensOff,
    ScreensOn,
    Suspend,
    /// Destroy the notifications and make them again: the count starts over.
    Recreate,
}

#[derive(Debug, Default)]
pub struct Policy {
    /// Which notifications are idled now.
    idled: [bool; 3],
    blocked_idle: bool,
    blocked_sleep: bool,
    /// The last step run this idle stretch.
    ran: Option<Step>,
    /// The steps run this idle stretch.
    done: [bool; 3],
    /// idled turned the screens off, and has not turned them on.
    screens_off: bool,
    suspend_waiting: bool,
}

/// What the state bus interface shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    pub step: String,
    pub suspend_waiting: bool,
    pub blocked: Vec<String>,
}

impl Policy {
    pub fn shown(&self) -> Shown {
        let mut blocked = Vec::new();
        if self.blocked_idle {
            blocked.push("idle".to_owned());
        }
        if self.blocked_sleep {
            blocked.push("sleep".to_owned());
        }
        Shown {
            step: self.ran.map(|s| s.as_str().to_owned()).unwrap_or_default(),
            suspend_waiting: self.suspend_waiting,
            blocked,
        }
    }

    /// `step`'s notification fired.
    pub fn idled(&mut self, step: Step) -> Vec<Action> {
        self.idled[step.index()] = true;
        match step {
            Step::Suspend => self.try_suspend(),
            _ if !self.blocked_idle => self.run(step),
            _ => Vec::new(),
        }
    }

    fn run(&mut self, step: Step) -> Vec<Action> {
        self.ran = Some(step);
        self.done[step.index()] = true;
        match step {
            Step::Lock => vec![Action::Lock],
            Step::ScreensOff => {
                self.screens_off = true;
                vec![Action::ScreensOff]
            }
            Step::Suspend => vec![Action::Suspend],
        }
    }

    /// `step`'s notification resumed: there was input (or an inhibitor came).
    pub fn resumed(&mut self, step: Step) -> Vec<Action> {
        self.idled[step.index()] = false;
        self.done[step.index()] = false;
        let mut actions = Vec::new();
        if step == Step::ScreensOff && self.screens_off {
            self.screens_off = false;
            actions.push(Action::ScreensOn);
        }
        if step == Step::Suspend {
            self.suspend_waiting = false;
        }
        if !self.idled.iter().any(|i| *i) {
            self.ran = None;
        }
        actions
    }

    /// logind's `BlockInhibited` now.
    pub fn blocks(&mut self, idle: bool, sleep: bool) -> Vec<Action> {
        let cleared_idle = self.blocked_idle && !idle;
        self.blocked_idle = idle;
        self.blocked_sleep = sleep;
        if cleared_idle && !self.screens_off {
            return vec![Action::Recreate];
        }
        if cleared_idle {
            // The screens are off: run what came due behind the block.
            let mut actions = Vec::new();
            for step in [Step::Lock, Step::ScreensOff] {
                if self.idled[step.index()] && !self.done[step.index()] {
                    actions.extend(self.run(step));
                }
            }
            if self.idled[Step::Suspend.index()] && !self.done[Step::Suspend.index()] {
                actions.extend(self.try_suspend());
            }
            return actions;
        }
        if self.suspend_waiting && self.idled[Step::Suspend.index()] {
            return self.try_suspend();
        }
        Vec::new()
    }

    /// The notifications are new (made again, or a new connection): none is
    /// idled. It turns nothing on: whatever asked for them (input, a wake)
    /// already did, a cleared block never asks while the screens are off,
    /// and a new connection is a new compositor, whose screens are on.
    pub fn recreated(&mut self) -> Vec<Action> {
        self.idled = [false; 3];
        self.done = [false; 3];
        self.ran = None;
        self.suspend_waiting = false;
        self.screens_off = false;
        Vec::new()
    }

    /// The machine woke: the screens come on and the count starts over, so
    /// a machine woken without input suspends again.
    pub fn woke(&mut self) -> Vec<Action> {
        self.screens_off = false;
        vec![Action::ScreensOn, Action::Recreate]
    }

    /// `SimulateUserActivity` (unlocked only; dbus.rs): as if there were
    /// input.
    pub fn activity(&mut self) -> Vec<Action> {
        if std::mem::take(&mut self.screens_off) {
            vec![Action::ScreensOn, Action::Recreate]
        } else {
            vec![Action::Recreate]
        }
    }

    fn try_suspend(&mut self) -> Vec<Action> {
        if self.blocked_idle || self.blocked_sleep {
            self.suspend_waiting = true;
            return Vec::new();
        }
        self.suspend_waiting = false;
        self.run(Step::Suspend)
    }
}

/// logind's `BlockInhibited` ("idle:sleep:shutdown"): whether it blocks
/// idle, and sleep.
pub fn parse_blocked(value: &str) -> (bool, bool) {
    let has = |what: &str| value.split(':').any(|w| w == what);
    (has("idle"), has("sleep"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chain_runs_in_order_and_input_brings_the_screens_back() {
        let mut p = Policy::default();
        assert_eq!(p.idled(Step::Lock), vec![Action::Lock]);
        assert_eq!(p.shown().step, "lock");
        assert_eq!(p.idled(Step::ScreensOff), vec![Action::ScreensOff]);
        assert_eq!(p.idled(Step::Suspend), vec![Action::Suspend]);
        assert_eq!(p.shown().step, "suspend");
        assert_eq!(p.resumed(Step::Lock), vec![]);
        assert_eq!(p.resumed(Step::ScreensOff), vec![Action::ScreensOn]);
        assert_eq!(p.resumed(Step::Suspend), vec![]);
        assert_eq!(p.shown().step, "");
    }

    #[test]
    fn an_idle_block_holds_every_step() {
        let mut p = Policy::default();
        p.blocks(true, false);
        assert_eq!(p.idled(Step::Lock), vec![]);
        assert_eq!(p.idled(Step::ScreensOff), vec![]);
        assert_eq!(p.idled(Step::Suspend), vec![]);
        assert!(p.shown().suspend_waiting);
        assert_eq!(p.shown().blocked, vec!["idle"]);
    }

    #[test]
    fn a_cleared_idle_block_starts_the_count_over() {
        let mut p = Policy::default();
        p.blocks(true, false);
        p.idled(Step::Lock);
        p.idled(Step::Suspend);
        assert_eq!(p.blocks(false, false), vec![Action::Recreate]);
        assert_eq!(p.recreated(), vec![]);
        assert!(!p.shown().suspend_waiting);
        assert_eq!(p.idled(Step::Lock), vec![Action::Lock]);
    }

    #[test]
    fn a_sleep_block_holds_only_suspend_and_it_comes_back() {
        let mut p = Policy::default();
        p.blocks(false, true);
        assert_eq!(p.idled(Step::Lock), vec![Action::Lock]);
        assert_eq!(p.idled(Step::ScreensOff), vec![Action::ScreensOff]);
        assert_eq!(p.idled(Step::Suspend), vec![]);
        assert!(p.shown().suspend_waiting);
        // Another kind changing does not suspend while sleep still blocks.
        assert_eq!(p.blocks(false, true), vec![]);
        assert_eq!(p.blocks(false, false), vec![Action::Suspend]);
        assert!(!p.shown().suspend_waiting);
        assert_eq!(p.shown().step, "suspend");
    }

    #[test]
    fn input_while_waiting_cancels_the_suspend() {
        let mut p = Policy::default();
        p.blocks(false, true);
        p.idled(Step::Suspend);
        p.resumed(Step::Suspend);
        assert_eq!(p.blocks(false, false), vec![]);
    }

    #[test]
    fn locked_keep_awake_lets_the_screens_go_off_and_holds_suspend() {
        // Keep awake behind the lock is a sleep block (strata-core swaps it).
        let mut p = Policy::default();
        p.blocks(false, true);
        assert_eq!(p.idled(Step::ScreensOff), vec![Action::ScreensOff]);
        assert_eq!(p.idled(Step::Suspend), vec![]);
    }

    #[test]
    fn waking_turns_the_screens_on_and_counts_again() {
        let mut p = Policy::default();
        p.idled(Step::ScreensOff);
        assert_eq!(p.woke(), vec![Action::ScreensOn, Action::Recreate]);
        assert_eq!(p.recreated(), vec![]);
    }

    #[test]
    fn activity_with_the_screens_off_turns_them_on() {
        let mut p = Policy::default();
        p.idled(Step::ScreensOff);
        assert_eq!(p.activity(), vec![Action::ScreensOn, Action::Recreate]);
        assert_eq!(p.recreated(), vec![]);
        assert_eq!(p.activity(), vec![Action::Recreate]);
    }

    #[test]
    fn a_block_clearing_with_the_screens_off_leaves_them_off() {
        // Away, the screens went off; a cron job took `idle` and let go.
        let mut p = Policy::default();
        p.idled(Step::Lock);
        p.idled(Step::ScreensOff);
        p.blocks(true, false);
        assert_eq!(p.idled(Step::Suspend), vec![]);
        // No Recreate, no ScreensOn: the suspend that came due runs.
        assert_eq!(p.blocks(false, false), vec![Action::Suspend]);
        // Input still brings the screens back.
        assert_eq!(p.resumed(Step::ScreensOff), vec![Action::ScreensOn]);
    }

    #[test]
    fn a_block_clearing_with_the_screens_off_runs_a_lock_that_came_due() {
        // Screens off before the lock (lockAfter > screenOffAfter), and an
        // idle block came between them.
        let mut p = Policy::default();
        p.idled(Step::ScreensOff);
        p.blocks(true, false);
        assert_eq!(p.idled(Step::Lock), vec![]);
        assert_eq!(p.blocks(false, false), vec![Action::Lock]);
    }

    #[test]
    fn block_inhibited_is_read_by_kind() {
        assert_eq!(parse_blocked(""), (false, false));
        assert_eq!(parse_blocked("shutdown:sleep"), (false, true));
        assert_eq!(parse_blocked("idle:handle-lid-switch"), (true, false));
        assert_eq!(parse_blocked("sleep-ish"), (false, false));
    }
}
