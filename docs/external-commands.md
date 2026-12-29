# External commands

An app or a user service can add commands to strata's palette over D-Bus (#523). The app sends the commands it offers, and hears back which one the user picked. A command can open a view of the app's own rows in the palette (#526, [Views](#views)), which strata filters as the user types or the app does (#528, [Filtered by the app](#filtered-by-the-app)), and an item can have actions the user reaches with Tab (#529, [Item actions](#item-actions)). Commands only count once the user allows the app, on a card strata shows. The palette lists an approved app's commands (#524); this page is the contract the app writes against.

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
  <method name="OpenView">
    <arg name="token"   type="s"     direction="in"/>   <!-- from Invoked or Chosen -->
    <arg name="view"    type="a{sv}" direction="in"/>
    <arg name="view_id" type="s"     direction="out"/>
  </method>
  <method name="UpdateView">
    <arg name="view_id" type="s"     direction="in"/>
    <arg name="changes" type="a{sv}" direction="in"/>   <!-- the keys it names replace -->
  </method>
  <method name="CloseView">
    <arg name="view_id" type="s"     direction="in"/>  <!-- and the views above it -->
  </method>
  <signal name="Approval"> <!-- to the app's connection only -->
    <arg name="approval" type="s"/>
  </signal>
  <signal name="Invoked">  <!-- to the app's connection only -->
    <arg name="command_id" type="s"/><arg name="token" type="s"/>
  </signal>
  <signal name="Chosen">   <!-- to the app's connection only -->
    <arg name="view_id" type="s"/><arg name="item_id" type="s"/>
    <arg name="action" type="s"/><arg name="token" type="s"/>
  </signal>
  <signal name="Dismissed"> <!-- to the app's connection only -->
    <arg name="view_id" type="s"/><arg name="reason" type="s"/>
  </signal>
  <signal name="Query">    <!-- to the app's connection only; for a view with filter app -->
    <arg name="view_id" type="s"/><arg name="text" type="s"/><arg name="serial" type="u"/>
  </signal>
</interface>
```

The app calls strata, and strata answers with signals sent to the app's connection only. strata never calls the app. Any peer on the bus can send the app a signal, so check that a signal's sender is the owner of `art.calebstew.Strata.Commands` (`GetNameOwner`, again after it changes). `strata command` does this. Errors are `art.calebstew.Strata.Commands1.Error.` followed by `UnknownApp` (the app id is not the caller's), `InvalidCommand` (a bad id, label, key or size), `TooMany` (also a fifth open view), `InUse` (another live connection holds that app id, or this connection already has commands as another app id), `NotApproved` (`OpenView` from an app with no approved commands), `InvalidView` (a bad view or item key, a message over 32 KiB, a `filter` other than `strata` or `app`, a `serial` strata never sent), `NoSuchView` (not a view of this connection's) or `Expired` (a token that is unknown, used, older than 3 s, from another connection, or a child token whose view is no longer on top).

## Compatibility

`Commands1` only grows. A later strata can add keys, which an app that doesn't know them ignores, and an app can send keys this version doesn't know, which strata ignores. Nothing is removed or changes meaning. A change that would break an app ships as `Commands2`, served beside `Commands1` for at least one release.

## Who the app is

`SetCommands` names the app id, and strata checks it against the calling connection by the same rules as for tiles: a Flatpak names its own id, and anything else owns the well-known bus name equal to the app id or runs in a systemd unit named for it. See [Who the app is](external-tiles.md#who-the-app-is). A connection has one app id, and an app id has one connection.

## Approval

The first time an app sets commands, `SetCommands` returns `pending` and strata shows a card, "Add commands to the palette?", with the labels of the commands and Allow and Deny. Esc denies. The answer is stored in the XDG permission store, table `strata-commands`: id and app are the app id, the value `["yes"]` or `["no"]`, and the data holds the app's name as its label. The app hears it as `Approval("approved")` or `Approval("denied")`. A denied app never asks again.

A pending app's commands never show. There is one card for an app: a later `SetCommands` updates the labels on it, and it goes when the app leaves. A card that no shell showed is no answer, and the app asks again at its next `SetCommands`. A store that doesn't answer leaves the app pending and shows no card.

In the palette's Permissions mode, Tab denies an allowed app, and its commands leave at once (`Approval("denied")`). Shift+Delete forgets the answer, so the app asks again (`Approval("pending")`, and the card). `flatpak permission-reset <app-id>` forgets it too. The row reads "<App> · Palette commands".

**Ahead, with others.** An app can ask for this grant at startup, together with its others, on one card: see [External permissions](external-permissions.md). It is the same grant, stored in the same place, and `Approval` comes as usual.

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
| `opens` | b | the command opens a view of the app's: `Invoked` carries a token for `OpenView` | |

Text is plain: control characters are dropped, line breaks become spaces, and longer text is cut with "…". Unknown keys are ignored. A known key with the wrong type fails the call, and nothing in it is applied. `[]` removes all of the app's commands.

An app has at most 16 commands, and there are 64 in all for apps that have an answer. Commands waiting for an answer are not counted, so the total is applied when the answer comes: an app allowed when the others already hold the room keeps only the commands that fit, maybe none, and its next `SetCommands` that is too big fails with `TooMany`. Separately, at most 8 apps can wait for an answer. A call's commands are at most 16 KiB. strata publishes at most ten changes a second.

## In the palette

An approved app's commands are rows of the palette's search, ranked with every other row.

- A row reads "<App>: <label>", with "…" after it when the command `opens` a view. The `hint` sits at the row's end, and the `keywords` are searched.
- The icon is the `glyph`, else the `glyph-path`, else the `icon`, else the app's desktop-entry icon, else the first letter.
- Rows are ranked by the match and by how often and how recently they are picked. The ranking is kept by `<app-id>/<id>`, so a command ranks where it was when the app comes back.
- Enter sends `Invoked` and closes the palette. On a command that `opens`, the palette stays open and waits for the app's view ([Views](#views)).
- A disabled command is dimmed, and Enter on it says "Not available now".

## Invoked

When the user picks an enabled command of an approved app, strata sends that app `Invoked(command_id, token)`. The token is `""` for a command that doesn't `opens`. For one that does, it is the token for `OpenView` ([Views](#views)). The app does the work. strata doesn't wait for it.

## Views

A command (or an item of a view) that `opens` shows the app's own rows in the palette: a list the app fills, searched and drawn by strata.

### The session

1. The user picks a command that `opens`. strata sends `Invoked(command_id, token)` and the palette waits, with the app's name and the command's label.
2. The app calls `OpenView(token, view)` and gets a view id. The token is single use, good for 3 seconds, and only for the connection it was sent to. Another connection's attempt is refused with `Expired` and does not spend it, and neither does a view strata refuses as invalid: the app can send a fixed one within the 3 seconds. A new pick replaces the token that was out.
3. The user picks an item. strata sends `Chosen(view_id, item_id, action, token)`. For an item that `opens`, the token is for the next view, pushed on the stack (at most 4 deep; a fifth `OpenView` is refused with `TooMany`). For any other item the token is `""` and the pick ends the session: the palette closes and the views are gone. `action` is `""` for Enter, else the id of the [item action](#item-actions) the user chose. An action's pick always ends the session: its token is `""`, even on an item that `opens`.
4. `UpdateView(view_id, changes)` replaces the keys it names and keeps the others; `items` is replaced whole. Nothing is applied if any key is wrong. `CloseView(view_id)` removes the view and those above it, without a `Dismissed`.
5. `Dismissed(view_id, reason)` says strata ended a view: `back` (Esc, the top view only), `closed` (the palette closed: every view, top first; or the pick of a command replaced them) or `expired` (the user revoked the app).

A view whose app has left stays, dimmed, until the palette leaves it; its signals go nowhere.

### In the palette

The view takes the palette's place until it ends.

- A bar above the search names the app. strata draws it from the verified app id: the app's icon and name, the views' titles as crumbs, "app view", and a mauve rule on the left. A spinner turns while the app is `busy` or strata waits for it. A view cannot hide the bar or style it.
- Until the view arrives the palette says "Waiting for <App>…". With no view after 3 seconds it says "<App> did not answer".
- With nothing typed, the rows are in the app's order, with a heading for each run of a `section`. The `tag` sits beside the label and the `meta` at the end. A `current` item has a ✓, a not `enabled` one is dimmed, and one that `opens` ends in "…".
- In a view strata filters, typing ranks the items as the search ranks its rows, without headings. The picks are not remembered.
- In a view the app filters, the rows are the app's answer, in its order with its headings and no highlights. See [Filtered by the app](#filtered-by-the-app).
- An item with `confirm` takes a second Enter. Its row is outlined in amber and says "Enter again".
- Tab on an item with `actions` lists them under its row: "Enter: default" first, then each action's label. Up and Down choose one, Enter sends it, and Esc or Tab again closes the list. The selected row's end says "Tab actions". An action takes no second Enter.
- Esc, or Backspace on an empty line, goes back a view (`Dismissed` with "back"), and from the first view back to the search. Closing the palette any other way sends `Dismissed` with "closed".
- A view whose app left is dimmed and says "<App> closed".
- After strata-core restarts, the palette leaves the view and says "strata restarted".

### The view's keys

`OpenView` and `UpdateView` take a dictionary:

| Key | Type | Shown as | Limit |
|---|---|---|---|
| `title` | s | the view's name beside the app's | 40 characters |
| `placeholder` | s | the search box's hint | 64 |
| `items` | aa{sv} | the rows | at most 200 |
| `empty` | s | shown when there are no items | 64 |
| `busy` | b | a spinner | |
| `filter` | s | `strata`: strata ranks the items by what is typed; `app`: the app does ([Filtered by the app](#filtered-by-the-app)); fixed when the view opens | |
| `serial` | u | on `UpdateView` only: the `Query` its `items` answer | for `filter` `app` |

The message is at most 32 KiB. Unknown keys are ignored; a known key of the wrong type fails the call.

### The item's keys

| Key | Type | Shown as | Limit |
|---|---|---|---|
| `id` | s | the item's name for `Chosen`; required, unique in the view | `[A-Za-z0-9_.:-]`, 1 to 64 |
| `label` | s | the row's text; required | 64 characters |
| `meta` | s | small text beside it | 32 |
| `tag` | s | a badge | 10 |
| `keywords` | s | words the search matches; not shown | 128 |
| `section` | s | the heading the row is under | 32 |
| `glyph`, `glyph-path`, `icon` | s | as for commands; `power` is not drawn | |
| `current` | b | marks the row that is in effect | |
| `enabled` | b | `false`: dimmed, and no input; default `true` | |
| `opens` | b | choosing it gives a token for another view | |
| `confirm` | b | the palette asks for a second Enter | |
| `actions` | aa{sv} | what Tab lists under the row ([Item actions](#item-actions)) | at most 3 |

### Item actions

Each action is a dictionary:

| Key | Type | Shown as | Limit |
|---|---|---|---|
| `id` | s | the action's name for `Chosen`; required, unique in the item | `[a-z0-9-]`, 1 to 32, not `-` alone |
| `label` | s | the line's text; required | 24 characters |

`-` alone is refused because `strata command` prints Enter as `-`. Unknown keys are ignored, and a known key of the wrong type fails the call with `InvalidView`, as do a fourth action, a missing or empty label, a bad or repeated id, and `actions` that is not an array of dictionaries. An action cannot open a view or ask for a second Enter: `opens` and `confirm` mean nothing on it. A disabled item's actions take no input.

The user's pick sends `Chosen(view_id, item_id, action_id, "")` and ends the session, as an item that does not `opens` does.

**Finding out.** `Version` stays 1. A strata without item actions ignores the `actions` key: the items show without them, and `Chosen` never carries an action.

### Filtered by the app

A long or remote list (packages, search results) is better filtered by the app. The app opts in with `filter` `app` in `OpenView`. strata then ranks nothing: what the user types goes to the app, and the rows are its answer.

- strata sends the app `Query(view_id, text, serial)`, to its connection only, 120 ms after the last key and at most 8 times a second. Only the last text is held back and sent. A text equal to the one sent last is not sent again. The text is at most 256 characters, with line breaks as spaces and other control characters dropped. It may be empty (the user deleted what they typed).
- When the user goes back to a view the app filters, its input is empty again. If the last text sent for it was not empty, strata sends `Query` with an empty text, so the rows are never an answer to text that is no longer typed.
- `serial` is per view, `1` for the first query, and only goes up. The items of `OpenView` answer `0`, the empty query. Only the open (top) view of a live app is asked.
- The app answers with `UpdateView(view_id, changes)`, `changes` carrying `items` and the `serial` of the `Query` they answer. Other keys may come with them.
- An `UpdateView` whose `items` carry a `serial` lower than the last `Query` sent (or none, which is 0) is stale: its items are dropped, and its other keys still apply. A `serial` strata never sent is refused with `InvalidView`, and nothing in the call is applied. So an answer to old text never replaces a newer one.
- Until the answer to the last `Query` comes, the old rows stay, the bar's spinner turns and Enter waits. After 3 seconds without it, the palette says "<App> did not answer"; the answer still shows when it comes.
- A footer says "What you type goes to <App>", with the verified name.
- `serial` must be a whole number from 0 to 4294967295; anything else fails the call with `InvalidView`. In a view strata filters it is ignored.

**Finding out.** `Version` stays 1: the interface only grew. A strata without this refuses `filter` `app` with `InvalidView`, which does not spend the token, so the app can open the view again with `filter` `strata` within the 3 seconds.

### The trust rules

strata draws the app bar from the verified app id, not from anything in the view. An app can open a view only for the user's own pick. All text is plain. Action labels are plain text too. There is no `power` glyph, no red confirm and no text prompts. A view has no masked field: what is typed is shown, and in a view the app filters it goes to the app, as the footer says.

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

Events: `approval approved|pending|denied`, `invoked <id>`, and `invoked <id> <token>` when there is a token, `view <id>` (a view was opened), `chosen <view> <item> <action|-> [<token>]` (the action is an action id, or `-` for Enter; the token is for the view the item opens) `dismissed <view> <reason>` and `query <view> <serial> <text>` (what was typed in a view with filter `app`; the text comes last and may be empty). `--opens <id>` marks a command as opening a view. A line on stdin replaces the whole set: `commands [{"id":"run","label":"Back up now"}]`, a JSON array of objects with string and boolean values. A set strata refuses is reported on stderr, and the old one stays. Three more stdin lines serve views: `open <token> <json>`, `update <view> <json>` and `close <view>`, the JSON an object of strings and booleans (and `items`, an array of such objects, each of which may have `actions`, an array of such objects, and for `update` a `serial`, a whole number). Errors go to stderr.

A script answers `invoked pick <token>` on stdout with `open <token> <json>` on stdin, and gets `chosen` lines back:

```
invoked pick 5b0c0f6e2a7d41c3a8d1e9f04b6a7c21
open 5b0c0f6e2a7d41c3a8d1e9f04b6a7c21 {"title":"Roll back to…","items":[{"id":"gen-42","label":"Generation 42"}]}
view v0123456789abcdef
chosen v0123456789abcdef gen-42 -
```

An item with `actions` also lists them on Tab, and the user's pick of one comes back as its id:

```
invoked pick 5b0c0f6e2a7d41c3a8d1e9f04b6a7c21
open 5b0c0f6e2a7d41c3a8d1e9f04b6a7c21 {"items":[{"id":"gen-42","label":"Generation 42","actions":[{"id":"delete","label":"Delete"}]}]}
view v0123456789abcdef
chosen v0123456789abcdef gen-42 delete
```

A view with `"filter":"app"` gets `query` lines, and answers each with an `update` carrying the `serial`:

```
query v0123456789abcdef 1 gen 4
update v0123456789abcdef {"serial":1,"items":[{"id":"gen-42","label":"Generation 42"}]}
```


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
