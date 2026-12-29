-- Compacts the colours of open projects, once (#54).
--
-- 0005 numbered every project in creation order, and projects that were
-- open when colours started being freed on close kept those numbers. With n
-- projects open, those can be far past n, and since the shell wraps an index
-- around its palette, two open projects could share a colour. Every open
-- project whose index is n or more moves into a free index below n, lowest
-- index to lowest free one; the rest keep theirs. After this, every index
-- is below n, so open projects share a colour only when more are open than
-- the palette has colours.
--
-- Closed projects hold no colour (the daemon's startup reconciliation does
-- the same; databases it has not seen yet still have them).
UPDATE projects SET color = NULL WHERE is_open = 0 AND color IS NOT NULL;

CREATE TEMP TABLE colour_moves AS
WITH RECURSIVE
    held(n) AS (SELECT count(*) FROM projects WHERE color IS NOT NULL),
    slot(i) AS (
        SELECT 0 WHERE (SELECT n FROM held) > 0
        UNION ALL
        SELECT i + 1 FROM slot WHERE i + 1 < (SELECT n FROM held)
    ),
    free(i, k) AS (
        SELECT i, row_number() OVER (ORDER BY i) FROM slot
        WHERE i NOT IN (SELECT color FROM projects WHERE color IS NOT NULL)
    ),
    moving(id, k) AS (
        SELECT id, row_number() OVER (ORDER BY color) FROM projects
        WHERE color >= (SELECT n FROM held)
    )
SELECT moving.id AS id, free.i AS color FROM moving JOIN free USING (k);

-- Each target index is free and each moving index is n or more, so the
-- unique index never sees two holders, whatever order the rows go in.
UPDATE projects
SET color = (SELECT color FROM colour_moves WHERE colour_moves.id = projects.id)
WHERE id IN (SELECT id FROM colour_moves);

DROP TABLE colour_moves;
