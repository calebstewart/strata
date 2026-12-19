//! Queries on the `projects` and `project_terminals` tables
//! (`store/migrations/0001_projects.sql`).

use rusqlite::{params, Connection, OptionalExtension, Row};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRow {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub workspace: String,
    pub is_open: bool,
    pub last_opened_at: Option<i64>,
}

impl ProjectRow {
    /// The special workspace a closed project's windows are parked on.
    pub fn park_workspace(&self) -> String {
        format!("special:strata-hidden-{}", self.workspace)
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

const PROJECT_COLUMNS: &str = "id, path, name, workspace, is_open, last_opened_at";
const TERMINAL_COLUMNS: &str = "id, project_id, window_address, cwd, command, position";

fn project(row: &Row) -> rusqlite::Result<ProjectRow> {
    Ok(ProjectRow {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        workspace: row.get(3)?,
        is_open: row.get(4)?,
        last_opened_at: row.get(5)?,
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

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A workspace name from a directory name: lowercase letters, digits and
/// dashes. Never all digits, which Hyprland would read as a workspace number.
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
    } else if out.chars().all(|c| c.is_ascii_digit()) {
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
pub fn find(conn: &Connection, key: &str) -> rusqlite::Result<Option<ProjectRow>> {
    for column in ["path", "workspace", "name"] {
        let found = conn
            .query_row(
                &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE {column} = ?1 LIMIT 1"),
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

/// The project at `path`, created if new.
pub fn upsert(conn: &Connection, path: &str, name: &str) -> rusqlite::Result<ProjectRow> {
    if let Some(existing) = find_by_path(conn, path)? {
        return Ok(existing);
    }
    let base = slug(name);
    let mut workspace = base.clone();
    let mut n = 2;
    while conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects WHERE workspace = ?1)",
        [&workspace],
        |r| r.get::<_, bool>(0),
    )? {
        workspace = format!("{base}-{n}");
        n += 1;
    }
    conn.execute(
        "INSERT INTO projects (path, name, workspace, created_at) VALUES (?1, ?2, ?3, ?4)",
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

pub fn set_open(conn: &Connection, id: i64, open: bool) -> rusqlite::Result<()> {
    if open {
        conn.execute(
            "UPDATE projects SET is_open = 1, last_opened_at = ?2 WHERE id = ?1",
            params![id, now()],
        )?;
    } else {
        conn.execute("UPDATE projects SET is_open = 0 WHERE id = ?1", [id])?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn slugs() {
        assert_eq!(slug("strata"), "strata");
        assert_eq!(slug("My Repo.rs"), "my-repo-rs");
        assert_eq!(slug("2026"), "p-2026");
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
