//! What a project opens with when it opens with nothing in it (#365): no
//! saved terminals, no windows on its workspace, nothing parked, nothing
//! already on its way. A list of [`Opener`]s, from the project's own setting
//! (`project.firstOpen`, `projects.first_open`) or else the daemon's default
//! (`projects.firstOpen` in its config), which is the agent window alone.
//! An empty list opens nothing. Home never opens with anything.
//!
//! - `agents`: the project's agent window. The shell makes it: strata-core
//!   announces `agent.window.open` for the project, as `strata agent show`
//!   does, and the shell opens the project again without a terminal.
//! - `terminal`: a terminal at the project's root (before #365, the only
//!   thing a project opened with).
//! - `{"app": "<desktop id>"}`: an installed app, its desktop entry read
//!   when the project opens (crate::desktop), started in the project's root
//!   as `app.launch` starts it: in its own scope, in the terminal for a
//!   `Terminal=true` entry. One no longer installed is skipped.
//! - `{"command": [...]}`: a program started in the project's root, through
//!   the terminal's launcher (its own systemd scope) but not in a terminal.
//!   Only in the daemon's config (nix): a project's own list (the palette,
//!   the CLI) picks from what is installed, and anything more involved is
//!   set up there.

use strata_ipc::{Opener, OpenerName};

use crate::config::TerminalConfig;
use crate::palette::launch;

/// At most this many openers in a list.
pub const MAX_OPENERS: usize = 8;

/// The daemon's default: the agent window alone.
pub fn default_openers() -> Vec<Opener> {
    vec![Opener::AGENTS]
}

/// The daemon config's list, with what [`check`] would refuse left out:
/// past [`MAX_OPENERS`], repeats, and bad apps and commands. Returns what is
/// kept and why each of the rest was dropped.
pub fn sanitize(list: Vec<Opener>) -> (Vec<Opener>, Vec<String>) {
    let mut kept: Vec<Opener> = Vec::new();
    let mut dropped = Vec::new();
    for opener in list {
        let mut candidate = kept.clone();
        candidate.push(opener.clone());
        match check(&candidate) {
            Ok(()) => kept = candidate,
            Err(err) => dropped.push(format!("{opener}: {err}")),
        }
    }
    (kept, dropped)
}

/// Checks a project's own list (`project.firstOpen`): as [`check`], and no
/// `command`, which only the daemon's config takes.
pub fn check_project(list: &[Opener]) -> Result<(), String> {
    if list.iter().any(|o| matches!(o, Opener::Command(_))) {
        return Err(
            "a project's own list takes agents, terminal and apps; set a command in \
             programs.strata.projects.firstOpen"
                .into(),
        );
    }
    check(list)
}

/// Checks a list of openers: at most [`MAX_OPENERS`], `agents`, `terminal`
/// and each app at most once, every app a desktop id, and every command
/// naming a program.
pub fn check(list: &[Opener]) -> Result<(), String> {
    if list.len() > MAX_OPENERS {
        return Err(format!("at most {MAX_OPENERS} things to open"));
    }
    for name in [OpenerName::Agents, OpenerName::Terminal] {
        if list.iter().filter(|o| **o == Opener::Named(name)).count() > 1 {
            return Err(format!("{} is listed twice", Opener::Named(name)));
        }
    }
    for (i, opener) in list.iter().enumerate() {
        if let Opener::App(a) = opener {
            if !crate::portal::chooser::valid_id(&a.app) {
                return Err(format!("{:?} is not a desktop id", a.app));
            }
            if list[..i].contains(opener) {
                return Err(format!("{opener} is listed twice"));
            }
        }
        if let Opener::Command(c) = opener {
            match c.command.first() {
                None => return Err("a command needs a program".into()),
                Some(program) if program.trim().is_empty() => {
                    return Err("a command needs a program".into())
                }
                Some(_) => {}
            }
            if c.command.iter().any(|a| a.contains('\0')) {
                return Err("a command cannot hold a NUL byte".into());
            }
        }
    }
    Ok(())
}

/// The command line that starts the app `id` as `app.launch` would, from
/// its desktop entry: in its own scope named after it, in the terminal for
/// a `Terminal=true` entry. Blocking (it reads the entry).
pub fn app_launch(config: &TerminalConfig, id: &str) -> Result<Vec<String>, String> {
    app_launch_in(config, &crate::desktop::data_dirs(), id)
}

