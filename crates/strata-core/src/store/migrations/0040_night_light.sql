-- Night light's switch (#252, nightlight/mod.rs), kept across restarts and
-- logins. One row. `manual` is the plain switch, used with no schedule;
-- `held_on` (null for none) is a hold against the schedule, which ends at
-- `held_until` (unix ms; null for never).

CREATE TABLE night_light (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    manual INTEGER NOT NULL,
    held_on INTEGER,
    held_until INTEGER
);
