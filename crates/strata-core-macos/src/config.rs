//! The daemon's configuration, a JSON file the home-manager module writes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// The AeroSpace command line program.
    pub aerospace: String,
    /// The command that opens a terminal. `{dir}` is replaced by the
    /// project's directory. To run a program in it, `-e` and the program's
    /// words are added at the end.
    pub terminal: Vec<String>,
    /// The git and gh to run for agents, and the Claude Code that a hand-off
    /// resumes a session with.
    pub git: String,
    pub gh: String,
    pub claude: String,
    pub agent_host: AgentHost,
    pub agents_keep_awake: AgentsKeepAwake,
    /// The workspaces of no project, by name.
    pub spaces: HashMap<String, Space>,
    /// Default: `core.sqlite` in `~/Library/Application Support/strata`.
    pub database: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Space {
    /// The bundle identifiers of the apps that its key opens.
    pub apps: Vec<String>,
}

/// The agent host (`strata-sidecar`), kept on the build the daemon was
/// configured with (strata_agents::upgrade).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentHost {
    /// The build it should report: its store path. `None`: any will do.
    pub build: Option<String>,
    /// The command that restarts it.
    pub restart: Vec<String>,
}

impl Default for AgentHost {
    fn default() -> Self {
        // SAFETY: `getuid` cannot fail and touches no memory.
        let uid = unsafe { libc::getuid() };
        Self {
            build: None,
            restart: vec![
                "/bin/launchctl".into(),
                "kickstart".into(),
                "-k".into(),
                format!("gui/{uid}/strata-sidecar"),
            ],
        }
    }
}

/// Working agent sessions keep the Mac from sleeping
/// (strata_agents::keep_awake).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentsKeepAwake {
    pub enable: bool,
    /// How long one session may in a row, in hours; `None`: no cap.
    pub max_hours: Option<u32>,
}

impl Default for AgentsKeepAwake {
    fn default() -> Self {
        Self {
            enable: false,
            max_hours: Some(4),
        }
    }
}

/// Asks the running Ghostty for a window. `open -na` would start a second
/// Ghostty, which also restores the first one's windows. The directory and
/// the program's words are arguments, never part of the script.
/// Ghostty keeps the window of a program that ended until a key is pressed.
const GHOSTTY: [&str; 4] = [
    "/usr/bin/osascript",
    "-e",
    r#"on run argv
    tell application "Ghostty"
        set cfg to new surface configuration
        set initial working directory of cfg to item 1 of argv
        if (count of argv) > 2 then
            set program to ""
            repeat with i from 3 to count of argv
                set program to program & quoted form of (item i of argv) & " "
            end repeat
            set command of cfg to program
        end if
        new window with configuration cfg
    end tell
end run"#,
    "{dir}",
];

impl Default for Config {
    fn default() -> Self {
        Self {
            aerospace: "aerospace".into(),
            terminal: GHOSTTY.map(String::from).to_vec(),
            git: "git".into(),
            gh: "gh".into(),
            claude: "claude".into(),
            agent_host: AgentHost::default(),
            agents_keep_awake: AgentsKeepAwake::default(),
            spaces: HashMap::new(),
            database: None,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let config: Self =
            serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))?;
        if config.terminal.is_empty() {
            return Err(format!("invalid {}: terminal is empty", path.display()));
        }
        Ok(config)
    }
}
