-- Session proposals (docs/agents.md, "Session proposals"): a regular
-- hosted session's proposal card, one per agent, and the notes its next
-- prompt carries (how the user's Start or Close ended a card). The row
-- goes with the agent. A brief records the session whose card started it.

CREATE TABLE session_proposals (
    agent TEXT PRIMARY KEY,
    proposal TEXT,
    notes TEXT NOT NULL DEFAULT '[]'
);

ALTER TABLE session_briefs ADD COLUMN proposer TEXT;
