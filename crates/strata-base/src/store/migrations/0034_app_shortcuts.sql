-- Apps' global shortcuts (#293, portal/shortcuts): what the user approved,
-- by app id, and the key each is bound to (NULL: approved, but no key).
-- `mods` is Hyprland's modmask, `key` a keysym name. The rowid is the
-- shortcut's name with Hyprland (`strata-apps:<id>`). Apps with no app id
-- are never stored: theirs last as long as their portal session.

CREATE TABLE app_shortcuts (
    id INTEGER PRIMARY KEY,
    app_id TEXT NOT NULL,
    shortcut_id TEXT NOT NULL,
    description TEXT NOT NULL,
    mods INTEGER,
    key TEXT,
    approved_at INTEGER NOT NULL,
    UNIQUE (app_id, shortcut_id)
);
