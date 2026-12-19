-- Agents known to strata-core (#9), so a daemon restart does not forget the
-- sessions that are still running. Rows are written when an agent appears,
-- changes state or directory, and deleted when it is forgotten; the
-- per-tool detail between state changes lives in memory only.

CREATE TABLE agents (
    -- `<adapter>:<session id>`.
    id         TEXT    PRIMARY KEY,
    adapter    TEXT    NOT NULL,
    session    TEXT    NOT NULL,
    cwd        TEXT,
    -- idle | running | needs_permission | waiting_input | done | failed
    state      TEXT    NOT NULL,
    detail     TEXT,
    -- The agent's process and its start time (clock ticks since boot, from
    -- /proc/<pid>/stat), so a reused pid is not mistaken for the agent.
    pid        INTEGER,
    pid_start  INTEGER,
    -- Unix milliseconds.
    started_at INTEGER NOT NULL,
    since      INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    seen_at    INTEGER NOT NULL,
    -- Set when the process died mid-turn; the row is kept a while so the
    -- failure shows.
    ended_at   INTEGER
);
