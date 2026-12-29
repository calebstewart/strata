-- Calendars shown under the overlay's clock (#261, calendar/mod.rs). Their
-- addresses are secrets and live in the login keyring, keyed by `id`; this
-- keeps only what is not secret. `color` indexes the theme's accents,
-- `position` orders the list.

CREATE TABLE calendars (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    color INTEGER NOT NULL,
    position INTEGER NOT NULL
);
