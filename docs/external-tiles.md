# External tiles

An app or a user service can add a tile to strata's overlay over D-Bus (#367). The app describes the tile in a small dictionary, sends updates, and hears the user's clicks back. strata draws the tile with the overlay's own components, so it looks like strata's own tiles, and the app sends no QML and no pixels. A tile only shows once the user allows it.

## The service

| | |
|---|---|
| Bus | the session bus |
| Name | `art.calebstew.Strata.Tiles` |
| Path | `/art/calebstew/Strata/Tiles` |
| Interface | `art.calebstew.Strata.Tiles1` |

A Flatpak needs `--talk-name=art.calebstew.Strata.Tiles` in its `finish-args`.

```xml
<interface name="art.calebstew.Strata.Tiles1">
  <property name="Version" type="u" access="read"/>        <!-- 1 -->
  <method name="Register">
    <arg name="app_id"   type="s"     direction="in"/>
    <arg name="tile_id"  type="s"     direction="in"/>   <!-- [a-z0-9-]{1,32} -->
    <arg name="tile"     type="a{sv}" direction="in"/>   <!-- must hold "kind" -->
    <arg name="approval" type="s"     direction="out"/>  <!-- approved | pending | denied -->
  </method>
  <method name="Update">
    <arg name="tile_id" type="s"     direction="in"/>
    <arg name="changes" type="a{sv}" direction="in"/>
  </method>
  <method name="Remove">
    <arg name="tile_id" type="s" direction="in"/>
  </method>
  <signal name="Action">   <!-- to the tile's owner only -->
    <arg name="tile_id" type="s"/><arg name="action" type="s"/><arg name="value" type="v"/>
  </signal>
  <signal name="Approval"> <!-- to the tile's owner only -->
    <arg name="tile_id" type="s"/><arg name="approval" type="s"/>
  </signal>
</interface>
```

