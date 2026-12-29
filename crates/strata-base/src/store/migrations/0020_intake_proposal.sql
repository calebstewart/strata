-- Project intake (#146): the session the orchestrator proposes, as the
-- proposal card shows it, until the user starts it or the conversation
-- ends. JSON (`intake::Proposal`): title, branch, brief, model and when it
-- was proposed, all cleaned. NULL until there is one.
ALTER TABLE project_intakes ADD COLUMN proposal TEXT;
