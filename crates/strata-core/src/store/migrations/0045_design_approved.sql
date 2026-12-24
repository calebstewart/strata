-- Approving a design (#386). `approved_at`: when the user approved the
-- design from the agent window's approve bar (unix ms), if they have since
-- it was last opened; opening it again (a new revision) clears it.

ALTER TABLE designs ADD COLUMN approved_at INTEGER;
