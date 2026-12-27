# External commands

An app or a user service can add commands to strata's palette over D-Bus (#523). The app sends the commands it offers, and hears back which one the user picked. Commands only count once the user allows the app, on a card strata shows. The palette lists an approved app's commands (#524); this page is the contract the app writes against.

## The service

| | |
|---|---|
| Bus | the session bus |
| Name | `art.calebstew.Strata.Commands` |
| Path | `/art/calebstew/Strata/Commands` |
| Interface | `art.calebstew.Strata.Commands1` |

A Flatpak needs `--talk-name=art.calebstew.Strata.Commands` in its `finish-args`.

```xml
<interface name="art.calebstew.Strata.Commands1">
  <property name="Version" type="u" access="read"/>         <!-- 1 -->
  <method name="SetCommands">
    <arg name="app_id"   type="s"      direction="in"/>
    <arg name="commands" type="aa{sv}" direction="in"/>   <!-- the whole set; [] removes it -->
    <arg name="approval" type="s"      direction="out"/>  <!-- approved | pending | denied -->
  </method>
  <signal name="Approval"> <!-- to the app's connection only -->
    <arg name="approval" type="s"/>
  </signal>
  <signal name="Invoked">  <!-- to the app's connection only -->
    <arg name="command_id" type="s"/><arg name="token" type="s"/>
  </signal>
</interface>
```

The app calls strata, and strata answers with signals sent to the app's connection only. strata never calls the app. Any peer on the bus can send the app a signal, so check that a signal's sender is the owner of `art.calebstew.Strata.Commands` (`GetNameOwner`, again after it changes). `strata command` does this. Errors are `art.calebstew.Strata.Commands1.Error.` followed by `UnknownApp` (the app id is not the caller's), `InvalidCommand` (a bad id, label, key or size), `TooMany`, `InUse` (another live connection holds that app id, or this connection already has commands as another app id) or `NotApproved` (for app views, to come).

## Compatibility

`Commands1` only grows. A later strata can add keys, which an app that doesn't know them ignores, and an app can send keys this version doesn't know, which strata ignores. Nothing is removed or changes meaning. A change that would break an app ships as `Commands2`, served beside `Commands1` for at least one release.

## Who the app is

`SetCommands` names the app id, and strata checks it against the calling connection by the same rules as for tiles: a Flatpak names its own id, and anything else owns the well-known bus name equal to the app id or runs in a systemd unit named for it. See [Who the app is](external-tiles.md#who-the-app-is). A connection has one app id, and an app id has one connection.

## Approval

The first time an app sets commands, `SetCommands` returns `pending` and strata shows a card, "Add commands to the palette?", with the labels of the commands and Allow and Deny. Esc denies. The answer is stored in the XDG permission store, table `strata-commands`: id and app are the app id, the value `["yes"]` or `["no"]`, and the data holds the app's name as its label. The app hears it as `Approval("approved")` or `Approval("denied")`. A denied app never asks again.

A pending app's commands never show. There is one card for an app: a later `SetCommands` updates the labels on it, and it goes when the app leaves. A card that no shell showed is no answer, and the app asks again at its next `SetCommands`. A store that doesn't answer leaves the app pending and shows no card.

In the palette's Permissions mode, Tab denies an allowed app, and its commands leave at once (`Approval("denied")`). Shift+Delete forgets the answer, so the app asks again (`Approval("pending")`, and the card). `flatpak permission-reset <app-id>` forgets it too. The row reads "<App> · Palette commands".

**Set in Nix** (#524). `programs.strata.permissions.commands."<app-id>" = true;` approves the app with no card (`SetCommands` returns `approved`), and `false` denies it (`denied`). The answer is held in memory and never written to the permission store. Permissions mode lists it as "set in Nix", and Tab and Shift+Delete do nothing to it. See [App permissions](configuration.md#app-permissions).

## The commands

`SetCommands` sends the whole set, each command a dictionary:

| Key | Type | Shown as | Limit |
|---|---|---|---|
| `id` | s | the command's name for `Invoked`; required, unique in the set | `[a-z0-9-]`, 1 to 32 |
| `label` | s | the row's text; required | 48 characters |
| `keywords` | s | words the search matches; not shown | 128 |
| `hint` | s | the small text at the row's end | 32 |
| `glyph` | s | one of strata's glyph names (`wifi`, `bolt`, `check`, …); `power` is not drawn | |
| `glyph-path` | s | a line icon: SVG path data on a 24-unit grid | 1 KiB, path commands and numbers only |
| `icon` | s | a theme icon name | 64, `[A-Za-z0-9_.-]` |
| `enabled` | b | `false`: dimmed, and no input; default `true` | |
| `opens` | b | reserved for app views: the command opens a view of the app's; accepted and published | |

Text is plain: control characters are dropped, line breaks become spaces, and longer text is cut with "…". Unknown keys are ignored. A known key with the wrong type fails the call, and nothing in it is applied. `[]` removes all of the app's commands.

An app has at most 16 commands, and there are 64 in all for apps that have an answer. Commands waiting for an answer are not counted, so the total is applied when the answer comes: an app allowed when the others already hold the room keeps only the commands that fit, maybe none, and its next `SetCommands` that is too big fails with `TooMany`. Separately, at most 8 apps can wait for an answer. A call's commands are at most 16 KiB. strata publishes at most ten changes a second.

## In the palette

An approved app's commands are rows of the palette's search, ranked with every other row.

- A row reads "<App>: <label>", with "…" after it when the command `opens` a view. The `hint` sits at the row's end, and the `keywords` are searched.
- The icon is the `glyph`, else the `glyph-path`, else the `icon`, else the app's desktop-entry icon, else the first letter.
- Rows are ranked by the match and by how often and how recently they are picked. The ranking is kept by `<app-id>/<id>`, so a command ranks where it was when the app comes back.
- Enter sends `Invoked` and closes the palette, `opens` commands too until app views.
- A disabled command is dimmed, and Enter on it says "Not available now".

## Invoked

When the user picks an enabled command of an approved app, strata sends that app `Invoked(command_id, token)`. The token is `""` until app views give one. The app does the work. strata doesn't wait for it.

## Lifecycle

An app's commands live as long as the connection that set them. When it closes, they are gone within 100 ms, with no grace. If strata-core restarts, its commands are gone: watch `NameOwnerChanged` for `art.calebstew.Strata.Commands` and send `SetCommands` again when it gets an owner.

## From a script: `strata command`

A shell script can't keep a D-Bus connection open, so `strata command` does it for the script. It owns the bus name `--app` and sets the commands. It prints one line per event and reads new sets from stdin, until it is stopped. It sets them again when strata-core restarts.

```sh
strata command --app org.example.Backup \
  --command "run=Back up now" --command "logs=Show backup logs" |
while read -r kind id token; do
  [ "$kind $id" = "invoked run" ] && systemctl --user start backup.service
done
```

Events: `approval approved|pending|denied`, `invoked <id>`, and `invoked <id> <token>` when there is a token. `--opens <id>` marks a command as opening a view. A line on stdin replaces the whole set: `commands [{"id":"run","label":"Back up now"}]`, a JSON array of objects with string and boolean values. A set strata refuses is reported on stderr, and the old one stays.

## From Python

```python
# pip install dbus-next  (or use your desktop's bindings)
import asyncio
from dbus_next.aio import MessageBus
from dbus_next import Message, MessageType, Variant

NAME, PATH, IFACE = ("art.calebstew.Strata.Commands", "/art/calebstew/Strata/Commands",
                     "art.calebstew.Strata.Commands1")
APP = "org.example.Backup"

COMMANDS = [
    {"id": Variant("s", "run"), "label": Variant("s", "Back up now")},
    {"id": Variant("s", "logs"), "label": Variant("s", "Show backup logs")},
]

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

    def handler(msg):
        if msg.message_type != MessageType.SIGNAL or msg.sender != owner or msg.interface != IFACE:
            return
        if msg.member == "Invoked":
            command_id, token = msg.body
            print("invoked:", command_id)   # do the work here
        elif msg.member == "Approval":
            print("approval:", msg.body[0])
    bus.add_message_handler(handler)

    print("approval:", (await call(bus, "SetCommands", "saa{sv}", [APP, COMMANDS]))[0])
    await asyncio.get_running_loop().create_future()   # run until stopped

asyncio.run(main())
```
