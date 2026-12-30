# Agents

strata works with Claude Code in two ways:

- **Terminal agents.** You run `claude` in a terminal, and strata watches it through hooks. strata shows the agent's state but never answers its prompts.
- **Hosted agents.** strata runs the session itself, in a git worktree of its own. You talk to it in the project's agent window, answer its requests from the window, the inbox or a toast, review its diff and merge it.

Both kinds show in the status line (a mauve pulse while one needs you), in the overlay and in `strata agent list`. Why it works this way is in [design.md](design.md#agents).

| State | Meaning | Pulses |
|---|---|---|
| `idle` | Open, nothing asked of it yet, or the last turn was interrupted | no |
| `running` | Working on a turn | no |
| `needs_permission` | A permission request is waiting | **yes** |
| `waiting_input` | A question is waiting, or a [message](#project-intake) project intake wants to send | **yes** |
| `done` | Finished its turn | no |
| `failed` | The turn ended in an error, or the process died | no |

## Terminal agents

With home-manager's `programs.claude-code` enabled, strata adds its hooks next to yours (`programs.strata.agents.claudeCode`, see [configuration.md](configuration.md#agents)). Otherwise, add this to `~/.claude/settings.json` or a project's `.claude/settings.json`, merging it with any `hooks` already there:

```json
{
  "hooks": {
    "SessionStart":       [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "UserPromptSubmit":   [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PreToolUse":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PermissionRequest":  [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PermissionDenied":   [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PostToolUse":        [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PostToolUseFailure": [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "Notification":       [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "Stop":               [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "StopFailure":        [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "Interrupt":          [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PreCompact":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PostCompact":        [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "CwdChanged":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "SessionEnd":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}]
  }
}
```

The hook always exits 0 and never prints anything, so it cannot disturb Claude Code even when strata is down. Set `STRATA_HOOK_DEBUG=1` to see on stderr why an event was dropped. If Claude Code warns `Unknown hook event "…" was ignored`, remove that event from `agents.claudeCode.events`.

An agent belongs to the project whose directory holds its working directory, or whose repository its worktree came from. It disappears when its session ends or its process exits. `strata agent forget <id>` removes one that strata missed.

### Event mapping

| Hook event | State |
|---|---|
| `SessionStart` | `idle` (unless mid-turn) |
| `UserPromptSubmit` | `running`, and any dialog is resolved |
| `PreToolUse` | `running`; `AskUserQuestion` → `waiting_input` |
| `PermissionRequest` | `needs_permission` (`AskUserQuestion` → `waiting_input`) |
| `PostToolUse`, `PostToolUseFailure`, `PermissionDenied` | `running`; resolves the dialog for that tool call only |
| `Notification` `permission_prompt` | `needs_permission` (about 6 s after the dialog appears) |
| `Notification` `elicitation_dialog`, `elicitation_url_dialog`, `agent_needs_input` | `waiting_input` |
| `Notification` `elicitation_complete`, `elicitation_response` | `running` |
| `Stop` | `done` |
| `StopFailure` | `failed` |
| `Interrupt` | `idle`, and any dialog is resolved |
| `PreCompact` | `running` |
| `PostCompact` | `idle` after a manual `/compact`, otherwise no change |
| `CwdChanged` | No change; the agent's directory, and so its project, moves |
| `SessionEnd` | The agent is forgotten |

Events from a sub-agent can raise or resolve a dialog but don't change the state otherwise. A missed event only makes the state coarser. For example, without `PermissionRequest` a dialog shows up about 6 s late, through the notification.

## Hosted agents

With `programs.claude-code` enabled, `strata-sidecar.service` runs hosted agents through the Claude Agent SDK.

- **Login and settings.** The sidecar uses your existing Claude Code login, or an API key if one is in the environment. Each session loads your user, project and local Claude Code settings (`CLAUDE.md`, permission rules, hooks), as it would in a terminal.
- **Worktrees.** Each agent works in its own worktree, `<repo>-wt/<name>`, on a new branch `<name>`, never in your checkout. Spawning from `~/src/app` makes `~/src/app-wt/fix-login`.
- **What outlives an agent.** Closing an agent keeps its worktree, and you can [reopen it](#reopening-a-closed-session) later. Only Delete (or `strata agent discard`) removes the worktree and branch. `strata agent worktrees` lists the worktrees, including orphaned ones whose agent was closed.
- **Approval.** Nothing is allowed automatically: anything your Claude Code settings don't already allow waits for you.

### Starting one

- **The palette.** "New agent in <project>": type the prompt, press Tab to edit the branch name, then Enter.
- **The agent window.** The **+ new** tab (`Ctrl+N`). You can pick its model and mode first.
- **Project intake.** Talk the idea through first, then press Start ([below](#project-intake)).
- **A session's proposal.** Any session can propose one; press Start on its card ([below](#session-proposals)).
- **The CLI:**

```sh
strata agent spawn [--project <p>] [--name <branch>] [--title <title>] \
                   [--model <m>] [--mode <mode> [--yes]] <prompt…>
```

Each of these opens the new session in the project's agent window. The branch name comes from the prompt unless you give one. A name that's already taken gets `-2`, `-3` and so on.

### Agent window

`Mod+Shift+A` opens the focused project's agent window. If the window is open elsewhere, the key focuses it, and if the window has focus, the key closes it. It's an ordinary tiled window on the project's workspace. Closing it never stops an agent. In [Home](usage.md#home), which has no agents, or on a workspace that is no project's, the key opens the inbox instead. A project that opens with nothing in it (no saved terminals, no windows) opens with its agent window instead of a terminal, unless `programs.strata.projects.firstOpen` or `strata project first-open` says otherwise ([usage.md](usage.md#projects)).

**Tabs.** The first tab is the project's own [intake conversation](#project-intake). One tab follows for each hosted session, and for each session handed off to a terminal (those are read-only). A tab's dot is mauve when it needs you, blue and turning while it works, green when done and red when failed. A session gets a short title after its first reply. You can rename it, and other Claude Code sessions use the title to address it.

| Key | Does |
|---|---|
| `Enter` / `Shift+Enter` | Send / new line |
| `Esc` | Interrupt the turn; on the project tab, between turns, close the proposal card |
| `Ctrl+U` | Clear the reply box (`Ctrl+Z` brings it back) |
| `Shift+Tab` | Cycle the mode: Default → Accept edits → Plan |
| `Ctrl+Tab` / `Ctrl+Shift+Tab`, `Ctrl+1`…`9` | Switch tabs |
| `Ctrl+N` | New agent |
| `Ctrl+.` | Stop: end the turn and the Claude Code process; the next prompt resumes it |
| `Ctrl+W` | Close: stop it and remove the tab; the worktree stays, and **+ new** lists it to reopen |
| `F2` | Rename |
| `Ctrl+C` | Copy the selected text |
| `Ctrl`+click | Open a web address in the conversation |
| `Ctrl+V` | Paste: the clipboard's image as an attachment when it has no text, else its text |
| `Ctrl+Shift+S` | Scale down every attached image over the cap |

**The tab menu** (⋯, or right-click a tab) has Stop, Close, Rename…, Open design… and Delete…. Delete removes the worktree, the branch and the agent. Before it does, it lists what will be lost: uncommitted changes, new files, and commits on its branch that neither your checkout's branch nor another one has. If its worktree is on another branch, it says so: that branch stays. Its default button is Cancel.

**The conversation.**

- **Replies** are drawn as markdown. Code is coloured by syntax when its fence names a language.
- **Your prompts** are drawn as markdown too, in the same safe way, and keep their line breaks: one line after another stays one line after another. A `/command` or a `!` shell command is shown as typed. The copy button still copies what you typed.
- **Tool calls** fold to one line marked ✓, ✗ or …. Click one to see its input and output.
- **Requests** appear inline, where the agent asked them.
- **Copying.** Text can be selected and copied. A reply's copy button copies its markdown source, and each code block has its own copy button.
- **Web addresses.** Ctrl+click opens a web address anywhere in the conversation, whether it's a link or written out as text in a reply, a prompt, a code block, a table or tool output. Only http and https addresses are found in text. A plain click only selects. While Ctrl is held, addresses are underlined in the accent colour and the pointer over one is a hand.

**The reply box.**

- **Highlighting.** Markdown is highlighted as you type, but only the look changes: what's sent is exactly what you typed. A fenced code block whose fence names a language (```` ```rust ````) is coloured as it will be once sent, a moment after you stop typing. The colours come from strata-core's highlighter, so the box and the conversation agree.
- **Slash commands.** `/` at the start opens a list of the session's commands.
- **File mentions.** `@` at the start or after a space opens a list of the files in the session's worktree (the project's checkout on **+ new**): what `git ls-files` lists, tracked or new but not ignored. What you type after `@` narrows it fuzzily, file names first: `@til` offers `shell/overlay/Tile.qml`. `Tab` or `Enter` puts the path in the box as text, `@shell/overlay/Tile.qml` (quoted, `@"docs/My Notes.md"`, when it has a space), and `Esc` closes the list. In a large tree the list stops at 20000 files, or after 2 seconds, with tracked files first.
- **Session references.** The same `@` list shows the project's other sessions above the files: at most four, matched by title and branch, each with its state. Open sessions come first. Sessions closed in the last 30 days follow once you type something (`@session:` alone lists them all). An older closed session isn't listed but can still be referenced by typing its branch. `Tab` or `Enter` puts `@session:<branch>` in the box as text. A reference to a session in the list is drawn in the accent colour. One that names no session gets a yellow wavy underline, and the hint line names it while the caret is in it. Only the `session:` prefix makes a reference: `@lock-footer` stays a file mention even if a branch has that name. In a `/command` or a `!` shell command nothing is a reference. When you send, strata adds a note for each reference. It says which session it is (title, branch, agent id, worktree, state) and how to reach it: `SendMessage` to its name, or `get_brief` for its brief. The name is its title, or its worktree's name until the title reaches Claude Code after the session's first turn. Editing a held reply updates the notes to match the new text. For a closed session, it says the session can't receive messages. None of the other session's brief or conversation is added. So "send what you found to `@session:lock-footer`" works through the existing [messages between sessions](#messages-between-sessions). In the conversation the reference is drawn in the accent colour. Hovering shows the session's title and state, and `Ctrl`+click goes to its tab (or, once closed, to the **+ new** tab with it chosen).
- **Queued prompts.** A prompt sent mid-turn waits above the box, in order, the one the agent takes first marked "next"; the newest three show, and "+N earlier" opens the rest. Hover or focus one for its actions: × withdraws it, Edit opens it in place. Up in an empty reply box edits the newest; Ctrl+Up goes into the list (Up and Down move, E or Enter edits, Delete withdraws, Space opens a long one and its attachments, Esc goes back). Alt+Up and Alt+Down move the focused reply up or down the queue, and dragging a reply moves it too, so a later thought can go first. Claude Code cannot reorder its queue, so strata takes back the replies it passes and sends them again in the new order; the row shows at its new place at once, dimmed until that is done. If the agent took one of them first, it says so and the order stays. While you edit, the reply and those after it are held: out of Claude Code's queue, so the agent cannot take them, and anything you send meanwhile waits behind them. Enter saves, Esc keeps it as it was; either sends them all back in order. If the agent took it before you pressed Edit, it says so and nothing changes. A held reply stays held across a change of tab (and the agent waits for it); if the session ends first, it comes back in the box as you typed it. What an [intake conversation](#project-intake) had not taken when it ended (Close, Park, Start, or a parked idea resumed) comes back in the box of the project's tab.
- **Attachments.** Paste an image (`Ctrl+V`), send a screenshot from its toast ([Send to agent or Send to…](usage.md#screenshots)), or drop images and files on the window. Each shows as a chip above the box, with × to remove it, and goes with the next prompt (or the new agent's first). An image (PNG, JPEG, GIF or WebP, up to 3.75 MiB) goes to Claude as an image. A bigger one (up to 50 MiB) waits on its chip, marked too big, with **Scale down** (to 1568 px on the long edge, what Claude looks at anyway; the chip then says "scaled to W×H") and **Send as path** (for the agent to open itself); nothing is sent until you choose or remove it, and `Ctrl+Shift+S` scales down every one waiting. You are asked each time, since cropping it or letting the agent open the full file is sometimes better; a text file up to 256 KiB as its contents; anything else as its path, for the agent to read. Up to ten a prompt. The chip says which, and an image's chip shows a small thumbnail. A refused one (too big, not a file) says why in the hint line. The conversation shows what a prompt carried as chips with names and sizes, never the image itself. A prompt the session ended without taking comes back to the box with its attachments. An answer to a question is text only: the chips wait for the next prompt.
- **Suggested replies.** After a turn, Claude Code may suggest what you'd send next. It shows dimmed while the box is empty, and Tab or → puts it in the box. A suggestion is never sent on its own. To turn suggestions off, set `promptSuggestionEnabled: false` in Claude Code's settings.

**The keyboard** belongs to the reply box whenever the window has focus. Nothing that arrives (a message, a request, a state change) ever moves focus.

#### Status strip

Under the header, a strip shows what the selected session is doing:

- **State.** Working, Waiting on you, Idle, Done (or Done · review), Failed or Handed off, followed by the current tool call or the session's last line.
- **The turn.** Elapsed time, output tokens and estimated cost, for example `turn 1m 42s · 18.4k tokens · $0.21`.
- **Model and mode** controls.
- **Context.** A bar and a figure, for example `62%`, for how full the session's context is. 100% is the point where Claude Code compacts the conversation by itself, or the model's whole window if auto-compact is off. The figure turns yellow from 80% and red from 95%. It appears once the session's first turn ends, and after a restart of strata it comes back when the next turn ends. Where the session compacted, the conversation shows a "Conversation compacted" line.
- **Stop turn.** Shown while the session works or waits on you.
- **Todos.** The session's todo list, one line each: done, in progress (shown as it's being done, "Running the tests") and still to do. When there are more than four, it collapses to a count such as `Todos · 3 of 7 done · Running the tests`; click it to open the list. A list whose items are all done goes when the next turn begins.
- **Sub-agents and background tasks.** One line each, collapsed to a count when there are more than four.

### Reopening a closed session

The **+ new** tab lists the project's closed sessions under the form, most recently closed first. Each row shows the title, the branch, when it was closed and what's left of it:

- **N unmerged commits**: commits your checkout's branch doesn't have;
- **merged**: everything it committed is in your checkout's branch;
- **uncommitted changes**: work left in its worktree;
- **worktree missing**: the directory was removed, but the branch is still there;
- **commits not counted**: git could not say what is on the branch;
- **transcript only**: the directory and the branch are both gone.

**Reopen** puts the session back as a tab, with its title, model and mode, and nothing starts until you reply. Your next prompt continues the same conversation in its worktree, as it would after a stop. If the worktree is missing, Reopen makes it again from the branch. A transcript-only session reopens so you can read the conversation, but it can't continue.

**Discard…** asks first, as Delete does, then removes the worktree and branch. Once discarded, the session is gone from the list.

The palette's "Search conversations…" also reopens a closed session: find it by something said in it ([usage.md](usage.md#searching-conversations)).

A session handed off to a terminal isn't listed, since a hand-off is one way: resume it there with `claude --resume`. Neither is a session that failed to start. `strata agent worktrees` still lists both, and `strata agent discard` removes them.

While the reply box is empty, `↑` `↓` choose a row, `Enter` reopens it and `Delete` discards it. The palette also offers "Reopen <session>", and the CLI has `strata agent closed [--project <p>]` and `strata agent reopen <id>`.

### Model and permission mode

Each hosted agent keeps its own model and mode across stops and restarts. To change them, click the status strip's controls, press Shift+Tab, or use the CLI:

```sh
strata agent model <id> <name>   # sonnet, opus, haiku, fable, best, opusplan, opus[1m], a full id, or default
strata agent mode <id> <mode>    # default, acceptEdits, plan, auto, dontAsk, bypassPermissions (needs --yes)
```

A running session switches at once. Unset, your Claude Code settings decide.

- **Bypass** must be confirmed for each agent, and Shift+Tab never cycles into it. Switching a running session into Bypass restarts the session.
- **Auto and Bypass toasts.** A toast says when an agent moves into Auto or Bypass after it has started. It stays in the history as a record. Leaving plan mode when you approve the plan is your own act and doesn't toast, even into Auto (its project's default mode, say); a later switch does, and Bypass always does.
- **What strata is asked in each mode.** In Default, Accept edits and Plan, strata is asked as usual. In Auto, Claude Code's classifier decides most calls itself. Don't ask and Bypass never ask strata.

#### A project's default mode

A project can have a default mode for new sessions, for example Auto. Set it from the **+ new** tab or the intake tab, or with `strata project mode <project> <mode>` (`none` clears it). Bypass can't be a project default. A mode you pick for a session wins over the default. Changing the default doesn't affect existing agents.

#### A project's default model

A project can also have a default model for new sessions, for example Sonnet for a docs project. Set it from the **+ new** tab, or with `strata project model <project> <model>`, which takes an alias or a full model id (`none` clears it; without a model it shows the current one). On the **+ new** tab, the link after the model and mode controls opens a short menu of the two defaults, and each one opens its own menu. A model you pick for a session wins over the default. That includes **Default model** (`--model default`), which gives you Claude Code's default instead. The sessions that follow it are the same ones that follow the default mode. An intake proposal card's model chip shows the default as well, and Start uses it unless you pick another model on the card. Changing the default doesn't affect existing agents.

### Permission requests

A hosted agent's permission requests and questions wait in strata until you answer them. You can answer:

- **inline** in the agent window: Allow, Always allow, Deny, or Deny and say why;
- **in the [inbox](#inbox):** `y`, `a` or `n`;
- **on a [toast](#toasts):** Allow or Deny only;
- **from the CLI:** `strata agent requests`, then `strata agent answer <id> allow|always|deny [--reason …]`, `--text …` for a question, or `--approve-plan [--pr] [--review] [--with-notes] [--text …]` for a [plan](#permission-requests) (`--with-notes` approves with the design's unsent notes).

The first answer wins, and every other surface sees the request go.

**Always allow** creates a rule for one tool name in one project. It covers every hosted agent in that project and never covers questions. List rules with `strata agent rules` and remove one with `strata agent rules revoke <id>`. Rules live in strata's database, never in your Claude Code settings.

**Allow only for what's on screen.** When a request's input was cut short for display, Allow is offered only once the full input has been fetched and shown.

**Plans.** When an agent in plan mode is ready to start (`ExitPlanMode`), its card shows what it asks you to approve. In [design mode](#design-mode) that is the design the agent has open ("Design ready for approval"). Otherwise strata writes the plan as `.strata/design/plan.html` and shows it as the session's design, so you can pin notes to it. It follows the usual ask-first rules: if the page doesn't open straight away, its card has **Show plan** (or **Show design**). The card offers **Approve** and **Keep planning** (**Keep designing** for a design), plus **Plan as text** when the plan has text. While a plan waits, the reply box answers it: Enter keeps planning, and Ctrl+Enter approves. Either way, your reply and the design's unsent notes go with the answer, so the agent reads them right away: with notes unsent, the button reads **Approve with 2 notes**. A chip for each follow-up (**open a PR**, **code review**) says what the approval asks for after implementing ([Approving](#design-mode)). A plan is approved only on its card or with `strata agent answer <id> --approve-plan`. The design window, the inbox, toasts and the phone can only keep it planning. No Always allow rule ever approves a plan.

Interrupting a turn denies whatever it waits on. Requests survive a restart of strata-core.

### Inbox

`Mod+A` opens one panel listing every project's hosted agents, grouped as **needs you**, **running**, **done** (awaiting review), **failed** and **idle**.

[Project intake](#project-intake) is listed only while something of its waits for you. A message it wants to send is under **needs you**, since its turn waits too. A GitHub change it proposes has a group of its own, **GitHub · approve**: nothing waits for it, so it isn't counted as needing you. Neither row shows the text or acts on it; `Enter` opens the project's tab, where the card is.

| Key | Does |
|---|---|
| `↑` `↓` or `j` `k` | Move |
| `y` / `a` / `n` | Allow / always allow / deny the selected request (`n` keeps a plan planning) |
| `1`–`9` | Answer a single-choice question |
| `Enter` / `p` | Open the session in its agent window / go to its project |
| `d` `m` `r` `z`, `x` twice | On a done agent: [review](#diff-review), merge, rebase, dismiss, discard |
| `Space` | On a failed agent: show its last 50 lines |
| `r` | On an agent a [usage limit](#usage-limits) stopped: resume it when the limit resets, or no longer |
| `Esc` | Close |

A request whose input can't be shown whole offers no `y` or `a`. Press `Enter` to see it in the agent window. An input with characters that don't show (zero-width spaces, direction or control characters) can't be allowed anywhere: deny it, or hand the session off to a terminal.

### Toasts

A hosted agent's permission request raises a toast with **Allow** and **Deny**. The toast has no timeout and goes away once the request is answered anywhere. Allow is offered only when the toast shows the whole input: a short `Bash`, `Read`, `WebFetch` or `WebSearch` call. Anything else gets **Deny** and **Open**. "Always allow" is never on a toast. Several requests from one agent fold into one toast. A question has no buttons; click it to answer in the window. A plan gets **Keep planning** and **Open**; approve it in the window. A request to show a design raises no toast of its own: the plan's toast covers it. Clicking a toast's body opens the agent's session.

A message that [project intake](#project-intake) wants to send raises a toast too. It says which project's intake and which session, not the text, and has no buttons: click it to read the message in the project's tab and send or decline it there. It goes once the message is sent, declined or dropped. A GitHub change raises none.

Terminal agents get read-only toasts.

### Diff review

**Changes**, beside **Conversation** in the window header, shows what the selected agent did: its commits, uncommitted changes and new files, compared with the commit its worktree started from. `d` on a done agent in the inbox opens the same view.

| Key | Action | CLI |
|---|---|---|
| `m` | **Merge** the branch into your checkout's branch (fast-forward when possible), and close the review | `strata agent merge <id>` |
| `r` | **Rebase** the branch onto your checkout's branch | `strata agent rebase <id>` |
| `o` twice | **Pull request**: push the branch to origin and open a pull request on GitHub into your checkout's branch, and close the review. Shown only when `gh` is signed in and origin is on github.com | `strata agent pr <id>` |
| `z` | **Dismiss** the review, keeping the branch, so you can tell the agent what to do next | `strata agent dismiss <id>` |
| `x` twice | **Discard** the worktree, branch and agent | `strata agent discard <id>` |
| `j` `k`, `Space`, `Esc` | Next/previous file, scroll, back to the conversation | |

Merge, rebase and a pull request are refused while the agent's worktree is on another branch than its own, since the changes shown are then not the ones they would move. Discard is refused, with nothing removed, while the agent's branch is checked out somewhere else.

#### Notes on lines

You can pin a note to a line of the diff, or to a range of lines, and it goes to the agent with your next prompt, naming the file, the lines and their text.

| Key | Action |
|---|---|
| `Tab`, `h` `l`, `←` `→` | Switch between the files and the diff. Changes opens on the files. |
| `j` `k`, `↑` `↓` | In the diff: move the line cursor |
| `J` `K`, `Shift+↑` `Shift+↓` | Stretch the cursor into a range (it stays in one hunk) |
| `c`, `Enter` | Write a note on the line or range (on a line that has one, edit it). `Enter` saves, `Shift+Enter` starts a new line, `Esc` cancels. |
| `e`, `d` | Edit or delete the note under the cursor |
| `]` `n`, `[` `n` | Next or previous note, across files |
| `s` | Send the notes now, on their own, and show the conversation |
| `Esc` | In the diff, back to the files (a range first clears) |

With the mouse, click a line to move the cursor there, Shift+click to stretch it, and click the **+** on a hovered line to write a note.

- **Where notes show.** A note is a card under its last line, and its lines get a mauve edge. Files with notes show how many. While notes wait, a strip above the actions says so, with **Send now**.
- **Sending.** Notes also show in the bar above the reply box, beside a design's notes. Enter sends them with your reply, or on their own from an empty box. × removes one, and Ctrl+Backspace in an empty box clears them all.
- **If the agent changes the lines.** A note keeps the lines as you saw them. One whose lines are no longer in the diff is listed above the file and is still sent as written. A note you are writing keeps the lines you chose, too: the editor moves with them, or above the file if they are gone, and your text stays.
- **Until the agent takes them.** Sent notes leave the bar. If the agent never takes the prompt (you withdraw it, or the session ends first), they come back.
- **Before merging.** With notes unsent, `m`, `r` and `z` ask once: press the key again to go ahead, or `s` to send the notes. Notes stay through a stop and go when the session is closed, discarded or handed off.
- **Hosted sessions only.** Notes go with a prompt, so a session that has been handed off to a terminal takes none.
- **In the conversation.** A prompt that carried notes shows them as cards under its text: the file and lines, the first few lines, and your note.

Merge and rebase never force. They're refused, with nothing changed, if:

- the agent is working;
- either checkout has uncommitted changes, or the agent's worktree has new files;
- your checkout is not on a branch, or is mid-merge or mid-rebase;
- the result would conflict.

The reason is shown in the window, in the inbox and in the CLI.

#### Pull requests

`o` pushes the agent's branch to origin and opens a pull request from it on GitHub. It goes into the branch your checkout is on, the one merge would go into.

- **When it shows.** Only for a project whose origin is on github.com, and while `gh` is signed in there (`gh auth login`). strata checks once every few minutes, so a new sign-in can take that long to show.
- **The first `o` writes it.** A model writes the title and the body in a separate call, which leaves the agent's conversation alone. It works from the session's brief, its last reply, the commits and the files changed. A session started from an issue gets `Closes #N`, unless the text already closes it. A card above the buttons shows where the pull request goes, how many commits it has, its title and the start of its body. If your checkout's branch has commits that origin does not, and the agent's branch has them too, they go with the pull request though Changes does not show them: the card then says how many, and names the newest five. If no text could be written (no agent host, or the call failed), the card uses the session's title and brief, and says so.
- **The second `o` sends it.** strata pushes the branch (never forced) and opens exactly what the card showed. Esc or any other key closes the card, and nothing is sent. If anything the card showed changes before you press `o` a second time, nothing is sent and the pull request has to be written again: for example, the agent commits again, your checkout moves to another branch, or the text is written again from another window or a terminal. This applies to an update to an open pull request too, so only the commits you were told of are pushed. No tag, submodule or other branch goes along, whatever git's settings say.
- **Afterwards.** The pull request's URL shows, and opening one closes the review, as a merge does. strata remembers the pull request: Changes shows **PR #N** beside the branch with a button that opens it, the inbox shows its number, and so does `strata agent worktrees`. Later work on the same branch goes to the same pull request: `o` pushes the new commits, while the pull request stays open, and opens a new one once it is merged or closed. If `gh` fails after the push, strata looks for the pull request on GitHub once. If it can't tell, it says that one may be open.
- **Refused, with nothing changed,** while the agent works, while its worktree is on another branch than its own, with uncommitted work, when your checkout is not on a branch, when origin has no branch of that name (as your checkout last fetched it), when there is nothing new to send, or when origin has several push addresses, or one that is not the repository it is read from over https or ssh.

`strata agent pr <id>` shows the same text on the terminal and asks before it sends; `--yes` skips the question (it is needed without a terminal).

### Hand-off

`strata agent hand-off <id>` (or "Hand off … to a terminal" in the palette) stops the hosted session and opens a terminal in its worktree running `claude --resume <session>`. From then on it's a terminal agent. A hand-off is one way.

### Messages between sessions

Claude Code sessions can message each other (`ListAgents`, `SendMessage`). In the conversation, a received message is a card showing its sender, and a sent message is a `✉ → recipient` line.

Claude Code may hold a message, for example when one session bypasses permissions and the other doesn't. A held message needs you: the tab turns mauve, and the message shows as a card with **Deliver** and **Leave held**. In the inbox, `y` delivers it.

A message the project's intake sent on your **Send** (see [Project intake](#project-intake)) says so on its card: *via intake · sent on your approval*. The receiving agent reads a line after it saying the same, and that it is information, not your instruction. Only a message you sent gets the label: each carries an id strata keeps with its text, so another session can't copy the line to pass for intake. If the recipient holds it (it bypasses permissions and intake doesn't), it waits for your **Deliver** there like any held message: Claude Code's hold doesn't say what the message is, so strata can't tell it is the one you sent.

### Project intake

The first tab of each agent window is the project's intake conversation: a place to talk an idea through before any worktree exists.

- **The orchestrator** runs on Sonnet in your main checkout with read-only tools. It sees a snapshot of the project: open sessions and their briefs, parked ideas, orphaned worktrees and recent commits.
- **It proposes, you start.** The orchestrator fills a **proposal card** with a title, branch, brief and model. You can edit any of them. When the session should show you a design before building it, the orchestrator proposes it in plan mode: the card's mode reads **Plan · proposed**, and the session starts in plan mode, drafts its design and builds only once you approve it ([Design mode](#design-mode)). Click the chip to start it in the project's default mode instead, or **design first** to start any card in plan mode. **Start** (`Ctrl+Enter`, or `strata intake start <project>`) spawns the session with the brief as its first prompt, resets the tab and shows the new session. **In background** (`Ctrl+Shift+Enter`) does the same but leaves you on the project tab: the new session's tab joins the strip and the status line says it started. The orchestrator can't start anything itself. **Esc** closes the card without starting or parking anything: the conversation goes on, the orchestrator hears you closed it with your next message, and a new proposal brings a card back. In a field of a card you edited, the first Esc only leaves the field; a second one, from the reply box, closes the card. While the orchestrator is mid-turn, or your message is still on its way, Esc leaves the card alone.
- **Park** keeps the conversation as an idea to resume later. A conversation idle for 4 hours is parked on its own. Parked ideas are listed on the blank tab with Resume and Drop.
- **Close conversation** ends the conversation and archives it.
- **Search the past.** Nothing from earlier conversations is loaded into a new one. Ask ("what did we say last week about the drawer?") and the orchestrator searches archived conversations, sessions' briefs and conversations, and ideas. You can search them yourself with the palette's "Search conversations…" ([usage.md](usage.md#searching-conversations)).
- **GitHub issues and pull requests.** The orchestrator can search and read the issues and pull requests of the repository your checkout's `origin` points to: state, labels, comments, and for a pull request its reviews and checks. It checks them before proposing a session, so it doesn't duplicate work already filed, and cites them by number in the brief. Ask "what's up next in the issue queue?" and it goes through the open issues. It never gets `gh` or a token itself. strata-core makes the requests with `GITHUB_TOKEN` (or `GH_TOKEN`) from its environment, else the token `gh auth login` stored (`gh auth token`). Without a token, without a github.com `origin`, offline or rate-limited, the orchestrator tells you so and goes on without GitHub.
- **Filing, editing and closing issues, with your approval.** The orchestrator can propose three GitHub writes: file a new issue (after searching for one that covers it), edit an issue's title, body or labels, or close an issue or pull request as a duplicate of another (it comments `Duplicate of #N`, then closes it: an issue as a duplicate, a pull request just closed, its branch kept). Each shows as a card above the reply box with exactly what would be posted and where (the repository `origin` names); the session proposal card closes while one waits. Edit the title or body, drop labels, then **Approve** or **Decline** (Ctrl+Enter in the reply box always sends your message, never approves). Nothing is posted until you approve: no tool, agent or permission mode (Bypass included) can press it, and it is not offered on the phone. The card turns into a receipt (*Filed #352*, *open on GitHub ↗*) and the orchestrator hears how it ended with your next message. A receipt for a filed issue has **Start session**: it starts a session for the new issue at once, with the brief, branch and title an issue's Start on the issue list would give it (and the project's default model); *edit first…* opens that card instead, to change them. Started from the receipt of the conversation's newest message, the session ends the conversation as the proposal card's Start does (archived as started) and the tab goes back to a blank one; an older receipt's, or one you have talked past since, leaves the conversation open. Once a session for the issue is open, the receipt offers *go to session* instead. Labels must be ones the repository has; an edit is refused if the issue changed on GitHub since the card was made. It can't comment otherwise, reopen, delete, merge or touch another repository, nor edit a pull request. Writing needs a token with write access to issues (and pull requests): without it, the card says so (`gh auth refresh -s repo`). A pending write is not kept across a restart of strata-core.
- **Messages to running sessions, with your approval.** The orchestrator can propose a message to one of the project's open sessions, hosted or in a terminal ("tell the drawer session the API changed"), with Claude Code's own `SendMessage`. Nothing is sent until you press **Send**. The message shows as a card above the reply box: who it goes to (title, branch and state) and the text exactly as it would arrive, with the line strata adds after it. Edit the text, or **change…** to pick another of the project's sessions, then **Send** (`Ctrl+Enter`) or **Decline**. The session proposal card closes while one waits, and the orchestrator waits too: its turn goes on once you answer, with Claude Code's result. The card then folds to a receipt (*Sent to …*, *Not sent: …*, *Declined*) until your next prompt. A busy recipient takes the message in mid-turn, as with any message between sessions: nothing is interrupted. The gate is a hook strata gives the orchestrator's session, which holds in every permission mode, Bypass included, and over your own allow rules. Send is refused for the agent host's connection, so no agent's tool call can press it, and it isn't offered on the phone or by the `strata` command. A pending message isn't stored: a restart of strata-core, the end of the conversation, an interrupted turn or the agent host going away drops it, and nothing is sent. The orchestrator can't reach another project's sessions, reply to an address, or message a name two sessions share. The message always goes to the session's own name, never to a `ListAgents` ref the orchestrator gave.
- **Open issues on the project tab.** Under the sessions in flight and parked ideas, the blank project tab lists the repository's open GitHub issues (the first 50), with their labels, comment and 👍 counts and age. Sort them from the header (updated, newest, oldest, most comments, most 👍, and priority when the issues have `priority: ...` labels), filter by a label chip, and ↻ to read GitHub again (strata keeps the list for 5 minutes otherwise). Click an issue for a proposal card built from it: its title, a branch `issue-<n>-<title words>`, and a brief that names the issue, quotes its body as data and says to begin with a design-mode pass if the issue is visual or large. Edit it and press Start, or In background to start it without leaving the list (the card closes and the issue moves under Taken, so you can start the next one), or Talk it through to scope it with the orchestrator first, or Close. Hovering a row shows **Start**, which starts that card as it is, and **Open ↗**, which opens the issue in your browser. An issue with an open session on it (started from it, or whose branch or brief names it) or an open pull request that will close it shows under **Taken**, and its click goes there. Nothing is written to GitHub. A project whose `origin` isn't on github.com says so once and then leaves the list out.

### Session proposals

Any hosted session can propose a new session, as the intake orchestrator does. Keep a long-running session as the orchestrator for a group of issues (the sound work, say), talk the issues through in it, and split each piece off into a session of its own.

- **It proposes, you start.** The session calls `propose_session` with a title, branch, brief and (optionally) plan mode. Its own **proposal card** shows above its reply box, reading *Proposed session · from this session*. Each session has its own card, so two sessions never overwrite each other's, and a new proposal from the same session replaces its card. Edit it as you would the intake card. **Start** (`Ctrl+Enter`) spawns the session from the project's main checkout, as the intake card's Start does, and shows it. **In background** (`Ctrl+Shift+Enter`) leaves you in the proposing session. **Close** (or **Esc**, as on the intake card) closes the card. Nothing is created until you press Start: no tool, agent or permission mode can press it. Unlike intake, the proposing session goes on after a Start and can propose the next session straight away.
- **It hears how it ended.** With your next message, the session is told whether you started its proposal (with the new session's branch) or closed it. Under that message, a *Started …* line has *go to session* while the new session is open.
- **What it can read.** Beside `propose_session`, every regular session gets three reads of strata's state that it has no other way to get: `get_snapshot` (the project's open sessions with their branches and briefs, parked ideas, orphaned worktrees and recent commits, with itself and the sessions its cards started marked), `get_brief` (a session's whole brief and the session that proposed it) and `search_history` (the project's past conversations, briefs and ideas, as intake searches them). It doesn't get intake's GitHub tools (it can use `gh` or its own tools), `park_idea` or `get_diff_stat` (Bash covers that).
- **Nothing else about the session changes.** Its tools, your MCP servers, settings and permissions stay as they are, and intake's rules (read-only, never implement) don't apply: a session does the work that is its own and proposes a session only when you ask it to split work off, or agree when it suggests one. The four tools sit in the same `strata` MCP server as the design tools, and are allowed without asking, in plan mode too: they only read, or show a card.
- **Lineage.** The new session's brief records the session whose card started it. A card is kept across a restart of strata-core and goes when its session is closed or handed off.

### Design mode

A hosted agent can show an HTML design beside its agent window. You pin notes to the design, and they go to the agent with your next prompt.

- **Design mode runs in plan mode.** The agent opens a design only in plan mode: a session started there (a proposal card in plan mode, or Shift+Tab), or one that enters it itself (EnterPlanMode). strata refuses `design_open` outside plan mode. In plan mode the agent may write its design under `.strata/design/`, and open or close it (`design_open`, `design_close`), without asking; anything else waits, as plan mode says. When the design is ready to judge, the agent asks to leave plan mode (ExitPlanMode), and you approve the design on that request's card ([Plans](#permission-requests)). If the agent changed the design since it last opened it, strata opens it again first as a new revision (your unsent notes stay), so you never approve a version you haven't seen. With no design open, that is the newest of the session's own designs (ones it opened before, not `plan.html`) changed since you closed it or dismissed it; a page it never opened is never offered, and a design request it made itself is left alone. It follows the usual ask-first rules: out of focus, strata asks you to open it instead. Claude Code leaves plan mode only once you approve, so the agent can't take your notes as approval and start building. A design you only wanted to react to ends when you take the session out of plan mode yourself (Shift+Tab, or `strata agent mode <id> default`).
- **Opening a design.** The agent writes `.strata/design/<name>.html` in its worktree and opens it itself. Each session shows one design at a time.
- **Finding a design again.** strata keeps every design a session has opened, named by the page's `<title>` (or its file name), until the session is discarded. Closing a session keeps its designs for when you reopen it. "Open design…" in the palette lists them all, most recently opened first. Search by title, session, project or path, and press Enter to show one again beside its session. "Open design…" in a tab's menu lists that session's designs, and also takes the path of another file. A design whose file is gone (deleted, or reset away) stays in the list as "file gone" and can't be opened. **Shift+Del** in the palette list forgets the selected design; the file is left alone. From the CLI: `strata agent design --list [<id>]`, `strata agent design <id> --id <design>`, `--forget <design>`, or `<id> <path>` for a file.
- **Designs belong to their session.** An agent can only open and revise its own designs. Ask it about another session's design and it tells you to take it up in that session; strata refuses another session's design by name.
- **When the agent asks first.** An agent's design opens straight away only when you have its session in focus (its agent window is the active window and shows it) and no other agent's design is open, or when it is a revision of the design it already has open (another file in its place asks, since it would drop your notes). Otherwise strata asks: a "Wants to show a design" card in the conversation with **Open** and **Dismiss**, and a row in the inbox (`y` opens, `n` dismisses). It doesn't toast, nor go to the phone: the agent's plan (ExitPlanMode) toasts when it is ready, so a round raises one toast, and the plan toast's **Open** takes you to the card. The agent is told it is waiting on you and carries on. Asking again for the same file keeps the one request, and asking for another file replaces it. The request goes when the session ends, when the agent is forgotten, when you open its design another way, or when you approve its plan. Keep planning leaves it. Designs you open yourself never ask.
- **Pinning notes.** In **Annotate** mode, click an element or select text to pin a note. **Explore** mode passes clicks to the page.
- **Clicking the background.** A click on the page's background (the `html` or `body` element itself) pins nothing. It closes the open note card if closing loses nothing: a new note with no words yet, or a saved note you haven't changed. A card with words you typed stays open, and the footer says to save or cancel it first, so a stray click never loses your typing. A note about the whole page belongs in your reply. Only `html` and `body` count: a wrapper element that fills the page is still an element you can pin to, and a text selection can start on the background. Notes already pinned to `html` or `body` still show and open from their pins.
- **Attaching a crop.** Tick **Attach crop** in a new note's card to send a screenshot of what the note is pinned to, with a little room around it, so the agent can look at it. It stays ticked for that window until you untick it. The crop is the page as you see it when you save, with the note's highlight but without the card, and only what is in view: an anchor scrolled out of view can't be cropped, and the card says so. strata saves it in the worktree under `.strata/design/shots/`, and deletes it once no note names it any more. Editing a saved note keeps its crop.
- **Answering the design's questions.** A design can ask you to choose, with radios, checkboxes, a drop-down or a text field the agent marked as a question. They work as usual in Annotate mode too (only their legend and the text around them pin notes). What you pick is queued as an answer straight away, one per question: picking again replaces it, and clearing a field removes it. A text field's answer is queued when you leave the field. Answers show above the reply box beside the notes (× removes one) and go to the agent with them. After a reload or a revision, the page shows the answers you haven't sent yet.
- **A plan as a design.** An `ExitPlanMode` plan with no design of the agent's open opens as `.strata/design/plan.html`, and its notes go with **Keep planning** or **Approve** rather than your next prompt ([Plans](#permission-requests)). Each new plan is a revision of that design.
- **Sending notes.** Unsent notes show above the reply box. Enter sends them with your reply, or on their own when the box is empty. Ctrl+Backspace in an empty box clears them.
- **Approving.** You approve a design on the agent's ExitPlanMode card, or with Ctrl+Enter while it waits. Approving sends the agent, in the tool's result, the approval: the design and its revision, to close it and begin implementation, then to open a PR and, once done, to start code review. Anything you typed goes after it, and the design's unsent notes too, as final changes to make while implementing. strata sends the notes you see: one pinned or removed meanwhile refuses the approval, so look again. Unsent review notes have to be sent or cleared first. Click **open a PR** or **code review** on the card to drop that follow-up for this approve only (crossed out), or add it back. The chips start from the project's settings for each plan: the palette's "Approving a design in *project*: …" or `strata project approve <project> --pr on|off|default --review on|off|default`, else `programs.strata.agents.design.approve`, else on when the project's `origin` is on GitHub and off when it isn't. strata leaves the design open for the agent to close. From the CLI: `strata agent answer <id> --approve-plan [--pr on|off] [--review on|off] [--with-notes] [--text …]`.
- **Revisions.** The agent edits the same file and reopens it, which reloads the view and keeps your unsent notes. The header shows the revision and, when the agent gave one, what changed in it (`rev 4 · tightened spacing`). Click the rev for the revisions so far, newest first. When the agent marked the blocks it changed, **Changes** in the header outlines them, each tagged with the revision. When it opens a different file, the design you had is hidden, not lost, and its unsent notes are dropped. Closing a design's window hides it too. The notes the agent receives name the design (its id and title).
- **What a design can load.** It can't read any local file. Remote loads are blocked until you press **Allow** in its header.
- **Git.** `.strata/` is excluded from git in every agent worktree.

### Remote access

Answer hosted agents' permission requests and questions from your phone, through a private Discord server and a bot of your own. It is off until you install it (`programs.strata.agents.remote.enable`) and set it up, and then it is on only for the sessions you turn it on for.

**What it costs you.** Discord can read everything the bot posts: commands, file paths, session titles and questions. Your Discord account can approve commands on this machine, so turn on two-factor sign-in first.

**Setting it up.**

1. Create a Discord server just for this. With several machines, give each its own bot (its own application and token) and add them all to the same server.
2. In the [Developer Portal](https://discord.com/developers/applications), make an application. On its Bot tab, untick **Public Bot** and copy the token.
3. Click a session's **Remote off** chip in the status strip, or pick **Remote access: set up** in the palette. Paste the token and save. strata keeps the token in your login keyring, never in a file.
4. If the bot is in no server yet, the dialog shows a link that adds it to yours.

The dialog then shows what the bridge found: the bot, your server, and who it answers. The bot answers only the app's owner, and only in that one server.

**Others in the server.** Setup stops when the server has anyone in it but you and the bot, and the dialog lists them: each bot and each person, whether they are new, and whether they are an Administrator, who can read every channel, private or not. **Go on with them in the server** confirms exactly those, for that server: anyone who joins later stops setup again, until you confirm them too, and a confirmation never carries over to another server. **Remote access: forget** forgets them. Clicks and messages from anyone but you are refused either way, and only you and the bot see its channels; the check is about who can see the server at all.

strata names other bots without asking anything more of Discord. To name people, it needs **Server Members Intent**, on the Bot tab: without it, setup refuses a server with anyone it can't name, and says to turn the intent on or remove them. A server with more than 50 others is refused outright. The check runs whenever Discord is set up (at start, on a reconfigure, and on each retry), not continuously, and without the intent it goes by Discord's member count, which can lag a moment behind someone joining.

**Several machines in one server.** Each machine's bot keeps its own `strata` and `strata intake` categories, which only it and you can see, and never touches another bot's channels. The first is called `strata`; a machine that joins a server where that name is taken names its categories after itself, `strata · desk`. You can rename them, as long as the intake category's name still says "intake": a bot knows its own by their permissions, not their names. `/status` and `/prompt` show once per bot; use the one whose channel you are in.

**Using it.** Click a session's **Remote** chip to step it through **Remote off**, **Remote: requests** and, while **Relay conversations** is on, **Remote: conversation**. `strata agent remote <id> off|requests|conversation` does the same. A session that is on gets its own channel in a private `strata` category. Its requests are posted there:

- **At once** while your session is locked.
- **After the desk delay** (30 s by default) while it is unlocked. A request you answer at the desk within the delay never leaves the machine.

A card shows the request and offers:

- **Allow** and **Deny** when the card shows the whole input: a `Bash`, `Read`, `WebFetch` or `WebSearch` call of up to 2,500 characters and 40 lines, with no line over 200 characters, no ` ``` ` and no characters that don't show.
- **Deny** and **Open at desk** for anything else. The card shows the first lines, and the whole input comes as a file when **Allow requests too long for the card** is on; then **Allow (see file)** is offered too. With that setting, you may allow what you didn't open.
- For a question with one choice and up to five options, a **Pick** button per option, and **Decline**. Other questions are answered at the desk.

"Always allow" is never offered on the phone. Once a request is answered, from the phone or at the desk, its card turns into one grey line without the command. In the agent window, an answer from the phone reads "allowed from the phone".

`/status` in a session's channel shows what the agent is doing, from strata's own state. Nothing is sent to the agent.

**The conversation on the phone.** With **Relay conversations** on, a session at **Remote: conversation** also posts its prompts and each turn's final reply in its channel: not its tool calls, and not the text it writes between them. While a turn runs, one quiet line says what it's doing ("⏳ Working · Read ×6 · now: Bash", tool names only), and the reply's footer counts the tools it used. A reply longer than about 3,400 characters is cut at a paragraph, with the whole of it attached as a `.md` file. Discord can read all of it, so it is off by default, and so is each session.

- **Only while away** (on by default): the conversation is posted only while your session is locked. When you lock it, the last reply follows, and a line says how many turns happened at the desk.
- **New sessions start on the phone** sets the level new sessions start at.
- After a restart of the bridge, it posts the replies it missed, up to three, from where its last one stopped.

**The intake on the phone.** With **Relay conversations** on, the intake tab's **Phone** chip, `strata intake remote <project> on|off`, or **Intake on the phone** in the palette gives a project's intake its own channel, named after the project, in a private `strata intake` category above the sessions. It carries the intake's requests, prompts and replies, and its proposal card, whichever conversation is current; a new conversation gets a divider line.

- **Start session** on the proposal card starts it from the phone when the card shows the whole brief (up to 2,500 characters and 40 lines, with no characters that don't show), as Allow does for a command. A longer brief comes as a file, with **Start (see file)** only when **Allow requests too long for the card** is on. The card is started as proposed; edit it at the desk. A session started from the phone goes to the phone too, at **Remote: conversation**.
- GitHub writes are approved at the desk only: the channel says one is waiting.

**Typing to agents** is off by default. With **Type to agents from the phone** on, what you type in a session's or intake's channel is a prompt for its agent, and so is `/prompt`. You can also deny with a reason and answer a question in your own words (**Other…**). That text reaches the agent as yours, marked "from phone" in the agent window; it carries none of the desk's unsent design or review notes. Commands (`/compact`, `!ls`) are refused from the phone: run them at the desk.

- Start a message with `//` to keep it from the agent. Messages sent within two seconds of each other are one prompt, so a long paste Discord splits arrives whole. Attachments are not sent.
- Your message gets 📨 once strata has it and ✅ once the session takes it; ❌ and a reply say why it wasn't sent. An edit doesn't reach the agent (⚠️).
- It needs **Message Content Intent** on, on the Developer Portal's Bot tab: without it the bridge says so, and cards and replies work without typing. A bot added before this asks for **Add Reactions** too: the dialog offers the link to add it again.

**Changing or removing it.** **Remote access: reconfigure** in the palette opens the same dialog; leave the token empty to keep the stored one. **Remote access: forget** removes the token from the keyring, turns every session off and deletes the bot's channels. The Discord app stays, for you to delete in the Developer Portal. If the token leaks, reset it on the Bot tab and paste the new one.

**When it can't post.** If the login keyring is locked, for example after a fingerprint login, the bridge can't read the token. The Remote chip shows an error until the keyring is unlocked, and the bridge tries again every minute. While the bridge or Discord is down, requests wait at the desk as usual.

### Spend

The overlay's **Spend · week** tile and `strata agent spend [--since YYYY-MM-DD]` show what agents cost, estimated from API list prices:

- **Hosted agents** use the SDK's own totals.
- **Terminal agents** are read from their transcripts.

On a subscription, the figure measures usage; it isn't a bill.

`programs.strata.agents.spend.weeklyAlertUsd = 50;` sends a notification once a week when the estimate passes $50. It is off by default.

#### Usage limits

Hosted turns report the account's usage limits: the 5-hour window and the weekly one, how much of each is used, and when each resets. Once a hosted agent has run, the Spend tile shows them as two bars, `5h` and `wk`, each with its reset time. The dollar figure moves beside the tile's title, still marked "est.". A bar turns amber when the window is nearly used up (Claude's warning, or 80%), and red while a limit is in force. Click the tile for the exact reset times, how old the figures are, and what each project spent. Terminal agents don't report limits, so with no hosted agent running the figures can be old.

- **A window nearly used up** gets a notification, once per window: "5-hour usage at 86%", with its reset time.
- **An agent stopped by a limit** reads **Limited** instead of Failed, with the window and its reset time. It also gets a notification under its project.
- **Resume at reset.** For a hosted agent, choose **Resume at** in the status strip, `r` in the inbox, or **Resume at reset** on the notification. A minute after the limit resets, strata prompts it: "Continue where you left off. Your last turn was stopped by a usage limit." The strip then reads "Resumes 14:31", with **Cancel**. Prompting the agent yourself cancels it. If the resumed turn hits a limit again (the weekly one behind the 5-hour one, say), strata doesn't set it again on its own.

A terminal agent stopped by a limit gets the notification but no resume, since strata can't prompt it.

### Restarts

- **strata-core restarts.** Hosted agents keep running.
- **The agent host restarts.** Turns in flight fail, and the next prompt resumes them.
- **After an update.** A small "host restarts when idle" chip may show at the right of the agent window's tab bar and in the inbox's header (just a turning dot when the tabs are full; hover it for the notice). strata restarts the host once no agent is busy, and never cuts a turn short.
- **If that restart does not help.** The chip turns red, "host update failed", and strata does not try again until strata-core restarts. Click it for the command whose log says why (`journalctl --user -u strata-sidecar`), with Copy.

### Memory limits

Each hosted agent's Claude Code runs in a systemd scope of its own, `strata-agent-<session>-<pid>.scope`, inside `strata-agents.slice`. The scope holds claude, its MCP servers, and everything its tools start.

When something an agent runs uses too much memory, the kernel kills the largest process in that agent's scope, which is almost always the runaway tool. The agent sees the command fail with `Killed` (exit 137) and carries on. The agent host, the other agents and the desktop are not touched. Processes in agents' scopes also go first if the whole machine runs out of memory.

| Option | Default | Limits |
|---|---|---|
| `agents.host.memory.max` | `"50%"` | Each agent (`MemoryMax=`, a percentage of RAM) |
| `agents.host.memory.total.max` | `"75%"` | All hosted agents together |
| `agents.host.memory.high`, `.swapMax`, and the same under `.total` | unset | Throttling (`MemoryHigh=`) and swap (`MemorySwapMax=`) |
| `agents.host.memory.enable` | `true` | `false`: agents run in `strata-sidecar.service` as before |

- **See them.** `systemctl --user status strata-agents.slice` lists each agent's scope with its memory use. `journalctl -k | rg -i oom` shows what was killed.
- **If claude itself is killed.** The session ends with "Claude Code was killed (SIGKILL), most likely for going over this agent's memory limit". Reopen it to continue, as after any restart.
- **New limits after a switch.** They apply to the next agent started. Running agents keep theirs, except for the total, which applies at once.
- **The limits need the memory controller delegated to the user manager.** NixOS and most distributions delegate it (`systemctl show user@$UID.service -p DelegateControllers` lists `memory`). Without it the scopes still run but nothing is limited, and the agent host logs a warning. If the host cannot start scopes at all, it runs agents as before and logs why (`journalctl --user -u strata-sidecar`).
- **Agents in terminals.** Their limits are left to you: each terminal already has a scope of its own.

## On macOS

[Hosted agents](#hosted-agents) work from the `strata` command ([#601](https://github.com/calebstewart/strata/issues/601)): starting and prompting one, answering its requests, merging, a pull request, a hand-off. Strata.app has the [agent window](#agent-window) to start, follow, prompt and answer them in, and the [inbox](#inbox) of every project's agents. Turn them on with `programs.strata.agents.host.enable`.

The agent window has Linux's layout, status strip and conversation, and is an ordinary window that AeroSpace tiles. Strata has a Dock icon while one is open. What it does differently:

- `Mod+Shift+A` opens the inbox on a workspace of no project too, not only in Home.
- The keys are the Mac's: `Cmd+N` starts an agent, `Cmd+.` stops one, `Cmd+W` closes its tab (stopping it; its worktree stays), `Cmd+1`…`9` and `Ctrl+Tab` switch tabs, and `Cmd`+click opens a web address. `Esc`, `F2` and `Ctrl+U` are as on Linux. The red button, or the key again, closes the window, which keeps what you typed until Strata restarts.
- `Cmd+1` is the project's own tab, with its [intake conversation](#project-intake). In a proposal's card, `Cmd+Enter` (or `Ctrl+Enter`) starts it and `Cmd+Shift+Enter` starts it in the background; `Esc` in a field you edited goes back to the reply box, and once more closes the card.
- A newer proposal never replaces a card you have edited. The card says that there is one, and starts nothing until you choose **Show the newer one** or **Keep mine**. `Esc` leaves that choice to you; **Close**, on a session's card, closes the one you edited and shows the newer one.
- Scrolling up to the oldest message loads earlier ones, up to 2,000.
- A request is answered on its card, as on Linux, and the card shows the tool's whole input, not only the command or path. The reply box answers a question that asks one thing.
- [Design mode](#design-mode) works as on Linux, with notes, crops and answers. `Cmd+Enter` (or `Ctrl+Enter`) approves the design or plan, with its notes, and Enter keeps designing. `Ctrl+Backspace` in an empty reply box removes the notes. See [Designs](#designs-on-macos).
- The model and permission mode open the Mac's own menus, and Bypass asks in a sheet. `Shift+Tab` changes the mode as on Linux, also for a new agent.
- `Cmd+V` attaches an image, or files copied in the Finder. `Cmd+Shift+S` (or `Ctrl+Shift+S`) scales down the images that are too big.
- `Cmd+Up` goes from the reply box to the queued prompts, since macOS often takes `Ctrl+Up` for Mission Control. `Option+Up` and `Option+Down` move one.
- [Changes](#diff-review), the closed sessions under **+ new** and **Delete…** work as on Linux. See [Reviewing changes](#reviewing-changes-on-macos).
- Not there yet: suggested replies. A reference to a session is plain text in the conversation, and so is the line that says a proposal was started. Once your next message has taken a change's receipt, the line under that message has *open on GitHub ↗* (`Cmd`+click), but not **Start session**.
- [Open issues](#project-intake) are listed on the project's tab as on Linux. A card you edited is kept when you open another issue's, or start a conversation: its row says **edited**, and a click on that brings it back. A line above the list has those whose issue is no longer listed. **Start** on a row does nothing for half a second after the rows move, and shows an edited card instead of starting it. The card *edit first…* opens on a receipt stays beside the conversation that filed the issue, and is kept in the same way once you edited it.
- strata reads GitHub with `gh`'s token: `programs.gh.package`'s if home-manager has it, else the `gh` your login shell (`zsh -l`) finds. A `GH_TOKEN` or `GITHUB_TOKEN` counts only if that shell sets it, so not one from `~/.zshrc`.
- A GitHub change or a message that project intake proposes is a card above the reply box, as on Linux. Its button approves it, or `Cmd+Enter` (or `Ctrl+Enter`) in one of the card's own fields; in the reply box those keys send what you typed. Nothing is approved in the half second after a card appears or changes. `Esc` in a field goes back to the reply box and declines nothing. A message that waits sends a notification, unless you are looking at that tab, and is in the [inbox](#inbox); a GitHub change is only in the inbox. While a message waits, its turn does too: `Esc` in the reply box, or **Stop turn**, ends the turn, and nothing is sent.
- Characters that cannot be seen are taken out of a proposed change or message, and the card says how many. If you paste some into the card, the first press only takes them out, and nothing goes until you press again. A card that goes without your answer, for example when Strata's daemon restarts, says why. If you had edited it, it stays until you dismiss it, but can no longer be approved.

The inbox has Linux's keys. A row shows the whole input of a request, and `y` and `a` work only when it fits.

An agent that needs you or fails sends a macOS notification, unless you are looking at its session. Clicking it opens the session, and it goes once the agent no longer waits.

- **Allow** is on the notification only for a short, one-line `Bash`, `Read`, `WebFetch` or `WebSearch` call without a `%`, which macOS may leave out. macOS shows the buttons while the pointer is on the notification.
- macOS asks once whether Strata may send notifications. Change it, or make them stay until you answer (**Persistent**), in System Settings › Notifications › Strata. Focus and Do Not Disturb hold them back as any app's.

What else differs from Linux:

- launchd runs the agent host, as `strata-sidecar`. A switch leaves it alone, as on Linux, and the daemon restarts it once no agent is busy. To restart it yourself, which stops running turns: `launchctl kickstart -k gui/$UID/strata-sidecar`.
- There are no [memory limits](#memory-limits): macOS has nothing like a cgroup to put an agent's processes in.
- Attachments are staged in `~/Library/Application Support/strata/attachments`. An image is pasted as PNG if the app copied it as TIFF.
- A hand-off opens a terminal on the project's workspace. In Ghostty the window stays after Claude Code exits, until you press a key. strata follows a session in a terminal only if you add the [hooks](#terminal-agents) by hand.
- [Remote access](#remote-access) is not available.
- An agent that works keeps the Mac from sleeping, not its screens, as [on Linux](usage.md#lock-and-idle). `agents.keepAwake.enable` is on with the agent host.

### Reviewing changes on macOS

**Changes**, beside **Conversation**, has Linux's layout and keys: `j` `k` for the files, `Space` and `Shift+Space` to scroll, `m`, `r` and `z`, `o` and `x` twice, and `Esc` back to the conversation, which keeps what you typed. What it does differently:

- Merge, rebase and dismiss act on what you have seen. If the agent changed something since, the new changes show first and strata asks for the key again. In the inbox that goes by the row's figures.
- `x` first says what would be lost: uncommitted changes, new files and commits that are not merged, as they are at that moment. The second press has to be a press of its own on the same agent. Another key, another session, a row that moved, or new work starts over. Holding a key never counts, nor does a press in the half second after something new shows.
- If strata can't find out what would be lost, it says so. You can still discard.
- It also counts the agent's designs in `.strata/`, and says that the files git ignores go too, without counting those.
- **Delete…**, in a session's menu, and **Discard…**, on a closed session, ask in a sheet that lists the same. `Enter` and `Esc` cancel it: only a click on **Delete** goes ahead. If the work changed meanwhile, the sheet shows it and asks again. Cancel works until the daemon is told to delete; the button then reads **Close**.
- A refusal, such as a conflict or uncommitted changes in your checkout, shows in the window or the inbox with the daemon's reason. One that comes after you looked away shows when you are back.
- A character that can't be seen, such as a zero-width space, shows as its code (`‹U+200B›`), in the diff, paths and messages. Control characters and those that turn the text around never get that far: strata takes them out of a diff, as on Linux.
- [Notes on lines](#notes-on-lines) have Linux's keys and mouse. A note follows its lines as the agent changes the file around them. If they are gone, or can't be told from others that say the same, it is listed as gone, and it is back in its place if they come back.
- What you are writing on a line stays while you look at another file, session or tab, and while the window is closed or the daemon is away, until Strata quits. `c`, a click in it, or **Show** in the strip above the actions goes on with it; until then the keys are the list's. In the conversation, the bar above the reply box says that a note is still being written, since only saved notes are sent.
- With notes unsent, or one half written, the inbox asks once more before `m`, `r` and `z` too, and the card of a pull request says how many are not sent. `x` and **Delete…** say how many notes would be lost.
- Notes go with a prompt, not with an answer to a plan or a question. The bar and the strip say so while one waits.

A [pull request](#pull-requests) takes two presses of `o`, in Changes and in the inbox:

- The card has the whole text, in the inbox too, and says when there is more than it shows. `Space` turns the page, and from the end goes back to the start. `Esc` or any other key closes the card, and what is still being written is dropped. So does another session, another row, or the daemon going away.
- The second `o` has to be a press of its own, at least half a second after the card came up. If the changes, the branch, where it goes or the text is not what you were shown, nothing is sent: the pull request is written again, and the card says so and asks again.
- **PR #N** opens only a pull request's page on `https://github.com`.
- strata runs `gh` and `git push` as your login shell (`zsh -l`) would, so `gh` can keep its sign-in in the keychain, and a push over SSH uses the keys in your `ssh-agent`.

### Designs on macOS

A design opens in a window of its own on its project's workspace, which AeroSpace tiles, and never takes the keyboard. The **◧ design open** chip goes to it. `Cmd+R` reloads it, and `Cmd+W` or the red button closes the design. A plan with no design opens there too.

- **Approve** works only once the design's current revision, or this plan's page, has loaded in its window, and not while that is minimized. Strata doesn't check whether another window or workspace hides it. A plan can be read on its card instead, with **Plan as text**.
- If you close the design while its plan waits, the card stays that design's: **Show design** brings it back, and **Approve** waits for it. If the daemon restarts meanwhile, the card falls back to the plan, which you can approve once you have its page or text. To approve the design, open it first with **Open design…**.
- **Show design** on the card also brings back a minimized window. **Open design…**, in a session's menu and in the palette, lists the ones a session opened before. In the session's menu, **Other file…** opens another page of its worktree.
- Until you click **Allow**, the page loads nothing but what is in it, and WebRTC is off. If a later WebKit can't be kept off the network, the window says so and shows no page until you click **Allow**. The page's right-click menu has only **Copy**, **Copy Link** and **Look Up**. It never reads a local file, not even one beside it, so put images and scripts in the page itself. It keeps nothing: what it stores is gone when its window closes, and when remote loads are allowed.
- In **Annotate**, click an element or select text and type the note. `Cmd+Enter` (or `Ctrl+Enter`) saves it, and `Esc` drops it. The first click in a window behind others pins too.
- A note you are writing stays through a reload, a new revision, a failed save and a daemon that is away. If its design goes, it comes back when the design does; until then the reply box offers to take it, as long as Strata runs. The notes above the reply box say when one is still being written, since only saved notes are sent.
- Closing the window drops the notes and answers that were not sent, as on Linux, but asks first.
- Changing a note that has a crop takes the crop again, from the page as it is now. If the place is not in view, the note is saved without one and the window says so.
- An answer counts only if you gave it, by a click, a key or typing: one that a page's own script picks or types is not kept.
- An answer goes to the design that is shown. If the agent opens another one before yours was kept, the footer names the question it was to.
- A crop is as sharp as your screen if that fits in what Strata sends at once, and smaller if not.

## CLI

```sh
strata agent list                     # every agent, its state and project
strata agent show <id>                # open its session in the agent window
strata agent spawn [options] <prompt> # start a hosted agent
strata agent prompt <id> <prompt>     # send it another prompt
strata agent stop | rename | model | mode | hand-off <id> …
strata agent requests                 # what hosted agents wait on
strata agent answer <id> allow|always|deny [--reason …] | --text … | --approve-plan [--pr] [--review] [--with-notes]
strata agent rules [revoke <id>]
strata agent merge | rebase | dismiss | discard <id>
strata agent pr <id> [--yes]          # push the branch and open a pull request
strata agent worktrees                # hosted worktrees, including orphaned ones
strata agent closed [--project <p>]   # closed sessions, and what is left of each
strata agent reopen <id>              # put a closed session back, in its agent window
strata agent design <id> <path> | --id <design> | --forget <design> | --close
strata agent design --list [<id>]     # designs, most recently opened first
strata agent spend [--since YYYY-MM-DD]
strata agent forget <id>
strata intake start <project>
```

Every action here is also a [protocol](protocol.md) method.
