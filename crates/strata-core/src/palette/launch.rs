//! Building the command line for `app.launch`.
//!
//! The palette hands over an argv that Quickshell already parsed out of a
//! desktop entry's `Exec` (no shell is involved anywhere: the daemon execs
//! the argv directly). This module only has to make it safe and give the app
//! its own systemd scope.

use crate::config::TerminalConfig;

/// Field codes of the desktop entry spec that Quickshell leaves alone or
/// that a hand-written caller may pass. strata launches an entry without
/// files or URLs, so each expands to nothing (`%%` is a literal percent).
const FIELD_CODES: &str = "fFuUdDnNickvm";

/// Removes desktop entry field codes from one argument. `None` when the
/// argument was only a code and disappears entirely, as the spec requires
/// for `%f` and friends.
pub fn strip_field_codes(arg: &str) -> Option<String> {
    let mut out = String::with_capacity(arg.len());
    let mut chars = arg.chars().peekable();
    let mut removed = false;
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some(code) if FIELD_CODES.contains(*code) => {
                chars.next();
                removed = true;
            }
            // Not a code: keep the percent sign as written.
            _ => out.push('%'),
        }
    }
    if removed && out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// A unit-name-safe form of an application name.
pub fn unit_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    let cleaned = cleaned.trim_matches('-');
    if cleaned.is_empty() {
        "app".to_owned()
    } else {
        cleaned.to_owned()
    }
}

fn is_systemd_run(program: &str) -> bool {
    program.rsplit('/').next() == Some("systemd-run")
}

/// The full command for launching `argv`: the configured launcher, a unit
/// name when the launcher is `systemd-run` (so `systemctl --user status
/// app-strata-<name>-<suffix>.scope` finds it), then the app, wrapped in the
/// terminal for `Terminal=true` entries.
pub fn command(
    config: &TerminalConfig,
    argv: &[String],
    name: &str,
    in_terminal: bool,
    suffix: &str,
) -> Result<Vec<String>, String> {
    let app: Vec<String> = argv
        .iter()
        .filter_map(|arg| strip_field_codes(arg))
        .collect();
    if app.first().is_none_or(|program| program.is_empty()) {
        return Err("empty command".into());
    }

    let mut full = config.launcher.clone();
    if full.first().is_some_and(|p| is_systemd_run(p)) {
        full.push(format!("--unit=app-strata-{}-{suffix}", unit_name(name)));
        // The app's own arguments may start with a dash.
        full.push("--".into());
    }
    if in_terminal {
        full.extend(config.command.iter().cloned());
        full.push("-e".into());
    }
    full.extend(app);
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn config() -> TerminalConfig {
        TerminalConfig {
            command: s(&["alacritty"]),
            launcher: s(&["/usr/bin/systemd-run", "--user", "--scope", "--quiet"]),
            ..TerminalConfig::default()
        }
    }

    #[test]
    fn field_codes_vanish() {
        assert_eq!(strip_field_codes("%u"), None);
        assert_eq!(strip_field_codes("%F"), None);
        assert_eq!(strip_field_codes("--file=%f"), Some("--file=".into()));
        assert_eq!(strip_field_codes("100%%"), Some("100%".into()));
        assert_eq!(strip_field_codes("50% off"), Some("50% off".into()));
        assert_eq!(strip_field_codes("plain"), Some("plain".into()));
        // A literal that merely looks like a shell expansion stays literal.
        assert_eq!(strip_field_codes("$(rm -rf ~)"), Some("$(rm -rf ~)".into()));
    }

    #[test]
    fn launches_in_a_named_scope_without_a_shell() {
        let cmd = command(
            &config(),
            &s(&["firefox", "--new-window", "%u"]),
            "org.mozilla.firefox",
            false,
            "ab12",
        )
        .unwrap();
        assert_eq!(
            cmd,
            s(&[
                "/usr/bin/systemd-run",
                "--user",
                "--scope",
                "--quiet",
                "--unit=app-strata-org-mozilla-firefox-ab12",
                "--",
                "firefox",
                "--new-window",
            ])
        );
    }

    #[test]
    fn hostile_arguments_stay_single_arguments() {
        let cmd = command(
            &config(),
            &s(&["sh", "-c", "echo hi; rm -rf ~ #"]),
            "--unit=evil name/../x",
            false,
            "ab12",
        )
        .unwrap();
        assert!(cmd.contains(&"echo hi; rm -rf ~ #".to_string()));
        // The name is flattened into a single safe unit-name fragment.
        let unit = cmd.iter().find(|a| a.starts_with("--unit=")).unwrap();
        assert!(
            unit.starts_with("--unit=app-strata-unit-evil-name"),
            "{unit}"
        );
        assert!(!unit.contains('/') && !unit.contains(' '));
    }

    #[test]
    fn terminal_apps_run_inside_the_terminal() {
        let cmd = command(&config(), &s(&["htop"]), "htop", true, "01").unwrap();
        assert_eq!(&cmd[cmd.len() - 3..], ["alacritty", "-e", "htop"]);
    }

    #[test]
    fn other_launchers_get_no_unit_flags() {
        let mut c = config();
        c.launcher = s(&["app2unit", "--"]);
        let cmd = command(&c, &s(&["foot"]), "foot", false, "01").unwrap();
        assert_eq!(cmd, s(&["app2unit", "--", "foot"]));
        c.launcher = vec![];
        assert_eq!(
            command(&c, &s(&["foot"]), "foot", false, "01").unwrap(),
            s(&["foot"])
        );
    }

    #[test]
    fn empty_commands_are_refused() {
        assert!(command(&config(), &[], "x", false, "01").is_err());
        assert!(command(&config(), &s(&["%u"]), "x", false, "01").is_err());
        assert!(command(&config(), &s(&[""]), "x", false, "01").is_err());
    }
}
