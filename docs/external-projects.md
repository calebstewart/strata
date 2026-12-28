# External projects

An app can read strata's projects over D-Bus (#554): what they are, which one is in front, and when either changes. An editor can open the folder of the project you are in. A time tracker can follow the project in front. A CI or GitHub tool can show the repositories you work on. Reading needs your approval, once per app, on a card strata shows. This page is the contract the app writes against.

## The service

| | |
|---|---|
| Bus | the session bus |
| Name | `art.calebstew.Strata.Projects` |
| Path | `/art/calebstew/Strata/Projects` |
| Interface | `art.calebstew.Strata.Projects1` |

A Flatpak needs `--talk-name=art.calebstew.Strata.Projects` in its `finish-args`.

```xml
<interface name="art.calebstew.Strata.Projects1">
  <property name="Version" type="u" access="read"/>         <!-- 1 -->
  <method name="Register">
    <arg name="app_id"   type="s" direction="in"/>
    <arg name="approval" type="s" direction="out"/>        <!-- approved | pending | denied -->
  </method>
  <method name="List">
    <arg name="projects" type="aa{sv}" direction="out"/>
  </method>
  <method name="Active">
    <arg name="project"  type="s" direction="out"/>        <!-- an id, or "" -->
  </method>
  <signal name="Approval">        <!-- to the app's connection only -->
    <arg name="approval" type="s"/>
  </signal>
  <signal name="ProjectsChanged"> <!-- to approved apps' connections only -->
    <arg name="projects" type="aa{sv}"/>
  </signal>
  <signal name="ActiveChanged">   <!-- to approved apps' connections only -->
    <arg name="project" type="s"/>
  </signal>
</interface>
```

The app calls strata, and strata answers with signals sent to the app's connection only. strata never calls the app. Any peer on the bus can send the app a signal, so check that a signal's sender is the owner of `art.calebstew.Strata.Projects` (`GetNameOwner`, again after it changes).

Errors are `art.calebstew.Strata.Projects1.Error.` followed by:

- `UnknownApp`: the app id is not the caller's.
- `InUse`: another live connection is registered as that app id, or this connection is registered as another one.
- `NotRegistered`: the connection has not called `Register` yet.
- `NotApproved`: the app is pending or denied.
- `TooMany`: eight apps already wait for an answer.

## Compatibility

`Projects1` only grows. A later strata can add methods, signals and keys. An app ignores keys it doesn't know. A method this strata doesn't have fails with `org.freedesktop.DBus.Error.UnknownMethod`. Nothing is removed or changes meaning. A change that would break an app ships as `Projects2`, served beside `Projects1` for at least one release.

## Who the app is

