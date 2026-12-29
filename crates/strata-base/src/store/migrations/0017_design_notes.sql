-- Design mode (#126, #127): the HTML design each hosted agent has open, and
-- the notes pinned to it, kept so they survive a restart of strata-core or
-- either window. Closing the design (or forgetting, discarding or handing
-- off its agent) deletes both.

CREATE TABLE agent_designs (
    -- The agent's id (`claude-code:<session>`); at most one design each.
    agent     TEXT    PRIMARY KEY,
    -- The HTML file, relative to the agent's worktree.
    path      TEXT    NOT NULL,
    -- Bumped each time the same file is opened again.
    rev       INTEGER NOT NULL,
    -- Unix milliseconds.
    opened_at INTEGER NOT NULL,
    -- Remote resources allowed for this design ("Allow for this design").
    remote    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE design_notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    agent      TEXT    NOT NULL REFERENCES agent_designs(agent) ON DELETE CASCADE,
    -- The note as JSON: its kind, the user's text and its anchor.
    body       TEXT    NOT NULL,
    -- Unix milliseconds.
    created_at INTEGER NOT NULL,
    -- When a prompt carried it to the agent; NULL until then.
    sent_at    INTEGER
);

CREATE INDEX design_notes_agent ON design_notes (agent);
