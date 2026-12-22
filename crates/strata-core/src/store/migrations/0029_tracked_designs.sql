-- Tracked designs (#126 follow-up): a design is a record owned by the
-- session that made it, one per (session, file), kept until the session is
-- discarded (its worktree dropped) or the user forgets it. At most one
-- design per session is shown (`shown`); showing another hides it and drops
-- its unsent notes.
-- Notes belong to a design rather than to an agent.

CREATE TABLE designs (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The owning session's agent id (`claude-code:<session>`).
    agent          TEXT    NOT NULL,
    -- The HTML file, relative to the agent's worktree.
    path           TEXT    NOT NULL,
    -- The page's <title> when last opened, cleaned and cut; '' for none
    -- (the file's name is shown instead).
    title          TEXT    NOT NULL DEFAULT '',
    -- Bumped each time it is opened again, across hidings.
    rev            INTEGER NOT NULL,
    -- Unix milliseconds.
    created_at     INTEGER NOT NULL,
    last_opened_at INTEGER NOT NULL,
    -- Whether it is the design shown for its agent.
    shown          INTEGER NOT NULL DEFAULT 0,
    -- Remote resources allowed for this design ("Allow for this design").
    remote         INTEGER NOT NULL DEFAULT 0,
    UNIQUE (agent, path)
);

CREATE UNIQUE INDEX designs_shown ON designs (agent) WHERE shown;

-- Each agent's open design becomes its shown record.
INSERT INTO designs (agent, path, rev, created_at, last_opened_at, shown, remote)
    SELECT agent, path, rev, opened_at, opened_at, 1, remote FROM agent_designs;

CREATE TABLE design_notes_new (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    design     INTEGER NOT NULL REFERENCES designs(id) ON DELETE CASCADE,
    -- The note as JSON: its kind, the user's text and its anchor.
    body       TEXT    NOT NULL,
    -- Unix milliseconds.
    created_at INTEGER NOT NULL,
    -- When a prompt carried it to the agent; NULL until then.
    sent_at    INTEGER
);

INSERT INTO design_notes_new (id, design, body, created_at, sent_at)
    SELECT n.id, d.id, n.body, n.created_at, n.sent_at
    FROM design_notes n JOIN designs d ON d.agent = n.agent;

DROP TABLE design_notes;
DROP TABLE agent_designs;
ALTER TABLE design_notes_new RENAME TO design_notes;

CREATE INDEX design_notes_design ON design_notes (design);
