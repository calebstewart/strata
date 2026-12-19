//! What a terminal window is doing, read from `/proc`, and how to start it
//! again.
//!
//! A terminal window's pid is the Alacritty process; its only child is the
//! shell. The shell's `/proc/<pid>/cwd` is the working directory. The
//! terminal's foreground process group (`tpgid` in the shell's `stat`) is the
//! program running at the prompt, if any: that is the "last command" strata
//! can restore. It is saved only for programs on the
//! `terminal.restoreCommands` allowlist, so neither a destructive command
//! nor a password typed on a command line ends up in the database.
//!
//! An Alacritty process that hosts several windows (`alacritty msg
//! create-window`) has several shells and no way to tell which belongs to
//! which window; such windows are tracked but their directory is not.

use std::path::{Path, PathBuf};

use crate::config::TerminalConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    pub cwd: PathBuf,
    /// argv of an allowlisted foreground program.
    pub command: Option<Vec<String>>,
}

struct Stat {
    ppid: i64,
    pgrp: i64,
    tpgid: i64,
}

/// `/proc`, or a fake one in tests.
#[derive(Debug, Clone)]
pub struct ProcFs {
    root: PathBuf,
}

impl Default for ProcFs {
    fn default() -> Self {
        Self::new("/proc")
    }
}

impl ProcFs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn pid_dir(&self, pid: i64) -> PathBuf {
        self.root.join(pid.to_string())
    }

    fn children(&self, pid: i64) -> Vec<i64> {
        let Ok(tasks) = std::fs::read_dir(self.pid_dir(pid).join("task")) else {
            return Vec::new();
        };
        let mut children: Vec<i64> = tasks
            .filter_map(Result::ok)
            .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
            .flat_map(|text| {
                text.split_whitespace()
                    .filter_map(|p| p.parse().ok())
                    .collect::<Vec<i64>>()
            })
            .collect();
        children.sort_unstable();
        children.dedup();
        children
    }

    fn stat(&self, pid: i64) -> Option<Stat> {
        let text = std::fs::read_to_string(self.pid_dir(pid).join("stat")).ok()?;
        // The command name is in parentheses and may contain anything,
        // including spaces and ')', so split after the last ')'.
        let rest = &text[text.rfind(')')? + 1..];
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // rest: state ppid pgrp session tty_nr tpgid ...
        Some(Stat {
            ppid: fields.get(1)?.parse().ok()?,
            pgrp: fields.get(2)?.parse().ok()?,
            tpgid: fields.get(5)?.parse().ok()?,
        })
    }

    fn cmdline(&self, pid: i64) -> Option<Vec<String>> {
        let raw = std::fs::read(self.pid_dir(pid).join("cmdline")).ok()?;
        let argv: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        (!argv.is_empty()).then_some(argv)
    }

    fn cwd(&self, pid: i64) -> Option<PathBuf> {
        std::fs::read_link(self.pid_dir(pid).join("cwd")).ok()
    }

    /// Whether `pid` is `ancestor` or a descendant within a few generations.
    /// A launcher (`systemd-run --scope`) may exec or fork the terminal, so
    /// the window's pid is not always the pid strata spawned.
    pub fn descends_from(&self, mut pid: i64, ancestor: i64) -> bool {
        for _ in 0..4 {
            if pid == ancestor {
                return true;
            }
            match self.stat(pid) {
                Some(stat) if stat.ppid > 1 => pid = stat.ppid,
                _ => return false,
            }
        }
        false
    }

    /// The state of the terminal whose Alacritty process is `pid`.
    pub fn terminal(&self, pid: i64, allow: &[String]) -> Option<TerminalSnapshot> {
        let children = self.children(pid);
        let [shell] = children.as_slice() else {
            return None;
        };
        let cwd = self.cwd(*shell)?;
        let command = self.stat(*shell).and_then(|stat| {
            if stat.tpgid <= 0 || stat.tpgid == stat.pgrp {
                return None;
            }
            let mut argv = self
                .cmdline(stat.tpgid)
                .filter(|argv| is_allowed(&argv[0], allow))?;
            // Saved by name, not by the path it ran from: a store path is
            // usually the *unwrapped* binary (home-manager's nvim runs
            // `.../neovim-unwrapped/bin/nvim`), which skips the user's
            // wrapper and is garbage-collected after an update; a relative
            // path (`./bin/less`) would run whatever sits there at restore.
            argv[0] = program_name(&argv[0]).to_owned();
            Some(argv)
        });
        Some(TerminalSnapshot { cwd, command })
    }
}

