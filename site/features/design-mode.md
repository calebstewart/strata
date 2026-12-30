# Design mode

A hosted agent can show you an HTML design in a window beside its agent window. You pin notes to the parts you want changed, and they go to the agent with your next prompt. It's for reviewing a screen, a layout or a choice between approaches before any code is written.

Design mode is part of [hosted agents](hosted-agents.md). (The [Design](../../docs/design.md) page in the documentation is something else: the reasons behind strata's architecture.)

## One round

1. **Ask for a design**, or let the [intake](hosted-agents.md#talk-it-through-first-project-intake) orchestrator suggest one in the brief.
2. **The agent writes one HTML file**, `.strata/design/<name>.html` in its worktree, and opens it itself. Its tool for that is allowed without asking, as it only shows you a file in the agent's own worktree.
3. **Pin notes.** In **Annotate** mode, click an element or select some text and write what should change. A click on the page's background pins nothing: it closes an empty note card, and keeps one you've typed in. **Explore** mode passes clicks through to the page.
4. **Send them.** Unsent notes wait above the reply box. `Enter` sends them with your reply, or on their own when the box is empty.
5. **The agent revises the same file** and opens it again. The view reloads as a new revision, and notes you haven't sent yet stay.

## Every design, kept

strata keeps every design a session has opened, not only the one on screen. When the agent moves on to a new file, the old design is hidden, not deleted. "Open design…" in the palette lists them all, most recently opened first, by the page's title, session and project. Search and press Enter to bring one back beside its session. A tab's menu lists that session's designs, and `strata agent design --list` prints them. Closing a session keeps its designs for when you reopen it. They go when the session is discarded, or when you forget one with Shift+Del in the list.

Each design belongs to the session that made it. An agent works only on its own designs. Ask it about another session's design and it points you there instead of editing someone else's file.

## A document, not only a picture

Agents are asked to make a design a working document: the goal, each decision with the alternatives they considered, mockups of the product in its own look, and the open questions last. You can pin a note on a decision as easily as on a button. The viewer gives the page strata's theme as CSS variables, so the document fits beside the agent window.

## Locked down

A design runs in its own viewer process, never inside the shell. The page can't read any local file, not even one beside it, so a design is one self-contained file. Remote loads are blocked until you press **Allow** in the design's header. The page can't write notes of its own, and `.strata/` is excluded from git, so designs never turn up in a review.

## On macOS

Design mode works the same way. The design opens in a window of its own on its project's workspace, and is as locked down: it reads no local file and loads nothing remote until you allow it. `Cmd+Enter` approves the design. See [Designs on macOS](../../docs/agents.md#designs-on-macos).

## In the documentation

- [Design mode](../../docs/agents.md#design-mode): opening, finding a design again, notes, revisions.
- [Design: Design mode](../../docs/design.md#design-mode): the viewer, its isolation and the theme.
- [Protocol: Design mode](../../docs/protocol.md#design-mode): the methods and the notes block an agent receives.
- [Configuration: Agents](../../docs/configuration.md#agents): `agents.design.enable`.
