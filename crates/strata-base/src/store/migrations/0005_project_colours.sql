-- Per-project colours (#35).
--
-- `color` is an index into the theme's project palette (nix/theme.nix
-- `projectColours`); the shell maps it to a colour, so a palette change
-- recolours every project. An open project holds the smallest index no other
-- project holds, taken when it is opened and freed when it is closed (the
-- column is NULL while closed; NULLs do not clash). The UNIQUE index makes a
-- second holder an error rather than a silent clash.
ALTER TABLE projects ADD COLUMN color INTEGER;

-- Existing projects, numbered 0, 1, 2, ... in creation (id) order.
UPDATE projects
SET color = (SELECT count(*) FROM projects AS earlier WHERE earlier.id < projects.id);

CREATE UNIQUE INDEX projects_color ON projects(color);
