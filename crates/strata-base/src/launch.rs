//! Building the command line for `app.launch`.
//!
//! The palette hands over a desktop entry's raw `Exec` string (or a literal
//! argv). The Exec string is parsed here, once, per the Desktop Entry spec;
//! no shell is involved anywhere: the daemon execs the argv directly. This
//! module also gives the app its own systemd scope.

use std::sync::atomic::{AtomicU64, Ordering};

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

/// The longest application id kept in a unit name, escaped. A unit name
/// may be 255 bytes; this leaves room for `app-`, the suffix and
/// `.scope`.
const MAX_ESCAPED: usize = 200;

/// An application id (the desktop id, without `.desktop`) escaped for a
/// unit name the way `systemd-escape` does: ASCII letters, digits, `_`
/// and `.` stay (a leading `.` does not), everything else becomes `\xNN`
/// per byte, `-` included. The portal frontend unescapes it again and reads
/// the app id from the scope's name (`app-<id>-<random>.scope`,
/// systemd's desktop-environment convention), so apps launched here reach
/// portals with their real id. Cut at a whole escape past
/// [`MAX_ESCAPED`]; "app" when nothing is left.
pub fn unit_name(name: &str) -> String {
    let id = name.trim();
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    let mut escaped = String::new();
    for (i, byte) in id.bytes().enumerate() {
        let piece = if byte.is_ascii_alphanumeric() || byte == b'_' || (byte == b'.' && i > 0) {
            (byte as char).to_string()
        } else {
            format!("\\x{byte:02x}")
        };
        if escaped.len() + piece.len() > MAX_ESCAPED {
            break;
        }
        escaped.push_str(&piece);
    }
    if escaped.is_empty() {
        "app".to_owned()
    } else {
        escaped
    }
}

fn is_systemd_run(program: &str) -> bool {
    program.rsplit('/').next() == Some("systemd-run")
}

/// The id to name a unit after when the caller has no desktop id: the
/// program's file name (systemd's convention falls back to the executable
/// name), escaped like any id by [`unit_name`].
pub fn fallback_id(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// `launcher`, then, when it is `systemd-run`, the unit name
/// `app-<app id>-<suffix>` (systemd's desktop-environment
/// convention for a scope, without the launcher part that new code should
/// not set) and `--`, since what follows may start with a dash. Any other
/// launcher (app2unit, or none) is left as it is: it names the unit itself.
pub fn unit_prefix(launcher: &[String], app_id: &str, suffix: &str) -> Vec<String> {
    let mut full = launcher.to_vec();
    if full.first().is_some_and(|p| is_systemd_run(p)) {
        full.push(format!("--unit=app-{}-{suffix}", unit_name(app_id)));
        full.push("--".into());
    }
    full
}

/// The full command for launching `argv`: the configured launcher, a unit
/// name when the launcher is `systemd-run` (so `systemctl --user status
/// app-<name>-<suffix>.scope` finds it), then the app, wrapped in the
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

    let mut full = unit_prefix(&config.launcher, name, suffix);
    if in_terminal {
        full.extend(config.command.iter().cloned());
        full.push("-e".into());
    }
    full.extend(app);
    Ok(full)
}

/// The command that starts `argv` (not in a terminal) the way `app.launch`
/// does: through the configured launcher, in a scope of its own named after
/// `name`. For what strata-core starts by itself (the design viewer).
pub fn scoped_command(
    config: &TerminalConfig,
    argv: &[String],
    name: &str,
) -> Result<Vec<String>, String> {
    command(config, argv, name, false, &random_suffix())
}

/// Eight hex digits, unique enough to keep two launches of the same app from
/// colliding on a unit name.
pub fn random_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 ^ (d.as_secs() << 20))
        .unwrap_or(0);
    let mixed = (nanos
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9))
    .wrapping_mul(0x2545_F491_4F6C_DD1D);
    format!("{:08x}", (mixed >> 32) as u32)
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
                "--unit=app-org.mozilla.firefox-ab12",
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
        // The name is escaped into a single safe unit-name fragment.
        let unit = cmd.iter().find(|a| a.starts_with("--unit=")).unwrap();
        assert_eq!(
            unit,
            r"--unit=app-\x2d\x2dunit\x3devil\x20name\x2f..\x2fx-ab12"
        );
        assert!(!unit.contains('/') && !unit.contains(' '));
    }

    /// The portal frontend reads the app id back out of the scope's name
    /// (xdg-desktop-portal 1.22.1, `xdp-app-info-host.c`): its pattern is
    /// `app-(launcher-)?(.+?)-[alnum]*\.scope`, then `\xNN` unescaped.
    #[test]
    fn unit_names_carry_the_desktop_id_as_systemd_escapes_it() {
        assert_eq!(unit_name("org.gnome.Nautilus"), "org.gnome.Nautilus");
        assert_eq!(unit_name("firefox.desktop"), "firefox");
        assert_eq!(
            unit_name("org.gnome.Evolution-alarm-notify"),
            r"org.gnome.Evolution\x2dalarm\x2dnotify"
        );
        assert_eq!(unit_name(".hidden"), r"\x2ehidden");
        assert_eq!(unit_name("café"), r"caf\xc3\xa9");
        assert_eq!(unit_name(""), "app");
        assert_eq!(unit_name("-"), r"\x2d");
        let long = unit_name(&"-".repeat(100));
        assert_eq!(long.len(), 200);
        assert!(long.ends_with(r"\x2d"));
    }

    #[test]
    fn a_dash_in_the_id_is_escaped_so_it_only_separates_fields() {
        assert_eq!(unit_name("my-app"), r"my\x2dapp");
        let cmd = command(&config(), &s(&["my-app"]), "my-app.desktop", false, "ab12").unwrap();
        assert!(cmd.contains(&r"--unit=app-my\x2dapp-ab12".to_string()));
    }

    #[test]
    fn without_a_desktop_id_the_program_name_stands_in() {
        assert_eq!(fallback_id("/run/current-system/sw/bin/my-tool"), "my-tool");
        assert_eq!(fallback_id("htop"), "htop");
        assert_eq!(unit_name(fallback_id("/bin/")), "app");
    }

    #[test]
    fn unit_prefix_names_only_systemd_run_units() {
        let launcher = s(&["systemd-run", "--user", "--scope"]);
        assert_eq!(
            unit_prefix(&launcher, "com.mitchellh.ghostty", "01"),
            s(&[
                "systemd-run",
                "--user",
                "--scope",
                "--unit=app-com.mitchellh.ghostty-01",
                "--",
            ])
        );
        assert_eq!(
            unit_prefix(&s(&["app2unit", "--"]), "foot", "01"),
            s(&["app2unit", "--"])
        );
        assert!(unit_prefix(&[], "foot", "01").is_empty());
    }

    /// No launcher part (`app-strata-<id>`): systemd says new code should
    /// not set one. The id still comes back whole, a dash in it included.
    #[test]
    fn the_portal_reads_the_id_back_off_a_scope_named_here() {
        let launcher = s(&["systemd-run", "--user", "--scope"]);
        for id in [
            "firefox",
            "org.mozilla.firefox",
            "my-app",
            "strata-design",
            "my_app",
            "app",
        ] {
            let argv = unit_prefix(&launcher, id, "ab12");
            let unit = argv[3].strip_prefix("--unit=").unwrap();
            assert_eq!(unit, format!("app-{}-ab12", unit_name(id)));
            let cgroup = format!(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}.scope\n"
            );
            assert_eq!(
                strata_ipc::unit::portal_unit_id(&cgroup).as_deref(),
                Some(id),
                "{unit}"
            );
        }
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
