//! What agents spend: estimated dollars and tokens per agent and day, for
//! the overlay's "spend this week" tile and `strata agent spend`.
//!
//! Two sources, one table (`agent_spend`, migration `0010_agent_spend.sql`):
//!
//! - **Hosted agents**: the Agent SDK's `result` messages. Each carries the
//!   session's running totals (`total_cost_usd`, and tokens by model in
//!   `model_usage`), so a turn costs the difference from the session's
//!   previous result; the sum over a session is the SDK's own figure.
//! - **Terminal agents**: Claude Code's transcripts, read when a turn ends
//!   ([`transcript`]) and priced with [`prices`]. Responses are counted by
//!   their API message id, once, however often the transcript is read.
//!
//! Both are estimates: the SDK prices tokens with a table of its own, and
//! on a subscription nothing is billed per token at all. The `spend` part
//! says so (`estimate: true`), and the tile does.
//!
//! **No turn counted twice.** A hosted agent's hooks are ignored, so its
//! transcript is never read while it is hosted. When a session moves to a
//! terminal (#67) the reader starts reading its transcript, which holds the
//! hosted turns too: entries written up to the session's last SDK result
//! are skipped, because that result's total covered them. That is the one
//! rule; the agent's `handed_off_at` plays no part in it. A hand-off is one
//! way, so no SDK result follows a transcript read. (Were one to, what the
//! transcript counted is in the session's SDK baseline, so the difference
//! leaves it out; but a lower, restored total would count in full.)

pub mod prices;
pub mod transcript;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;

use prices::Usage;
use strata_base::store::Store;

/// Transcript entries older than this are not counted, and the ids of the
/// ones counted are forgotten after [`SEEN_RETENTION_MS`].
pub const COUNT_HORIZON_MS: i64 = 35 * 24 * 60 * 60 * 1000;
/// Longer than [`COUNT_HORIZON_MS`], so an id is never forgotten while its
/// entry could still be counted.
pub const SEEN_RETENTION_MS: i64 = 40 * 24 * 60 * 60 * 1000;
/// Transcript files whose read position is remembered; past this the
/// positions are dropped (rereading counts nothing twice, it only costs
/// time).
const MAX_TAILS: usize = 1024;

/// Who spent: the agent, and where it was working at the time.
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    pub agent: String,
    pub project: Option<i64>,
    pub project_name: Option<String>,
    pub name: String,
}

/// A terminal agent's transcript, to read for what is new.
#[derive(Debug, Clone)]
pub struct TranscriptJob {
    pub owner: Owner,
    pub path: PathBuf,
    /// The session ended: forget the read positions afterwards.
    pub last: bool,
}

/// Dollars and tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub cost_usd: f64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
}

/// One project's or agent's share.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    /// For an agent's share: its id and name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub project: Option<i64>,
    pub project_name: Option<String>,
    #[serde(flatten)]
    pub totals: Totals,
}

/// The `spend` part, and what `agent.spend` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// The first day counted (local time, YYYY-MM-DD): this week's Monday
    /// unless asked otherwise.
    pub since: String,
    #[serde(flatten)]
    pub totals: Totals,
    /// Always true: these are estimates from API list prices, not a bill.
    pub estimate: bool,
    /// Most expensive first; `project: null` is spend outside every
    /// project.
    pub projects: Vec<Share>,
    /// Most expensive first. Only in `agent.spend`'s answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<Share>>,
}

