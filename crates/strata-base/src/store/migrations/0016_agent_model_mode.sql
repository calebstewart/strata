-- Model and permission mode (#98): what a hosted agent's Claude Code
-- session starts with, kept so a resume keeps them. The model is an alias
-- (`sonnet`) or a full id; the mode one of Claude Code's permission modes.
-- NULL leaves either to Claude Code's settings.

ALTER TABLE agents ADD COLUMN model TEXT;
ALTER TABLE agents ADD COLUMN permission_mode TEXT;
