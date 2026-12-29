//! The daemon's configuration, a JSON file the home-manager module writes.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// The AeroSpace command line program.
    pub aerospace: String,
    /// The command that opens a terminal. `{dir}` is replaced by the
    /// project's directory.
    pub terminal: Vec<String>,
    /// Default: `core.sqlite` in `~/Library/Application Support/strata`.
    pub database: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            aerospace: "aerospace".into(),
            terminal: [
                "/usr/bin/open",
                "-na",
                "Ghostty",
                "--args",
                "--working-directory={dir}",
            ]
            .map(String::from)
            .to_vec(),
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
