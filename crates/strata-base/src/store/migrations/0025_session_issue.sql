-- Sessions started from a GitHub issue (the project tab's open issues,
-- `project.issue.start`): the issue's number, so the list shows the issue as
-- taken while the session is open. NULL for every other session.

ALTER TABLE session_briefs ADD COLUMN issue INTEGER;
