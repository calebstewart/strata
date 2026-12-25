-- Remote relay (docs/proposals/phone-approvals.md, "Conversation relay"):
-- a remote agent may also have its conversation relayed to the phone
-- (`relay`); the settings gate it globally; a project's intake may be on
-- the phone, whichever conversation is current.

ALTER TABLE agents ADD COLUMN relay INTEGER NOT NULL DEFAULT 0;
ALTER TABLE remote_settings ADD COLUMN relay INTEGER NOT NULL DEFAULT 0;
ALTER TABLE remote_settings ADD COLUMN relay_away INTEGER NOT NULL DEFAULT 1;
ALTER TABLE remote_settings ADD COLUMN new_level TEXT NOT NULL DEFAULT 'off';

CREATE TABLE intake_remote (
    project INTEGER PRIMARY KEY
);
