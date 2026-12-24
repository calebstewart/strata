//! The name shown for an app id: its desktop entry's `Name`.
//!
//! The portal passes the app id: a Flatpak's, or for a host app the one the
//! frontend reads off its systemd scope (`app-strata-<id>-<random>.scope`,
//! which `app.launch` names; see palette/launch.rs). An app with no id (one
//! started from a terminal) is "An app", and its reason does the
//! explaining.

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
    crate::desktop::find(id)
        .and_then(|entry| entry.name)
        .unwrap_or_else(|| fallback(id))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_id_is_an_app() {
        assert_eq!(fallback(""), "An app");
        assert_eq!(fallback("org.gnome.Nautilus.desktop"), "org.gnome.Nautilus");
        assert_eq!(from_desktop_entries(""), "An app");
        assert_eq!(from_desktop_entries("../../etc/passwd"), "../../etc/passwd");
    }
}
