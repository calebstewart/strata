# System overlay

Hold `Mod` and a shade pulls down from the status line on the focused monitor. Let go and it's gone. Everything a bar would show is here, but only while you ask for it.

## What's on it

- **The tab strip.** The status line's project slots with their names, and what the unread and agent segments mean.
- **The clock and date**, in large type.
- **Volume and brightness**, as wide sliders. Drag or scroll them, 5% a step. Click the volume icon to mute. With more than one output, a chevron opens a list to choose one.
- **Wi-Fi and Bluetooth.** A button turns the radio or adapter on and off. The rest of the tile lists saved networks or paired devices to join or connect.
- **Spend · week.** What agents have cost since Monday, as an estimate, and the 5-hour and weekly usage limits with their reset times.
- **Now playing**, while music or a video plays or is paused: the art, the track, and previous, play/pause and next. With several players, one card switches between them.
- **Agents.** One chip per agent, and a click opens its project and session.
- **Notifications.** How many there are, from which apps, and the newest. A click opens the [notification centre](notifications.md).

## Lists keep it open

The shade normally goes when `Mod` is released. Opening a list, such as the Wi-Fi networks, *pins* it: the shade stays and takes the keyboard until you press `Esc`, click outside it, or change workspace. A slider you are still dragging also keeps the shade until you let go of the mouse button.

## The keys show the level

The volume, mute, mic-mute and brightness keys show the new level for a moment in a small pill at the bottom of the focused monitor. It never takes focus or clicks, stays up while a key is held, and doesn't appear while the shade is open, which already shows the levels.

## What it leaves to a settings app

The overlay only shows saved networks and paired devices. It never scans, pairs or asks for a Wi-Fi password, because that needs typing into the shade. A tile whose service is down reads `--`, and a device that isn't there (no backlight, no Bluetooth adapter) has no tile.

## In the documentation

- [Status line and overlay](../../docs/usage.md#status-line-and-overlay): every tile and when the shade pins.
- [Spend](../../docs/agents.md#spend): how agent costs are estimated.
- [Design: Overlay](../../docs/design.md#overlay): the layout and the choices behind it.
