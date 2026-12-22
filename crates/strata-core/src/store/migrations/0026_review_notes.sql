-- Review notes (#239): notes pinned to lines of a hosted agent's diff,
-- kept until a prompt carries them to the agent (then deleted: the
-- transcript has them), or the agent is closed, discarded or handed off.

CREATE TABLE review_notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The agent's id (`claude-code:<session>`).
    agent      TEXT    NOT NULL,
    -- The note as JSON: the file, its lines and the user's text.
    body       TEXT    NOT NULL,
    -- Unix milliseconds.
    created_at INTEGER NOT NULL
);

CREATE INDEX review_notes_agent ON review_notes (agent);