/// The program's name as a user would type it: the basename, without
/// Nix's wrapper decoration (`.nvim-wrapped` is `nvim`).
pub fn program_name(argv0: &str) -> &str {
    let base = Path::new(argv0)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(argv0);
    let base = base.strip_prefix('.').unwrap_or(base);
    base.strip_suffix("-wrapped").unwrap_or(base)
}

pub fn is_allowed(argv0: &str, allow: &[String]) -> bool {
    let name = program_name(argv0);
    allow.iter().any(|a| a == name)
}

/// The full command line that starts a terminal in `cwd`, running `command`
/// first if it is (still) allowlisted.
///
/// A restored command runs through `sh -c '"$@"; exec "$SHELL"'` with the
/// argv as positional parameters: the saved arguments are never parsed by a
/// shell, and when the program exits the user lands in their shell, in the
/// same directory, as if they had typed the command.
pub fn launch_argv(config: &TerminalConfig, cwd: &Path, command: Option<&[String]>) -> Vec<String> {
    let mut argv: Vec<String> = config.launcher.clone();
    argv.extend(config.command.iter().cloned());
    argv.push("--working-directory".into());
    argv.push(cwd.to_string_lossy().into_owned());
    if let Some(command) =
        command.filter(|c| !c.is_empty() && is_allowed(&c[0], &config.restore_commands))
    {
        argv.push("-e".into());
        argv.push("sh".into());
        argv.push("-c".into());
        argv.push(r#""$@"; exec "${SHELL:-/bin/sh}""#.into());
        argv.push("strata-restore".into());
        // By name, looked up on PATH, whatever was saved (see `terminal`).
        argv.push(program_name(&command[0]).to_owned());
        argv.extend(command[1..].iter().cloned());
    }
    argv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hypr::mock::fake_terminal_proc;

    fn allow() -> Vec<String> {
        vec!["nvim".into()]
    }

    #[test]
    fn reads_cwd_and_allowed_command() {
        let root = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        fake_terminal_proc(
            root.path(),
            100,
            101,
            cwd.path(),
            Some((102, &["/nix/store/x/bin/.nvim-wrapped", "src/main.rs"])),
        );
        let snap = ProcFs::new(root.path()).terminal(100, &allow()).unwrap();
        assert_eq!(snap.cwd, cwd.path());
        // Saved by name, so a restore runs the user's (wrapped) nvim from
        // PATH rather than a store path that may be gone by then.
        assert_eq!(
            snap.command,
            Some(vec!["nvim".to_owned(), "src/main.rs".to_owned()])
        );
    }

    #[test]
    fn other_commands_are_not_saved() {
        let root = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        fake_terminal_proc(
            root.path(),
            100,
            101,
            cwd.path(),
            Some((102, &["rm", "-rf", "target"])),
        );
        let snap = ProcFs::new(root.path()).terminal(100, &allow()).unwrap();
        assert_eq!(snap.command, None);
    }

    #[test]
    fn idle_shell_has_no_command() {
        let root = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        fake_terminal_proc(root.path(), 100, 101, cwd.path(), None);
        let snap = ProcFs::new(root.path()).terminal(100, &allow()).unwrap();
        assert_eq!(snap.command, None);
        assert!(ProcFs::new(root.path()).descends_from(101, 100));
        assert!(!ProcFs::new(root.path()).descends_from(100, 101));
    }

    #[test]
    fn unknown_process_is_none() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(ProcFs::new(root.path()).terminal(5, &allow()), None);
    }

    #[test]
    fn launch_argv_quotes_nothing_through_a_shell() {
        let config = TerminalConfig {
            command: vec!["alacritty".into()],
            launcher: vec!["systemd-run".into(), "--user".into(), "--scope".into()],
            restore_commands: allow(),
            ..TerminalConfig::default()
        };
        let cmd = vec!["nvim".to_owned(), "$(touch pwned)".to_owned()];
        let argv = launch_argv(&config, Path::new("/src/x"), Some(&cmd));
        assert_eq!(
            argv,
            [
                "systemd-run",
                "--user",
                "--scope",
                "alacritty",
                "--working-directory",
                "/src/x",
                "-e",
                "sh",
                "-c",
                r#""$@"; exec "${SHELL:-/bin/sh}""#,
                "strata-restore",
                "nvim",
                "$(touch pwned)",
            ]
        );
        // A path is never run, only the name it was allowed by.
        let local = vec!["./tools/nvim".to_owned(), "x".to_owned()];
        let argv = launch_argv(&config, Path::new("/src/x"), Some(&local));
        assert_eq!(argv[argv.len() - 2..], ["nvim", "x"]);
        // A command dropped from the allowlist since it was saved is not run.
        let rm = vec!["rm".to_owned(), "-rf".to_owned()];
        assert_eq!(launch_argv(&config, Path::new("/x"), Some(&rm)).len(), 6);
    }
}
