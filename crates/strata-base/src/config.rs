//! The parts of the daemon's configuration that shared code reads.

use serde::Deserialize;

/// The approve bar's message (#386, agents::approve): the follow-ups it
/// asks for after implementing, unless a project sets its own, and the
/// whole message in their place.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveConfig {
    /// Ask for a pull request. `None`: when the project's origin is on
    /// github.com.
    pub pull_request: Option<bool>,
    /// Ask for code review once done. `None`: as `pull_request`.
    pub code_review: Option<bool>,
    /// The whole message, in place of the one built from the follow-ups.
    pub message: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalConfig {
    /// The terminal and any fixed arguments. strata appends
    /// `--working-directory <dir>` and, when restoring a command, `-e ...`,
    /// so it must be Alacritty or accept the same flags.
    pub command: Vec<String>,
    /// The window class that marks a window as a strata terminal.
    pub class: String,
    /// The terminal's desktop file id, without `.desktop` (`Alacritty`,
    /// `foot`, `com.mitchellh.ghostty`). A `systemd-run` launcher names each
    /// terminal's scope after it (`app-<id>-<random>.scope`), so
    /// portals and anything else that reads the app id off the cgroup see
    /// the terminal's.
    pub app_id: String,
    /// Prefix for everything strata launches, so apps get their own systemd
    /// scope instead of living (and dying) in strata-core's cgroup. Empty to
    /// launch directly.
    pub launcher: Vec<String>,
    /// Programs (by executable name) whose command line is saved and re-run
    /// when a terminal is restored. Anything else restores to a shell in the
    /// saved directory. Only list programs that are safe to start again
    /// unattended: viewers and editors, never anything that writes or
    /// deletes on its own.
    pub restore_commands: Vec<String>,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            command: vec!["alacritty".into()],
            class: "Alacritty".into(),
            app_id: "Alacritty".into(),
            launcher: vec![
                "systemd-run".into(),
                "--user".into(),
                "--scope".into(),
                "--quiet".into(),
                "--collect".into(),
            ],
            restore_commands: ["nvim", "vim", "hx", "less", "man", "htop", "btop", "top"]
                .map(String::from)
                .to_vec(),
        }
    }
}
