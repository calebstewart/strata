//! Searching sessions' conversations from the palette (#253).
//!
//! - **The transcripts** (`session_transcripts`,
//!   `store/migrations/0032_session_transcripts.sql`): every hosted session
//!   with a brief keeps its prompts and replies, as the intake archive
//!   keeps an intake conversation's ([`archive::archive_text`]: no tool
//!   input or output, none of strata's own prompts). Bounded: the first
//!   [`HEAD_BYTES`] are kept, then the newest [`TAIL_BYTES`] (older text is
//!   dropped from the front, at a turn's boundary when there is one); and
//!   [`TOTAL_BYTES`] for all sessions, over which the ones active longest
//!   ago are dropped (their brief stays searchable). Each row is in
//!   `history_index` as kind `transcript`, kept in step by triggers, so the
//!   orchestrator's `search_history` finds them too.
//! - **Kept current**: at each hosted turn's end ([`after_turn`]) and when
//!   the user closes a session, the transcript is read on from where it was
//!   last read. At startup, [`backfill`] indexes sessions that have a brief
//!   and no row yet, newest first, while there is room under the cap.
//! - **`agent.history.search`** (`{query?, project?, limit?}`): one hit per
//!   session or parked idea, best first, in `project` or in every project.
//!   A session is found by its title, its brief or its conversation; a
//!   parked idea by its title, its brief or its archived conversation.
//!   Other intake conversations (closed, or started as a session) are left
//!   out: there is nothing to open. An empty query lists the most recently
//!   active. Each hit has an excerpt (one line, about
//!   [`archive::EXCERPT_CHARS`]) and where the query's words are in it
//!   (`marks`, `[start, length]` in UTF-16 units, as QML counts), and its
//!   state: `open` (a live agent), `closed` (`agent.reopen` can bring it
//!   back), `gone` (neither) or `parked` (an idea). Titles and excerpts are
//!   agents' and the user's words: cleaned as titles are, shown as plain
//!   text.
//!
//! [`after_turn`]: AgentService::after_turn
//! [`backfill`]: AgentService::backfill

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;

use super::archive::{self, EXCERPT_CHARS};
use super::host::{hosted_id, HOSTED_ADAPTER};
use super::messages::transcript::{self, Locator};
use super::title::{self, MAX_TITLE_CHARS};
use super::{brief, idea, now_ms, AgentService};
use strata_base::rpc::Registry;
use strata_base::store::Store;

/// The start of a conversation that is kept, in bytes.
pub const HEAD_BYTES: usize = 64 * 1024;
/// The newest part of a conversation that is kept, in bytes.
pub const TAIL_BYTES: usize = 192 * 1024;
/// All sessions' text, in bytes.
pub const TOTAL_BYTES: i64 = 32 * 1024 * 1024;
/// Hits a search returns: by default, and at most.
const DEFAULT_HITS: usize = 30;
const MAX_HITS: usize = 100;
/// Rows read from the index before keeping each session's best.
const MAX_ROWS: i64 = 400;
/// Tokens FTS5's `snippet` takes around a match.
const SNIPPET_TOKENS: i64 = 40;
/// What `snippet` puts around a match: private-use characters, which
/// cleaning keeps and the excerpt drops.
const MARK_OPEN: char = '\u{E000}';
const MARK_CLOSE: char = '\u{E001}';

/// One indexing at a time: a turn's end, a close and the backfill may
/// read the same transcript.
static INDEXING: Mutex<()> = Mutex::new(());

