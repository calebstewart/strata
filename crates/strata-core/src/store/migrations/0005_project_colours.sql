-- Per-project colours (#35).
--
-- `color` is an index into the theme's project palette (nix/theme.nix
-- `projectColours`); the shell maps it to a colour, so a palette change
-- recolours every project. A project gets the smallest index no other
-- project holds when it is created, and keeps it until its row is deleted,
-- which frees the index for the next new project. The UNIQUE index makes a
-- second holder an error rather than a silent clash.
ALTER TABLE projects ADD COLUMN color INTEGER;

-- Existing projects, numbered 0, 1, 2, ... in creation (id) order.
UPDATE projects
SET color = (SELECT count(*) FROM projects AS earlier WHERE earlier.id < projects.id);

CREATE UNIQUE INDEX projects_color ON projects(color);
