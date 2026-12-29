-- Projects forgotten (`project.forget`, #256), by id. A project's id is also
-- kept where no foreign key reaches (notification history and focus mode,
-- agent spend), so a new project must never take a forgotten one's id: new
-- projects are numbered past every id here as well as every live one.

CREATE TABLE forgotten_projects (
    id           INTEGER PRIMARY KEY,
    forgotten_at INTEGER NOT NULL
);
