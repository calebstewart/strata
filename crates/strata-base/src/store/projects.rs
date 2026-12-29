//! Projects, as every desktop keeps them.
//!
//! Queries on the `projects` and `project_terminals` tables
//! (`store/migrations/0001_projects.sql`, `0005_project_colours.sql`,
//! `0023_project_default_mode.sql`, `0026_project_monitor.sql`,
//! `0035_project_default_model.sql`, `0041_project_first_open.sql`,
//! `0046_project_approve.sql`),
//! `monitors_seen`
//! (`0026_project_monitor.sql`) and `forgotten_projects`
//! (`0036_forgotten_projects.sql`).

use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::{Path, PathBuf};
use strata_ipc::{Opener, RpcError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRow {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub workspace: String,
    pub is_open: bool,
    pub last_opened_at: Option<i64>,
    /// Index into the theme's project colours. Held only while the project
    /// is open, and unique among projects; `None` when closed.
    pub color: Option<u32>,
    /// The permission mode new hosted sessions in it start in, when none is
    /// picked for them (#175); never `bypassPermissions`. `None`: Claude
    /// Code's settings decide.
    pub default_permission_mode: Option<String>,
    /// The model new hosted sessions in it start on, when none is picked
    /// for them (#257): an alias or a full id. `None`: Claude Code's
    /// settings decide.
    pub default_model: Option<String>,
    /// The monitor it belongs to (#240), by its key (see
    /// `project::monitors`); kept while that monitor is unplugged.
    pub monitor: Option<String>,
    /// What it opens with when it opens with nothing in it (#365). `None`:
    /// the daemon's default (`projects.firstOpen`). A stored list that no
    /// longer parses reads as `None`.
    pub first_open: Option<Vec<Opener>>,
    /// Whether a design's Approve asks for a pull request, and for code
    /// review (#386). `None`: the daemon's default (agents::approve).
    pub approve_pull_request: Option<bool>,
    pub approve_code_review: Option<bool>,
}

/// The Home project's workspace, as stored. Home owns every numbered
/// workspace (see [`ProjectRow::owns`]); this one is only where it opens
/// when none has been used yet. No other project can have it: [`slug`]
/// never makes an all-digit name.
pub const HOME_WORKSPACE: &str = "1";

/// A numbered workspace (`1`, `2`, …): Hyprland's own, which every monitor
/// starts on. Named workspaces (projects') and special ones are not.
pub fn is_numbered(workspace: &str) -> bool {
    workspace.parse::<u32>().is_ok_and(|n| n > 0)
}

impl ProjectRow {
    /// The special workspace a closed project's windows are parked on.
    pub fn park_workspace(&self) -> String {
        format!("special:strata-hidden-{}", self.workspace)
    }

    /// The Home project: the home directory, on every numbered workspace.
    pub fn is_home(&self) -> bool {
        self.workspace == HOME_WORKSPACE
    }

    /// Whether `workspace` is this project's own (visible) workspace.
    pub fn owns(&self, workspace: &str) -> bool {
        if self.is_home() {
            is_numbered(workspace)
        } else {
            self.workspace == workspace
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalRow {
    pub id: i64,
    pub project_id: i64,
    pub window_address: Option<String>,
    pub cwd: String,
    pub command: Option<Vec<String>>,
    pub position: i64,
}

const PROJECT_COLUMNS: &str =
    "id, path, name, workspace, is_open, last_opened_at, color, default_permission_mode, monitor, \
     default_model, first_open, approve_pull_request, approve_code_review";
const TERMINAL_COLUMNS: &str = "id, project_id, window_address, cwd, command, position";

fn project(row: &Row) -> rusqlite::Result<ProjectRow> {
    Ok(ProjectRow {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        workspace: row.get(3)?,
        is_open: row.get(4)?,
        last_opened_at: row.get(5)?,
        color: row.get::<_, Option<u32>>(6)?,
        default_permission_mode: row.get(7)?,
        monitor: row.get(8)?,
        default_model: row.get(9)?,
        first_open: row.get::<_, Option<String>>(10)?.and_then(|text| {
            match serde_json::from_str(&text) {
                Ok(list) => Some(list),
                Err(err) => {
                    tracing::warn!("ignoring a project's stored first open {text:?}: {err}");
                    None
                }
            }
        }),
        approve_pull_request: row.get(11)?,
        approve_code_review: row.get(12)?,
    })
}

fn terminal(row: &Row) -> rusqlite::Result<TerminalRow> {
    let command: Option<String> = row.get(4)?;
    Ok(TerminalRow {
        id: row.get(0)?,
        project_id: row.get(1)?,
        window_address: row.get(2)?,
        cwd: row.get(3)?,
        // A row this daemon cannot read restores as a plain shell rather
        // than failing the whole project.
        command: command.and_then(|c| serde_json::from_str(&c).ok()),
        position: row.get(5)?,
    })
}

/// The repository root containing `path` (the nearest ancestor with a
/// `.git`), or the directory itself when it is not in a repository.
pub fn project_root(path: &Path) -> Result<PathBuf, RpcError> {
    let path = path
        .canonicalize()
        .map_err(|e| RpcError::invalid_params(format!("{}: {e}", path.display())))?;
    if !path.is_dir() {
        return Err(RpcError::invalid_params(format!(
            "{} is not a directory",
            path.display()
        )));
    }
    Ok(path
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(&path)
        .to_owned())
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Words AeroSpace takes for something other than a workspace's name.
const RESERVED: &[&str] = &[
    "next",
    "prev",
    "all",
    "focused",
    "visible",
    "mouse",
    "unmanaged",
];

/// A workspace name from a directory name: lowercase letters, digits and
/// dashes. Never all digits, which Hyprland would read as a workspace number,
/// nor a [`RESERVED`] word.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() {
        "project".into()
    } else if out.chars().all(|c| c.is_ascii_digit()) || RESERVED.contains(&out.as_str()) {
        format!("p-{out}")
    } else {
        out
    }
}

pub fn list(conn: &Connection) -> rusqlite::Result<Vec<ProjectRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROJECT_COLUMNS} FROM projects ORDER BY last_opened_at DESC NULLS LAST, name"
    ))?;
    let rows = stmt.query_map([], project)?;
    rows.collect()
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<ProjectRow>> {
    conn.query_row(
        &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = ?1"),
        [id],
        project,
    )
    .optional()
}

