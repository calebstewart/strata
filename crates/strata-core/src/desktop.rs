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
    /// `Type`: `Application` for an app.
    pub kind: Option<String>,
    /// `TryExec`: a program that must be there for the entry to count.
    pub try_exec: Option<String>,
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

/// The entry `<id>.desktop` in data directory `dir`, hidden or not. Unlike
/// [`find_in`], `id` is taken as it is: `org.telegram.desktop` names
/// `org.telegram.desktop.desktop`.
pub fn exact_in(dir: &Path, id: &str) -> Option<Entry> {
    if !crate::portal::chooser::valid_id(id) {
        return None;
    }
    read(&dir.join("applications").join(format!("{id}.desktop")))
}

/// Whether GLib's `g_desktop_app_info_new` finds an app for `id`, as
/// xdg-desktop-portal needs before it takes a host app's id. Stricter than
/// [`find`] (checked in GLib 2.90's `gdesktopappinfo.c`): an entry counts
/// only as an `Application` whose `TryExec` and `Exec` programs are there,
/// and one that does not count is passed over for the next directory's.
/// Subdirectory ids are not looked for, so a few of GLib's are missed.
/// Blocking: it reads files.
pub fn glib_finds(id: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path: Vec<PathBuf> = std::env::split_paths(&path).collect();
    glib_finds_in(&data_dirs(), &path, id)
}

pub fn glib_finds_in(dirs: &[PathBuf], path: &[PathBuf], id: &str) -> bool {
    if !crate::portal::chooser::valid_id(id) {
        return false;
    }
    let file = format!("{id}.desktop");
    dirs.iter()
        .filter_map(|dir| read(&dir.join("applications").join(&file)))
        .find(|entry| loads(entry, path))
        .is_some_and(|entry| !entry.hidden)
}

fn loads(entry: &Entry, path: &[PathBuf]) -> bool {
    let program = match &entry.exec {
        None => None,
        Some(exec) => {
            match crate::palette::launch::parse_exec(exec).map(|a| a.into_iter().next()) {
                Ok(Some(program)) => Some(program),
                _ => return false,
            }
        }
    };
    entry.kind.as_deref() == Some("Application")
        && entry
            .try_exec
            .as_deref()
            .is_none_or(|p| is_program(p, path))
        && program.is_none_or(|p| is_program(&p, path))
}

/// An executable file: an absolute path, or a name on `path`.
fn is_program(name: &str, path: &[PathBuf]) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        name.starts_with('/') && executable(Path::new(name))
    } else {
        path.iter().any(|dir| executable(&dir.join(name)))
    }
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
            "Type" if entry.kind.is_none() => entry.kind = Some(value.to_owned()),
            "TryExec" if entry.try_exec.is_none() && !value.is_empty() => {
                entry.try_exec = Some(value.to_owned())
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

    #[test]
    fn glib_finds_only_what_it_would_load() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let bin = tempfile::tempdir().unwrap();
        crate::test_support::write_executable(&bin.path().join("tool"), "#!/bin/sh\n");
        std::fs::write(bin.path().join("data"), "").unwrap();
        let put = |dir: &tempfile::TempDir, id: &str, keys: &str| {
            let apps = dir.path().join("applications");
            std::fs::create_dir_all(&apps).unwrap();
            std::fs::write(
                apps.join(format!("{id}.desktop")),
                format!("[Desktop Entry]\nName=X\n{keys}"),
            )
            .unwrap();
        };
        let absolute = format!("Type=Application\nExec={}/tool %U\n", bin.path().display());
        put(
            &a,
            "named",
            "Type=Application\nTryExec=tool\nExec=tool %U\n",
        );
        put(&a, "absolute", &absolute);
        put(&a, "bare", "Type=Application\n");
        put(&a, "untyped", "Exec=tool\n");
        put(&a, "link", "Type=Link\nExec=tool\n");
        put(&a, "tryless", "Type=Application\nTryExec=gone\nExec=tool\n");
        put(&a, "execless", "Type=Application\nExec=gone\n");
        put(&a, "not-a-program", "Type=Application\nExec=data\n");
        put(&a, "hidden", "Type=Application\nExec=tool\nHidden=true\n");
        // The first directory's counts when it loads, else the next one's.
        put(&b, "hidden", "Type=Application\nExec=tool\n");
        put(&a, "second", "Type=Application\nExec=gone\n");
        put(&b, "second", "Type=Application\nExec=tool\n");
        let dirs = [a.path().to_owned(), b.path().to_owned()];
        let path = [bin.path().to_owned()];
        for id in ["named", "absolute", "bare", "second"] {
            assert!(glib_finds_in(&dirs, &path, id), "{id}");
        }
        for id in [
            "untyped",
            "link",
            "tryless",
            "execless",
            "not-a-program",
            "hidden",
            "missing",
            "",
            "../applications/named",
        ] {
            assert!(!glib_finds_in(&dirs, &path, id), "{id}");
        }
    }
}
