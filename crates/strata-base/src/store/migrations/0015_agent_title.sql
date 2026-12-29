-- Session titles (#85): a hosted agent's title, which is also its Claude
-- Code session's name. Set after its first reply (Claude Code's own title,
-- or one asked for), or by a rename. Cleaned plain text, at most 60
-- characters; NULL until it has one (the worktree's name shows instead).

ALTER TABLE agents ADD COLUMN title TEXT;
