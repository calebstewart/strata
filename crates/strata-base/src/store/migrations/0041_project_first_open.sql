-- What a project opens with when it opens with nothing in it (#365): a JSON
-- list of openers ("agents", "terminal", {"command": [...]}) as
-- strata_ipc::Opener takes them. NULL uses the daemon's default
-- (`projects.firstOpen` in its config).

ALTER TABLE projects ADD COLUMN first_open TEXT;
