-- Messages the user sent from a project's intake conversation to one of
-- its sessions (docs/agents.md, "Project intake"; #375), by the id of the
-- attribution strata put after each: only a message whose id and text are
-- here reads back as from intake, on the user's approval. The newest
-- 1000 are kept.

CREATE TABLE intake_messages_sent (
    id TEXT PRIMARY KEY,
    recipient TEXT NOT NULL,
    text TEXT NOT NULL,
    sent_at INTEGER NOT NULL
);
