# strata: design

The decisions behind strata as it is built, and why. How to use it is in [usage.md](usage.md) and [agents.md](agents.md). The socket API is in [protocol.md](protocol.md).

## Goal

A Hyprland desktop for someone who lives in a terminal and a browser and runs coding agents all day. It should waste no space and look calm. It targets a Framework 13 and a Framework Desktop, on NixOS with home-manager.

## Principles

1. **Projects, plus two fixed spaces.** A project is a git repo with its own workspace, terminals and agents. Switching project switches all of them. *Comms* and *research* belong to no project and are always one key away.
2. **Every pixel is content.** No bar, no gaps, no title bars. Status is a 3px colour-only line, and detail appears only on request.
3. **One search for everything.** A single palette replaces the launcher, the window switcher and the power menu.
4. **Agents are managed, not watched.** Agents report their state. You only look at one when it is blocked, finished or failed.
5. **Calm, then expressive.** Windows stay flat. Blur, motion and big type appear only on temporary overlays.

## Architecture

```mermaid
flowchart TB
    subgraph ui["Quickshell processes"]
        shell["strata-shell<br/>status line · overlay · palette · toasts<br/>notification centre · inbox · agent windows"]
        lock["strata-lock<br/>lock screen"]
        design["strata-design<br/>design viewer (QtWebEngine)"]
    end

    core["strata-core (Rust)<br/>projects · windows · notifications · attention<br/>agents · worktrees · requests · spend · intake · designs<br/>sqlite"]

    ui <-->|"JSON-RPC over a unix socket, state stream"| core
    cli["strata CLI"] <--> core

    core <-->|"socket2 events, dispatchers"| hyprland["Hyprland"]
    core <-->|"D-Bus"| dbus["org.freedesktop.Notifications<br/>logind"]
    hook["strata agent hook<br/>(terminal agents)"] -->|"agent.event"| core
    core <-->|"agent.host.*"| sidecar["strata-sidecar (Python)<br/>Agent SDK → claude<br/>(hosted agents)"]

    shell -->|"Quickshell services"| devices["PipeWire · NetworkManager<br/>BlueZ · UPower · logind brightness"]
```

The shell reads and drives PipeWire, NetworkManager, BlueZ and UPower directly through Quickshell's services, and writes brightness through logind. These are live device state, not strata's own, so they don't pass through the daemon.

| Decision | Why |
|---|---|
| **A separate Rust daemon owns all state**, in sqlite. The UI only draws the state stream | The UI can crash or restart without losing anything, and the CLI, hooks and agents use the same API |
| **Quickshell (QML) for every surface** | Layer-shell panels, session lock, PAM and Wayland clients in one toolkit, themed from one place |
| **The lock screen and design viewer are separate processes** | A crash in the shell cannot unlock the session, and Chromium never runs inside the shell |
| **Packaged as a flake with a home-manager module** | Both machines get the same build. Per-host settings (layout, scale, modifier) are module options |
| **One palette drives every theme** | Shell, lock screen, Hyprland borders, Alacritty and design pages all derive from one base16 palette and the tokens in `nix/theme.nix`. A flake check (`qml-tokens`) fails on hard-coded sizes, fonts, radii and durations in QML |
| **The CLI is a thin JSON-RPC client** | Every command is one protocol call, so scripts and agents can do what the UI does |

## Shell

