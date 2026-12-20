# Project intake mockups

Design mockups for project intake: the agent window's first tab, the project's own (its name, where `strata · agents` was), where you describe work before any worktree exists, held as many short conversations instead of one that grows. The `*.html` files are the source, and `render.sh` renders each one to the `*.png` beside it. Each page sets its size with `<meta name="size">`, and rendering uses a throwaway Chromium profile. They show the intended look. They were drawn before the feature was built, and the sessions, ideas and conversations in them are made up.

- `flow.png`: the life of one intake conversation (new, talking, proposed, then spawned, parked or closed, and the tab resets), and where what it produces is kept: `session_briefs`, `project_ideas`, `intake_archive`, and the bounded snapshot the next conversation starts from.
- `project-tab.png`: the project's tab, blank. The project name is the tab, selected like any other, before a separator and the session tabs (each with ×). It shows you the same snapshot the orchestrator is given: sessions in flight with their briefs, and parked ideas with Resume and Drop.
- `proposal.png`: a few turns in. The orchestrator fills a proposal card (title, branch, brief, model). Nothing is created until you press Start.
- `spawned.png`: after Start. The new session's tab has its title at once, and its first message is the brief.
- `search.png`: asking about an earlier conversation. The orchestrator calls `search_history` instead of remembering.