/// The largest index at or below `at` that is a character boundary.
fn floor_boundary(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The smallest index at or above `at` that is a character boundary.
fn ceil_boundary(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// Adds `text` (turns as [`archive::archive_text`] joins them) to a
/// conversation kept as `head` and `tail`, within [`HEAD_BYTES`] and
/// [`TAIL_BYTES`].
pub fn append(head: &mut String, tail: &mut String, text: &str) {
    let mut text = text.trim_matches('\n');
    if text.is_empty() {
        return;
    }
    if tail.is_empty() {
        let sep = if head.is_empty() { 0 } else { 2 };
        if head.len() + sep + text.len() <= HEAD_BYTES {
            if sep > 0 {
                head.push_str("\n\n");
            }
            head.push_str(text);
            return;
        }
        if head.is_empty() {
            let cut = floor_boundary(text, HEAD_BYTES);
            head.push_str(&text[..cut]);
            text = text[cut..].trim_start_matches('\n');
            if text.is_empty() {
                return;
            }
        }
    }
    if !tail.is_empty() {
        tail.push_str("\n\n");
    }
    tail.push_str(text);
    if tail.len() > TAIL_BYTES {
        let mut start = ceil_boundary(tail, tail.len() - TAIL_BYTES);
        // At a turn's boundary, if one is in what is kept.
        if let Some(at) = tail[start..].find("\n\n") {
            start += at + 2;
        }
        tail.drain(..start);
    }
}

/// A session's row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub active_at: i64,
    pub read_to: u64,
    pub head: String,
    pub tail: String,
}

pub fn get(conn: &Connection, agent: &str) -> rusqlite::Result<Option<Row>> {
    conn.query_row(
        "SELECT active_at, read_to, head, tail FROM session_transcripts WHERE agent = ?1",
        [agent],
        |r| {
            Ok(Row {
                active_at: r.get(0)?,
                read_to: r.get::<_, i64>(1)?.max(0) as u64,
                head: r.get(2)?,
                tail: r.get(3)?,
            })
        },
    )
    .optional()
}

/// Saves `agent`'s row, with its brief's project and start. An agent with
/// no brief has none.
fn save(conn: &Connection, agent: &str, row: &Row) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "INSERT INTO session_transcripts (agent, project, started_at, active_at, read_to, head, tail)
         SELECT agent, project, created_at, ?2, ?3, ?4, ?5 FROM session_briefs WHERE agent = ?1
         ON CONFLICT (agent) DO UPDATE SET
             project = excluded.project,
             active_at = excluded.active_at,
             read_to = excluded.read_to,
             head = excluded.head,
             tail = excluded.tail",
        params![agent, row.active_at, row.read_to as i64, row.head, row.tail],
    )?;
    Ok(n > 0)
}

/// All sessions' text, in bytes.
pub fn total_bytes(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT coalesce(sum(length(CAST(head AS BLOB)) + length(CAST(tail AS BLOB))), 0)
         FROM session_transcripts",
        [],
        |r| r.get(0),
    )
}

/// Drops the sessions active longest ago until all of them fit in `cap`
/// bytes. How many were dropped.
pub fn enforce_cap(conn: &Connection, cap: i64) -> rusqlite::Result<usize> {
    let mut total = total_bytes(conn)?;
    if total <= cap {
        return Ok(0);
    }
    let oldest: Vec<(String, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT agent, length(CAST(head AS BLOB)) + length(CAST(tail AS BLOB))
             FROM session_transcripts ORDER BY active_at, agent",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut dropped = 0;
    for (agent, bytes) in oldest {
        if total <= cap {
            break;
        }
        conn.execute("DELETE FROM session_transcripts WHERE agent = ?1", [&agent])?;
        total -= bytes;
        dropped += 1;
    }
    Ok(dropped)
}

/// Logs how many sessions' conversations are kept and how big they are,
/// against [`TOTAL_BYTES`].
pub fn log_size(conn: &Connection) {
    let count = conn.query_row("SELECT count(*) FROM session_transcripts", [], |r| {
        r.get::<_, i64>(0)
    });
    match count.and_then(|n| total_bytes(conn).map(|b| (n, b))) {
        Ok((n, bytes)) => tracing::info!(
            "session conversations: {n} kept, {} of {} KiB",
            bytes / 1024,
            TOTAL_BYTES / 1024
        ),
        Err(err) => tracing::warn!("cannot read the session conversations' size: {err}"),
    }
}

/// When `path` last changed, Unix ms.
fn modified_ms(path: &Path) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    let ms = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    i64::try_from(ms).ok()
}

