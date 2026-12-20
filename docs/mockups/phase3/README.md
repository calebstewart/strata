# Phase 3 mockups

These are design mockups for phase 3 (strata-hosted agents): the `*.html` files are the source and the `*.png` files are rendered from them with `render.sh`. They show the intended look. The surfaces are built now, but these are still the mockups: real screenshots are to come. Like the phase 2 mockups, the headless renderer has no Hyprland blur and the agents, projects and commands shown are made up.

- `architecture.png`: how the Agent SDK sidecar, worktrees and the new surfaces fit beside today's hook path.
- `agent-window.png`: the per-project agent window, with a tab per session.
- `permission-toasts.png`: a permission request and a question as toasts.
- `inbox.png`: the `Alt+A` inbox across every project.
- `diff-review.png`: a finished agent's changes in the agent window, by file and hunk, with merge, rebase, discard and dismiss (#66). Drawn before it was built; the shell follows it.
- `agent-window-refined.png` and `agent-window-refined-menus.png`: the agent window after the phase 3 refinements (tab menu, status strip with sub-agents and tasks, markdown, the restyled reply box and slash-command popup). The second has the tab menu and the popup open at once, only to show both; the yellow numbers are the notes in the refinements parent issue. Drawn before they were built.
- `design-mode.png`: design mode (#126) on a project's workspace: the design window (the viewer) tiled left of the agent window, with one saved note and a text note's card open. In the agent window the strip says "◧ design open", the design tool shows as a mauve line, and the saved note waits above the reply box, which joins it; Enter sends it with the next prompt. The design window has no Send button: notes go only from the agent window.
