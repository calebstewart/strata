-- Approving a design (#386). `approved_at`: when the session took the
-- user's approval from the agent window's approve bar (unix ms), if it has
-- since the design was last opened; opening it again (a new revision)
-- clears it.

ALTER TABLE designs ADD COLUMN approved_at INTEGER;
