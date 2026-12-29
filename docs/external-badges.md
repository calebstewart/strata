# App badges

An app can show a count, a progress or "needs you" in strata (#561), with
the same signal it already sends for KDE's task manager and GNOME's Dash to
Dock: `com.canonical.Unity.LauncherEntry`. Electron apps (Signal, Discord,
Slack), Qt apps (`QGuiApplication::setBadgeNumber`), Telegram, Chromium and
Thunderbird send it already, so their badges show with no change on their
side.

strata shows a badge:

- in the overlay's **Apps** box: one chip per app, with its icon, its name
  and its count in a pill, or its progress along the bottom edge. A click
  focuses the app's window, or starts it.
- on the app's row in the **palette**, as the same pill.
- as the status line's **attention** segment, pulsing, while an app's badge
  is urgent and you allowed its pulse. The tab strip and the line's hover
  peek name who: "Telegram needs you".
- on the **lock screen**, as a count only: "2 apps need you".

The name and icon are always those of the app's desktop file. Nothing the
app sends is drawn as text.

## The signal

This is what strata reads. It is the Unity launcher API as KDE and Dash to
Dock read it. Nobody maintains that spec any more, and its wiki page is not
versioned, so this page is strata's reference.

```
interface com.canonical.Unity.LauncherEntry
  signal Update(s app_uri, a{sv} properties)
```

| Key | Type | |
|---|---|---|
| `count` | `x` (any integer type is taken) | The number on the badge. Clamped to 0 to 9999; shown as `999+` past 999. |
| `count-visible` | `b` | Whether the count shows. A visible 0 shows nothing. |
| `progress` | `d` | 0 to 1. |
| `progress-visible` | `b` | Whether the progress shows. |
| `urgent` | `b` | The app needs you: the pulse, once approved. |

- **Address it by desktop id.** `app_uri` is `application://<desktop-id>.desktop`, such as `application://org.telegram.desktop.desktop`. Any other form is refused.
- **Broadcast it, or send it to `com.canonical.Unity`.** strata owns that name, as a dock does. libunity apps send nothing until it has an owner, and send their whole state again when it gets one. If another program owns the name, strata still reads broadcasts, and `strata badges` says the name is taken.
- **Send only what changed.** Each update is merged into the badge, and keys it leaves out keep their value. A key of the wrong type is skipped, not the whole update.
- **Ignored:** `quicklist` (a dbusmenu), Ubuntu's `updating`, any other key, and the object path. strata never calls `Query`, which no dock does either.
- **At most 4096 bytes** an update, and 64 apps with badges at once.

## Whose badge it is

Anyone on the bus can send the signal, so `app_uri` is a claim. strata checks it as it checks a [tile](external-tiles.md#who-the-app-is)'s. A sender may badge an app if any of these is true:

- **It runs in that app's Flatpak.** The id comes from `.flatpak-info`.
- **It owns the well-known bus name** that is the app's id.
- **It runs in that app's systemd unit** (`app-<id>-<random>.scope`, `app-<id>.service`). strata gives such a unit to everything it starts.
- **It is the browser that runs the app** (a Chromium web app). The app's desktop entry, `<id>.desktop` in the data directories or the Flatpak export directories, has an `Exec` that runs the sender's own program. strata compares program names only. It ignores `env` and its assignments and takes an absolute path by its last part. It then checks that name against the program the kernel says the sender runs (`/proc/<pid>/exe`), never the rest of the command line. The program must be Chromium (`chromium`, `chromium-browser`) or Google Chrome (`google-chrome`, `google-chrome-stable`, run as `chrome`). A Flatpak browser matches an `Exec` of `flatpak run <its id>`. No entry means no badge.

Only badges take the last rule. Tiles, commands and projects don't. A Snap is refused whichever rule it meets, and so is a sender whose process has exited or can't be looked at.

Every process outside a sandbox runs as you. It could take a free bus name, or start itself in a unit named for another app with `systemd-run`. So, as with tiles, these checks keep honest apps from colliding with each other, not a hostile host process from posing as another app. A program named `chromium` could likewise badge Chromium's web apps. Only Flatpaks are kept apart for real. A Flatpak can claim only its own id, so it can't badge another app or borrow another app's urgent approval.

If the claim doesn't hold, the update is dropped. `strata badges --refused` lists the last 16 refusals and why. So an app can't badge another app. Some cases fail on purpose:

- **An app started from a terminal** runs in the terminal's unit, so its badge is refused. Start it from the palette.
- **A web app whose entry doesn't run the browser that sends its badge** is refused, as is one with no entry. Chromium writes `chrome-<id>-Default.desktop` when you install a web app, and badges it as that id. The approval for `urgent` is the web app's own, not the browser's.
- **The browser badging an app that isn't one of its web apps** is refused, because that app's `Exec` runs a different program.

## Lifetime

A badge belongs to the connection that last sent it. When that connection leaves the bus (the app quits or crashes), the badge goes at once, so no stale count is left behind. Nothing is kept across a restart of strata-core. Badges come back as apps send again.

## Urgent needs your approval once

A count and a progress never ask. `urgent` pulses the status line, which an app could abuse, so the first time an app sends it, strata asks on the Access card: "Let Telegram ask for your attention?". Until you answer, the badge shows with a grey dot and doesn't pulse. Deny it and the app is never asked again. Its count still shows.

The answer is kept in the XDG permission store, table `strata-attention`, id `urgent`, with the app's id as the app. The palette's Permissions mode lists it as "Asking for your attention". There, Tab denies it and Shift+Delete forgets it, so the app is asked again the next time it is urgent. To answer ahead in Nix:

An app can also ask for this ahead, together with its other permissions, on one card (`attention` in [External permissions](external-permissions.md)).

```nix
programs.strata.permissions.attention."org.telegram.desktop" = true;
```

## Trying it from a shell

`strata badge` sends the signal as an app does, and keeps the badge until it is stopped. It owns the bus name `<app-id>`, so strata takes the claim:

```sh
strata badge org.example.Test count=3 urgent=true
# then one update per line on stdin:
progress=0.4
count=0
```

`count` and `progress` show themselves unless `count-visible` or `progress-visible` says otherwise. An id that is not a bus name (such as `firefox`) holds only when the command runs in that app's unit:

```sh
systemd-run --user --scope --unit app-test-firefox-1 strata badge firefox progress=0.5
```

`strata badges` lists what strata shows. `--all` adds badges with nothing to show and who sent each, `--refused` adds the refused claims, and `--json` prints the `badges.list` reply.

From Python with `dbus-next`, any app can do the same:

```python
from dbus_next import Message, MessageType, Variant
from dbus_next.aio import MessageBus

async def badge(bus: MessageBus, count: int) -> None:
    await bus.send(Message.new_signal(
        "/com/canonical/unity/launcherentry/1",
        "com.canonical.Unity.LauncherEntry", "Update",
        "sa{sv}", ["application://org.example.App.desktop",
                   {"count": Variant("x", count), "count-visible": Variant("b", count > 0)}]))
```
