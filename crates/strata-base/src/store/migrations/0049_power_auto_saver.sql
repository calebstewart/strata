-- Power saver at low battery (#412, power/auto.rs): the profile to go back
-- to while strata holds power saver for the battery (NULL: none), and
-- whether a switch may happen (a choice made after one is kept until the
-- next plug-in, unplug or recovery). Kept so a restart in between neither
-- strands power saver nor overrides the choice. One row; none is armed,
-- nothing to restore.

CREATE TABLE power_auto_saver (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    restore TEXT,
    armed INTEGER NOT NULL
);
