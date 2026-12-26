//! The chain as home-manager writes it (nix/hm/idle.nix): a JSON file named
//! by `--config`.

use serde::Deserialize;

use crate::policy::Step;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// Seconds idle before each step; none (or 0) skips it.
    #[serde(default)]
    pub lock_after: Option<u32>,
    #[serde(default)]
    pub screen_off_after: Option<u32>,
    #[serde(default)]
    pub suspend_after: Option<u32>,
    /// Run through `sh -c`.
    #[serde(default = "default_suspend")]
    pub suspend_command: String,
    /// Turn the screens off and on again: argv, run as is.
    #[serde(default)]
    pub screens_off: Vec<String>,
    #[serde(default)]
    pub screens_on: Vec<String>,
}

fn default_suspend() -> String {
    "systemctl suspend".into()
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// Seconds idle before `step`, or none for a skipped one.
    pub fn after(&self, step: Step) -> Option<u32> {
        let seconds = match step {
            Step::Lock => self.lock_after,
            Step::ScreensOff => self.screen_off_after,
            Step::Suspend => self.suspend_after,
        };
        seconds.filter(|s| *s > 0)
    }

    /// The steps that run, with their timeouts.
    pub fn steps(&self) -> Vec<(Step, u32)> {
        Step::ALL
            .into_iter()
            .filter_map(|s| self.after(s).map(|t| (s, t)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_nix_writes() {
        let c = Config::parse(
            r#"{"lockAfter":180,"screenOffAfter":null,"suspendAfter":600,
                "suspendCommand":"systemctl suspend-then-hibernate",
                "screensOff":["hyprctl","dispatch","dpms","off"],
                "screensOn":["hyprctl","dispatch","dpms","on"]}"#,
        )
        .unwrap();
        assert_eq!(c.steps(), vec![(Step::Lock, 180), (Step::Suspend, 600)]);
        assert_eq!(c.suspend_command, "systemctl suspend-then-hibernate");
        assert_eq!(c.screens_off[3], "off");
    }

    #[test]
    fn zero_skips_a_step_and_defaults_fill_in() {
        let c = Config::parse(r#"{"lockAfter":0}"#).unwrap();
        assert!(c.steps().is_empty());
        assert_eq!(c.suspend_command, "systemctl suspend");
    }

    #[test]
    fn unknown_fields_are_refused() {
        assert!(Config::parse(r#"{"lockafter":1}"#).is_err());
    }
}
