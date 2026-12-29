//! Whether an app a grant is for runs in a sandbox (#582): what decides
//! whether a denial binds it. The portals and strata's services ask a host
//! app as they ask any other, but a host app can go round them (open the
//! camera, read the projects), so Permissions mode marks a denied one "not
//! enforced". The store keeps app ids only, so this goes by what is
//! installed now. See docs/permissions.md.
//!
//! A sandbox can have holes (`--device=all`), which this does not look for:
//! [`Sandbox::Yes`] says there is one, not how tight it is.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::badges::webapp::{program, Program};
use crate::desktop;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sandbox {
    /// A Flatpak or a Snap, and no host app has the id.
    Yes,
    /// A host app, or the empty id every unidentified host app shares.
    No,
    /// Neither is installed, or both: the answer may be read for either, so
    /// strata claims nothing for it.
    Unknown,
}

impl Sandbox {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
    }
}

/// An app id's [`Sandbox`]. Blocking: it reads files.
pub type SandboxOf = Arc<dyn Fn(&str) -> Sandbox + Send + Sync>;

/// The daemon's [`SandboxOf`].
pub fn system() -> SandboxOf {
    Arc::new(|app| sandbox_in(&flatpak_dirs(), &desktop::data_dirs(), app))
}

/// The user's and the system's Flatpak installations. Others
/// (`/etc/flatpak/installations.d`) are not looked in: an app found nowhere
/// is [`Sandbox::Unknown`], which claims less, not more.
fn flatpak_dirs() -> Vec<PathBuf> {
    let absolute = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let user = absolute("FLATPAK_USER_DIR")
        .or_else(|| absolute("XDG_DATA_HOME").map(|d| d.join("flatpak")))
        .or_else(|| absolute("HOME").map(|h| h.join(".local/share/flatpak")));
    let system =
        absolute("FLATPAK_SYSTEM_DIR").unwrap_or_else(|| PathBuf::from("/var/lib/flatpak"));
    user.into_iter().chain([system]).collect()
}

pub fn sandbox_in(flatpaks: &[PathBuf], data: &[PathBuf], app: &str) -> Sandbox {
    if app.is_empty() {
        return Sandbox::No;
    }
    if !crate::extapp::valid_app_id(app) || app.starts_with('.') {
        return Sandbox::Unknown;
    }
    let sandboxed =
        app.starts_with("snap.") || flatpaks.iter().any(|d| d.join("app").join(app).is_dir());
    let host = data
        .iter()
        .filter(|d| !flatpaks.iter().any(|f| d.starts_with(f)))
        .any(|d| host_entry(d, app));
    match (sandboxed, host) {
        (true, false) => Sandbox::Yes,
        (false, true) => Sandbox::No,
        _ => Sandbox::Unknown,
    }
}

/// Whether `dir` has a desktop entry for `app` that runs a host program: a
/// user's own copy of a Flatpak's entry still runs the Flatpak.
fn host_entry(dir: &Path, app: &str) -> bool {
    let Some(entry) = desktop::exact_in(dir, app).filter(|e| !e.hidden) else {
        return false;
    };
    let runs = entry
        .exec
        .as_deref()
        .and_then(|e| crate::palette::launch::parse_exec(e).ok())
        .and_then(|args| program(&args));
    !matches!(runs, Some(Program::Flatpak(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(data: &Path, id: &str, exec: &str) {
        let dir = data.join("applications");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{id}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName=A\nExec={exec}\n"),
        )
        .unwrap();
    }

    #[test]
    fn only_an_installed_sandboxed_app_is_said_to_be_one() {
        let d = tempfile::tempdir().unwrap();
        let flatpak = d.path().join("flatpak");
        let exports = flatpak.join("exports/share");
        let home = d.path().join("home");
        let system = d.path().join("system");
        for id in ["org.a.Flatpak", "org.a.Overridden", "org.a.Both"] {
            std::fs::create_dir_all(flatpak.join("app").join(id)).unwrap();
            // Its exported entry, in XDG_DATA_DIRS, is not a host app's.
            entry(&exports, id, &format!("/usr/bin/flatpak run {id}"));
        }
        entry(&home, "org.a.Overridden", "flatpak run org.a.Overridden");
        // The user's override does not hide the host app below it.
        entry(&home, "org.a.Both", "flatpak run org.a.Both");
        entry(&system, "org.a.Both", "both");
        entry(&system, "discord", "discord %U");
        let of = |app: &str| {
            sandbox_in(
                std::slice::from_ref(&flatpak),
                &[home.clone(), exports.clone(), system.clone()],
                app,
            )
        };
        assert_eq!(of("org.a.Flatpak"), Sandbox::Yes);
        assert_eq!(of("org.a.Overridden"), Sandbox::Yes);
        assert_eq!(of("snap.firefox"), Sandbox::Yes);
        assert_eq!(of("discord"), Sandbox::No);
        assert_eq!(of(""), Sandbox::No);
        // An id that ends in .desktop is not cut.
        std::fs::create_dir_all(flatpak.join("app/org.a.desktop")).unwrap();
        assert_eq!(of("org.a.desktop"), Sandbox::Yes);
        entry(&system, "org.a.desktop", "a");
        assert_eq!(of("org.a.desktop"), Sandbox::Unknown);
        entry(&system, "org.b.desktop", "b");
        assert_eq!(of("org.b.desktop"), Sandbox::No);
        // Both answer to the id; neither is installed; no app id at all.
        assert_eq!(of("org.a.Both"), Sandbox::Unknown);
        assert_eq!(of("org.a.Gone"), Sandbox::Unknown);
        assert_eq!(of(".."), Sandbox::Unknown);
        assert_eq!(of("../app"), Sandbox::Unknown);
    }
}
