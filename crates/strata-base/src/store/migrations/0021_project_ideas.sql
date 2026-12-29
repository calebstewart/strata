-- Parked ideas (#147): intake conversations set aside to resume later.
-- Ideas are never deleted, only marked started or dropped; they go only
-- when their project is deleted.
CREATE TABLE project_ideas (
    id         INTEGER PRIMARY KEY,
    project    INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    -- Cleaned as titles are, and the brief as briefs are: agent text.
    title      TEXT    NOT NULL,
    brief      TEXT    NOT NULL,
    -- The conversation's Claude Code session: its transcript, which a
    -- resume continues.
    session    TEXT    NOT NULL,
    status     TEXT    NOT NULL CHECK (status IN ('parked', 'started', 'dropped')),
    -- Unix milliseconds: when it was first parked, last parked or resumed,
    -- and started or dropped (NULL while parked).
    created_at INTEGER NOT NULL,
    touched_at INTEGER NOT NULL,
    ended_at   INTEGER
);

CREATE INDEX project_ideas_project ON project_ideas (project, status, touched_at);

-- The idea the current conversation was resumed from (NULL for a new one).
ALTER TABLE project_intakes ADD COLUMN idea INTEGER;
-- 1 while a resumed conversation's next prompt is to carry a fresh
-- snapshot.
ALTER TABLE project_intakes ADD COLUMN snapshot_due INTEGER NOT NULL DEFAULT 0;
-- The conversation's first prompt: a parked idea's title and brief when
-- nothing better is to be had.
ALTER TABLE project_intakes ADD COLUMN first_prompt TEXT;
