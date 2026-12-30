# Proposal: agents as an app on strata's public surfaces

**Status:** designed and agreed on 2026-12-27, not started. The tracking issue lists the phases and their follow-ups. This file and its page record the design and the research behind it. The docs site does not publish them (`site/pages.toml` lists its pages by name).

**The design** is [`agent-seams.html`](agent-seams.html). It is a self-contained page: open it in a browser, or in strata's design viewer. It holds:

- the seam inventory, with file references;
- the interface sketches and mockups;
- the hard splits;
- what we would lose;
- the tests;
- the extraction order.

## Summary

Today the hosted agents are a feature of strata-core (`crates/strata-core/src/agents/`, with about 25 tables in `core.sqlite`). The shell draws them (`shell/agents/`, `shell/inbox/`, `shell/design/`). Five attention bridges and special cases in the notification router, projects, the palette, the overlay, the status line and the lock tie them to the rest of strata. The sidecar and the Discord bot already run as separate processes, but both speak strata-core's private socket.

The goal is an agent app, `art.calebstew.Agents`, made of:

- **strata-agentd:** the `agents/` module moved whole, with its own socket, database, config and bus name;
- **the sidecar:** unchanged apart from its socket path;
- **a Quickshell UI:** the agent windows, the inbox and the design viewer;
- **strata-remote:** an optional relay.

The app reaches strata only through public surfaces, the same ones any third-party app gets, and runs with fewer integrations where strata is absent. Each surface added on the way has to be worth having for other apps too.

## Decisions

| Question | Decision |
|---|---|
| "Needs you" for any app | strata reads the LauncherEntry signal (`com.canonical.Unity.LauncherEntry`), tied to the sender's verified id. An urgent pulse needs a one-time approval. |
| The theme token contract | A namespace in the Settings portal, `art.calebstew.strata.theme`, served from theme.json and updated on `theme.reload`. |
| Screenshot to agent | `Share1` targets ("Send to <App>", one fd per item), with a Commands1 view for choosing inside the app. |
| The remote relay | agentd serves a `relay` role on its socket, and strata-remote subscribes to it. The bot's setup stays its own dialog, opened from its Commands1 commands. |
| agentd's API | JSON-RPC on its own socket, with roles (`ui`, `host`, `relay`, `cli`) checked by `SO_PEERCRED` and the peer's unit. |
| The standalone UI | Quickshell, packaged like `strata-design`. |
| Where the app lives | This repository, in its own crates and directory. |
| How far | All four phases. |
| The app id | `art.calebstew.Agents`, shown as "Agents". strata-remote uses `art.calebstew.Agents.Remote`. |

## New or extended surfaces

- **App badges:** LauncherEntry, for the status line, the overlay's tab strip, the lock's counts and the unlock summary.
- **`Projects1`:**
  - `List`, `Active` and `Changed`, behind a `strata-projects` approval;
  - `Show`;
  - `PlaceWindow`, checked against the caller's pid;
  - `OpenTerminal`;
  - `SetPlaces`.
- **Notifications:** a button key, `x-strata-needs-whole-body`. The router drops a button marked with it whenever it cuts the body.
- **`Share1`:** "Send to <App>" on the screenshot and recording toasts.
- **Tiles1 meters:** up to four labelled bars, each with a tone word.

Already served, with no change: Commands1 (the palette entries, with views and app filtering), Tiles1 (a menu tile for the overlay list), notification portal v2, GlobalShortcuts and logind's `LockedHint`.

## Where the seams are (from the research)

- **Core into agents:**
  - `attention/{agents,requests,modes,limits,turns}.rs`;
  - `notifications/mod.rs`: `Source::Agent`, `agent_turn`, `focused_agent_window` and the unlock summary;
  - `project/mod.rs`: `AGENT_WINDOW_TITLE_PREFIX`, the design viewer's placement and `Opener::AGENTS`;
  - `main.rs`: `ScreenshotAgents`, `HandOffTerminals` and `FocusProject`;
  - `logind.rs`: `remote`.
- **General code importing agent code:**
  - `clipboard/mod.rs` uses `agents::attachment::WlPaste`;
  - `portal/files/rpc.rs` uses `agents::files`, `worktree::command` and `draws_whole`;
  - the projects' GitHub methods live in `agents/{github,issues,pulls}.rs`.
- **Shell:**
  - `StatusSegments.qml`;
  - `overlay/TabStrip.qml`, `AgentsSection.qml` and `SystemTiles.qml` (spend and limits);
  - `desktop/AgentsCard.qml`;
  - `palette/Palette.qml` (about 30 agent calls);
  - `notifications/{Toast,Drawer,NotificationCentre}.qml`;
  - `lock/Counts.qml`;
  - `inbox/`;
  - the widgets other cards borrow from `shell/agents/`: `ChatButton`, `KeyedModel` and `Spinner`.
- **The socket:** every agent client (the shell, the sidecar, strata-remote, the hooks) speaks JSON-RPC to `core.sock`, which is protected by its file mode alone. Any process running as the user can attach as the agent host or answer requests.

## Phases

0. **Untangle in place.** Nothing visible changes.
1. **General surfaces.** Each one is useful to other apps.
2. **Agents on public surfaces only.** They are still inside strata-core.
3. **The split.** agentd, the UI app, the relay and the Nix module; agent code is removed from strata-core, and the app runs without strata.

The design's §11 lists the follow-up issue titles with their scopes, and §9 lists what would be lost and what makes up for each loss.
