# Command palette

`Mod+Space` opens one search over everything: projects, windows, desktop apps and their actions, and system actions. It replaces the launcher, the window switcher and the power menu.

## One list, ranked by habit

Results are ranked by how well they match what you typed and by what you pick often and recently, so the project you work in every day comes first after a letter or two. Each row says what kind of thing it is: a project, a window, an app, an agent, an action or an app's command.

Typing an absolute path (`/…` or `~/…`) offers to open it as a [project](projects.md).

## Start an agent from it

The palette has an action for agents in each project: "New agent in …". Choose it and the input holds the agent's prompt instead of a search. The branch name comes from the prompt, and `Tab` lets you edit it. `Enter` starts the agent in a worktree of its own, and the session opens in the project's agent window.

The palette also has "Project intake in …", "Open design for …" and "Hand off … to a terminal" for [hosted agents](hosted-agents.md), and "Go to …" for every agent, which opens its project and its tab.

## The overlay's toggles, from the keyboard

Focus mode, Wi-Fi, Bluetooth and muting the output or the mic are in the palette too, each named for what it will do: "Turn Wi-Fi off", "Unmute mic".

## Apps' own actions

The actions an app's desktop entry declares are rows of their own, named for the app and the action: "Firefox: New Private Window", "NixOS Updates: Check for updates". They work while the app isn't running. A hidden entry's actions are listed too, without the entry itself, so a background service can put a command in the palette. To leave an app's actions out, list it in [`programs.strata.palette.hideActions`](../../docs/configuration.md#palette).

## Commands from running apps

A running app, or a script through `strata command`, can add rows of its own, such as "Backup: Back up now", once you allow it on a card. They go when the app quits. The apps you allowed are listed in "Permissions…", where you can deny or forget them. See [External commands](../../docs/external-commands.md).

A command marked with "…" opens a view of the app's own: a list it fills, such as the generations to roll back to. A bar above the search names the app, so its list can't be taken for strata's own. Type to search it, and press `Enter` to choose. A choice that needs care asks for a second `Enter`. `Esc` goes back a view at a time. Some apps search their own list as you type (packages, search results); the footer then says what you type goes to the app. See [Views](../../docs/external-commands.md#views).

## Join a Wi-Fi network

"Join Wi-Fi network…" lists the networks nearby, with "Other network…" for a hidden one. `Enter` joins: when the network needs a password, the palette's input becomes a masked password field. Any other password NetworkManager needs (a changed one, a VPN that asks every time, an 802.1x login) is asked for the same way. See [Joining a Wi-Fi network](../../docs/usage.md#joining-a-wi-fi-network).

## Pair a Bluetooth device

"Pair a Bluetooth device…" scans for devices nearby and lists the ones not paired yet. `Enter` pairs one: a card shows the code to compare, the code to type on a keyboard, or takes the PIN an older device wants. A paired device is trusted and connected. See [Pairing a Bluetooth device](../../docs/usage.md#pairing-a-bluetooth-device).

## Clipboard history

`Mod+V` opens the palette on what you have copied since you last unlocked, with a preview of the one selected. Copies from password managers are never kept, and the history is dropped when the screen locks: see [Clipboard history](clipboard.md).

## Power actions that ask first

Reboot, power off and log out ask for a second `Enter`. Lock and suspend happen at once. `Esc` or a click outside closes the palette.

## On macOS

The same key and the same ranking, over projects, windows, apps, agents and power actions. Agents start from it, and it has project intake, closed sessions, conversation search, designs, timers, keep awake and the clipboard's history. Restart, Shut down and Log out ask for a second `Enter`.

It has no Wi-Fi or Bluetooth, which stay in Control Centre, and no apps' own actions or commands. Handing a session off to a terminal is in the `strata` command. See [Palette](../../docs/macos.md#palette) in the macOS guide.

## In the documentation

- [Palette](../../docs/usage.md#palette): what it searches and how it ranks.
- [Starting an agent](../../docs/agents.md#starting-one): every way to start a hosted agent.
- [Design: Principles](../../docs/design.md#principles): "One search for everything".
