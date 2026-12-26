-- Timers and alarms (#436, timers/mod.rs), set from the palette. A row
-- per running one, deleted when it rings or is cancelled; deadlines are
-- wall-clock unix ms, so they come back after a restart or a reboot.

CREATE TABLE timers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('timer', 'alarm')),
    label TEXT,
    -- How long a timer was set for; NULL for an alarm.
    seconds INTEGER,
    until_ms INTEGER NOT NULL,
    started_ms INTEGER NOT NULL,
    -- Set again by the notification's Snooze.
    snoozed INTEGER NOT NULL DEFAULT 0
);
