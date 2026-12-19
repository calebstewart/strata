-- The git worktrees strata creates for hosted agents (phase 3, #60). A row
-- outlives its agent: forgetting an agent keeps its worktree, which is then
-- reported as orphaned until it is discarded. Only discarding deletes it.

CREATE TABLE agent_worktrees (
    -- The agent's id (`claude-code:<session>`); it may no longer exist.
    agent      TEXT    PRIMARY KEY,
    -- The main worktree of the repository it was made from.
    repo       TEXT    NOT NULL,
    -- `<repo>-wt/<name>`.
    path       TEXT    NOT NULL UNIQUE,
    branch     TEXT    NOT NULL,
    -- The commit it was made from.
    base       TEXT    NOT NULL,
    -- Unix milliseconds.
    created_at INTEGER NOT NULL
);
