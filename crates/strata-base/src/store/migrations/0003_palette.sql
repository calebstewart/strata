-- What the palette's user picks, for frecency ranking (#8).
--
-- One row per palette entry (`kind` is "app", "project", "window" or
-- "action"; `key` identifies the entry within its kind: a desktop id, a
-- project path, a window class, an action name). `score` is an exponentially
-- decayed use count as of `updated_at`: reading it applies the decay for the
-- time since, writing adds one use to the decayed value. Nothing here needs a
-- periodic cleanup pass.
CREATE TABLE palette_frecency (
    kind       TEXT    NOT NULL,
    key        TEXT    NOT NULL,
    score      REAL    NOT NULL,
    uses       INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (kind, key)
);
