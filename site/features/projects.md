# Projects

A project is a git repository with its own workspace, terminals and agents. Switching project switches all of them at once. Each project is one workspace, and the status line along the top of the screen is its tab bar. Hyprland's numbered workspaces, where you land after login, are all one project too: [Home](#home-is-where-you-start).

## One workspace per repository

`strata project open ~/src/app` creates the project and switches to it. It's named after its directory. After that, you get back to it through the [command palette](palette.md), or with `Mod+Tab`, which goes back to the previous project.

| Key | Does |
|---|---|
| `Mod+Tab` | Back to the previous project |
| `Mod+Shift+Tab` | Send the window to the previous project |
| `Mod+Enter` | A terminal in the project's directory |
| `Mod+Space` | The palette, to find any project by name |

With two monitors, each shows its own project, and a project remembers its monitor, so it goes back there when you dock again. [Two monitors](../../docs/usage.md#two-monitors) has the details.

## The status line is the tab bar

strata has no bar. Along the top of each monitor is a 3px line of colour, and its left part is a slot for each open project, in that project's colour. The current project's slot is wider and bright, and the others are dim. The right end has the signals: cyan for unread notifications, a pulsing mauve when an agent needs you, grey for the battery, and red while an app [uses your camera, microphone or screen](apps.md#you-see-what-they-use).

**Hover** the line for a moment and a strip of labels slides down under it with every project's name, so you can see which slot is which. Click a slot or a label to switch to that project. **Hold `Super`** and the same strip is the top of the [system overlay](overlay.md).

## Closing hides, opening is instant

`strata project close`, or "Close …" in the palette, hides a project's windows on a special workspace instead of closing them. Nothing is stopped: apps, terminals and agents keep running, and an agent that needs you still lights the status line. Opening the project again brings them all back at once. In the palette, a closed project's row says what it still holds ("closed · 4 hidden · 2 agents").

Terminals on a project's workspace are remembered with their working directory and started again after a reboot. Programs such as `nvim` and `less` come back with the files they had open. Scrollback and other running programs aren't kept.

`strata project rename` gives a project a new name, and `strata project forget` drops one whose repository moved or is gone. Both are in the palette too, beside Close.

## Home is where you start

Your home directory is a project of its own, Home, and it owns every numbered workspace, so each monitor starts in it and you are never outside a project. It gets a grey slot in the status line only while it has windows or you are on it. Home is never closed, and its terminals come back at the next login. It has no agents, so `Mod+Shift+A` there opens the inbox.

## Colours that never look like alerts

Projects get their colours in order, and a colour is freed when its project closes. Cyan, mauve and the battery colours are never handed out, so a project can't be mistaken for unread mail or an agent waiting on you.

## On macOS

A project has an AeroSpace workspace of its own, and the same keys go between them. The status line is there too, on every monitor: a slot per project, then cyan for work to review, red for a failed agent, mauve for one that needs you, and the battery on a Mac that has one.

On a display with a notch, macOS puts no windows beside the camera housing. strata uses that strip for the project's name, the battery's charge and the time, and the project names fade in there when the pointer rests on it.

- **An empty project opens a terminal**, not its agent window.
- **Terminals aren't restored** after a restart.
- **Close, rename and forget** are in the `strata` command, not in the palette.

[Projects](../../docs/macos.md#projects) and the [status line](../../docs/macos.md#status-line) in the macOS guide have the rest.

## In the documentation

- [Projects](../../docs/usage.md#projects): the commands, closing, renaming, forgetting, restored terminals and colours.
- [Status line and overlay](../../docs/usage.md#status-line-and-overlay): what each segment means.
- [Keys](../../docs/usage.md#keys): the full keymap, and how to rebind it.
- [Terminals](../../docs/configuration.md#terminals): which programs are restarted after a reboot.
- [Design: Shell](../../docs/design.md#shell): why projects work this way.
