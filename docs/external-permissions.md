# External permissions

An app built on several of strata's surfaces would otherwise see one Access card for each, the first time it uses that surface: one for [Projects1](external-projects.md), one for the urgent pulse of its [badge](external-badges.md), one for its [palette commands](external-commands.md), one for its [share targets](external-share.md), one for each of its [overlay tiles](external-tiles.md). With `Permissions1.Request`, it can ask for them all at once at startup, on one card with a checkbox for each. This page is the contract the app writes against.

Each item on the card is the same grant its surface's own card gives, described in the same words, and stored in the same place in the XDG permission store. The palette's Permissions mode lists and revokes it as before. The card adds no new kind of permission and no new way to manage one.

It can also ask for two of the portals' permissions, the camera and screenshots, for an app the portal can identify: see [The portals' permissions](#the-portals-permissions).

## The service

| | |
|---|---|
| Bus | the session bus |
| Name | `art.calebstew.Strata.Permissions` |
| Path | `/art/calebstew/Strata/Permissions` |
| Interface | `art.calebstew.Strata.Permissions1` |

A Flatpak needs `--talk-name=art.calebstew.Strata.Permissions` in its `finish-args`.

```xml
<interface name="art.calebstew.Strata.Permissions1">
  <property name="Version" type="u" access="read"/>           <!-- 1 -->
  <method name="Known">
    <arg name="ids"      type="as"        direction="out"/>
  </method>
  <method name="Request">
    <arg name="app_id"   type="s"         direction="in"/>
    <arg name="items"    type="as"        direction="in"/>
    <arg name="options"  type="a{sv}"     direction="in"/>   <!-- tiles -->
    <arg name="request"  type="u"         direction="out"/>  <!-- 0: no card -->
    <arg name="results"  type="a{sa{sv}}" direction="out"/>
  </method>
  <signal name="Answered">                                     <!-- to the app's connection only -->
    <arg name="request"  type="u"/>
    <arg name="results"  type="a{sa{sv}}"/>
  </signal>
</interface>
```

The app calls strata, and strata answers with a signal sent to the app's connection only. strata never calls the app. Any peer on the bus can send the app a signal, so check that `Answered` comes from the owner of `art.calebstew.Strata.Permissions` (`GetNameOwner`).

Errors are `art.calebstew.Strata.Permissions1.Error.` followed by:

- `UnknownApp`: the app id is not the caller's.
- `Invalid`: no items, more than 16, an id given twice, an id that is not `[a-z0-9-]` (at most 32 characters; a tile's is `tiles:` and then such an id), more than 4 tiles, or options over 4 KiB.
- `InUse`: the app already has a card up.
- `TooMany`: eight apps already have a card waiting.
- `Unavailable`: strata-core could not reach the permission store.

## The permissions

`Known` returns the ids this strata can ask for:

| Id | The grant | Its own card |
|---|---|---|
| `projects` | [Projects1](external-projects.md#approval) | "Let <App> see your projects?" |
| `attention` | the urgent pulse of a [badge](external-badges.md#urgent-needs-your-approval-once) | "Let <App> ask for your attention?" |
| `commands` | [palette commands](external-commands.md#approval) | "Add commands to the palette?" |
| `share` | [share targets](external-share.md#approval), listed in a capture's Send to… | "Let <App> receive what you share?" |
| `camera` | the Camera portal | the portal's: "Allow <App> to Use the Camera?" |
| `screenshot` | the Screenshot portal, for one taken without you choosing it | the portal's: "Allow <App> to Take Screenshots?" |
| `tiles` | [overlay tiles](external-tiles.md#approval), each asked for as `tiles:<tile-id>` | "Add a tile to the overlay?" |

### Overlay tiles

A tile's grant is one per tile, so `tiles` in `Known` means that this strata takes `tiles:<tile-id>` items: `tiles:sync` asks for the tile the app will register as `sync`. A request holds at most 4, as many tiles as an app may have. `tiles` on its own is not an item (`unsupported`, `unknown`). A strata without `tiles` in `Known` refuses the whole request as `Invalid` for an id with a `:`, so check `Known` first.

The app describes each tile in the option `tiles`, an `a{sa{sv}}` from tile id to:

| Key | Type | |
|---|---|---|
| `kind` | s | Required. `toggle`, `menu`, `button`, `text` or `slider`, as for [`Register`](external-tiles.md) |
| `label` | s | The tile's label, plain text cut to 24 characters. Without one the card shows the tile id, as the tile's own card does |
| `menu` | b | The toggle will have `items`. Default `false`; it changes nothing for the other kinds |

The row reads as the tile's own card does: "Overlay tile “Sync”", "Toggle with a menu". There is no room for a description in the app's words. The label is stored with the answer, for the palette's Permissions mode.

A tile with no entry in `tiles`, without a known `kind`, or with one of these keys of the wrong type comes back `unsupported` with the reason `invalid`, whatever Nix or the store say. The other items are asked for as usual. Unknown keys, and entries for tiles not asked for, are ignored.

The answer is for the tile id: as with the tile's own card, a tile that registers later with another label or kind is not asked about again.

### The portals' permissions

`camera` and `screenshot` are xdg-desktop-portal's. The card stores the answer where the portal keeps its own, and an approved app then calls the portal as usual and gets its answer without a card. strata asks for them only where the portal would read that answer:

| The app | `camera` | `screenshot` |
|---|---|---|
| A Flatpak | asked | asked |
| A Flatpak with `--device=all` | `unsupported`, `direct` | asked |
| Not sandboxed, in a systemd unit named for it, with a `<app-id>.desktop` whose program is installed | asked | asked |
| Not sandboxed, with the app id registered with the portal, once strata has seen it ([below](#an-id-registered-with-the-portal)) | asked | asked |
| Not sandboxed, known only by its bus name | `unsupported`, `unidentified` | `unsupported`, `unidentified` |

This is settled first, whatever Nix or the store say. An app that gets `unsupported` can still use the portal, which asks on its own card.

- **The unit.** Owning a bus name is enough for strata's own permissions, but says nothing to the portal, which reads a host app's id off its unit: `app-<app-id>-<random>.scope` or `app-<app-id>.service`, with `-` in the id written `\x2d` ([How to name a service's unit](external-tiles.md#a-services-unit)). strata's launcher starts apps in such a unit. From a terminal: `systemd-run --user --scope --unit=app-org.example.Tracker-1.scope tracker`.
- **`org.freedesktop.host.portal.Registry`.** An id registered with the portal itself comes before the unit's, for the portal and here, once strata has seen it: [An id registered with the portal](#an-id-registered-with-the-portal).
- **`--device=all`** gives a Flatpak the camera without the portal, so denying it here would stop nothing. One that has it on a condition (`--device-if=all:…`) is treated the same.
- **Ask every time.** When you set one to ask in the palette's Permissions mode, it is left off the card (`pending`, reason `ask`), and the portal keeps asking.
- **The portal's card.** If the portal is already asking for the same permission, its card stays up, and its answer replaces the one given here.

This spares cards. It is not a security boundary for an app outside a sandbox, which can open the camera, name its own unit or write to the permission store itself. [App permissions](permissions.md) has the whole model.

The other portals' permissions are not asked for here. A Flatpak that asks to run in the background, for one, is allowed by the portal without a card unless you said otherwise, so there is nothing to spare.

#### An id registered with the portal

An app outside a sandbox can tell the portal its id with `org.freedesktop.host.portal.Registry`, as GTK 4 and Qt 6 can. The portal has no way to ask for that id, so strata learns it from the portal's calls to strata: one that has a request handle, such as a file dialog or a screenshot, carries it with the app's connection. A notification or a setting read has no handle and tells strata nothing. Until then strata goes by the unit, so an app without one gets `unidentified`, and one that registered another id than its unit's is asked about here though the portal does not read the answer.

To be sure strata knows, make a portal call that shows nothing before `Request`:

1. `Register` the app id with `org.freedesktop.host.portal.Registry`, before any other portal call on the connection.
2. Call `CreateMonitor` on `org.freedesktop.portal.Inhibit` and wait for its `Response`. Close the session it returns if you have no use for it.
3. Call `Permissions1.Request`, on the same connection. The app must still own the bus name or run in the unit ([Who the app is](#who-the-app-is)).

What strata learned holds for that connection, until the portal or strata-core restarts. A restarted portal has forgotten the registration as well. The portal's documentation expects to deprecate the interface in favour of units, so name the unit if you can.

## Who the app is

`app_id` is checked as `Register` checks it on the other services: a Flatpak names its own id, and anything else owns the well-known bus name equal to the app id, or runs in a systemd unit named for it. A Snap is refused. See [Who the app is](external-tiles.md#who-the-app-is). An item's id names no app, so an app can only ask for its own permissions.

## The card

`Request` shows one card, "Let <App> use these?", with a row for each item still to ask about. A row has the grant's name and its own card's lines word for word (a Flatpak's `projects` row leaves out the terminal, as its own card does, and a `share` row lists the targets the app has set, if it set any). For an app outside a sandbox, the `projects`, `camera` and `screenshot` rows add "Not enforced if denied" ([What a "no" is worth](permissions.md#what-a-no-is-worth)). Every row starts ticked. The grants the app already has are listed below them, locked, as "Allowed" or "Set in Nix".

- **Allow N** stores `yes` for the ticked rows. An unticked row stores nothing and stays pending: its own card (for `camera` and `screenshot`, the portal's) asks when the app first uses that surface.
- **Deny all** stores `no` for every row. A denied grant is never asked again, by this card or its own: the portal then refuses the camera and screenshots without asking.
- **Not now**, and Esc, store nothing. Until strata-core restarts, the app's next `Request` shows no card and answers `pending` (reason `dismissed`), so an app cannot keep putting the card back. The surfaces' own cards still ask as usual.

Space ticks a row, Tab and the arrows move, and Enter allows only 500 ms after the card appears. Esc is Not now, not Deny as on the single cards: one key must not deny several things for good.

A card that no shell showed stores nothing either (reason `unshown`), and the next `Request` asks again. A card goes, storing nothing, when the app leaves the bus. If another answer comes in while the card is up (the grant's own card, or Permissions mode), it stands: the card stores only what is still unanswered when you answer it.

## The answer

`Request` returns at once: `request` is the card's number, or 0 when there is no card (nothing left to ask, or the app was put off), and `results` holds each item as it is now. Once the card goes, `Answered(request, results)` brings every item again, final. Each item is a dictionary:

| Key | Type | |
|---|---|---|
| `result` | s | `approved`, `denied`, `pending` or `unsupported` |
| `reason` | s | When it says more: `nix`, `stored` (answered before, or elsewhere while the card was up), `asking` (on the card now), `dismissed`, `unshown`, `unticked`, `unknown` (an id this strata does not know), `invalid` (a tile [not described properly](#overlay-tiles)), `sandboxed` (a grant a Flatpak may not have), `unidentified` and `direct` (see [the portals' permissions](#the-portals-permissions)), `ask` (you chose to be asked every time), `store` (the store did not answer). Absent for an answer given on the card. |
| `omitted` | as | The lines of the grant this app does not get: `["terminal"]` for a Flatpak's `projects`. Absent when none. |

The surfaces hear the store change as well. An app that has already registered with one gets its usual `Approval` signal there, and that surface's own card goes away. An app that registers later finds the answer at `Register`.

**Set in Nix.** An answer in `programs.strata.permissions.projects`, `.attention`, `.commands`, `.share`, `.camera`, `.screenshot` or `.tiles` comes first ([App permissions](configuration.md#app-permissions)), and so does a tile placed with `programs.strata.overlay.tiles` or `.sliders`, which is allowed. `true` is listed locked as "Set in Nix", `false` is left off the card, and the card never writes either to the store.

## Compatibility

`Permissions1` only grows (`camera`, `screenshot` and `tiles` came later, so check `Known`). A later strata can add ids, result keys, reasons and options. An app ignores keys it doesn't know, and an id this strata doesn't know comes back `unsupported` without failing the request. A change that would break an app ships as `Permissions2`, served beside `Permissions1` for at least one release.

## From Python

```python
# pip install dbus-next
import asyncio
from dbus_next.aio import MessageBus
from dbus_next import Message, MessageType, Variant

NAME, PATH, IFACE = "art.calebstew.Strata.Permissions", "/art/calebstew/Strata/Permissions", "art.calebstew.Strata.Permissions1"
APP = "org.example.Tracker"

async def main():
    bus = await MessageBus().connect()
    await bus.request_name(APP)          # the app id is a name we own
    owner = (await bus.call(Message(destination="org.freedesktop.DBus", path="/org/freedesktop/DBus",
                                    interface="org.freedesktop.DBus", member="GetNameOwner",
                                    signature="s", body=[NAME]))).body[0]
    done = asyncio.get_running_loop().create_future()

    def show(results):
        for item, r in results.items():
            print(item, r["result"].value, r.get("reason", Variant("s", "")).value)

    def handler(msg):
        if msg.message_type == MessageType.SIGNAL and msg.sender == owner and msg.member == "Answered":
            show(msg.body[1])
            done.set_result(None)
    bus.add_message_handler(handler)

    reply = await bus.call(Message(destination=NAME, path=PATH, interface=IFACE, member="Request",
                                   signature="sasa{sv}", body=[APP, ["projects", "attention"], {}]))
    if reply.message_type == MessageType.ERROR:
        raise RuntimeError(f"{reply.error_name}: {reply.body}")
    request, results = reply.body
    show(results)
    if request:
        await done                        # the card's answer

asyncio.run(main())
```

To ask for a tile as well, once `Known` lists `tiles`:

```python
items = ["projects", "tiles:sync"]
options = {"tiles": Variant("a{sa{sv}}", {
    "sync": {"label": Variant("s", "Sync"), "kind": Variant("s", "toggle"), "menu": Variant("b", True)},
})}
```
