-- A hosted agent handed over to a terminal (#67): from then on it is
-- watched through hooks like any terminal agent. When that happened, in unix
-- milliseconds; NULL for an agent never handed off. Spend does not use it:
-- see the agent_spend_sessions comment in 0010_agent_spend.sql.

ALTER TABLE agents ADD COLUMN handed_off_at INTEGER;
