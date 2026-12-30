# System overlay

Hold a key and a shade pulls down from the status line on the focused monitor, at once. The key is `Super` on Linux and `` Option+` `` [on macOS](#on-macos). Let go and it's gone. Everything a bar would show is here, but only while you ask for it.

## What's on it

- **The tab strip.** The status line's project slots with their names, and what the unread and agent segments mean.
- **The clock and date**, in large type.
- **Volume, mic and brightness**, as wide sliders. Drag or scroll them, 5% a step. Click the icon to mute. With more than one output or input, a chevron opens a list to choose one. While an app is listening, the mic slider names it in red.
- **Wi-Fi and Bluetooth.** A button turns the radio or adapter on and off. The rest of the tile lists the networks nearby or the paired devices, to join or connect.
- **Keep awake.** Holds off locking and suspend, until you turn it off or for a set time, and names any app that's holding the machine up: see [Lock and keep awake](lock.md).
- **Spend · week.** What agents have cost since Monday, as an estimate, and the 5-hour and weekly usage limits with their reset times.
- **Power mode and Charge limit**, on a laptop that has them: see [Battery and power](power.md).
- **Night light.** A warm tint over every screen. The button turns it on or off, and it can follow a schedule of your own times, or sunset and sunrise, saying what happens next ("off at 06:48"). Turning it against the schedule lasts until the schedule's next change. A small pill says when it turns on or off. The palette has it too.
- **Screen and camera in use.** A row for each app sharing the screen or using a camera, and what it has.
- **Now playing**, while music or a video plays or is paused: the art, the track, and previous, play/pause and next. With several players, one card switches between them.
- **Agents.** One chip per agent, and a click opens its project and session.
- **Notifications.** How many there are, from which apps, and the newest. A click opens the [notification centre](notifications.md).
- **Apps.** Apps' badges: Telegram's unread count, Firefox's download, one chip per app, from the badge signal apps already send for KDE and GNOME's docks. A click goes to the app. An urgent one pulses the status line once you allow it. See [App badges](../../docs/external-badges.md).
- **In the background.** The tray's items (Discord, Steam, nm-applet…) and the sandboxed apps running with no window, one chip per app: a click brings it back, a right-click opens its menu. See [Apps fit in](apps.md).

## Choose what it shows

Apps can add tiles of their own over D-Bus, a toggle, menu, button, text or slider in strata's look, once you allow them on the Access card ([External tiles](../../docs/external-tiles.md)). One is [NixOS updates](updates.md), a tile that checks, builds and applies your flake's updates.

Super is the overlay's own key, apart from the `Mod` of strata's shortcuts, which is Alt. Any key you hold with Super shows the shade too, for as long as Super is down; a short hold delay, an option, stops that.

Which sliders and tiles the shade shows, and in what order, is an option. By default it shows all of them, and a tile that's left out keeps its actions in the [palette](palette.md).

## Lists keep it open

The shade normally goes when the key is released. Opening a list, such as the Wi-Fi networks, *pins* it: the shade stays and takes the keyboard until you press `Esc`, click outside it, or change workspace. A slider you are still dragging also keeps the shade until you let go of the mouse button.

## The keys show the level

The volume, mute, mic-mute and brightness keys, and `Shift` with the volume keys (strata's own sound level), show the new level for a moment in a small pill at the bottom of the focused monitor. It never takes focus or clicks, shows on the lock screen too, stays up while a key is held, and doesn't appear while the shade is open, which already shows the levels.

## What it leaves to a settings app

The shade has no text input, so what needs typing happens in the [palette](palette.md#join-a-wi-fi-network). The Wi-Fi list shows every network nearby: a saved or open one joins with a click, one with a password opens the palette to ask for it, and the last row, "Other network…", takes a hidden one's name. To pair a new Bluetooth device, the Bluetooth list's last row opens the [palette](palette.md#pair-a-bluetooth-device). A tile whose service is down reads `--`, and a device that isn't there (no backlight, no Bluetooth adapter) has no tile.

## On macOS

Hold `` Option+` `` and a smaller shade comes down, over full-screen apps too. It has the clock, keep awake, a running timer, what agents spent, the battery and the agents, those that need you first. Wi-Fi, Bluetooth, sound and brightness stay in Control Centre.

- **The key is an ordinary shortcut**, since macOS tells an app about a modifier held alone only with an extra permission.
- **It never takes the keyboard**, and leaves by itself after 20 seconds without a click.
- **Click** a project to show it, an agent to open its session, or Keep awake to switch it.

See [Overlay](../../docs/macos.md#overlay) in the macOS guide.

## In the documentation

- [Status line and overlay](../../docs/usage.md#status-line-and-overlay): every tile and when the shade pins.
- [Configuration: Overlay](../../docs/configuration.md#overlay): the key, its hold delay, and choosing the sliders and tiles.
- [Configuration: Night light](../../docs/configuration.md#night-light): the warmth and the schedule.
- [Spend](../../docs/agents.md#spend): how agent costs are estimated.
- [Design: Overlay](../../docs/design.md#overlay): the layout and the choices behind it.
