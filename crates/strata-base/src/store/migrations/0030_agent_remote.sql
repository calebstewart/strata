-- Remote control (#260): a hosted agent whose permission requests and
-- questions also go to the phone bridge (strata-remote). Off until turned
-- on for that agent.

ALTER TABLE agents ADD COLUMN remote INTEGER NOT NULL DEFAULT 0;
