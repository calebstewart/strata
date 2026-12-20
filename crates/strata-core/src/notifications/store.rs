//! Queries on the `notifications` and `notification_focus` tables
//! (`store/migrations/0002_notifications.sql`).

use rusqlite::{params, Connection, OptionalExtension, Row};

use super::{Source, Urgency};

/// One history row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub id: u32,
    pub app: String,
    pub summary: String,
    /// Plain text.
    pub body: String,
    /// The safe markup subset; `None` for rows from before markup.
    pub body_markup: Option<String>,
    pub urgency: Urgency,
    pub source: Source,
    pub project: Option<String>,
    pub desktop_entry: Option<String>,
    /// A `file://` URL (see `notifications::image`).
    pub image: Option<String>,
    /// A themed icon name.
    pub app_icon: Option<String>,
    /// Unix milliseconds.
    pub created_at: i64,
    pub read: bool,
}

const COLUMNS: &str = "id, app, summary, body, urgency, source, project, desktop_entry, \
     created_at, read, body_markup, image, app_icon";

fn history(row: &Row) -> rusqlite::Result<HistoryRow> {
    let urgency: String = row.get(4)?;
    let source: String = row.get(5)?;
    Ok(HistoryRow {
        id: row.get(0)?,
        app: row.get(1)?,
        summary: row.get(2)?,
        body: row.get(3)?,
        urgency: Urgency::parse(&urgency).unwrap_or(Urgency::Normal),
        source: Source::parse(&source).unwrap_or(Source::App),
        project: row.get(6)?,
        desktop_entry: row.get(7)?,
        created_at: row.get(8)?,
        read: row.get(9)?,
        body_markup: row.get(10)?,
        image: row.get(11)?,
        app_icon: row.get(12)?,
    })
}

/// Inserts `row`, or replaces the row with its id (a replaced notification
/// keeps its id), then trims the table to the newest `keep` rows.
pub fn put(conn: &Connection, row: &HistoryRow, keep: usize) -> rusqlite::Result<()> {
    conn.execute(
        &format!("INSERT OR REPLACE INTO notifications ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
        params![
            row.id,
            row.app,
            row.summary,
            row.body,
            row.urgency.as_str(),
            row.source.as_str(),
            row.project,
            row.desktop_entry,
            row.created_at,
            row.read,
            row.body_markup,
            row.image,
            row.app_icon,
        ],
    )?;
    // Trimmed in history order, so a replaced (re-dated) notification
    // counts as new, the way the overlay shows it.
    conn.execute(
        "DELETE FROM notifications WHERE id NOT IN
             (SELECT id FROM notifications ORDER BY created_at DESC, id DESC LIMIT ?1)",
        [keep as i64],
    )?;
    Ok(())
}

pub fn exists(conn: &Connection, id: u32) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM notifications WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )
}

/// The newest `limit` rows, newest first.
pub fn recent(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<HistoryRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM notifications ORDER BY created_at DESC, id DESC LIMIT ?1"
    ))?;
    let rows = stmt.query_map([limit as i64], history)?;
    rows.collect()
}

pub fn unread(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT count(*) FROM notifications WHERE read = 0",
        [],
        |r| r.get(0),
    )
}

/// How many of `ids` are in the history and unread.
pub fn count_unread<'a>(
    conn: &Connection,
    ids: impl IntoIterator<Item = &'a u32>,
) -> rusqlite::Result<usize> {
    let mut stmt = conn.prepare_cached("SELECT read = 0 FROM notifications WHERE id = ?1")?;
    let mut count = 0;
    for id in ids {
        let unread: Option<bool> = stmt.query_row([id], |r| r.get(0)).optional()?;
        count += usize::from(unread == Some(true));
    }
    Ok(count)
}

/// Marks one row read, or every row for `None`. Returns the rows changed.
pub fn mark_read(conn: &Connection, id: Option<u32>) -> rusqlite::Result<usize> {
    match id {
        Some(id) => conn.execute(
            "UPDATE notifications SET read = 1 WHERE id = ?1 AND read = 0",
            [id],
        ),
        None => conn.execute("UPDATE notifications SET read = 1 WHERE read = 0", []),
    }
}

/// Marks read every row that arrived (or was last replaced) at or before
/// `until`, in unix milliseconds. Returns the rows changed.
pub fn mark_read_until(conn: &Connection, until: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE notifications SET read = 1 WHERE read = 0 AND created_at <= ?1",
        [until],
    )
}

/// Deletes one row. Returns whether it was there.
pub fn remove(conn: &Connection, id: u32) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM notifications WHERE id = ?1", [id])? > 0)
}

pub fn clear(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM notifications", [])
}

/// Deletes one application's rows. Returns how many there were.
pub fn clear_app(conn: &Connection, app: &str) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM notifications WHERE app = ?1", [app])
}

/// How many rows the history holds.
pub fn count(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT count(*) FROM notifications", [], |r| r.get(0))
}

/// One application's share of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRow {
    pub app: String,
    pub count: i64,
    pub unread: i64,
    /// Holds at least one critical notification.
    pub critical: bool,
    /// Unix milliseconds of its newest notification.
    pub newest: i64,
    /// From its newest notification, for drawing the app's icon.
    pub source: Source,
    pub desktop_entry: Option<String>,
    pub app_icon: Option<String>,
}