`Register` names the app id, once per connection. strata checks it against the calling connection by the same rules as for tiles and commands: a Flatpak names its own id, and anything else owns the well-known bus name equal to the app id, or runs in a systemd unit named for it. See [Who the app is](external-tiles.md#who-the-app-is). A connection has one app id, and an app id has one connection. A connection registered as an app id frees it when it leaves the bus, so the app's next connection can register again. Calling `Register` again on the same connection returns the approval as it is now.

## Approval

The first time an app registers, `Register` returns `pending` and strata shows the Access card, "Let <App> see your projects?", with Allow and Deny. Esc denies. The answer is stored in the XDG permission store, in table `strata-projects`, under the id `projects`, with the app id as the app and the value `["yes"]` or `["no"]`. The app hears it as `Approval("approved")` or `Approval("denied")`. A denied app never asks again.

A card that no shell showed is no answer: the app asks again at its next `Register`. A store that doesn't answer leaves the app pending and shows no card.

The card also lists what later versions of Projects1 let an app do under the same grant: bring a project to the front when you click something of the app's, put its own windows in a project, add its folders to the file chooser, and open a terminal in a project. The terminal line is left out for a Flatpak, which will not be allowed to.

In the palette's Permissions mode, Tab denies an allowed app (`Approval("denied")`), and its signals stop at once. Shift+Delete forgets the answer, so the app asks again (`Approval("pending")`, and the card). `flatpak permission-reset <app-id>` forgets it too. The row reads "<App> · Projects".

**Set in Nix.** `programs.strata.permissions.projects."<app-id>" = true;` approves the app with no card, and `false` denies it. The answer is held in memory and never written to the permission store. Permissions mode lists it as "set in Nix", and Tab and Shift+Delete do nothing to it. See [App permissions](configuration.md#app-permissions).

## The projects

`List` returns every project, each a dictionary:

| Key | Type | Meaning |
|---|---|---|
| `id` | s | Opaque: compare it, don't parse it. Stable while the project exists. A project that is forgotten and added again gets a new one. |
| `name` | s | The display name, which the user can change. At most 64 characters, plain text. |
| `path` | s | The repository's absolute path. |
| `open` | b | Its windows are on its workspace, not put away. |
| `active` | b | It is the one in front (as `Active` says). |
| `home` | b | The Home project: your home directory, on the numbered workspaces. It is never closed and has no colour. |
| `color` | s | `#rrggbb`, the project's colour in strata's theme. Absent while it is closed, and for Home. |
| `last-opened` | x | Unix seconds. Absent if it was never opened. |

Open projects come first, then the most recently opened. There are at most 256. The workspace, the monitor, the windows and anything else strata keeps about a project are not part of the contract.

`Active` returns the id of the project on the focused workspace, or `""` when there is none: while strata is not connected to Hyprland, or on a workspace no project owns.

## Signals

An approved app hears:

- `ActiveChanged(id)` when the project in front changes, as `Active` would return it;
- `ProjectsChanged(projects)` when anything in the list changes, with the whole list as `List` would return it: a project opened, closed, renamed, added or forgotten, or a colour after a theme reload.

Each goes out at most ten times a second, and only when what it says changed. A pending or denied app hears neither, and neither does a connection that never registered. Read `List` and `Active` once after `Approval("approved")`: the signals say only what changes after that.

## From Python

```python
# pip install dbus-next  (or use your desktop's bindings)
import asyncio
from dbus_next.aio import MessageBus
from dbus_next import Message, MessageType

NAME, PATH, IFACE = "art.calebstew.Strata.Projects", "/art/calebstew/Strata/Projects", "art.calebstew.Strata.Projects1"
APP = "org.example.Tracker"

async def call(bus, member, sig="", body=()):
    reply = await bus.call(Message(destination=NAME, path=PATH, interface=IFACE,
                                   member=member, signature=sig, body=list(body)))
    if reply.message_type == MessageType.ERROR:
        raise RuntimeError(f"{reply.error_name}: {reply.body}")
    return reply.body

def names(projects):
    return {p["id"].value: p["name"].value for p in projects}

async def main():
    bus = await MessageBus().connect()
    await bus.request_name(APP)          # the app id is a name we own
    # Believe only strata's own signals: any peer can send us one.
    owner = (await bus.call(Message(destination="org.freedesktop.DBus", path="/org/freedesktop/DBus",
                                    interface="org.freedesktop.DBus", member="GetNameOwner",
                                    signature="s", body=[NAME]))).body[0]
    known = {}

    async def read():
        known.update(names((await call(bus, "List"))[0]))
        print("in front:", known.get((await call(bus, "Active"))[0], "none"))

    def handler(msg):
        if msg.message_type != MessageType.SIGNAL or msg.sender != owner or msg.interface != IFACE:
            return
        if msg.member == "Approval" and msg.body[0] == "approved":
            asyncio.ensure_future(read())
        elif msg.member == "ProjectsChanged":
            known.clear()
            known.update(names(msg.body[0]))
        elif msg.member == "ActiveChanged":
            print("in front:", known.get(msg.body[0], "none"))
    bus.add_message_handler(handler)

    approval = (await call(bus, "Register", "s", [APP]))[0]
    print("approval:", approval)
    if approval == "approved":
        await read()
    await asyncio.get_running_loop().create_future()   # run until stopped

asyncio.run(main())
```
