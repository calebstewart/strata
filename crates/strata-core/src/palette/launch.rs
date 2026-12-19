//! Building the command line for `app.launch`.
//!
//! The palette hands over a desktop entry's raw `Exec` string (or a literal
//! argv). The Exec string is parsed here, once, per the Desktop Entry spec;
//! no shell is involved anywhere: the daemon execs the argv directly. This
//! module also gives the app its own systemd scope.

use crate::config::TerminalConfig;

/// Field codes of the desktop entry spec. strata launches an entry without
/// files or URLs, so each expands to nothing.
const FIELD_CODES: &str = "fFuUdDnNickvm";

/// Splits a desktop entry `Exec` value into arguments, as the spec says:
/// arguments are separated by unquoted whitespace; a double-quoted argument
/// may contain spaces, and inside quotes `\"`, `` \` ``, `\$` and `\\` stand
/// for the second character. `%%` is a literal percent (quoted or not) and
/// every other field code (`%f`, `%u`, ...) expands to nothing, dropping the
/// argument if nothing else is left of it. Nothing is ever expanded or run.
///
/// An unterminated quote is an error.
///
/// This must be the only pass over the string: parsing an already parsed
/// argument would turn a literal `%%` into `%` twice over.
pub fn parse_exec(exec: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    // Whether an argument has started (a quoted "" is an empty argument), and
    // whether a field code was removed from it.
    let mut started = false;
    let mut removed = false;
    let mut quoted = false;
    let mut chars = exec.chars().peekable();

    let mut finish = |cur: &mut String, started: &mut bool, removed: &mut bool| {
        if *started && !(cur.is_empty() && *removed) {
            args.push(std::mem::take(cur));
        }
        cur.clear();
        *started = false;
        *removed = false;
    };

    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => match chars.peek() {
                Some(&e) if matches!(e, '"' | '`' | '$' | '\\') => {
                    chars.next();
                    cur.push(e);
                }
                _ => cur.push('\\'),
            },
            '%' => {
                started = true;
                match chars.peek() {
                    Some('%') => {
                        chars.next();
                        cur.push('%');
                    }
                    Some(&code) if FIELD_CODES.contains(code) => {
                        chars.next();
                        removed = true;
                    }
                    _ => cur.push('%'),
                }
            }
            c if c.is_whitespace() && !quoted => finish(&mut cur, &mut started, &mut removed),
            c => {
                started = true;
                cur.push(c);
            }
        }
    }
    if quoted {
        return Err("unterminated quote in Exec".into());
    }
    finish(&mut cur, &mut started, &mut removed);
    Ok(args)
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
    let app = argv.to_vec();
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
    fn exec_is_split_like_the_spec_says() {
        assert_eq!(
            parse_exec("foo --bar  baz").unwrap(),
            s(&["foo", "--bar", "baz"])
        );
        assert_eq!(
            parse_exec(r#"sh -c "echo \"hi\" \$HOME \\ x""#).unwrap(),
            s(&["sh", "-c", r#"echo "hi" $HOME \ x"#])
        );
        assert_eq!(parse_exec(r#"foo "" bar"#).unwrap(), s(&["foo", "", "bar"]));
        // Metacharacters are just text.
        assert_eq!(parse_exec("a;b $(x)").unwrap(), s(&["a;b", "$(x)"]));
    }

    #[test]
    fn unterminated_quote_is_an_error() {
        assert!(parse_exec(r#"foo "bar"#).is_err());
        assert!(parse_exec(r#"foo \"#).is_ok());
    }

    #[test]
    fn field_codes_vanish() {
        assert_eq!(parse_exec("firefox %u").unwrap(), s(&["firefox"]));
        assert_eq!(parse_exec("app %F --x").unwrap(), s(&["app", "--x"]));
        assert_eq!(parse_exec("app --file=%f").unwrap(), s(&["app", "--file="]));
        assert_eq!(
            parse_exec("app 50% off").unwrap(),
            s(&["app", "50%", "off"])
        );
        // A quoted code goes too, and takes an otherwise empty argument.
        assert_eq!(parse_exec(r#"app "%U""#).unwrap(), s(&["app"]));
    }

    #[test]
    fn percent_percent_is_one_percent_exactly_once() {
        assert_eq!(
            parse_exec("foo --fmt=%%u").unwrap(),
            s(&["foo", "--fmt=%u"])
        );
        assert_eq!(
            parse_exec(r#"foo "--fmt=%%u""#).unwrap(),
            s(&["foo", "--fmt=%u"])
        );
        assert_eq!(parse_exec("foo 100%%").unwrap(), s(&["foo", "100%"]));
        assert_eq!(parse_exec(r#"foo "%%""#).unwrap(), s(&["foo", "%"]));
    }

    #[test]
    fn launches_in_a_named_scope_without_a_shell() {
        let cmd = command(
            &config(),
            &s(&["firefox", "--new-window"]),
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
        assert!(command(&config(), &s(&[""]), "x", false, "01").is_err());
    }
}
