# App permissions

How strata and the desktop portals tell apps apart, what each asks you, where the answer is kept, and what a "no" is worth. The portals' side is checked against xdg-desktop-portal 1.22.1's source, the version strata pins. For the palette's list see [Permissions](usage.md#permissions), for answers set in Nix [App permissions](configuration.md#app-permissions), for how an app talks to strata [External tiles](external-tiles.md#who-the-app-is) and its siblings.

**The rule.** strata follows the portal spec and its frontend. Where it differs, the reason is [written down here](#where-strata-differs).

## How an app gets its id

Every answer is kept under an app id. For a sandboxed app the sandbox says what the id is. For a host app (one outside a sandbox) it is whatever the app, or what started it, arranged.

| The app | How the portal finds its id | The id |
|---|---|---|
| **Flatpak** | `.flatpak-info` in the caller's root, which the app cannot change | `org.gnome.Maps`, proven |
| **Snap** | `/snap.` in its cgroup, then `snap routine portal-info` | `snap.spotify`, proven (read from source, not tested) |
| **Host app with an id** | The id it registered itself (`org.freedesktop.host.portal.Registry`), else the one its systemd unit is named for. Either way `<id>.desktop` must exist | `discord`, claimed |
| **Any other host app** | Nothing matched | the empty id, which all of them share |

The unit is the outermost one under your user manager, named by [systemd's convention](https://systemd.io/DESKTOP_ENVIRONMENTS/#xdg-standardization-for-applications): `app-<id>-<random>.scope` or `app-<id>.service`, with an optional launcher part before the id and `-` inside the id written `\x2d`. strata starts apps in such units.

- **From a terminal**, a program is in the terminal's unit. Under a terminal strata started, the portal takes it for the terminal. Under tmux, which makes units of its own, it has no id.
- **An app can register an id itself.** GTK 4, Qt 6, Firefox and Chromium all contain the call. The portal has no way to ask for that id, so strata learns it from a call with a request handle that the portal passes on to it for the app's connection, and only [Permissions1](external-permissions.md#an-id-registered-with-the-portal) uses it. The portal's documentation expects to deprecate the interface.
- **Chromium moves itself** to a unit it names, `app-org.chromium.Chromium-<pid>.scope`, or `app-com.google.Chrome-<pid>.scope` in Chrome. So strata's research browser is `com.google.Chrome` or Chromium to the portals, whatever its window class. An app built on Chromium inherits the name unless it changes it. With no `org.chromium.Chromium.desktop` installed, that leaves it with no id: Spotify is one. Electron uses the app's own name since version 41 ([electron#49988](https://github.com/electron/electron/pull/49988)), and Brave still has the wrong one ([brave-browser#62542](https://github.com/brave/brave-browser/issues/62542)).

### Which id an app has

`strata permissions whoami <pid|window>` shows what the portal finds for a running app: its unit, the id read from it, whether the portal can use that id's desktop entry, and the key for [`programs.strata.permissions`](configuration.md#app-permissions). Take a window's address from `strata window list`.

```
$ strata permissions whoami 0x617246227ca0
pid            699040
window         0x617246227ca0 spotify
runs as        a host app (outside a sandbox)
unit           app-org.chromium.Chromium-699040.scope
unit's id      org.chromium.Chromium
desktop entry  org.chromium.Chromium.desktop: none the portal can use (missing, hidden, or its program is not there)
portal's id    none: it shares the answers of "Unidentified apps"
Nix key        none for the portals' permissions

An app can register another id with the portal itself, which this command does not show.
```

- **For a program in a terminal**, give its own pid. A window's is the terminal's, and under tmux the two are in different units.
- **For strata's own kinds** (`tiles`, `commands`, `attention`, `projects`, `share`), the key is the id the app states ([below](#stratas-own-services)), which may differ from the portal's.
- **For a Snap**, strata doesn't know the name. `snap routine portal-info <pid>` prints it, and the id is `snap.<name>`.
- **An X11 window** carries a pid the app gave. When that may be a pid inside a Flatpak's sandbox, the command says so and asks for the pid.

### strata's own services

Tiles, palette commands, badges, Projects1, Share1 and Permissions1 take the id the app states, and check it:

- **A Flatpak** must state its own.
- **A host app** must own the bus name equal to the id, or run in a unit named for it. strata reads the unit exactly as the portal does.
- **A Snap** is refused (`UnknownApp`).
- **A caller strata can't look at** is refused too (`UnknownApp`): the process that opened the bus connection has exited, or it has closed its `/proc/<pid>/root` to other processes. It could be a sandboxed app that handed its connection on, so it isn't taken for a host app. The portal refuses it as well.

There is no anonymous app here: a claim that doesn't hold is refused.

## What a "no" is worth

- **Enforced.** The app is sandboxed and the portal is its way in, so "denied" means it can't. The exception is a sandbox built with a hole, such as `--device=all` for the camera, or its own access to the notification service.
- **Advisory.** The app is a host app. It runs as you: it can open the camera, name its own unit, take another id, or rewrite the permission store. "Denied" holds only while it asks. **Host apps are not a security boundary**, for the portals or for strata.
- **Held by strata.** The thing is strata's own to give: a tile, a palette row, a badge's pulse, a share target. A denied id gets none, sandboxed or not. A host app could come back under another id, and you would be asked about that one.

The palette's Permissions mode marks a denied host app "not enforced" for the portals' permissions and for Projects (an app that runs as you can find your folders itself). It goes by what is installed now: an id counts as sandboxed when it is an installed Flatpak or starts with `snap.`, and no host app has the same id. An app it can't find is marked too, which claims less rather than more. It does not look for holes in a sandbox.

The card says it before you answer: "Not enforced if denied", for the same permissions and the same apps. The portal hands strata only the app's id, so its cards go by what is installed too. strata's own services know who is calling, and go by that.

## Every permission

"Asked" is asked once, on strata's card, and remembered under the app's id. All unidentified host apps share one answer.

### The portals'

| | Flatpak | Host app with an id | Host app without | Snap |
|---|---|---|---|---|
| **Camera** | asked | asked, advisory | asked, one answer for all, advisory | as Flatpak |
| **Screenshot** you didn't pick yourself | asked | asked, advisory | asked, one answer for all, advisory | as Flatpak |
| **Location** | asked | never asked; the portal records `EXACT` anyway | the same | asked |
| **Background** | allowed unasked; a "no" ends it | always allowed, the store is not read | the same | allowed unasked; a "no" refuses the request, and it isn't watched after |
| **Notifications** | allowed unasked; a "no" holds | the same, advisory | the same, one answer for all | as Flatpak |
| **Inhibit, GameMode, realtime** | not asked; a stored limit holds | the same, advisory | the same, one answer for all | as Flatpak |
| **Global shortcuts** | strata's card, kept by id | strata's card, kept by id | refused by the portal: "An app id is required" | strata's card, kept by id |
| **Sharing again without asking** (restore tokens) | kept by token and id | the same | under the empty id, but each token is one app's | as Flatpak |
| **Microphone, speakers** | no portal asks for or reads these | | | |
| **Wallpaper** | strata offers no such portal | | | |
| **USB, remote desktop** | no backend among those strata installs; listed only if an entry exists | | | |

**Location** for host apps goes to GeoClue, which cannot tell them apart and lets them through. When one uses the Location portal, the portal stores an answer nobody gave. Permissions mode shows it as "used", "never asked", and revoking it changes nothing. The overlay's Location tile turns the location off for every app at once.

### strata's

| | Flatpak | Host app | Snap |
|---|---|---|---|
| **[Tiles](external-tiles.md), [commands](external-commands.md), [share targets](external-share.md), [a badge's pulse](external-badges.md)** | asked, for its own id | asked; held by strata | refused |
| **[Projects1](external-projects.md)** | asked; no terminal | asked, terminal included; advisory | refused |
| **[Several at once](external-permissions.md)** | everything | camera and screenshot only when the portal knows it by that id: from its unit, or registered and seen by strata | refused |

## Where strata differs

Each of these is deliberate.

- **Owning the bus name is enough for strata's services**, though it says nothing to the portal. A script has no unit of its own, and requiring one would end the one-line `strata tile`. Only one process can hold a name, so it is a better claim than the portal's own Registry, where an app just states its id. It adds no security for a host app; neither does the portal's rule.
- **No desktop entry is needed for strata's services.** A script's tile has none, and strata has its label from the app.
- **Snaps are refused by strata's services.** Checking which Snap is asking takes `snap routine portal-info` and a system with snapd to test on. Taken for a host app, an approved Snap could open a terminal outside its sandbox. A script run from a classic Snap's terminal is refused with it, unless [started in its own unit](external-tiles.md#who-the-app-is). The portals serve Snaps as usual.
- **Only host apps get Projects1's terminal.** A host app can start one anyway. For a Flatpak it would be a way out of the sandbox.
- **A browser may badge its own web apps** ([how](external-badges.md#whose-badge-it-is)), matched by its program, because the web app has no process of its own.
- **There is no wallpaper portal.** The gtk backend writes a GNOME setting nothing reads on Hyprland, so "Set as wallpaper" would seem to work and do nothing.
- **Nix cannot answer for the empty id.** That would allow or deny every unidentified app at once.
- **strata does not stand in for `org.chromium.Chromium`.** A desktop entry of that name would give every such app one shared, wrong identity, and one answer.
- **An app installed both as a Flatpak and on the host shares one answer**, as upstream. Permissions mode marks its "no" as not enforced, since it does not bind the host one.
- **strata still accepts a shortcuts session with no id**, for the length of the session, though this version of the portal never sends one. The code stays for a version that does.

## Stored answers

Answers are kept by app id, and nothing here rewrites, moves or deletes one.

- **An app that changes its id is asked again.** The old answer stays listed under the old id until you forget it, and is not carried over, so nothing is allowed that you weren't asked about.
- **Renaming a service's unit keeps its strata answers**, as they are kept under the id the app states.
- **A Snap's old answers to strata's services** stay listed and are not used.

## How GNOME and KDE show it

| | GNOME Settings 51 | KDE 6.8 | strata |
|---|---|---|---|
| Host apps' portal answers | not shown | mostly shown only where there is one | shown where there is one |
| Says they aren't enforced | a banner on each host app's page | no such wording found | on the card, and on the denied row |
| The empty id | not shown | not found | "Unidentified apps" |
