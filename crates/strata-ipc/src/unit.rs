//! The app a systemd unit is named for, shared by the daemons that name a
//! host app by its unit: strata-core (`extapp`) and strata-idled (its
//! ScreenSaver callers). The whole model is in docs/permissions.md.
//!
//! These only read the text of a `/proc/<pid>/cgroup`; each daemon finds the
//! pid itself.

/// The app id xdg-desktop-portal 1.22.1 reads for a host process from its
/// `/proc/<pid>/cgroup` (`src/xdp-app-info-host.c`): of the outermost unit
/// under the user's manager (`sd_pid_get_user_unit`), by systemd's names for
/// apps. Every strata daemon that names a host app by its unit reads it here,
/// so that strata and the portal mean the same app by an id. None for
/// a Snap, which the portal calls `snap.<name>`.
pub fn portal_unit_id(cgroup: &str) -> Option<String> {
    if in_snap(cgroup) {
        return None;
    }
    let unit = user_unit(cgroup)?;
    let alnum = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric());
    let name = unit.strip_prefix("app-")?;
    let name = if let Some(base) = name.strip_suffix(".scope") {
        // app[-<launcher>]-<id>-<random>.scope
        let (head, random) = base.rsplit_once('-')?;
        if !alnum(random) {
            return None;
        }
        head
    } else {
        // app[-<launcher>]-<id>[@<random>|-autostart].service. The launcher
        // is taken first, so it is what an `-autostart` alone leaves.
        name.strip_suffix(".service")?
    };
    let id = match name.split_once('-') {
        Some((launcher, id)) if !launcher.is_empty() && alnum(launcher) && !id.is_empty() => id,
        _ => name,
    };
    let id = if unit.ends_with(".service") {
        id.rsplit_once('@')
            .filter(|(_, random)| alnum(random))
            .map(|(id, _)| id)
            .or_else(|| id.strip_suffix("-autostart"))
            .filter(|id| !id.is_empty())
            .unwrap_or(id)
    } else {
        id
    };
    unescape(id).filter(|id| !id.is_empty())
}

/// The outermost unit under the user's manager in a `/proc/<pid>/cgroup`
/// (systemd's `sd_pid_get_user_unit`), whatever its name: the one
/// [`portal_unit_id`] reads.
pub fn user_unit(cgroup: &str) -> Option<&str> {
    let path = cgroup.lines().rev().find_map(|l| l.strip_prefix("0::"))?;
    let mut parts = path
        .trim()
        .split('/')
        .filter(|p| !p.is_empty())
        .skip_while(|p| p.ends_with(".slice"));
    let manager = parts.next()?;
    if !(manager.starts_with("user@") && manager.ends_with(".service")) {
        return None;
    }
    parts.find(|p| !p.ends_with(".slice"))
}

/// Whether a `/proc/<pid>/cgroup` is a Snap's, told as xdg-desktop-portal
/// tells it (`src/xdp-app-info-snap.c`): snapd names its units
/// `snap.<name>.…`.
pub fn in_snap(cgroup: &str) -> bool {
    cgroup.contains("/snap.")
}

/// systemd's `\xNN` escapes undone.
fn unescape(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'x') {
            let hex = s.get(i + 2..i + 4)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(u: &str) -> Option<String> {
        portal_unit_id(&format!(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/{u}\n"
        ))
    }

    #[test]
    fn the_portal_reads_ids_off_units() {
        for (u, id) in [
            (
                "app-strata-org.example.Agents-17.scope",
                "org.example.Agents",
            ),
            ("app-org.example.Agents-17.scope", "org.example.Agents"),
            ("app-firefox-17.scope", "firefox"),
            ("app-strata-firefox-.scope", "firefox"),
            // As strata names its units: no launcher part.
            ("app-firefox.service", "firefox"),
            ("app-strata\\x2dresearch.service", "strata-research"),
            ("app-strata\\x2ddesign-ab12.scope", "strata-design"),
            ("app-app-ab12.scope", "app"),
            ("app-nm\\x2dapplet-17.scope", "nm-applet"),
            (
                "app-strata-org.gnome.Nautilus\\x2dPreview-3.scope",
                "org.gnome.Nautilus-Preview",
            ),
            ("app-Hyprland-steam@9f3.service", "steam"),
            (
                "app-strata-org.example.Agents.service",
                "org.example.Agents",
            ),
            ("app-org.example.Agents.service", "org.example.Agents"),
            (
                "app-org.example.Agents-autostart.service",
                "org.example.Agents",
            ),
            (
                "app-gnome-org.example.Agents-autostart.service",
                "org.example.Agents",
            ),
            // Read as the portal does, odd as it is.
            ("app-Hyprland-steam-launch-1.scope", "steam-launch"),
            ("app-firefox-autostart.service", "autostart"),
        ] {
            assert_eq!(unit(u).as_deref(), Some(id), "{u}");
        }
        for none in [
            "app-x.scope",
            "app-strata-org.example.Agents-a_b.scope",
            "dbus.service",
            "strata-org.example.Agents-1.scope",
            "app-.service",
            "app-strata-org.example.Agents-1.slice",
        ] {
            assert_eq!(unit(none), None, "{none}");
        }
    }

    #[test]
    fn the_portal_reads_the_outermost_unit_of_the_users_manager() {
        assert_eq!(
            unit("app-strata-a.b-1.scope/app-strata-c.d-2.scope").as_deref(),
            Some("a.b")
        );
        assert_eq!(
            unit("app-strata.slice/app-strata-a.b-1.scope/sub").as_deref(),
            Some("a.b")
        );
        for none in [
            "",
            "0::/",
            "0::/user.slice/user-1000.slice/session-2.scope",
            "0::/system.slice/app-strata-a.b-1.scope",
            "0::/user.slice/user-1000.slice/user@1000.service/init.scope",
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/snap.a.b-1.scope",
        ] {
            assert_eq!(portal_unit_id(none), None, "{none}");
        }
    }

    #[test]
    fn the_users_unit_is_told_whatever_its_name() {
        let at = "0::/user.slice/user-1000.slice/user@1000.service";
        for (path, want) in [
            ("/app.slice/dbus.service", Some("dbus.service")),
            (
                "/app.slice/app-a.b-1.scope/x.scope",
                Some("app-a.b-1.scope"),
            ),
            ("/app.slice/snap.a.b-1.scope", Some("snap.a.b-1.scope")),
            ("/app.slice", None),
        ] {
            assert_eq!(user_unit(&format!("{at}{path}\n")), want, "{path}");
        }
        assert_eq!(
            user_unit("0::/user.slice/user-1000.slice/session-2.scope"),
            None
        );
    }

    #[test]
    fn a_snap_is_told_by_its_cgroup() {
        assert!(in_snap(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/snap.firefox.firefox-1a2b.scope\n"
        ));
        assert!(!in_snap(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox-17.scope\n"
        ));
    }
}
