-- Timed focus mode and per-app rules (#248).
--
-- When a project's focus mode runs out (unix ms); NULL keeps it on until
-- turned off.
ALTER TABLE notification_focus ADD COLUMN until INTEGER;

-- Rules set in the notification centre or the CLI. `key` is the app name
-- lowercased by strata-core (Unicode, not SQLite's ASCII-only NOCASE), so
-- the table and the router agree on which spellings are one app; `app` is
-- the name as last given. `mute`: history only, already read. `noToasts`:
-- history, unread, never a toast. Rules from the home-manager module live
-- in the daemon config, not here.
CREATE TABLE notification_rules (
    key TEXT PRIMARY KEY,
    app TEXT NOT NULL,
    rule TEXT NOT NULL
);
