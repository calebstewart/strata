-- A one-time full charge (#244, power/mod.rs): the charge limit is off
-- until the battery is next unplugged, then strata-core turns it back on.
-- Kept here so a restart in between does not leave the limit off for good.
-- One row; `plugged` is whether the battery has been plugged in since.

CREATE TABLE power_charge_once (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    plugged INTEGER NOT NULL
);
