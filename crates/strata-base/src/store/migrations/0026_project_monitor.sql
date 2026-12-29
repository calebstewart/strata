-- The monitor a project belongs to (#240), by its make, model and serial
-- (or its connector name when it has none): set when the project is opened
-- on a monitor or moved to one, and kept while that monitor is unplugged,
-- so the project goes back when it returns. NULL until first placed.

ALTER TABLE projects ADD COLUMN monitor TEXT;

-- When each monitor was last attached (Unix seconds), by the same key. A
-- project keeps a monitor that is away only while it was seen recently: one
-- gone for good stops holding its projects.
CREATE TABLE monitors_seen (
    key TEXT PRIMARY KEY,
    last_seen INTEGER NOT NULL
);
