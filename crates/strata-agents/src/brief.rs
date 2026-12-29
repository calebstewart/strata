//! Session briefs (#144): what each hosted agent was started to do.
//!
//! Every hosted spawn writes one row to `session_briefs`
//! (`store/migrations/0018_session_briefs.sql`): the agent, its project and
//! branch, its title, and the brief, which is its first prompt. The table is
//! apart from the agents, like `agent_worktrees`, so a brief outlives its
//! agent: forgetting, discarding or handing it off keeps the row, and only
//! deleting its project removes it. The row's title follows the agent's
//! (a rename, or the title asked for after its first reply), so it is still
//! known after the agent is gone.
//!
//! The brief is text the user (or, later, an intake agent) wrote, and other
//! agents will read it back, so it is cleaned like message text: no control
//! characters but line breaks and tabs, no terminal escapes, bidirectional
//! or invisible formatting characters, and at most [`MAX_BRIEF_LEN`] bytes.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use strata_ipc::RpcError;

use super::AgentService;

/// Longest brief kept, in bytes (UTF-8).
pub const MAX_BRIEF_LEN: usize = 16 * 1024;

/// One row of `session_briefs`, as `agent.brief` returns it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub agent: String,
    /// The project its worktree belongs to, if any.
    pub project: Option<i64>,
    pub branch: String,
    pub title: Option<String>,
    pub brief: String,
    /// The intake session it was started from, if any.
    pub intake: Option<String>,
    /// The regular session whose proposal card started it, if any
    /// ([`super::session_proposal`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposer: Option<String>,
    /// Unix milliseconds.
    pub created_at: i64,
}

/// `raw` as a brief: plain text with its line breaks, without control
/// (but `\n` and `\t`), escape, bidirectional or invisible formatting
/// characters, trimmed, and cut to [`MAX_BRIEF_LEN`] bytes on a character
/// boundary.
pub fn clean(raw: &str) -> String {
    let text: String = super::messages::text::clean(raw)
        .chars()
        .filter(|&c| !super::title::is_invisible(c))
        .collect();
    let mut out = text.trim().to_owned();
    if out.len() > MAX_BRIEF_LEN {
        let mut end = MAX_BRIEF_LEN;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.truncate(out.trim_end().len());
    }
    out
}

const COLUMNS: &str = "agent, project, branch, title, brief, intake, created_at, proposer";

fn brief(row: &Row) -> rusqlite::Result<Brief> {
    Ok(Brief {
        agent: row.get(0)?,
        project: row.get(1)?,
        branch: row.get(2)?,
        title: row.get(3)?,
        brief: row.get(4)?,
        intake: row.get(5)?,
        created_at: row.get(6)?,
        proposer: row.get(7)?,
    })
}

/// Records `b`. A project the database does not have (anymore) is stored as
/// none rather than failing the foreign key.
pub fn save(conn: &Connection, b: &Brief) -> rusqlite::Result<()> {
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO session_briefs ({COLUMNS})
             VALUES (?1, (SELECT id FROM projects WHERE id = ?2), ?3, ?4, ?5, ?6, ?7, ?8)"
        ),
        params![
            b.agent,
            b.project,
            b.branch,
            b.title,
            b.brief,
            b.intake,
            b.created_at,
            b.proposer
        ],
    )?;
    Ok(())
}

/// The brief of `agent`, which may have been forgotten.
pub fn get(conn: &Connection, agent: &str) -> rusqlite::Result<Option<Brief>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM session_briefs WHERE agent = ?1"),
        [agent],
        brief,
    )
    .optional()
}

/// The brief of `project`'s session `key`, an agent id or a branch: the
/// newest, if several share a branch.
pub fn find(conn: &Connection, project: i64, key: &str) -> rusqlite::Result<Option<Brief>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM session_briefs
             WHERE project = ?1 AND (agent = ?2 OR branch = ?2)
             ORDER BY created_at DESC LIMIT 1"
        ),
        params![project, key],
        brief,
    )
    .optional()
}

