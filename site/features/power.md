# Battery and power

On a laptop, the [overlay](overlay.md) has a Power mode tile and a Charge limit tile, plugging in shows how the battery is doing, and strata warns you before the battery runs out. A machine with no battery shows none of it.

## Power mode

The Power mode tile shows the profile in use: Power saver, Balanced or Performance. Its button turns Power saver on, and off again to the profile you had before. Click the rest of the tile to pick one. It says when Performance is slowed down ("lap detected") or when an app is holding a profile. The palette has the same profiles. This needs power-profiles-daemon.

## A charge limit, and 100% once for a trip

On a battery that supports it, such as a Framework laptop's, charging stops at 80%, which is easier on the battery. Before a trip, the tile's button charges to 100% once, and the limit comes back by itself when you next unplug. The tile's list also turns the limit off. No password is needed, and the choice holds across reboots.

## Plugging in shows a pill

Plugging in and unplugging show a small pill at the bottom of the screen for two seconds: "Charging 64%", "On battery 64%", or "Plugged in · held at 80%" at the limit. Once per charge it says "Charged to 80%" when charging stops there.

## Warnings before it runs out

On battery, strata warns once at 20%, and again at 10% with a critical notification that stays until you dismiss it or plug in. It can also suspend or hibernate a minute after the critical warning. That's off by default.

## In the documentation

- [Status line and overlay](../../docs/usage.md#status-line-and-overlay): the Power mode and Charge limit tiles.
- [Notifications](../../docs/usage.md#notifications): battery warnings and the charging pill.
- [Configuration: Power](../../docs/configuration.md#power): another limit than 80%.
- [Configuration: Lock and idle](../../docs/configuration.md#lock-and-idle): the warning thresholds and the critical action.