pub fn app_launch_in(
    config: &TerminalConfig,
    dirs: &[std::path::PathBuf],
    id: &str,
) -> Result<Vec<String>, String> {
    let entry = crate::desktop::find_in(dirs, id).ok_or("not installed")?;
    let exec = entry.exec.ok_or("its desktop entry has no Exec")?;
    let argv = launch::parse_exec(&exec)?;
    launch::command(
        config,
        &argv,
        id.trim_end_matches(".desktop"),
        entry.terminal,
        &crate::palette::random_suffix(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(argv: &[&str]) -> Opener {
        Opener::command(argv.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn lists_are_checked() {
        assert!(check(&default_openers()).is_ok());
        assert!(check(&[]).is_ok());
        assert!(check(&[
            Opener::AGENTS,
            Opener::TERMINAL,
            cmd(&["firefox", "--new-window"])
        ])
        .is_ok());
        assert!(check(&[Opener::TERMINAL, Opener::TERMINAL]).is_err());
        assert!(check(&[Opener::AGENTS, Opener::AGENTS]).is_err());
        assert!(check(&[cmd(&[])]).is_err());
        assert!(check(&[cmd(&[" "])]).is_err());
        assert!(check(&[cmd(&["a\0b"])]).is_err());
        assert!(check(&vec![cmd(&["x"]); MAX_OPENERS + 1]).is_err());
        // Two commands, even the same one, are fine.
        assert!(check(&[cmd(&["x"]), cmd(&["x"])]).is_ok());
        // Apps: desktop ids, each once.
        assert!(check(&[Opener::app("org.mozilla.firefox"), Opener::app("code")]).is_ok());
        assert!(check(&[Opener::app("code"), Opener::app("code")]).is_err());
        assert!(check(&[Opener::app("../x")]).is_err());
        assert!(check(&[Opener::app("")]).is_err());
    }

    #[test]
    fn a_bad_config_entry_is_dropped_not_fatal() {
        let (kept, dropped) = sanitize(vec![
            Opener::app("code"),
            Opener::app("code"),
            Opener::app("Visual Studio Code"),
            cmd(&[]),
            Opener::TERMINAL,
        ]);
        assert_eq!(kept, vec![Opener::app("code"), Opener::TERMINAL]);
        assert_eq!(dropped.len(), 3, "{dropped:?}");
        let (kept, dropped) = sanitize(vec![cmd(&["x"]); MAX_OPENERS + 2]);
        assert_eq!(kept.len(), MAX_OPENERS);
        assert_eq!(dropped.len(), 2);
    }

    #[test]
    fn a_projects_own_list_takes_no_command() {
        assert!(check_project(&[Opener::AGENTS, Opener::TERMINAL, Opener::app("code")]).is_ok());
        assert!(check_project(&[cmd(&["code", "."])]).is_err());
        assert!(check_project(&[Opener::app("code"), Opener::app("code")]).is_err());
    }

    #[test]
    fn an_app_starts_as_its_entry_says() {
        let data = tempfile::tempdir().unwrap();
        let apps = data.path().join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(
            apps.join("org.example.Editor.desktop"),
            "[Desktop Entry]\nName=Editor\nExec=editor --new %F\n",
        )
        .unwrap();
        std::fs::write(
            apps.join("htop.desktop"),
            "[Desktop Entry]\nExec=htop\nTerminal=true\n",
        )
        .unwrap();
        std::fs::write(
            apps.join("broken.desktop"),
            "[Desktop Entry]\nName=No exec\n",
        )
        .unwrap();
        let dirs = vec![data.path().to_owned()];
        let config = TerminalConfig {
            command: vec!["alacritty".into()],
            launcher: vec!["systemd-run".into(), "--user".into(), "--scope".into()],
            ..TerminalConfig::default()
        };

        // In a scope named after the id; field codes dropped.
        let argv = app_launch_in(&config, &dirs, "org.example.Editor").unwrap();
        assert_eq!(argv[..3], ["systemd-run", "--user", "--scope"]);
        assert!(
            argv[3].starts_with(r"--unit=app-strata-org.example.Editor-"),
            "{argv:?}"
        );
        assert_eq!(argv[4..], ["--", "editor", "--new"]);
        // Terminal=true: in the terminal.
        let argv = app_launch_in(&config, &dirs, "htop").unwrap();
        assert_eq!(argv[4..], ["--", "alacritty", "-e", "htop"]);
        // Gone, or not startable: an error the caller logs.
        assert!(app_launch_in(&config, &dirs, "missing").is_err());
        assert!(app_launch_in(&config, &dirs, "broken").is_err());
    }
}