/// Finds a project by path, workspace name or display name, in that order.
/// Two projects can share a display name (two `strata` checkouts): the
/// older one is found.
pub fn find(conn: &Connection, key: &str) -> rusqlite::Result<Option<ProjectRow>> {
    for column in ["path", "workspace", "name"] {
        let found = conn
            .query_row(
                &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE {column} = ?1 ORDER BY id LIMIT 1"),
                [key],
                project,
            )
            .optional()?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The smallest colour index no project holds: 0 if that is free, else the
/// lowest index just past a held one. A freed index is handed out again
/// before any higher one.
const FREE_COLOR: &str = "SELECT min(c) FROM (
         SELECT 0 AS c UNION ALL SELECT color + 1 FROM projects WHERE color IS NOT NULL
     ) WHERE c NOT IN (SELECT color FROM projects WHERE color IS NOT NULL)";

/// The project at `path`, created if new. A new project is closed and has
/// no colour until `set_open`.
pub fn upsert(conn: &Connection, path: &str, name: &str) -> rusqlite::Result<ProjectRow> {
    if let Some(existing) = find_by_path(conn, path)? {
        return Ok(existing);
    }
    let base = slug(name);
    let mut workspace = base.clone();
    let mut n = 2;
    // Not another project's workspace, nor its name: `find` looks a key up
    // by workspace before name, so a renamed project's name taken as a
    // workspace would make that name find the new project instead.
    while conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects WHERE workspace = ?1 OR name = ?1)",
        [&workspace],
        |r| r.get::<_, bool>(0),
    )? {
        workspace = format!("{base}-{n}");
        n += 1;
    }
    conn.execute(
        &format!(
            "INSERT INTO projects (id, path, name, workspace, created_at)
             VALUES (({NEXT_ID}), ?1, ?2, ?3, ?4)"
        ),
        params![path, name, workspace, now()],
    )?;
    let id = conn.last_insert_rowid();
    get(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn find_by_path(conn: &Connection, path: &str) -> rusqlite::Result<Option<ProjectRow>> {
    conn.query_row(
        &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE path = ?1"),
        [path],
        project,
    )
    .optional()
}

/// The Home project at `path`, made if missing. A Home project whose
/// directory changed follows it; a project that already has `path` (opened
/// by hand before Home existed) becomes Home, keeping its terminals. Home
/// is never open and holds no colour: whether it shows is worked out from
/// its windows. Also returns the workspace such a project had, whose
/// windows now belong on a numbered one.
pub fn ensure_home(
    conn: &Connection,
    path: &str,
) -> rusqlite::Result<(ProjectRow, Option<String>)> {
    let by_path = find_by_path(conn, path)?;
    let home = conn
        .query_row(
            &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE workspace = ?1"),
            [HOME_WORKSPACE],
            project,
        )
        .optional()?;
    let id = match (home, by_path) {
        (Some(home), Some(other)) if home.id != other.id => {
            // Both exist: the one at `path` is the real thing now, and the
            // old Home (a home directory since moved) goes. Its focused
            // time is Home's, so it goes to the new one.
            merge_time(conn, home.id, other.id)?;
            conn.execute("DELETE FROM projects WHERE id = ?1", [home.id])?;
            other.id
        }
        (Some(home), _) => {
            conn.execute(
                "UPDATE projects SET path = ?2 WHERE id = ?1",
                params![home.id, path],
            )?;
            home.id
        }
        (None, Some(other)) => other.id,
        (None, None) => {
            conn.execute(
                &format!(
                    "INSERT INTO projects (id, path, name, workspace, created_at)
                     VALUES (({NEXT_ID}), ?1, 'Home', ?2, ?3)"
                ),
                params![path, HOME_WORKSPACE, now()],
            )?;
            conn.last_insert_rowid()
        }
    };
    let adopted = get(conn, id)?
        .map(|r| r.workspace)
        .filter(|ws| ws != HOME_WORKSPACE);
    conn.execute(
        "UPDATE projects SET name = 'Home', workspace = ?2, is_open = 0, color = NULL WHERE id = ?1",
        params![id, HOME_WORKSPACE],
    )?;
    let home = get(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    Ok((home, adopted))
}

/// Opens or closes a project. An open project holds a colour: it keeps the
/// one it has, or takes the lowest free one (chosen inside the UPDATE, so
/// nothing can claim the same index in between; the unique index would
/// refuse it anyway). Closing frees the colour.
pub fn set_open(conn: &Connection, id: i64, open: bool) -> rusqlite::Result<()> {
    if open {
        conn.execute(
            &format!(
                "UPDATE projects SET is_open = 1, last_opened_at = ?2,
                 color = COALESCE(color, ({FREE_COLOR})) WHERE id = ?1"
            ),
            params![id, now()],
        )?;
    } else {
        conn.execute(
            "UPDATE projects SET is_open = 0, color = NULL WHERE id = ?1",
            [id],
        )?;
    }
    Ok(())
}

/// Gives a project a new display name. Its workspace (and so its windows,
/// scratch terminal and saved terminals) stays as it is. The caller checks
/// the name.
pub fn rename(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE projects SET name = ?2 WHERE id = ?1",
        params![id, name],
    )?;
    Ok(changed > 0)
}

/// Deletes a project. Everything kept for it goes too (`ON DELETE
/// CASCADE`): its saved terminals, "always allow" rules, intake
/// conversation, ideas and their archive, and its agents' briefs and
/// transcripts. Frecency is keyed by path and simply fades.
/// Its id is retired, never handed out again (see [`NEXT_ID`]).
pub fn forget(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    let changed = conn.execute("DELETE FROM projects WHERE id = ?1", [id])?;
    if changed > 0 {
        conn.execute(
            "INSERT OR IGNORE INTO forgotten_projects (id, forgotten_at) VALUES (?1, ?2)",
            params![id, now()],
        )?;
    }
    Ok(changed > 0)
}

/// The id a new project takes: past every project's, and every forgotten
/// one's, which notification history, focus mode and agent spend may still
/// name (SQLite alone would reuse the highest id once its row is gone).
const NEXT_ID: &str = "SELECT max(
         (SELECT coalesce(max(id), 0) FROM projects),
         (SELECT coalesce(max(id), 0) FROM forgotten_projects)
     ) + 1";

