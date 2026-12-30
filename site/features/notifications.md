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
| `m` | Mute this app, or stop its toasts |
| `c` / `C` | Clear this app / clear everything (press twice) |

While the drawer is open, new notifications appear in it instead of as toasts. What it showed is marked read when it closes, not when it opens, so the unread dots still tell you what was new while you look.

## Focus mode

`Mod+F`, or the chip in the drawer's header, turns on focus mode for the current project. Normal notifications go straight to the history. Critical ones, and the project's own agents, still interrupt.

Focus can also run for a while and end on its own: `strata notifications focus --for 1h`, or "for 1 hour" and "for…" in the palette. The drawer's chip counts down, and a small pill at the bottom of the screen says when focus starts and ends.

## Muting an app

Press `m` on an app's notification in the drawer to stop its toasts (they still count as unread), and again to mute it: its notifications then go only to the history, already read. A third press puts it back. `strata notifications rule` does the same from a shell, and `programs.strata.notifications.mute` and `.noToasts` set rules in Nix.

## Sounds

A notification that toasts plays a sound from your sound theme, through PipeWire. One that doesn't toast plays none: focus mode, a muted app or a shared screen are silent. Behind the lock screen it still sounds, and with the lid shut nothing plays. Chat apps that play their own sounds are left to them. The battery warnings have sounds of their own.

Some sounds answer what you just did instead: a shutter when you take a screenshot, and a sound when you plug in or unplug. Focus mode doesn't silence these, and they never cut off a notification's sound. Each can be switched off or swapped for another sound in the theme.

## On macOS

Only strata's agents are here. One that needs you or fails sends an ordinary macOS notification, with **Allow** on it when the request is a short one, and a click opens its session. macOS's own Focus and settings apply to it.

Other apps' notifications stay in Notification Centre. macOS lets no app take them over, so there are no toasts, drawer, focus mode or app rules of strata's own. See [Agents on macOS](../../docs/agents.md#on-macos).

## In the documentation

- [Notifications](../../docs/usage.md#notifications): toasts, the centre's keys, focus mode, app rules and the CLI.
- [Configuration: Notifications](../../docs/configuration.md#notifications): app rules in Nix.
- [Sounds](../../docs/usage.md#sounds) and [their options](../../docs/configuration.md#sounds): which sound plays when, and feedback sounds.
- [Agent toasts](../../docs/agents.md#toasts): when a toast offers Allow.
- [Design: Notifications and attention](../../docs/design.md#notifications-and-attention): the router, and what is kept.
- [Protocol: Notifications](../../docs/protocol.md#notifications): the methods behind it.
