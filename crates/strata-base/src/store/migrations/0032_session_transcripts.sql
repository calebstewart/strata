-- Hosted sessions' conversations, for searching them (#253): the user's
-- prompts and the assistant's replies, from each session's transcript, as
-- the intake archive keeps them (no tool input or output), bounded. Kept
-- current at each turn's end; see `agents::conversations`.

-- One row per hosted session that has a brief. Kept until its project is
-- deleted, or until the cap on all of them drops it (the sessions active
-- longest ago go first).
CREATE TABLE session_transcripts (
    -- The agent's id (`claude-code:<session>`), as `session_briefs` keys it.
    agent      TEXT    PRIMARY KEY,
    project    INTEGER REFERENCES projects(id) ON DELETE CASCADE,
    -- Unix milliseconds: when the session started (its brief's creation),
    -- and when its transcript last changed.
    started_at INTEGER NOT NULL,
    active_at  INTEGER NOT NULL,
    -- How far into the transcript (bytes) has been read.
    read_to    INTEGER NOT NULL,
    -- The conversation's start, kept, and its newest part, rolling: older
    -- text is dropped from the front of `tail` once it is full.
    head       TEXT    NOT NULL,
    tail       TEXT    NOT NULL
);

CREATE INDEX session_transcripts_active ON session_transcripts (active_at);

-- In `history_index` as kind `transcript`, ref the agent, with no title
-- (the brief's row has it).
CREATE TRIGGER session_transcripts_indexed AFTER INSERT ON session_transcripts BEGIN
    DELETE FROM history_index WHERE kind = 'transcript' AND ref = new.agent;
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES ('', CASE WHEN new.tail = '' THEN new.head
                     ELSE new.head || char(10) || char(10) || new.tail END,
            'transcript', new.agent, new.project, new.started_at, new.active_at);
END;
CREATE TRIGGER session_transcripts_reindexed AFTER UPDATE ON session_transcripts BEGIN
    DELETE FROM history_index WHERE kind = 'transcript' AND ref = old.agent;
    INSERT INTO history_index (title, body, kind, ref, project, started, ended)
    VALUES ('', CASE WHEN new.tail = '' THEN new.head
                     ELSE new.head || char(10) || char(10) || new.tail END,
            'transcript', new.agent, new.project, new.started_at, new.active_at);
END;
CREATE TRIGGER session_transcripts_unindexed AFTER DELETE ON session_transcripts BEGIN
    DELETE FROM history_index WHERE kind = 'transcript' AND ref = old.agent;
END;
