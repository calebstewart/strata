-- Reopening closed sessions (#234): when a worktree's agent was forgotten,
-- the model and permission mode its session ran with, and whether
-- `agent.reopen` may bring it back as it was. NULL for a worktree whose agent
-- is open, or that was orphaned before this was kept.

ALTER TABLE agent_worktrees ADD COLUMN closed_at INTEGER;
ALTER TABLE agent_worktrees ADD COLUMN model TEXT;
ALTER TABLE agent_worktrees ADD COLUMN permission_mode TEXT;
-- 1: the user closed the hosted session (`agent.forget`, Ctrl+W), so it can
-- be reopened. 0: it went some other way: handed off to a terminal (whose
-- `claude --resume` may still run), or a spawn that failed (no transcript).
-- NULL: orphaned before this was kept, treated as closed by the user.
ALTER TABLE agent_worktrees ADD COLUMN reopenable INTEGER;
