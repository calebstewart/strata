-- Hosted agents' permission requests and questions (#61), and the "always
-- allow" rules answers create.

-- One row per request the agent host is waiting on: a tool call that needs
-- the user's permission, or a question (`AskUserQuestion`). Deleted once
-- the answer has reached the host, or when the request goes away (the turn
-- was interrupted, the session ended). Stored so a restart of strata-core
-- keeps what is still waiting.
CREATE TABLE agent_requests (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The agent (`claude-code:<session>`). No foreign key: agents are saved
    -- with INSERT OR REPLACE, which would cascade; the service deletes an
    -- agent's requests when it forgets the agent.
    agent           TEXT    NOT NULL,
    session         TEXT    NOT NULL,
    -- The SDK's id for the tool call: the host names a request by it.
    tool_use_id     TEXT    NOT NULL,
    tool            TEXT    NOT NULL,
    -- The tool's input as JSON, strings cut short by the host.
    input           TEXT    NOT NULL,
    title           TEXT,
    description     TEXT,
    blocked_path    TEXT,
    decision_reason TEXT,
    -- Asked by a helper agent inside the session.
    subagent        INTEGER NOT NULL DEFAULT 0,
    -- Unix milliseconds.
    asked_at        INTEGER NOT NULL,
    -- NULL while pending; the answer as JSON once given, until the host has
    -- it (it may be away when the user answers).
    answer          TEXT,
    UNIQUE (session, tool_use_id)
);

-- "Always allow": one tool in one project, for hosted agents only.
CREATE TABLE agent_rules (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    -- Compared exactly: `Bash`, `Edit`, `mcp__github__create_issue`.
    tool       TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (project_id, tool)
);
