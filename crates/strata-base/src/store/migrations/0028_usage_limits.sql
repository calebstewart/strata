-- Usage limits (#241): the account's limit windows as the Agent SDK last
-- reported them (`rate_limit_event`), so the overlay's Spend tile keeps
-- them across a restart, and what a limit did to each agent.

CREATE TABLE usage_limits (
    -- five_hour | seven_day | seven_day_opus | seven_day_sonnet | overage
    -- (the SDK's `rate_limit_type`).
    kind        TEXT    PRIMARY KEY,
    -- allowed | allowed_warning | rejected
    status      TEXT    NOT NULL,
    -- How much of the window is used, 0 to 1; NULL if the event said not.
    utilization REAL,
    -- When the window resets, and when the event came. Unix milliseconds.
    resets_at   INTEGER,
    seen_at     INTEGER NOT NULL
);

-- The limit that ended an agent's last turn (its window, NULL if unknown,
-- and when it resets, NULL if unknown), and when strata is to prompt it to
-- go on (NULL: not asked to). Cleared when the agent moves on.
ALTER TABLE agents ADD COLUMN limit_kind TEXT;
ALTER TABLE agents ADD COLUMN limit_resets_at INTEGER;
ALTER TABLE agents ADD COLUMN limited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agents ADD COLUMN resume_at INTEGER;