/// Sets the monitor a project belongs to.
pub fn set_monitor(conn: &Connection, id: i64, monitor: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE projects SET monitor = ?2 WHERE id = ?1",
        params![id, monitor],
    )?;
    Ok(())
}

/// When the monitor known as `key` was last attached, if ever.
pub fn monitor_seen(conn: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT last_seen FROM monitors_seen WHERE key = ?1",
        [key],
        |row| row.get(0),
    )
    .optional()
}

/// Records that the monitor known as `key` was attached at `at`.
pub fn set_monitor_seen(conn: &Connection, key: &str, at: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO monitors_seen (key, last_seen) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET last_seen = excluded.last_seen",
        params![key, at],
    )?;
    Ok(())
}

/// Sets (or, with `None`, clears) what the project opens with when it opens
/// with nothing in it. The caller checks the list.
pub fn set_first_open(
    conn: &Connection,
    id: i64,
    first_open: Option<&[Opener]>,
) -> rusqlite::Result<bool> {
    let text = first_open.map(|list| serde_json::to_string(list).unwrap_or_default());
    let changed = conn.execute(
        "UPDATE projects SET first_open = ?2 WHERE id = ?1",
        params![id, text],
    )?;
    Ok(changed > 0)
}

/// Sets (or, with `None`, clears) whether a design's Approve asks for a
/// pull request, and for code review, in the project (#386).
pub fn set_approve(
    conn: &Connection,
    id: i64,
    pull_request: Option<bool>,
    code_review: Option<bool>,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE projects SET approve_pull_request = ?2, approve_code_review = ?3 WHERE id = ?1",
        params![id, pull_request, code_review],
    )?;
    Ok(changed > 0)
}

