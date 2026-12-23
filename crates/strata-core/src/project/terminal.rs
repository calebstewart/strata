//! What a terminal window is doing, read from `/proc`, and how to start it
//! again.
//!
//! A terminal window's pid is the Alacritty process; its only child is the
//! shell. The shell's `/proc/<pid>/cwd` is the working directory. The
//! terminal's foreground process group (`tpgid` in the shell's `stat`) is the
//! program running at the prompt, if any: that is the "last command" strata
//! can restore. It is saved only for programs on the
//! `terminal.restoreCommands` allowlist, so neither a destructive command
//! nor a password typed on a command line ends up in the database, and its
//! arguments are rebuilt by [`safe_command`] (files only, no options), since
//! an allowlisted program can still run commands through its arguments.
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

    /// Whether a process `pid` exists.
    pub fn alive(&self, pid: i64) -> bool {
        self.pid_dir(pid).exists()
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
    pub fn descends_from(&self, pid: i64, ancestor: i64) -> bool {
        self.descends_within(pid, ancestor, 4)
    }

    /// The same, within `generations`.
    pub fn descends_within(&self, mut pid: i64, ancestor: i64, generations: usize) -> bool {
        for _ in 0..generations {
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
            let argv = self
                .cmdline(stat.tpgid)
                .filter(|argv| is_allowed(&argv[0], allow))?;
            // Relative file arguments are relative to the program's own
            // directory, which is usually but not always the shell's.
            let program_cwd = self.cwd(stat.tpgid).unwrap_or_else(|| cwd.clone());
            Some(safe_command(&argv, &program_cwd))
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

/// Which arguments of an allowlisted program may be replayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArgPolicy {
    /// Files (and, for editors, directories) that exist.
    Paths { dirs: bool },
    /// Manual page names and sections.
    ManPages,
    /// The program alone.
    Nothing,
}

fn arg_policy(name: &str) -> ArgPolicy {
    match name {
        "nvim" | "vim" | "vi" | "hx" => ArgPolicy::Paths { dirs: true },
        "less" => ArgPolicy::Paths { dirs: false },
        "man" => ArgPolicy::ManPages,
        // htop, btop, top, and anything a user adds to the allowlist: no
        // arguments, since strata cannot know which of them are safe.
        _ => ArgPolicy::Nothing,
    }
}

/// The command to save or restore for an allowlisted `argv`, rebuilt so it
/// cannot run anything but the program itself:
///
/// - argv\[0\] becomes the program's name, looked up on PATH at restore. A
///   store path is usually the *unwrapped* binary (home-manager's nvim runs
///   `.../neovim-unwrapped/bin/nvim`), which skips the user's wrapper and is
///   garbage-collected after an update; a relative path (`./bin/less`)
///   would run whatever sits there.
/// - Every option is dropped, since options are how these programs run
///   commands: `nvim -c '!…'`, `+'…'`, `--cmd`, `-S`, `less '+!…'`,
///   `man -P …`, `-H`. Their values are not recognised as values; one that
///   happens to name an existing file is opened as a file, which is
///   harmless.
/// - For editors and `less`, the remaining arguments are kept only if they
///   are existing files (editors: or directories; a symlink counts by its
///   target), and are replaced by their absolute path, with symlinks left
///   as they are so the path does not point into a `/nix/store` target that
///   garbage collection removes. An absolute path starts with `/`, so it can
///   never be read as an option or a `+command`, nor as a URL (netrw).
/// - For `man`, only names made of letters, digits and `._:+-`, starting
///   with a letter or digit and without `/`, so none is read as an option
///   or a file.
/// - Any other program comes back with no arguments.
pub fn safe_command(argv: &[String], cwd: &Path) -> Vec<String> {
    let Some((first, args)) = argv.split_first() else {
        return Vec::new();
    };
    let name = program_name(first);
    let mut out = vec![name.to_owned()];
    let policy = arg_policy(name);
    let mut end_of_options = false;
    for arg in args {
        if !end_of_options && arg == "--" {
            end_of_options = true;
            continue;
        }
        let looks_like_option = arg.starts_with('-') || arg.starts_with('+');
        match policy {
            ArgPolicy::Paths { dirs } => {
                if looks_like_option && !end_of_options {
                    continue;
                }
                let joined = cwd.join(arg);
                // A relative cwd would make `absolute` borrow strata's own.
                if !joined.is_absolute() {
                    continue;
                }
                // Not canonicalised: that would resolve symlinks, and a file
                // reached through a link into /nix/store would be saved as
                // a store path that garbage collection removes.
                let Ok(path) = std::path::absolute(&joined) else {
                    continue;
                };
                // `metadata` follows the link, so the target must still be
                // a regular file (or, for editors, a directory).
                let usable = std::fs::metadata(&path)
                    .map(|m| m.is_file() || (dirs && m.is_dir()))
                    .unwrap_or(false);
                if usable && path.starts_with("/") {
                    out.push(path.to_string_lossy().into_owned());
                }
            }
            ArgPolicy::ManPages => {
                let valid = !looks_like_option
                    && arg
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric())
                    && arg
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._:+-".contains(c));
                if valid {
                    out.push(arg.clone());
                }
            }
            ArgPolicy::Nothing => {}
        }
    }
    out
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
    match command.filter(|c| !c.is_empty() && is_allowed(&c[0], &config.restore_commands)) {
        // Sanitised again: rows written by an older strata, or edited by
        // hand, get the same guarantees as freshly saved ones.
        Some(command) => run_argv(config, cwd, &safe_command(command, cwd), "strata-restore"),
        None => run_argv(config, cwd, &[], ""),
    }
}

/// The launcher, naming the terminal's scope after its desktop id
/// (`terminal.appId`) when it is `systemd-run`.
pub fn launch_prefix(config: &TerminalConfig) -> Vec<String> {
    crate::palette::launch::unit_prefix(
        &config.launcher,
        &config.app_id,
        &crate::palette::random_suffix(),
    )
}

/// The full command line that starts a terminal in `cwd` running `command`
/// as given (strata's own commands, such as a hand-off's `claude --resume`,
/// not saved ones: those go through [`launch_argv`]), then the user's shell.
pub fn command_argv(config: &TerminalConfig, cwd: &Path, command: &[String]) -> Vec<String> {
    run_argv(config, cwd, command, "strata-command")
}

/// The terminal in `cwd`, running `command` through
/// `sh -c '"$@"; exec "$SHELL"'` (`name` is its `$0`) if there is one.
fn run_argv(config: &TerminalConfig, cwd: &Path, command: &[String], name: &str) -> Vec<String> {
    let mut argv = launch_prefix(config);
    argv.extend(config.command.iter().cloned());
    argv.push("--working-directory".into());
    argv.push(cwd.to_string_lossy().into_owned());
    if !command.is_empty() {
        argv.push("-e".into());
        argv.push("sh".into());
        argv.push("-c".into());
        argv.push(r#""$@"; exec "${SHELL:-/bin/sh}""#.into());
        argv.push(name.into());
        argv.extend(command.iter().cloned());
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

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    /// A directory with `main.rs`, `src/` and a file literally named like
    /// an option value, to show such values are only ever opened as files.
    fn workdir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("main.rs"), "").unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("!touch pwned"), "").unwrap();
        (dir, root)
    }

    fn p(root: &Path, rel: &str) -> String {
        root.join(rel).to_string_lossy().into_owned()
    }

    #[test]
    fn reads_cwd_and_allowed_command() {
        let root = tempfile::tempdir().unwrap();
        let (_dir, cwd) = workdir();
        fake_terminal_proc(
            root.path(),
            100,
            101,
            &cwd,
            Some((102, &["/nix/store/x/bin/.nvim-wrapped", "main.rs"])),
        );
        let snap = ProcFs::new(root.path()).terminal(100, &allow()).unwrap();
        assert_eq!(snap.cwd, cwd);
        // Saved by name, so a restore runs the user's (wrapped) nvim from
        // PATH rather than a store path that may be gone by then; the file
        // as an absolute path.
        assert_eq!(
            snap.command,
            Some(vec!["nvim".to_owned(), p(&cwd, "main.rs")])
        );
    }

    #[test]
    fn saved_commands_lose_their_options() {
        let root = tempfile::tempdir().unwrap();
        let (_dir, cwd) = workdir();
        fake_terminal_proc(
            root.path(),
            100,
            101,
            &cwd,
            Some((
                102,
                &["nvim", "-c", "!rm -rf ~", "+!touch pwned", "main.rs"],
            )),
        );
        let snap = ProcFs::new(root.path()).terminal(100, &allow()).unwrap();
        assert_eq!(
            snap.command,
            Some(vec!["nvim".to_owned(), p(&cwd, "main.rs")])
        );
    }

    #[test]
    fn editors_keep_only_existing_paths() {
        let (_dir, cwd) = workdir();
        let cases: &[(&[&str], Vec<String>)] = &[
            // Commands through options, in every spelling.
            (
                &["nvim", "-c", "!touch x", "main.rs"],
                vec![p(&cwd, "main.rs")],
            ),
            (&["nvim", "+!touch x", "main.rs"], vec![p(&cwd, "main.rs")]),
            (&["nvim", "--cmd", "lua os.exit()", "-S", "s.vim"], vec![]),
            (&["nvim", "-cx", "--remote-send", ":!x<CR>"], vec![]),
            (&["vim", "-u", "evil.vim", "src"], vec![p(&cwd, "src")]),
            (
                &["hx", "--config", "x.toml", "-c", "x", "main.rs:10"],
                vec![],
            ),
            // An option's value that names an existing file is opened as a
            // file, as an absolute path that cannot be read as a command.
            (
                &["nvim", "-c", "!touch pwned"],
                vec![p(&cwd, "!touch pwned")],
            ),
            // After `--` a file may look like an option; it still has to
            // exist, and comes back absolute.
            (&["nvim", "--", "+x", "main.rs"], vec![p(&cwd, "main.rs")]),
            // URLs (netrw) and missing files are dropped.
            (&["vim", "scp://host//etc/passwd", "missing.rs"], vec![]),
        ];
        for (input, expected) in cases {
            let name = program_name(input[0]).to_owned();
            let mut want = vec![name];
            want.extend(expected.iter().cloned());
            assert_eq!(safe_command(&argv(input), &cwd), want, "{input:?}");
        }
    }

    #[test]
    fn symlinked_files_keep_their_link_path() {
        let (_dir, cwd) = workdir();
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("real.rs"), "").unwrap();
        std::os::unix::fs::symlink(target.path().join("real.rs"), cwd.join("link.rs")).unwrap();
        std::os::unix::fs::symlink(target.path().join("gone.rs"), cwd.join("dangling.rs")).unwrap();
        // A link to a file keeps the path it was opened by, not its target;
        // a dangling one is not a file and is dropped.
        assert_eq!(
            safe_command(&argv(&["nvim", "link.rs", "dangling.rs"]), &cwd),
            ["nvim".to_owned(), p(&cwd, "link.rs")]
        );
        // A relative cwd cannot make a path absolute.
        assert_eq!(
            safe_command(&argv(&["nvim", "main.rs"]), Path::new("rel")),
            ["nvim"]
        );
    }

    #[test]
    fn less_and_man_lose_their_command_options() {
        let (_dir, cwd) = workdir();
        // less: `+!cmd` runs a shell command; directories are not opened.
        assert_eq!(
            safe_command(&argv(&["less", "+!touch x", "-+", "src", "main.rs"]), &cwd),
            ["less".to_owned(), p(&cwd, "main.rs")]
        );
        // man: -P/--pager/-H run programs, a `/` makes a page a file.
        assert_eq!(
            safe_command(
                &argv(&[
                    "man",
                    "-P",
                    "sh -c x",
                    "--pager=x",
                    "-Hx",
                    "./evil.1",
                    "3",
                    "printf"
                ]),
                &cwd
            ),
            ["man", "3", "printf"]
        );
        // A value after a dropped option is only ever a page name.
        assert_eq!(
            safe_command(&argv(&["man", "-P", "cat", "git-commit"]), &cwd),
            ["man", "cat", "git-commit"]
        );
    }

    #[test]
    fn other_programs_come_back_bare() {
        let (_dir, cwd) = workdir();
        for program in ["htop", "btop", "top", "lazygit"] {
            assert_eq!(
                safe_command(&argv(&[program, "-d", "10", "main.rs"]), &cwd),
                [program]
            );
        }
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
        let (_dir, cwd) = workdir();
        let config = TerminalConfig {
            command: vec!["alacritty".into()],
            launcher: vec!["systemd-run".into(), "--user".into(), "--scope".into()],
            restore_commands: allow(),
            ..TerminalConfig::default()
        };
        let cwd_str = cwd.to_string_lossy().into_owned();
        let cmd = argv(&["nvim", "$(touch pwned)", "main.rs"]);
        let mut launched = launch_argv(&config, &cwd, Some(&cmd));
        // The scope is named after the terminal's desktop id.
        let unit = launched.remove(3);
        assert!(unit.starts_with("--unit=app-strata-Alacritty-"), "{unit}");
        assert_eq!(
            launched,
            [
                "systemd-run",
                "--user",
                "--scope",
                "--",
                "alacritty",
                "--working-directory",
                cwd_str.as_str(),
                "-e",
                "sh",
                "-c",
                r#""$@"; exec "${SHELL:-/bin/sh}""#,
                "strata-restore",
                "nvim",
                p(&cwd, "main.rs").as_str(),
            ]
        );
        // A row saved by an older strata (options and all) is sanitised at
        // restore too, and a path is never run, only the name.
        let old = argv(&["./tools/nvim", "-c", "!x", "main.rs"]);
        let launched = launch_argv(&config, &cwd, Some(&old));
        assert_eq!(
            launched[launched.len() - 2..],
            ["nvim".to_owned(), p(&cwd, "main.rs")]
        );
        // A command dropped from the allowlist since it was saved is not run.
        let rm = argv(&["rm", "-rf"]);
        assert_eq!(launch_argv(&config, &cwd, Some(&rm)).len(), 8);
    }
}
