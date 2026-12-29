-- Diff review (#66): when the user last closed an agent's review, by
-- merging its branch or dismissing it (unix milliseconds; NULL if never).
-- An agent awaits review while it is done and was not reviewed since it
-- became done, so finishing again asks for a new review.

ALTER TABLE agent_worktrees ADD COLUMN reviewed_at INTEGER;
