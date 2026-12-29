# strata on macOS: design

Status: **draft**. Projects work from the command line. The rest is not built. Progress is tracked in [#601](https://github.com/calebstewart/strata/issues/601).

## Goal

A calm macOS desktop for someone who lives in a terminal and a browser and runs coding agents all day. It shares its goals, its socket protocol and its agent code with strata's Hyprland desktop ([design](../design.md)), but its surfaces are designed for macOS from scratch. Below, *the Linux desktop* is that one, and *strata* is the macOS version.

It targets one machine: a Mac with two external monitors, deployed with nix-darwin and home-manager.

## Principles

1. **Projects, plus a few spaces.** A project is a git repo with its own workspace, terminals and agents. Switching project switches all of them. *Comms* and *research* are spaces that belong to no project.
2. **Every pixel is content.** No gaps and no bar, including the macOS menu bar. Status is a 3px colour-only line, and detail appears only on request.
3. **One search for everything.** A single palette opens apps, projects, windows, agents and system actions. It replaces Raycast.
4. **Agents are managed, not watched.** strata hosts the agents: you start, answer and review them in strata, not in a terminal. You look at one only when it is blocked, finished or failed.
5. **Calm, then expressive.** Blur and motion appear only on temporary overlays.
6. **Ask macOS for as little as possible.** The one privacy permission a core feature needs is to control Ghostty, for opening a project's terminal. If macOS already does something well, strata leaves it alone.

Projects and agents carry equal weight: v1 is not done until both work.

## Architecture

```mermaid
flowchart TB
    app["Strata.app (Swift)<br/>agent windows · inbox · review<br/>palette · overlay · status line"]
    core["strata-core-macos (Rust)<br/>projects · agents · worktrees · requests<br/>sqlite"]
    cli["strata CLI (Rust)"]
    host["agent host (Python)<br/>Agent SDK → claude"]
    aerospace["AeroSpace"]

    app <-->|"JSON-RPC over a unix socket, state stream"| core
    cli <--> core
    core <-->|"agent sessions"| host
    core -->|"commands and queries"| aerospace
    aerospace -->|"callbacks run the CLI"| cli
```

| Decision | Why |
|---|---|
| **A Rust daemon owns all state**, in sqlite. The app only draws the state stream | The app can crash or restart without losing anything, and the CLI and agent host use the same API |
| **A native Swift app for every surface** | Non-activating panels, system materials and global hotkeys are AppKit features |
| **What both desktops need is shared** | `strata-base` (socket server, state stream, database, projects), `strata-agents`, the `strata` CLI and the agent host serve both. `strata-core-macos` is small, and holds what is specific to this system |
| **AeroSpace manages windows** | It already handles the Accessibility API, multiple monitors and the lack of a public Spaces API, and it is already in use here |
| **Window management sits behind one Rust trait** | AeroSpace is in beta. Its commands and output formats stay in one module, and a replacement stays possible |
| **A separate Python process hosts the agents** through the Agent SDK | The SDK has no Rust version, nixpkgs packages the Python one for macOS, and agents keep running when the app or daemon restarts |
| **All three processes are launchd agents**, from a home-manager module | One switch deploys everything. The module also writes the AeroSpace config strata needs |

## Projects and windows

- **One project is one AeroSpace workspace**, named after the project. The numbered workspaces are *Home*, as on the Linux desktop. Going Home on a monitor shows the numbered workspace it showed last.
- **The workspace decides which project a window belongs to.** Every Ghostty window shares one process, so a pid cannot identify a project's terminals. Moving a window to another project is just moving it to that workspace.
- **Projects have no browser of their own.** The browser lives in the *research* space, as on the Linux desktop.
- **One project per monitor.** Switching changes only the focused monitor. A project already visible on the other monitor is focused there, not pulled across.
- **Closing a project hides it.** Its windows stay on their workspace, and the project leaves the status line.
- **Callbacks first, polling as a repair.** AeroSpace's callbacks run `strata call wm.changed`, and the daemon then reads the full state. A poll every 5 seconds catches the rest.

## Surfaces

- **Agent window.** One per project, an ordinary window that AeroSpace tiles beside the terminals, with a tab for each session. It holds the conversation, the reply box, and questions and permission requests. Closing it never stops an agent.
- **strata is an ordinary app with a Dock icon.** AeroSpace then tiles its agent windows by itself, and leaves the palette and status line alone. The Dock is hidden, so the icon is rarely seen. Until there are agent windows, the app has no icon. **Known cost:** strata appears in Cmd+Tab. **Rejected:** an app without an icon, whose windows float until strata asks AeroSpace to tile them.
- **Status line.** A 3px panel at the top of each monitor, one segment per open project, with AeroSpace's top gap set to 3 so that nothing covers it.
- **Menu bar.** Hidden completely, so not even the pointer brings it back.
  - **How:** SkyLight, a private macOS framework, can make the menu bar fully transparent. yabai offers this as `menubar_opacity 0.0`. strata would make the same call itself, in one small module.
  - **Known cost:** a private call can break in any macOS update. If it fails, strata falls back to auto-hide alone.
  - **Combined with auto-hide.** Transparency alone hides the bar but keeps its 30px reserved. Auto-hide frees the space, and transparency keeps the bar unseen when the pointer reaches the top.
  - App menus stay reachable from the keyboard (Ctrl+F2) or by a toggle in the palette that brings the bar back.
- **Overlay.** Shown while a key is held: project names, agent states, time and battery. There are no Wi-Fi, Bluetooth or volume tiles, because Control Centre has them. The key is a normal hotkey, not a bare modifier, since watching bare modifiers needs Input Monitoring. Karabiner is already installed and can map a spare key to it.
- **Palette.** A panel that takes typing without activating strata, on Alt+D, where Raycast is now. See [Palette](#palette).
- **Inbox.** Agents that need you, oldest first. Short requests are answered in place, and Enter opens the agent's session.
- **Review.** An agent's diff against its base, with merge, rebase and discard.

## Palette

The Linux desktop's palette is the target, because it was built for how this desktop is used. Where macOS prevents a feature, this section says so. Results rank by fuzzy match and by what is picked often and recently.

**In v1**

| Feature | On macOS |
|---|---|
| Apps, projects, spaces, windows | Installed apps, strata's projects, and AeroSpace's window list |
| Project actions | Open a path as a project, rename, close, forget |
| Agent sessions and actions | Go to, new agent, those waiting for you first |
| Search conversations | strata's own index of sessions |
| Two monitors | Bring a project here, or move a project or window to the other monitor |
| Clipboard history | Kept in memory only and dropped on lock, as on the Linux desktop. Skips copies marked as secret. Enter copies the clip back |
| Timers and alarms | `timer 10m tea`, `alarm 7:30` |
| Keep awake | A standard power assertion |
| Mute output or mic | Core Audio |
| Lock, sleep, restart, shut down, log out | Restart, shut down and log out ask for a second Enter |

**Possible, after v1**

| Feature | What it needs |
|---|---|
| Project intake and design view | Both depend on the agent work in v1 |
| Wi-Fi and Bluetooth on or off | Bluetooth has no public API for this. The Wi-Fi call needs testing |
| Connect paired Bluetooth devices | Bluetooth permission |
| VPN connect and disconnect | `scutil --nc`, if the VPN in use supports it |
| Night light | A private framework, for Night Shift |
| Eject drives | Public API |
| Commands from other apps | strata's own socket. Running macOS Shortcuts could cover some of this |

**Reduced or not possible**

| Linux feature | Why, and what strata does instead |
|---|---|
| Join a Wi-Fi network | Network names are hidden without Location permission. A row opens Wi-Fi settings |
| Pair a Bluetooth device | macOS already has the pairing flow. A row opens Bluetooth settings |
| Focus mode per project | No public API switches Focus. strata can only quiet its own agent notifications for a project |
| Power profiles, charge limit | Changing power mode needs root, and there is no known public API for the charge limit. A row opens Battery settings |
| Apps' desktop actions ("New Private Window") | macOS has no general list of these that another app can run |
| App shortcuts, app permissions | These come from Linux portals. A row opens Privacy & Security settings |
| Paste a clip straight into an app | Would need Accessibility. The Linux desktop only copies too |
| Share picker, file chooser, "open with" | macOS owns these dialogs, and other apps cannot replace them |

Calculator and file search are in neither desktop. Spotlight is not part of the design.

## Agents

- **Hosted agents are the way to work.** strata runs Claude Code through the Agent SDK, using the existing Claude Code login. Everything is done in strata: prompting, answering questions, approving tools, reviewing and merging.
- **State comes from the SDK's messages**, into one state machine: working, needs you, finished or failed.
- **A worktree each, never your checkout.** Each agent gets a new branch in its own worktree. Only an explicit discard removes one.
- **Nothing is allowed automatically.** Permission requests wait in the daemon, stored in sqlite so a restart keeps them. Allow is offered only where the full input is shown.
- **The transcript is the source.** Conversations are read from Claude Code's own transcript files, not copied into sqlite, so history survives every restart.
- **Restarts are safe.** Restarting the app or daemon interrupts nothing. If the host restarts, turns in flight fail, and the next prompt resumes the session.
- **Merges never force.** A merge is refused, with nothing changed, on a busy agent, a dirty tree or a conflict.
- **Agent text is untrusted.** Control and bidirectional characters are removed, sizes are bounded, and links show their target. Images are never loaded.
- **Claude Code in a terminal is not tracked.** It still works, but strata installs no hooks and does not show it. Hooks can be added later if they are missed.
- **The agent code is the Linux desktop's**: the `strata-agents` crate and the Python host. A separate host is needed because the Agent SDK comes only in Python and TypeScript. Driving `claude` directly from Rust would mean reimplementing the SDK's control protocol and following its changes. The Linux parts to replace are the systemd scopes, the runtime directory, pasting images, the check that a process is alive, and the keyring.
- **No memory limit per agent.** The Linux desktop gets this from systemd, and launchd has no equivalent for a process tree. The host can only watch an agent's memory and stop it.

## Attention

strata cannot intercept other apps' notifications on macOS and does not try to. It handles agent events only.

- *Needs you*, *finished* and *failed* change the status line and the inbox.
- *Needs you* and *failed* also send a normal macOS notification, so Focus modes and screen sharing apply without strata having rules of its own.

## Permissions

| Needs | Permission | Held by |
|---|---|---|
| Moving and focusing windows | Accessibility | AeroSpace, already granted |
| Palette, overlay and status line panels | none | |
| Global hotkeys | none | |
| Hiding the menu bar | none | |
| Opening a project's terminal in Ghostty | Automation, for Ghostty | the daemon |
| Agent notifications | Notifications prompt | Strata.app |

- **Clipboard history and the power actions may each cause a prompt.** Both are to be tested, and the rest of strata works if they are refused.
- **Ghostty is asked for a window by AppleScript.** Its only other way in, `open -na`, starts a second Ghostty that restores all of the first one's windows. If the permission is refused, projects still open, without a terminal.
- **No other permission for strata in v1.** Features that would need more, such as pasting into another app, are left out.
- **Lock screen and idle stay with macOS.** strata does not touch them.

## Packaging

- **A flake** with packages for the daemon and CLI, the agent host and the app, and the Linux desktop's home-manager module, which serves both systems so that a configuration shared between them imports it once. It adds strata's callback and keys to `programs.aerospace.settings`, where your own win. It will also hide the Dock.
- **The app is built with the Swift in nixpkgs** (6.4.2), so neither Xcode nor Apple's Command Line Tools are needed and the build is an ordinary Nix one.
  - **Known cost:** it is held to the macOS 26 SDK. From 27, SwiftUI's `@State` is a macro whose compiler plugin comes only with Apple's own tools.
- **Ad-hoc signing in v1.** This Mac has no signing identity. If strata ever needs a privacy permission, it needs a stable certificate first, or each rebuild may lose the grant.

## Left to macOS

Lock screen, idle, notification history, Wi-Fi and Bluetooth setup, volume, displays, night light, screenshots, the tray, and authentication dialogs.

## What has been checked

On the target Mac (macOS 27.2.1), 2026-12-29:

| Checked | Result |
|---|---|
| Swift app without Xcode | The app with the first palette (#606) builds and runs its tests in Nix, with nixpkgs' Swift |
| Palette speed | On screen in 30 ms and filled after 56 ms (one run, debug build), with the app in front unchanged |
| Global hotkey | Registered with neither Accessibility nor Input Monitoring granted. Three holds of Ctrl+Shift+Space each reported a press and a release |
| Palette focus | Opened by an app already running in the background, a non-activating panel became the key window while Ghostty stayed frontmost, and Ghostty had focus after it closed. Typing into such a panel worked in a separate run, where the app was active because it had just been launched from a terminal |
| AeroSpace speed | About 50 ms per CLI query (10 runs) |
| Tiling strata's windows | With a Dock icon, a window was tiled automatically in 0.26 s, while a palette panel and a 3px line stayed where they were. Without one, a window floated for all of a 20 s test, until `aerospace layout --window-id <id> tiling` tiled it |
| Switching projects | Eight switches between two empty projects through the daemon took 124 to 154 ms each, measured around the whole command |
| AeroSpace events | 0.20.3 has no `subscribe` command, so callbacks are needed. The daemon knew of a workspace change 67 to 97 ms after it was made (6 changes) |
| A project's terminal | A Ghostty window opened in the project's directory, on its workspace |
| Menu bar | The SkyLight call hid it with System Integrity Protection on, seen by the user. With auto-hide on too, AeroSpace's tiled windows grew into the 30px on both monitors within 3 seconds. Both changes were undone cleanly |
| Clipboard | macOS reports access as allowed for a process started from the terminal. Strata.app will be judged separately |
| Wi-Fi | Power state is readable. The network name is not, without Location permission |
| Sound | The output's mute can be set without a permission prompt |
| Agent SDK | The Python package (0.2.152) built with Nix and ran a session on the existing login. A file write waited for the permission callback, and denying it stopped the write |

Still to test, before building on them:

1. The menu bar stays hidden across app switches, sleep, and the pointer resting at the top edge.
2. The status line stays visible on both monitors, including beside a fullscreen window.
3. An ad-hoc signed app from the Nix store may send notifications.
4. The app builds inside a Nix derivation with the system tools.
5. Switching stays quick with about ten projects full of windows on two monitors.
6. Strata.app can read the clipboard in the background without repeated prompts.
7. Restart, shut down and log out work from Strata.app, and which prompts they cause.

## Build order

1. **Spike:** done for the riskiest parts. Each remaining test above runs before the step that depends on it.
2. **Projects (built):** the daemon, CLI and AeroSpace module. Projects open, switch and close from the CLI.
3. **Hosted agents from the command line:** the host on macOS, and one agent started, answered and merged without the app.
4. **The app and palette:** everything in the palette's v1 list that does not involve agents, and the status line. Raycast comes off Alt+D here.
5. **Agents in the app:** the agent window, permission requests, the inbox, notifications and the agents' palette rows. This is the largest step.
6. **Review and overlay:** diff, merge, rebase, discard, and the hold-to-show overlay. This completes v1.

## Risks

- **AeroSpace is in beta**, and strata depends on its CLI output. The version is pinned by the flake.
- **Security software or a management policy can block an ad-hoc signed app.** AeroSpace, which is ad-hoc signed too, runs here today.
- **macOS updates.** They can break the private menu bar call. That does not affect the daemon or running agents.
- **The conversation view is a lot of UI.** Markdown, code, diffs and long histories must stay fast in SwiftUI. Test it early with a long real transcript.
