-- Project intake (#145): each project's intake conversation, a hosted
-- session in the project's main checkout with read-only tools.

-- The project an intake agent takes in work for; NULL for every other
-- agent. An intake agent has no worktree, branch, diff or review.
ALTER TABLE agents ADD COLUMN intake INTEGER;

-- One current conversation per project. Its agent is
-- `claude-code:<session>`, an intake agent.
CREATE TABLE project_intakes (
    project       INTEGER PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    session       TEXT    NOT NULL,
    -- When its Claude Code session first started (Unix ms): on the first
    -- prompt, not when the conversation was opened. NULL until then.
    started_at    INTEGER,
    -- When it was opened, last prompted or last finished a turn (Unix ms).
    last_activity INTEGER NOT NULL
);
