//! The sqlite database and its migrations.
//!
//! Schema changes are numbered SQL files under `store/migrations/`, listed in
//! [`MIGRATIONS`]. A feature that needs tables adds the next number (its own
//! file, its own line) and never edits an existing migration: those have
//! already run on someone's machine. Each migration runs once, inside a
//! transaction, and is recorded in `schema_migrations`.
//!
//! Queries live with the feature that owns the tables (see
//! `project::store`), not here.

pub mod projects;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension};

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Every migration, in order. Append only.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "projects",
        sql: include_str!("migrations/0001_projects.sql"),
    },
    Migration {
        version: 2,
        name: "notifications",
        sql: include_str!("migrations/0002_notifications.sql"),
    },
    Migration {
        version: 3,
        name: "palette",
        sql: include_str!("migrations/0003_palette.sql"),
    },
    Migration {
        version: 4,
        name: "agents",
        sql: include_str!("migrations/0004_agents.sql"),
    },
    Migration {
        version: 5,
        name: "project_colours",
        sql: include_str!("migrations/0005_project_colours.sql"),
    },
    Migration {
        version: 6,
        name: "notification_markup",
        sql: include_str!("migrations/0006_notification_markup.sql"),
    },
    Migration {
        version: 7,
        name: "compact_project_colours",
        sql: include_str!("migrations/0007_compact_project_colours.sql"),
    },
    Migration {
        version: 8,
        name: "hosted_agents",
        sql: include_str!("migrations/0008_hosted_agents.sql"),
    },
    Migration {
        version: 9,
        name: "agent_worktrees",
        sql: include_str!("migrations/0009_agent_worktrees.sql"),
    },
    Migration {
        version: 10,
        name: "agent_spend",
        sql: include_str!("migrations/0010_agent_spend.sql"),
    },
    Migration {
        version: 11,
        name: "agent_requests",
        sql: include_str!("migrations/0011_agent_requests.sql"),
    },
    Migration {
        version: 12,
        name: "agent_hand_off",
        sql: include_str!("migrations/0012_agent_hand_off.sql"),
    },
    Migration {
        version: 13,
        name: "agent_request_truncated",
        sql: include_str!("migrations/0013_agent_request_truncated.sql"),
    },
    Migration {
        version: 14,
        name: "agent_review",
        sql: include_str!("migrations/0014_agent_review.sql"),
    },
    Migration {
        version: 15,
        name: "agent_title",
        sql: include_str!("migrations/0015_agent_title.sql"),
    },
    Migration {
        version: 16,
        name: "agent_model_mode",
        sql: include_str!("migrations/0016_agent_model_mode.sql"),
    },
    Migration {
        version: 17,
        name: "design_notes",
        sql: include_str!("migrations/0017_design_notes.sql"),
    },
    Migration {
        version: 18,
        name: "session_briefs",
        sql: include_str!("migrations/0018_session_briefs.sql"),
    },
    Migration {
        version: 19,
        name: "project_intake",
        sql: include_str!("migrations/0019_project_intake.sql"),
    },
    Migration {
        version: 20,
        name: "intake_proposal",
        sql: include_str!("migrations/0020_intake_proposal.sql"),
    },
    Migration {
        version: 21,
        name: "project_ideas",
        sql: include_str!("migrations/0021_project_ideas.sql"),
    },
    Migration {
        version: 22,
        name: "intake_archive",
        sql: include_str!("migrations/0022_intake_archive.sql"),
    },
    Migration {
        version: 23,
        name: "project_default_mode",
        sql: include_str!("migrations/0023_project_default_mode.sql"),
    },
    Migration {
        version: 24,
        name: "closed_sessions",
        sql: include_str!("migrations/0024_closed_sessions.sql"),
    },
    Migration {
        version: 25,
        name: "session_issue",
        sql: include_str!("migrations/0025_session_issue.sql"),
    },
    Migration {
        version: 26,
        name: "project_monitor",
        sql: include_str!("migrations/0026_project_monitor.sql"),
    },
    Migration {
        version: 27,
        name: "review_notes",
        sql: include_str!("migrations/0027_review_notes.sql"),
    },
    Migration {
        version: 28,
        name: "usage_limits",
        sql: include_str!("migrations/0028_usage_limits.sql"),
    },
    Migration {
        version: 29,
        name: "tracked_designs",
        sql: include_str!("migrations/0029_tracked_designs.sql"),
    },
    Migration {
        version: 30,
        name: "agent_remote",
        sql: include_str!("migrations/0030_agent_remote.sql"),
    },
    Migration {
        version: 31,
        name: "remote_settings",
        sql: include_str!("migrations/0031_remote_settings.sql"),
    },
    Migration {
        version: 32,
        name: "session_transcripts",
        sql: include_str!("migrations/0032_session_transcripts.sql"),
    },
    Migration {
        version: 33,
        name: "power",
        sql: include_str!("migrations/0033_power.sql"),
    },
    Migration {
        version: 34,
        name: "app_shortcuts",
        sql: include_str!("migrations/0034_app_shortcuts.sql"),
    },
    Migration {
        version: 35,
        name: "project_default_model",
        sql: include_str!("migrations/0035_project_default_model.sql"),
    },
    Migration {
        version: 36,
        name: "forgotten_projects",
        sql: include_str!("migrations/0036_forgotten_projects.sql"),
    },
    Migration {
        version: 37,
        name: "notification_focus_timer_rules",
        sql: include_str!("migrations/0037_notification_focus_timer_rules.sql"),
    },
    Migration {
        version: 38,
        name: "project_time",
        sql: include_str!("migrations/0038_project_time.sql"),
    },
    Migration {
        version: 39,
        name: "worktree_pull_requests",
        sql: include_str!("migrations/0039_worktree_pull_requests.sql"),
    },
    Migration {
        version: 40,
        name: "night_light",
        sql: include_str!("migrations/0040_night_light.sql"),
    },
    Migration {
        version: 41,
        name: "project_first_open",
        sql: include_str!("migrations/0041_project_first_open.sql"),
    },
    Migration {
        version: 42,
        name: "design_revisions",
        sql: include_str!("migrations/0042_design_revisions.sql"),
    },
    Migration {
        version: 43,
        name: "calendars",
        sql: include_str!("migrations/0043_calendars.sql"),
    },
    Migration {
        version: 44,
        name: "intake_closed_notes",
        sql: include_str!("migrations/0044_intake_closed_notes.sql"),
    },
    Migration {
        version: 45,
        name: "design_approved",
        sql: include_str!("migrations/0045_design_approved.sql"),
    },
    Migration {
        version: 46,
        name: "project_approve",
        sql: include_str!("migrations/0046_project_approve.sql"),
    },
    Migration {
        version: 47,
        name: "remote_relay",
        sql: include_str!("migrations/0047_remote_relay.sql"),
    },
    Migration {
        version: 48,
        name: "weather",
        sql: include_str!("migrations/0048_weather.sql"),
    },
    Migration {
        version: 49,
        name: "power_auto_saver",
        sql: include_str!("migrations/0049_power_auto_saver.sql"),
    },
    Migration {
        version: 50,
        name: "session_proposals",
        sql: include_str!("migrations/0050_session_proposals.sql"),
    },
    Migration {
        version: 51,
        name: "sound_level",
        sql: include_str!("migrations/0051_sound_level.sql"),
    },
    Migration {
        version: 52,
        name: "timers",
        sql: include_str!("migrations/0052_timers.sql"),
    },
    Migration {
        version: 53,
        name: "firmware",
        sql: include_str!("migrations/0053_firmware.sql"),
    },
    Migration {
        version: 54,
        name: "location",
        sql: include_str!("migrations/0054_location.sql"),
    },
    Migration {
        version: 55,
        name: "intake_messages_sent",
        sql: include_str!("migrations/0055_intake_messages_sent.sql"),
    },
    Migration {
        version: 56,
        name: "remote_confirmed",
        sql: include_str!("migrations/0056_remote_confirmed.sql"),
    },
];

