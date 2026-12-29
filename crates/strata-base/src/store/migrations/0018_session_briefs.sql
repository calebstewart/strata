-- Session briefs (#144): what each hosted agent was started to do, its first
-- prompt, and its title. A table of its own, like `agent_worktrees`, so a
-- brief outlives its agent: forgetting, discarding or handing off the agent
-- keeps it. It goes only when its project is deleted.

CREATE TABLE session_briefs (
    -- The agent's id (`claude-code:<session>`); it may no longer exist.
    agent      TEXT    PRIMARY KEY,
    -- The project its worktree belongs to; NULL outside every project.
    project    INTEGER REFERENCES projects(id) ON DELETE CASCADE,
    -- The branch made for it.
    branch     TEXT    NOT NULL,
    -- Its title: the one it was spawned with, then whatever it was renamed
    -- to or given. Cleaned as titles are; NULL until it has one.
    title      TEXT,
    -- The first prompt, cleaned (line breaks kept) and cut to 16 KiB;
    -- empty when it was spawned without one.
    brief      TEXT    NOT NULL,
    -- The intake session it was started from; NULL for one started
    -- directly.
    intake     TEXT,
    -- Unix milliseconds.
    created_at INTEGER NOT NULL
);

CREATE INDEX session_briefs_project ON session_briefs (project, created_at);
