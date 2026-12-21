# Notifications

strata is the desktop's notification server. App notifications, agent events and system events all go through one router, which decides between a toast, the status line and the history.

## Toasts

Toasts appear top-right over the focused window as glass cards, at most three at a time. They never push the layout.

- **Normal** toasts last a few seconds. The notification then stays unread in the history and lights the cyan segment of the status line.
- **Critical** toasts have a red border and stay until you dismiss them.
- **Agent** toasts have a mauve border. A [hosted agent's](hosted-agents.md) permission request has **Allow** and **Deny** right on the toast, when the whole request fits on it.
- **Hovering** a toast pauses its timeout.

## The notification centre

`Mod+N` opens a drawer down the right edge with every notification you haven't dismissed. They're grouped by app, newest first, with critical ones at the top. Click one to open it, use its buttons, or reply inline where the app accepts a reply.

| Key | Does |
|---|---|
| `↑` `↓` or `j` `k` | Move |
| `Enter` | Open |
| `r` | Reply |
| `x` | Dismiss |
| `c` / `C` | Clear this app / clear everything (press twice) |

While the drawer is open, new notifications appear in it instead of as toasts. What it showed is marked read when it closes, not when it opens, so the unread dots still tell you what was new while you look.

## Focus mode

`Mod+F`, or the chip in the drawer's header, turns on focus mode for the current project. Normal notifications go straight to the history. Critical ones, and the project's own agents, still interrupt.

## In the documentation

- [Notifications](../../docs/usage.md#notifications): toasts, the centre's keys, focus mode and the CLI.
- [Agent toasts](../../docs/agents.md#toasts): when a toast offers Allow.
- [Design: Notifications and attention](../../docs/design.md#notifications-and-attention): the router, and what is kept.
- [Protocol: Notifications](../../docs/protocol.md#notifications): the methods behind it.
