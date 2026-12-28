//! A browser badging its own web apps (#564): Chromium sends `Update` for
//! `application://chrome-<id>-Default.desktop` from the browser's process,
//! in the browser's unit, so the claim fails [`crate::extapp::check_claim`].
//! For badges only, such a claim is taken when the claimed desktop entry's
//! `Exec` runs the sender's own program:
//!
//! - **The entry** is looked up in the data directories (and the Flatpak
//!   export directories); none means no.
//! - **Its program** is the first word of its `Exec`, past `env` and its
//!   assignments, by basename. It must be a browser strata knows
//!   ([`BROWSERS`]): a script's interpreter (`sh`, `python3`) runs many
//!   apps, so a match on it would say nothing.
//! - **The sender's program** is `/proc/<pid>/exe`, as the kernel resolved
//!   it, by basename, and must be of the same browser. A Flatpak sender
//!   instead matches an `Exec` of `flatpak run <its id>`; a Flatpak never
//!   matches a host program, nor a host process a Flatpak.
//!
//! Never the whole command line: an `Exec` the sender wrote can say what it
//! likes, and only the program the kernel says the sender runs is trusted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::desktop::{self, Entry};
use crate::extapp::Caller;

/// The browsers whose web apps are taken, each the program names one of
/// them runs as (`/proc/<pid>/exe`) or is started by (`Exec`): Google
/// Chrome's `google-chrome-stable` is a script that runs `chrome`.
pub const BROWSERS: &[&[&str]] = &[
    &["chromium", "chromium-browser"],
    &[
        "chrome",
        "google-chrome",
        "google-chrome-stable",
        "google-chrome-beta",
        "google-chrome-unstable",
    ],
];

/// What an entry's `Exec` runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Program {
    /// A host program, by basename.
    Host(String),
    /// `flatpak run <id>`.
    Flatpak(String),
}

/// The desktop entry for an id. Blocking: it reads files.
pub type EntryOf = Arc<dyn Fn(&str) -> Option<Entry> + Send + Sync>;
/// The program a pid runs (`/proc/<pid>/exe`). Blocking.
pub type ExeOf = Arc<dyn Fn(u32) -> Option<PathBuf> + Send + Sync>;

/// How the web-app rule reads the system: the daemon's reads the data
/// directories and `/proc`, a test's its own.
#[derive(Clone)]
pub struct WebApps {
    pub entry_of: EntryOf,
    pub exe_of: ExeOf,
}

impl WebApps {
    pub fn system() -> Self {
        Self {
            entry_of: Arc::new(|id: &str| desktop::find_in(&dirs(), id)),
            exe_of: Arc::new(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok()),
        }
    }
}

/// [`desktop::data_dirs`], then the Flatpak export directories it lacks.
pub fn dirs() -> Vec<PathBuf> {
    let mut dirs = desktop::data_dirs();
    let user = std::env::var("HOME")
        .ok()
        .filter(|h| h.starts_with('/'))
        .map(|h| PathBuf::from(h).join(".local/share/flatpak/exports/share"));
    for d in user
        .into_iter()
        .chain([PathBuf::from("/var/lib/flatpak/exports/share")])
    {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

fn basename(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// The browser `name` is one of, as its index in [`BROWSERS`].
pub fn browser(name: &str) -> Option<usize> {
    BROWSERS.iter().position(|names| names.contains(&name))
}

/// What a parsed `Exec` runs: past `env` (its assignments and `-i`, `-u
/// <name>`), an absolute path by its basename, `flatpak run` by the app id
/// after its options. `None` when it cannot be told (`env -S`, a `flatpak`
/// other than `run`, nothing left).
pub fn program(args: &[String]) -> Option<Program> {
    let mut rest = args;
    loop {
        let (first, tail) = rest.split_first()?;
        let name = basename(first);
        if name == "env" {
            let mut tail = tail;
            loop {
                let (a, t) = tail.split_first()?;
                match a.as_str() {
                    "-i" | "--ignore-environment" | "-0" | "--null" | "-" => tail = t,
                    "-u" | "--unset" | "-C" | "--chdir" => tail = t.get(1..)?,
                    a if a.starts_with("--unset=") || a.starts_with("--chdir=") => tail = t,
                    // Splits a string into more words: not followed.
                    a if a.starts_with('-') => return None,
                    a if a.contains('=') => tail = t,
                    _ => break,
                }
            }
            rest = tail;
            continue;
        }
        if name == "flatpak" {
            let (run, t) = tail.split_first()?;
            if run != "run" {
                return None;
            }
            // `--branch=stable`: options take their value after `=`. One
            // given as the next word is read as the id, which then matches
            // no Flatpak.
            let id = t.iter().find(|a| !a.starts_with('-'))?;
            return Some(Program::Flatpak(id.clone()));
        }
        if name.is_empty() {
            return None;
        }
        return Some(Program::Host(name.to_owned()));
    }
}

/// Whether the sender (`caller`, running `exe`) may badge `claim` by the
/// web-app rule: `entry` is the claimed desktop entry. The error says why
/// not.
pub fn check(
    claim: &str,
    entry: Option<&Entry>,
    caller: &Caller,
    exe: Option<&Path>,
) -> Result<(), String> {
    let Some(entry) = entry else {
        return Err(format!("there is no desktop entry {claim}.desktop"));
    };
    let Some(exec) = entry.exec.as_deref() else {
        return Err(format!("{claim}.desktop has no Exec"));
    };
    let args = crate::palette::launch::parse_exec(exec)
        .map_err(|e| format!("{claim}.desktop's Exec cannot be read ({e})"))?;
    let Some(runs) = program(&args) else {
        return Err(format!(
            "{claim}.desktop's Exec runs no program strata can tell"
        ));
    };
    match (runs, caller.flatpak.as_deref()) {
        (Program::Flatpak(id), Some(f)) if id == f => Ok(()),
        (Program::Flatpak(id), Some(f)) => Err(format!(
            "{claim}.desktop runs the Flatpak {id}, and the sender is the Flatpak {f}"
        )),
        (Program::Flatpak(id), None) => Err(format!(
            "{claim}.desktop runs the Flatpak {id}, and the sender is not a Flatpak"
        )),
        (Program::Host(p), Some(f)) => Err(format!(
            "{claim}.desktop runs {p}, and the sender is the Flatpak {f}"
        )),
        (Program::Host(p), None) => {
            let Some(want) = browser(&p) else {
                return Err(format!(
                    "{claim}.desktop runs {p}, not a browser strata takes web apps from"
                ));
            };
            // A binary replaced since it started reads "… (deleted)".
            let exe = exe
                .and_then(|e| e.file_name())
                .and_then(|n| n.to_str())
                .map(|n| n.strip_suffix(" (deleted)").unwrap_or(n));
            let Some(exe) = exe else {
                return Err(format!(
                    "{claim}.desktop runs {p}, and the sender's program cannot be read"
                ));
            };
            if browser(exe) == Some(want) {
                Ok(())
            } else {
                Err(format!(
                    "{claim}.desktop runs {p}, and the sender runs {exe}"
                ))
            }
        }
    }
}