/// Brings colours in line with the open flag, at startup: closed projects
/// hold none (databases from before colours were freed on close have them),
/// and open projects without one get the lowest free index, in the order
/// they were last opened.
pub fn reconcile_colors(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE projects SET color = NULL WHERE is_open = 0 AND color IS NOT NULL",
        [],
    )?;
    let uncoloured: Vec<i64> = conn
        .prepare(
            "SELECT id FROM projects WHERE is_open = 1 AND color IS NULL
             ORDER BY last_opened_at, id",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in uncoloured {
        conn.execute(
            &format!("UPDATE projects SET color = ({FREE_COLOR}) WHERE id = ?1"),
            [id],
        )?;
    }
    Ok(())
}

pub fn terminals(conn: &Connection) -> rusqlite::Result<Vec<TerminalRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TERMINAL_COLUMNS} FROM project_terminals ORDER BY project_id, position, id"
    ))?;
    let rows = stmt.query_map([], terminal)?;
    rows.collect()
}

pub fn insert_terminal(
    conn: &Connection,
    project_id: i64,
    address: Option<&str>,
    cwd: &str,
    command: Option<&[String]>,
    position: i64,
) -> rusqlite::Result<i64> {
    let command = command.map(|c| serde_json::to_string(c).unwrap_or_default());
    conn.execute(
        "INSERT INTO project_terminals (project_id, window_address, cwd, command, position, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![project_id, address, cwd, command, position, now()],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Writes a terminal's live state. Only called when something changed.
pub fn update_terminal(conn: &Connection, row: &TerminalRow) -> rusqlite::Result<()> {
    let command = row
        .command
        .as_ref()
        .map(|c| serde_json::to_string(c).unwrap_or_default());
    // A dead window's address may linger on another row (Hyprland reuses
    // freed addresses); the live window wins.
    if let Some(address) = &row.window_address {
        conn.execute(
            "UPDATE project_terminals SET window_address = NULL WHERE window_address = ?1 AND id != ?2",
            params![address, row.id],
        )?;
    }
    conn.execute(
        "UPDATE project_terminals
         SET project_id = ?2, window_address = ?3, cwd = ?4, command = ?5, position = ?6, updated_at = ?7
         WHERE id = ?1",
        params![row.id, row.project_id, row.window_address, row.cwd, command, row.position, now()],
    )?;
    Ok(())
}

pub fn delete_terminal(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM project_terminals WHERE id = ?1", [id])?;
    Ok(())
}

/// The permission mode new hosted sessions in project `id` start in.
pub fn default_mode(conn: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT default_permission_mode FROM projects WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// The model new hosted sessions in project `id` start on.
pub fn default_model(conn: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT default_model FROM projects WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// Sets (or, with `None`, clears) the permission mode new hosted sessions
/// in the project start in. The caller checks the mode.
pub fn set_default_mode(conn: &Connection, id: i64, mode: Option<&str>) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE projects SET default_permission_mode = ?2 WHERE id = ?1",
        params![id, mode],
    )?;
    Ok(changed > 0)
}

/// Sets (or, with `None`, clears) the model new hosted sessions in the
/// project start on. The caller checks the model.
pub fn set_default_model(
    conn: &Connection,
    id: i64,
    model: Option<&str>,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE projects SET default_model = ?2 WHERE id = ?1",
        params![id, model],
    )?;
    Ok(changed > 0)
}

/// Hands project `from`'s time to project `into`, adding day by day, before
/// `from` is deleted (the old Home, by [`ensure_home`]).
pub fn merge_time(conn: &Connection, from: i64, into: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO project_time (project, day, project_name, ms)
         SELECT ?2, day, project_name, ms FROM project_time WHERE project = ?1
         ON CONFLICT (project, day) DO UPDATE SET ms = ms + excluded.ms",
        [from, into],
    )?;
    conn.execute("DELETE FROM project_time WHERE project = ?1", [from])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn home_is_made_once_and_follows_its_directory() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let (home, adopted) = ensure_home(&conn, "/home/a").unwrap();
        assert!(home.is_home());
        assert_eq!((home.name.as_str(), home.workspace.as_str()), ("Home", "1"));
        assert_eq!(adopted, None);
        assert_eq!(ensure_home(&conn, "/home/a").unwrap(), (home.clone(), None));

        // The home directory moved: the same row follows it.
        let (moved, _) = ensure_home(&conn, "/home/b").unwrap();
        assert_eq!(moved.id, home.id);
        assert_eq!(moved.path, "/home/b");
        assert_eq!(list(&conn).unwrap().len(), 1);
    }

    #[test]
    fn a_project_opened_at_home_becomes_home() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let p = upsert(&conn, "/home/a", "a").unwrap();
        set_open(&conn, p.id, true).unwrap();
        let (home, adopted) = ensure_home(&conn, "/home/a").unwrap();
        assert_eq!(home.id, p.id);
        // Its windows are on its old workspace, to be moved.
        assert_eq!(adopted.as_deref(), Some("a"));
        assert!(home.is_home());
        // Never open, no colour.
        assert!(!home.is_open);
        assert_eq!(home.color, None);

        // An old Home elsewhere gives way to the project at the new path.
        let q = upsert(&conn, "/home/c", "c").unwrap();
        let (home, adopted) = ensure_home(&conn, "/home/c").unwrap();
        assert_eq!(adopted.as_deref(), Some("c"));
        assert_eq!(home.id, q.id);
        assert_eq!(list(&conn).unwrap().len(), 1);
    }

    #[test]
    fn home_owns_numbered_workspaces_only() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let (home, _) = ensure_home(&conn, "/home/a").unwrap();
        let p = upsert(&conn, "/src/x", "x").unwrap();
        for ws in ["1", "2", "42"] {
            assert!(home.owns(ws), "{ws}");
            assert!(!p.owns(ws), "{ws}");
        }
        for ws in ["0", "x", "special:comms", "p-2026", "-3"] {
            assert!(!home.owns(ws), "{ws}");
        }
        assert!(p.owns("x"));
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("strata"), "strata");
        assert_eq!(slug("My Repo.rs"), "my-repo-rs");
        assert_eq!(slug("2026"), "p-2026");
        assert_eq!(slug("Next"), "p-next");
        assert_eq!(slug("next-app"), "next-app");
        assert_eq!(slug("..."), "project");
    }

    #[test]
    fn upsert_is_idempotent_and_workspaces_unique() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let a = upsert(&conn, "/a/strata", "strata").unwrap();
        assert_eq!(upsert(&conn, "/a/strata", "strata").unwrap(), a);
        let b = upsert(&conn, "/b/strata", "strata").unwrap();
        assert_eq!(b.workspace, "strata-2");
        assert_eq!(find(&conn, "strata-2").unwrap(), Some(b));
    }

    /// Adds what later migrations give projects (columns from 0023, 0026,
    /// 0035, 0041 and 0046; forgotten ids from 0036), which the queries
    /// read, to a database migrated only part of the way.
    fn later_project_columns(conn: &Connection) {
        for version in [23, 26, 35, 36, 41, 46] {
            let m = crate::store::MIGRATIONS
                .iter()
                .find(|m| m.version == version)
                .unwrap();
            conn.execute_batch(m.sql).unwrap();
        }
    }

    fn colour_of(conn: &Connection, path: &str) -> Option<u32> {
        find(conn, path).unwrap().unwrap().color
    }

    fn open_new(conn: &Connection, path: &str) -> ProjectRow {
        let p = upsert(conn, path, path).unwrap();
        set_open(conn, p.id, true).unwrap();
        get(conn, p.id).unwrap().unwrap()
    }

    #[test]
    fn colours_are_taken_on_open_and_freed_on_close() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        // A new project is closed, with no colour.
        let a = upsert(&conn, "/a", "a").unwrap();
        assert_eq!(a.color, None);
        let a = open_new(&conn, "/a");
        let b = open_new(&conn, "/b");
        let c = open_new(&conn, "/c");
        assert_eq!((a.color, b.color, c.color), (Some(0), Some(1), Some(2)));

        // Opening an open project again keeps its colour.
        set_open(&conn, b.id, true).unwrap();
        assert_eq!(colour_of(&conn, "/b"), Some(1));

        // Closing frees the colour; the project has none while closed.
        set_open(&conn, a.id, false).unwrap();
        set_open(&conn, b.id, false).unwrap();
        assert_eq!(colour_of(&conn, "/a"), None);
        assert_eq!(colour_of(&conn, "/b"), None);
        assert_eq!(colour_of(&conn, "/c"), Some(2));

        // Freed colours go to whatever opens next, lowest first.
        assert_eq!(open_new(&conn, "/d").color, Some(0));
        assert_eq!(open_new(&conn, "/b").color, Some(1));
        assert_eq!(open_new(&conn, "/a").color, Some(3));
        let mut held: Vec<u32> = list(&conn)
            .unwrap()
            .iter()
            .filter_map(|p| p.color)
            .collect();
        held.sort();
        assert_eq!(held, [0, 1, 2, 3]);
    }

    #[test]
    fn colours_are_unique() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let a = open_new(&conn, "/a");
        open_new(&conn, "/b");
        assert!(conn
            .execute("UPDATE projects SET color = 1 WHERE id = ?1", [a.id])
            .is_err());
        // Several closed projects, all NULL, are fine.
        upsert(&conn, "/c", "c").unwrap();
        upsert(&conn, "/d", "d").unwrap();
    }

    #[test]
    fn reconciling_frees_closed_colours_and_keeps_open_ones() {
        use crate::store::MIGRATIONS;
        let mut conn = Connection::open_in_memory().unwrap();
        // A database from before project colours, with ids out of name
        // and path order.
        for m in MIGRATIONS.iter().filter(|m| m.version < 5) {
            conn.execute_batch(m.sql).unwrap();
        }
        for (id, path, open) in [(7, "/a", 1), (3, "/c", 0), (5, "/b", 1)] {
            conn.execute(
                "INSERT INTO projects (id, path, name, workspace, created_at, is_open)
                 VALUES (?1, ?2, ?2, ?2, 0, ?3)",
                params![id, path, open],
            )
            .unwrap();
        }
        let tx = conn.transaction().unwrap();
        let colours = MIGRATIONS.iter().find(|m| m.version == 5).unwrap();
        tx.execute_batch(colours.sql).unwrap();
        tx.commit().unwrap();
        later_project_columns(&conn);
        // The migration numbers every project in creation order.
        assert_eq!(colour_of(&conn, "/c"), Some(0));

        reconcile_colors(&conn).unwrap();
        assert_eq!(colour_of(&conn, "/c"), None);
        assert_eq!(colour_of(&conn, "/b"), Some(1));
        assert_eq!(colour_of(&conn, "/a"), Some(2));
        // Reconciling again changes nothing, and the next open takes the
        // freed colour.
        reconcile_colors(&conn).unwrap();
        assert_eq!(colour_of(&conn, "/b"), Some(1));
        assert_eq!(open_new(&conn, "/c").color, Some(0));
    }

    #[test]
    fn reconciling_colours_an_open_project_that_has_none() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let a = open_new(&conn, "/a");
        let b = upsert(&conn, "/b", "b").unwrap();
        conn.execute("UPDATE projects SET is_open = 1 WHERE id = ?1", [b.id])
            .unwrap();
        reconcile_colors(&conn).unwrap();
        assert_eq!(colour_of(&conn, "/a"), a.color);
        assert_eq!(colour_of(&conn, "/b"), Some(1));
    }

    #[test]
    fn old_colours_are_compacted_once() {
        use crate::store::MIGRATIONS;
        let mut conn = Connection::open_in_memory().unwrap();
        for m in MIGRATIONS.iter().filter(|m| m.version < 7) {
            conn.execute_batch(m.sql).unwrap();
        }
        // 20 projects numbered in creation order by 0005. Open: 1, 4, 16,
        // 17 and 19; 18 is closed but kept its colour (no reconciliation
        // yet).
        for id in 0..20 {
            let open = [1, 4, 16, 17, 19].contains(&id);
            conn.execute(
                "INSERT INTO projects (id, path, name, workspace, created_at, is_open, color)
                 VALUES (?1, ?2, ?2, ?2, 0, ?3, ?4)",
                params![id + 100, format!("/p{id}"), open, id],
            )
            .unwrap();
        }
        let tx = conn.transaction().unwrap();
        let compact = MIGRATIONS.iter().find(|m| m.version == 7).unwrap();
        tx.execute_batch(compact.sql).unwrap();
        tx.commit().unwrap();
        later_project_columns(&conn);

        let colours: Vec<(String, Option<u32>)> = list(&conn)
            .unwrap()
            .into_iter()
            .filter(|p| p.color.is_some() || p.is_open)
            .map(|p| (p.path, p.color))
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_iter()
            .collect();
        // 1 and 4 are below 5 and stay; 16, 17 and 19 take 0, 2 and 3.
        assert_eq!(
            colours,
            [
                ("/p1".into(), Some(1)),
                ("/p16".into(), Some(0)),
                ("/p17".into(), Some(2)),
                ("/p19".into(), Some(3)),
                ("/p4".into(), Some(4)),
            ]
        );
        assert_eq!(colour_of(&conn, "/p18"), None);

        // Nothing to do on a compact database, or an empty one.
        let tx = conn.transaction().unwrap();
        tx.execute_batch(compact.sql).unwrap();
        tx.commit().unwrap();
        assert_eq!(colour_of(&conn, "/p17"), Some(2));
        conn.execute("DELETE FROM projects", []).unwrap();
        conn.execute_batch(compact.sql).unwrap();
    }

    #[test]
    fn a_new_workspace_never_takes_a_renamed_projects_name() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let a = upsert(&conn, "/src/a", "a").unwrap();
        rename(&conn, a.id, "tools").unwrap();
        let tools = upsert(&conn, "/src/tools", "tools").unwrap();
        assert_eq!(tools.workspace, "tools-2");
        assert_eq!(find(&conn, "tools").unwrap().unwrap().id, a.id);
        assert_eq!(find(&conn, "tools-2").unwrap().unwrap().id, tools.id);
    }

    #[test]
    fn forgotten_ids_are_never_reused() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let a = upsert(&conn, "/a", "a").unwrap();
        let b = upsert(&conn, "/b", "b").unwrap();
        assert!(forget(&conn, b.id).unwrap());
        assert!(!forget(&conn, b.id).unwrap());
        assert_eq!(get(&conn, b.id).unwrap(), None);
        // The highest id was forgotten; SQLite alone would hand it out again.
        let c = upsert(&conn, "/b", "b").unwrap();
        assert!(c.id > b.id, "{} after {}", c.id, b.id);
        assert!(rename(&conn, a.id, "Alpha").unwrap());
        assert_eq!(get(&conn, a.id).unwrap().unwrap().name, "Alpha");
        assert_eq!(get(&conn, a.id).unwrap().unwrap().workspace, "a");
    }

    #[test]
    fn terminals_round_trip_and_cascade() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let p = upsert(&conn, "/a/strata", "strata").unwrap();
        let cmd = vec!["nvim".to_owned(), "x".to_owned()];
        let id = insert_terminal(&conn, p.id, Some("0x1"), "/a/strata", Some(&cmd), 0).unwrap();
        let rows = terminals(&conn).unwrap();
        assert_eq!(rows[0].command, Some(cmd));
        assert_eq!(rows[0].id, id);
        conn.execute("DELETE FROM projects WHERE id = ?1", [p.id])
            .unwrap();
        assert!(terminals(&conn).unwrap().is_empty());
    }
}
