//! Queries on the `agents` table (`store/migrations/0004_agents.sql`).

use rusqlite::{params, Connection, Row};

use super::machine::{Agent, AgentState, Limit};

const COLUMNS: &str = "id, adapter, session, cwd, state, detail, pid, pid_start, \
                       started_at, since, updated_at, seen_at, ended_at, hosted, handed_off_at, title, \
                       model, permission_mode, intake, limited, limit_kind, limit_resets_at, resume_at, remote, relay";

fn agent(row: &Row) -> rusqlite::Result<Option<Agent>> {
    let state: String = row.get(4)?;
    // A state this build does not know (a newer daemon wrote it) drops the
    // row rather than failing every load.
    let Some(state) = AgentState::parse(&state) else {
        return Ok(None);
    };
    let pid: Option<i64> = row.get(6)?;
    let pid_start: Option<i64> = row.get(7)?;
    let permission_mode: Option<String> = row.get(17)?;
    Ok(Some(Agent {
        id: row.get(0)?,
        adapter: row.get(1)?,
        session: row.get(2)?,
        cwd: row.get(3)?,
        state,
        detail: row.get(5)?,
        pending: None,
        process: pid.zip(pid_start).map(|(p, s)| (p, s as u64)),
        started_at: row.get(8)?,
        since: row.get(9)?,
        updated_at: row.get(10)?,
        seen_at: row.get(11)?,
        ended_at: row.get(12)?,
        hosted: row.get(13)?,
        handed_off_at: row.get(14)?,
        title: row.get(15)?,
        model: row.get(16)?,
        start_mode: permission_mode.clone(),
        plan_approved: false,
        approved_mode: None,
        permission_mode,
        intake: row.get(18)?,
        remote: row.get(23)?,
        relay: row.get(24)?,
        loaded: false,
        limit: row
            .get::<_, bool>(19)?
            .then(|| -> rusqlite::Result<Limit> {
                Ok(Limit {
                    kind: row.get(20)?,
                    resets_at: row.get(21)?,
                })
            })
            .transpose()?,
        resume_at: row.get(22)?,
    }))
}

pub fn load(conn: &Connection) -> rusqlite::Result<Vec<Agent>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM agents ORDER BY started_at"))?;
    let rows = stmt.query_map([], agent)?;
    Ok(rows
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

pub fn save(conn: &Connection, a: &Agent) -> rusqlite::Result<()> {
    let (pid, pid_start) = match a.process {
        Some((pid, start)) => (Some(pid), Some(start as i64)),
        None => (None, None),
    };
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO agents ({COLUMNS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)"
        ),
        params![
            a.id,
            a.adapter,
            a.session,
            a.cwd,
            a.state.as_str(),
            a.detail,
            pid,
            pid_start,
            a.started_at,
            a.since,
            a.updated_at,
            a.seen_at,
            a.ended_at,
            a.hosted,
            a.handed_off_at,
            a.title,
            a.model,
            a.permission_mode,
            a.intake,
            a.limit.is_some(),
            a.limit.as_ref().and_then(|l| l.kind.clone()),
            a.limit.as_ref().and_then(|l| l.resets_at),
            a.resume_at,
            a.remote,
            a.relay
        ],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM agents WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use strata_base::store::Store;

    #[test]
    fn round_trip() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        let mut a = Agent::new("claude-code", "s1", 5);
        a.cwd = Some("/src/x".into());
        a.state = AgentState::NeedsPermission;
        a.detail = Some("Bash: ls".into());
        a.process = Some((42, 1234));
        a.hosted = true;
        a.handed_off_at = Some(7);
        a.title = Some("Fix the flaky test".into());
        a.model = Some("opus[1m]".into());
        a.permission_mode = Some("plan".into());
        a.intake = Some(3);
        a.limit = Some(Limit {
            kind: Some("five_hour".into()),
            resets_at: Some(9),
        });
        a.resume_at = Some(10);
        a.remote = true;
        a.relay = true;
        save(&conn, &a).unwrap();
        save(&conn, &a).unwrap();
        // The start mode is not stored: a loaded agent starts in the mode
        // it was stored in.
        a.start_mode = Some("plan".into());
        assert_eq!(load(&conn).unwrap(), vec![a.clone()]);
        conn.execute("UPDATE agents SET state = 'levitating'", [])
            .unwrap();
        assert!(load(&conn).unwrap().is_empty());
        delete(&conn, &a.id).unwrap();
        let count: i64 = conn
            .query_row("SELECT count(*) FROM agents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
}
