-- A request's input as stored is cut short (strings to 4096 characters, the
-- whole to a bound) for showing; the tool runs with all of it. Set when the
-- agent host cut it, so a client can warn before allowing it (#62).
ALTER TABLE agent_requests ADD COLUMN truncated INTEGER NOT NULL DEFAULT 0;
