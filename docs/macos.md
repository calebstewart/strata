# Using strata on macOS

How to use strata day to day on a Mac. [Install](install.md#macos) has what it needs and what macOS asks on the first run, [Agents](agents.md#on-macos) has the agent window, the inbox, review and design mode, and [Configuration](configuration.md#macos) the options.

On macOS strata adds projects, agents and a palette to the Mac's own desktop. AeroSpace tiles the windows, and Strata.app draws the rest: the status line, the palette, the overlay, the agent windows and the inbox. What macOS already does well is [left to it](#left-to-macos). The macOS version is [early](install.md#early), and changes often.

`Mod` below is `programs.strata.modifier`, Alt by default, which is the Option key.

## Keys

Each key is a bind of the name given, `programs.strata.binds.<name>`: set its `key` to change it, or `enable = false` to drop it. `keymap.enable = false` drops them all.

| Keys | | Binds |
|---|---|---|
| `Mod+Space`, `Mod+V` | The palette, the clipboard's history | `palette`, `clipboard` |
| hold `` Mod+` `` | The [overlay](#overlay) | `overlay` |
| `Mod+H` `J` `K` `L` | Focus the window that way, on the next monitor at the edge | `focus-left`, `-down`, `-up`, `-right` |
| `Mod+Shift+H` `J` `K` `L` | Move the window that way | `move-column-left`, `move-window-down`, `move-window-up`, `move-column-right` |
| `Mod+Tab`, `Mod+Shift+Tab` | The project this monitor showed before; send the window there and follow it | `previous-project`, `move-to-previous-project` |
| `Mod+C`, `Mod+R` | Comms, research; again goes back to the project | `comms`, `research` |
| `Mod+O`, `Mod+Shift+O` | Send the project, or the window, to the next monitor | `move-project-to-monitor`, `move-window-to-monitor` |
| `Mod+Enter` | A terminal in the project's directory | `terminal` |
| `Mod+Q`, `Mod+Shift+F`, `Mod+Shift+Space` | Close, fill the monitor, float | `close-window`, `fullscreen`, `toggle-floating` |
| `Mod+-`, `Mod+=` | Narrower, wider (shorter, taller when stacked) | `column-narrower`, `column-wider` |
| `Mod+/`, `Mod+,` | Tiles, or an accordion; again turns it the other way | `layout-tiles`, `layout-accordion` |
| `Mod+Shift+R`, `P`, `W` | Copy a picture of a region, the screen, a window | `screenshot-region`, `-screen`, `-window` |
| `Mod+Shift+;` | Service mode: `R` flattens the layout, `F` floats, `Backspace` closes all other windows, `Esc` reads the config again | `service-mode` |

strata's other settings for AeroSpace: one workspace for Home on each monitor, 1 on the main one and 2 on the second; no gaps but the status line's; the mouse follows the focus to another monitor; and an app hidden with `Cmd+H` comes back. It also has macOS keep separate spaces for each monitor, which applies from the next login, and turns off showing the desktop at a click on it.

The agent window and the inbox have [keys of their own](agents.md#on-macos).

Strata.app holds the keys of its own surfaces itself, so a key it shares with the main mode of your own AeroSpace settings is an error, and one another app holds (Raycast's is `Option+Space` until changed) may not reach it.

## Projects

A project is a git repository with an AeroSpace workspace of its own, named after its directory. The numbered workspaces are [Home](usage.md#home). Open one with `strata project open <dir>`, or type its path in the palette.

- **Each monitor shows its own project.** Switching changes the monitor you are on. A project the other monitor shows is focused there, not pulled across.
- **Opening an empty project** opens a terminal in its directory, not its agent window as on Linux. `projects.firstOpen` does nothing here.
- **Terminals are not restored** after a restart.
- **Closing** a project (`strata project close`) leaves its windows on their workspace, which nothing then shows, and takes it out of the status line. Its agents keep working. Opening it brings the windows back.
- **Closing, renaming and forgetting** are in the `strata` command, not in the palette.

## Status line

The status line is 3px along the top of every monitor, or directly above the windows on a display with a camera housing (a notch):

- **Projects**: one part per open project in its own colour, bright for the one this monitor shows and dim for the rest. Home is grey and comes last. A click shows the project on that monitor, or goes to the monitor that shows it already. Clicks do nothing while the menu bar shows.
- **Cyan**: an agent finished, and you have not reviewed its work yet.
- **Red**: an agent failed.
- **Pulsing mauve**: an agent needs you. It is steady with macOS's Reduce Motion on.
- **The battery**, at the right end on a Mac that has one: grey, and filled from the right as far as it is charged. It is green while plugged in, yellow below 20% and red below 10%.

It is empty while the daemon is not running, and gone on a monitor that shows an app in macOS's full screen. It has no camera segment as on Linux.

### Beside the notch

macOS puts no windows beside the camera housing. There the strip above the line is black, with the project this display shows on the left, and the battery's charge, the date and the time on the right. The charge turns yellow and red when the line does.

### Names on hover

Rest the pointer on the line, or that strip, for a moment and it shows the names of its parts: each project with its number of windows, how many agents are to review, failed or need you, and the battery's charge with the time left. Click a project to show it. In the strip the names fade in where the project and the time were, on both sides of the notch and never under it. On other displays they slide down over the top of the windows, as on Linux, and leave when the pointer does. Beside the notch, where names have little room, the number of windows and the battery's time left go first.

While the menu bar shows, there is no strip and nothing to hover: the line is just under the menu bar on a display with a notch.

## Overlay

Hold `` Option+` `` and a shade comes down on the focused monitor, over full-screen apps too. Let go of either key and it leaves. It never takes the keyboard.

- **Along the top**, the status line with its names, as when you hover it: beside the notch on a display that has one. A click on a project shows it.
- **The clock and date.**
- **Keep awake.** A click turns it on, until turned off, or off. It reads **Held** while an agent that works keeps the Mac up.
- **Timer**, while one runs: the soonest.
- **Spend**: what agents spent this week and each project's share, or the 5-hour and weekly [usage limits](agents.md#usage-limits) once an agent has reported them.
- **Battery**, on a Mac that has one.
- **Agents**, those that need you first. A click opens the session, or the project of an agent in a terminal.

It also leaves when you go to another app, project or monitor, open one of Strata's other surfaces, when the screen locks or sleeps, and after 20 seconds without a click. It then stays away until the key is released.

If it never shows, another app may hold the key for itself, which macOS does not tell Strata: give one of them another key. If it closes too early or stays too long, `~/Library/Logs/strata-app.log` has a line for each time it closed, with the reason.

The key is a bind like the others. macOS tells an app about a modifier held alone only with the Input Monitoring permission, so `overlay.key` does nothing here. To hold a single key, use one that types nothing, or map a spare key to it with Karabiner:

```nix
programs.strata.binds.overlay = {
  key = "f13";
  mods = [ ];
};
programs.strata.overlay.holdDelay = 200;  # milliseconds; 0, the default, shows it at once
```

With the default key, the US keyboard's `` Option+` `` no longer types a grave accent: hold the letter instead, or change the key.

Linux's other tiles are not there: Control Centre has Wi-Fi, Bluetooth, sound and brightness.

## Palette

The palette searches projects, windows, apps and power actions, ranked as on Linux by match and by what you pick often. `Enter` opens the selected one, `↓` `↑`, `Ctrl+N` `Ctrl+P` or `Ctrl+J` `Ctrl+K` move, and `Esc` or a click outside closes. An absolute path (`/…` or `~/…`) opens as a project. Apps come from `/Applications`, `~/Applications`, `/System/Applications`, `/System/Library/CoreServices/Applications` and the folders directly in them, and the Finder; one that is running comes to the front instead of starting again. Without the daemon, only apps and actions that do not need it are listed.

Agents are in it as on Linux: "Go to" each session, with its project and state, "New agent in" each project (type the prompt, `Tab` for the branch's name), "Project intake in" each project, "Reopen" for each closed session, ["Search conversations…"](usage.md#searching-conversations) and "Open design…" for the [designs](agents.md#designs-on-macos) sessions showed before. Handing off a session is not in it: use `strata agent hand-off`. To give the search a key, set a bind's `app` to `conversations`.

The power actions are Lock, Sleep, Restart, Shut down and Log out, with showing or hiding the menu bar beside them. Until something is typed they come last, however often you use them, so that `Enter` alone never locks the Mac. Restart, Shut down and Log out take a second `Enter`; typing or moving takes the first one back. macOS then asks every app to quit, and one with unsaved work can call it off. The first time, macOS asks whether Strata may control loginwindow. If the palette closed meanwhile, allowing it starts nothing: choose the action again. It may ask again after an update of strata, as it knows the app only by its exact build. If you refused, allow it under System Settings › Privacy & Security › Automation.

Not there: apps' own actions ("Firefox: New Private Window"), which macOS apps do not declare; and the names of the apps that hold off a restart or sleep, on the power actions or on keep awake. Sleep does not wait for them.

### Timers and alarms

Timers and alarms are typed into the palette [as on Linux](usage.md#timers-and-alarms): `timer 10m tea`, `alarm 7:30`. One that rings shows a card in the top right corner of the focused monitor, with a sound, until you snooze or dismiss it. It is Strata's own card, not a macOS notification, so macOS's focus modes do not hold it back and it shows while you share the screen. A restart of the daemon drops the cards still open.

## Clipboard history

`Mod+V` shows the [clipboard's history](usage.md#clipboard-history): what was copied since the Mac was last unlocked, in memory only. `Enter` puts a clip back on the clipboard, `Shift+Delete` forgets it, and `Esc` closes or goes back to the search. What is never kept differs a little from Linux:

- Copies marked as secret, transient or generated the way [nspasteboard.org](https://nspasteboard.org) describes, as password managers do.
- Copies made while a password manager is in front. [`clipboard.excludeClasses`](configuration.md#clipboard-history) takes bundle identifiers here; the default has Passwords, Keychain Access, 1Password, Bitwarden, LastPass and KeePassXC.
- Copies that Chromium says are from one of `clipboard.excludeSources`.
- Copies from your iPhone or iPad (Universal Clipboard): which app they are from is not known.

macOS can ask before an app reads what another one copied, the first time right after you copy something. If you refuse, or it asks every time, nothing is kept and the palette says so: allow Strata under System Settings › Privacy & Security › Paste from Other Apps.

## Spaces

[Comms, research, media and your own](usage.md#spaces) are AeroSpace workspaces that belong to no project. One takes the place of the project on the focused monitor. Its key again, or `Mod+Tab`, goes back to the project; `Esc` does not, as AeroSpace cannot pass a key on to the app. A space the other monitor shows is focused there.

Which apps they hold is set in Nix. Apps are named by bundle identifier (`osascript -e 'id of app "Slack"'`):

```nix
programs.strata.spaces.comms.apps = {
  slack.appId = "com.tinyspeck.slackmacgap";
  signal.appId = "org.whispersystems.signal-desktop";
};
```

- **Every window of a space's app goes to the space**, wherever it was opened. So a link opened from a project takes you to research.
- **Comms** starts with no apps. Those you name open in the background at login, unless their `autostart` is off, and with the key when they have no window.
- **Research** is Google Chrome as it is, with your own profiles, opened with the key. For another browser, set `spaces.research.apps.browser.appId`. `research.package`, `dataDir`, `extraArgs` and `autostart` do nothing here.
- **Media** and your own work the same way. `media.apps.spotify` is Spotify's own app.
- **`classes`** are bundle identifiers too, of apps whose windows go to the space but which it does not open.

Your own `on-window-detected` callbacks come first, and AeroSpace runs only the first that matches a window.

## Screenshots

`Mod+Shift+R` copies a picture of a region you draw, `Mod+Shift+P` one of the screen, and `Mod+Shift+W` one of a window you click. They use macOS's own `screencapture` and put the picture on the clipboard: `Cmd+V` in an agent's reply box attaches it. There is no toast, as on Linux, to send it from.

## Keep awake

Keep awake is in the palette as on Linux ("Keep awake", "Keep awake for 1 hour", "Stop keeping awake") and in `strata awake`. While it is on, neither the Mac nor its screens sleep for want of input. Behind the lock the screens go off as usual and the Mac stays up. It outlasts a restart of the daemon, not a log out. With `agents.keepAwake.enable`, whose default here is `agents.host.enable`, an agent session that works keeps the Mac up but not the screens, by [Linux's rules](usage.md#lock-and-idle). The palette names the sessions. `pmset -g assertions` shows both, under `strata-core-macos`. Closing the lid and choosing Sleep still put the Mac to sleep.

## Menu bar and Dock

With `macos.hideMenuBar`, Strata turns on macOS's own "automatically hide the menu bar" and makes the bar transparent, so that the pointer at the top edge does not show it. The status line and the strip beside a notch take the clicks there. The menus still open from the keyboard (`Ctrl+F2`), and "Show or hide the menu bar" in the palette brings the bar back until Strata next starts. The transparency is a private macOS call: if an update of macOS breaks it, the bar shows when the pointer reaches the top. Auto-hide stays on when you turn the option off or remove Strata: turn it off under System Settings › Menu Bar.

With `macos.hideDock`, the Dock hides until the pointer reaches its edge. Strata has an icon in it only while an agent's or a design's window is open.

## The strata command

`strata` talks to the daemon as on [Linux](usage.md#cli), and says so when something is not available on macOS. These work:

| Command | Does |
|---|---|
| `strata ping` | Check that the daemon is running |
| `strata project open \| list \| close \| previous \| rename \| forget \| mode \| model` | [Projects](#projects) |
| `strata window list \| focus \| to-previous` | Windows and their projects |
| `strata agent …`, `strata intake start` | [Agents](agents.md#cli), but not `remote` |
| `strata awake [on \| off \| for 2h]` | [Keep awake](#keep-awake) |
| `strata state [--watch] [--part <name>]` | The state Strata.app draws, as JSON |
| `strata call <method> [<json>]` | Call a [method the daemon has](protocol.md#on-macos) |

## Logs

strata runs as launchd agents. Each logs to a file in `~/Library/Logs`:

| Agent | Runs | Log |
|---|---|---|
| `strata-core` | The daemon | `strata-core.log` |
| `strata-app` | Strata.app | `strata-app.log` |
| `strata-sidecar` | The [agent host](agents.md#on-macos), with `agents.host.enable` | `strata-sidecar.log` |
| `strata-spaces` | Opens the spaces' apps at login, if there are any | `strata-spaces.log` |

The daemon and the agent host start through a login `zsh`, so agents have the `PATH` your terminal has.

## Left to macOS

These parts of the Linux desktop have no counterpart in strata here:

- **The lock screen and idle.** The palette can lock the Mac, and [keep awake](#keep-awake) holds off its sleep.
- **Notifications.** Notification Centre has them all. strata adds only [its agents'](agents.md#on-macos), and has no focus mode of its own.
- **Wi-Fi, Bluetooth, sound and brightness**, which are in Control Centre, and power modes and the charge limit, in System Settings.
- **Permissions, file dialogs, screen sharing** and the menu bar's items.
- **The empty desktop's widgets**, the calendar and the weather.
- **strata's own window layout.** AeroSpace tiles the windows.
- **The scratch terminal** and the system monitor.
