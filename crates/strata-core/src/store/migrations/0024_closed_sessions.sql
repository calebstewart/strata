-- Reopening closed sessions (#234): when a hosted agent was closed
-- (forgotten) with its worktree kept, and the model and permission mode its
-- session ran with, so `agent.reopen` can bring it back as it was. NULL for
-- a worktree whose agent is open, or that was orphaned before this was kept.

ALTER TABLE agent_worktrees ADD COLUMN closed_at INTEGER;
ALTER TABLE agent_worktrees ADD COLUMN model TEXT;
ALTER TABLE agent_worktrees ADD COLUMN permission_mode TEXT;
