-- Focused time per project (#247): how long each project's workspace had
-- focus while someone was at the keyboard (idle and locked time left out),
-- by local day. Rows outlive the projects they count, so they carry the
-- project's name as last seen.

CREATE TABLE project_time (
    -- The project's id, or 0 for time on a workspace no project owns.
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
