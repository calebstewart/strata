-- What approving a design asks for after implementing, per project (#386):
-- a pull request, and code review. NULL uses the daemon's default
-- (`design.approve` in its config), or else whether the project's origin
-- is on github.com.

ALTER TABLE projects ADD COLUMN approve_pull_request INTEGER;
ALTER TABLE projects ADD COLUMN approve_code_review INTEGER;
