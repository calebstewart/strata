-- strata's own sound level and mute (#425, notifications/level.rs), set
-- from the overlay's Sounds slider or Shift+Volume keys. One row, written
-- on the first change; with none, the level is
-- `notifications.sound.volume` and unmuted.

CREATE TABLE sound_level (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    level REAL NOT NULL,
    muted INTEGER NOT NULL
);