The app calls strata, and strata answers with signals sent to the app's connection only. strata never calls the app. Any peer on the bus can send the app a signal, so check that a signal's sender is the owner of `art.calebstew.Strata.Tiles` (`GetNameOwner`, again after it changes). `strata tile` does this. Errors are `art.calebstew.Strata.Tiles1.Error.` followed by `UnknownApp` (the app id is not the caller's), `InvalidTile` (a bad id, kind, key or size), `TooMany`, `InUse` (another live connection holds that tile) or `NoSuchTile` (no tile of that id from this connection).

## Compatibility

`Tiles1` only grows. A later strata can add keys, kinds and actions, which an app that doesn't know them ignores, and an app can send keys this version doesn't know, which strata ignores. Nothing is removed or changes meaning. A change that would break an app ships as `Tiles2`, served beside `Tiles1` for at least one release.

## Who the app is

`Register` names the app id, and strata checks it against the calling connection:

- **A Flatpak** must name its own Flatpak id (from `/proc/<pid>/root/.flatpak-info`).
- **Anything else** must own the well-known bus name equal to the app id when it registers (`org.example.Backup`), or run in a systemd unit named for it, as desktop launchers do (`app-<id>-<n>.scope`, `app-<id>.service`). strata reads the unit as xdg-desktop-portal does.
- **A Snap** is refused with `UnknownApp`: strata cannot check which one is calling. So is a script run from a Snap's terminal, such as a classic Snap editor's, because it is in the Snap's unit. Start it in one of its own: `systemd-run --user --scope strata tile …`.
- **A caller strata can't look at** is refused with `UnknownApp`. The process that opens the bus connection must still be running when you call: don't open it in a parent that exits and hand it to a child.

A tile's identity is `<app-id>/<tile-id>`. That is the key for its approval and its name in Nix. Every process outside a sandbox runs as you, so these checks keep honest apps from colliding with each other, not a hostile one from posing as another. Only Flatpaks are kept apart for real, as with the portals. [App permissions](permissions.md) has the whole model.

### A service's unit

An app that runs as a systemd user service should be named for its app id, as [systemd's convention](https://systemd.io/DESKTOP_ENVIRONMENTS/#xdg-standardization-for-applications) has it: `app-<app-id>.service`, not `backup-tray.service`. The bus name is enough for strata, but the portals go by the unit, and need a desktop entry too. Hide it from menus with `NoDisplay=true`. With home-manager:

```nix
systemd.user.services."app-org.example.Backup" = { /* … */ };
xdg.desktopEntries."org.example.Backup" = {
  name = "Backup";
  exec = "${backup}/bin/backup-tray";
  noDisplay = true;
};
```

- The unit's real name must follow the convention; an alias that does is not enough. The old name can stay as an alias.
- `-` separates the parts, so one inside the id is written `\x2d`.
- systemd allows a launcher's name before the id (`app-<launcher>-<app-id>.service`), but says new code should not set one.
- Renaming the unit loses no answer: strata keeps them by app id.

A script needs none of this: `strata tile` owns the bus name for it.

## Approval

The first time a tile registers, `Register` returns `pending` and strata asks on the Access card: "Add a tile to the overlay?", "Syncthing wants a tile: “Sync”", with the tile's kind and Allow and Deny. Esc denies. The answer is stored in the XDG permission store, table `strata-tiles`, id `<app-id>/<tile-id>`. The app hears it as `Approval(tile_id, "approved")` or `"denied"`, and a denied tile never asks again. In the palette's Permissions mode, Tab denies an allowed tile, which leaves the overlay at once (`Approval(…, "denied")`), and Shift+Delete forgets the answer, so the tile asks again (`Approval(…, "pending")`, and the card). `flatpak permission-reset <app-id>` forgets them too.

**Ahead, with others.** An app can ask for its tiles at startup, together with its other permissions, on one card: see [External permissions](external-permissions.md#overlay-tiles). It is the same grant, stored in the same place, and `Approval` comes as usual.

A pending tile never shows. There is one card for each tile: a later `Register` or `Update` updates it, and it goes when the tile does (its app leaves, or it is removed). A card that no shell showed is no answer, and the tile asks again at its next `Register`. A store that doesn't answer leaves the tile pending and shows no card.

A tile named in Nix (`programs.strata.overlay.tiles` or `.sliders`, or `programs.strata.permissions.tiles`, below) is answered without asking, and `permissions.tiles` can say `false`, which denies it.

## The tile

| Key | Type | Kinds | Shown as | Limit |
|---|---|---|---|---|
| `kind` | s | all | `toggle`, `menu`, `button`, `text` or `slider`; fixed at Register | |
| `label` | s | all | the small line at the top, and the tile's name when it asks | 24 characters |
| `value` | s | all but slider | the large line | 32 |
| `detail` | s | all | the line under it | 64 |
| `glyph` | s | all | one of strata's glyph names (`wifi`, `bolt`, `shield`, `sun`, `check`, …) | |
| `glyph-path` | s | all | a line icon: SVG path data on a 24-unit grid, stroked in strata's colours | 1 KiB, path commands and numbers only |
| `icon` | s | all | a theme icon name; `<name>-symbolic` is tried first, and it is drawn in strata's colour | 64, `[A-Za-z0-9_.-]` |
| `on` | b | toggle | the accent tint and a filled round button | |
| `enabled` | b | all | `false`: dimmed, and no input | |
| `level` | d | slider | 0 to 1; below 0 shows `--` | clamped |
| `step` | d | slider | the wheel's step | 0.01 to 0.5 |
| `progress` | d | all but slider | how far along the tile's work is: the tile fills with the accent from the left, behind its text, and glides to each new value. Below 0 (`-1`) is none, and clears it. Keep a written figure in `value` too ("Building 44%") | clamped to 1 |
| `busy` | b | all but slider | working, with no figure to show: a soft band of the accent sweeps across the tile from the left, behind its text, while the shade is open. `progress` wins: the band shows only while there is none. Under `ui.reducedMotion` the band stands still in the middle of the tile. Keep what is happening in `value` too ("Evaluating…") | |
| `items` | aa{sv} | toggle, menu | the rows of the tile's list: `id` (s, `[a-z0-9-]`), `label` (s), `meta` (s, small at the right), `current` (b), `glyph` (s) | 12 rows; label 48, meta 24 |
| `items-title` | s | toggle, menu | the list's title | 40 |

The first icon that draws wins: `glyph`, then `glyph-path`, then `icon`. Text is plain: control characters are dropped, line breaks become spaces, and longer text is cut with "…". Unknown keys are ignored, so an app can send keys a later version adds. A known key with the wrong type fails the call, and nothing in it is applied. A `Register` or `Update` dictionary is at most 16 KiB. An app has at most 4 tiles, and there are 32 in all. Separately, at most 8 tiles can wait for an answer, 2 per app. The Access card asks about them one at a time, oldest first. strata draws at most ten updates a second, and only the last value of each key counts.

## Actions

`Action(tile_id, action, value)`:

| Kind | User does | action | value |
|---|---|---|---|
| toggle | clicks the round button | `toggle` | b: the state asked for (`not on`) |
| toggle, menu with `items` | opens or closes the list | `open` | b |
| toggle, menu | picks a row | `select` | s: the row's `id` |
| button | clicks the tile | `press` | s: `""` |
| slider | drags or scrolls | `level` | d, 0 to 1; at most one every 50 ms, and always the last |
| text | (nothing) | | |

A toggle doesn't flip by itself. Its button rings until the app sends `on` in an `Update`, for at most 3 seconds, then shows the old state again. Only the app knows whether the change worked.

## Lifecycle

A tile lives as long as the connection that registered it. When the connection closes, the tile stays dimmed in its slot ("Syncthing closed") for 10 seconds, so an app that restarts doesn't shuffle the rows, and then it drops out. Registering the same tile again gets the same slot and needs no new approval. If strata-core restarts, its tiles are gone: watch `NameOwnerChanged` for `art.calebstew.Strata.Tiles` and register again when it gets an owner, as tray items do with their watcher.

## Nix

Name an external tile `external:<app-id>/<tile-id>` in `programs.strata.overlay.tiles`, or in `.sliders` for a slider. That places the tile and approves it. The bare name `external` stands for every other approved tile of the row, in name order. It is in both defaults, at the end. Without it, only the tiles you name show. A named tile whose app isn't running drops out, and the next name takes its place, as a missing device does. The tile rows still show at most 8, four to a row, and the slider row at most 4.

```nix
programs.strata.overlay.tiles = [
  "network"
  "external:org.syncthing.Syncthing/sync"
  "keep-awake"
  "power-mode"
  "external"
];
```

`programs.strata.permissions.tiles."<app-id>/<tile-id>"` answers a tile without placing it: `true` approves it, so it never asks, and `false` denies it even when `overlay.tiles` names it. The answer is held in memory and nothing is written to the permission store. See [App permissions](configuration.md#app-permissions).

```nix
programs.strata.permissions.tiles = {
  "org.syncthing.Syncthing/sync" = true;
  "org.example.Fan/speed" = false;
};
```

## From a script: `strata tile`

A shell script can't keep a D-Bus connection open, so `strata tile` does it for the script. It owns the bus name `--app` and registers the tile. It prints one line per event and reads one update per line from stdin, until it is stopped. It registers again when strata-core restarts.

```sh
strata tile --app org.example.Backup --id run --kind button \
  --label Backup --value "Run now" --glyph check |
while read -r kind what value; do
  [ "$kind $what" = "action press" ] && systemctl --user start backup.service
done
```

Events: `approval approved|pending|denied`, `action toggle true`, `action select <row-id>`, `action level 0.4`, `action press`, `action open true`. Updates are `key=value`: `on=true`, `level=0.5`, `progress=0.44` (`-1` clears it), `busy=true`, `items=[{"id":"a","label":"A"}]` (JSON), and any other key as a string (`value=Running…`). An update strata refuses is reported on stderr.

## From Python

```python
# pip install dbus-next  (or use your desktop's bindings)
import asyncio
from dbus_next.aio import MessageBus
from dbus_next import Message, MessageType, Variant

NAME, PATH, IFACE = "art.calebstew.Strata.Tiles", "/art/calebstew/Strata/Tiles", "art.calebstew.Strata.Tiles1"
APP = "org.example.Sync"

async def call(bus, member, sig, body):
    reply = await bus.call(Message(destination=NAME, path=PATH, interface=IFACE,
                                   member=member, signature=sig, body=body))
    if reply.message_type == MessageType.ERROR:
        raise RuntimeError(f"{reply.error_name}: {reply.body}")
    return reply.body

async def main():
    bus = await MessageBus().connect()
    await bus.request_name(APP)          # the app id is a name we own
    # Believe only strata's own signals: any peer can send us one.
    # (Ask again when NameOwnerChanged says strata-core restarted.)
    owner = (await bus.call(Message(destination="org.freedesktop.DBus", path="/org/freedesktop/DBus",
                                    interface="org.freedesktop.DBus", member="GetNameOwner",
                                    signature="s", body=[NAME]))).body[0]
    on = False

    def tile():
        return {"kind": Variant("s", "toggle"), "label": Variant("s", "Sync"),
                "value": Variant("s", "On" if on else "Paused"),
                "glyph": Variant("s", "check"), "on": Variant("b", on)}

    def handler(msg):
        nonlocal on
        if msg.message_type != MessageType.SIGNAL or msg.sender != owner:
            return
        if msg.interface == IFACE and msg.member == "Action":
            tile_id, action, value = msg.body
            if action == "toggle":
                on = value.value         # do the work, then report the new state
                asyncio.ensure_future(call(bus, "Update", "sa{sv}", ["sync", tile()]))
        elif msg.interface == IFACE and msg.member == "Approval":
            print("approval:", msg.body[1])
    bus.add_message_handler(handler)

    print("approval:", (await call(bus, "Register", "ssa{sv}", [APP, "sync", tile()]))[0])
    await asyncio.get_running_loop().create_future()   # run until stopped

asyncio.run(main())
```
