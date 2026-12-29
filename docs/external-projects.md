# External projects

An app can read strata's projects over D-Bus (#554): what they are, which one is in front, and when either changes. It can also do a few things in a project: bring it to the front when you click something of the app's, put its own windows in it, open a terminal in it, and add folders to its places in the file chooser. An editor can open the folder of the project you are in, and its window lands on that project's workspace. A time tracker can follow the project in front. A CI tool can open a terminal on a failing build. All of it needs your approval, once per app, on a card strata shows. This page is the contract the app writes against.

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
  <method name="Show">
    <arg name="project" type="s"     direction="in"/>
    <arg name="options" type="a{sv}" direction="in"/>      <!-- activation-token: s, pid: u -->
  </method>
  <method name="PlaceWindow">
    <arg name="project" type="s"     direction="in"/>
    <arg name="window"  type="a{sv}" direction="in"/>      <!-- title: s | app-id: s, pid: u -->
    <arg name="placed"  type="s"     direction="out"/>     <!-- placed | waiting -->
  </method>
  <method name="OpenTerminal">
    <arg name="project" type="s"     direction="in"/>
    <arg name="cwd"     type="s"     direction="in"/>      <!-- "": the project's folder -->
    <arg name="argv"    type="as"    direction="in"/>      <!-- []: your shell -->
    <arg name="options" type="a{sv}" direction="in"/>      <!-- activation-token: s -->
  </method>
  <method name="SetPlaces">
    <arg name="project" type="s"      direction="in"/>
    <arg name="places"  type="aa{sv}" direction="in"/>     <!-- path: s, label: s; [] clears -->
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
- `TooMany`: eight apps already wait for an answer, the app already waits for eight windows, or more than 16 places.
- `NoSuchProject`: no project has that id.
- `NotYours`: the `pid` given is not the app's.
- `NotNow`: `Show` without your click (see [Your click](#your-click)).
- `Sandboxed`: `OpenTerminal` from a Flatpak.
- `Invalid`: a key, type, path or size strata does not take (an options dictionary is at most 4 KiB).
- `Unavailable`: strata-core could not do it now (no Hyprland, say).

## Compatibility

`Projects1` only grows. A later strata can add methods, signals and keys. An app ignores keys it doesn't know. A method this strata doesn't have fails with `org.freedesktop.DBus.Error.UnknownMethod`. Nothing is removed or changes meaning. A change that would break an app ships as `Projects2`, served beside `Projects1` for at least one release.

## Who the app is

`Register` names the app id, once per connection. strata checks it against the calling connection by the same rules as for tiles and commands: a Flatpak names its own id, and anything else owns the well-known bus name equal to the app id, or runs in a systemd unit named for it. See [Who the app is](external-tiles.md#who-the-app-is). A connection has one app id, and an app id has one connection. A connection registered as an app id frees it when it leaves the bus, so the app's next connection can register again. Calling `Register` again on the same connection returns the approval as it is now.

## Approval

The first time an app registers, `Register` returns `pending` and strata shows the Access card, "Let <App> see your projects?", with Allow and Deny. Esc denies. The answer is stored in the XDG permission store, in table `strata-projects`, under the id `projects`, with the app id as the app and the value `["yes"]` or `["no"]`. The app hears it as `Approval("approved")` or `Approval("denied")`. A denied app never asks again.

A card that no shell showed is no answer: the app asks again at its next `Register`. A store that doesn't answer leaves the app pending and shows no card.

The card lists everything the grant allows: reading the projects, bringing one to the front when you click something of the app's, putting its own windows in a project and adding its folders to the file chooser, and opening a terminal in a project. The terminal line is left out for a Flatpak, which may not. For an app outside a sandbox the card adds "Not enforced if denied": it runs as you, so it can find your folders itself.

In the palette's Permissions mode, Tab denies an allowed app (`Approval("denied")`): its signals stop at once, its places leave the chooser, and the windows it waits for are no longer placed. Shift+Delete forgets the answer, so the app asks again (`Approval("pending")`, and the card). `flatpak permission-reset <app-id>` forgets it too. The row reads "<App> · Projects".

**Ahead, with others.** An app can ask for this grant at startup, together with its others, on one card: see [External permissions](external-permissions.md). It is the same grant, stored in the same place, and `Approval` comes as usual.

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

## Your click

`Show` switches what you are looking at, and so does `OpenTerminal` in a project that is not in front. An app may do that only when you just asked for it, which strata knows in one of two ways:

- **An activation token** strata gave the app in the last 10 seconds: when you click its notification, the notification portal hands it one (`activation-token` in `ActionInvoked`'s platform data). Pass it as the `activation-token` option. A token is good once, and only for the app it was made for.
- **The app's own window has focus**: the focused window's process is the app's, by the rules of [PlaceWindow](#placewindow).

Without either, `Show` fails with `NotNow`, and `OpenTerminal` still opens the terminal, but in its project, without switching to it.

## Show

`Show(project, options)` brings the project to the front, as opening it from the palette does: a closed one opens, with its terminals. With the `pid` option (`u`), strata first looks for the scratch terminal that pid runs in (a command started in it, or that command's descendants), and shows that instead when it finds one. The pid need not be the app's: an agent started in a scratch terminal is not its host's child.

## PlaceWindow

`PlaceWindow(project, window)` moves the app's own window to the project's workspace, or to where its windows wait while it is closed. `window` names it by `title` (the title it mapped with) or `app-id` (its Wayland app id, Hyprland's class), or both, and perhaps by `pid`. A window is the app's when its process is the one that called, or a descendant of it, or runs in the same Flatpak, or (for an app outside a sandbox) in the app's own systemd app unit, one named for its app id. An app that registered because it owns its bus name, but runs in another program's unit (a script started from a terminal), counts only its own process tree. strata never moves a window it cannot prove is the app's, and a `pid` that is not the app's fails with `NotYours`.

- **Mapped already:** every matching window of the app's moves now, and the answer is `placed`.
- **Not yet:** strata waits up to 10 seconds for the first matching window of the app's to map, moves it then, and the answer is `waiting`. Call it before you show the window, and it never appears elsewhere first. An app waits for at most eight windows at once.

A window is moved once, without following it: you can move it elsewhere afterwards, and focus stays where it is (a window that took focus as it mapped keeps it). Home has no workspace of its own, so a window cannot be placed there (`Invalid`).

## OpenTerminal

`OpenTerminal(project, cwd, argv, options)` opens your terminal in the project, as one of its own: it is saved and restored with the project's other terminals. `cwd` is an absolute folder (`""`: the project's folder), and `argv` the command it runs (`[]`: your shell). Once the command exits, the terminal stays open in a shell. At most 64 arguments and 16 KiB, with no control characters in them or in `cwd`. No environment is passed. A Flatpak gets `Sandboxed`: running commands outside its sandbox is what the sandbox is for.

With [your click](#your-click), strata switches to the project (opening it if it is closed). Without it, Hyprland starts the terminal with a rule that maps it on the project's workspace, or with its windows that wait while it is closed, without showing it: you stay where you are, and your typing stays where it was.

## SetPlaces

`SetPlaces(project, places)` adds folders to the project's places in the file chooser: a build folder, a worktree, a checkout of the docs. Each place is a dictionary with `path` (an absolute, existing folder, not `/` and not your home folder itself) and `label` (plain text, at most 32 characters; by default the folder's name). An app has at most 16 a project, and each call sends the whole set; `[]` clears it.

In the chooser's Places, an app's place follows the project's own entries as "<project> · <label>", with the app's name beside it. A place gives the app nothing: what you choose goes to the app that opened the chooser. The places last as long as the app's connection, so an app sets them again when it starts.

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
