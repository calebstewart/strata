# Using strata

How to use strata day to day. Agents have their own guide in [agents.md](agents.md), and every option is listed in [configuration.md](configuration.md).

`Mod` below is `programs.strata.modifier`, Alt by default. The overlay is held on a key of its own, `programs.strata.overlay.key`, Super by default, so shortcuts are on Alt and the overlay on Super.

## First run

After a home-manager switch, [log in](#logging-in) to Hyprland. `strata.target` starts with the graphical session and runs four services: `strata-core` (the daemon), the shell, the lock screen and, with Claude Code enabled, the agent host.

```sh
strata ping                 # is strata-core up?
strata project open ~/src/app   # create the project and switch to it
```

Press `Mod+Enter` for a terminal in the project, and hold `Super` to see the overlay.

If something is missing, look in the logs. `journalctl --user -u strata-core` covers the daemon and `-u strata-shell` covers the UI. On Hyprland 0.57 or newer, set `wayland.windowManager.hyprland.configType = "lua"`. Without it the module warns that Hyprland ignores the config it writes.

## Logging in

strata is a Hyprland session, and any way of starting Hyprland starts it. strata also builds the start command itself, `programs.strata.session.command`, linked at `~/.config/strata/session`. It runs Hyprland through `start-hyprland` (Hyprland 0.53 or later), which restarts a crashed compositor in safe mode, and it names the Hyprland your home-manager configuration was written for. From a TTY, run `~/.config/strata/session`.

**A display manager (NixOS).** Import strata's NixOS module and turn the session on:

```nix
imports = [ strata.nixosModules.default ];
programs.strata.session.enable = true;
services.displayManager.defaultSession = "strata";  # optional
```

The display manager's list gains a `strata` entry, next to nixpkgs' `Hyprland`. It runs your `~/.config/strata/session`. A user without that file (strata not enabled in their home-manager) is sent back to the greeter, with the reason in the journal; the `Hyprland` entry still works for them.

- **Which Hyprland runs.** The one in your home-manager configuration, not `programs.hyprland.package`. Keep the two on the same nixpkgs, or set `wayland.windowManager.hyprland.package = null` to run the system's.
- **UWSM** is not supported: the `strata` entry starts Hyprland through `start-hyprland`, with or without `programs.hyprland.withUWSM`.

**Autologin, started locked.** Set `programs.strata.session.startLocked = true` in home-manager (Hyprland 0.56 or later). Hyprland then starts locked and strata's lock screen takes the lock over, so the first thing you see is the lock screen, and an autologin never shows an open desktop. With greetd, in the system configuration (the command is the NixOS module's, which runs your `~/.config/strata/session`):

```nix
imports = [ strata.nixosModules.default ];
programs.strata.session.enable = true;  # programs.hyprland: portals, graphics
services.greetd = {
  enable = true;
  settings.initial_session = {
    command = config.programs.strata.session.command;
    user = "you";
  };
};
```

