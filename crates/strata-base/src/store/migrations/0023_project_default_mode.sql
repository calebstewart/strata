-- A project's default permission mode (#175): what a hosted session spawned
-- in the project starts in when none is picked for it. One of Claude Code's
-- permission modes, never `bypassPermissions` (bypass stays a per-agent,
-- confirmed choice). NULL leaves it to Claude Code's settings.

ALTER TABLE projects ADD COLUMN default_permission_mode TEXT;
