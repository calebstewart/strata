-- Remote access's settings (#260, agents/remote.rs): one row. The bot's
-- token is not here: it is in the login keyring. `generation` is bumped on
-- every configure, so the bridge knows to read the token again.

CREATE TABLE remote_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    configured INTEGER NOT NULL,
    allow_oversized INTEGER NOT NULL,
    free_text INTEGER NOT NULL,
    desk_delay_secs INTEGER NOT NULL,
    generation INTEGER NOT NULL
);