/// Reads `agent`'s transcript at `path` on from where it was last read
/// (from the start if it shrank: it was replaced), and saves what is new.
/// Whether its row changed.
pub fn index(store: &Store, agent: &str, path: &Path, cap: i64) -> Result<bool, String> {
    let _one = INDEXING.lock().unwrap_or_else(|e| e.into_inner());
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let previous = get(&store.conn(), agent).map_err(|e| e.to_string())?;
    let mut row = match previous {
        Some(r) if r.read_to == len => return Ok(false),
        Some(r) if r.read_to < len => r,
        _ => Row {
            active_at: 0,
            read_to: 0,
            head: String::new(),
            tail: String::new(),
        },
    };
    let (turns, end) = transcript::turns_from(path, row.read_to).map_err(|e| e.to_string())?;
    if end == row.read_to && row.read_to > 0 {
        // Only a line still being written.
        return Ok(false);
    }
    let (_, text) = archive::archive_text(&turns);
    append(&mut row.head, &mut row.tail, &text);
    row.read_to = end;
    row.active_at = modified_ms(path).unwrap_or_else(now_ms);
    let conn = store.conn();
    let saved = save(&conn, agent, &row).map_err(|e| e.to_string())?;
    if saved {
        enforce_cap(&conn, cap).map_err(|e| e.to_string())?;
    }
    Ok(saved)
}

// ---- Search ----

/// What a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HitKind {
    Session,
    Idea,
}

/// One hit, as `agent.history.search` returns it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub kind: HitKind,
    /// A session's agent id; `None` for an idea.
    pub agent: Option<String>,
    /// A parked idea's id; `None` for a session.
    pub idea: Option<i64>,
    pub project: Option<i64>,
    pub project_name: Option<String>,
    pub title: String,
    /// Where the query was found: `title`, `brief`, `transcript` or
    /// `conversation` (a parked idea's); `recent` for an empty query.
    pub matched: &'static str,
    pub excerpt: String,
    /// Where the query's words are in `excerpt`: `[start, length]`, in
    /// UTF-16 units.
    pub marks: Vec<[usize; 2]>,
    /// Its last activity, Unix ms.
    pub at: i64,
    /// `open`, `closed`, `gone` (sessions; filled in by the caller, which
    /// knows its agents) or `parked` (ideas).
    pub state: &'static str,
}

/// `raw`, a snippet with matches between [`MARK_OPEN`] and [`MARK_CLOSE`],
/// as one cleaned line and where the matches are in it.
pub fn excerpt(raw: &str) -> (String, Vec<[usize; 2]>) {
    let line = title::clean_line(raw, EXCERPT_CHARS).unwrap_or_default();
    let mut out = String::with_capacity(line.len());
    let mut marks = Vec::new();
    let mut at = 0usize;
    let mut open: Option<usize> = None;
    for c in line.chars() {
        match c {
            MARK_OPEN => open = open.or(Some(at)),
            MARK_CLOSE => {
                if let Some(start) = open.take().filter(|s| *s < at) {
                    marks.push([start, at - start]);
                }
            }
            c => {
                out.push(c);
                at += c.len_utf16();
            }
        }
    }
    if let Some(start) = open.filter(|s| *s < at) {
        marks.push([start, at - start]);
    }
    (out, marks)
}

/// A session's title: its brief's, else its brief's first line, else its
/// branch.
fn brief_title(b: &brief::Brief) -> String {
    b.title
        .as_deref()
        .and_then(title::clean)
        .or_else(|| b.brief.lines().find_map(title::clean))
        .or_else(|| title::clean_line(&b.branch, MAX_TITLE_CHARS))
        .unwrap_or_else(|| "(untitled)".to_owned())
}

