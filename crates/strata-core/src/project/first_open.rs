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
//! - `{"command": [...]}`: a program started in the project's root, through
//!   the terminal's launcher (its own systemd scope) but not in a terminal.

use strata_ipc::{Opener, OpenerName};

/// At most this many openers in a list.
pub const MAX_OPENERS: usize = 8;

/// The daemon's default: the agent window alone.
pub fn default_openers() -> Vec<Opener> {
    vec![Opener::AGENTS]
}

/// Checks a list of openers: at most [`MAX_OPENERS`], `agents` and
/// `terminal` at most once each, and every command naming a program.
pub fn check(list: &[Opener]) -> Result<(), String> {
    if list.len() > MAX_OPENERS {
        return Err(format!("at most {MAX_OPENERS} things to open"));
    }
    for name in [OpenerName::Agents, OpenerName::Terminal] {
        if list.iter().filter(|o| **o == Opener::Named(name)).count() > 1 {
            return Err(format!("{} is listed twice", Opener::Named(name)));
        }
    }
    for opener in list {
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
    }
}