/// A shared handle to the database. The daemon's queries are few and tiny,
/// so one connection behind a mutex is enough; hold the guard briefly and
/// never across an `.await`.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            // Let rusqlite report the failure if this does not work.
            let _ = std::fs::create_dir_all(dir);
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> rusqlite::Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        // WAL lets a future reader (a debugging sqlite3 shell) look without
        // blocking the daemon.
        conn.pragma_update(None, "journal_mode", "wal")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn, MIGRATIONS)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves the connection usable;
        // sqlite rolls back any open transaction on its own.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn migrate(conn: &mut Connection, migrations: &[Migration]) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             name       TEXT    NOT NULL,
             applied_at INTEGER NOT NULL DEFAULT (unixepoch())
         )",
    )?;
    for migration in migrations {
        let applied: Option<String> = conn
            .query_row(
                "SELECT name FROM schema_migrations WHERE version = ?1",
                [migration.version],
                |row| row.get(0),
            )
            .optional()?;
        match applied {
            Some(name) if name == migration.name => continue,
            // Two branches that both took this number, and the database
            // ran the other one: skipping it would leave tables missing.
            Some(name) => {
                return Err(rusqlite::Error::InvalidParameterName(format!(
                    "migration {} is {} in this build but {name} in the database",
                    migration.version, migration.name
                )))
            }
            None => {}
        }
        tracing::info!(
            "applying migration {} ({})",
            migration.version,
            migration.name
        );
        if migration.sql.contains("USING fts5") && !has_fts5(conn) {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                Some(format!(
                    "migration {} ({}) needs SQLite's full-text search (FTS5), and the SQLite \
                     strata-core is linked against ({}) was built without it: link one with \
                     FTS5 (nixpkgs' has it), or build rusqlite with its `bundled` feature",
                    migration.version,
                    migration.name,
                    rusqlite::version()
                )),
            ));
        }
        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
            (migration.version, migration.name),
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// Whether the linked SQLite has FTS5: strata-core uses the system's
/// (rusqlite without `bundled`), which may have been built without it.
/// Tried, rather than read from the compile options, as a loaded extension
/// counts too.
fn has_fts5(conn: &Connection) -> bool {
    conn.execute_batch(
        "CREATE VIRTUAL TABLE temp.fts5_probe USING fts5(x);
         DROP TABLE temp.fts5_probe;",
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_linked_sqlite_has_fts5() {
        // The intake archive's search needs it (migration 22).
        let conn = Connection::open_in_memory().unwrap();
        assert!(has_fts5(&conn), "SQLite {}", rusqlite::version());
        let store = Store::open_in_memory().unwrap();
        let hits: i64 = store
            .conn()
            .query_row(
                "SELECT count(*) FROM history_index WHERE history_index MATCH 'drawer'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 0);
    }

    #[test]
    fn migration_versions_are_strictly_increasing() {
        // Two features that both picked the next number merge cleanly in
        // git; this is what catches it.
        let versions: Vec<i64> = MIGRATIONS.iter().map(|m| m.version).collect();
        assert!(versions.windows(2).all(|w| w[0] < w[1]), "{versions:?}");
        assert_eq!(versions.first(), Some(&1));
    }

    #[test]
    fn migrations_run_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sqlite");
        Store::open(&path).unwrap();
        // Reopening must not re-run (CREATE TABLE would fail).
        let store = Store::open(&path).unwrap();
        let count: i64 = store
            .conn()
            .query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MIGRATIONS.len() as i64);
    }

    #[test]
    fn a_different_migration_under_the_same_number_is_refused() {
        let mut conn = Connection::open_in_memory().unwrap();
        let ours = [Migration {
            version: 1,
            name: "notifications",
            sql: "CREATE TABLE n (x);",
        }];
        let theirs = [Migration {
            version: 1,
            name: "frecency",
            sql: "CREATE TABLE f (x);",
        }];
        migrate(&mut conn, &ours).unwrap();
        migrate(&mut conn, &ours).unwrap();
        let err = migrate(&mut conn, &theirs).unwrap_err().to_string();
        assert!(err.contains("frecency"), "{err}");
    }

    #[test]
    fn failed_migration_rolls_back() {
        let mut conn = Connection::open_in_memory().unwrap();
        let bad = [Migration {
            version: 1,
            name: "bad",
            sql: "CREATE TABLE t (x); SELECT nope FROM missing;",
        }];
        assert!(migrate(&mut conn, &bad).is_err());
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 't')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!exists);
    }
}