pub struct Spend {
    store: Store,
    /// Transcript file -> bytes already read.
    tails: Mutex<HashMap<PathBuf, u64>>,
    /// Models already reported as missing from the price table.
    unpriced: Mutex<HashSet<String>>,
    /// Transcripts waiting to be read, by the service's run loop.
    jobs: Mutex<Vec<TranscriptJob>>,
    pub(super) wake: tokio::sync::Notify,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A transcript path a hook may name: absolute, and a `.jsonl` file.
pub fn transcript_path(path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    (path.is_absolute() && path.extension().is_some_and(|x| x == "jsonl")).then(|| path.to_owned())
}

fn add(
    conn: &Connection,
    owner: &Owner,
    at: i64,
    source: &str,
    t: &Totals,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO agent_spend (agent, day, source, project, project_name, name, cost_usd,
                                  input_tokens, output_tokens, cache_read_tokens, cache_write_tokens)
         VALUES (?1, date(?2 / 1000, 'unixepoch', 'localtime'), ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (agent, day, source) DO UPDATE SET
             project = excluded.project,
             project_name = excluded.project_name,
             name = excluded.name,
             cost_usd = cost_usd + excluded.cost_usd,
             input_tokens = input_tokens + excluded.input_tokens,
             output_tokens = output_tokens + excluded.output_tokens,
             cache_read_tokens = cache_read_tokens + excluded.cache_read_tokens,
             cache_write_tokens = cache_write_tokens + excluded.cache_write_tokens",
        params![
            owner.agent,
            at,
            source,
            owner.project,
            owner.project_name,
            owner.name,
            t.cost_usd,
            t.input_tokens,
            t.output_tokens,
            t.cache_read_tokens,
            t.cache_write_tokens
        ],
    )?;
    Ok(())
}

fn int(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// The tokens a result reports, and whether they are the session's running
/// totals (`model_usage`, summed over models, subagents included) or only
/// this turn's main loop (`usage`, when there is no `model_usage`).
fn result_tokens(result: &Value) -> (Totals, bool) {
    if let Some(models) = result
        .get("model_usage")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty())
    {
        let mut t = Totals::default();
        for m in models.values() {
            t.input_tokens += int(m, "inputTokens");
            t.output_tokens += int(m, "outputTokens");
            t.cache_read_tokens += int(m, "cacheReadInputTokens");
            t.cache_write_tokens += int(m, "cacheCreationInputTokens");
        }
        return (t, true);
    }
    let usage = result.get("usage").unwrap_or(&Value::Null);
    let t = Totals {
        cost_usd: 0.0,
        input_tokens: int(usage, "input_tokens"),
        output_tokens: int(usage, "output_tokens"),
        cache_read_tokens: int(usage, "cache_read_input_tokens"),
        cache_write_tokens: int(usage, "cache_creation_input_tokens"),
    };
    (t, false)
}

/// `now` running total after `before`: what was added since. A total lower
/// than before means the count started over (a session resumed by a Claude
/// Code that does not restore its totals), so all of it is new.
fn since(now: f64, before: f64) -> f64 {
    if now + 1e-9 >= before {
        (now - before).max(0.0)
    } else {
        now
    }
}

fn since_i(now: i64, before: i64) -> i64 {
    if now >= before {
        now - before
    } else {
        now
    }
}

impl Spend {
    pub fn new(store: Store) -> Self {
        let spend = Self {
            store,
            tails: Mutex::default(),
            unpriced: Mutex::default(),
            jobs: Mutex::default(),
            wake: tokio::sync::Notify::new(),
        };
        spend.prune(super::now_ms());
        spend
    }

    /// Forgets the ids of transcript entries too old to be counted again.
    pub fn prune(&self, now: i64) {
        let conn = self.store.conn();
        if let Err(err) = conn.execute(
            "DELETE FROM agent_spend_seen WHERE at < ?1",
            [now - SEEN_RETENTION_MS],
        ) {
            tracing::warn!("cannot prune agent spend: {err}");
        }
    }

