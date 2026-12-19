-- Agents strata runs itself through the agent host (phase 3, #59), beside
-- the ones it watches through hooks. 1 for a hosted agent: its state comes
-- from the host, and hook events for its session are ignored.

ALTER TABLE agents ADD COLUMN hosted INTEGER NOT NULL DEFAULT 0;