/// Records that `agent` was started from `proposer`'s proposal card.
pub fn set_proposer(conn: &Connection, agent: &str, proposer: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE session_briefs SET proposer = ?2 WHERE agent = ?1",
        params![agent, proposer],
    )?;
    Ok(())
}

/// Keeps the agent's title with its brief (an agent without a brief has
/// nothing to update).
pub fn set_title(conn: &Connection, agent: &str, title: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE session_briefs SET title = ?2 WHERE agent = ?1",
        params![agent, title],
    )?;
    Ok(())
}

/// Records that `agent` was started from GitHub issue `issue`
/// (`project.issue.start`).
pub fn set_issue(conn: &Connection, agent: &str, issue: u64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE session_briefs SET issue = ?2 WHERE agent = ?1",
        params![agent, issue as i64],
    )?;
    Ok(())
}

/// The issue `agent` was started from, if any.
pub fn issue_of(conn: &Connection, agent: &str) -> rusqlite::Result<Option<u64>> {
    conn.query_row(
        "SELECT issue FROM session_briefs WHERE agent = ?1",
        [agent],
        |row| row.get::<_, Option<i64>>(0),
    )
    .optional()
    .map(|n| n.flatten().and_then(|n| u64::try_from(n).ok()))
}

impl AgentService {
    /// `agent.brief`: what `agent` was started to do, and its title, also
    /// once the agent is forgotten.
    pub fn brief(&self, agent: &str) -> Result<Brief, RpcError> {
        get(&self.store.conn(), agent)
            .map_err(|e| RpcError::internal(format!("cannot read {agent}'s brief: {e}")))?
            .ok_or_else(|| RpcError::not_found(format!("no brief for {agent}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strata_base::store::Store;

    #[test]
    fn briefs_keep_line_breaks_and_lose_hidden_text() {
        assert_eq!(
            clean("  Fix the \u{202E}drawer\u{202C}\r\n\n- group by \u{200B}project\u{1b}[31m\n\t- keep order  \n"),
            "Fix the drawer\n\n- group by project\n\t- keep order"
        );
        assert_eq!(clean(" \n\u{200B} "), "");
    }

    #[test]
    fn briefs_are_cut_on_a_character_boundary() {
        let long = "é".repeat(MAX_BRIEF_LEN);
        let cut = clean(&long);
        assert_eq!(cut.len(), MAX_BRIEF_LEN);
        let odd = format!("a{long}");
        let cut = clean(&odd);
        assert_eq!(cut.len(), MAX_BRIEF_LEN - 1);
        assert!(cut.starts_with("aé"));
    }

    #[test]
    fn briefs_round_trip_and_go_with_their_project() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn();
        conn.execute(
            "INSERT INTO projects (id, path, name, workspace, created_at)
             VALUES (7, '/src/strata', 'strata', 'strata', 0)",
            [],
        )
        .unwrap();
        let mut b = Brief {
            agent: "claude-code:a".into(),
            project: Some(7),
            branch: "drawer".into(),
            title: None,
            brief: "group by project".into(),
            intake: None,
            created_at: 5,
            proposer: None,
        };
        save(&conn, &b).unwrap();
        set_title(&conn, "claude-code:a", "Drawer: group by project").unwrap();
        b.title = Some("Drawer: group by project".into());
        set_proposer(&conn, "claude-code:a", "claude-code:orchestrator").unwrap();
        b.proposer = Some("claude-code:orchestrator".into());
        assert_eq!(get(&conn, "claude-code:a").unwrap(), Some(b.clone()));

        // A project the database does not know is no project.
        let other = Brief {
            agent: "claude-code:b".into(),
            project: Some(99),
            ..b.clone()
        };
        save(&conn, &other).unwrap();
        assert_eq!(get(&conn, "claude-code:b").unwrap().unwrap().project, None);

        // Agents come and go; briefs go only with their project.
        conn.execute("DELETE FROM projects WHERE id = 7", [])
            .unwrap();
        assert_eq!(get(&conn, "claude-code:a").unwrap(), None);
        assert!(get(&conn, "claude-code:b").unwrap().is_some());
    }
}
