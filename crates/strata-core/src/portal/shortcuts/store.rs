//! The `app_shortcuts` table (migration 34): what was approved, by app id.

use rusqlite::{params, Connection};

use super::keys::Trigger;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The rowid: the shortcut's name with Hyprland (`strata-apps:<name>`).
    pub name: u64,
    pub app_id: String,
    pub shortcut_id: String,
    pub description: String,
    pub trigger: Option<Trigger>,
}

pub fn load(conn: &Connection) -> rusqlite::Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT id, app_id, shortcut_id, description, mods, key FROM app_shortcuts ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        let mods: Option<u32> = r.get(4)?;
        let key: Option<String> = r.get(5)?;
        Ok(Row {
            name: r.get::<_, i64>(0)? as u64,
            app_id: r.get(1)?,
            shortcut_id: r.get(2)?,
            description: r.get(3)?,
            trigger: match (mods, key) {
                (Some(mods), Some(key)) => Some(Trigger { mods, key }),
                _ => None,
            },
        })
    })?;
    rows.collect()
}

/// Stores an approval; returns its name. A row already there for the
/// shortcut (from an approval that was cut off) is taken over.
pub fn insert(
    conn: &Connection,
    app_id: &str,
    shortcut_id: &str,
    description: &str,
    trigger: Option<&Trigger>,
) -> rusqlite::Result<u64> {
    let id: i64 = conn.query_row(
        "INSERT INTO app_shortcuts (app_id, shortcut_id, description, mods, key, approved_at)
         VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())
         ON CONFLICT (app_id, shortcut_id) DO UPDATE SET
             description = excluded.description, mods = excluded.mods,
             key = excluded.key, approved_at = excluded.approved_at
         RETURNING id",
        params![
            app_id,
            shortcut_id,
            description,
            trigger.map(|t| t.mods),
            trigger.map(|t| t.key.as_str())
        ],
        |r| r.get(0),
    )?;
    Ok(id as u64)
}

pub fn set_trigger(
    conn: &Connection,
    name: u64,
    trigger: Option<&Trigger>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE app_shortcuts SET mods = ?2, key = ?3 WHERE id = ?1",
        params![
            name as i64,
            trigger.map(|t| t.mods),
            trigger.map(|t| t.key.as_str())
        ],
    )?;
    Ok(())
}

pub fn set_description(conn: &Connection, name: u64, description: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE app_shortcuts SET description = ?2 WHERE id = ?1",
        params![name as i64, description],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, name: u64) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM app_shortcuts WHERE id = ?1",
        params![name as i64],
    )?;
    Ok(())
}
