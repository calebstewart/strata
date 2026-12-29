-- The desktop's last weather reading (#406, weather/mod.rs): one row, the
-- reading as JSON (weather::forecast::Reading), kept so a restart neither
-- fetches early nor shows nothing while offline. It names the rounded
-- coordinates it was fetched for.

CREATE TABLE weather_reading (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body TEXT NOT NULL
);