For a splash in strata's colours from power-on to the lock screen, and the disk's passphrase asked for on it, add the [boot splash](configuration.md#boot-splash).

Without `startLocked`, that autologin lands on the desktop with no password asked. Behind a display manager leave it off, or you type the password twice.

If Hyprland crashes, `start-hyprland` restarts it in safe mode, with Hyprland's recovery config and not yours. If it was locked, it comes back locked: with `startLocked` strata's lock screen takes that lock over again, and without it nothing can, so unlock from a TTY (`loginctl unlock-session`) or restart the session. This is Hyprland's behaviour for every session started through `start-hyprland`.

A setup that starts `~/.wayland-session` can link the command there: `home.file.".wayland-session".source = config.programs.strata.session.command;`.

## Keys

strata ships a full keymap, so a host needs no Hyprland binds of its own. Each key is a `programs.strata.binds.<name>` entry:

- `binds.<name>.key = "W"` rebinds one key.
- `binds.<name>.enable = false` drops one key.
- `keymap.enable = false` drops the window, column, project and session keys so you can bring your own. Feature keys (palette, overlay, spaces, focus mode, notifications, agents) stay.

| Key | Bind | Does |
|---|---|---|
| hold `Super` | `overlay` | [Overlay](#status-line-and-overlay) ([`overlay.key`](configuration.md#overlay)) |
| `Mod+Space` | `palette` | [Palette](#palette) |
| `Mod+V` | `clipboard` | [Clipboard history](#clipboard-history) |
| `Mod+N` | `notifications` | [Notification centre](#notifications) |
| `Mod+F` | `focus-mode` | Focus mode for the current project |
| `Mod+C` / `Mod+R` | `comms` / `research` | Toggle the [comms / research space](#spaces) |
| `Mod+S` | `media` | Toggle the [media space](#spaces), when `spaces.media.enable` is on |
| ``Mod+` `` | `scratch` | Show or hide the [scratch terminal](#scratch-terminal) |
| `Mod+A` | `inbox` | [Agent inbox](agents.md#inbox) |
| `Mod+M` | `system-monitor` | [System monitor](#system-monitor) |
| `Mod+Shift+A` | `agent-window` | The project's [agent window](agents.md#agent-window): open, focus or close it |
| `Mod+H` / `Mod+L` | `focus-left` / `focus-right` | Focus the main area / the side column ([layout](#layout)); without it, the window to the left / right |
| `Mod+J` / `Mod+K` | `focus-down` / `focus-up` | The next / previous window in the side column, brought into view if it waits; without the layout, the window below / above |
| `Mod+Shift+H` / `Mod+Shift+L` | `move-column-left` / `-right` | Swap the focused side window with the main one, and back; without the layout, move the window left / right |
| `Mod+Shift+J` / `Mod+Shift+K` | `move-window-down` / `-up` | Move the window down / up the side column (without the layout, down / up) |
| `Mod+-` / `Mod+=` | `column-narrower` / `column-wider` | The main area's share, by 5% (strata's layout only) |
| `Mod+Q` | `close-window` | Close the window |
| `Mod+Shift+F` | `fullscreen` | Fullscreen |
| `Mod+Shift+Space` | `toggle-floating` | Float or tile the window |
| `Mod+Tab` | `previous-project` | Back to the project this monitor showed before; over a space, leaves the space instead |
| `Mod+Shift+Tab` | `move-to-previous-project` | Send the window to that project, and follow it |
| `Mod+O` | `move-project-to-monitor` | Move the project to the [other monitor](#two-monitors) |
| `Mod+Shift+O` | `move-window-to-monitor` | Send the window to the project on the other monitor |
| `Mod+Enter` | `terminal` | Terminal in the current project's directory |
| `Mod+Backspace` | `lock` | Lock the session |
| `Mod+Shift+R` | `screenshot-region` | [Screenshot](#screenshots) of an area, or of a window you click |
| `Mod+Shift+P` / `Mod+Shift+W` | `screenshot-screen` / `-window` | [Screenshot](#screenshots) of the focused monitor / window |
| Volume, mute, mic mute, brightness and media keys | `volume-up`, … | Also work on the lock screen; volume and brightness repeat while held. Volume, mute, mic mute and brightness show the new level for a moment in a small pill at the bottom of the focused monitor, on the lock screen too (not while the overlay is up) |

Each project is its own workspace, reached through the palette or `Mod+Tab`. Hyprland's numbered workspaces, where every monitor starts, all belong to the [Home project](#home).

### App shortcuts

Apps can ask for keys that work everywhere (Signal's push-to-talk, a media player's play/pause) through the GlobalShortcuts portal. strata shows a card listing each one, with its description and the key the app suggests. A key the keymap (or another app) already has shows who has it and can't be ticked: give it another key or leave it out. A ticked shortcut with no key is allowed but does nothing until you give it one.

- `Space` ticks or unticks the selected shortcut; `Enter` on it takes a new key: press it, with its modifiers (`Esc` keeps the old one).
- `Enter` elsewhere allows the ticked ones; `Esc` denies them all.

Allowed shortcuts work in every project, even when the app is not focused. strata remembers them by app id, so the app is not asked again. An app the portal cannot identify can't ask for any: the portal refuses it ([how apps get their id](permissions.md#how-an-app-gets-its-id)). They are bound in Hyprland at runtime, apart from the keymap above, and bound again after a config reload. A key you later give to a `binds.<name>` entry stays the keymap's: the app's shortcut is then shown as taken.

"App shortcuts…" in the palette lists them all, with their app and key (an app's own settings may open it too). `Enter` gives the selected one a new key, and `Shift+Delete` removes it: the key is unbound, and the app asks again next time it wants it. `strata shortcuts list` and `strata shortcuts remove <app> [<id>]` do the same from a shell. This needs Hyprland's Lua config; with hyprlang, apps' shortcuts go to xdg-desktop-portal-hyprland as before.

### Permissions

When an app asks through a portal for something it needs your say on (the camera, or a screenshot taken without you choosing it), strata asks on a card: `Enter` allows, `Esc` denies. The portal remembers the answer, so the app is not asked again. The location portal asks on the same card ([Location](configuration.md#location)). Other portals remember answers too (notifications, running in the background), without a card from strata.

"Permissions…" in the palette lists every answer it remembers, one row per app and permission: "Firefox · Camera", with allowed, denied or ask beside it. Apps outside a sandbox that the portal cannot identify share one answer, listed as "Unidentified apps" ([App permissions](permissions.md) says which those are). A share you let an app repeat without asking ([sharing the screen](#sharing-the-screen)) is listed too: "Firefox · Window share, without asking", with the window, screen or workspace beside it ("Screen share, without asking" when strata can't tell what it shares); likewise "Remote desktop" and "Input capture".

- `Shift+Delete` revokes the selected one: the app is asked again next time. On "Unidentified apps" that is every app sharing that answer.
- `Tab` denies it, or sets a denied one to ask every time. Notifications have no "ask": the portal never asks about them, so `Tab` only denies. A share without asking can only be revoked: the app's next share brings the picker back. One that is running goes on until it ends; strata keeps it revoked when it does. While an app shares something it started without asking, that share is not listed: it comes back to the list when the share ends.
- There is no key to allow: let the app ask, and allow it on the card.
- **"not enforced"** beside a denied app: it runs outside a sandbox, so it is refused when it asks, but could use the camera (or whatever it is) without asking. See [What a "no" is worth](permissions.md#what-a-no-is-worth).
- **"used", "never asked"** beside a location: apps outside a sandbox get the location without being asked, and the portal only notes that they did.

An app's palette commands are listed as "Backup · Palette commands": `Tab` denies them, and `Shift+Delete` forgets the answer, so the app asks again. An app that reads your projects is listed as "Zed · Projects", and the same keys apply.

A change only reaches the app's next request: an app already using the camera keeps it until it asks again. The list updates as apps' answers change while it is open.

The same from a shell:

```sh
strata permissions list [<app>]                   # every answer, or one app's
strata permissions remove <app> [<permission>]    # forget one, or all of the app's
strata permissions deny <app> <permission>
strata permissions ask <app> <permission>         # ask every time
```

A forgotten app is asked again, except about notifications, running in the background, game mode, realtime and inhibit: the portal allows those without asking, so forgetting a denial allows them again.

`<app>` is the app id and `<permission>` the name, both as `list` prints them: `strata permissions remove org.mozilla.firefox camera`. For unidentified apps, give `""`. A share without asking is named by the start of its token (`screen-share/3f2a91c0`); `screen-share` alone is all of the app's, and `tile` all of its overlay tiles. An answer set in Nix can't be changed here: `remove <app>` keeps it and says so.

### Apps in the background

A sandboxed (Flatpak) app that keeps running after its last window closes is asked about once, on a card: **Always allow**, **This time** or **Stop it**. "Stop it" quits the app and stops it from running in the background again. `Enter` presses the selected button (starting on "This time"), `Tab` moves between them, and `Esc` lets it run this time. An app that asks the portal to run in the background itself is allowed without a card, unless you denied it or set it to ask every time in ["Permissions…"](#permissions): on ask, you get the usual "may this app…?" card.

While apps run in the background, the overlay lists them under Agents and Notifications, with what each says it is doing ("Syncing 3 rooms"), beside the [tray](#the-tray)'s items. Right-click one (or click its ⋯) and choose **Stop** to quit that app; it can run in the background again next time. To change your answer later, use ["Permissions…"](#permissions) in the palette: the app's "Background" row can be denied, or revoked so it is asked again.

An app can also ask to start at login. Allowing it on the card is not enough: it starts only with [`systemd.xdgAutostart`](configuration.md) on, which runs every XDG autostart entry at login (the portal writes one for the app). It is off by default, because it runs the entries other packages install in `/etc/xdg/autostart` too.

### Authentication required

When something asks polkit for your password (`pkexec`, mounting a disk, restarting a system service), strata asks on a card. It shows what is asked ("Authentication is needed to run … as the super user"), who asks, and for `pkexec` the command that will run, in a box of its own. Type the password and press `Enter`; `Esc` cancels.

- **Starting, stopping or restarting a service** (`systemctl restart tailscaled`) shows the unit in a box: systemd's description of it ("Tailscale node agent"), then its name and what will happen to it ("tailscaled.service · restart").
- **A new transient unit** (`run0`, `systemd-run`) says "A new transient unit. strata can't see what it will run.", with its name. systemd doesn't create the unit until you approve it, so the card can't show what it will run. For now that includes run0's command (#363). Check the terminal you ran it from.
- **While you share the screen**, the command box reads "Command hidden while the screen is shared". To read it before approving, click "Show command" or `Tab` to it and press `Space` or `Enter`. The command stays open until the request ends. Unit descriptions are always shown.

- What you type goes into the field as soon as the card is up. `Enter` counts only half a second after it appears, so an Enter meant for another window does not send half a password.
- A wrong password empties the field and turns it red, with "attempt 2 of 3". After the last attempt (`polkit.maxFailures`, [configuration](configuration.md#polkit)), polkit refuses the request.
- With a fingerprint reader set up for polkit, the card says "Place your finger on the fingerprint reader" first; the password field comes once the reader gives up.
- When more than one user may authenticate (members of `wheel`, root), "Authenticate as" picks one: `Tab` to it, then `←` `→`.
- `Tab` also reaches Authenticate and Cancel; `Space` presses them. `Enter` and `Space` on "Show command" only open or close the command.

Locked, the card waits: it appears after you unlock, empty. One card is up at a time: a portal card already up stays until answered, and one that comes later waits for this one.

### An app not responding

When a window stops answering, Hyprland asks what to do with it, and strata shows the question on the same card: "GIMP isn't responding", with the window's title. **Wait** has the keyboard: `Enter` (half a second after the card appears) or `Esc` waits, and Hyprland asks again if the app is still stuck. `Tab` to **Force quit** to kill it. The card goes by itself when the app recovers or its window closes.

Hyprland's other questions (a permission request with `ecosystem:enforce_permissions`) come on the card too, with Hyprland's own words and buttons. No button has the keyboard until `Tab` gives it one; `Esc` closes the card without answering.

When strata can't show the card (strata-core or the shell is not running, or after a crash, when Hyprland starts in safe mode), Hyprland's own dialog shows instead, so a stuck app can always be killed. To always have Hyprland's own, turn [`dialogs.enable`](configuration.md#hyprlands-dialogs) off.

### The tray

Apps that put an icon in a system tray (Discord, Steam, Slack, nm-applet, Syncthing) put it in strata's: the overlay's "In the background" box shows one chip per app, three to a line, with what the app says about itself ("2 mentions"). An app that is also running in the background is one chip.

- **Click** a chip to bring its app back (or, for an app that is only a menu, to open it). **Right-click** it, or click the ⋯ that shows on hover, for its menu. A **middle click** and the **wheel** go to the app, which decides what they do (nm-applet ignores them; some players change the volume).
- **Its menu opens in the palette**: type to search it, `Enter` to choose an entry or open a submenu, `Esc` (or `Backspace` on an empty line) to go back up. An app running in the background has **Stop** last.
- **In the palette**, every tray item is an entry: `Enter` brings the app back, and "<app> menu…" opens its menu. Items the app marks as unimportant (Passive) are left out of the overlay but stay in the palette.
- **An app asking for attention** gets a mauve dot and moves to the front of the box. Nothing toasts: the app's own notifications do that.
- `strata tray list` shows every item, and `strata tray activate discord` clicks one.

To keep an item out of the box, list it in [`programs.strata.tray.hidden`](configuration.md#tray). If another tray (waybar, another bar) is already running when strata-core starts, strata has none until it is restarted after the other one quits; `strata tray list` says so.

## Layout

strata's layout places a project's windows by what they are, so a new window lands in a place you can predict. It is on by default with Hyprland's Lua config ([`layout.enable`](configuration.md#general)).

### Where windows go

- The **agent window** alone fills the screen. Once anything opens beside it, it keeps the main area on the left, 60% of the width by default (`layout.ratio`). `Mod+-` and `Mod+=` change that by 5% for the project, until Hyprland restarts.
- **Designs**, **terminals** and **other windows** share a column on the right, in that order: designs first, then terminals, then the rest. A new window joins the end of its kind's group. `Mod+Shift+J` and `Mod+Shift+K` move the focused window down or up the column, and the column keeps that order.
- A project with no agent window gives its first window the main area.
- **Floating windows**, the scratch terminal among them, are not part of the layout. Fullscreen works as usual.
- Every workspace has its own column, ratio and order, the comms and research spaces included.

A window's kind comes from its title and app id. The agent window's title starts with `Agents · `. The design viewer's app id is `strata-design`. A terminal has the app id of [`terminal.appId`](configuration.md#terminals). Everything else is another window. To choose a window's kind yourself, give it a `strata-agent`, `strata-design`, `strata-terminal` or `strata-other` tag with a window rule of your own. The tag wins over the rest.

### Keys

`Mod+H` focuses the main area and `Mod+L` the side column. Past either edge they do what Hyprland does, so they still reach the other monitor. `Mod+J` and `Mod+K` step to the next or previous window in the side column, wrapping from the last to the first. `Mod+Shift+H` (or `L`) swaps the focused side window into the main area, and pressing it again puts the agent window back.

Dragging a border does not resize windows under this layout: Hyprland 0.57 tells a Lua layout nothing about the drag. Use `Mod+-` and `Mod+=`.

### Fewer side windows at once

By default (`layout.sideVisible = 0`) the side column shows every side window, each an equal share of its height. On a small screen, `layout.sideVisible = 1` shows one side window at a time, at full height, and `2` shows two, each half the height.

The windows shown are always a run of neighbours in the column's order. The rest wait off-screen, at the size they would have if shown:

- **Where they wait.** The windows before the run wait just above the screen, and the windows after it just below, in the column's order, a short gap past the edge. When a spot like that would be on another monitor (one stacked above or below this one), the window waits far below instead. A waiting window keeps running; it is only placed where no screen shows it.
- **Stepping through.** `Mod+J` and `Mod+K` move focus one window along the column. When the next window waits off-screen, the run slides one slot to bring it in: the windows shown move up or down together, and the next one slides in beside them. The order on screen is always the column's. Past the last window, the run goes back to the start of the column.
- **Anything that focuses a waiting window** brings it in the same way, such as strata opening a design again, a notification or the palette.
- **A new window** shows: the run slides to it. But the focused window is never moved off-screen. A design that opens while you type in a terminal waits, and the badge counts it. After a window closes or moves, the run slides so that the focused window stays shown.

The slide is Hyprland's `windowsMove` animation. With a curve that overshoots (Hyprland's default, like many configs, overshoots by 5%), each window slides a little past its place and settles back. To stop that, give `windowsMove` a curve that ends at 1.0.

### The badge

While side windows wait off-screen, a badge in the top right corner of the monitor, under the status line, says how many: "+2". Each monitor has its own badge for the workspace it shows: the project, or the space (comms, research, …) while one is open over it.

- It counts every tiled window of the workspace that waits wholly above or below the screen, and updates a moment after a window opens, closes or moves.
- It takes no input at all: clicks, scrolling and focus go to the window beneath it.
- While the pointer is over it, it fades to almost nothing (15%), so you can read what is beneath it. It comes back when the pointer leaves.
- It hides while a window on the workspace it counts is fullscreen, and when nothing waits.

### Without the layout

With `layout.enable = false`, strata leaves `general.layout` to your Hyprland config. The window keys then focus and move by direction (`Mod+H/J/K/L`, with `Shift` to move), and `Mod+-` and `Mod+=` are not bound. The layout needs Hyprland's Lua config: with the hyprlang format it is off, and turning it on is an error.

## Status line and overlay

The status line is the 3px line along the top of each monitor:

- **Projects**: each open project has its own colour, bright for the one this monitor shows and dim for the rest.
- **Cyan**: unread notifications.
- **Pulsing mauve**: an agent needs you.
- **Grey**: the battery level.
- **Red, at the far right**: a camera or microphone is in use, or the screen is shared. It is dimmed while all that is in use is a microphone you have muted. See [Camera, microphone, screen and location in use](#camera-microphone-screen-and-location-in-use).

**Hover** the line for a moment and a strip of labels slides down: project names, the battery, with the power profile when it is not Balanced and "held at limit" while the charge limit stops charging, what the unread and agent segments mean, and what is in use by whom ("Microphone: Discord"). Click a project's slot or label to switch to it.

**Hold `Super`** (the [overlay key](configuration.md#overlay)) and a shade pulls down on the focused monitor, at once. Super still reaches apps and other binds while held, so a Super chord shows the shade for as long as Super is down; [`overlay.holdDelay`](configuration.md#overlay) makes it wait instead. It has the following. Which sliders and tiles it shows, and their order, can be [chosen](configuration.md#overlay); by default it shows all of them but VPN.

- **The clock and date**, with today's and tomorrow's events under them once you [add a calendar](#calendar).
- **Volume.** Drag or scroll the slider (5% a step) and click the icon to mute. Moving a muted slider unmutes it. With two or more outputs, a chevron at the right end opens a list for choosing the output.
- **Sounds.** The level of the sounds strata plays (notifications, agents, feedback), under the volume: lowering or muting the output quiets them too. Dragging it plays one short sound at the new level once you stop. The bell mutes strata's sounds only: toasts carry on, and it isn't focus mode. Moving a muted slider unmutes it. It's absent with [sounds](configuration.md#sounds) turned off. `Shift` with the volume keys does the same from the keyboard, on the lock screen too: `Shift+VolumeUp` and `Shift+VolumeDown` step it 5% and play the sound at each press, at the new level, as the volume keys do (held, they repeat: about five sounds a second, and one more after you let go), `Shift+Mute` mutes or unmutes it. So does `strata sound level 60` (or `+5`, `-5`) and `strata sound mute [on|off|toggle]`.
- **Mic.** A slider like volume for the default input, shown when there is one. The icon mutes it, the same as the mic-mute key, and with two or more inputs the chevron opens a list for choosing the input. While an app is listening, its name follows the input's in red and the icon is tinted red.
- **Brightness.** A slider like volume, shown only when there is a backlight. It names the display it dims, such as "Built-in display · eDP-1".
- **Wi-Fi.** The round button turns the radio on or off. Click the rest of the tile to list the networks nearby: a saved or open one joins with a click, one with a password opens the palette to ask for it, and "Other network…" takes a hidden one's name there ([Joining a Wi-Fi network](#joining-a-wi-fi-network)). An enterprise (802.1x) network is dimmed: set it up with `nmcli`. On a wired connection the tile shows that instead.
- **Bluetooth.** Shown only when there is an adapter. The button turns the adapter on or off, and the tile lists paired devices to connect or disconnect. Its last row, "Pair a new device…", opens [pairing](#pairing-a-bluetooth-device) in the palette.
- **Keep awake.** The button holds off the [idle chain](#lock-and-idle) until you turn it off. The tile lists 30 minutes, 1, 2 and 4 hours, and counts down the one running. While off, it says what idling does next ("locks after 3 min idle"). When an app is keeping the machine up instead (a copy, a video), the tile is outlined and reads **Held**, naming the app and why ("by Files: copying 3 files"); its list shows each one under **Held by**, with what it stops. The button still turns your own keep awake on; the apps let go when they are done.
- **Timers.** Shown only while a [timer or alarm](#timers-and-alarms) runs: the soonest one counts down ("9:41", or "1 h 42 min"), with its label and when it rings. Click it to list them all; a click on one cancels it.
- **Power mode.** Shown with power-profiles-daemon. The value is the profile in use (Power saver, Balanced, Performance), and the tile is tinted while it is not Balanced. The button turns Power saver on, and off again to the profile you had before. Click the rest of the tile to pick a profile. It says when Performance is slowed ("degraded · lap detected") or an app is holding a profile ("held by Steam"). On battery at 20% (`battery.powerSaver`), strata turns Power saver on by itself and shows a pill ("Power saver on · battery at 20%"); the tile then says "battery low · was balanced". Plugging in, or the charge climbing back 5 points, puts the profile back with another pill ("Balanced · plugged in"). A profile you pick in between is kept until you next plug in or unplug.
- **Charge limit.** Shown when the battery supports a limit (UPower 1.90 or later), such as on a Framework laptop. The battery stops charging at the limit (80% unless you [set another](configuration.md#power)), which is easier on it. The button charges to 100% once, for a trip: the limit comes back on by itself when you next unplug. Pressing it again cancels that, and with the limit off it turns the limit on. The tile's list has the limit, one full charge, and no limit. UPower remembers your choice across reboots.
- **VPN.** Not shown unless you [add it](configuration.md#overlay) (`vpn`), and then only when NetworkManager has a saved VPN or WireGuard connection. The value is the connection that is up, with its kind (OpenVPN, WireGuard) or "+1 more". The button brings up the connection you used last, and takes down every one that is up. Click the rest of the tile to list them all and connect or disconnect one. Only saved connections are listed, and strata never asks for a password: one that needs a password nobody gives fails with "needs a password" in its row. Add and edit connections with `nmcli` or your desktop's network settings.
- **Night light.** A warm tint over every screen, through hyprsunset. The button turns it on or off. With a [schedule](configuration.md#night-light) (times, or sunset and sunrise), it comes on and goes off by itself, and the tile says what happens next ("off at 06:48", "on tomorrow at 16:32"). Turning it against the schedule lasts until the schedule's next change: off at 22:00, it stays off through the night and comes on again at the next sunset. Turning it back ends that at once. Without a schedule the tile shows the warmth ("4000 K") while on. Your choice is kept across restarts and logins. When night light turns on or off, however that happened, a small pill at the bottom of the screen says so for a moment ("Night light on · off at 06:48"); not when strata starts, nor while the overlay is up or the screen is locked. Screenshots and screen shares are not tinted.
- **Location.** Shown when the system has GeoClue ([Location](configuration.md#location)). On, apps that ask where you are get an answer: a Flatpak is asked on the [permission card](#permissions) first, an unsandboxed app is not asked. The button turns it off for every app at once ("apps get no location"), and on again. While an app reads it, the tile says "in use". Your choice is kept across restarts.
- **Spend · week.** What agents have spent since Monday, as an estimate. Once a hosted agent has run, the tile also shows the 5-hour and weekly [usage limits](agents.md#usage-limits) with their reset times. Click it for each project's share. `strata agent spend` breaks it down.
- **Screen and camera in use.** While the screen is shared or a camera is in use, a row under the tiles for each: the app, and what is shared (a project, with its colour, a window, a screen or a region) or which camera.
- **Now playing.** A card under the tiles while a media player (anything speaking MPRIS) is playing or paused: album art, the title and artist, and previous, play/pause and next. A paused player stays until you click its ×, and comes back when it plays again. With several players, dots show how many, and a dot or a sideways scroll switches between them. Click the art or title to bring the player forward.
- **Agents.** One chip per agent. Clicking a chip opens its project, and for a hosted agent, its session.
- **Notifications.** A summary: how many there are, from which apps, and the newest. While [focus mode](#notifications) is on for the focused project, its heading says so and until when ("Focus · until 15:30", "Focus · until turned off"), with "+2" after it if two other projects are in focus mode too. Click it to open the notification centre, or click an app's icon to open the centre at that app.
- **In the background.** The tray's items and the sandboxed apps running with no window, one chip per app, with its status. See [The tray](#the-tray) and [Apps in the background](#apps-in-the-background).

A tile reads `--` when its service is down. strata never scans for new networks or devices or pairs them; use a settings app for that.

Letting go of the overlay key hides the shade, except in two cases:

- **During a drag.** The shade stays until you release the mouse button.
- **With a list open.** The shade *pins*: it stays after the key is released and takes the keyboard. It closes on `Esc`, a click outside it, or a change of workspace or window. While it is pinned, an app's own key chords go to the shade instead.

If your own Hyprland config binds the overlay key with a mouse button (`bindm = SUPER, mouse:272, movewindow`), Hyprland takes those clicks before the shade sees them.

### Calendar

The shade lists today's and tomorrow's events under the clock, from your calendars' secret iCal addresses. Google Calendar has one per calendar, and any other calendar that publishes an https `.ics` feed works the same way (Outlook, iCloud, Nextcloud).

**Adding one.**

1. In Google Calendar on the web, open **Settings**, pick the calendar under **Settings for my calendars**, and go to **Integrate calendar**.
2. Copy **Secret address in iCal format** (not the public address).
3. In the palette, pick **Calendar: set up**, paste the address and click **Add**.

strata reads the calendar once before keeping it, so a wrong address is refused straight away. The calendar's name comes from the feed. Add as many calendars as you like (up to 16): each gets its own colour.

**What it costs you.** The address is a password: anyone who has it can read that calendar, without signing in. strata keeps it in your login keyring and nowhere else: not in Nix, a file, the database or the log, and the dialog never shows it again. If it leaks, open the calendar's settings in Google Calendar, click **Reset** next to the secret address, then remove the calendar in strata and add it again with the new address. A Google Workspace admin can turn secret addresses off.

**What it shows.**

- **Rows.** All-day events first, then each event's start time, its calendar's colour and its title. An event that began yesterday shows when it ends (`→06:00`).
- **Today.** Events that have ended drop off. The one under way is tinted and says how long it has left.
- **Little room.** The agenda only uses the room the tiles leave under the clock, so the shade is no taller with it. When the events don't all fit, the last row says how many more there are ("+3 more today · 4 tomorrow").
- **Not clickable.** Rows do nothing when clicked.
- **The lock screen** shows no events unless you turn it on with [`lock.agenda.enable`](configuration.md#lock-and-idle). Then the next three events show at its top right, across from the clock. Set `lock.agenda.show` to choose how much. `busy` (the default) shows the times and the calendar's name and colour (`18:00–20:00 · busy · Family`) and no all-day events. `titles` shows each event's start time and title, as the shade does. Anyone at the locked machine can read it. If the keyring is locked, strata can't download, so the lock shows the events it read last.

**When it reads them.** Every 15 minutes, straight after you unlock, and when you open the shade if the last read is over 5 minutes old. Events are held in memory only, so their titles never reach the disk. After a restart without a network, the agenda stays empty until the first read.

**When something is wrong**, one line at the bottom of the agenda says so, under the last events strata read:

- `Calendar: keyring locked`: the login keyring is locked (after a fingerprint login, or after a sleep with [`lock.gnomeKeyring.lockOnSleep`](configuration.md#lock-and-idle)). strata never asks for the password itself; unlock the keyring and it reads again.
- `Work: not found (the address may have been reset)`: the address no longer works. Add the new one.
- `updated 2 h ago`: strata couldn't read the calendars for over an hour, offline for example.
- `1 repeating event not shown`: a repeat strata can't work out. It shows on its first date only. strata handles daily, weekly, monthly and yearly repeats, with intervals, end dates and counts, weekdays (`every second Tuesday`, `last Friday`, `last weekday of the month`), and skipped or moved occurrences: what calendar apps write. It doesn't handle hourly repeats, repeats by week number or day of the year, or extra dates added to a repeat.

**Changing or removing them.** **Calendars** in the palette opens the same dialog, with each calendar and when it was last read; **Remove** forgets one and its address. **Calendar: forget all** removes every calendar and every address strata stored.

### The empty desktop

When the workspace a monitor shows has no windows, Home or a project, widgets sit on your wallpaper: a column at each edge of the screen, leaving the middle to the wallpaper. strata draws a background only when you [set a wallpaper](configuration.md#wallpaper); otherwise the one you run yourself stays. A window that opens covers them; when you close the last one they fade in after a moment, so closing one window and opening the next does not flash them. Each empty monitor shows its own. Which widgets, and their order, can be [chosen](configuration.md#desktop); by default all of them:

- **The clock and date.**
- **The weather**: the temperature and conditions now, today's high and low, the next six hours, and when rain (or snow) is coming in the next twelve: "Rain from 14:00", "Raining now". Hours with rain are drawn in the accent. Not there until you [turn it on and set your location](configuration.md#weather), and nothing is fetched until then. When it can't be updated for over two hours, it says how old it is: "as of 07:10 · offline". `strata weather` prints the same in a shell, and `strata weather --refresh` fetches it again first.
- **The agenda**, as in the overlay, with room for more events. Not there until you [add a calendar](#calendar).
- **Agents**, those waiting for you first. Click one to open it. On a project's workspace, only that project's.
- **Issues and pull requests**, on a project's workspace: the open pull requests of the GitHub repository its `origin` points to, each with its checks (passing, failing, running), then its open issues. Click one to open it in the browser. Not there for a project whose `origin` is not on GitHub, or when strata has no GitHub token. GitHub is read when the card shows and every 5 minutes while it stays, sharing the project tab's 5-minute cache.
- **Projects**, on Home: every project, open ones first, in its colour, with its agents, time today and its repository's open issue and pull request counts ("24 issues · 3 PRs"). Click one to open it.
- **System**: the CPU over the last minute and the memory in use.
- **Now playing**, while a player plays or is paused, with the overlay's controls. Dismissing a player in one dismisses it in the other.

Each widget is a glass card, so it reads on any wallpaper. The scratch terminal does not count as a window. Spaces (comms, research, …) and the lock screen cover the widgets, and nothing of theirs runs then: the clock ticks once a minute while they show, and the system card samples only while it is on screen. Widgets that do not fit (a short screen with every widget on) drop out from the end of the list. They take the pointer, never the keyboard.

### Camera, microphone, screen and location in use

The red segment at the far right of the status line lights within a second of an app starting to read a camera or microphone, or to share the screen, and goes out when it stops. With [location](configuration.md#location) set up, it lights too while an app reads where you are. Hover the line to see what and who: `Microphone: Discord`, `Camera, mic: Discord`, `Screen: Firefox · Mic: Discord`. Every app counts, sandboxed or not: strata reads PipeWire's graph, Hyprland's screencast events, and which programs hold `/dev/video*` open, not the portal.

- **A microphone** counts when an app records from it. Noise filters in between (rnnoise, EasyEffects) are looked through, so an always-on filter does not light it. Recording the desktop's sound, and level meters, do not count.
- **Muted.** If you mute the microphone (the mic-mute key, or the Mic tile), the segment dims and the label says "(muted)". A mute inside the app (its own mute button) is invisible to strata.
- **A camera** counts while an app holds it open, through PipeWire or directly.
- **Who.** An app is named from its window: the window of its process or of the nearest parent with one (Discord's audio runs in a child process). A program run in a terminal is named by its binary.
- **strata's own [recording](#screen-recordings)** reads `Recording 0:42`, counting up, and its row in the overlay has **Stop**.
- **The location** reads `Location: Maps`, or `Location in use` when strata cannot tell who. GeoClue only says whether anyone is reading it: a Flatpak is named from the portal's record of its last use, and an unsandboxed app by the name it gives GeoClue, when GeoClue lets strata read it. A name stays until nothing reads the location. Night light and the weather asking GeoClue (`location = "geoclue"`) read `Location: strata` for the moment they ask.

What strata cannot see: a camera opened and closed again within a fraction of a second. A share already running when strata-core starts lights the segment only if PipeWire shows an app reading it.

## Palette

`Mod+Space` opens one search over:

- projects, windows, desktop apps and system actions. A closed project's row says what it still holds ("closed · 4 hidden · 2 agents"), and its hidden windows are listed too: choosing one opens the project;
- apps' desktop actions ("Firefox: New Private Window"), each its own row, a hidden entry's too but not the hidden entry itself; Enter runs it as the app's own row would, in its terminal if the entry says so ([`palette.hideActions`](configuration.md#palette) leaves an app's out);
- running apps' commands ("Backup: Back up now"), once you allow the app ([External commands](external-commands.md));
- keep awake: "Keep awake", "Keep awake for 1 hour", or "Stop keeping awake" while it is on (with the apps holding it up, if any);
- timers and alarms: type `timer 10m tea` or `alarm 7:30` ([below](#timers-and-alarms)), and "Cancel timer: …" for each one running;
- night light: "Turn night light on" or "Turn night light off", saying when the schedule takes over again ("back on tomorrow at 16:32"), while hyprsunset runs;
- power: each power profile you are not on ("Power saver", "Balanced", "Performance"), and the charge limit's actions that apply now: "Charge to 100% once", "Turn off charge limit", "Limit charge to 80%", or "Keep the charge limit" while a full charge is pending. These need strata-core;
- agent sessions: "Go to …" for every agent, its state beside it, those waiting for you first. A hosted agent opens its project and its tab in the agent window; an agent in a terminal opens its project;
- agent actions: "New agent in …", "Project intake in …", "Open design for …" and "Hand off … to a terminal";
- project actions: "Rename …" (type the new name, `Enter`), "Close …" for an open project (at once: closing only hides), and "Forget …" for a closed project with no windows left (a second `Enter`, the row saying what it deletes), as [`strata project rename`, `close` and `forget`](#projects) do;
- "Clipboard history" (the same as `Mod+V`; `Esc` comes back to the search) and "Clear clipboard history";
- "Search conversations…": find a session by what was said in it ([below](#searching-conversations));
- "App shortcuts…": the keys apps were allowed ([App shortcuts](#app-shortcuts));
- "Permissions…": what apps were allowed or refused through the portals ([Permissions](#permissions));
- "Join Wi-Fi network…", while Wi-Fi is on ([below](#joining-a-wi-fi-network));
- "Pair a Bluetooth device…", while Bluetooth is on ([below](#pairing-a-bluetooth-device));
- the overlay's toggles, each named for what it will do: "Turn focus mode on for …" (the focused project; while off, also "… for 1 hour" and "… for…", see [focus mode](#notifications)), "Turn Wi-Fi off", "Turn Bluetooth on", "Mute output", "Unmute mic". Also one per saved NetworkManager VPN or WireGuard connection, "Connect VPN work" or "Disconnect VPN home-wg" (search "vpn" or the connection's name). Choosing one closes the palette; a connection that fails to come up says why in its hint next time (and in the shade). They are as in the [VPN tile](#status-line-and-overlay)'s list, whether or not the shade shows that tile. A toggle is absent while there is nothing to switch (no adapter, no device), while it is already switching (a VPN connecting or disconnecting), and, for Bluetooth, while rfkill blocks it. All but focus mode and the VPNs work with strata-core down.

With [two monitors](#two-monitors), a project on the other monitor reads "on DP-2" (its monitor's name): choosing it focuses it there. `Shift+Enter` on a project brings it to the monitor you are on instead. "Move project to other monitor" and "Move window to other monitor" do what `Mod+O` and `Mod+Shift+O` do.

Results are ranked by fuzzy match and by what you pick often and recently. Type an absolute path (`/…` or `~/…`) to open it as a project. Reboot, power off and log out ask for a second `Enter`, and first ask your apps: if one wants to finish (a download running), the row says so, "Chromium asked to finish first: 2 downloads", and a second `Enter` goes ahead anyway. Anything else holding off a shutdown through logind (a script under `systemd-inhibit`) is listed the same way, and going ahead past it asks logind to ignore inhibitors, which polkit may refuse. Lock runs at once, and so does suspend unless something is holding it off, when it asks the same way. `↓` `↑` or `Ctrl+N` `Ctrl+P` move through the results. `Ctrl+U` clears the input, also while typing an agent's prompt or name, a project's new name or a design's path. `Esc` or a click outside closes the palette.

### Joining a Wi-Fi network

"Join Wi-Fi network…" (or a network not saved yet in the overlay's Wi-Fi list) lists the networks nearby, scanning while it is open: the one in use, the saved ones, then the rest, each by signal, and "Other network…" last. Type to filter. `Enter` joins the one selected.

- **A saved or open network** joins at once, and the palette closes.
- **A network with a password**: the input becomes a password field, masked. Type it and press `Enter`; `Tab` shows what you typed (not while the screen is shared). A wrong password asks again, saying so. Once connected, the network is saved and the palette closes; a join that fails or is cancelled saves nothing, and its row says why.
- **A hidden network**: choose "Other network…", type its name exactly, and press `Enter`; the password follows.
- **An enterprise network** (802.1x: eduroam, a workplace's) is not set up here: its row says to use `nmcli`. Once set up, its password is asked for here like any other.

Any password NetworkManager needs is asked for the same way, also when the palette is closed: a saved network whose password changed, a VPN set to ask every time (a VPN with several fields, a user and a code, takes one per `Enter`, `Shift+Tab` going back), an 802.1x login. `Esc` cancels. Locking the screen drops what was typed; the prompt comes back after you unlock.

A network joined here is yours alone: other users of the machine don't see it. NetworkManager keeps its password, so it reconnects by itself. There is no key for it by default: bind `palette wifi` over Quickshell IPC in `programs.strata.binds`. Turning it off is in [configuration](configuration.md#network-secrets).

### Pairing a Bluetooth device

"Pair a Bluetooth device…" (or "Pair a new device…" at the end of the overlay's Bluetooth list) scans for devices nearby while it is open and lists the ones not paired yet, named ones first. Put the device in pairing mode and it appears; type to filter. `Enter` pairs the one selected.

- **A code to compare** (phones, most headsets with a screen): a card shows six digits and asks whether they match the ones on the device. `Enter` or Pair says yes.
- **A code to type on the device** (keyboards): the card shows it, and the digits you have typed light up as you go. Press `Enter` on the keyboard itself to finish.
- **A PIN** (car kits, older headsets, often 0000 or 1234) or a code the device shows: type it on the card and press `Enter`.

On the card, `Enter` counts only half a second after it appears, `Tab` moves between the field, Pair and Cancel, and `Esc` cancels. Once paired, the device is trusted (it reconnects by itself) and connected, and the palette closes; it is in the tile's list from then on. A pairing that fails says why on its row ("Rejected by the device", "Couldn't reach the device. Is it in pairing mode?"); `Enter` tries again. In the palette, `Esc` cancels a pairing in progress, then goes back to the search. Locking the screen ends the scan and any pairing.

strata answers only pairings started here: a device that tries to pair with this machine on its own is refused. There is no key for it by default: bind `palette bluetooth` over Quickshell IPC in `programs.strata.binds`, as for [conversations](#searching-conversations). Turning pairing off, and the other agents it can't run beside, is in [configuration](configuration.md#bluetooth-pairing).

### Searching conversations

"Search conversations…" finds a session by something said in it: type a few words and the list shows the hosted sessions whose title, brief, prompts or replies contain any of them, best match first. Parked ideas are found the same way, by their title, brief or the intake conversation they were parked from. With nothing typed, the list shows the most recently active ones. Under the list is an excerpt of the selected one, with the words you typed highlighted. Tool calls and their output are not searched.

- **Where.** The search starts in the focused project; the chip says which. `Tab` switches to all projects and back. Opened from Home, it searches every project.
- **Enter.** On a session that's open, it goes to its tab. On a closed session it [reopens it](agents.md#reopening-a-closed-session). On a parked idea it resumes it in the project's intake tab, parking the conversation in progress there first. A discarded session still shows, as "gone", but there is nothing to open.
- **`Esc`** goes back to the search.

A session's text is indexed at the end of every turn and when you close it, so what was just said is found. Sessions from before strata kept this are indexed when strata-core starts. For each session strata keeps the first 64 KiB of the conversation and the newest 192 KiB; a longer one loses its middle. All sessions together are kept under 32 MiB: past that, the sessions active longest ago drop out, though their title and brief are still found.

There is no key for it by default. To add one, bind `palette conversations` over Quickshell IPC (as the `clipboard` bind runs `palette clipboard`) in `programs.strata.binds`. A second press closes it.

### Timers and alarms

Type in the palette:

- `timer 10m tea`: a timer, with an optional label. A duration is minutes alone (`45`) or numbers with `h`, `m` and `s` (`1h30m`, `90s`), a week at most.
- `alarm 7:30 wake up`: an alarm, the next time the clock reads that (today, or tomorrow if it has passed). `07:30`, `19:30`, `7:30pm`, `7 pm` and `7am` all work.

The first row says what `Enter` does ("Start a 10 min timer: tea · rings at 14:32"). strata-core keeps them, so they ring with the shell down, after a restart and after a reboot. While one runs, the overlay's [Timers tile](#status-line-and-overlay) counts down, and typing `timer` or `alarm` lists "Cancel timer: …" for each.

When one rings you get a critical notification: a toast that stays until you dismiss it, and the alarm sound, through [focus mode](#notifications) as any critical notification. **Snooze 5 min** sets it again. While the screen is locked the sound plays and the notification waits for you, unread; while the screen is shared it goes to the history. A timer that came due while the machine slept rings when it wakes, and one due while strata-core was not running rings when it starts, each saying how late ("Late by 12 min: the machine was asleep"). An alarm does not wake a sleeping machine.

## Notifications

strata is the notification server itself. Toasts appear top-right over the focused window, at most three at a time.

- **Normal** toasts last a few seconds. Afterwards the notification stays unread in the history and lights the cyan segment.
- **Critical** toasts stay until dismissed, and have a red border.
- **Agent** toasts have a mauve border and a robot mark, and come from their project ("strata agents", or "Agents" with no project). The notification centre groups them under the project's name. A hosted agent's permission request has **Allow** and **Deny**, see [agents.md](agents.md#toasts).
- **Hovering** a toast pauses its timeout.

**The notification centre** (`Mod+N`) is a drawer down the right edge holding every notification not yet dismissed. It shows the newest first, grouped by app (agents' notifications by project), with critical ones first. Click a notification to open it, use its buttons, or reply inline.

| Key | Does |
|---|---|
| `↑` `↓` or `j` `k` | Move |
| `Enter` | Open (or show a group's older notifications) |
| `r` | Reply |
| `x` or `Delete` | Dismiss |
| `m` | Change the app's rule: normal, silent, no toasts, muted, normal again |
| `c` / `C` | Clear this app / clear everything (press twice) |
| `Esc` or `Mod+N` | Close |

While the drawer is open, new notifications appear in it instead of as toasts. Whatever it showed is marked read when it closes.

**Focus mode** (`Mod+F`, or the chip in the drawer's header) is per project. Normal notifications go straight to the history. Critical ones, and the project's own agents, still interrupt. It stays on until you turn it off, or for a while: `strata notifications focus --for 1h`, or the palette's "Turn focus mode on for … for 1 hour" and "… for…", which lists durations (type one, such as `45m`, to get exactly that). A timed focus turns itself off when the time is up, also after a suspend or a restart of strata-core; the drawer's chip counts down ("Focus · 42 min"). Turning focus on or off, however you do it, shows a small pill at the bottom of the screen for a moment ("Focus on · until 15:30", "Focus off"), naming the project if it is not the focused one. Not when you use the drawer's chip, whose state is already in front of you, nor while the overlay is up or the screen is locked.

**App rules** quiet one app for good, whatever focus mode says. Critical notifications follow them too. They apply to apps' notifications only, not to agents or strata's own (battery warnings):

- **Muted**: its notifications go only to the history, already read. No toast, and the status line does not light for them.
- **No toasts**: they go to the history unread, and light the status line, but never toast, and the summary toast on unlocking does not count them.
- **Silent**: they toast as usual, but strata plays no [sound](#sounds) for them, even if the app asks for one.

Press `m` on one of the app's notifications in the drawer to step through the rules; the group's header shows the rule as a chip, and clicking it does the same. `strata notifications rule <app> --mute | --no-toasts | --silent | --clear` sets one from a shell, and `strata notifications rule` lists them. Apps are named as the drawer shows them, in any case. Rules can also be [set in Nix](configuration.md#notifications), and those cannot be changed from the drawer or the CLI. A rule applies to notifications that arrive after it is set.

**While you share your screen** (any screencast, a whole monitor or one window), no toast appears, not even a critical or agent one, and a toast already up goes away. Notifications still reach the centre unread and light the status line as usual. Toasts come back when the last share stops. If they stay away after a share ended (the app sharing crashed and Hyprland never said it stopped), `strata notifications end-sharing` brings them back. A share already running when strata-core starts is not noticed.

**Battery warnings** come from strata itself, on battery only: one notification at 20% and a critical one at 10%, which stays until you dismiss it or plug in. Each warns at most once per discharge. strata can also suspend or hibernate a minute after the critical warning if you are still on battery (off by default). The thresholds and the action are [options](configuration.md#lock-and-idle).

**Plugging in and unplugging** show the same small pill as the volume keys, for two seconds: "Charging 64%" (or, with the [charge limit](#status-line-and-overlay) on, "Plugged in · held at 80%" at the limit and "Plugged in · not charging 97%" above it), "On battery 64%", and once per plug-in "Charged 100%" or "Charged to 80%" when charging stops at the limit. Not while the overlay is up or the screen is locked. Low and critical warnings stay notifications.

```sh
strata notifications list [--limit 20]
strata notifications clear [--app <name>]
strata notifications focus [<project>] [--on | --off | --for 1h]
strata notifications rule [<app> --mute | --no-toasts | --silent | --clear]
strata notifications end-sharing
```

### Firmware updates

When fwupd has a firmware update ("Framework System Firmware 0.0.3.8"), strata sends one low-urgency notification for it. It goes straight to the notification centre, already read, and never toasts. strata looks after fwupd's own metadata refresh (`fwupd-refresh.timer`), two minutes after login, and once a day. Each release is announced once, also across restarts. A newer release for the same device replaces a notice you have not dealt with yet. The notice names the version installed and any security issues the release fixes.

**Update** (or clicking the notice) opens your terminal running `fwupdmgr update`, then your shell, so what it said stays on screen. fwupdmgr asks which device to update and whether to reboot. If fwupd wants a password (not for a signed release from the LVFS), strata's [authentication prompt](#authentication-required) asks. fwupd refuses some updates on battery or below a charge level, and says so in the terminal. strata checks nothing itself. To be told only about security fixes, see the [options](configuration.md#firmware-updates).

### Removable drives

Plugging in a USB stick, a disk or a card sends a notification: "Samsung PSSD T7 · 1 TB", with what is on it ("exFAT · “T7”") and **Mount**. Nothing is mounted until you press it. Mount (or clicking the notification) mounts every filesystem on the drive under `/run/media/$USER/`, and the notification becomes "Samsung PSSD T7 mounted", with **Open in terminal** and **Eject**. polkit lets you mount without a password. If your system asks for one, strata's [authentication prompt](#authentication-required) asks. Drives already plugged in when you log in send nothing, but they are listed.

- **Open in terminal** opens your terminal at the mount point. strata has no file manager.
- **Eject** unmounts everything on the drive, then powers it off when it can: "Samsung PSSD T7 is safe to remove". If a file on it is still open, it says "Samsung PSSD T7 is in use", with Eject to try again once you have closed it.
- **An encrypted drive** (LUKS) says **Unlock** instead. The palette asks for its passphrase in a masked field, as for a [Wi-Fi password](#joining-a-wi-fi-network): `Tab` shows what you typed (not while the screen is shared), `Esc` cancels, and a wrong one asks again. Once unlocked, it is mounted. One with nothing strata can mount inside (LVM, say) just says it is unlocked. Eject locks it again. strata never keeps or logs the passphrase.
- **Pulled out while mounted**: "Samsung PSSD T7 was removed without ejecting". Files being written to it may be lost.

The palette lists each drive: "Mount <drive>", "Unlock <drive>…", "Eject <drive>" and "Open <drive> in terminal" (type "usb", "drive" or "eject"). The shade has a **Drives** box while one is plugged in: a chip per drive with its free space, dimmed while not mounted. Clicking a chip opens a terminal at it, mounts it or unlocks it, and the ⏏ that shows on hover ejects it. Phones (MTP) are not listed. Turning it off is in [configuration](configuration.md#removable-drives).

### Sounds

A notification that toasts plays a sound from your freedesktop sound themes: `message-new-instant` for normal ones, `message-attention` for an agent that needs you (`message` in themes without it), `dialog-warning` for critical ones. The themes are Ocean, then Yaru for what Ocean lacks, then sound-theme-freedesktop; the module brings all three. Other apps that play theme sounds (GTK 3 and KDE apps) follow the same order. The [options](configuration.md#sounds) choose the [themes](configuration.md#the-sound-theme) and the sounds.

Sounds follow the toasts. No toast means no sound: focus mode, an app's rule, low urgency, while sharing your screen, and an update to a notification whose toast is still up (a download's progress) are all silent. The lock screen is the exception: a notification that would have toasted still makes its sound there, since the sound says only that something arrived. With the lid shut and no external display, nothing plays.

Many chat apps play their own sounds, and strata can't tell when they do. So strata stays quiet for the ones it knows (Discord and its clients, Slack, Signal, Telegram, Element, Teams for Linux) and plays for everything else. The order:

1. An app that asks for silence gets silence. fdo apps ask with `suppress-sound`, portal apps with `sound` set to `silent`.
2. An app you set to **silent** makes no sound.
3. An app that names a sound gets it: `sound-name` from the theme, or `sound-file` (a local file of at most 1 MiB). A portal app can also hand over a sound file.
4. A portal app that asks for the `default` sound gets one, even if it's on the built-in list.
5. Apps on the built-in list make no sound.
6. Everything else plays the sound for its urgency. A transient notification (an on-screen display, say) plays none unless it's critical.

KDE apps play their notifications' sounds themselves, so strata turns those off ([`disableKdeSounds`](configuration.md#sounds)) and plays its own for them as for any app. A KDE event that only makes a sound, with no notification, is then silent. To keep KDE's sounds, turn the option off and add the KDE apps you use to `selfSounding`.

If an app you use doubles up (Discord in a browser tab, say), set it to silent with `m` or `strata notifications rule`. If the app's own sound is off and you want strata's, take it off the built-in list ([`selfSounding`](configuration.md#sounds)).

The overlay's **Sounds** slider and `Shift` with the volume keys set how loud strata's sounds are, and mute them, while running; strata keeps the setting across restarts and starts from [`sound.volume`](configuration.md#sounds) until you first change it. It covers only the sounds strata plays. An app on the built-in list plays its own, at its own level: for it to follow the slider, turn the app's own sounds off and take it off the list.

The volume keys sound too, so you hear the level you set ([`sound.events.volume`](configuration.md#sounds) turns it off). A press plays one short sound at the new volume, on the default output. A held key plays about five a second, and one more after you let go, at the level it stopped at. The mute key is heard when it unmutes; the mic-mute and brightness keys make no sound. It is one of strata's sounds, so the Sounds slider and its mute, the lock screen and a screencast apply as for the others. The overlay's volume slider plays the same sound once, when you stop dragging it. Other mixers stay silent.

Bursts play once: one sound at a time, at most one every 1.5 seconds. A critical sound cuts in, but critical ones too play at most once every 1.5 seconds. Sounds play through PipeWire as a notification stream, so the volume mixer shows them, and they need PipeWire running.

The battery warnings have sounds of their own, `battery-low` and `battery-caution`. A theme without them plays the normal or critical sound instead.

**Feedback** sounds answer something you just did: `screen-capture` when a screenshot is taken, and `power-plug` and `power-unplug` when you plug in or unplug (but not when strata starts, or for a cable changed while the machine slept). Focus mode doesn't silence them, since you caused them. The lock, sharing your screen, the lid and the [options](configuration.md#sounds) do, as for notifications. Feedback never interrupts a notification's sound; it's dropped instead of waiting. It keeps a gap of its own, so two screenshots in a row both sound, and it doesn't hold off a notification's sound that follows. Each one can be switched off or given another theme sound under `sound.events`.

**Agent turns** have sounds of their own, with no notification: `complete` when a hosted agent's turn finishes and `dialog-error` when it fails (an error, or the agent exited mid-turn). Only for a turn that ran at least 30 seconds ([`longTurn`](configuration.md#sounds)), and only while you're elsewhere: not in that project's agent window. Behind the lock you're always elsewhere. In focus mode only the focused project's agents sound. A turn you interrupted, one that ends in a question or a permission (that request toasts, with the agent sound), and one a usage limit ended (that toasts) play none. Agents in terminals don't have these sounds.

## Clipboard history

`Mod+V` opens the palette on what you have copied since the screen was last unlocked, newest first: text, images and copied files. Type to search them (the first 4 KiB of a text is searched). Under the list, a preview of the selected clip: up to eight lines of text, fading out with "▾ 23 more lines" when there is more, the image itself, or the files with their folders. Copying something that is already there moves it to the top.

`Enter` puts the clip back on the clipboard and closes. `Shift+Delete` forgets the selected clip; if it is still on the clipboard, the clipboard is emptied too. "Clear clipboard history" in the palette forgets them all and empties the clipboard. `Esc` closes, or comes back to the search when you came from the palette.

### What is never kept

- **Anything on disk.** The history is in memory, and images are on tmpfs under `$XDG_RUNTIME_DIR`. A restart of strata-core or logging out loses it.
- **Anything across a lock.** Locking the screen drops the whole history, and nothing is kept while the screen is locked.
- **Copies a password manager marks as secret** (`x-kde-passwordManagerHint`): KeePassXC, Firefox's own password manager, `wl-copy --sensitive`, and others that set it.
- **Copies from password-manager browser extensions** in Chromium-based browsers: LastPass, Bitwarden and 1Password by default ([`clipboard.excludeSources`](configuration.md#clipboard-history)).
- **Copies made while a password manager's window is focused**: KeePassXC, 1Password and Bitwarden by default ([`clipboard.excludeClasses`](configuration.md#clipboard-history)).
- **Copies strata cannot check**: when a copy's source cannot be read, or Hyprland cannot say which window was focused, it is not kept.
- **Clips over a size cap** (256 KiB of text, a 16 MiB image), skipped whole rather than cut short. The oldest clips fall off past 100, or past 64 MiB in all.
- **The contents of copied files**: only their paths. Files go back the way they were copied, so they paste into the kind of file manager they came from.
- **Rich text formatting**: a copy from a web page or document comes back as plain text.

A secret strata cannot recognise is kept like any other copy: a password manager on none of the lists, a password manager's extension in Firefox, or a password copied out of a text file. `Shift+Delete` forgets it, and the next lock drops it. To find a browser extension's source, copy from it and run `wl-paste --type chromium/x-source-url`.

## Screenshots

`Mod+Shift+R` picks an area with the pointer (the screen holds still while you pick; click a window to take just that window, `Esc` to cancel). `Mod+Shift+P` takes the focused monitor and `Mod+Shift+W` the focused window.

The shot is not put on the clipboard. It goes to a temporary file under `$XDG_RUNTIME_DIR`, and a toast offers what to do with it:

- **Send to agent** opens the current project's [agent window](agents.md#agent-window) with the image attached in the reply box, on the tab it shows (a new session if that tab cannot take a prompt). Only offered when the shot was taken in a project. An image over 3.75 MiB (a whole 4K or 5K screen can be) waits on its chip with **Scale down** and **Send as path**, as a dropped one does. If it cannot be attached at all, a toast says why, still offering Save and Copy. The temporary file stays until you log out, in case the chip is removed before you send.
- **Send to…** picks the agent, and shows even when no project is focused. The toast closes and the [palette](#palette) opens as a picker: the shot's thumbnail, then the agents strata runs, grouped by project. The focused project comes first, then the active one, then the rest that are open or have agents. Each project has an **Agent window** row (its window, on the tab it shows, as Send to agent does) and a row per agent, those waiting for you first. The session the focused project's agent window shows is selected (marked "shown"); with that window closed, the project's Agent window row is. Type to filter by agent or project name, `↑`/`↓` to choose, and `Enter` to open that agent's window with the image in its reply box. `Esc` (or a click outside) cancels and the toast comes back. Agents in a terminal are not listed: their reply box is not strata's.
- **Apps' share targets** are listed in the same picker, under strata's rows: a heading per app you allowed, and its targets that take the shot ("Chat: Note to self", "Uploader: Upload and copy link"). `Enter` hands the app the file. One that ends in "…" opens the app's own list in the palette (which chat, which board). If the app says it could not take it, does not answer, or closes, the toast comes back saying so. The target you used last gets its own button on the next toast, **Send to <App>**, in place of Send to agent. An app's targets show once you allow it on a card; see [External share targets](external-share.md).
- **Save** moves it to `~/Pictures/Screenshots` (the [`screenshots.dir`](configuration.md#general) option; made if missing) as `Screenshot 2026-12-22 14.02.33.png`. An existing file is never overwritten: a taken name gets ` (2)`. A second toast says where it went, with **Open** and **Show in folder**.
- **Copy** puts it on the clipboard and deletes the temporary file, so nothing stays on disk. The [clipboard history](#clipboard-history) keeps a copy in memory until the next lock.

The toast shows even in [focus mode](#notifications). Its buttons show when you hover it. A toast you ignore or dismiss leaves the file until you log out, and while the toast is in the [notification centre](#notifications) its buttons still work there. If something fails (Save cannot write, Copy finds no clipboard, the agent you picked has gone), a toast says why and offers the file again.

`strata screenshot region | screen | window` does the same from a script.

## Screen recordings

**Record the screen…** in the [palette](#palette) records a screen, a window, a project or a region. It asks first what sound to record: **No sound**, **Microphone** (your default input), **System sound** (what plays through your default output), or **Microphone and system sound**, mixed into one track. The one marked "default" is selected ([`recordings.audio`](configuration.md#general), no sound unless you set it). A muted mic records silence, so unmuting during the recording is heard; while the mic is recorded, the capture segment shows strata reading it. Then the [share picker](#sharing-the-screen) asks what, headed RECORD: screens, each project's workspace, the windows under their projects, and **A region…**, drawn with the pointer once the palette has closed. `Esc` cancels, and nothing is recorded. There is no "don't ask again": each recording asks. A window recording follows the window, wherever it goes.

While it records, the red [capture segment](#camera-microphone-screen-and-location-in-use) says **Recording** and counts up in the peek ("Recording 0:42"), and the overlay's row for it has **Stop**. Toasts wait in the notification centre meanwhile, as they do while you share your screen, so none end up in the video.

**Stop recording** in the palette (or Stop in the overlay) ends it. A toast then offers it as a [screenshot](#screenshots) is offered, without the preview:

- **Send to agent** and **Send to…** attach it as a file. An agent cannot watch a video: it gets the file's path, and can pull frames out of it (with ffmpeg) if it needs to.
- **Save** moves it to `~/Videos/Recordings` (the [`recordings.dir`](configuration.md#general) option) as `Recording 2026-12-26 14.02.11.mp4`, never overwriting a file.
- **Copy** puts the file itself on the clipboard: paste it into a file manager or a chat to attach it. The temporary file stays until you log out, since the clipboard only names it.

A recording stops by itself after 30 minutes ([`recordings.maxMinutes`](configuration.md#general)), or when `$XDG_RUNTIME_DIR`, which lives in memory, has less than 256 MiB left; the toast says why. It records with gpu-screen-recorder, on the GPU where it can (VA-API or NVENC) and on the CPU otherwise.

Recording needs strata's share picker (`sharePicker.enable`, on by default): without it, the palette does not offer it. Nothing starts when `$XDG_RUNTIME_DIR` is already nearly full; a toast says so. Save the recordings waiting in toasts (Save moves them out), or log out.

`strata record` starts a recording or stops the one running (`strata record start | stop` do one each), for a bind of your own: there is no default key. It does not ask for the sound: it records `recordings.audio`, or what `--audio none | mic | system | both` says.

### The keys you press

A recording can show which shortcuts made what it shows. The picker's footer has a **Keys** chip (`Tab`, `Ctrl+S`, or click it): on, each of strata's key bindings you press shows for two seconds in the bottom-left corner of what is recorded (in a region's own corner), as keycaps and the binding's name, "Alt + Shift + H  Move column left". Pressing the same one again counts up (×3) instead of adding a row, and at most three show, the older ones dimmed. It starts on for a recording ([`recordings.showKeys`](configuration.md#general)).

Only bindings with Super, Alt or Ctrl show, from `programs.strata.binds`: never plain typing, nor the volume and media keys, and nothing on the lock screen. A shortcut inside an app (`Ctrl+C` in a terminal) is not one of strata's, so it does not show. Nor does a binding written straight into Hyprland's config, or any with the hyprlang config format. A window recording never shows them: a window's capture has nothing over the window in it.

An app's share (a call) has the same chip, off unless [`sharePicker.showKeys`](configuration.md#sharing-the-screen) is set. A share the app was let do again without asking skips the picker, so it never shows them.

**When an app takes a screenshot** through the portal (a screenshot button in Firefox, Flatpak apps, `Print` in a GNOME app), strata takes it the same way: an area picked with the pointer when the app asks you to choose (click a window for just that window, `Esc` to cancel, and the app is told you cancelled), or the focused monitor or window when it asks for one. The image goes to the app, not to a toast. Like any other shot, its file stays under `$XDG_RUNTIME_DIR` until you log out. An app that picks a colour still gets hyprpicker.

## Sharing the screen

When an app asks to share your screen (a call in Chromium, OBS), the [palette](#palette) opens as the picker, marked **SHARE**, instead of xdg-desktop-portal-hyprland's own dialog:

- **Screens**: a whole monitor.
- **Projects**: a project's whole workspace. The share follows you from window to window inside the project. Only listed when Hyprland can share a workspace, and never for Home, which spans every numbered workspace.
- **Windows**, under their project in its colour, the project you used last first; windows in no project are under **Other**. The app asking is marked "asking", and the window you used before it is selected.
- **A region…**: the palette closes and you draw the area; `Esc` cancels the share.

Type to filter (a project's name keeps all its windows), `Enter` to share, `Esc` or a click outside to cancel. The footer's **Let *app* share this again without asking** (`Tab`, or click it) gives the app a restore token: its next share of the same thing starts without asking. The app is named from the window focused when it asked, a guess; when there is none, it says "this app". To have it start on, set [`sharePicker.rememberByDefault`](configuration.md#sharing-the-screen). To take it back, revoke the share in ["Permissions…"](#permissions).

If strata is not running, the share is cancelled and a Hyprland notification says why. [Toasts are held](#notifications) while the share runs.

## Opening a file with…

When an app opens a file or link that no app is set to open (a PDF from the file manager, a `zoommtg://` link from the browser), the [palette](#palette) asks which app should, marked **OPEN WITH**: "Open report.pdf with…". The apps that say they handle it come first, the one you chose last time at the top and selected; every other app follows, the ones you use most first. Type to search them all, `Enter` to open the file with the selected app, `Esc` or a click outside to open nothing.

**Always use this for every *PDF document*** (`Tab`, or click it) makes the app the default: the app that asked opens that kind of file with it from then on without asking, and other apps get it selected. strata keeps defaults in `~/.config/strata-mimeapps.list`, which comes before `mimeapps.list` and is strata's own, so it works when Home Manager manages `mimeapps.list`. To be asked again, remove the type's line there and the portal's own record of the choice, which it keeps per app: `flatpak permission-remove desktop-used-apps application/pdf`.

## Choosing a file

When an app asks for a file to open or a place to save one (an upload or a download in Chromium, an Electron app's Open or Save), the [palette](#palette) is the dialog, marked **FILES**, **SAVE** or **FOLDER**, with the app and its title above: "Chromium · Upload file".

- **It starts where you work.** Opening, it starts in the focused project, or in the worktree of the session its agent window shows. With nothing typed, the project's recent files come first: up to five you chose here before, then up to three changed in the last day (a screenshot an agent just made). Saving, it starts where the app suggests (`~/Downloads` for a download).
- **Type to search the folder, or type a path.** `src/por` lists `src/` and searches it for "por"; `/` and `~/` start from the root and home, and `../` goes up. A folder typed with its `/` (`assets/`, `src/lib/`) is gone into and the line empties, as `Enter` on its row does; after something that is not a folder, the text stays. From two letters, matches from the whole project (its git files) follow under "in *project*".
- **`Enter`** goes into a folder or chooses a file. **`Backspace`** on an empty line goes up a folder, past the top of a project or Home as far as `/`, and from `/` to **Places** (also `Ctrl+G`): every project with its agents' worktrees and the folders apps added to it ("strata · build", with the app's name beside it), Home, Downloads, the app's folder and `/`. A path typed in Places (`/etc/`, `~/x/`) is read as a path. `Esc` goes back from Places.
- **`Tab`** ticks files (or folders) when the app takes several; `Enter` then chooses the ticked ones. Choosing a folder, `Shift+Enter` chooses the selected one, and the first row chooses the folder you are in.
- **Saving**, the line holds the name, its extension kept as you type. `Enter` on a folder goes in with the name, and `Shift+Enter` saves in it; a name that already exists (hidden or not) asks for a second `Enter` to replace it. Saving several files lists them, and which ones would be replaced.
- **The app's filters and options** are under the line: `Ctrl+F` changes the filter (files it does not take are hidden), `Alt+1`…`Alt+9` flip the app's options. `Ctrl+H` shows hidden files. In a folder of images, the selected one is previewed under the list.
- `Esc` or a click outside cancels: the app gets no file.

## System monitor

`Mod+M` opens a popup on the focused monitor showing how the machine is doing; `Esc` or `Mod+M` again closes it.

- **CPU**: the total with its last minute, the load average, the frequency and package temperature when the machine reports them, and a cell per core, filled from the bottom as far as it is busy.
- **Memory**: used, cached and free, and swap.
- **Network**: each interface that is up (not `lo`), busiest first, with its download and upload rates and their last minute.
- **Processes**: name and arguments, PID, user, CPU and memory (resident). CPU is a share of the whole machine, so the list adds up to the total. The order holds still: the sort goes by CPU smoothed over a few seconds, in steps of 1 % (memory in steps of 10 %), and processes in the same step keep their places, so at idle nothing moves. Other users' processes are listed, dimmed. strata's own processes are tagged "strata", and Hyprland and your `systemd --user` "session".

| Key | Does |
|---|---|
| `↑` `↓` / `j` `k` | Move (`PgUp` `PgDn` `Home` `End` too) |
| `/` | Filter by name, arguments, PID or user; `Enter` or `Esc` leaves the filter, keeping it |
| `Tab` | Sort by CPU or by memory |
| `Del` | Terminate the selected process (SIGTERM) |
| `Shift+Del` | Force kill it (SIGKILL) |
| `Esc` | Cancel a confirmation, clear the filter, close |
| `1` / `2` | The Live or the About view (`Ctrl+Tab` cycles them; the tabs in the header click too) |

Every kill asks first: `Enter` sends it, `Esc` cancels. A tagged process says what killing it takes down ("This ends your session.") and takes `Shift+Enter` instead. strata never signals another user's process or PID 1, and never asks for more privilege. It checks that the PID still names the process you chose before sending, so a PID the kernel has reused is never hit. The result shows in place: sent, already exited, or not permitted. If a process is still running 3 s after SIGTERM, it says so, and `Shift+Del` force kills it.

The popup reads nothing while it is closed. Opening it starts sampling (`/proc` and `/sys`, in strata-core) once a second, so the charts start empty each time.

**About** (`2`) shows what the machine is, beside strata's mark and the palette's accents: OS, kernel, strata's version and commit, Hyprland's version, your shell, terminal, the UI's fonts and the locale; the machine's model, CPU (cores, threads, top clock), GPUs, memory and swap, and the battery's wear (health against its design capacity, cycles); each display's mode and scale; and each disk's use. A fact the machine does not report is left out. It is read once, the first time you open About after opening the popup, and the live view keeps sampling meanwhile, so going back to it with `1` has no gap. GPU names come from hwdata's `pci.ids`, which the home-manager module points strata-core at; without it a GPU is named by its maker and driver.

## Projects

A project is a git repository with its own Hyprland workspace, named after its directory.

```sh
strata project open [<dir or name>]   # create or switch to it (default: the current directory)
strata project list
strata project close [<project>]      # hide its windows (default: the focused project)
strata project previous               # back to the project this monitor showed before
strata project move [<project>] [--monitor DP-2]  # to another monitor (default: the next one)
strata project mode <project> [<mode>]  # default permission mode for new agents, see agents.md
strata project model <project> [<model>]  # default model for new agents, see agents.md
strata project first-open <project> [agents|terminal|app:<id>|nothing|default]...
strata project approve <project> [--pr on|off|default] [--review on|off|default]  # what approving a design asks for, see agents.md
strata project rename <project> <name>    # a new name; the workspace stays
strata project forget <project>           # drop a project whose repository moved or is gone
strata project time [--since 2026-12-01]  # focused time per project and day (default: this week)
```

- **Opening an empty project** (no saved terminals, no windows) shows its agent window, not a terminal. To change that for one project, use the palette's "*project* opens with…": Enter picks a row (Default, Agent window, Terminal, Nothing, or an app), Tab ticks several to open together, and Ctrl+H lists hidden apps too. `strata project first-open <project> terminal app:obsidian` does the same from a shell (`default` goes back to the configured one; without a value it shows the current one). `programs.strata.projects.firstOpen` sets it for every project, and takes custom commands as well ([configuration.md](configuration.md#projects)). Home opens with nothing.
- **Closing** a project (`strata project close`, or "Close …" in the palette) hides its windows on a special workspace instead of closing them. Nothing is stopped: apps, terminals and what runs in them, the agent window and the agents themselves keep going, and an agent that needs you still lights the status line. The project leaves the status line and gives up its colour. Opening it again brings everything back at once. To reach one thing in it, choose a hidden window in the palette, or an agent there or in the overlay: that opens the project.
- **Terminals** on a project's workspace are remembered with their working directory and started again after a reboot. Programs in `terminal.restoreCommands` (`nvim`, `less`, `htop`, …) are restarted with the files they had open. Scrollback and other running programs are not kept.
- **Renaming** changes only the name shown (status line, palette, agents). The workspace keeps the name it was made with, so its windows and terminals are untouched. Home is always Home.
- **Forgetting** a project drops it from strata with what was kept for it: saved terminals, its intake conversation and ideas, agents' briefs, "always allow" rules. Files on disk are not touched. Close it first, and close its windows, scratch terminal and agent sessions: strata refuses while any are left. If the repository is still there, opening it again makes a new project.
- **Colours** are given in order and freed when a project closes, so a project can get a different colour next time. Cyan, mauve and the battery colours are never used for projects.

### Time per project

strata-core keeps how long each project had focus, by day: the project on the focused workspace, as the status line shows it (Home included). The agent window and the scratch terminal count for the project under them, and a workspace no project owns counts as *(no project)*. Idle and locked time are left out:

- **Idle** is two minutes without keyboard or pointer input, even while a video plays. Those two minutes are left out too.
- **Locked** time stops counting at once, and so does sleep.

```text
$ strata project time
18h 42m focused since Mon 2026-12-21 (idle and locked time left out)

                 Mon     Tue     Wed     total
strata        4h 10m  3h 55m  1h 32m    9h 37m
site          1h 05m  2h 20m     40m    4h 05m
Home             48m  1h 12m     25m    2h 25m
```

`--since` starts the count on another day. Past 7 days the columns are weeks, from Monday. `--json` gives every day. The status line's hover peek adds today's time to each project's counts (`3 term · 2 win · 1h 32m`). The times stay on this machine, in strata-core's database.

`strata window list` shows every window and its project, and `strata window focus <address>` jumps to one. `strata window move-monitor [--monitor DP-2]` sends the focused window to the project on another monitor, and `strata window to-previous` to the previous project.

### Two monitors

Each monitor shows its own project.

- **Switching** (the palette, `Mod+Tab`, a click on the status line) changes the monitor you are on and leaves the other alone. `Mod+Tab` goes back through this monitor's own projects.
- **A project on the other monitor** is focused there, not pulled across. To bring it over, `Shift+Enter` on it in the palette.
- **Moving.** `Mod+O` sends the project to the other monitor and follows it; the monitor it left goes back to its previous project. `Mod+Shift+O` sends just the window, and focus stays.
- **A project keeps its monitor**, by make, model and serial, so a different port or dock does not matter (a monitor without a real serial is also known by its port). When a monitor is unplugged its projects join the remaining one, and when it comes back within a week they go back to it, even if you used them in the meantime. A project you close and open again while its monitor is away belongs where you opened it.
- **Home** is on every monitor: each has its own numbered workspace. When a monitor is unplugged, the windows on its Home join the remaining monitor's Home, and stay there.
- **The status line** on each monitor lights that monitor's project.

### A projector or TV

A monitor plugged in comes up as your Hyprland config places it (usually extended, from the rule for any other monitor), and a pill says so: "EB-W49 · extended right · 1920×1080 · scale 1". Another pill says when it is unplugged. To change it for now, search the palette for its name, `display` or `mirror`:

- **Mirror** the screen you are on (for a monitor other than the focused one).
- **Extend** it to the left or the right of the others.
- **Scale** it to 1×, 1.25×, 1.5× or 2×.
- **Turn it off** (again, not the focused one), and **Turn it back on**.
- **Set it back**: as it was before strata changed it. One that strata turned off only turns back on.
- **Copy its Nix line**: the rule for `wayland.windowManager.hyprland.settings.monitor` that keeps it as it is now, on the clipboard, for a screen you use often.

A change lasts until the monitor is unplugged. The next time that screen (known by its make, model and serial) is plugged in, it comes up with its preferred mode, placed automatically, at the scale it had, and without strata's change. A different projector on the same port is never affected. Two screens of the same model with no serial are known by their ports. A home-manager switch, which reloads the Hyprland config, ends every change, and so does logging out. strata writes nothing to your config ([Monitors and input](configuration.md#monitors-and-input)).

### Keyboard layouts

With more than one layout (`kb_layout = "us,de"`), a pill names the layout each time it changes, whatever changed it: your xkb switch key (`kb_options = "grp:alt_shift_toggle"`), the palette's "Keyboard layout: …" entries, or `hyprctl switchxkblayout`. The palette switches every keyboard that has the layout; one with fewer layouts of its own keeps its own. Add `keyboard` to [`overlay.tiles`](configuration.md#overlay) for a tile in the shade that shows the layout and switches to the next one. strata sets no key for it. The layout lasts until you log out; the next login starts on the first one.

### Home

Home is your home directory, and it is every numbered workspace (`1`, `2`, …). Each monitor starts on one after login, so you are always in a project.

- **In the status line** Home has a grey slot, last, while it has windows or you are on it. An empty Home you are not on takes no space.
- **Opening** Home from the palette (or `strata project open ~`) goes to the numbered workspace you used last on this monitor that still has windows. It starts no terminal of its own.
- **It is never closed.** Closing your last other project takes you to Home.
- **Terminals** on numbered workspaces are remembered as Home's and started again at the next login.
- **It has no agents.** There is no repository to make worktrees of. `Mod+Shift+A` there opens the [inbox](agents.md#inbox) instead, and an agent session under `~` that is in no other project stays in none.

## Spaces

Spaces belong to no project and slide over the current one, on the focused monitor:

- **Comms** (`Mod+C`) holds Signal and Discord clients side by side. The classes are set by `spaces.comms.classes`. Apps in `spaces.comms.apps` start at login.
- **Research** (`Mod+R`) is Chromium with its own profile, kept across reboots. If the browser was closed, the key starts it again.
- **Media** (`Mod+S`) is Spotify, off until `spaces.media.enable` is on. The first press starts it.
- **Your own**, under `spaces.custom.<name>`: a key, the window classes it holds and the apps it starts. See [Configuration: Spaces](configuration.md#spaces).

While a space is shown, `Esc` closes it and returns you to where you were. Everywhere else `Esc` reaches the app as usual. This needs `configType = "lua"`. `Mod+Tab` closes it too, on any config, and never opens one: from a project it goes to the previous project.

## Scratch terminal

``Mod+` `` drops a terminal over the current project, the way the palette opens: a glass box near the top of the screen over a dimmed desktop. Press it again, or click anywhere outside the box, to hide it.

- **One per project.** The first press starts it in the project's root. Hiding it does not close it: the shell, its history and anything running in it are still there next time.
- **Outside a project**, or over a space (comms, research, …), the key opens one scratch shared by all of them, in `$HOME`.
- **`Esc` goes to the terminal** (vim, fzf, a shell's vi mode), even over a space. `exit` closes it, and the next press starts a fresh one.
- While it is up it keeps the keyboard, so moving the pointer off it changes nothing. Switching project or workspace hides it, and so does opening the palette.
- It is the same Alacritty as your other terminals, with your config, plus the glass from `scratch.args`. It is not one of the project's terminals: it is not restored after a reboot, and `strata window list` does not show it. An agent started in it still reports as usual, and jumping to it (its notification, or the inbox) shows the scratch. Notifications from programs in it belong to its project.

`strata scratch toggle` and `strata scratch hide` do the same from a script.

### As a panel (experimental)

`programs.strata.scratch.backend = "panel"` draws the scratch in the shell instead: a panel like the palette, with the same glass, border, shadow and corner, in the theme's colours and mono font whatever your Alacritty config says. It is a prototype, and the Alacritty scratch stays the default. The key, the box, one per project and the shared one are as above. What differs:

- **It is not a window.** No window rule, no special workspace, and nothing for a layout or a window list to see.
- **Its shells run in tmux**, in a server of strata's own (socket `strata-scratch`, its own config, never `~/.tmux.conf`), one session per scratch. That is what keeps a hidden scratch's shell, history and running programs, and they also survive a restart of the shell or of strata-core. tmux shows nothing of itself: no status line and no prefix key, so every key reaches your program, and a tmux of your own inside works as usual. `tmux -L strata-scratch ls` lists the sessions.
- **The wheel scrolls tmux's history** (its copy mode, left when you scroll back down or press `q`). A drag selects there and copies to the clipboard when released. `Shift`+drag selects in the terminal itself, and `Ctrl+Shift+C` copies that; `Ctrl+Shift+V` pastes.
- Programs see `TERM=tmux-256color`. Colours are 256 and 24-bit; inline images (kitty, sixel) are not drawn.
- **Changing the backend** leaves the other one's scratches where they are, out of reach of the key: exit your open scratches first (or close their windows, or `tmux -L strata-scratch kill-server`).
- **`Esc` goes to the terminal**, even over a space, as with the window (Lua config, where `Esc` closes a space at all). The pop-in is the palette's fade, not Alacritty's.

## Lock and idle

`Mod+Backspace`, `loginctl lock-session`, the idle chain and suspend all lock the session.

- **Lock screen.** It shows the clock, a password field, and counts of agents and unread notifications (never their content).
- **Unlock.** Unlocking needs PAM. `lock.fingerprint.enable` adds fprintd, and `lock.gnomeKeyring.enable` unlocks the login keyring with the same password.
- **Keyring over sleep.** With `lock.gnomeKeyring.enable`, the login keyring is locked before every sleep, so a closed lid never carries readable secrets. The first unlock after a resume asks for the password, not a fingerprint, and that password unlocks the keyring again. Screen locks and idle leave it unlocked. Until you unlock, tools that read the keyring on every call (`gh`, which keeps its token there) fail, while apps that read it at startup, such as Chromium, keep working. Set `lock.gnomeKeyring.lockOnSleep = false` to keep it unlocked.
- **Crashes.** If the lock screen crashes, the session stays locked, and the lock screen takes the lock back when it restarts.

Project time ([time per project](#time-per-project)) stops counting after 2 minutes without input, before the lock, and also while locked.

The idle chain (`strata-idled`) locks the session after 3 minutes, turns the screens off after 5 and suspends after 10. Each step is an `idle.*` option, and `null` skips it. Idle inhibitors are honoured, so a playing video keeps the screen on. Apps that ask not to be interrupted (a video, a copy, a download), through the portal or `org.freedesktop.ScreenSaver` (Chromium, Electron apps), are held for by strata: `systemd-inhibit --list` names them, and the [keep awake](#status-line-and-overlay) tile shows who they are, along with anything run under `systemd-inhibit` (a backup script). One holding off suspend keeps the machine up until it is done, then it suspends at once if you are still away; one holding off the lock lets the screens go off once you lock by hand. If the tile says "idle is not running", nothing locks or suspends on idle: `systemctl --user status strata-idled`.

**Keep awake** holds the chain off by hand: the overlay's tile, the palette, or `strata awake on`, `off` or `for 2h`. While it is on, nothing locks, blanks or suspends, and `systemd-inhibit --list` shows strata's inhibitor.

- **Locking by hand** leaves keep awake on. Behind the lock the screens still turn off, but the machine does not suspend. If a timed keep awake runs out while locked, the machine suspends then, if the idle time has passed.
- **Closing the lid** still suspends, whoever holds it off.
- **It never sticks.** Keep awake ends when you log out or stop strata-core. An update or a crash restarts strata-core without turning it off: a timed one carries on with the time it had left.

**Working agents hold off suspend** on their own (`agents.keepAwake`, on with Claude Code). While a session runs a turn, or a hosted session's background task or sub-agent runs, the machine does not suspend; it still locks and the screens still turn off. The keep-awake tile reads **Held** and names the sessions ("by fix-lid-switch: Bash: cargo test"), and `systemd-inhibit --list` shows strata's "Agent sessions working".

- **Waiting on you does not count.** A session asking for a permission or a question lets go, so a forgotten question cannot keep the laptop up all night. The question is still there after the resume.
- **It lets go on its own.** Once work ends, the machine suspends at once if the idle time has passed. A turn not heard from for 30 minutes no longer counts (a terminal session whose end strata missed), and one session holds for at most `agents.keepAwake.maxHours` (4) in a row, until you next prompt or answer it.
- **Suspending by hand still works.** The palette's Suspend says the sessions are working and suspends on a second `Enter`, as a critical battery does. `systemctl suspend` from a terminal is refused while they work: `systemctl suspend -i` goes ahead.
- **Closing the lid** still suspends.

Never start the lock screen's config with `quickshell -p` in your own session: it locks it.

## CLI

`strata --help` lists every command. Add `--json` to any command to print the daemon's reply.

The package installs completions for bash, zsh and fish, so `strata <Tab>` completes commands and options (zsh finds them through your profile's `share/zsh/site-functions`, which Home Manager's `programs.zsh` puts on `fpath`). Elsewhere, `strata completions bash|zsh|fish` prints the script: for example `strata completions zsh > ~/.zfunc/_strata`.

| Command | Does |
|---|---|
| `strata ping` | Check that strata-core is running |
| `strata project …` | [Projects](#projects) |
| `strata window list \| focus \| move-monitor \| to-previous` | Windows and their projects |
| `strata notifications …` | [Notifications](#notifications) |
| `strata screenshot region \| screen \| window` | [Screenshots](#screenshots) |
| `strata record [toggle \| start \| stop]` | [Screen recordings](#screen-recordings) |
| `strata share-picker` | Run by the screen-share portal, not by hand: [Sharing the screen](#sharing-the-screen) |
| `strata shortcuts list \| remove <app> [<id>]` | [App shortcuts](#app-shortcuts): list them, or take one (or all of an app's) back |
| `strata permissions list [<app>] \| remove <app> [<permission>] \| deny <app> <permission> \| ask <app> <permission>` | [Permissions](#permissions): what apps were allowed or refused, and taking it back |
| `strata sound [level 60 \| +5 \| -5]`, `strata sound mute [on \| off \| toggle]` | strata's own [sound level](#sounds) and mute |
| `strata sound volume-changed` | Play the [volume keys' sound](#sounds), if it is on: for your own volume binds, after they change the volume |
| `strata location [on \| off]` | [Location](configuration.md#location) for every app, and whether one reads it |
| `strata awake [on \| off \| for 2h]` | [Keep awake](#lock-and-idle), and the apps holding the machine up |
| `strata agent …`, `strata intake start` | [Agents](agents.md#cli) |
| `strata state [--watch] [--part <name>]` | The state the UI draws, as JSON |
| `strata call <method> [<json>]` | Call any [protocol](protocol.md) method |
| `strata completions bash \| zsh \| fish` | Print a shell completion script (the package installs them) |