- **Hyprland handles every split.** Plain Alacritty, one window per shell, with no tmux. The daemon restores each terminal's working directory, plus allow-listed programs and the files they had open. Scrollback and other running programs are lost on reboot, and that is accepted.
- **Layouts per machine.** `scrolling` (full-height columns) on the laptop. `zones` (agents, terminal and browser side by side) on the desktop; until strata-core places windows itself, this is Hyprland's master layout.
- **No numbered workspaces.** Each project is a named workspace. Closing a project hides its windows on a special workspace instead of killing them, so reopening it is instant.
- **Project colours are assigned in order** from hues no signal uses (blue, peach, green, flamingo, lavender, then lighter and darker variants of them). A project's colour is freed when it closes. Cyan (unread), mauve (agent needs you) and the battery colours are reserved, so a project never looks like an alert.
- **Keys are named binds.** Every key is a `programs.strata.binds.<name>` entry at `mkDefault`, so a host can rebind or drop any one without forking the keymap. The module writes both of home-manager's Hyprland formats. Hyprland 0.57 reads only Lua, so features that need a callback (the space-closing Escape) are Lua-only.
- **One project per monitor** (#240). Each monitor shows its own project, and switching changes only the focused one: switching both screens together jars more. A project shown or open on the other monitor is focused there, never pulled across; moving one is always explicit (`Mod+O`, or Shift+Enter in the palette to bring it here).
  - **Hyprland's state, plus one column.** Which workspace each monitor shows is Hyprland's, read on each refresh. What it forgets is where a project belongs: it moves an unplugged monitor's workspaces to another and never moves them back. So a project remembers its monitor (`projects.monitor`), set when it is opened on a monitor or moved to one, and not changed by that evacuation. When the monitor returns, its projects go back. Kept in sqlite, not memory, so a night undocked across a reboot still puts them back. **Known cost:** a project you meant to keep on the laptop goes back to the desk monitor on replug, and `Mod+O` moves it again.
  - **Monitors are known by make, model and serial**, not by connector, which changes with the port or the dock. A key never depends on which other monitors are attached, or unplugging one panel would change its twin's. A placeholder serial of zeros, which identical cheap panels share, counts as none. **Known cost:** a monitor without a serial is known by make and model plus its connector, so it keeps its projects only on the same port, and swapping two such panels' cables swaps their projects.
  - **A monitor away for more than a week lets go.** A project keeps an unplugged monitor while it was seen in the last 7 days (`monitors_seen`), so a weekend undocked, across reboots, still puts projects back, but a monitor gone for good does not hold them forever, to take them back if a twin turns up months later.
  - **Hotplug is found against what the last reconciliation saw**, plus Hyprland's `monitorremovedv2` events, so a dock that drops and reconnects between two refreshes still counts as a monitor that went and came back.
  - **`Mod+Tab` is per monitor, kept by strata-core** (`strata project previous`). Rejected: Hyprland's `previous_per_monitor`, which lands on a closed project's empty workspace and loses its history when a monitor is unplugged. **Known cost:** a process per press instead of a dispatcher.
  - **Home on an unplugged monitor merges.** Each monitor starts on its own numbered workspace, so Home is on every monitor. Hyprland's evacuation would leave the remaining one with two; instead their windows join its Home and stay there when the monitor returns. Rejected: sending them back too, which needs a memory of windows that a daemon restart loses.
  - **Each status line lights its own monitor's project**, from the `monitors` list in the state. Considered: also marking the other monitor's project, a third brightness on a 3px line; the palette's "on DP-2" says it in words instead.
- **Comms and research are special workspaces** that slide over the current project. Escape closing them is one global bind whose Lua callback passes the key to the app when no space is shown. A submap would disable every other bind.
- **The scratch terminal is part of a project, not a third space.** It is a floating Alacritty of its own class, styled by window rules to read like the palette, and hidden on a special workspace nothing shows. Embedding a terminal emulator in a Quickshell panel was considered and rejected (#258): no maintained Qt6 terminal item is packaged, and owning an emulator means owning its keys, selection, IME, fonts and drift from the user's Alacritty forever. Click-outside is a transparent shell layer with the window's box cut out of its input, since a layer cannot sit between one window and the ones behind it. It holds focus (`stay_focused`) while up, so `follow_mouse` cannot hide it by accident.

## Overlay

- **A pull-down shade** from the status line, on the focused monitor only, capped at 60% of the screen height. The 3px line keeps its colours and becomes a tab strip with neutral labels under it, so colour stays an accent.
- **Hover shows labels only.** Resting the pointer on the line slides down just the labels, so you can switch project without holding a key.
- **The tiles are controls.** Volume and brightness are wide sliders in a top row. Wi-Fi (or wired), Bluetooth, keep awake and spend form a row under them. Considered: five tiles in one row, which is compact but gives short sliders and elided names, and a separate "controls" bind, which means one more key and tiles that look clickable but aren't. Two rows give long sliders, and a tile's list opens across both rows' width.
  - A missing device drops its tile out. A service that is down reads `--`.
  - Only saved networks and paired devices are shown. strata never asks for a Wi-Fi password, scans or pairs, because that needs text input in the shade. A settings app does it.
  - The wheel steps sliders by 5%. Brightness never goes below 1%, so the panel never goes black.
- **Pointer while `Mod` is held.** The shade takes the pointer while `Mod` is held. Releasing `Mod` mid-drag keeps the shade until the button comes up, and any use restarts the 20 s timeout that hides a shade whose key release went missing.
  - **Rejected:** pinning on the first touch (a new state for the same `bindm` problem) and a separate controls key.
  - **Known cost:** a user `bindm` on `Mod` takes those clicks first.
- **An open list pins the shade.** Reading a list isn't a glance, so the shade stays after `Mod` is released and takes the keyboard. That's the only time it does. Escape, a click outside, or a workspace or focus change closes it, and the safety timeout is off while pinned.
- **Brightness is written through logind** (`Session.SetBrightness`). It is unprivileged for the active session and needs no package or udev rule. The writes are rate-limited (the last value wins, one call in flight). Rejected: brightnessctl, because it needs the video group or a udev rule on some setups. (The hardware brightness keys still use brightnessctl.)
- **The hardware keys show a level pill.** After a volume, mute, mic-mute or brightness key, a small glass pill near the bottom of the focused monitor shows the new level for about a second (a word, *Mic on* or *Mic muted*, for the mic). It never takes the keyboard or the pointer, and a held key keeps it up. It is the one transient surface that appears without being asked for, because the key was the asking.
  - **The binds ask for it** over IPC after their own command: `osd volume` or `osd mic`, or `osd brightness <percent>` with the level brightnessctl reports, which is the device it changed even with more than one backlight. Rejected: the shell watching for changes, which would pop it while dragging the overlay's slider or when an app changes the volume, and would have to poll the backlight, which sends no change events.
  - **Bottom centre**, clear of the status line, the hover peek, the shade and the toasts. Rejected: top centre (over the peek's labels) and the toast stack (its rules hide toasts while the centre is open or the screen is shared, and a level gives nothing away).
  - **Not while the overlay is up**, whose tiles show the levels, and **not on the lock screen**, whose surfaces cover it (#276). **Known cost:** a host that rebinds a hardware key to its own command loses the pill unless the command makes the same call.
- **Spend is an estimate**, labelled "est.". See [Spend](#spend).
- **Now playing is one card, the block's last row.** It is there while an MPRIS player plays or is paused and not dismissed, and grows and shrinks with the shade's motion. Last, so it moves only the boxes below it, and an open list stays under its tile. It has a connected tile's tint while playing. Considered: under the clock, which is too narrow for a title, and a blurred-art background, which would be the only surface not drawn from the palette.
  - **Paused players stay until dismissed** (×), so a pause from the card can be resumed from it, now or the next time the shade opens. Stopped players and playerctld (which re-exports the active player) are never shown. **Known cost:** a browser tab paused long ago keeps a card until dismissed or closed.
  - **Several players share the card**, playing ones first, each most recently played first; dots and a sideways scroll switch. While the shade is open the card holds the player you're looking at, and a new player only adds a dot. Rejected: a card per player, which pushes the boxes down by a row for each paused tab.

## Notifications and attention

`strata-core` is the `org.freedesktop.Notifications` server. App notifications, agent events and system events go through one **attention router**, which weighs urgency, per-project focus mode, the lock state and screen sharing, and stores the history in sqlite (at most 500 notifications).

| Input | Result |
|---|---|
| Low urgency, or focus mode | History only |
| Normal | Toast for a few seconds, then the cyan segment until read |
| Critical | Toast stays until dismissed |
| Agent needs you | Toast, then the mauve pulse until answered |
| Screen shared, or screen locked | History only, unread (low urgency: read) |

- **Toasts never push the layout.** They are glass cards top-right, at most three at a time.
- **Bodies take a sanitised subset** (`b`, `i`, `u`, and http, https and mailto links), cleaned in strata-core.
- **Read when the centre closes, not when it opens.** The unread dots still say what was new while you look. Arrivals during a lock stay unread.
- **A notification leaves the history once dealt with**: dismissed, acted on (unless resident), replied to, or closed by its sender. What timed out stays.
- **While the centre is open, toasts are not shown.** New notifications appear in it live. Nothing is lost, because a critical or agent toast still up when the centre closes shows again.
- **Focus mode is per project.** Normal toasts go to the history. Critical alerts and the focused project's agents still interrupt, and agents in other projects only light the status line.
- **The share picker is a palette mode** (#289). xdph keeps the capture (PipeWire streams are the compositor's work); only its picker is replaced, through `screencopy:custom_picker_binary`. `strata share-picker` is a thin client: it passes xdph's lists to strata-core in one call (`share.pick`) that is held open until the user chooses, and prints the answer. strata-core tags windows with their projects and announces the pick; the palette says it is showing it, so a missing shell is noticed in 2 seconds rather than never. Rejected: the command talking to the shell directly (Quickshell's IPC returns at once, so the answer would need polling, and the shell cannot map windows to projects alone), and a picker window of its own (a cold start per share, and a second copy of the palette).
  - **Strata down cancels the share**, with a Hyprland notification (strata's toasts may be what is down). Considered: falling back to xdph's own picker, which keeps calls working while strata restarts but brings the unthemed dialog back with no sign of why.
  - **Whole projects are offered**: a project is a named workspace, and xdph 1.5 shares workspaces. Not Home, which is every numbered workspace: sharing one would not follow it. "Don't ask again" is xdph's restore token, so strata stores nothing; it is a footer toggle (`Tab`) rather than Shift+Enter, so its state is seen before committing.
  - **The app is named by a guess**: xdph does not pass the requester to the picker, so the focused window's class names it. A wrong guess only mislabels: the token is xdph's, bound to the real app. Considered: reading `app_id` off the portal's D-Bus calls, which needs a bus monitor running all the time and is empty for apps that are not sandboxed.
- **Nothing toasts while the screen is shared.** While a Hyprland screencast runs, every notification goes to the history unread, critical and agent ones too, and a toast already up is hidden. Nothing is replayed when sharing stops: the status line and the centre already hold it. Overlapping shares count as one until the last stops. It is a rule of its own beside the lock and focus mode, so they combine.
- **Battery warnings are system notifications through the router.** One at the low threshold and a sticky critical one, each at most once per discharge and never while charging, so they obey the lock, sharing and focus mode like the rest. The optional suspend or hibernate waits a minute after the critical warning and re-checks that the machine is still on battery. The status line keeps its own battery colours, read by the shell from UPower.

## Portals

Portal calls (file choosers, settings, screenshots, …) go from apps to the frontend, `xdg-desktop-portal`, which hands each interface to a backend. strata routes them itself, and strata-core is one of the backends (#286). Its interfaces come one issue at a time; `strata.portal` lists those it serves, and the routes send them to it. Inhibit (#290) is the first.

- **strata names itself as the desktop: `XDG_CURRENT_DESKTOP=strata:Hyprland`.** In 1.22.1 (checked in its source, `src/xdp-portal-config.c`), the frontend reads one `<desktop>-portals.conf` per config directory, trying each entry of `XDG_CURRENT_DESKTOP` in order and then `portals.conf`. It stacks what it finds: `~/.config` first, then `XDG_CONFIG_DIRS`, `/etc` and the data directories, where Hyprland's `hyprland-portals.conf` lives. So `~/.config/xdg-desktop-portal/strata-portals.conf` comes first. An interface it routes to no installed backend falls through to Hyprland's file. Hyprland stays second in the variable, so desktop entries with `OnlyShowIn=Hyprland` still show. Hyprland sets the variable itself; strata overrides it with Hyprland's `env`, which also reaches the systemd import home-manager runs at startup. Hyprland warns about a value other than its own, so strata sets `misc:disable_xdg_env_checks`. The frontend's unit also gets the value in a drop-in. The routing then holds even when Hyprland's environment doesn't reach the systemd user manager (UWSM, or home-manager's import turned off).
  - **Checked before choosing:** `xdg-open` (xdg-utils 1.2.1) only recognises GNOME, KDE, XFCE and the like, and treats both values as generic. Qt follows `QT_QPA_PLATFORMTHEME` when it is set. Chromium and Firefox treat Hyprland as "other" either way. Only a script that compares the whole value with `Hyprland` would notice.
  - **Considered:** a `hyprland-portals.conf` in `~/.config`. It needs no change to the variable, but every Hyprland session would then take strata's routing, and activate strata-core. A `portals.conf` would reach every desktop on the account.
- **How a file routes.** Within one file, an interface's own line comes before `default`. A listed backend that is not installed, or lacks the interface, is skipped. `none` ends the lookup: no later file is asked. `*` means any backend that has the interface. Settings is the exception: the frontend asks every backend the files list for it and merges their answers, with earlier backends winning per key.
- **The routes:** `default=hyprland;gtk`, `Wallpaper=none` and `Inhibit=strata`. gtk's wallpaper portal writes `org.gnome.desktop.background`, which nothing reads on Hyprland, so "Set as wallpaper" did nothing; with `none`, apps see that there is no wallpaper portal. wlr is not installed: every interface it has, xdph has too. Users merge their own routes over these (`programs.strata.portals.routes`).
- **The backend is strata-core,** on `org.freedesktop.impl.portal.desktop.strata`. It owns the name as it owns the notification server's: once, with `DoNotQueue`, and with its objects served before the name is requested. If something else holds the name, strata-core runs without the backend (the `portals` part says so). The package ships `strata.portal`, without the deprecated `UseIn` (routing is the conf's job), and a D-Bus activation file. That file starts strata-core's user unit (`SystemdService`) when the frontend calls first, never a second strata-core. Activation can only happen in a strata session, because only strata's conf names the backend.
- **Requests and sessions are shared plumbing** (`crates/strata-core/src/portal`). A call that waits on the user exports an `impl.portal.Request` at the frontend's handle while it runs. `Close` drops the call's work, and with it its dialog, and the call answers 2. Responses are 0 (done), 1 (cancelled) and 2 (anything else). Only the connection that made a request or session can `Close` it: handles are predictable. `impl.portal.Session` objects end when the frontend calls `Close`, or when strata ends them (`Closed` first). They also end when the frontend's connection leaves the bus, since nobody is left to close them.
- **Dialogs go through the state stream, as agent requests do.** A dialog stays in the `portalDialogs` part until it is answered or its call ends, so a shell that restarts shows it again. The shell confirms each dialog it shows (`portal.dialog.shown`). A dialog nobody confirms within 2 seconds is answered 2, so an app never waits on a shell that is down. A shell that does not know a dialog's kind answers 2 at once. A count of state subscribers could not stand in for the confirmation: the phone bridge and the CLI subscribe too. Considered: an event, as the share picker uses, which a shell restart would lose. The share picker needs no part: xdph runs it as a one-shot command.
- **Apps launched from strata reach portals with their real app id.** For an unsandboxed app, the frontend reads the id off its systemd unit, if the unit follows systemd's desktop-environment naming: `app-<launcher>-<id>-<random>.scope`, the id escaped as `systemd-escape` does (checked in 1.22.1's source, `src/xdp-app-info-host.c`; it also needs `<id>.desktop` to exist). `app.launch` names its scopes `app-strata-<desktop id>-<random>.scope` that way, `-` in the id as `\x2d`. Apps started any other way (from a terminal) arrive with no id, and portals name them "An app".
- **A dialog is centred on a monitor, not attached to the app's window.** The frontend names the window `wayland:<xdg-foreign handle>`. A layer surface cannot be transient for that, and the handle leads back to no Hyprland window. strata-core picks the monitor of the asking app's most recently focused window, matching its app id to window classes, or else the focused monitor. Most unsandboxed apps send no app id, so the focused monitor is usual. **Known cost:** an unsandboxed app asking from another monitor while unfocused gets its dialog on the focused monitor.

## Lock and idle

- **`ext-session-lock` with `WlSessionLock` and PAM** in its own Quickshell instance. With `misc:allow_session_lock_restore`, a crashed lock screen takes the lock back. A crash never unlocks the session.
- **logind drives it.** `strata-lockd` locks on logind's `Lock` signal, so `loginctl lock-session` and hypridle work. It also holds a sleep-delay inhibitor, so the machine never suspends unlocked.
- **No screen capture.** The background is a gradient from the palette. A blurred desktop would need a capture taken before locking, and that would put what was on screen into the lock process.
- **Counts only.** The footer shows how many agents and unread notifications there are, never their content. Agents can't be approved from the lock screen, and they keep running while it is locked.
### Inhibit (#290)

- **Each request becomes logind inhibitors that strata-core holds for the app.** gtk's backend fell back to `org.freedesktop.ScreenSaver`, which hypridle owns, so only the idle flag survived: an app's suspend and logout inhibits were dropped, and nothing answered the session-state monitor. Now idle (8) maps to logind `idle`, suspend (4) to `sleep`, and logout (1) and user switch (2) to `shutdown`, one block inhibitor each, with the app as `who` and its reason as `why`, so `systemd-inhibit --list` names the app. All or none: if logind refuses one, the call fails and nothing is kept; it is not retried, the app can ask again. Considered: one shared inhibitor per kind. Less to hold, but `--list` could only say "strata", which hides what this is for.
- **Locked, an app's idle inhibitor is let go,** as keep awake's is, so a video playing behind the lock does not keep the panel lit all night. `sleep` and `shutdown` hold throughout.
- **A refused suspend comes back.** hypridle tries to suspend once per idle stretch, so a "copying files" inhibitor would otherwise keep the machine up until someone touched it. `strata awake check` (the suspend step's `condition_cmd`) also says "stay up" while an app holds `sleep`, and hypridle asks it every minute. The logind inhibitor stays too: it is what stops every other way of suspending.
- **Released** on the request's `Close`, which the frontend sends when the app closes it or leaves the bus, and when the frontend itself leaves the bus. The impl `Inhibit` returns at once and its Request stays until closed, so it has its own Request object (#286's ends with the call). A `Close` that comes while logind is still answering is caught, not lost.
- **What may override an app:** "anyway" in the palette lets go of what logind would refuse the action for (`shutdown` to reboot or power off, `sleep` to suspend), since `systemctl` would be refused while strata-core holds them. A critical battery lets go of `sleep` before suspending, so an app cannot drain the battery to zero. Closing the lid still suspends: logind's `LidSwitchIgnoreInhibited=yes` default, and closing the lid is the user saying so.
- **The keep-awake tile names the holders.** The accent fill means "on, and yours" everywhere in the overlay. An app's inhibitor keeps the machine up, but keep awake's button cannot release it; a filled tile would make that button look broken. So an app's hold on the lock or on suspend (`idle` or `sleep`) is the tint's outline without its fill, valued "Held", with the app and reason as the detail ("by Files: copying 3 files", or "by 2 apps · Celluloid, Files"). An app holding off only logging out keeps nothing awake and is not on the tile; the palette names it when you log out. Your own keep awake wins the tile and counts the apps after its timer. The list adds a "Held by" group of rows that only say so, with what each stops and for how long. Considered: the same tint (reads as on, and the button seems to do nothing) and no tint (an "Off" tile beside a machine that won't sleep is the question again). Rejected: a "release" per holder; GNOME offers none, and a cut-off app cannot tell.
- **Session state.** `CreateMonitor` sessions are told `screensaver-active` (logind's `LockedHint`, which strata-lock mirrors) and `session-state`. A monitor's first state goes out 200 ms after it is made, because the frontend exports its session only after the reply and drops a signal for a session it does not know yet.
- **Log out, Reboot and Power off ask first.** Their first `Enter` (which already turns the row red) sends query-end to every monitor and waits for their `QueryEndResponse`, at most a second, then 300 ms more: GTK apps add their logout inhibit in that handler and answer without waiting for it, and the frontend forwards the inhibit after a permission check, so it can arrive after the answer. The apps that asked to finish first are the `shutdown` holders after that. A second `Enter` while it is still asking waits for the answer, so "anyway" is always chosen knowing who asked; if strata-core does not answer within 2 s, the row falls back to a plain confirm. The row then says so ("Chromium asked to finish first: 2 downloads", "Enter again: log out anyway"), several listed under it. Backing out (another row, `Esc`, closing the palette) tells the apps the session runs on; going ahead tells them it is ending. Either state that nothing follows up within a minute (the shell went away, the command failed) goes back to running. Suspend takes the same confirm only while an app holds `sleep`, read off the `awake` part with no query and checked again when `Enter` is pressed. Considered: listing the holders without a query (instant, but most apps only take the inhibitor when asked) and a dialog of its own (a new surface for a two-key confirm that exists). The commands still run from the shell, after at most a second whatever strata-core does, so the power actions work with it down.
- **If the interface cannot be served,** the inhibitors carried over from before a restart are let go: nobody could close them, and the tile would not show them.
- **Holders survive a restart of strata-core**, as keep awake does (below). With what each fd stands for in `$XDG_RUNTIME_DIR/strata/inhibit.json`, a holder comes back only if its frontend is the same instance and its app is still on the bus (the handle carries its unique name, which the bus never reuses); its Request is exported again at the same path, so the app's later `Close` reaches the new strata-core. **Known cost:** a `Close` from a still-running app while strata-core was down is lost, and its holder stays until the app exits.
- **Not yet:** Wayland idle-inhibit (Firefox's video) and `org.freedesktop.ScreenSaver` callers, which hypridle keeps to itself; unsandboxed Chromium calls that directly, so it does not show on the tile.

### Keep awake

- **Keep awake is a tile and a palette entry**, between Bluetooth and spend, with no keybinding. Its button means "until turned off". Its list offers 30 min, 1 h, 2 h and 4 h, so it can be bounded without a nix option. Considered: a button on the brightness tile (gone without a backlight, no room for a countdown) and a palette command alone (undiscoverable, nowhere to see the time left). **Known cost:** a fourth tile makes the row about 25% narrower, so long Wi-Fi and device names cut off sooner.
- **No status-line indicator for keep awake.** The line's hues are taken by projects, unread, agents and the battery, and a fifth signal would start to make it a status bar. The tinted tile and the timer stand in for it.
- **strata-core holds a logind `idle` inhibitor** while keep awake is on and the session is unlocked. hypridle honours it through logind's `BlockInhibited`. Logging out or stopping strata-core ends it.
- **It survives a restart of strata-core** (an update restarts it, as does a crash). Each inhibitor fd, keep awake's and the apps', is also handed to systemd's fd store (`sd_notify` `FDSTORE=1`, the unit's `FileDescriptorStorePreserve=restart`), which keeps it open while the unit restarts and passes it back, so logind never sees it go. The switch is kept in `$XDG_RUNTIME_DIR/strata/awake.json`: on comes back on, a timer goes on with the time left, one that ran out meanwhile comes back off. Both are logged. Without systemd (strata-core run by hand) the inhibitor is taken again on start. Considered: taking them again from the file alone, which needs no unit change but holds nothing for the length of the restart. The timer runs in the daemon by the wall clock, so it runs out with the shell down and after a suspend. Rejected: Quickshell's `IdleInhibitor`, which a shell restart silently drops and which only counts while its surface is visible; and spawning `systemd-inhibit` from the shell, which can be orphaned and keep the machine up forever.
- **Locked, the screens may blank but the machine stays up.** hypridle cannot block one step with an inhibitor and not another. So while locked the daemon lets the inhibitor go, and the suspend step's `condition_cmd` (`strata awake check`: exit 1 while on, 0 on any error or after a 1 s timeout) holds suspend off. It retries every minute, so a keep awake that runs out behind the lock still suspends. Rejected: a logind sleep inhibitor, because hypridle tries to suspend once per idle stretch and would not try again. Locking never turns keep awake off.

## Clipboard history

- **Secrets can be recognised, but not every one.** Researched before building (#242). Three signals exist:
  - **The password-manager hint.** Apps add the type `x-kde-passwordManagerHint` to mark a copy as secret. KeePassXC, Firefox and `wl-copy --sensitive` set it; 1Password on Linux reportedly doesn't; reports on Bitwarden desktop conflict by version.
  - **The source app.** Wayland's data-control protocols don't say who set the selection. Two stand-ins: the focused window's class at the time of the copy (catches a desktop manager copying from its own window), and the `chromium/x-source-url` Chromium adds to its offers. A copy from an extension carries `chrome-extension://<id>/…`, which names the password manager exactly, popup and all. Checked with LastPass in Chromium: no hint, source `chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/offscreen.html`.
  - **The content.** Key and token formats with known prefixes could be matched; ordinary passwords can't. Not attempted.
- **So the history is in memory only, never in sqlite.** A secret that slips through (a manager on none of the lists, a Firefox extension, a password copied out of a text file) must not reach the disk, the WAL or a backup. Text and file lists live in strata-core; an image's bytes in a 0600 file under `$XDG_RUNTIME_DIR/strata/clipboard` (tmpfs, 0700), so the palette can show it. Emptied on lock, at start, and per entry when it is forgotten or falls off. Considered: the existing sqlite store, which would keep the history across restarts but write missed secrets to disk; and an encrypted store, whose key would need the keyring, not yet unlocked when strata-core starts. Since locking clears the history anyway, persistence would only have bought surviving a restart of strata-core.
- **Never kept:** an offer with the hint (only its types are listed, never its content); a Chromium copy from an excluded source (the LastPass, Bitwarden and 1Password extensions by default); a copy made while an excluded window class is focused (KeePassXC, 1Password, Bitwarden); anything while locked; anything over its cap, skipped whole rather than cut short. A check that cannot be made counts as a match: a source URL that is offered but unreadable, or a focus Hyprland cannot report. The focused window is asked as soon as the change is signalled, since a manager may hide itself right after copying. `Shift+Delete` in the palette forgets one clip, and empties the clipboard if it is still on it.
- **`wl-paste --watch` is only a signal.** Its command is strata-core itself (`--clipboard-signal`): it prints a line, then drains what wl-paste pipes it, so the copying app never writes into a closed pipe. strata-core then lists the offer's types, reads the one it keeps with the bounded `wl-paste` the attachments use, and lists the types again: an offer that changed meanwhile is left to the next signal. Considered: a helper per copy feeding an ingest RPC (any local client could write into the history, and it sees only one type, chosen before the offer), and a native data-control client (a new Wayland dependency and protocol code to maintain).
- **Three kinds, in this order:** files (`text/uri-list`: the URIs, never the files' contents; put back in the form they were copied in, GTK's `x-special/gnome-copied-files` or the URI list, since wl-copy offers one type), text (plain only; a rich copy comes back plain), an image (PNG when offered). Text before image, so an office app's selection, which offers both, stays text. Caps: 100 clips, 256 KiB per text, 16 MiB per image, 64 MiB in all; a byte budget rather than a short list, so one screenshot does not push out a run of commands.
- **A palette mode, not a window of its own.** `Mod+V` opens the palette on the clips, newest first (no frecency is recorded for them). A preview of the selected clip sits under the list, always eight lines high, so moving the selection never resizes the box. No clip is ever in the state stream: the palette asks with `clipboard.list` when it opens and drops the list when it closes.

## Agents

### One state machine, two sources

- **State comes from events, never from terminal output.** Claude Code's hooks (terminal agents) and the Agent SDK's messages (hosted agents) map to one adapter-neutral set of activities, which feed one state machine. An `AgentAdapter` per CLI isolates hook-format changes to one file.
- **Level-triggered.** Each event says what the agent is doing now, so a missed event heals with the next one. The exception is a dialog: `needs_permission` and `waiting_input` end only on something that resolves *that* dialog (the same tool call finishing, a new prompt, an interrupt), because tool calls run in parallel.
- **Sub-agents** can raise or resolve dialogs but don't otherwise change the session's state.
- **Lifetime.** A terminal agent is forgotten when its session ends or its process is gone. strata checks the pid and start time every 10 s. One that died mid-turn turns `failed` and is kept for 10 minutes.
- **The hook never disturbs Claude Code.** It always exits 0, never writes to stdout or stderr, never returns a decision, and gives up after 1 s. Payloads are cut to stay under the socket's 1 MiB line limit.

### Terminal agents are read-only

strata never answers a terminal agent's prompt, so it never competes with the terminal's own dialog.

### Hosted agents

- **The sidecar is Python.** nixpkgs builds and caches the Python Agent SDK. The TypeScript SDK would need an npm lock file and hash kept in this repo.
- **One sidecar process runs every session.** It attaches to strata-core's socket like any client, and strata-core sends it requests over that connection.
- **Authentication is the local Claude Code login.** strata adds no login or key handling. On a subscription, cost is a usage estimate, not a bill.
- **The same id and the same state machine.** A hosted agent's id is `claude-code:<session>`, and strata chooses the session UUID. Hooks still run inside hosted sessions, because the user's settings install them, so strata-core ignores hook events for hosted sessions to avoid counting every turn twice.
- **A worktree each, never your checkout.** `<repo>-wt/<name>` on a new branch, from the commit the checkout is on. Worktrees are recorded apart from agents and outlive them. Only discard removes one. Orphaned worktrees are reported, never deleted on their own.
- **Nothing is allowed automatically.** Requests from the SDK's permission callback wait in strata-core, stored in sqlite so a restart keeps them. "Always allow" is scoped to one exact tool name in one project, lives in strata's database (never in the user's Claude Code settings), and can be listed and revoked. A request strata-core refuses as malformed is denied, never allowed.
- **Allow only what is shown whole.** Every surface that offers Allow must show the full input. Toasts offer Allow only for short inputs of tools whose input they fully spell out, and never "always allow". strata-core refuses an `allow` from a toast that did not offer it.
- **One agent window per project**, tiled like a terminal, switching sessions with tabs rather than one window per session. Closing it never stops an agent. Nothing that arrives moves keyboard focus.
- **strata reviews branches itself**: merge into the checkout's branch, rebase onto it, discard, or dismiss (close the review and keep talking). Merge and rebase never force. They are refused, with nothing changed, on a busy agent, a dirty worktree or checkout, a checkout mid-operation, or a conflict (`git merge-tree` checks it first, and a stopped rebase is aborted).
- **Hand-off is one way.** The host stops the session before the terminal runs `claude --resume`, so only one process has it. From then on hooks drive the same agent id, and nothing makes it hosted again.
- **Titles are Claude Code session names.** After the first reply strata asks the host for a title: one Claude Code wrote into the transcript, else a small separate `haiku` call that uses no tools and none of the user's settings. Renames go to the running process (the `rename_session` control request), or into the transcript of a stopped session. Cross-session messaging addresses sessions by this name.
- **Model and mode are stored per agent** and passed on every start. Bypass needs explicit confirmation for each agent, is never a project default and is never reached by Shift+Tab. Claude Code takes it only in a session started in it, so switching into it restarts the session. A toast records any move into Auto or Bypass after the start.
- **Restarts.** If strata-core restarts, the sidecar keeps its sessions and reattaches with their state. If the sidecar restarts, its sessions end with it: turns in flight fail, and the next prompt resumes from the transcript. A sidecar from an older build than strata-core expects (a home-manager switch leaves it running) is restarted once no agent is busy, and new work is refused (`-32004`) until it is back. A turn is never cut short.

### Conversations

- **The transcript is the source.** The conversation is read from Claude Code's own JSON Lines transcript, for hosted and terminal agents alike, so history survives every restart and nothing is copied into sqlite. Requests, turn results and held messages, which aren't in transcripts, come live from strata-core.
- **Following is reading what is appended**, from the same byte offset as the history, so nothing falls between them or comes twice.
- **Markdown is parsed in strata-core** (CommonMark with GitHub's extensions) into blocks that the shell draws. The shell never hands agent text to `RichText` or `MarkdownText`, which read HTML and load images.
- **Syntax colours are sent as run lengths and role names**, and the shell escapes every character itself, so colouring can never change the text.

### Untrusted text

Everything an agent, a page or a tool wrote is untrusted: replies, tool input and output, titles, briefs, diffs, snapshots, and design and review notes. The rules are the same everywhere:

- Control characters, terminal escapes, and bidirectional and invisible formatting characters are removed, so text never displays in an order other than its own.
- Every field has a size bound. A cut is marked `truncated`, and the full text is fetched on demand.
- Text is drawn as plain text. The only markup is what strata-core itself writes: a fixed subset, with links limited to http, https and mailto. Links show their target, open only on Ctrl+click, and the scheme is checked again in the shell. The shell also opens an http or https address written out as text, again only on Ctrl+click, and the address it opens is the text shown.
- Images are never loaded. They're shown as their description and address.
- Agent-written values shown to another agent (snapshots, search hits, design notes, the diff lines review notes quote) are quoted with JSON escapes inside a tagged block, so they can't close the block or pass for the user's words.

**The user's own attachments are different** (screenshots and files sent with a prompt, #235). They are bytes the user chose, going *to* the agent, not text that came from it. strata-core stages them in a private directory under `$XDG_RUNTIME_DIR` and checks them there: an image's type from its first bytes, and size caps on every attachment and prompt. The agent host reads only files in that directory. The one image strata ever draws is the reply box's thumbnail of a staged attachment, before it is sent. Once sent, an attachment shows as a chip with its name, kind and size, read from the prompt's `<attachment>` marker in the transcript. That chip is plain text, since a file can be called anything, and a user could type a marker themselves. Images in a transcript, including ones a tool returned, are never drawn. A screenshot sent from its toast is staged the same way: strata-core took it itself and keeps its path by notification id, so a toast action names only a key and can never point at another file.

### Project intake

- **An orchestrator that can only propose.** Each project has one intake conversation, which runs in the main checkout. Its tool set is Read, Grep, Glob and strata's own intake tools, enforced with `--tools`, `--disallowedTools` and `--strict-mcp-config`, because the user's permission rules alone can't keep it read-only. Its only effect is the proposal card. strata-core refuses `project.intake.start` from the agent host's connection, so starting a session takes the user's click, and a prompt injection can at worst produce a misleading card.
- **Short conversations, lasting records.** Nothing from earlier conversations is loaded into a new one. What lasts lives in session briefs, parked ideas and the archive, and the orchestrator searches them on request: SQLite FTS5 with BM25, limited to the project. Conversations idle for 4 hours are parked, never thrown away.
- **A bounded snapshot.** Each conversation gets a snapshot of the project: open sessions, ideas, orphaned worktrees and recent commits, about 1.5k tokens at most however long the project runs.

### Design mode

- **The review loop is the prompt loop.** Notes pinned to an HTML design are appended to your next prompt as an escaped `<design-notes>` block. The agent's design tools never return the notes themselves.
- **Designs are records, owned by their session.** One per file, kept as long as the session's worktree (a closed session can be reopened, designs and all), so moving on to a new file hides the old design instead of losing it, and the palette can list designs by title instead of asking for a path. Only one is shown per session, so the notes block always covers exactly the design on screen, and a hidden design's unsent notes are dropped. Every call is scoped to one session's records: a session can't open, forget or see another's design, and the agent is told to send the user to the other session rather than edit its file. The title is the page's, so it's cleaned, bounded and quoted like any page text.
- **A separate viewer process** (`strata-design`) runs QtWebEngine, so Chromium stays out of the shell. It quits when the last design closes.
- **The page can read no local file.** QtWebEngine has no setting between all files and none, and a page that can read files could send them out over WebSocket or WebRTC. Designs must therefore be one self-contained file. Remote loads are off until you allow them for that design.
- **Nothing is shared or stored.** Each design gets its own off-the-record profile, which is thrown away when remote loads are allowed.
- **The page can't add notes.** The annotator runs in an isolated JavaScript world with the only channel to QML. It counts only trusted input and draws its pins in a closed shadow root.
- **The theme is given as CSS variables** (`--strata-*`) set before the page's styles, so a design fits beside the agent window. The page can't change them.
- **`.strata/` is excluded from git** in agent worktrees, so designs never show up in review.

### Review notes

- **The same loop as design mode.** Notes pinned to lines of an agent's diff are appended to your next prompt as an escaped `<review-notes>` block, after any `<design-notes>` block, and the conversation reads them back as cards.
- **A note keeps what you saw.** It stores the file, the lines' kinds and numbers and their text, not just line numbers. An agent that keeps working before the note is sent can't make it point at a line you never commented on. In Changes, notes are placed by their text, nearest their old number, and one whose lines are gone is listed apart and still sent as written.
- **Their own store, not design notes.** Unsent design notes belong to the shown design and go when it is hidden. Review notes belong to the agent and last until sent, so they have their own table, part and calls. Sent notes are deleted once the session takes their prompt, because the transcript keeps them; until then they are on their way, and come back if the prompt is withdrawn or the session ends without it.

### Spend

- **Hosted agents use the SDK's totals.** Each result carries the session's running cost, so a turn costs the difference from the previous result, and a session adds up to the SDK's own figure.
- **Terminal agents are priced from their transcripts** with a copy of the list prices (`agents/spend/prices.rs`). Each API response is counted once by its id, and the ids are stored, so rereading after a restart adds nothing.
- **No turn is counted twice.** A hosted agent's transcript isn't read while it is hosted. After a hand-off, entries up to the last SDK result are skipped.
- **Estimates, labelled as such.** On a subscription nothing is billed per token.

## Not built yet

- **Chromium integration.** An MV3 extension over native messaging for per-project tab groups, sending a tab from research to a project, and "new project from research". The open risk is that Chromium's tab strip may stay visible, since there is no `userChrome.css`. A prototype comparing an extension-managed window with `--app` windows per tab comes first.
- **Desktop MCP and CDP for agents.** Agents would read and drive a project's browser views, and research agents would work in the research space without a worktree.
- **`zones` placing windows itself.** It is Hyprland's master layout until then.
- **Intake:** `search_history` hits as rows with Resume and Open in the project tab, rather than only as the tool's output.

## Risks

- **Hook and transcript formats change.** Only the adapter and the transcript reader read them. Both ignore unknown entries and are tested against recorded fixtures.
- **Claude Code features read from its binary.** Suggested replies, held cross-session messages and session titles rely on behaviour seen in Claude Code 2.1.353 and claude-code.nvim, not on documented SDK APIs. They degrade to doing nothing when absent.
- **The lock screen is security-critical.** strata relies on `ext-session-lock` (no unlock on a crash), session-lock restore, and a separate process.
