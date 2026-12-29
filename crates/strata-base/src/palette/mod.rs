//! What a palette asks its daemon for on every desktop (#8): its entries
//! ranked by match and by how often and recently each was picked.
//!
//! - `palette.rank {query, items, limit?}`: the matches, best first.
//! - `palette.record {kind, key}`: note that an entry was chosen.
//! - `palette.frecency`: the stored scores (debugging, and a client that
//!   wants to rank for itself).
//!
//! The entries are the client's. See docs/protocol.md.

pub mod rank;

use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::json;
use strata_ipc::RpcError;

use crate::rpc::Registry;
use crate::store::Store;

/// Frecency halves every two weeks without a use.
const HALF_LIFE_SECS: f64 = 14.0 * 86_400.0;
const MAX_RESULTS: usize = 200;
const DEFAULT_RESULTS: usize = 50;

fn decay(score: f64, age_secs: i64) -> f64 {
    score * 0.5f64.powf(age_secs.max(0) as f64 / HALF_LIFE_SECS)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Adds one use of (`kind`, `key`) at time `at`.
pub fn record(conn: &Connection, kind: &str, key: &str, at: i64) -> rusqlite::Result<()> {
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
pub fn scores(conn: &Connection, at: i64) -> rusqlite::Result<HashMap<(String, String), f64>> {
    let mut stmt = conn.prepare("SELECT kind, key, score, updated_at FROM palette_frecency")?;
    let rows = stmt.query_map([], |row| {
        let (kind, key, score, updated): (String, String, f64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
        Ok(((kind, key), decay(score, at - updated)))
    })?;
    rows.collect()
}

struct Ranking {
    store: Store,
}

impl Ranking {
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

pub fn register(registry: &mut Registry, store: Store) {
    let ranking = Arc::new(Ranking { store });
    let p = ranking.clone();
    registry.register("palette.rank", move |params: RankParams| {
        let p = p.clone();
        async move { p.rank(params) }
    });

    let p = ranking.clone();
    registry.register("palette.record", move |params: RecordParams| {
        let p = p.clone();
        async move { p.record(params).map(|()| serde_json::Value::Null) }
    });

    let p = ranking;
    registry.register("palette.frecency", move |_: NoParams| {
        let p = p.clone();
        async move {
            let scores = scores(&p.store.conn(), now()).map_err(Ranking::db_error)?;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::store::MIGRATIONS[2].sql).unwrap();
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

    #[test]
    fn rank_uses_recorded_choices() {
        let p = Ranking {
            store: Store::open_in_memory().unwrap(),
        };
        let items = || {
            serde_json::from_value::<Vec<rank::Item>>(json!([
                {"kind": "app", "key": "files", "label": "Files"},
                {"kind": "app", "key": "firefox", "label": "Firefox"},
            ]))
            .unwrap()
        };
        let rank = |p: &Ranking| {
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
}
