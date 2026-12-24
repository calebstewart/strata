//! The palette's daemon side (#8): frecency, ranking and app launching.
//!
//! The Quickshell palette builds its entries (projects from the state
//! stream, windows from `window.list`, desktop apps from Quickshell's own
//! desktop-entry index, actions) and asks the daemon for three things:
//!
//! - `palette.rank {query, items, limit?}`: the matches, best first.
//! - `palette.record {kind, key}`: note that an entry was chosen.
//! - `app.launch {argv, ...}`: start an app in its own systemd scope.
//!
//! `palette.frecency` lists the stored scores (debugging, and a client that
//! wants to rank for itself). See docs/protocol.md.

pub(crate) mod launch;
pub(crate) mod rank;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::json;
use strata_ipc::RpcError;

use crate::config::TerminalConfig;
use crate::rpc::Registry;
use crate::spawn::Spawner;
use crate::store::Store;

/// Frecency halves every two weeks without a use.
const HALF_LIFE_SECS: f64 = 14.0 * 86_400.0;
const MAX_RESULTS: usize = 200;
const DEFAULT_RESULTS: usize = 50;

fn decay(score: f64, age_secs: i64) -> f64 {
    score * 0.5f64.powf(age_secs.max(0) as f64 / HALF_LIFE_SECS)
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Adds one use of (`kind`, `key`) at time `at`.
pub(crate) fn record(conn: &Connection, kind: &str, key: &str, at: i64) -> rusqlite::Result<()> {
    let previous: Option<(f64, i64)> = conn
        .query_row(
            "SELECT score, updated_at FROM palette_frecency WHERE kind = ?1 AND key = ?2",
            params![kind, key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok();
    let score = previous.map_or(0.0, |(s, t)| decay(s, at - t)) + 1.0;
    conn.execute(
        "INSERT INTO palette_frecency (kind, key, score, uses, updated_at)
         VALUES (?1, ?2, ?3, 1, ?4)
         ON CONFLICT (kind, key) DO UPDATE SET
             score = excluded.score, uses = uses + 1, updated_at = excluded.updated_at",
        params![kind, key, score, at],
    )?;
    Ok(())
}

/// Every stored score, decayed to time `at`.
pub(crate) fn scores(
    conn: &Connection,
    at: i64,
) -> rusqlite::Result<HashMap<(String, String), f64>> {
    let mut stmt = conn.prepare("SELECT kind, key, score, updated_at FROM palette_frecency")?;
    let rows = stmt.query_map([], |row| {
        let (kind, key, score, updated): (String, String, f64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
        Ok(((kind, key), decay(score, at - updated)))
    })?;
    rows.collect()
}

pub struct Palette {
    store: Store,
    terminal: TerminalConfig,
    spawner: Arc<dyn Spawner>,
}

impl Palette {
    pub fn new(store: Store, terminal: TerminalConfig, spawner: Arc<dyn Spawner>) -> Arc<Self> {
        Arc::new(Self {
            store,
            terminal,
            spawner,
        })
    }

    fn db_error(e: rusqlite::Error) -> RpcError {
        RpcError::internal(format!("palette database: {e}"))
    }

    fn rank(&self, p: RankParams) -> Result<serde_json::Value, RpcError> {
        let frecency = scores(&self.store.conn(), now()).map_err(Self::db_error)?;
        let limit = p.limit.unwrap_or(DEFAULT_RESULTS).clamp(1, MAX_RESULTS);
        Ok(json!(rank::rank(&p.query, &p.items, &frecency, limit)))
    }

    fn record(&self, p: RecordParams) -> Result<(), RpcError> {
        if p.kind.is_empty() || p.key.is_empty() {
            return Err(RpcError::invalid_params("kind and key must not be empty"));
        }
        record(&self.store.conn(), &p.kind, &p.key, now()).map_err(Self::db_error)
    }

    fn launch(&self, p: LaunchParams) -> Result<serde_json::Value, RpcError> {
        let suffix = random_suffix();
        let program = match (&p.exec, &p.argv) {
            (Some(exec), None) => launch::parse_exec(exec).map_err(RpcError::invalid_params)?,
            (None, Some(argv)) => argv.clone(),
            _ => {
                return Err(RpcError::invalid_params(
                    "give exactly one of exec and argv",
                ))
            }
        };
        let name = p
            .name
            .as_deref()
            .unwrap_or_else(|| launch::fallback_id(program.first().map_or("", |a| a)));
        let argv = launch::command(&self.terminal, &program, name, p.terminal, &suffix)
            .map_err(RpcError::invalid_params)?;
        // A launched app starts where its desktop entry says, else at home:
        // the daemon's own working directory means nothing to it.
        let cwd = p
            .cwd
            .filter(|dir| dir.is_absolute() && dir.is_dir())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        let pid = self
            .spawner
            .spawn(&argv, &cwd)
            .map_err(|e| RpcError::internal(format!("cannot start {}: {e}", argv[0])))?;
        tracing::info!("launched {name} (pid {pid})");
        Ok(json!({ "pid": pid }))
    }
}

/// The command that starts `argv` (not in a terminal) the way `app.launch`
/// does: through the configured launcher, in a scope of its own named after
/// `name`. For what strata-core starts by itself (the design viewer).
pub fn scoped_command(
    config: &TerminalConfig,
    argv: &[String],
    name: &str,
) -> Result<Vec<String>, String> {
    launch::command(config, argv, name, false, &random_suffix())
}

/// Eight hex digits, unique enough to keep two launches of the same app from
/// colliding on a unit name.
pub(crate) fn random_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 ^ (d.as_secs() << 20))
        .unwrap_or(0);
    let mixed = (nanos
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9))
    .wrapping_mul(0x2545_F491_4F6C_DD1D);
    format!("{:08x}", (mixed >> 32) as u32)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RankParams {
    #[serde(default)]
    query: String,
    items: Vec<rank::Item>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordParams {
    kind: String,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchParams {
    /// A desktop entry's raw `Exec` value (Quickshell's `execString`), parsed
    /// here per the Desktop Entry spec. Give this or `argv`.
    #[serde(default)]
    exec: Option<String>,
    /// The program and its arguments, literally; nothing in it is
    /// interpreted (no field codes, no quoting). Never a shell string.
    #[serde(default)]
    argv: Option<Vec<String>>,
    /// Names the systemd unit (the desktop id, normally).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    cwd: Option<PathBuf>,
    /// Run inside the configured terminal (`Terminal=true` entries).
    #[serde(default)]
    terminal: bool,
}

pub fn register(registry: &mut Registry, palette: Arc<Palette>) {
    let p = palette.clone();
    registry.register("palette.rank", move |params: RankParams| {
        let p = p.clone();
        async move { p.rank(params) }
    });

    let p = palette.clone();
    registry.register("palette.record", move |params: RecordParams| {
        let p = p.clone();
        async move { p.record(params).map(|()| serde_json::Value::Null) }
    });

    let p = palette.clone();
    registry.register("palette.frecency", move |_: NoParams| {
        let p = p.clone();
        async move {
            let scores = scores(&p.store.conn(), now()).map_err(Palette::db_error)?;
            let mut list: Vec<_> = scores
                .into_iter()
                .map(|((kind, key), score)| json!({ "kind": kind, "key": key, "score": score }))
                .collect();
            list.sort_by(|a, b| {
                b["score"]
                    .as_f64()
                    .partial_cmp(&a["score"].as_f64())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            Ok::<_, RpcError>(json!(list))
        }
    });

    let p = palette;
    registry.register("app.launch", move |params: LaunchParams| {
        let p = p.clone();
        async move { p.launch(params) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::path::Path;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Vec<String>>>);

    impl Spawner for Recorder {
        fn spawn(&self, argv: &[String], _cwd: &Path) -> io::Result<i64> {
            self.0.lock().unwrap().push(argv.to_vec());
            Ok(42)
        }
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../store/migrations/0003_palette.sql"))
            .unwrap();
        conn
    }

    #[test]
    fn a_use_adds_one_and_decays_by_half_every_two_weeks() {
        let conn = db();
        record(&conn, "app", "firefox", 0).unwrap();
        let fresh = scores(&conn, 0).unwrap();
        assert!((fresh[&("app".into(), "firefox".into())] - 1.0).abs() < 1e-9);

        let later = scores(&conn, 14 * 86_400).unwrap();
        assert!((later[&("app".into(), "firefox".into())] - 0.5).abs() < 1e-9);

        // Using it again adds one to the decayed value, not to the raw one.
        record(&conn, "app", "firefox", 14 * 86_400).unwrap();
        let again = scores(&conn, 14 * 86_400).unwrap();
        assert!((again[&("app".into(), "firefox".into())] - 1.5).abs() < 1e-9);
    }

    #[test]
    fn kinds_and_keys_are_independent() {
        let conn = db();
        record(&conn, "app", "x", 0).unwrap();
        record(&conn, "project", "x", 0).unwrap();
        record(&conn, "project", "x", 0).unwrap();
        let s = scores(&conn, 0).unwrap();
        assert_eq!(s.len(), 2);
        assert!((s[&("project".into(), "x".into())] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn recent_use_outranks_old_heavy_use() {
        let conn = db();
        for _ in 0..4 {
            record(&conn, "app", "old", 0).unwrap();
        }
        record(&conn, "app", "new", 70 * 86_400).unwrap();
        let s = scores(&conn, 70 * 86_400).unwrap();
        // 4 uses, five half-lives ago, is 0.125.
        assert!(s[&("app".into(), "new".into())] > s[&("app".into(), "old".into())]);
    }

    fn palette(spawner: Arc<Recorder>) -> Arc<Palette> {
        let terminal = TerminalConfig {
            launcher: vec!["systemd-run".into(), "--user".into(), "--scope".into()],
            ..TerminalConfig::default()
        };
        Palette::new(Store::open_in_memory().unwrap(), terminal, spawner)
    }

    #[test]
    fn rank_uses_recorded_choices() {
        let p = palette(Arc::default());
        let items = || {
            serde_json::from_value::<Vec<rank::Item>>(json!([
                {"kind": "app", "key": "files", "label": "Files"},
                {"kind": "app", "key": "firefox", "label": "Firefox"},
            ]))
            .unwrap()
        };
        let rank = |p: &Palette| {
            let out = p
                .rank(RankParams {
                    query: "fi".into(),
                    items: items(),
                    limit: None,
                })
                .unwrap();
            out[0]["index"].as_u64().unwrap()
        };
        assert_eq!(rank(&p), 0);
        for _ in 0..3 {
            p.record(RecordParams {
                kind: "app".into(),
                key: "firefox".into(),
            })
            .unwrap();
        }
        assert_eq!(rank(&p), 1);
        assert!(p
            .record(RecordParams {
                kind: "".into(),
                key: "x".into()
            })
            .is_err());
    }

    #[test]
    fn launch_goes_through_the_launcher() {
        let spawner = Arc::new(Recorder::default());
        let p = palette(spawner.clone());
        let out = p
            .launch(LaunchParams {
                exec: Some("firefox %u".into()),
                argv: None,
                name: Some("firefox".into()),
                cwd: None,
                terminal: false,
            })
            .unwrap();
        assert_eq!(out["pid"], 42);
        let ran = spawner.0.lock().unwrap();
        assert_eq!(ran.len(), 1);
        assert_eq!(&ran[0][..3], ["systemd-run", "--user", "--scope"]);
        assert!(ran[0][3].starts_with("--unit=app-strata-firefox-"));
        assert_eq!(&ran[0][4..], ["--", "firefox"]);
    }

    #[test]
    fn an_argv_without_a_name_is_named_after_its_program() {
        let spawner = Arc::new(Recorder::default());
        let p = palette(spawner.clone());
        p.launch(LaunchParams {
            exec: None,
            argv: Some(vec!["/usr/bin/my-tool".into(), "--x".into()]),
            name: None,
            cwd: None,
            terminal: false,
        })
        .unwrap();
        let ran = spawner.0.lock().unwrap();
        assert!(
            ran[0][3].starts_with(r"--unit=app-strata-my\x2dtool-"),
            "{:?}",
            ran[0]
        );
    }

    #[test]
    fn argv_is_literal_and_exec_is_parsed() {
        let spawner = Arc::new(Recorder::default());
        let p = palette(spawner.clone());
        let run = |exec: Option<&str>, argv: Option<Vec<String>>| {
            p.launch(LaunchParams {
                exec: exec.map(String::from),
                argv,
                name: Some("x".into()),
                cwd: None,
                terminal: false,
            })
        };
        run(None, Some(vec!["foo".into(), "%%u".into()])).unwrap();
        run(Some("foo --fmt=%%u"), None).unwrap();
        assert!(run(None, None).is_err());
        assert!(run(Some("foo"), Some(vec!["foo".into()])).is_err());
        let ran = spawner.0.lock().unwrap();
        assert_eq!(ran[0].last().unwrap(), "%%u");
        assert_eq!(ran[1].last().unwrap(), "--fmt=%u");
    }

    #[test]
    fn launching_nothing_is_invalid() {
        let p = palette(Arc::default());
        let err = p
            .launch(LaunchParams {
                exec: None,
                argv: Some(vec![]),
                name: None,
                cwd: None,
                terminal: false,
            })
            .unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    }

    #[test]
    fn suffixes_differ() {
        assert_ne!(random_suffix(), random_suffix());
    }
}
