//! The name shown for an app id: its desktop entry's `Name`.
//!
//! The portal passes the app id: a Flatpak's, or for a host app the one the
//! frontend reads off its systemd scope (`app-strata-<id>-<random>.scope`,
//! which `app.launch` names; see palette/launch.rs). An app with no id (one
//! started from a terminal) is "An app", and its reason does the
//! explaining.

use std::path::PathBuf;

/// For an app without an id.
pub const UNKNOWN: &str = "An app";

/// The app's desktop entry `Name` (the unlocalised one), found in
/// `$XDG_DATA_HOME/applications` then each of `$XDG_DATA_DIRS`; else the id
/// itself, or [`UNKNOWN`].
pub fn from_desktop_entries(app_id: &str) -> String {
    let id = app_id.trim().trim_end_matches(".desktop");
    if id.is_empty() || id.contains('/') {
        return fallback(id);
    }
    for dir in data_dirs() {
        let path = dir.join("applications").join(format!("{id}.desktop"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(name) = entry_name(&text) {
                return name;
            }
        }
    }
    fallback(id)
}

/// The id itself, or [`UNKNOWN`] for none.
pub fn fallback(app_id: &str) -> String {
    let id = app_id.trim().trim_end_matches(".desktop");
    if id.is_empty() {
        UNKNOWN.to_owned()
    } else {
        id.to_owned()
    }
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(home) => dirs.push(PathBuf::from(home)),
        None => {
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(home).join(".local/share"));
            }
        }
    }
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    dirs
}

/// `Name=` in the `[Desktop Entry]` group.
fn entry_name(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "Name" {
                let value = value.trim();
                return (!value.is_empty()).then(|| value.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_the_entry_groups() {
        let text = "[Desktop Entry]\nName[de]=Dateien\nName=Files\nExec=nautilus\n\n[Desktop Action new]\nName=New Window\n";
        assert_eq!(entry_name(text).as_deref(), Some("Files"));
        assert_eq!(entry_name("[Desktop Action x]\nName=Nope\n"), None);
    }

    #[test]
    fn no_id_is_an_app() {
        assert_eq!(fallback(""), "An app");
        assert_eq!(fallback("org.gnome.Nautilus.desktop"), "org.gnome.Nautilus");
        assert_eq!(from_desktop_entries(""), "An app");
        assert_eq!(from_desktop_entries("../../etc/passwd"), "../../etc/passwd");
    }
}
