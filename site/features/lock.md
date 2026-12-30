# Lock and keep awake

strata has its own lock screen and idle chain. The lock never opens by accident, it shows what's waiting without showing what it says, and when the machine won't sleep, the overlay tells you which app is keeping it up.

## A lock that fails closed

`Mod+Backspace` locks, and so do `loginctl lock-session`, the idle chain and suspend. Unlocking takes your password, or a fingerprint with `lock.fingerprint.enable`, and `lock.gnomeKeyring.enable` unlocks the login keyring with the same password. If the lock screen crashes, the session stays locked and the lock screen takes it back when it restarts.

## Counts, never content

The lock screen shows the clock, the password field and how many agents are running, waiting and how many notifications are unread. It never shows what they say. Its background is a gradient from your palette, not a picture of your desktop. Agents keep working behind it, and you answer them once you're back. The volume, mute and brightness keys work while locked and show the new level in the same small pill as on the desktop.

## The idle chain

Left alone, the session locks after 3 minutes, turns the screens off after 5 and suspends after 10. Each step is an option, and any of them can be turned off. A playing video keeps the screen on.

## Keep awake, and who else is holding it

**Keep awake** in the [overlay](overlay.md) holds the chain off until you turn it off, or for 30 minutes up to 4 hours. The palette has it too, and `strata awake for 2h` does it from a shell.

Apps can hold the machine up too: a file copy, a download, a video. The tile then reads **Held** and names the app and its reason, such as "by Files: copying 3 files". Once the app is done, the machine suspends within a minute. Closing the lid still suspends, whoever holds it off.

## Power off asks your apps first

Reboot, power off and log out ask your apps before they go. If one wants to finish, the palette's row says so, for example "Chromium asked to finish first: 2 downloads", and a second `Enter` goes ahead anyway.

## On macOS

Keep awake is in the palette, the overlay and `strata awake`, and agents that work keep the Mac up on their own. The palette locks the Mac too.

The lock screen and the idle settings are macOS's. strata doesn't name the other apps that keep the Mac awake. See [Keep awake](../../docs/macos.md#keep-awake) in the macOS guide.

## In the documentation

- [Lock and idle](../../docs/usage.md#lock-and-idle): the lock screen, the idle chain and keep awake.
- [Configuration: Lock and idle](../../docs/configuration.md#lock-and-idle): fingerprint, keyring and every idle step.
- [Design: Lock and idle](../../docs/design.md#lock-and-idle): why it fails closed, and how apps' holds work.