/// When a session was last active: its transcript's last change, else its
/// brief's creation.
fn session_at(conn: &Connection, b: &brief::Brief) -> i64 {
    get(conn, &b.agent)
        .ok()
        .flatten()
        .map_or(b.created_at, |r| r.active_at.max(b.created_at))
}

fn session_hit(conn: &Connection, b: &brief::Brief, matched: &'static str, raw: &str) -> Hit {
    let (excerpt, marks) = excerpt(raw);
    Hit {
        kind: HitKind::Session,
        agent: Some(b.agent.clone()),
        idea: None,
        project: b.project,
        project_name: None,
        title: brief_title(b),
        matched,
        excerpt,
        marks,
        at: session_at(conn, b),
        state: "gone",
    }
}

fn idea_hit(record: &idea::IdeaRecord, matched: &'static str, raw: &str) -> Hit {
    let (excerpt, marks) = excerpt(raw);
    Hit {
        kind: HitKind::Idea,
        agent: None,
        idea: Some(record.id),
        project: Some(record.project),
        project_name: None,
        title: title::clean(&record.title).unwrap_or_else(|| "(untitled)".to_owned()),
        matched,
        excerpt,
        marks,
        at: record.touched_at,
        state: "parked",
    }
}

/// The parked idea whose conversation is Claude Code's `session`.
fn parked_idea_of(conn: &Connection, session: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT id FROM project_ideas WHERE session = ?1 AND status = 'parked'
         ORDER BY touched_at DESC LIMIT 1",
        [session],
        |r| r.get(0),
    )
    .optional()
}