/// The history by application: those with a critical notification first,
/// then the rest, each newest first (how the notification centre orders its
/// groups).
pub fn apps(conn: &Connection) -> rusqlite::Result<Vec<AppRow>> {
    let mut stmt = conn.prepare_cached(
        "WITH g AS (
             SELECT app, count(*) AS n, sum(read = 0) AS unread,
                    max(urgency = 'critical') AS critical, max(created_at) AS newest
             FROM notifications GROUP BY app
         ),
         latest AS (
             SELECT app, source, desktop_entry, app_icon,
                    row_number() OVER (PARTITION BY app ORDER BY created_at DESC, id DESC) AS rank
             FROM notifications
         )
         SELECT g.app, g.n, g.unread, g.critical, g.newest,
                latest.source, latest.desktop_entry, latest.app_icon
         FROM g JOIN latest ON latest.app = g.app AND latest.rank = 1
         ORDER BY g.critical DESC, g.newest DESC, g.app",
    )?;
    let rows = stmt.query_map([], |row| {
        let source: String = row.get(5)?;
        Ok(AppRow {
            app: row.get(0)?,
            count: row.get(1)?,
            unread: row.get(2)?,
            critical: row.get(3)?,
            newest: row.get(4)?,
            source: Source::parse(&source).unwrap_or(Source::App),
            desktop_entry: row.get(6)?,
            app_icon: row.get(7)?,
        })
    })?;
    rows.collect()
}

pub fn max_id(conn: &Connection) -> rusqlite::Result<u32> {
    conn.query_row("SELECT coalesce(max(id), 0) FROM notifications", [], |r| {
        r.get(0)
    })
}

pub fn focus(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT project FROM notification_focus ORDER BY project")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

pub fn set_focus(conn: &Connection, project: &str, enabled: bool) -> rusqlite::Result<()> {
    if enabled {
        conn.execute(
            "INSERT OR IGNORE INTO notification_focus (project) VALUES (?1)",
            [project],
        )?;
    } else {
        conn.execute(
            "DELETE FROM notification_focus WHERE project = ?1",
            [project],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn row(id: u32, created_at: i64) -> HistoryRow {
        HistoryRow {
            id,
            app: "app".into(),
            summary: format!("n{id}"),
            body: String::new(),
            body_markup: None,
            urgency: Urgency::Normal,
            source: Source::App,
            project: None,
            desktop_entry: None,
            image: None,
            app_icon: None,
            created_at,
            read: false,
        }
    }

    #[test]
    fn history_is_capped_newest_first() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        for id in 1..=5 {
            put(&conn, &row(id, id as i64 * 10), 3).unwrap();
        }
        let ids: Vec<u32> = recent(&conn, 10).unwrap().iter().map(|r| r.id).collect();
        assert_eq!(ids, [5, 4, 3]);
        assert_eq!(max_id(&conn).unwrap(), 5);
        assert_eq!(unread(&conn).unwrap(), 3);
        assert_eq!(mark_read(&conn, Some(4)).unwrap(), 1);
        assert_eq!(unread(&conn).unwrap(), 2);
        assert_eq!(mark_read(&conn, None).unwrap(), 2);
        assert_eq!(unread(&conn).unwrap(), 0);
    }

    #[test]
    fn replacing_keeps_the_id() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        put(&conn, &row(1, 10), 10).unwrap();
        let mut replaced = row(1, 20);
        replaced.summary = "again".into();
        put(&conn, &replaced, 10).unwrap();
        let rows = recent(&conn, 10).unwrap();
        assert_eq!(rows, [replaced]);
    }

    #[test]
    fn apps_are_summed_up_critical_first_then_newest() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let mut a1 = row(1, 10);
        a1.app = "a".into();
        a1.app_icon = Some("old".into());
        let mut a2 = row(2, 30);
        a2.app = "a".into();
        a2.app_icon = Some("new".into());
        a2.read = true;
        let mut b = row(3, 20);
        b.app = "b".into();
        b.urgency = Urgency::Critical;
        let mut c = row(4, 40);
        c.app = "c".into();
        for r in [&a1, &a2, &b, &c] {
            put(&conn, r, 10).unwrap();
        }
        let apps = apps(&conn).unwrap();
        let names: Vec<&str> = apps.iter().map(|a| a.app.as_str()).collect();
        assert_eq!(names, ["b", "c", "a"]);
        assert!(apps[0].critical);
        let a = &apps[2];
        assert_eq!((a.count, a.unread, a.newest), (2, 1, 30));
        assert_eq!(a.app_icon.as_deref(), Some("new"));
        assert_eq!(count(&conn).unwrap(), 4);

        assert_eq!(clear_app(&conn, "a").unwrap(), 2);
        assert_eq!(clear_app(&conn, "a").unwrap(), 0);
        assert_eq!(count(&conn).unwrap(), 2);
    }

    #[test]
    fn focus_set() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        set_focus(&conn, "2", true).unwrap();
        set_focus(&conn, "2", true).unwrap();
        set_focus(&conn, "1", true).unwrap();
        set_focus(&conn, "1", false).unwrap();
        assert_eq!(focus(&conn).unwrap(), ["2"]);
    }
}
