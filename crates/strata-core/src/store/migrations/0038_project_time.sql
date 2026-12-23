-- Focused time per project (#247): how long each project's workspace had
-- focus while someone was at the keyboard (idle and locked time left out),
-- by local day. Rows outlive the projects they count, so they carry the
-- project's name as last seen.

CREATE TABLE project_time (
    -- The project's id; 0 for time on a workspace no project owns, and
    -- below 0 for a project since deleted (see the trigger).
    project      INTEGER NOT NULL,
    -- The local date the time ended on, YYYY-MM-DD.
    day          TEXT    NOT NULL,
    -- The project's name when it last had focus; NULL for no project.
    project_name TEXT,
    -- Milliseconds of focus.
    ms           INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (project, day)
);
CREATE INDEX project_time_day ON project_time (day);

-- SQLite may give a deleted project's id to a new one, which would inherit
-- its time. A deleted project's rows move to a new negative id instead,
-- one below the lowest in use, keeping their name.
CREATE TRIGGER project_time_detach AFTER DELETE ON projects BEGIN
    UPDATE project_time
       SET project = (SELECT min(0, min(project)) - 1 FROM project_time)
     WHERE project = old.id;
END;