    /// A hosted agent's SDK message. Only `result` messages count. Returns
    /// whether anything was added.
    pub fn record_result(&self, owner: &Owner, message: &Value, now: i64) -> bool {
        if message.get("type").and_then(Value::as_str) != Some("result") {
            return false;
        }
        // Missing, or zeroed by a crash: nothing to learn from it.
        let Some(total) = message
            .get("total_cost_usd")
            .and_then(Value::as_f64)
            .filter(|c| *c > 0.0)
        else {
            return false;
        };
        let uuid = message.get("uuid").and_then(Value::as_str);
        let (tokens, running) = result_tokens(message);
        let mut conn = self.store.conn();
        let result = (|| -> rusqlite::Result<bool> {
            let tx = conn.transaction()?;
            let before: Option<(Totals, Option<String>)> = tx
                .query_row(
                    "SELECT cost_usd, input_tokens, output_tokens, cache_read_tokens,
                            cache_write_tokens, last_result
                     FROM agent_spend_sessions WHERE agent = ?1",
                    [&owner.agent],
                    |r| {
                        Ok((
                            Totals {
                                cost_usd: r.get(0)?,
                                input_tokens: r.get(1)?,
                                output_tokens: r.get(2)?,
                                cache_read_tokens: r.get(3)?,
                                cache_write_tokens: r.get(4)?,
                            },
                            r.get(5)?,
                        ))
                    },
                )
                .optional()?;
            let (before, last) = before.unwrap_or_default();
            if uuid.is_some() && last.as_deref() == uuid {
                return Ok(false);
            }
            let (turn, after) = if running {
                let turn = Totals {
                    cost_usd: since(total, before.cost_usd),
                    input_tokens: since_i(tokens.input_tokens, before.input_tokens),
                    output_tokens: since_i(tokens.output_tokens, before.output_tokens),
                    cache_read_tokens: since_i(tokens.cache_read_tokens, before.cache_read_tokens),
                    cache_write_tokens: since_i(
                        tokens.cache_write_tokens,
                        before.cache_write_tokens,
                    ),
                };
                (
                    turn,
                    Totals {
                        cost_usd: total,
                        ..tokens
                    },
                )
            } else {
                // Only this turn's tokens: the running count is ours.
                let turn = Totals {
                    cost_usd: since(total, before.cost_usd),
                    ..tokens
                };
                let after = Totals {
                    cost_usd: total,
                    input_tokens: before.input_tokens + tokens.input_tokens,
                    output_tokens: before.output_tokens + tokens.output_tokens,
                    cache_read_tokens: before.cache_read_tokens + tokens.cache_read_tokens,
                    cache_write_tokens: before.cache_write_tokens + tokens.cache_write_tokens,
                };
                (turn, after)
            };
            add(&tx, owner, now, "sdk", &turn)?;
            tx.execute(
                "INSERT OR REPLACE INTO agent_spend_sessions
                     (agent, cost_usd, input_tokens, output_tokens, cache_read_tokens,
                      cache_write_tokens, last_result, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    owner.agent,
                    after.cost_usd,
                    after.input_tokens,
                    after.output_tokens,
                    after.cache_read_tokens,
                    after.cache_write_tokens,
                    uuid,
                    now
                ],
            )?;
            tx.commit()?;
            Ok(true)
        })();
        result.unwrap_or_else(|err| {
            tracing::warn!("cannot record spend for {}: {err}", owner.agent);
            false
        })
    }

    /// Queues a transcript for the run loop to read.
    pub fn queue(&self, job: TranscriptJob) {
        lock(&self.jobs).push(job);
        self.wake.notify_one();
    }

    /// Reads every queued transcript. Returns whether anything was added.
    pub fn run_queued(&self, now: i64) -> bool {
        let jobs = std::mem::take(&mut *lock(&self.jobs));
        let mut changed = false;
        for job in jobs {
            changed |= self.count_transcript(&job, now);
        }
        changed
    }

