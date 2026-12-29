-- The intake archive and history search (#148). Needs SQLite's FTS5:
-- strata-core links the system SQLite (rusqlite without `bundled`), and
-- `store::migrate` refuses this migration with a clear error before it
-- runs if that SQLite has no FTS5.

-- Every intake conversation, as it was when it ended: the user's prompts
-- and the assistant's replies, from its transcript, without tool input or
-- output. One row per Claude Code session: a parked conversation that is
-- resumed and ends again is archived again over its row. Kept until its
-- project is deleted.
CREATE TABLE intake_archive (
    session    TEXT    PRIMARY KEY,
    project    INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    -- Unix milliseconds: when its session first started, and when it last
    -- ended.
    started_at INTEGER NOT NULL,
    ended_at   INTEGER NOT NULL,
    -- How it last ended.
    outcome    TEXT    NOT NULL CHECK (outcome IN ('closed', 'parked', 'started')),
    -- Its first prompt's first line, cleaned as titles are: the title a
    -- search shows for it.
    title      TEXT    NOT NULL,
    -- Prompts (each line after `> `) and replies, in order, separated by
    -- blank lines. Cleaned as the message stream cleans them.
    text       TEXT    NOT NULL
);

CREATE INDEX intake_archive_project ON intake_archive (project, ended_at);

-- What `search_history` searches: the archive, session briefs and project
-- ideas, one row each, kept in step by the triggers below. `kind` is
-- `conversation`, `session` or `idea`; `ref` the archive's session, the
-- brief's agent or the idea's id (as text); `started` and `ended` the
-- span it covers (Unix ms), for date filters.
CREATE VIRTUAL TABLE history_index USING fts5(
    title,
    body,
    kind    UNINDEXED,
    ref     UNINDEXED,
    project UNINDEXED,
    started UNINDEXED,
    ended   UNINDEXED,
    tokenize = 'porter unicode61 remove_diacritics 2'
);

CREATE TRIGGER intake_archive_indexed AFTER INSERT ON intake_archive BEGIN
    DELETE FROM history_index WHERE kind = 'conversation' AND ref = new.session;
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES (new.title, new.text, 'conversation', new.session, new.project,
            new.started_at, new.ended_at);
END;
CREATE TRIGGER intake_archive_reindexed AFTER UPDATE ON intake_archive BEGIN
    DELETE FROM history_index WHERE kind = 'conversation' AND ref = old.session;
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES (new.title, new.text, 'conversation', new.session, new.project,
            new.started_at, new.ended_at);
END;
CREATE TRIGGER intake_archive_unindexed AFTER DELETE ON intake_archive BEGIN
    DELETE FROM history_index WHERE kind = 'conversation' AND ref = old.session;
END;

-- Briefs are saved with INSERT OR REPLACE, which deletes without firing
-- the delete trigger: the insert trigger clears the agent's row first.
CREATE TRIGGER session_briefs_indexed AFTER INSERT ON session_briefs BEGIN
    DELETE FROM history_index WHERE kind = 'session' AND ref = new.agent;
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES (coalesce(new.title, ''), new.brief, 'session', new.agent, new.project,
            new.created_at, new.created_at);
END;
CREATE TRIGGER session_briefs_reindexed AFTER UPDATE ON session_briefs BEGIN
    DELETE FROM history_index WHERE kind = 'session' AND ref = old.agent;
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES (coalesce(new.title, ''), new.brief, 'session', new.agent, new.project,
            new.created_at, new.created_at);
END;
CREATE TRIGGER session_briefs_unindexed AFTER DELETE ON session_briefs BEGIN
    DELETE FROM history_index WHERE kind = 'session' AND ref = old.agent;
END;

CREATE TRIGGER project_ideas_indexed AFTER INSERT ON project_ideas BEGIN
    DELETE FROM history_index WHERE kind = 'idea' AND ref = CAST(new.id AS TEXT);
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES (new.title, new.brief, 'idea', CAST(new.id AS TEXT), new.project,
            new.created_at, coalesce(new.ended_at, new.touched_at));
END;
CREATE TRIGGER project_ideas_reindexed AFTER UPDATE ON project_ideas BEGIN
    DELETE FROM history_index WHERE kind = 'idea' AND ref = CAST(old.id AS TEXT);
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES (new.title, new.brief, 'idea', CAST(new.id AS TEXT), new.project,
            new.created_at, coalesce(new.ended_at, new.touched_at));
END;
CREATE TRIGGER project_ideas_unindexed AFTER DELETE ON project_ideas BEGIN
    DELETE FROM history_index WHERE kind = 'idea' AND ref = CAST(old.id AS TEXT);
END;

-- What there is already.
INSERT INTO history_index (title, body, kind, ref, project, started, ended)
SELECT coalesce(title, ''), brief, 'session', agent, project, created_at, created_at
FROM session_briefs;
INSERT INTO history_index (title, body, kind, ref, project, started, ended)
SELECT title, brief, 'idea', CAST(id AS TEXT), project, created_at,
       coalesce(ended_at, touched_at)
FROM project_ideas;
