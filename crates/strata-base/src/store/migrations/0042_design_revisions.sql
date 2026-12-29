-- Design mode, later additions (#132).
--
-- Revisions: each revision a design was opened at, with the summary its
-- page's `<meta name="strata-revision">` gave ('' for none). One row per
-- (design, rev); opening the same revision again replaces it.
CREATE TABLE design_revisions (
    design    INTEGER NOT NULL REFERENCES designs(id) ON DELETE CASCADE,
    rev       INTEGER NOT NULL,
    -- Cleaned and cut, as page text.
    summary   TEXT    NOT NULL DEFAULT '',
    -- Unix milliseconds.
    opened_at INTEGER NOT NULL,
    PRIMARY KEY (design, rev)
);

-- Each design's current revision, so its history starts somewhere.
INSERT INTO design_revisions (design, rev, opened_at)
    SELECT id, rev, last_opened_at FROM designs;

-- Screenshots: a note's crop of its anchor, a PNG strata-core wrote in the
-- agent's worktree; the path is relative to it. NULL for none.
ALTER TABLE design_notes ADD COLUMN shot TEXT;
