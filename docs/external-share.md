# External share targets

An app can be a place you send a screenshot or a recording to, over D-Bus (#574, part of #554). The app registers its *share targets*. A capture toast's **Send to…** lists every target that takes the capture, under the app's name. Picking one hands the app the file as a read-only file descriptor. A chat app can offer "Note to self", an uploader "Upload and copy link", and an agent app "Send to a session…", where you choose the session in the app's own view in the palette. The target you used last gets its own button on the next toast. An app's targets show only once you allow the app, on a card strata shows. This page is the contract the app writes against.

## The service

| | |
|---|---|
| Bus | the session bus |
| Name | `art.calebstew.Strata.Share` |
| Path | `/art/calebstew/Strata/Share` |
| Interface | `art.calebstew.Strata.Share1` |

A Flatpak needs `--talk-name=art.calebstew.Strata.Share` in its `finish-args`. A target that `opens` a view also needs `--talk-name=art.calebstew.Strata.Commands`.

```xml
<interface name="art.calebstew.Strata.Share1">
  <property name="Version" type="u" access="read"/>         <!-- 1 -->
  <method name="SetTargets">
    <arg name="app_id"   type="s"      direction="in"/>
    <arg name="targets"  type="aa{sv}" direction="in"/>    <!-- the whole set; [] removes it -->
    <arg name="approval" type="s"      direction="out"/>   <!-- approved | pending | denied -->
  </method>
  <method name="Take">
    <arg name="share_id" type="s"      direction="in"/>    <!-- from Offered -->
    <arg name="items"    type="aa{sv}" direction="out"/>   <!-- each with fd: h -->
  </method>
  <method name="Done">
    <arg name="share_id" type="s" direction="in"/>
    <arg name="outcome"  type="s" direction="in"/>         <!-- sent | cancelled | failed -->
    <arg name="message"  type="s" direction="in"/>         <!-- for failed: shown in the toast -->
  </method>
  <signal name="Approval">  <!-- to the app's connection only -->
    <arg name="approval" type="s"/>
  </signal>
  <signal name="Offered">   <!-- to the app's connection only -->
    <arg name="share_id"  type="s"/>
    <arg name="target_id" type="s"/>
    <arg name="items"     type="aa{sv}"/>                   <!-- mime, name, size; no fd -->
    <arg name="token"     type="s"/>                        <!-- for Commands1 OpenView; "" unless the target opens -->
  </signal>
</interface>
```

The app calls strata, and strata answers with signals sent to the app's connection only. strata never calls the app. Any peer on the bus can send the app a signal, so check that a signal's sender is the owner of `art.calebstew.Strata.Share` (`GetNameOwner`, again after it changes). The files themselves only ever come on `Take`'s reply, which no other peer can forge.

Errors are `art.calebstew.Strata.Share1.Error.` followed by:

- `UnknownApp`: the app id is not the caller's.
- `InUse`: another live connection has targets as that app id, or this connection has them as another one.
- `Invalid`: a bad target, key, type or outcome, or targets over 16 KiB.
- `TooMany`: more than 8 targets, 48 in all for the apps that have an answer, or 8 apps already waiting for one.
- `Expired`: a share that is unknown, taken already, more than 5 seconds old for `Take`, over, or another connection's.
- `Unavailable`: strata-core could not open the items now.

## Compatibility

`Share1` only grows. A later strata can add methods, signals and keys. An app ignores keys it doesn't know, and strata ignores keys an app sends that it doesn't know. A method this strata doesn't have fails with `org.freedesktop.DBus.Error.UnknownMethod`. Nothing is removed or changes meaning. A change that would break an app ships as `Share2`, served beside `Share1` for at least one release.

## Who the app is

`SetTargets` names the app id, and strata checks it against the calling connection by the same rules as for tiles, commands and projects: a Flatpak names its own id, and anything else owns the well-known bus name equal to the app id, or runs in a systemd unit named for it. See [Who the app is](external-tiles.md#who-the-app-is). A connection has one app id, and an app id has one connection.

## Approval

The first time an app sets targets, `SetTargets` returns `pending` and strata shows the Access card, "Let <App> receive what you share?", which lists the targets, with Allow and Deny. Esc denies. The answer is stored in the XDG permission store, in table `strata-share`, under the id `share`, with the app id as the app and the value `["yes"]` or `["no"]`. The app hears it as `Approval("approved")` or `Approval("denied")`. A denied app never asks again. A pending or denied app's targets are never listed.

An app can also ask ahead, at startup, with the other permissions it needs on one card: id `share` in [Permissions1](external-permissions.md). Its row says what this card says.

A card that no shell showed is no answer: the app asks again at its next `SetTargets`. A store that doesn't answer leaves the app pending and shows no card.

In the palette's Permissions mode, Tab denies an allowed app (`Approval("denied")`): its targets leave Send to… at once, and its shares out end. Shift+Delete forgets the answer, so the app asks again (`Approval("pending")`, and the card). `flatpak permission-reset <app-id>` forgets it too. The row reads "<App> · Share targets".

**Set in Nix.** `programs.strata.permissions.share."<app-id>" = true;` approves the app with no card, and `false` denies it. The answer is held in memory and never written to the permission store. Permissions mode lists it as "set in Nix", and Tab and Shift+Delete do nothing to it. See [App permissions](configuration.md#app-permissions).

## The targets

`SetTargets` sends the whole set, each target a dictionary:

| Key | Type | Shown as | Limit |
|---|---|---|---|
| `id` | s | the target's name in `Offered`; required, unique in the set | `[a-z0-9-]`, 1 to 32 |
| `label` | s | the row's text, under the app's name; required | 32 characters |
| `accepts` | as | the types it takes: `image/png`, or a kind, `image/*`; required, not empty. `*/*` is refused: an app that takes anything names each kind | 16 types |
| `multiple` | b | it takes more than one item in a share; default `false` | |
| `opens` | b | the app chooses inside its own view: `Offered` carries a Commands1 token ([Views](#a-view-of-the-apps)) | |
| `hint` | s | the small text at the row's end | 32 |
| `glyph`, `glyph-path`, `icon` | s | as for [commands](external-commands.md#the-commands); `power` is not drawn | |
| `enabled` | b | `false`: dimmed, and Enter says "Not available now"; default `true` | |

Text is plain: control characters are dropped, line breaks become spaces, and longer text is cut with "…". Types are compared in lower case, without parameters (`text/plain;charset=utf-8` is `text/plain`). A known key with the wrong type fails the call, and nothing in it is applied. `[]` removes all of the app's targets.

Targets live as long as the connection that set them. They go when it leaves the bus, so an app that is not running is not listed. After strata-core restarts, set them again when the name's owner changes.

## In the palette

A capture toast's **Send to…** opens the palette's send mode. Under strata's own rows (the agent windows and hosted agents), the approved apps' targets that take the capture are listed, a heading per app with its name, and each target's `label`, with "…" after it when the target `opens`. The app's name is strata's, from the verified app id: an app cannot name itself. A target that takes only some of a share's items, or several items without `multiple`, is not listed. Typing filters by label, and an app's name keeps all its rows.

The target last used gets the toast's first button, "Send to <App>", while it is listed and takes the capture. It sends there at once, with no palette; for a target that `opens`, the palette opens on the app's view. Before any target is used, and after the one last used goes, the button is "Send to agent", as before.

## A share

1. The user picks a target. strata closes the toast and keeps the file.
2. strata sends `Offered(share_id, target_id, items, token)`. Each item describes what is coming, with no descriptor:

   | Key | Type | Meaning |
   |---|---|---|
   | `mime` | s | its type: `image/png` for a screenshot, `video/mp4` for a recording |
   | `name` | s | a file name to suggest, without a folder: `Screenshot 2026-12-28 14.03.11.png` |
   | `size` | t | its size in bytes |

3. The app calls `Take(share_id)` within 5 seconds, once. The reply is the items again, each with `fd` (h), opened read-only at its start. It is the file strata keeps, never a copy of a recording, and never its path. A Flatpak with no access to the file system can read it. The app can keep the descriptor as long as it likes: strata never deletes a file under it (the temporary capture goes at logout).
4. The app says how it went with `Done(share_id, outcome, message)`:
   - `sent`: done with. The file stays until logout, and the target becomes the toast's quick button.
   - `cancelled`: the toast is offered again, as it was.
   - `failed`: the toast is offered again, saying "<App>: <message>" (96 characters, plain text).

A share ends once. Without the app's word:

| What happened | strata |
|---|---|
| No `Take` within 5 seconds | The toast is offered again: "<App> did not answer". A late `Take` fails with `Expired`. |
| Taken, and no `Done` within 60 seconds (after the pick in the app's view, for a target that `opens`) | Counted as sent. |
| The app's view left before a pick (Esc, the palette closed) | Counted as cancelled. |
| No view within 3 seconds, for a target that `opens` | The palette says "<App> did not answer"; the toast is offered again. |
| The app left the bus, or was denied | The toast is offered again: "<App> closed". |

An app has at most 4 shares out at once. A fifth pick says "<App> is busy".

## A view of the app's

A target that `opens` shows a view of the app's own in the palette, to choose inside the app: which chat, which session, which board. `Offered` carries a Commands1 token for it. The app calls [`OpenView`](external-commands.md#views) on `art.calebstew.Strata.Commands` with that token, from the same connection it set its targets on, and the session goes on as any Commands1 view does: `Chosen` for the pick, `Dismissed` for Esc, items that open further views. The app needs no Commands1 approval for it: your pick of the target is the consent, and the Share1 grant covers it. The token is good for 3 seconds, as Commands1's are.

Call `Take` first and `OpenView` straight after: the items are there for the 5 seconds, and the view for 3. Call `Done` once the user picked in the view. The 60 seconds start only then.

## From a script

`strata share-target` is a target for a shell script. It owns the bus name `<app-id>` on its own connection, sets one target, and runs until stopped. Each time you send something to it, it takes the items and runs the program after `--` once per item, with the item on its stdin and `STRATA_SHARE_MIME`, `STRATA_SHARE_NAME` and `STRATA_SHARE_SIZE` set. Every run exiting 0 is `Done("sent")`; any other is `Done("failed")`, saying how it exited.

```sh
strata share-target --app org.example.Uploader --id upload \
  --label "Upload and copy link" --accepts image/png -- ~/bin/upload
```

It prints `approval approved`, `offered <share> <items>` and `done <share> sent|failed`, one line each. A script target cannot open a view.

## Example

A minimal target in Python with dbus-next (sketch):

```python
bus = await MessageBus().connect()
await bus.request_name("org.example.Chat")
share = (await bus.introspect_and_get_proxy(
    "art.calebstew.Strata.Share", "/art/calebstew/Strata/Share")
).get_interface("art.calebstew.Strata.Share1")

def offered(share_id, target_id, items, token):
    async def go():
        handed = await share.call_take(share_id)
        with os.fdopen(handed[0]["fd"].value, "rb") as f:
            send_to_chat(f.read(), handed[0]["name"].value)
        await share.call_done(share_id, "sent", "")
    asyncio.ensure_future(go())

share.on_offered(offered)
print(await share.call_set_targets("org.example.Chat", [{
    "id": Variant("s", "note"), "label": Variant("s", "Note to self"),
    "accepts": Variant("as", ["image/*"])}]))
```
