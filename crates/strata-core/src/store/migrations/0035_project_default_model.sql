-- A project's default model (#257): what a hosted session spawned in the
-- project starts on when no model is picked for it. An alias Claude Code
-- takes (`sonnet`, `opus[1m]`) or a full id. NULL leaves it to Claude
-- Code's settings.

ALTER TABLE projects ADD COLUMN default_model TEXT;
