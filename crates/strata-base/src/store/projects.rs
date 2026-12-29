//! What shared code reads of the projects table. Its owner is each daemon's
//! own project module.

use rusqlite::{params, Connection, OptionalExtension};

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
