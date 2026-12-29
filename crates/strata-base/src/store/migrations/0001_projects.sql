-- Projects and the terminals saved for them (#3).

CREATE TABLE projects (
    id             INTEGER PRIMARY KEY,
    -- Canonical absolute path of the repository root.
    path           TEXT    NOT NULL UNIQUE,
    -- Display name (the directory name).
    name           TEXT    NOT NULL,
    -- Hyprland workspace name, without the `name:` selector prefix.
    workspace      TEXT    NOT NULL UNIQUE,
    is_open        INTEGER NOT NULL DEFAULT 0,
    created_at     INTEGER NOT NULL,
    last_opened_at INTEGER
);

-- One row per terminal window that belongs to a project, live or not. A row
-- whose window_address is not a live window is restored when the project
-- opens.
CREATE TABLE project_terminals (
    id             INTEGER PRIMARY KEY,
    project_id     INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    -- Hyprland address (0x...) of the live window, if any.
    window_address TEXT UNIQUE,
    cwd            TEXT    NOT NULL,
    -- JSON array: argv of the foreground program, saved only for programs
    -- in terminal.restoreCommands. NULL restores a plain shell.
    command        TEXT,
    -- Left-to-right order on the workspace, so restored columns keep it.
    position       INTEGER NOT NULL DEFAULT 0,
    updated_at     INTEGER NOT NULL
);

CREATE INDEX project_terminals_project ON project_terminals(project_id);
