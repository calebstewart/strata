//! Desktop entries (`<id>.desktop` under each data directory's
//! `applications/`), as far as strata-core reads them: an app's name for
//! the portals (portal::inhibit::names) and its command for a project that
//! opens with it (project::first_open). The shell has the full index
//! (Quickshell's `DesktopEntries`); this only looks one id up.
//!
//! A desktop id names a file directly under `applications/`; ids that map
//! into subdirectories (`kde-foo` for `applications/kde/foo.desktop`) are
//! not looked for.

use std::path::{Path, PathBuf};

/// What strata-core reads of an entry's `[Desktop Entry]` group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// `Name`, unlocalised.
    pub name: Option<String>,
    /// `Exec`, raw (palette::launch::parse_exec parses it).
    pub exec: Option<String>,
    /// `Terminal=true`.
    pub terminal: bool,
    /// `Hidden=true`: the entry is deleted, as if it were not there.
    pub hidden: bool,
    /// `NoDisplay=true`: installed, but not listed in menus.
    pub no_display: bool,
}

/// `$XDG_DATA_HOME` (default `~/.local/share`), then each of
/// `$XDG_DATA_DIRS` (default `/usr/local/share:/usr/share`): absolute ones
/// only.
pub fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|d| d.starts_with('/'))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|h| h.starts_with('/'))
                .map(|h| PathBuf::from(h).join(".local/share"))
        });
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(
            dirs.split(':')
                .filter(|d| d.starts_with('/'))
                .map(PathBuf::from),
        )
        .collect()
}

/// The entry for desktop id `id` (with or without `.desktop`), from the
/// first of [`data_dirs`] that has one. None for an id that is not one
/// ([`crate::portal::chooser::valid_id`]), for no entry, and for a hidden
/// one (deleted). Blocking: it reads files.
pub fn find(id: &str) -> Option<Entry> {
    find_in(&data_dirs(), id)
}

pub fn find_in(dirs: &[PathBuf], id: &str) -> Option<Entry> {
    let id = id.trim().trim_end_matches(".desktop");
    if !crate::portal::chooser::valid_id(id) {
        return None;
    }
    let file = format!("{id}.desktop");
    dirs.iter()
        .map(|dir| dir.join("applications").join(&file))
        .find_map(|path| read(&path))
        .filter(|entry| !entry.hidden)
}

fn read(path: &Path) -> Option<Entry> {
    std::fs::read_to_string(path).ok().map(|text| parse(&text))
}

/// The `[Desktop Entry]` group's keys strata-core reads.
pub fn parse(text: &str) -> Entry {
    let mut entry = Entry::default();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Name" if entry.name.is_none() && !value.is_empty() => {
                entry.name = Some(value.to_owned())
            }
            "Exec" if entry.exec.is_none() && !value.is_empty() => {
                entry.exec = Some(value.to_owned())
            }
            "Terminal" => entry.terminal = value == "true",
            "Hidden" => entry.hidden = value == "true",
            "NoDisplay" => entry.no_display = value == "true",
            _ => {}
        }
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_group_is_read() {
        let text = "[Desktop Entry]\nName[de]=Dateien\nName=Files\nExec=nautilus --new-window %U\n\
                    Terminal=false\nNoDisplay=true\n\n[Desktop Action new]\nName=New Window\nExec=other\n";
        let entry = parse(text);
        assert_eq!(entry.name.as_deref(), Some("Files"));
        assert_eq!(entry.exec.as_deref(), Some("nautilus --new-window %U"));
        assert!(!entry.terminal);
        assert!(entry.no_display);
        assert_eq!(parse("[Desktop Action x]\nName=Nope\n"), Entry::default());
    }

    #[test]
    fn an_id_is_found_in_the_first_directory_that_has_it() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for (dir, exec) in [(&a, "first"), (&b, "second")] {
            std::fs::create_dir_all(dir.path().join("applications")).unwrap();
            std::fs::write(
                dir.path().join("applications/app.desktop"),
                format!("[Desktop Entry]\nExec={exec}\nTerminal=true\n"),
            )
            .unwrap();
        }
        std::fs::write(
            b.path().join("applications/gone.desktop"),
            "[Desktop Entry]\nExec=x\nHidden=true\n",
        )
        .unwrap();
        let dirs = vec![a.path().to_owned(), b.path().to_owned()];
        let entry = find_in(&dirs, "app.desktop").unwrap();
        assert_eq!(entry.exec.as_deref(), Some("first"));
        assert!(entry.terminal);
        assert_eq!(find_in(&dirs, "gone"), None);
        assert_eq!(find_in(&dirs, "missing"), None);
        assert_eq!(find_in(&dirs, "../applications/app"), None);
        assert_eq!(find_in(&dirs, ""), None);
    }
}
