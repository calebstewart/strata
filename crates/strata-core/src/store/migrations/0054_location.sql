-- The location switch (#431, location/mod.rs): whether apps may have the
-- location, GeoClue's agent's MaxAccuracyLevel. One row; none is on.

CREATE TABLE location_switch (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL
);
