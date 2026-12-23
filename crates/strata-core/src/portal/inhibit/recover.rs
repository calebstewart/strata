//! What each inhibitor in systemd's fd store stands for, kept beside it so
//! a restarted strata-core can bring the holders back (`fdstore`).
//!
//! JSON in `$XDG_RUNTIME_DIR/strata/<name>.json` (tmpfs, 0600, in a 0700
//! directory), written whole to a temporary file and renamed over the old
//! one, so a crash mid-write leaves the old file. Gone at logout, as the
//! inhibitors are. Keep awake keeps its own (`awake.json`) the same way.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::Kind;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub holders: Vec<SavedHolder>,
    #[serde(default)]
    pub monitors: Vec<SavedMonitor>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedHolder {
    pub id: u64,
    pub handle: String,
    pub frontend: Option<String>,
    pub app_id: String,
    pub app: String,
    pub reason: String,
    pub kinds: Vec<Kind>,
    pub since: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedMonitor {
    pub session: String,
    pub frontend: Option<String>,
    pub app_id: String,
}

/// `$XDG_RUNTIME_DIR/strata/<name>.json`, if there is a runtime dir.
pub fn path(name: &str) -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    Some(
        PathBuf::from(runtime)
            .join("strata")
            .join(format!("{name}.json")),
    )
}

/// Reads a saved file; none when it is missing or unreadable (logged).
pub fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!("cannot read {}: {err}", path.display());
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => Some(v),
        Err(err) => {
            tracing::warn!(
                "cannot parse {}: {err}; starting without it",
                path.display()
            );
            None
        }
    }
}

/// Writes `value` to `path` in one step.
pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&bytes)?;
    }
    std::fs::rename(&tmp, path)
}
