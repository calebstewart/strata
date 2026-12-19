-- What agents cost (#68): estimated dollars and tokens per agent and day,
-- from hosted agents' Agent SDK results and terminal agents' transcripts.
-- Rows outlive the agents they count, so they carry the project and name
-- the agent had when it spent.

CREATE TABLE agent_spend (
    -- `<adapter>:<session id>`, as in `agents`.
    agent              TEXT    NOT NULL,
    -- The local date the spend happened on, YYYY-MM-DD.
    day                TEXT    NOT NULL,
    -- sdk (a hosted agent's result messages) | transcript (a terminal
    -- agent's transcript, priced by strata).
    source             TEXT    NOT NULL,
    -- The project's id and name, and the agent's name, as last seen.
    project            INTEGER,
    project_name       TEXT,
    name               TEXT    NOT NULL,
    -- Estimated US dollars.
    cost_usd           REAL    NOT NULL DEFAULT 0,
    input_tokens       INTEGER NOT NULL DEFAULT 0,
    output_tokens      INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens  INTEGER NOT NULL DEFAULT 0,
    cache_write_tokens INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (agent, day, source)
);
CREATE INDEX agent_spend_day ON agent_spend (day);

-- API responses already counted from transcripts, by message id, so reading
-- a transcript again (after a restart) counts nothing twice. Pruned after a
-- few weeks; transcript entries that old are not counted at all.
CREATE TABLE agent_spend_seen (
    key TEXT    PRIMARY KEY,
    -- Unix milliseconds of the entry.
    at  INTEGER NOT NULL
);
CREATE INDEX agent_spend_seen_at ON agent_spend_seen (at);

-- The Agent SDK's running totals for each hosted session, as of its last
-- result: a result reports the session's spend so far, so a turn costs the
-- difference from the one before.
CREATE TABLE agent_spend_sessions (
    agent              TEXT    PRIMARY KEY,
    cost_usd           REAL    NOT NULL,
    input_tokens       INTEGER NOT NULL,
    output_tokens      INTEGER NOT NULL,
    cache_read_tokens  INTEGER NOT NULL,
    cache_write_tokens INTEGER NOT NULL,
    -- The last result counted (its uuid), so a result reported twice (the
    -- host's attach repeats the last one) counts once.
    last_result        TEXT,
    -- Unix milliseconds of that result. Transcript entries up to here were
    -- counted by the SDK already: after a hand-off to a terminal, the
    -- transcript reader skips them.
    updated_at         INTEGER NOT NULL
);