    /// Counts what is new in a terminal agent's transcript and its
    /// subagents'. Returns whether anything was added.
    pub fn count_transcript(&self, job: &TranscriptJob, now: i64) -> bool {
        let files = transcript::files(&job.path);
        let mut entries = Vec::new();
        {
            let mut tails = lock(&self.tails);
            if tails.len() >= MAX_TAILS {
                tails.clear();
            }
            for file in &files {
                let offset = tails.get(file).copied().unwrap_or(0);
                match transcript::read_from(file, offset) {
                    Ok((text, end)) => {
                        entries.extend(transcript::entries(&text, now));
                        if job.last {
                            tails.remove(file);
                        } else {
                            tails.insert(file.clone(), end);
                        }
                    }
                    Err(err) => {
                        tracing::debug!("cannot read transcript {}: {err}", file.display());
                    }
                }
            }
        }
        if entries.is_empty() {
            return false;
        }

        let mut conn = self.store.conn();
        let result = (|| -> rusqlite::Result<bool> {
            let tx = conn.transaction()?;
            // Turns up to the last SDK result were counted from it.
            let counted_by_sdk: i64 = tx
                .query_row(
                    "SELECT updated_at FROM agent_spend_sessions WHERE agent = ?1",
                    [&job.owner.agent],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(i64::MIN);
            let horizon = now - COUNT_HORIZON_MS;
            let mut added = 0.0;
            let mut changed = false;
            for e in &entries {
                if e.at <= counted_by_sdk || e.at < horizon {
                    continue;
                }
                let new = tx.execute(
                    "INSERT OR IGNORE INTO agent_spend_seen (key, at) VALUES (?1, ?2)",
                    params![e.key, e.at],
                )?;
                if new == 0 {
                    continue;
                }
                let cost = match prices::lookup(&e.model) {
                    Some(price) => prices::cost(price, &e.usage),
                    None => {
                        if lock(&self.unpriced).insert(e.model.clone()) {
                            tracing::warn!(
                                "no price for model {}: its tokens are counted at $0",
                                e.model
                            );
                        }
                        0.0
                    }
                };
                let u: &Usage = &e.usage;
                let t = Totals {
                    cost_usd: cost,
                    input_tokens: u.input as i64,
                    output_tokens: u.output as i64,
                    cache_read_tokens: u.cache_read as i64,
                    cache_write_tokens: u.cache_write as i64,
                };
                add(&tx, &job.owner, e.at, "transcript", &t)?;
                added += cost;
                changed = true;
            }
            if added > 0.0 {
                tx.execute(
                    "UPDATE agent_spend_sessions SET cost_usd = cost_usd + ?2 WHERE agent = ?1",
                    params![job.owner.agent, added],
                )?;
            }
            tx.commit()?;
            Ok(changed)
        })();
        result.unwrap_or_else(|err| {
            tracing::warn!("cannot record spend for {}: {err}", job.owner.agent);
            false
        })
    }

    /// Spend from `since` (YYYY-MM-DD, local time; default this week's
    /// Monday) up to now, by project, and by agent if `agents`.
    pub fn summary(
        &self,
        now: i64,
        since: Option<&str>,
        agents: bool,
    ) -> rusqlite::Result<Summary> {
        let conn = self.store.conn();
        let since: String = match since {
            Some(day) => day.to_owned(),
            None => conn.query_row(
                "SELECT date(?1 / 1000, 'unixepoch', 'localtime', '-6 days', 'weekday 1')",
                [now],
                |r| r.get(0),
            )?,
        };
        let totals = |r: &rusqlite::Row, from: usize| -> rusqlite::Result<Totals> {
            Ok(Totals {
                cost_usd: r.get(from)?,
                input_tokens: r.get(from + 1)?,
                output_tokens: r.get(from + 2)?,
                cache_read_tokens: r.get(from + 3)?,
                cache_write_tokens: r.get(from + 4)?,
            })
        };
        const SUMS: &str = "coalesce(sum(cost_usd), 0), coalesce(sum(input_tokens), 0),
                            coalesce(sum(output_tokens), 0), coalesce(sum(cache_read_tokens), 0),
                            coalesce(sum(cache_write_tokens), 0)";
        let all = conn.query_row(
            &format!("SELECT {SUMS} FROM agent_spend WHERE day >= ?1"),
            [&since],
            |r| totals(r, 0),
        )?;
        let mut stmt = conn.prepare(&format!(
            "SELECT project, max(project_name), {SUMS} FROM agent_spend WHERE day >= ?1
             GROUP BY project ORDER BY sum(cost_usd) DESC, project"
        ))?;
        let projects = stmt
            .query_map([&since], |r| {
                Ok(Share {
                    agent: None,
                    name: None,
                    project: r.get(0)?,
                    project_name: r.get(1)?,
                    totals: totals(r, 2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let agents = if agents {
            let mut stmt = conn.prepare(&format!(
                "SELECT agent, max(name), max(project), max(project_name), {SUMS}
                 FROM agent_spend WHERE day >= ?1
                 GROUP BY agent ORDER BY sum(cost_usd) DESC, agent"
            ))?;
            let rows = stmt
                .query_map([&since], |r| {
                    Ok(Share {
                        agent: Some(r.get(0)?),
                        name: Some(r.get(1)?),
                        project: r.get(2)?,
                        project_name: r.get(3)?,
                        totals: totals(r, 4)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Some(rows)
        } else {
            None
        };
        Ok(Summary {
            since,
            totals: all,
            estimate: true,
            projects,
            agents,
        })
    }
}

#[cfg(test)]
mod tests;
