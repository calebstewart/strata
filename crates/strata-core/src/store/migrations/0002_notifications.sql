-- Notification history and per-project focus mode (#5).

-- Every notification that is not transient, newest by id. The id is the one
-- handed out over D-Bus (a replaced notification keeps its row and id). The
-- daemon trims the table to the newest few hundred rows.
CREATE TABLE notifications (
    id            INTEGER PRIMARY KEY,
    -- The sender's app_name, or "strata" / an agent's name for internal ones.
    app           TEXT    NOT NULL,
    summary       TEXT    NOT NULL,
    body          TEXT    NOT NULL,
    urgency       TEXT    NOT NULL CHECK (urgency IN ('low', 'normal', 'critical')),
    -- Where it came from: 'app' (D-Bus), 'agent' or 'system'.
    source        TEXT    NOT NULL DEFAULT 'app',
    -- The project id (as text, like the state stream's `project` fields),
    -- or NULL when it belongs to no project.
    project       TEXT,
    -- The desktop-entry hint and app_icon / image-path, kept as data only:
    -- nothing reads files from these paths.
    desktop_entry TEXT,
    icon          TEXT,
    -- Unix milliseconds of arrival (or of the last replacement).
    created_at    INTEGER NOT NULL,
    read          INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX notifications_unread ON notifications(read) WHERE read = 0;

-- Projects in focus mode, by project id (as text).
CREATE TABLE notification_focus (
    project TEXT PRIMARY KEY
);
