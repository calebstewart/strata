# Hosted agents

strata runs Claude Code sessions itself, each in a git worktree of its own, and brings one to you only when it's blocked, finished or failed. You talk an idea through first, answer an agent's requests from wherever you are, then review its branch and merge it.

## Talk it through first: project intake

The first tab of each project's agent window is its intake conversation: a place to work out what to do before any worktree exists. It runs an orchestrator in your main checkout with read-only tools. It sees a snapshot of the project: the sessions already running, parked ideas and recent commits.

When the idea is clear, the orchestrator fills a **proposal card** with a title, a branch, a brief and a model. You can edit all of it. **Start** (`Ctrl+Enter`) spawns the session with the brief as its first prompt. **In background** (`Ctrl+Shift+Enter`) spawns it without leaving the project tab, so you can start several issues in a row. The orchestrator can't start anything itself. **Park** keeps the conversation as an idea to come back to.

## A worktree each, nothing allowed on its own

Each agent works in `<repo>-wt/<name>` on a new branch, never in your checkout. It loads your Claude Code settings as it would in a terminal, and anything those settings don't already allow waits for you.

`Mod+Shift+A` opens the project's agent window: one tab per session, with a dot that turns mauve when the session needs you. The status strip under the tabs shows what the session is doing, the turn's time and cost, and its model and mode. Requests appear inline, where the agent asked them.

An agent stopped by a usage limit reads **Limited**, not Failed, with the limit and when it resets. Choose **Resume at** in the status strip, `r` in the inbox or the button on its notification, and strata prompts it to carry on a minute after the reset.

## The inbox

`Mod+A` opens one panel with every project's hosted agents, grouped as **needs you**, **running**, **done**, **failed** and **idle**. It's made for the keyboard:

| Key | Does |
|---|---|
| `y` / `a` / `n` | Allow / always allow / deny the selected request |
| `Enter` / `p` | Open the session in its agent window / go to its project |
| `d` `m` `r` | On a done agent: review its diff, merge, rebase |
| `Space` | On a failed agent: show its last 50 lines |

You can also answer a request on its [toast](notifications.md), in the agent window or from the CLI. The first answer wins, and the request disappears everywhere else.

## From your phone

Away from the desk, you can answer from your phone through a private Discord server and a bot of your own. Each session you turn it on for gets its own channel, and a request is posted there after 30 seconds at the desk, or at once while the screen is locked. **Allow** is offered only when the card shows the whole command. Anything it can't show whole gets **Deny** and **Open at desk**. It's off until you set it up. The setup dialog walks you through making the bot, keeps its token in your login keyring, and the bot answers only you.

## Review, then merge

**Changes**, beside **Conversation** in the agent window, shows the agent's commits, uncommitted changes and new files. Merge brings the branch into your checkout's branch, and rebase moves it onto that branch. Neither ever forces: if a checkout is dirty, the agent is busy or the result would conflict, they refuse and change nothing.

To ask for changes first, pin a note to a line or a range of lines in Changes. Notes wait above the reply box and go with your next prompt, naming the file, the lines and their text.

Agents you run with `claude` in a terminal show up in the status line and overlay too, through Claude Code's hooks. strata never answers their prompts for them.

## On macOS

Agents work the same way, in a worktree each: project intake, the agent window, the inbox, review with notes on lines, and pull requests. The agent window is an ordinary window that AeroSpace tiles, with the Mac's own shortcuts, such as `Cmd+N` for a new agent.

Not there: answering from your phone, memory limits, suggested replies, and agents in terminals unless you add Claude Code's hooks by hand. See [Agents on macOS](../../docs/agents.md#on-macos).

## In the documentation

- [Hosted agents](../../docs/agents.md#hosted-agents): worktrees, login and settings.
- [Project intake](../../docs/agents.md#project-intake): the orchestrator, proposals, parking and search.
- [Agent window](../../docs/agents.md#agent-window) and [Inbox](../../docs/agents.md#inbox): every key.
- [Permission requests](../../docs/agents.md#permission-requests): Always allow, and where you can answer.
- [Remote access](../../docs/agents.md#remote-access): setting up the bot, and what Discord can see.
- [Usage limits](../../docs/agents.md#usage-limits): the bars, Limited, and resuming at the reset.
- [Diff review](../../docs/agents.md#diff-review): notes on lines, merge, rebase, dismiss and discard.
- [Design: Hosted agents](../../docs/design.md#hosted-agents): why it works this way.
