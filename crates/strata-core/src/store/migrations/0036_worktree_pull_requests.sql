-- The pull request opened from a hosted agent's branch (#246): its URL and
-- number on GitHub, so diff review can show it and push to it again. NULL
-- until one is opened (or found open).

ALTER TABLE agent_worktrees ADD COLUMN pr_url TEXT;
ALTER TABLE agent_worktrees ADD COLUMN pr_number INTEGER;