/// The most recently active sessions and parked ideas, of `project` or of
/// every project.
fn recent(conn: &Connection, project: Option<i64>, limit: usize) -> rusqlite::Result<Vec<Hit>> {
    let mut hits = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT b.agent FROM session_briefs b
             LEFT JOIN session_transcripts t ON t.agent = b.agent
             WHERE ?1 IS NULL OR b.project = ?1
             ORDER BY max(b.created_at, coalesce(t.active_at, 0)) DESC, b.agent
             LIMIT ?2",
        )?;
        let agents: Vec<String> = stmt
            .query_map(params![project, limit as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for agent in agents {
            if let Some(b) = brief::get(conn, &agent)? {
                hits.push(session_hit(conn, &b, "recent", &b.brief));
            }
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT id FROM project_ideas
             WHERE status = 'parked' AND (?1 IS NULL OR project = ?1)
             ORDER BY touched_at DESC, id DESC LIMIT ?2",
        )?;
        let ids: Vec<i64> = stmt
            .query_map(params![project, limit as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            if let Some(record) = idea::get(conn, id)? {
                hits.push(idea_hit(&record, "recent", &record.brief));
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.at));
    hits.truncate(limit);
    Ok(hits)
}

/// Searches sessions and parked ideas, of `project` or of every project:
/// at most `limit`, best first, one hit each. `state` is left `gone` for
/// sessions: the caller knows which are open or closed.
pub fn search(
    conn: &Connection,
    query: &str,
    project: Option<i64>,
    limit: usize,
) -> rusqlite::Result<Vec<Hit>> {
    let Some(expr) = archive::match_expr(query) else {
        return recent(conn, project, limit);
    };
    let rows: Vec<(String, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT kind, ref, snippet(history_index, 1, char(57344), char(57345), '…', ?3)
             FROM history_index
             WHERE history_index MATCH ?1 AND (?2 IS NULL OR project = ?2)
               AND (kind IN ('session', 'transcript')
                    OR (kind = 'idea' AND ref IN
                        (SELECT CAST(id AS TEXT) FROM project_ideas WHERE status = 'parked'))
                    OR (kind = 'conversation' AND ref IN
                        (SELECT session FROM project_ideas WHERE status = 'parked')))
             ORDER BY bm25(history_index, 3.0, 1.0)
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(params![expr, project, SNIPPET_TOKENS, MAX_ROWS], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    for (kind, id, snippet) in rows {
        if hits.len() >= limit {
            break;
        }
        // Words of the query in the body; none means the title matched.
        let in_body = snippet.contains(MARK_OPEN);
        let hit = match kind.as_str() {
            "session" | "transcript" => {
                if !seen.insert(format!("s:{id}")) {
                    continue;
                }
                let Some(b) = brief::get(conn, &id)? else {
                    continue;
                };
                let matched = match (kind.as_str(), in_body) {
                    ("transcript", _) => "transcript",
                    (_, true) => "brief",
                    _ => "title",
                };
                session_hit(conn, &b, matched, &snippet)
            }
            "idea" | "conversation" => {
                let idea_id = if kind == "idea" {
                    id.parse().ok()
                } else {
                    parked_idea_of(conn, &id)?
                };
                let Some(idea_id) = idea_id else {
                    continue;
                };
                if !seen.insert(format!("i:{idea_id}")) {
                    continue;
                }
                let Some(record) = idea::get(conn, idea_id)? else {
                    continue;
                };
                let matched = match (kind.as_str(), in_body) {
                    ("conversation", _) => "conversation",
                    (_, true) => "brief",
                    _ => "title",
                };
                idea_hit(&record, matched, &snippet)
            }
            _ => continue,
        };
        hits.push(hit);
    }
    Ok(hits)
}

impl AgentService {
    /// A hosted session's turn ended: its transcript is read on, in the
    /// background. Intake conversations are archived when they end
    /// (`archive`), not here.
    pub fn after_turn(self: &Arc<Self>, session: &str) {
        let id = hosted_id(session);
        let locator = {
            let inner = self.lock();
            let Some(a) = inner
                .agents
                .get(&id)
                .filter(|a| a.hosted && a.intake.is_none())
            else {
                return;
            };
            self.messages.locator(&id, &a.session, a.cwd.as_deref())
        };
        self.index_in_background(id, locator);
    }

    /// `agent`'s transcript, found with `locator`, read on off the runtime.
    pub(super) fn index_in_background(&self, agent: String, locator: Locator) {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let Some(path) = locator.locate(true) else {
                return;
            };
            if let Err(err) = index(&store, &agent, &path, TOTAL_BYTES) {
                tracing::warn!("cannot index {agent}'s conversation: {err}");
            }
        });
    }

    /// Indexes the conversations of sessions that have a brief and no row
    /// yet (sessions from before #253, and any whose indexing failed),
    /// newest first, while all of them fit under [`TOTAL_BYTES`]. Once, at
    /// startup, in the background.
    pub(super) async fn backfill(&self) {
        let store = self.store.clone();
        let messages = self.messages.clone();
        let worktrees: std::collections::HashMap<String, String> = self
            .lock()
            .worktrees
            .values()
            .map(|w| (w.agent.clone(), w.path.clone()))
            .collect();
        let done = tokio::task::spawn_blocking(move || -> rusqlite::Result<(usize, usize)> {
            let missing: Vec<String> = {
                let conn = store.conn();
                let mut stmt = conn.prepare(
                    "SELECT b.agent FROM session_briefs b
                     WHERE NOT EXISTS (SELECT 1 FROM session_transcripts t WHERE t.agent = b.agent)
                     ORDER BY b.created_at DESC",
                )?;
                let rows = stmt.query_map([], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let (mut indexed, mut found) = (0, 0);
            for agent in &missing {
                if total_bytes(&store.conn())? >= TOTAL_BYTES {
                    break;
                }
                let Some(session) = agent
                    .strip_prefix(HOSTED_ADAPTER)
                    .and_then(|s| s.strip_prefix(':'))
                else {
                    continue;
                };
                let locator =
                    messages.locator(agent, session, worktrees.get(agent).map(String::as_str));
                let Some(path) = locator.locate(true) else {
                    continue;
                };
                found += 1;
                // Never over the cap: an older session must not push out
                // a newer one.
                match index(&store, agent, &path, i64::MAX) {
                    Ok(true) => indexed += 1,
                    Ok(false) => {}
                    Err(err) => tracing::warn!("cannot index {agent}'s conversation: {err}"),
                }
            }
            Ok((indexed, found))
        })
        .await;
        match done {
            Ok(Ok((0, _))) => {}
            Ok(Ok((indexed, _))) => {
                tracing::info!("indexed {indexed} sessions' conversations for search")
            }
            Ok(Err(err)) => tracing::warn!("cannot index sessions' conversations: {err}"),
            Err(err) => tracing::warn!("cannot index sessions' conversations: {err}"),
        }
    }

    /// `agent.history.search`.
    pub async fn search_conversations(&self, p: SearchParams) -> Result<SearchResult, RpcError> {
        let limit = p.limit.unwrap_or(DEFAULT_HITS).clamp(1, MAX_HITS);
        let store = self.store.clone();
        let query = p.query.unwrap_or_default();
        let project = p.project;
        let mut hits =
            tokio::task::spawn_blocking(move || search(&store.conn(), &query, project, limit))
                .await
                .map_err(|e| RpcError::internal(format!("agent.history.search failed: {e}")))?
                .map_err(|e| RpcError::internal(format!("cannot search: {e}")))?;
        let inner = self.lock();
        for hit in &mut hits {
            hit.project_name = hit.project.and_then(|p| {
                inner
                    .projects
                    .iter()
                    .find(|i| i.id == p)
                    .and_then(|i| title::clean(&i.name))
            });
            let Some(agent) = &hit.agent else {
                continue;
            };
            if let Some(a) = inner.agents.get(agent) {
                hit.state = "open";
                if let Some(t) = a.title.as_deref().and_then(title::clean) {
                    hit.title = t;
                }
            } else if inner
                .worktrees
                .get(agent)
                .is_some_and(|w| w.closed_with.reopenable != Some(false))
            {
                hit.state = "closed";
            }
        }
        Ok(SearchResult { hits })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchParams {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub project: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    pub hits: Vec<Hit>,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    registry.register("agent.history.search", move |p: SearchParams| {
        let s = service.clone();
        async move { s.search_conversations(p).await }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_conversation_is_kept_whole_in_the_head() {
        let (mut head, mut tail) = (String::new(), String::new());
        append(&mut head, &mut tail, "> one");
        append(&mut head, &mut tail, "two");
        assert_eq!(head, "> one\n\ntwo");
        assert!(tail.is_empty());
    }

    #[test]
    fn a_long_one_keeps_its_start_and_its_newest_part() {
        let (mut head, mut tail) = (String::new(), String::new());
        let turn = |n: usize| format!("> turn {n} {}", "x".repeat(1000));
        for n in 0..400 {
            append(&mut head, &mut tail, &turn(n));
        }
        assert!(head.len() <= HEAD_BYTES);
        assert!(head.starts_with("> turn 0 "));
        assert!(tail.len() <= TAIL_BYTES);
        assert!(tail.ends_with(&turn(399)));
        // Cut at a turn's boundary.
        assert!(tail.starts_with("> turn "));
        assert!(!head.contains("turn 100 ") && !tail.contains("turn 100 "));
    }

    #[test]
    fn a_first_turn_over_the_head_spills_into_the_tail() {
        let (mut head, mut tail) = (String::new(), String::new());
        let big = "é".repeat(HEAD_BYTES); // two bytes each
        append(&mut head, &mut tail, &big);
        assert_eq!(head.len(), HEAD_BYTES);
        assert_eq!(tail.len(), HEAD_BYTES);
    }

    #[test]
    fn excerpts_mark_the_matches_in_utf16() {
        let raw = "the \u{1F600} \u{E000}fade\u{E001}\n  out \u{E000}late";
        let (text, marks) = excerpt(raw);
        assert_eq!(text, "the \u{1F600} fade out late");
        // The emoji is two UTF-16 units.
        assert_eq!(marks, vec![[7, 4], [16, 4]]);
    }
}
