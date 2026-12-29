-- Proposals the user closed on the project tab (#382,
-- `project.intake.dismiss`) that the orchestrator has not been told of
-- yet: a JSON array of the lines its next prompt carries. NULL for none.
ALTER TABLE project_intakes ADD COLUMN closed_notes TEXT;
