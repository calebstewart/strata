// The palette: one search over projects, windows, desktop apps, agent
// sessions and actions.
//
// A layer-shell panel that exists all the time but is only mapped while
// open. Open it with
//
//     quickshell ipc -p <shell config> call palette toggle
//
// which is what the `palette` bind from the home-manager module runs (IPC
// rather than a GlobalShortcut: the bind is then an ordinary Hyprland bind
// like every other strata bind, rebindable through programs.strata.binds,
// and works the same in the hyprlang and Lua config formats).
//
// While open the panel takes exclusive keyboard focus. It closes on Escape,
// on a click outside the box, when it loses keyboard focus anyway, and after
// a successful selection.
//
// The data comes from StrataState (the projects part, window.list) and
// Quickshell's own desktop entry index; ranking, frecency and launching
// apps go through strata-core (palette.rank / palette.record / app.launch)
// so this file holds no scoring rules and starts no apps itself. Each app's
// desktop actions ("Firefox: New Private Window") are rows of their own, a
// hidden entry's too, but for the desktop ids in
// programs.strata.palette.hideActions (#514, entries.js `apps`).
//
// Every agent has a "Go to" entry (entries.js), and each of the overlay's
// toggles (focus mode, Wi-Fi, Bluetooth, muting the output and the mic) an
// entry saying what it will do. The toggles read and switch the same things
// the overlay's tiles do, through a SystemInfo of the palette's own, tracked
// only while the palette is open; all but focus mode work without
// strata-core.
//
// `timer 10m tea` and `alarm 7:30 [label]` (#436, timers.js) put a row
// first saying what Enter does (`timer.start`); strata-core keeps and
// rings them. Each running one has a "Cancel" entry (`timer.cancel`).
//
// A screenshot toast's Send to… opens it as a picker (the `screenshot.pick`
// event): hosted agents grouped by project, filtered here as you type, with
// the session the focused project's agent window shows preselected. Enter
// sends the shot (`screenshot.send`, naming the shot's id and the agent or
// project, never a path); closing it any other way cancels
// (`screenshot.cancel`), and strata-core offers the toast again. Under them
// are the share targets of apps the user allowed (#574, the `sendto` part,
// send.js's targets()) that take the shot's type: Enter on one answers
// `screenshot.share`. For a target that opens a view of the app's own,
// strata-core's `sendto.opened` event opens the palette on it, waiting as
// for a command that opens (#527); the toast's quick button sends the same
// event.
//
// Sharing the screen (#289) is a mode too: xdg-desktop-portal-hyprland runs
// `strata share-picker`, and strata-core's `share.pick` event opens the
// palette on what can be shared (share.js): screens, whole projects,
// windows under their project, and a region. The palette says it is up
// (`share.shown`); Enter answers `share.choose`, Tab flips "don't ask
// again" (xdph's restore token), and closing any other way cancels the
// share (`share.cancel`). `share.closed` closes it when the share went away.
// A screen recording's pick (#434, `recording: true`) is the same list,
// asking what to record, with no "don't ask again". Both can offer the Keys
// chip (#495, `keys` in the event): show strata's binds pressed while it
// runs (crates/strata-core/src/keys.rs). Tab flips it in a recording's,
// Ctrl+S in either. "Record the screen…"
// (`recording.start`) starts one, and "Stop recording" stops it
// (entries.js, `recording`).
//
// The clipboard history (#242) is a mode of its own: `palette clipboard`
// over IPC (the Mod+V bind) or the "Clipboard history" action opens it on
// strata-core's clips (`clipboard.list`), newest first, searched like
// everything else (clips.js). A preview of the selected clip sits under the
// list, always the same height, so moving the selection never resizes the
// box. Enter puts the clip back (`clipboard.copy`), Shift+Delete forgets it
// (`clipboard.forget`). The list is fetched on opening and dropped on
// closing; no clip is in the state stream.
//
// The design list (tracked designs) is another: the "Open design…" action
// lists every hosted session's designs (`agent.design.list`), newest
// opened first, searched by title, session, project and path
// (designs.js). Enter shows one again beside its session
// (`agent.design.open` with its id); a design whose file is gone is
// refused, and Shift+Delete forgets the selected one
// (`agent.design.forget`; the file stays). Esc goes back to the search.
//
// The conversation search (#253) is another: "Search conversations…" or
// `palette conversations` over IPC lists strata-core's
// `agent.history.search` hits for what is typed (asked 120 ms after the
// last key): sessions found by their title, brief or conversation, and
// parked ideas by theirs, best first; with nothing typed, the most
// recently active. It searches the focused project's, and Tab switches to
// every project's and back (from home, every project's, and Tab does
// nothing). The selected hit's excerpt is shown under the list. Enter goes
// to an open session, reopens a closed one (agent.reopen), or resumes a
// parked idea in its project's intake tab (project.idea.resume); a
// discarded session is refused (conversations.js).
//
// Timed focus mode (#248): beside the focus toggle, "for 1 hour" and
// "for…", which lists durations (entries.js's focusDurations) until Esc goes
// back to the search. A duration typed as the CLI takes it ("45m", "2h")
// comes first. Enter turns the project's focus mode on for it
// (notifications.focus with `minutes`).
//
// App shortcuts (#293) are one more: "App shortcuts…", or an app's
// ConfigureShortcuts (the `shortcuts.configure` event: only that app's),
// lists the keys apps were allowed through the portal, from the
// `appShortcuts` part (shortcuts.js). Enter takes a new key for the
// selected one (the next key pressed, in Hyprland's empty capture submap;
// Esc keeps the old), and Shift+Delete removes it: the key is unbound and
// the app asks again next time.
//
// Permissions (#317) is another: "Permissions…" lists what apps were
// allowed or refused through the portals (the Access card's answers among
// them), from strata-core's `permissions.list`, one row per app and
// permission (permissions.js). Tab denies the selected one, or sets a
// denied one to ask every time; Shift+Delete revokes it, so the app is
// asked again. There is no key to allow: that is the app's question to
// ask. The store's changes come as `permissions.changed`, and the list is
// fetched again while the mode is up.
//
// Open with… (#294) is a mode the portal opens: when an app opens a file
// or link the portal frontend has no handler for, strata-core's AppChooser
// puts an `appChooser` dialog in the `portalDialogs` part, and the palette
// opens on it, the oldest first, once it is not in use (chooser.js):
// "Open report.pdf with…", the
// suggested apps (the frontend's choices, the last one first and
// preselected), then every other app by frecency. Enter answers with the
// app (`portal.dialog.answer`, and records it as the palette's launches
// do), Tab ticks "Always use this" (strata-core makes it the type's
// default), and closing any other way answers cancelled. The dialog
// leaving the part (the app gave up) closes it.
//
// Apps' open and save dialogs (#299) are a mode the portal opens the same
// way: strata-core's FileChooser puts a `fileChooser` dialog in the part,
// and the palette lists a folder (files.js). The input is a path: what is
// typed up to the last `/` is the folder (from the crumb, or from `/` or
// `~`), and the rest searches it, then the whole git project (from two
// characters). With nothing typed, the project's recent files come first.
// A folder typed with its `/` (`assets/`, `src/lib/`, `../`, `/`, `~/`)
// is gone into once it is listed, and the line empties; one that is not a
// folder stays as typed, with the error.
// Enter goes into a folder or chooses a file; Backspace on an empty line
// goes up, and past the place's root to Places (Ctrl+G): every project
// with its worktrees, Home, Downloads and the app's folder. Tab ticks
// files when the app takes several, Ctrl+F the next filter, Alt+1…9 the
// app's choices, Ctrl+H hidden files. Saving, the input is the name, and
// a name that exists takes a second Enter. strata-core reads the disk
// (portal.files.*) and checks the answer; closing without one cancels.
//
// Pairing a Bluetooth device (#438) is a mode too: "Pair a Bluetooth
// device…" (there while the adapter is on and strata-core's pairing agent
// is registered), or `palette bluetooth`. The palette's SystemInfo scans
// while it is up (BluetoothInfo `scanning`) and the rows are the devices
// found that are not paired (bluetooth.js). Enter calls `bluetooth.pair`,
// held open until strata-core has paired, trusted and connected the
// device; then the palette closes. A code to confirm or a PIN to type is
// the pairing card's (shell/bluetooth/PairCard.qml), over the palette.
// While pairing, Esc cancels it (`bluetooth.cancel`); a failure stays on
// its row. Leaving the mode, closing the palette or locking the screen
// cancels a pairing in progress and stops the scan.
//
// Joining a Wi-Fi network (#432) is another (wifi.js): "Join Wi-Fi
// network…", `palette wifi`, or the shade's list (WifiJoin.show) lists the
// networks nearby, scanning while it is up, with "Other network…" for a
// hidden one (its name is typed in the input). Enter on one not saved
// calls strata-core's `wifi.join`; NetworkManager then asks its secret
// agent for the password, and the request (the `secrets` part) turns the
// input into a masked password field. A request NetworkManager makes on
// its own (a changed password, 802.1x, a VPN that asks) opens the palette
// on it once it is not in use, as an app chooser does. Each field is one
// Enter (Shift+Tab goes back, Tab shows what is typed, except while the
// screen is shared); the last sends them all (`secrets.respond`). The
// values are never in a part, never searched or recorded (the input is
// `typing`), and the field is cleared as it sends. Esc or closing cancels
// (`secrets.cancel`); locking the screen drops what was typed and holds
// the request until the unlock.
//
// Removable drives (#435, drives.js): Mount, Unlock…, Open in terminal
// and Eject rows from strata-core's `drives` part. Enter closes the
// palette and makes the call; what became of it is a notification. An
// encrypted drive's passphrase is a request in the part shaped like the
// `secrets` part's (`kind` "drive"), so the same masked prompt asks for
// it, and answers `drives.respond` or `drives.cancel` instead.
//
// The system tray (#343): every tray item is an entry (Enter activates it,
// `tray.activate`), and one with a menu has "<app> menu…" too. A tray menu
// is a mode of its own (`trayMenu`), entered from that entry or from the
// overlay's "In the background" chips (TrayMenus.show): strata-core reads
// the app's dbusmenu (`tray.menu`), and the rows are one level of it
// (tray.js), searched as typed. Enter chooses an entry
// (`tray.menuEvent`) or opens a submenu; Esc, or Backspace on an empty
// line, goes back up a level, then to the search (or closes, from the
// overlay). The menu is fetched again when the app changes it
// (`menuRevision` in the `tray` part). An app in the background (#297)
// has Stop last (`background.stop`).
//
// App views (#527): a command or an item of an app's that `opens` keeps the
// palette open, waiting for the app to draw a view (`appView`, commands.js).
// A bar above the search names the app, from the id strata-core verified, so
// a view cannot pass for strata's own list. The view's items are searched as
// typed and never remembered. Enter chooses one (`commands.choose`); Esc, or
// Backspace on an empty line, goes back a view (`commands.back`), and from
// the first view back to the search. Closing the palette any other way is
// `commands.dismiss`. A view whose app left is dimmed.
//
// A view the app filters (#528): what is typed goes to strata-core
// (`commands.query`), which sends it on to the app, spaced. The rows are the
// app's answer in its order, never ranked; the bar's spinner turns until the
// answer comes, Enter waits, and a footer says who reads what is typed.
//
// Tab on an item with actions (#529) lists them under its row, 'Enter:
// default' first; Up/Down choose, Enter sends `commands.choose` with the
// action, and Esc or Tab again closes the list.
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import ".."
import "../agents"
import "../overlay"
import "send.js" as Send
import "entries.js" as Entries
import "ending.js" as Ending
import "clips.js" as Clips
import "designs.js" as Designs
import "conversations.js" as Conversations
import "share.js" as Share
import "permissions.js" as Permissions
import "bluetooth.js" as Bt
import "chooser.js" as Chooser
import "files.js" as Files
import "wifi.js" as Wifi
import "drives.js" as Drv
import "commands.js" as Commands
import "firstopen.js" as FirstOpen
import "../tray"
import "../bluetooth"
import "../tray/tray.js" as Tray
import "../portal/shortcuts.js" as Shortcuts
import "../portal/dialogs.js" as PortalAcks
import "../notifications/centre.js" as Centre
import "../nightlight.js" as NightLight
import "../timers.js" as Timers
import "../badges.js" as Badges
import "badgelist.js" as BadgeRows

PanelWindow {
    id: root

    // The screen the palette is on: the focused one, chosen when it opens.
    property var targetScreen: FocusedScreen.screen

    property bool open: false
    property string query: ""
    // What the list shows: [{ entry, positions }], best first.
    property var results: []
    property int current: 0
    // Where the pointer last was over the results: hover selects a row
    // only when it moves (PointerGate.qml). Reset on open, so wherever the
    // pointer sits when the palette appears picks nothing.
    readonly property PointerGate pointer: PointerGate {}
    // Index in `results` of an entry waiting for its second Enter.
    property int confirming: -1
    // Before Log out, Reboot or Power off, apps are asked through the portal
    // (session.queryEnd, #290); before Suspend, the apps holding a sleep
    // inhibitor are read off the awake part. For the confirming row whose
    // entry key is `endKey`: `endAsking` while the answer is pending, then
    // `endAskers`, the apps that asked to finish first (awake holders).
    // `endQueried`: monitors were told query-end, so backing out (the
    // confirm cleared for any reason) tells them the session runs on.
    property string endKey: ""
    property bool endAsking: false
    property var endAskers: []
    property bool endQueried: false
    property int endSeq: 0
    // A confirming row lists its askers under it, past the first.
    readonly property int endLines: endAskers.length > 1 && confirming >= 0 ? endAskers.length : 0
    readonly property int endLineHeight: Theme.spaceXl - Theme.spaceXs

    onConfirmingChanged: {
        const entry = results[confirming]?.entry ?? null;
        if (endKey !== "" && (!entry || entry.key !== endKey))
            forgetEnd();
    }
    property string status: ""
    property var windows: []
    // Closed sessions (agent.closed.list), fetched when the palette opens:
    // each can be reopened.
    property var closedSessions: []
    // The project a new agent is being written for: while set, the input
    // holds that agent's prompt (or its name, after Tab) instead of a search.
    property var spawning: null
    property string spawnField: "prompt"
    property string spawnPrompt: ""
    property string spawnName: ""
    property bool spawnNameEdited: false
    property bool spawnBusy: false
    // The project being renamed (#256): while set, the input holds its new
    // name instead of a search.
    property var renaming: null
    property bool renameBusy: false
    // The input holds text being written (a new agent's prompt or name, a
    // project's new name) rather than a search: there is no list.
    readonly property bool typing: spawning !== null || renaming !== null || secretFor !== null || wifiNaming
    // The design list mode: while set, the list is the hosted sessions'
    // designs (agent.design.list) and Enter shows one again.
    property bool listingDesigns: false
    // The app shortcuts mode: while set, the list is the `appShortcuts`
    // part (only `keysApp`'s, when set). `keysFrom` is how it was entered
    // ("palette": Esc goes back to the search; "app": Esc closes).
    // `keysTaking` is the shortcut whose new key is being taken.
    property bool listingKeys: false
    // The focus duration list ("for…"): { project, name } while it is up.
    property var focusFor: null
    // The sound to record (#494), from "Record the screen…": up until Esc.
    property bool recordSound: false
    // What a project opens with (#365, firstopen.js): { project, name,
    // ticked, hidden } while it is up. `project` is the id, `ticked` the
    // openers ticked with Tab, `hidden` lists hidden apps too (Ctrl+H).
    property var opensFor: null
    property string keysApp: ""
    property string keysFrom: "palette"
    property var keysTaking: null
    property int keysHeld: 0
    property var designs: []
    // The Permissions mode: while set, the list is `grants`
    // (permissions.list). `permsNote` is { key, text, gone }: what the
    // footer says about the change just made, while that row is selected
    // (`gone`, revoked: until the selection moves).
    property bool listingPermissions: false
    // Pairing a Bluetooth device (#438): while set, the list is the devices
    // nearby and Enter pairs one. `devicesFrom` is how it was entered, as
    // `clipsFrom`. `pairingAddress` is the device a `bluetooth.pair` call
    // is out for ("" for none), `pairSeq` that call's, `pairCancelled` set
    // when Esc called it off (its error then says nothing), `pairErrors`
    // what each address's last try failed with.
    property bool listingDevices: false
    property string devicesFrom: "palette"
    property string pairingAddress: ""
    property int pairSeq: 0
    property bool pairCancelled: false
    property var pairErrors: ({})
    // Every app badge (#563, badgelist.js), from the overlay Apps box's
    // "+N more" chip (BadgeList.show): Enter focuses or launches the app.
    // `badgesFrom` as `devicesFrom` ("overlay": Esc closes).
    property bool listingBadges: false
    property string badgesFrom: "palette"
    readonly property var btAgent: StrataState.connected ? (StrataState.parts.bluetooth?.agent ?? "") : ""
    readonly property bool locked: StrataState.parts.notifications?.locked === true
    onLockedChanged: {
        if (locked && secretFor)
            holdSecret();
        if (locked && listingDevices)
            close();
        if (!locked)
            syncSecrets();
    }
    // Joining a Wi-Fi network (#432, wifi.js): `listingWifi` lists the
    // networks nearby (`wifiFrom` as `devicesFrom`), `wifiNaming` takes a
    // hidden one's name in the input. `wifiWaiting` is the network a
    // `wifi.join` is out for ("" for none), `wifiAttempt` the join's number
    // once `wifi.join` has answered (0 before): the `wifi` part's `attempt`
    // at it or past it, with nothing joining, is that join's end. And
    // `wifiErrors` is what the palette's own calls failed with, by name.
    property bool listingWifi: false
    property string wifiFrom: "palette"
    property bool wifiNaming: false
    property string wifiWaiting: ""
    property int wifiAttempt: 0
    property var wifiErrors: ({})
    readonly property var coreWifi: StrataState.parts.wifi ?? null
    // NetworkManager's secret being asked for (#432): { request, step,
    // values, from } while the input takes it. `step` is the field typed,
    // `values` those typed before it, `from` "join" (the palette's own
    // join waited for it) or "network" (it opened the palette).
    // `secretShown`: Tab shows a secret field as typed. `secretsShown`:
    // the ids `secrets.shown` went out for; `secretsDone` those answered,
    // cancelled or held back, until the part drops them.
    property var secretFor: null
    property bool secretShown: false
    property bool secretSending: false
    property var secretsShown: ({})
    property var secretsDone: ({})
    readonly property var secretRequests: Drv.requests(StrataState.parts.secrets, StrataState.parts.drives)
    readonly property bool screenShared: (StrataState.parts.capture?.uses ?? []).some(u => u.kind === "screen")
    property var grants: []
    property bool grantsLoading: false
    property bool grantsError: false
    property int grantsSeq: 0
    property var permsNote: null
    // A tray item's menu (#343): { id, name, from, stop, entries, path,
    // loading, error, revision } while it is up. `from` is "palette" (Esc
    // at the top goes back to the search) or "overlay" (Esc closes);
    // `path` the open submenus ([{ id, label }]); `entries` the level
    // shown, read from the app for that submenu (`tray.menu` with
    // `parent`); `stop` the background app's { instance, stopping }, or
    // null; `revision` the menu's `menuRevision` when read (-1 before).
    property var trayMenu: null
    property int trayMenuSeq: 0
    // An app's view (#527): the session (commands.js) while one is up, else
    // null.
    property var appView: null
    // The item actions listed under a row of an app's view (#529):
    // commands.js's { view, item, row, index }, else null.
    property var appActions: null
    readonly property int appActionLines: appActions ? Commands.actionLines(results[appActions.row]?.entry ?? null).length : 0
    // The palette's own commands.* calls in flight: the part is reconciled
    // once they answer.
    property int appViewCalls: 0
    // The commands.query calls in flight (#528): until they answer the part
    // may not say yet that the view waits for the app, and Enter waits.
    property int appViewTyping: 0
    // The JSON of the top view as last drawn, to tell when it changed.
    property string appViewShown: ""
    // strata-core's `commands` part, or null while not connected.
    readonly property var commandsPart: StrataState.connected ? (StrataState.parts.commands ?? null) : null
    // What the session depends on in it: its views and what it waits for.
    readonly property string appViewPart: appView && commandsPart ? JSON.stringify({ views: commandsPart.views ?? [], waiting: commandsPart.waiting ?? null }) : ""

    // Reconciled after the change, so a resync (onResynced) is seen first.
    onAppViewPartChanged: {
        if (appViewPart !== "")
            Qt.callLater(syncAppView);
    }

    // An app that does not show its view in time.
    Timer {
        id: appViewWait
        interval: Commands.WAIT_MS
        onTriggered: root.appViewTimedOut()
    }
    property bool designsLoading: false
    property bool designsError: false
    // The conversation search mode: while set, the list is
    // agent.history.search's hits and Enter opens one. `historyScope` is
    // the focused project's ({ project, name }), or null from home;
    // `historyAll` searches every project instead (Tab). `historyFrom` is
    // how it was entered, as `clipsFrom`.
    property bool searchingHistory: false
    property string historyFrom: "palette"
    property var historyScope: null
    property bool historyAll: false
    property var historyHits: []
    property bool historyLoading: false
    property bool historyError: false
    // The screenshot an agent is being picked for (`screenshot.pick`):
    // { shot, project, image }. While set, the list is the agents to send
    // it to, and closing without a choice cancels.
    property var sending: null
    // Apps' share targets (#574): strata-core's `sendto` part.
    readonly property var sendtoPart: StrataState.connected ? (StrataState.parts.sendto ?? null) : null
    // The share being picked (`share.pick`): { id, offer, app }. While
    // set, the list is what can be shared, and closing without a choice
    // cancels the share. `shareRemember`: "don't ask again". `shareKeys`:
    // the Keys chip (#495), offered when `sharing.keys` is.
    property var sharing: null
    property bool shareRemember: false
    property bool shareKeys: false
    // The app chooser being answered (an `appChooser` portal dialog):
    // { id, body }. While set, the list is the apps, and closing without
    // a choice answers cancelled. `chooseAlways`: "Always use this".
    // `choosersDone`: the ids answered, until the part drops them.
    property var choosing: null
    property bool chooseAlways: false
    property var choosersDone: ({})
    // The file chooser being answered (#299, a `fileChooser` portal
    // dialog; files.js): { id, body, app }. While set, the list is
    // `fileFolder`'s entries (`fileListing`, for the folder `fileListed`)
    // or, with `filePlaces`, the places. `filePlace` is the place the
    // folder is in (its crumb, its recent files, the project searched),
    // `fileStart` where it started. `fileFilter` is the filter's index,
    // `fileChoices` the app's choices changed ({id: value}), `fileTicked`
    // the files ticked ({path: true}).
    property var filing: null
    property string fileFolder: ""
    property var filePlace: null
    property string fileStart: ""
    property var fileListing: null
    property string fileListed: ""
    property string fileError: ""
    // Listing `fileListed` failed (not a folder, or not readable).
    property bool fileListFailed: false
    property var fileRecent: null
    property var fileHits: []
    property string fileHitsFor: ""
    property bool fileHidden: false
    property var fileFilter: null
    property var fileChoices: ({})
    property var fileTicked: ({})
    property bool filePlaces: false
    // A path is being typed from the places: deleting it goes back to
    // them (files.js placesFor).
    property bool filePathFromPlaces: false
    // What a save would write over (portal.files.stat): {path: {exists,
    // dir, size}}. A save row waits for it: the listing leaves out what
    // the filter and hidden files hide.
    property var fileStats: ({})
    property int fileListSeq: 0
    property int fileHitSeq: 0
    readonly property var filePlaceList: filing ? Files.places(StrataState.projects, StrataState.parts.agents ?? [], filing.body, i => Theme.projectColor(i), StrataState.parts.projectPlaces ?? []) : []
    // The clipboard history mode: while set, the list is the clips and
    // Enter puts one back on the clipboard. `clipsFrom` is how it was
    // entered: "bind" (Esc closes) or "palette" (Esc goes back to the
    // search).
    property bool clipping: false
    property string clipsFrom: "bind"
    property var clips: []
    property bool clipsLoading: false
    property bool clipsEnabled: true
    property bool clipsError: false

    // Bumped on every ranking request; an answer for an older one is stale.
    property int rankSeq: 0
    // A ranking request is in flight, so `results` is for an older query. Enter
    // waits for it rather than acting on stale rows.
    property bool rankPending: false
    property bool activateWhenRanked: false
    // The waiting Enter was Shift+Enter (bring the project here). Read only
    // while activateWhenRanked is set.
    property bool bringWhenRanked: false
    property bool resetOnRank: false
    // True once the surface has had keyboard focus, so a focus-lost close is
    // not triggered by the focus not having arrived yet.
    property bool focusSeen: false

    readonly property int maxRows: 9

    // Wi-Fi, Bluetooth and the audio devices, for the toggles. PipeWire
    // reports a device's mute only once tracked, so the mute entries come a
    // moment after the palette opens.
    SystemInfo {
        id: system

        active: root.open
        // Networks are looked for while the Wi-Fi mode is up.
        wifiScanning: root.open && root.listingWifi
    }

    // Scanning for devices while the Bluetooth mode is up.
    Binding {
        target: system.bluetooth
        property: "scanning"
        value: root.open && root.listingDevices
    }

    // The rows change as the scan finds devices and names them.
    readonly property string deviceRows: listingDevices ? deviceEntries().map(e => e.key + "\t" + e.label + "\t" + e.hint).join("\n") : ""
    onDeviceRowsChanged: if (open && listingDevices)
        refresh(false)

    // The badges, as counts, pulses and progress change (#563).
    readonly property string badgeState: listingBadges && StrataState.connected ? JSON.stringify(StrataState.parts.badges?.badges ?? []) : ""
    onBadgeStateChanged: if (open && listingBadges)
        refresh(false)

    // And the networks, as the scan finds them and joins move.
    readonly property string wifiRows: listingWifi ? wifiEntries().map(e => e.key + "\t" + e.hint).join("\n") : ""
    onWifiRowsChanged: if (open && listingWifi)
        refresh(false)
    onSecretRequestsChanged: syncSecrets()
    onCoreWifiChanged: wifiJoinMoved()

    // A mute toggle sent and not yet reported back: { entry, what, muted }.
    // The palette stays open until PipeWire reports the new value, since
    // closing stops tracking the device the write went to.
    property var muteWait: null

    function settleMute() {
        if (!muteWait)
            return;
        const now = muteWait.what === "mic" ? system.micMuted : system.muted;
        if (now !== muteWait.muted)
            return;
        const entry = muteWait.entry;
        muteWait = null;
        muteTimeout.stop();
        done(entry);
    }

    Connections {
        target: system

        function onMutedChanged() {
            root.settleMute();
        }

        function onMicMutedChanged() {
            root.settleMute();
        }
    }

    Timer {
        id: muteTimeout

        interval: 2000
        onTriggered: {
            const what = root.muteWait?.what === "mic" ? "mic" : "output";
            root.muteWait = null;
            root.fail("PipeWire did not change the " + what + "'s mute.");
        }
    }

    // What the toggles know, as entries.js takes it.
    readonly property var toggleState: {
        const notes = StrataState.connected ? (StrataState.parts.notifications ?? null) : null;
        const project = StrataState.hyprland?.activeProject ?? null;
        const bt = system.bluetooth;
        return {
            focus: notes && typeof project === "number" ? {
                project: project,
                name: projectName(project) || String(project),
                on: (notes.focus ?? []).indexOf(String(project)) >= 0,
                untilHint: focusHint(Centre.focusUntil(notes, project))
            } : null,
            wifi: { present: system.hasNetworkManager && system.hasWifi, enabled: system.wifiEnabled, pending: system.wifiPending, join: StrataState.connected },
            bluetooth: { present: bt.present, enabled: bt.enabled, pending: bt.pending ?? "", blocked: bt.power === "blocked", agent: btAgent },
            output: { present: system.hasVolume, muted: system.muted },
            mic: { present: system.hasMic, muted: system.micMuted },
            vpn: StrataState.connected ? (StrataState.parts.vpn ?? null) : null
        };
    }

    // A timed focus mode's hint: "on until 15:30 · 42 min left"; "" for
    // none.
    function focusHint(until) {
        return until === null ? "" : "on until " + Qt.formatTime(new Date(until), Theme.clockFormat) + " · " + Centre.focusLeft(until, Date.now()) + " left";
    }

    // A time of day, as the palette's hints say it.
    function clockText(ms) {
        return Qt.formatTime(new Date(ms), Theme.clockFormat);
    }

    // A toggle that changes (or arrives) while the list is up is ranked in,
    // keeping the selection. By label: `toggleState` is new on every change
    // of the state parts, which is far more often than a toggle's.
    readonly property string toggleLabels: Entries.toggles(toggleState).map(e => e.label).join("\n")
    // The drives' rows (#435), likewise: one plugged in, mounted or
    // pulled while the list is up.
    readonly property string driveLabels: Drv.entries(StrataState.connected ? (StrataState.parts.drives ?? null) : null).map(e => e.label + " " + e.hint).join("\n")

    onDriveLabelsChanged: {
        if (open && !sending && !sharing && !choosing && !filing && !typing && !listingDesigns && !listingKeys && !listingPermissions && !listingDevices && !listingBadges && !listingWifi && !clipping && !searchingHistory && !focusFor && !recordSound && !opensFor && !trayMenu && !appView)
            refresh(false);
    }

    // The commands running apps added (#524), likewise.
    readonly property string commandRows: JSON.stringify(StrataState.connected ? (StrataState.parts.commands?.commands ?? []) : [])

    onCommandRowsChanged: {
        if (open && !sending && !sharing && !choosing && !filing && !typing && !listingDesigns && !listingKeys && !listingPermissions && !listingDevices && !listingBadges && !listingWifi && !clipping && !searchingHistory && !focusFor && !recordSound && !opensFor && !trayMenu && !appView)
            refresh(false);
    }

    // The running timers (#436): one that rang or was cancelled elsewhere
    // loses its "Cancel" row while the list is up.
    readonly property string timerIds: (StrataState.parts.timers ?? []).map(t => t.id).join(",")

    onTimerIdsChanged: {
        if (open && !sending && !sharing && !choosing && !filing && !typing && !listingDesigns && !listingKeys && !listingPermissions && !listingBadges && !clipping && !searchingHistory && !focusFor && !recordSound && !opensFor && !trayMenu && !appView)
            refresh(false);
    }

    onToggleLabelsChanged: {
        if (open && !sending && !sharing && !choosing && !filing && !typing && !listingDesigns && !listingKeys && !listingPermissions && !listingDevices && !listingBadges && !listingWifi && !clipping && !searchingHistory && !focusFor && !recordSound && !opensFor && !trayMenu && !appView)
            refresh(false);
    }

    // 0 closed .. 1 open: the dim and the box fade (and the box grows a
    // little) as it moves, and the surface is hidden only once it reaches 0.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionNormal
            easing.type: Theme.motionEasing
        }
    }

    // Stays up while fading out; keyboard focus follows `open` alone.
    screen: targetScreen
    visible: open || reveal > 0
    // Click-through while fading out, so a click meant for the window
    // underneath is not eaten and a row cannot be activated once closed.
    mask: open ? null : closedMask
    color: "transparent"

    Region {
        id: closedMask
    }
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-palette"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    IpcHandler {
        target: "palette"

        function toggle(): void {
            root.open ? root.close() : root.show();
        }

        function open(): void {
            root.show();
        }

        function close(): void {
            root.close();
        }

        // Mod+V: the clipboard history, or closed if it is what is open.
        function clipboard(): void {
            root.open && root.clipping ? root.close() : root.showClipboard("bind");
        }

        // Pairing a Bluetooth device, or closed if it is what is open.
        function bluetooth(): void {
            root.open && root.listingDevices ? root.close() : root.showDevices("bind");
        }

        // The Wi-Fi networks nearby, or closed if they are what is open.
        function wifi(): void {
            root.open && root.listingWifi ? root.close() : root.showWifi("bind", {});
        }

        // The conversation search, or closed if it is what is open.
        function conversations(): void {
            root.open && root.searchingHistory ? root.close() : root.showConversations("bind");
        }
    }

    function show() {
        if (open)
            return;
        query = "";
        input.text = "";
        current = 0;
        confirming = -1;
        status = "";
        spawning = null;
        spawnBusy = false;
        renaming = null;
        renameBusy = false;
        focusSeen = false;
        activateWhenRanked = false;
        pointer.reset();
        windows = [];
        closedSessions = [];
        targetScreen = FocusedScreen.screen;
        // The scratch terminal holds the keyboard while it is up
        // (`stay_focused`): hide it first.
        if (StrataState.parts.scratch?.shown)
            StrataState.call("scratch.hide", {});
        open = true;
        refresh(true);
        // Windows are fetched fresh: they change far more often than
        // anything else the palette lists. Picking an agent or a clip
        // needs neither.
        if (!sending && !sharing && !choosing && !filing && !clipping && !listingDesigns && !listingKeys && !listingPermissions && !listingDevices && !listingBadges && !listingWifi && !searchingHistory && !trayMenu && !appView) {
            StrataState.call("window.list", {}, (err, list) => {
                if (!err && open) {
                    windows = list;
                    refresh(false);
                }
            });
            // So are closed sessions: asking for them runs git.
            StrataState.call("agent.closed.list", {}, (err, result) => {
                if (!err && open) {
                    closedSessions = result.sessions ?? [];
                    refresh(false);
                }
            });
        }
        input.forceActiveFocus();
    }

    // The confirm went away without going ahead: apps asked at query-end
    // are told the session runs on.
    function forgetEnd() {
        endSeq++;
        if (endQueried)
            StrataState.call("session.cancelEnd", {});
        endKey = "";
        endAsking = false;
        endAskers = [];
        endQueried = false;
    }

    // The apps holding a sleep inhibitor (the awake part's holders).
    function sleepHolders() {
        return StrataState.connected ? Ending.sleepHolders(StrataState.parts.awake) : [];
    }

    // Whether an entry takes a second Enter now. Suspend's is decided here,
    // not only when the list was built: an app may have started holding it
    // off since.
    function needsConfirm(entry) {
        return !!entry.confirm || (entry.power?.confirmWhileHeld === true && sleepHolders().length > 0);
    }

    // The first Enter on a power action: who would rather it waited.
    function askBeforeEnding(entry) {
        forgetEnd();
        const key = entry.power.key;
        if (key === "suspend") {
            endKey = entry.key;
            endAskers = sleepHolders();
            return;
        }
        if (!StrataState.connected || !Ending.queries(key))
            return;
        endKey = entry.key;
        endAsking = true;
        endQueried = true;
        const seq = endSeq;
        askTimeout.restart();
        StrataState.call("session.queryEnd", {}, (err, reply) => {
            if (seq !== endSeq)
                return;
            askTimeout.stop();
            endAsking = false;
            // With the holders logind names that hold off shutting down
            // (a script under systemd-inhibit), which query-end cannot ask.
            endAskers = Ending.mergeAskers(err ? [] : (reply?.askers ?? []), Ending.shutdownHolders(StrataState.parts.awake));
        });
    }

    // strata-core takes at most a second and a bit to answer query-end; past
    // two, it is not answering, and the row falls back to a plain confirm so
    // the power actions never hang on it.
    Timer {
        id: askTimeout

        interval: 2000
        onTriggered: {
            if (!root.endAsking)
                return;
            root.endSeq++;
            root.endAsking = false;
            root.endAskers = [];
        }
    }

    // The second Enter: strata-core lets go of what logind would refuse the
    // action for (session.end), then the command runs. It runs after a
    // second whatever strata-core does: the power actions must work with
    // it down.
    function goAhead(entry) {
        // Past a holder strata-core cannot let go, logind is asked to
        // ignore inhibitors.
        const askers = entry.key === endKey ? endAskers : [];
        const command = Ending.reportingRefusal(entry.power.command, Ending.anywayCommand(entry.power.command, askers), entry.power.key, askers);
        const action = Ending.action(entry.power.key);
        // Going ahead: closing must not tell the apps the session runs on.
        endSeq++;
        endQueried = false;
        endKey = "";
        // Record first: after this the machine may be going away.
        done(entry);
        if (!action || !StrataState.connected) {
            Quickshell.execDetached(command);
            return;
        }
        const run = { ran: false };
        const once = () => {
            if (run.ran)
                return;
            run.ran = true;
            Quickshell.execDetached(command);
        };
        StrataState.call("session.end", { action: action }, () => once());
        endFallback.run = once;
        endFallback.restart();
    }

    Timer {
        id: endFallback

        property var run: null

        interval: 1000
        onTriggered: {
            if (run)
                run();
            run = null;
        }
    }

    // The confirming row's hint.
    function confirmHint(entry) {
        if (entry.confirmHint)
            return entry.confirmHint;
        const mine = entry.key === endKey;
        return Ending.hint(entry.power?.key ?? "", mine && endAsking, mine ? endAskers : []);
    }

    function close() {
        // Closed without a choice: the screenshot's toast comes back.
        if (sending) {
            const shot = sending.shot;
            sending = null;
            StrataState.call("screenshot.cancel", { shot: shot }, err => {
                if (err)
                    console.warn("strata: cannot cancel the screenshot pick:", err.message);
            });
        }
        // Closed without a choice: the share is cancelled.
        if (sharing) {
            const id = sharing.id;
            sharing = null;
            StrataState.call("share.cancel", { id: id }, err => {
                if (err)
                    console.warn("strata: cannot cancel the share:", err.message);
            });
        }
        // Closed without a choice: the app opens nothing.
        if (choosing) {
            const id = choosing.id;
            choosing = null;
            answerChooser({ id: id, response: 1 });
        }
        // Closed without a choice: the app gets no file.
        if (filing) {
            const id = filing.id;
            filing = null;
            answerChooser(Files.cancel(id));
        }
        endFilesState();
        // Closed without going ahead: the apps asked at query-end are told
        // the session runs on (goAhead clears the query before closing).
        confirming = -1;
        forgetEnd();
        open = false;
        clipping = false;
        clips = [];
        endHistoryState();
        listingDesigns = false;
        designs = [];
        endKeysState();
        endPermissionsState();
        endDevicesState();
        endBadgesState();
        endWifiState();
        endSecretState();
        endTrayMenuState();
        endAppViewState();
        focusFor = null;
        recordSound = false;
        opensFor = null;
        muteWait = null;
        muteTimeout.stop();
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
        // An app chooser that waited for the palette, or the next one.
        Qt.callLater(syncChooser);
        // And a secret NetworkManager asked for meanwhile.
        Qt.callLater(syncSecrets);
    }

    // --- entries ---------------------------------------------------------

    // The monitors (#240), in Hyprland's id order, and the one after the
    // focused one: where "the other monitor" is.
    readonly property var monitors: StrataState.hyprland?.monitors ?? []
    readonly property bool multiMonitor: monitors.length > 1
    readonly property var focusedMonitor: monitors.find(m => m.focused) ?? null
    readonly property var nextMonitor: {
        if (!multiMonitor)
            return null;
        const i = Math.max(0, monitors.findIndex(m => m.focused));
        return monitors[(i + 1) % monitors.length];
    }

    // Whether Shift+Enter on `entry` brings its project to the focused
    // monitor: a project other than Home, not already shown there.
    function canBringHere(entry) {
        const p = entry?.project;
        return !!p && multiMonitor && !p.home && p.monitor !== focusedMonitor?.name;
    }

    // Shift+Enter: the selected project moves to the focused monitor and is
    // shown there (a closed one opens there); anything else is plain Enter.
    function bringHere(index) {
        // As Enter: the rows are for an older query until ranking answers.
        if (rankPending) {
            activateWhenRanked = true;
            bringWhenRanked = true;
            return;
        }
        const entry = results[index]?.entry;
        if (!canBringHere(entry)) {
            activate(index);
            return;
        }
        StrataState.call("project.moveToMonitor", {
            project: String(entry.project.id),
            monitor: focusedMonitor.name
        }, err => err ? fail(err.message) : done(entry));
    }

    function projectName(id) {
        for (const p of StrataState.projects)
            if (p.id === id)
                return p.name;
        return "";
    }

    // An icon name or path from a desktop entry as an image source; "" when
    // the theme has none (the row then shows the first letter instead).
    function iconFor(name) {
        if (!name)
            return "";
        if (name.startsWith("/"))
            return "file://" + name;
        return Quickshell.iconPath(name, true);
    }

    // A desktop entry's icon for an app id, "" when none.
    function appIconFor(appId) {
        const d = DesktopEntries.byId(appId) ?? DesktopEntries.heuristicLookup(appId);
        return iconFor(d?.icon);
    }

    // Every entry the palette can offer, in the order that decides ties
    // between never-used entries (the daemon keeps the caller's order).
    function entries() {
        const out = [];
        for (const p of StrataState.projects) {
            out.push({
                kind: "project",
                swatch: typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle,
                key: p.path,
                label: p.name,
                extra: p.path,
                // Home is never closed: it is "home" until focused. A
                // project on another monitor says which: choosing it
                // focuses it there. A closed one says what it still holds.
                hint: Entries.projectHint(p, StrataState.parts.agents),
                project: p
            });
        }
        for (const w of windows) {
            out.push({
                kind: "window",
                icon: iconFor(DesktopEntries.heuristicLookup(w.class)?.icon),
                key: w.class,
                label: w.title || w.class,
                extra: w.class,
                hint: projectName(w.project) || w.class,
                window: w
            });
        }
        // Every agent's session, those waiting first, coloured by state as
        // the overlay's Agents box colours them.
        for (const e of Entries.sessions(StrataState.parts.agents)) {
            e.swatch = stateColour(e.agent);
            out.push(e);
        }
        // A new agent in each project, the active one first. Home has no
        // agents (no repository to make worktrees of), so none of these.
        const byActive = StrataState.projects.filter(p => !p.home).sort((a, b) => (b.active ? 1 : 0) - (a.active ? 1 : 0));
        for (const p of byActive) {
            out.push({
                kind: "action",
                key: "new-agent:" + p.path,
                glyph: "+",
                label: "New agent in " + p.name,
                extra: "spawn start claude " + p.path,
                hint: "agent.spawn",
                spawn: p
            });
        }
        // Each project's intake conversation: the project tab of its agent
        // window (#149), the active project first.
        for (const p of byActive) {
            out.push({
                kind: "action",
                key: "intake:" + p.path,
                glyph: "◆",
                label: "Project intake in " + p.name,
                extra: "intake orchestrator propose idea plan " + p.path,
                hint: "project.intake.open",
                intake: p
            });
        }
        // Rename, close and forget each project (#256).
        for (const e of Entries.projectActions(byActive))
            out.push(e);
        // What approving a design asks for (#386).
        for (const e of Entries.approveActions(byActive))
            out.push(e);
        // Hosted agents can be handed over to a terminal (agent.handOff);
        // a project's intake conversation stays in strata.
        for (const a of (StrataState.parts.agents ?? []).filter(a => a.hosted && a.intake !== true)) {
            out.push({
                kind: "action",
                key: "hand-off:" + a.id,
                glyph: "›",
                label: "Hand off " + (a.title || a.name) + " to a terminal",
                extra: [a.name, a.projectName, a.detail, "claude resume agent"].filter(s => s).join(" "),
                hint: "agent.handOff",
                handOff: a
            });
        }
        // A closed session (Ctrl+W kept its worktree) can be reopened
        // (agent.reopen), in its project's agent window. Titles come from
        // briefs, which agents wrote: plain text.
        for (const c of closedSessions) {
            out.push({
                kind: "action",
                key: "reopen:" + c.agent,
                glyph: "↺",
                label: "Reopen " + c.title + (c.left === "transcriptOnly" ? " (transcript only)" : ""),
                extra: [c.branch, c.projectName, "closed session resume restore history"].filter(s => s).join(" "),
                hint: "agent.reopen",
                reopen: c
            });
        }
        // The tray's items (#343), and their menus.
        for (const e of Tray.paletteEntries(StrataState.parts.tray, StrataState.connected, trayNames(), trayIcon))
            out.push(e);
        // Apps' global shortcuts (#293), while strata-core serves them.
        if (StrataState.connected && Array.isArray(StrataState.parts.appShortcuts)) {
            const n = StrataState.parts.appShortcuts.length;
            out.push({
                kind: "action",
                key: "app-shortcuts",
                glyph: "⌨",
                label: "App shortcuts…",
                extra: "keys shortcuts global hotkeys bind portal",
                hint: n === 0 ? "none yet" : n + " allowed",
                keysList: true
            });
        }
        // What apps were allowed through the portals (#317).
        if (StrataState.connected) {
            out.push({
                kind: "action",
                key: "permissions",
                glyph: "◇",
                label: "Permissions…",
                extra: "permissions privacy access camera revoke allowed denied portal apps",
                hint: "permission store",
                permissionsList: true
            });
        }
        // The hosted sessions' designs, listed next (agent.design.list).
        if (StrataState.connected && (StrataState.parts.agents ?? []).some(a => a.hosted && a.worktree)) {
            out.push({
                kind: "action",
                key: "design-list",
                glyph: "◧",
                label: "Open design…",
                extra: "design mockup html notes designs",
                hint: "agent.design.list",
                designList: true
            });
        }
        // What was said in any session (agent.history.search), next.
        if (StrataState.connected) {
            out.push({
                kind: "action",
                key: "history-search",
                glyph: "⌕",
                label: "Search conversations…",
                extra: "search conversations history sessions transcripts said find past ideas",
                hint: "agent.history.search",
                historyMode: true
            });
        }
        // Keep awake (awake.set), while strata-core is there to hold it:
        // on until turned off or for an hour, or, while on, off.
        const awake = StrataState.connected ? (StrataState.parts.awake ?? null) : null;
        // Apps holding the machine up through the portal, by name.
        const holding = Ending.awakeHolders(awake).map(h => h.app);
        const heldBy = holding.length > 0 ? "held by " + holding.join(", ") : "";
        if (awake && awake.on) {
            out.push({
                kind: "action",
                key: "awake-off",
                glyph: "◌",
                label: "Stop keeping awake",
                extra: "awake idle sleep lock screen inhibit caffeine",
                hint: (typeof awake.until === "number" ? "on until " + Qt.formatTime(new Date(awake.until), Theme.clockFormat) : "on until turned off") + (heldBy ? " · " + heldBy : ""),
                awake: { on: false }
            });
        } else if (awake) {
            out.push({
                kind: "action",
                key: "awake-on",
                glyph: "◐",
                label: "Keep awake",
                extra: "awake idle sleep lock screen inhibit caffeine",
                hint: heldBy || "until turned off",
                awake: { on: true }
            });
            out.push({
                kind: "action",
                key: "awake-hour",
                glyph: "◐",
                label: "Keep awake for 1 hour",
                extra: "awake idle sleep lock screen inhibit caffeine",
                hint: "until " + Qt.formatTime(new Date(Date.now() + 3600000), Theme.clockFormat),
                awake: { on: true, minutes: 60 }
            });
        }
        // With more than one monitor: the focused project, or window, to the
        // next one (Mod+O, Mod+Shift+O).
        const here = StrataState.hyprland?.activeProject;
        const herePrj = StrataState.projects.find(p => p.id === here);
        if (nextMonitor && herePrj && !herePrj.home) {
            out.push({
                kind: "action",
                key: "move-project-to-monitor",
                glyph: "⇥",
                label: "Move project to other monitor",
                extra: "monitor screen display move send project",
                hint: herePrj.name + " → " + nextMonitor.name,
                moveProject: true
            });
        }
        const win = StrataState.hyprland?.activeWindow;
        if (nextMonitor && win) {
            out.push({
                kind: "action",
                key: "move-window-to-monitor",
                glyph: "⇥",
                label: "Move window to other monitor",
                extra: "monitor screen display move send window",
                hint: (win.class || win.title) + " → " + nextMonitor.name,
                moveWindow: true
            });
        }
        // The clipboard history (Mod+V), and forgetting all of it.
        if (StrataState.connected) {
            out.push({
                kind: "action",
                key: "clipboard-history",
                glyph: "⎘",
                label: "Clipboard history",
                extra: "clipboard history paste copy clips",
                hint: "clipboard.list",
                clipboardMode: true
            });
            out.push({
                kind: "action",
                key: "clipboard-clear",
                glyph: "⌫",
                label: "Clear clipboard history",
                extra: "clipboard history forget clear clips",
                hint: "clipboard.clear",
                clearClips: true
            });
        }
        // The overlay's toggles, labelled by what they will do.
        for (const e of Entries.toggles(toggleState))
            out.push(e);
        // Focus mode for a while (#248): an hour, or "for…".
        for (const e of Entries.focusTimed(toggleState.focus, Date.now(), clockText))
            out.push(e);
        // Power profiles and the charge limit (power.*), while strata-core
        // is there to change them.
        for (const e of Entries.power(StrataState.connected ? (StrataState.parts.power ?? null) : null))
            out.push(e);
        // Removable drives (#435): mount, unlock, open and eject.
        for (const e of Drv.entries(StrataState.connected ? (StrataState.parts.drives ?? null) : null))
            out.push(e);
        // Running timers and alarms (#436), each to cancel.
        if (StrataState.connected)
            for (const e of Timers.running(StrataState.parts.timers ?? [], Date.now(), clockText))
                out.push(e);
        // Night light (nightLight.set, #252).
        const night = StrataState.connected ? (StrataState.parts.nightLight ?? null) : null;
        for (const e of Entries.nightLight(night, NightLight.afterToggle(night, Date.now(), Theme)))
            out.push(e);
        // Temporary display changes and the keyboard layout (#439).
        for (const e of Entries.display(StrataState.connected ? (StrataState.parts.display ?? null) : null))
            out.push(e);
        for (const e of Entries.keyboard(StrataState.connected ? (StrataState.parts.keyboard ?? null) : null))
            out.push(e);
        // Location (location.set, #431).
        for (const e of Entries.location(StrataState.connected ? (StrataState.parts.location ?? null) : null))
            out.push(e);
        // Screen recording (#434): start one, or stop it.
        for (const e of Entries.recording(StrataState.connected ? (StrataState.parts.recording ?? null) : null, Date.now()))
            out.push(e);
        // Remote access (#260), once its bridge is installed: set it up or
        // change it, and forget it.
        const remote = StrataState.connected ? (StrataState.parts.agentRemote ?? null) : null;
        if (remote && remote.enabled) {
            out.push({
                kind: "action",
                key: "remote-setup",
                glyph: "◍",
                label: remote.configured ? "Remote access: reconfigure" : "Remote access: set up",
                extra: "remote phone discord bot token approve",
                hint: remote.configured ? "token, settings" : "Discord bot",
                remote: "setup"
            });
            if (remote.configured)
                out.push({
                    kind: "action",
                    key: "remote-forget",
                    glyph: "◍",
                    label: "Remote access: forget",
                    extra: "remote phone discord bot token remove delete",
                    hint: "remove the token, turn every session off",
                    confirm: true,
                    remote: "forget"
                });
            // A project's intake on the phone, or off it: its own channel,
            // whichever conversation is current. Only while relaying
            // conversations is on.
            if (remote.configured && remote.settings && remote.settings.relay === true) {
                const on = remote.intakes ?? [];
                for (const p of StrataState.projects) {
                    const isOn = on.indexOf(p.id) >= 0;
                    out.push({
                        kind: "action",
                        key: "remote-intake-" + p.id,
                        glyph: "◍",
                        label: (isOn ? "Intake off the phone: " : "Intake on the phone: ") + p.name,
                        extra: "remote phone discord intake channel",
                        hint: isOn ? "close its Discord channel" : "a Discord channel for its intake",
                        remoteIntake: { project: p.id, on: !isOn }
                    });
                }
            }
        }
        // Calendars under the overlay's clock (#261): add or remove them,
        // and forget them all.
        const calendar = StrataState.connected ? (StrataState.parts.calendar ?? null) : null;
        if (calendar) {
            out.push({
                kind: "action",
                key: "calendar-setup",
                glyph: "▦",
                label: calendar.configured ? "Calendars" : "Calendar: set up",
                extra: "calendar agenda events google ical ics add remove",
                hint: calendar.configured ? "add or remove" : "Google Calendar's secret address",
                calendar: "setup"
            });
            if (calendar.configured)
                out.push({
                    kind: "action",
                    key: "calendar-forget",
                    glyph: "▦",
                    label: "Calendar: forget all",
                    extra: "calendar agenda remove delete keyring",
                    hint: "remove every calendar and its address",
                    confirm: true,
                    calendar: "forget"
                });
        }
        // Suspend asks first only while an app holds it off (logind would
        // refuse it otherwise; "anyway" lets the app's inhibitor go).
        const sleepHeld = sleepHolders().length > 0;
        for (const a of Actions.power) {
            out.push({
                kind: "action",
                key: a.key,
                glyph: "⏻",
                label: a.label,
                extra: a.extra,
                hint: a.hint,
                confirm: a.confirm || (a.confirmWhileHeld === true && sleepHeld),
                power: a
            });
        }
        // The desktop apps, and each one's desktop actions, a hidden entry's
        // too (#514, entries.js apps). An app's own row carries its badge
        // (#561, badges.js): drawn as a pill, never ranked on.
        const badges = Badges.byApp(StrataState.connected ? StrataState.parts.badges : null);
        for (const e of Entries.apps(DesktopEntries.applications.values, ShellConfig.paletteHideActions, iconFor)) {
            if (e.app)
                e.badge = Badges.forEntry(badges, e.app.id);
            out.push(e);
        }
        // Commands running apps added (#524, commands.js), approved ones only.
        for (const e of Commands.rows(StrataState.connected ? (StrataState.parts.commands ?? null) : null, iconFor, appIconFor))
            out.push(e);
        return out;
    }

    // A typed path (absolute or ~/...) is offered as "open project".
    function pathQuery() {
        let q = query.trim();
        if (q.startsWith("~/") || q === "~")
            q = (Quickshell.env("HOME") || "") + q.slice(1);
        return q.startsWith("/") ? q : "";
    }

    // Re-ranks. `resetSelection` (a changed query) selects the first row; a
    // refresh for new data (windows arriving) keeps the selected entry, found
    // again by kind and key.
    function refresh(resetSelection) {
        if (sending) {
            refreshSend(resetSelection);
            return;
        }
        if (sharing) {
            refreshShare(resetSelection);
            return;
        }
        if (choosing) {
            refreshChooser(resetSelection);
            return;
        }
        if (filing) {
            refreshFiles(resetSelection);
            return;
        }
        if (searchingHistory) {
            refreshHistory(resetSelection);
            return;
        }
        if (appView) {
            refreshAppView(resetSelection);
            return;
        }
        if (trayMenu) {
            refreshTrayMenu(resetSelection);
            return;
        }
        if (opensFor) {
            refreshOpeners(resetSelection);
            return;
        }
        if (focusFor && !clipping && !listingDesigns && !listingKeys && !listingPermissions && !listingDevices && !listingBadges && !listingWifi) {
            refreshFocus(resetSelection);
            return;
        }
        if (recordSound && !clipping && !listingDesigns && !listingKeys && !listingPermissions && !listingDevices && !listingBadges && !listingWifi) {
            refreshRecordSound(resetSelection);
            return;
        }
        const all = clipping ? Clips.entries(clips, Date.now()) : listingDesigns ? designEntries() : listingKeys ? keyEntries() : listingPermissions ? permissionEntries() : listingDevices ? deviceEntries() : listingBadges ? badgeEntries() : listingWifi ? wifiEntries() : entries();
        const seq = ++rankSeq;
        // A reset requested by an earlier, still pending request still stands.
        resetOnRank = resetOnRank || resetSelection;
        rankPending = true;
        const wasConfirming = confirming === current;
        const selected = results[current] ? results[current].entry : null;
        const was = current;
        const head = [];
        const path = clipping || listingDesigns || listingKeys || listingPermissions || listingDevices || listingBadges || listingWifi ? "" : pathQuery();
        if (path)
            head.push({ entry: { kind: "action", glyph: "+", key: "open-project", label: "Open project " + path, hint: "project.open", path: path }, positions: [] });
        // `timer 10m tea`, `alarm 7:30` (#436): what Enter does, first.
        if (StrataState.connected && !clipping && !listingDesigns && !listingKeys && !listingPermissions && !listingBadges && !listingWifi)
            for (const e of Timers.head(query, Date.now(), clockText))
                head.push({ entry: e, positions: [] });

        const items = all.map(e => ({ kind: e.kind, key: e.key, label: e.label, extra: e.extra || "" }));
        // Every clip can be listed (strata-core keeps 100 by default).
        const limit = clipping || listingDesigns || listingKeys || listingPermissions || listingDevices || listingBadges || listingWifi ? 200 : 50;
        StrataState.call("palette.rank", { query: query, items: items, limit: limit }, (err, ranked) => {
            if (seq !== rankSeq)
                return;
            rankPending = false;
            const reset = resetOnRank;
            resetOnRank = false;
            let list;
            if (err) {
                // Daemon down: plain substring filtering keeps the power
                // actions reachable.
                const q = query.toLowerCase();
                list = all.filter(e => e.label.toLowerCase().includes(q)).slice(0, limit).map(e => ({ entry: e, positions: [] }));
            } else {
                list = ranked.map(r => ({ entry: all[r.index], positions: r.positions }));
            }
            results = head.concat(list);
            let at = -1;
            if (!reset && selected)
                at = results.findIndex(r => (r.entry.kind === selected.kind || !!selected.grant) && r.entry.key === selected.key);
            // A permission's kind is its value, which Tab changes; a revoked
            // one is gone, and the row that took its place is selected.
            // So is a badge that cleared (#563).
            if (at < 0 && !reset && selected && (selected.grant || selected.badgeApp) && results.length > 0)
                at = Math.min(was, results.length - 1);
            confirming = at >= 0 && wasConfirming ? at : -1;
            current = Math.max(at, 0);
            if (activateWhenRanked) {
                activateWhenRanked = false;
                if (bringWhenRanked)
                    bringHere(current);
                else
                    activate(current);
            }
        });
    }

    // --- activation ------------------------------------------------------

    function fail(message) {
        status = message;
        confirming = -1;
    }

    function done(entry) {
        if (entry.key && entry.kind)
            StrataState.call("palette.record", { kind: entry.kind, key: entry.key });
        close();
    }

    function activate(index) {
        if (rankPending) {
            activateWhenRanked = true;
            bringWhenRanked = false;
            return;
        }
        const item = results[index];
        if (!item)
            return;
        const entry = item.entry;
        if (entry.header)
            return;
        // An app's view: its items are never strata's own rows.
        if (appView) {
            activateAppItem(index);
            return;
        }

        // Reboot, power off and log out take a second Enter on the same row
        // (and suspend while an app holds it off); the apps are asked first.
        if (needsConfirm(entry) && confirming !== index) {
            confirming = index;
            if (entry.power)
                askBeforeEnding(entry);
            return;
        }
        // Still asking the apps: the second Enter waits for their answer, so
        // "anyway" is always a choice made knowing who asked (askTimeout
        // ends the wait if strata-core never answers).
        if (entry.power && entry.key === endKey && endAsking)
            return;

        if (filing) {
            activateFile(entry, false);
        } else if (opensFor && entry.opener !== undefined) {
            saveOpeners(entry);
        } else if (entry.pairDevice) {
            pairDevice(entry.pairDevice);
        } else if (entry.badgeApp) {
            activateBadge(entry);
        } else if (entry.bluetoothPair) {
            showDevices("palette");
        } else if (entry.wifiNetwork) {
            joinNetwork(entry.wifiNetwork);
        } else if (entry.wifiOther) {
            beginWifiName();
        } else if (entry.wifiList) {
            showWifi("palette", {});
        } else if (entry.share) {
            chooseShare(entry.share);
        } else if (entry.chooseApp && choosing) {
            chooseApp(entry);
        } else if (entry.clip) {
            // Not recorded: an empty query keeps the clips newest first.
            StrataState.call("clipboard.copy", { id: entry.clip.id }, err => err ? fail("Cannot copy: " + err.message) : close());
        } else if (entry.clipboardMode) {
            showClipboard("palette");
        } else if (entry.clearClips) {
            StrataState.call("clipboard.clear", {}, err => err ? fail(err.message) : done(entry));
        } else if (entry.power) {
            goAhead(entry);
        } else if (entry.desktopAction) {
            // A desktop action (#514): its own Exec, launched as its entry is
            // (named for the entry's id, so portals see the app's id).
            const act = entry.desktopAction;
            StrataState.call("app.launch", {
                exec: act.exec,
                name: act.name,
                cwd: act.cwd,
                terminal: act.terminal
            }, err => err ? fail("Cannot launch " + act.label + ": " + err.message) : done(entry));
        } else if (entry.command) {
            // A running app's command (#524): the app does the work on Invoked.
            // One that opens a view keeps the palette open for it (#527).
            if (!Commands.available(entry)) {
                fail("Not available now");
                return;
            }
            const known = Commands.viewIds(commandsPart);
            StrataState.call("commands.invoke", { key: entry.key }, (err, result) => {
                if (err) {
                    fail("Cannot run " + entry.label + ": " + err.message);
                    return;
                }
                if (!result || !result.opens) {
                    done(entry);
                    return;
                }
                StrataState.call("palette.record", { kind: entry.kind, key: entry.key });
                // Closed meanwhile: the token is not left to run out.
                if (!open)
                    StrataState.call("commands.dismiss", {}, () => {});
                else
                    beginAppView(entry.command, known);
            });
        } else if (entry.app) {
            const app = entry.app;
            StrataState.call("app.launch", {
                exec: app.execString,
                name: app.id,
                cwd: app.workingDirectory || undefined,
                terminal: app.runInTerminal
            }, err => err ? fail("Cannot launch " + app.name + ": " + err.message) : done(entry));
        } else if (entry.spawn) {
            beginSpawn(entry.spawn);
        } else if (entry.rename) {
            beginRename(entry.rename);
        } else if (entry.close) {
            StrataState.call("project.close", { project: entry.close.id }, err => err ? fail(err.message) : close());
        } else if (entry.forget) {
            StrataState.call("project.forget", { project: entry.forget.id }, err => err ? fail(err.message) : close());
        } else if (entry.intake) {
            // The conversation (opened if it has none), then its tab.
            StrataState.call("project.intake.open", { project: entry.intake.id }, (err, result) => {
                if (err) {
                    fail(err.message);
                    return;
                }
                StrataState.call("agent.window.open", { agent: result.agent }, openErr => openErr ? fail(openErr.message) : done(entry));
            });
        } else if (entry.historyHit) {
            openHistoryHit(entry.historyHit);
        } else if (entry.historyMode) {
            showConversations("palette");
        } else if (entry.designList) {
            showDesigns();
        } else if (entry.keysList) {
            showKeys("", "palette");
        } else if (entry.permissionsList) {
            showPermissions();
        } else if (entry.trayItem) {
            activateTrayItem(entry);
        } else if (entry.trayMenu) {
            showTrayMenu({ id: entry.trayMenu.id, name: entry.trayMenu.name, stop: null }, "palette");
        } else if (entry.menuEntry || entry.stopInstance) {
            chooseTrayEntry(entry);
        } else if (entry.grant) {
            // Nothing to open: Tab and Shift+Del change it.
        } else if (entry.shortcut) {
            takeKey(entry.shortcut);
        } else if (entry.designRecord) {
            openDesignRecord(entry.designRecord);
        } else if (entry.goTo) {
            // As the overlay's Agents box: a hosted agent's tab in its
            // project's agent window (opening the project on the way),
            // otherwise its project.
            const to = entry.goTo;
            if (to.agent) {
                AgentWindows.open(to.project, to.agent);
                done(entry);
            } else {
                StrataState.call("project.open", { project: String(to.project) }, err => err ? fail(err.message) : done(entry));
            }
        } else if (entry.moveProject) {
            StrataState.call("project.moveToMonitor", {}, err => err ? fail(err.message) : done(entry));
        } else if (entry.moveWindow) {
            StrataState.call("window.moveToMonitor", {}, err => err ? fail(err.message) : done(entry));
        } else if (entry.focusFor) {
            showFocusDurations(entry.focusFor);
        } else if (entry.recordSound) {
            // Counted as the row's use, as a start was before the step.
            StrataState.call("palette.record", { kind: entry.kind, key: entry.key });
            showRecordSound();
        } else if (entry.opensFor) {
            showOpeners(entry.opensFor);
        } else if (entry.focusCall) {
            StrataState.call("notifications.focus", { project: String(entry.focusCall.project), minutes: entry.focusCall.minutes }, err => err ? fail(err.message) : done(entry));
        } else if (entry.toggle) {
            runToggle(entry);
        } else if (entry.awake) {
            StrataState.call("awake.set", entry.awake, err => err ? fail(err.message) : done(entry));
        } else if (entry.timerCall) {
            // Not recorded: a timer's row is the query itself.
            StrataState.call(entry.timerCall.method, Timers.callParams(entry.timerCall, Date.now()), err => err ? fail(err.message) : close());
        } else if (entry.timerHint) {
            fail(entry.timerHint);
        } else if (entry.driveCall) {
            // Closed first: the call may wait on polkit or udisks, and an
            // unlock's request opens the palette again on its prompt. A
            // failure is a notification.
            const c = entry.driveCall;
            done(entry);
            StrataState.call(c.method, c.params, err => {
                if (err)
                    console.warn("strata: " + c.method + " failed:", err.message);
            });
        } else if (entry.powerCall) {
            StrataState.call(entry.powerCall.method, entry.powerCall.params, err => err ? fail(err.message) : done(entry));
        } else if (entry.reopen) {
            const id = entry.reopen.agent;
            StrataState.call("agent.reopen", { id: id }, (err, result) => {
                if (err) {
                    fail(err.message);
                    return;
                }
                if (typeof result.project !== "number") {
                    done(entry);
                    return;
                }
                StrataState.call("agent.window.open", { agent: id }, openErr => openErr ? fail(openErr.message) : done(entry));
            });
        } else if (entry.remote === "setup") {
            done(entry);
            RemoteAccess.setup("");
        } else if (entry.calendar === "setup") {
            done(entry);
            CalendarAccess.setup();
        } else if (entry.calendar === "forget") {
            StrataState.call("calendar.forget", {}, err => err ? fail(err.message) : done(entry));
        } else if (entry.remoteIntake) {
            StrataState.call("project.intake.remote", entry.remoteIntake, err => err ? fail(err.message) : done(entry));
        } else if (entry.remote === "forget") {
            StrataState.call("agent.remote.forget", {}, err => err ? fail(err.message) : done(entry));
        } else if (entry.handOff) {
            // The palette closes when it is done: the terminal takes focus.
            StrataState.call("agent.handOff", { id: entry.handOff.id }, err => err ? fail(err.message) : close());
        } else if (entry.shareTo) {
            if (entry.disabled) {
                fail("Not available now");
                return;
            }
            shareShot(entry.shareTo);
        } else if (entry.sendTo) {
            sendShot(entry.sendTo);
        } else if (entry.window) {
            StrataState.call("window.focus", { address: entry.window.address }, err => err ? fail(err.message) : done(entry));
        } else if (entry.project) {
            StrataState.call("project.open", { path: entry.project.path }, err => err ? fail(err.message) : done(entry));
        } else if (entry.path) {
            StrataState.call("project.open", { path: entry.path }, err => err ? fail(err.message) : close());
        }
    }

    function runToggle(entry) {
        const t = entry.toggle;
        switch (t.what) {
        case "focus":
            StrataState.call("notifications.focus", { project: String(t.project), enabled: t.on }, err => err ? fail(err.message) : done(entry));
            return;
        case "vpn":
            // Closed at once, as Wi-Fi and Bluetooth: strata-core replies
            // only once NetworkManager has (polkit may take its time), and
            // marks the connection pending meanwhile, which drops its row.
            // A failure stays on the connection (`error`): the shade's list
            // and this entry's hint show it.
            StrataState.call(t.on ? "vpn.up" : "vpn.down", { uuid: t.uuid }, err => {
                if (err)
                    console.warn("strata: vpn", t.on ? "up" : "down", "failed:", err.message);
            });
            break;
        case "wifi":
            system.setWifiEnabled(t.on);
            break;
        case "bluetooth":
            system.bluetooth.setEnabled(t.on);
            break;
        case "output":
        case "mic":
            if (muteWait)
                return;
            muteWait = { entry: entry, what: t.what, muted: t.muted };
            muteTimeout.restart();
            if (t.what === "mic")
                system.setMicMuted(t.muted);
            else
                system.setMuted(t.muted);
            settleMute();
            return;
        }
        done(entry);
    }

    // --- new agent -------------------------------------------------------

    // The name strata-core makes from a prompt (worktree.rs `slug`), so the
    // palette can show it before the agent starts. Only a preview: when the
    // name is left alone the daemon picks it, and adds -2, -3 if it is taken.
    function slug(prompt) {
        const line = prompt.split("\n").find(l => l.trim() !== "") ?? "";
        let out = "";
        for (const word of line.split(/[^A-Za-z0-9]+/).filter(w => w !== "")) {
            const w = word.toLowerCase();
            if (out.length + w.length + (out ? 1 : 0) > 32) {
                if (!out)
                    out = w.slice(0, 32);
                break;
            }
            out += (out ? "-" : "") + w;
        }
        return out || "agent";
    }

    function beginSpawn(project) {
        spawning = project;
        spawnField = "prompt";
        spawnPrompt = "";
        spawnName = "";
        spawnNameEdited = false;
        spawnBusy = false;
        status = "";
        input.text = "";
    }

    function endSpawn() {
        spawning = null;
        status = "";
        // The search that led here is gone with the input; an empty input
        // sends no text change to say so.
        query = "";
        input.text = "";
        refresh(true);
    }

    // Keeps what the input holds in the field it belongs to.
    function storeSpawnField() {
        if (spawnField === "prompt") {
            spawnPrompt = input.text;
        } else {
            spawnName = input.text;
            spawnNameEdited = spawnName.trim() !== "" && spawnName !== slug(spawnPrompt);
        }
    }

    // Tab moves between the prompt and the name.
    function switchSpawnField() {
        storeSpawnField();
        if (spawnField === "prompt") {
            spawnField = "name";
            input.text = spawnNameEdited ? spawnName : slug(spawnPrompt);
        } else {
            spawnField = "prompt";
            input.text = spawnPrompt;
        }
        input.cursorPosition = input.text.length;
    }

    function submitSpawn() {
        if (spawnBusy)
            return;
        storeSpawnField();
        const prompt = spawnPrompt.trim();
        if (!prompt) {
            status = "Type a prompt for the agent first.";
            return;
        }
        const params = { cwd: spawning.path, prompt: prompt };
        // Only a name the user changed is sent; otherwise the daemon names it.
        if (spawnNameEdited)
            params.name = spawnName.trim();
        spawnBusy = true;
        status = "";
        StrataState.call("agent.spawn", params, (err, result) => {
            spawnBusy = false;
            if (!open || !spawning)
                return;
            // Kept open with the text intact, so a name taken or a project
            // outside a repository can be fixed and tried again.
            if (err) {
                status = err.message;
                return;
            }
            StrataState.call("agent.window.open", { agent: result.agent }, openErr => {
                if (openErr) {
                    spawning = null;
                    fail("Started " + result.agent + ", but cannot open its window: " + openErr.message);
                } else {
                    close();
                }
            });
        });
    }

    // --- rename a project -------------------------------------------------

    function beginRename(project) {
        renaming = project;
        renameBusy = false;
        status = "";
        input.text = project.name;
        input.selectAll();
    }

    function endRename() {
        renaming = null;
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    function submitRename() {
        if (renameBusy)
            return;
        const name = input.text.trim();
        if (!name) {
            status = "Type the project's new name first.";
            return;
        }
        if (name === renaming.name) {
            close();
            return;
        }
        renameBusy = true;
        status = "";
        StrataState.call("project.rename", { project: renaming.id, name: name }, err => {
            renameBusy = false;
            if (!open || !renaming)
                return;
            // Kept open with the text intact, so a name taken can be fixed.
            if (err)
                status = err.message;
            else
                close();
        });
    }

    // --- the tray (#343) --------------------------------------------------

    // App id → desktop entry name, for the tray's items.
    function trayNames() {
        const out = {};
        for (const i of StrataState.parts.tray?.items ?? [])
            if (i.appId && !(i.appId in out))
                out[i.appId] = (DesktopEntries.byId(i.appId) ?? DesktopEntries.heuristicLookup(i.appId))?.name ?? "";
        return out;
    }

    // An item's icon: its own, its pixels, then its app's.
    function trayIcon(item) {
        const own = Tray.iconUrl(item.icon, iconFor) || Tray.iconUrl(item.iconFallback, iconFor);
        if (own)
            return own;
        const id = item.appId || item.itemId;
        return id ? iconFor((DesktopEntries.byId(id) ?? DesktopEntries.heuristicLookup(id))?.icon) : "";
    }

    // Enter on an item: activated, or its menu when that is all it has.
    function activateTrayItem(entry) {
        const item = entry.trayItem;
        StrataState.call("tray.activate", { id: item.id }, (err, result) => {
            if (err)
                fail("Cannot activate " + entry.label + ": " + err.message);
            else if (result?.menu)
                showTrayMenu({ id: item.id, name: entry.label, stop: null }, "palette");
            else
                done(entry);
        });
    }

    // A menu, from "<app> menu…" (`from` "palette") or the overlay's chips
    // (`from` "overlay"). `target` is { id, name, stop }: TrayMenus.show's.
    function showTrayMenu(target, from) {
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingKeys || listingPermissions || listingDevices || listingBadges || listingWifi || clipping || searchingHistory || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        trayMenu = {
            id: target.id ?? "",
            name: target.name || "An app",
            from: from,
            stop: target.stop ?? null,
            entries: [],
            path: [],
            loading: !!target.id,
            error: "",
            revision: -1
        };
        if (open) {
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
        fetchTrayMenu(true);
    }

    // The level shown, asked on opening, on entering or leaving a submenu,
    // and again when the app changes it.
    function fetchTrayMenu(resetSelection) {
        const m = trayMenu;
        if (!m || !m.id)
            return;
        const seq = ++trayMenuSeq;
        const parent = m.path.length > 0 ? m.path[m.path.length - 1].id : 0;
        StrataState.call("tray.menu", { id: m.id, parent: parent }, (err, result) => {
            if (!open || !trayMenu || trayMenu.id !== m.id || seq !== trayMenuSeq)
                return;
            // No dbusmenu: the app was asked to show its own. An app in the
            // background still has Stop, so the mode stays for it.
            if (!err && !result && !trayMenu.stop) {
                close();
                return;
            }
            const next = Object.assign({}, trayMenu, { loading: false });
            if (err) {
                next.error = "Cannot read the menu: " + err.message;
            } else {
                next.error = "";
                next.entries = result?.entries ?? [];
                next.revision = result ? (result.revision ?? 0) : -1;
            }
            trayMenu = next;
            refresh(resetSelection);
        });
    }

    // Shows another level: `path` its submenus.
    function goTrayLevel(path) {
        trayMenu = Object.assign({}, trayMenu, { path: path, entries: [], loading: true, error: "" });
        query = "";
        input.text = "";
        status = "";
        refresh(true);
        fetchTrayMenu(true);
    }

    function refreshTrayMenu(resetSelection) {
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
        confirming = -1;
        const selected = results[current] ? results[current].entry.key : null;
        results = Tray.menuRows(trayMenu.entries, query, trayMenu.path.length === 0 ? trayMenu.stop : null);
        const kept = resetSelection || !selected ? -1 : results.findIndex(r => r.entry.key === selected);
        current = Math.max(kept, 0);
    }

    // Enter on a row: into a submenu, the entry chosen, or the app stopped.
    function chooseTrayEntry(entry) {
        const m = trayMenu;
        if (!m)
            return;
        switch (Tray.choice(entry)) {
        case "open":
            goTrayLevel(m.path.concat([{ id: entry.menuEntry.id, label: entry.menuEntry.label }]));
            break;
        case "choose":
            StrataState.call("tray.menuEvent", { id: m.id, entry: entry.menuEntry.id }, err => err ? fail(err.message) : close());
            break;
        case "stop":
            StrataState.call("background.stop", { instance: entry.stopInstance }, err => err ? fail("Cannot stop " + m.name + ": " + err.message) : close());
            break;
        default:
            fail("Not available now");
        }
    }

    // Esc (or Backspace on an empty line): up a level, then out.
    function trayBack() {
        const m = trayMenu;
        if (!m)
            return;
        if (m.path.length > 0) {
            goTrayLevel(m.path.slice(0, -1));
        } else if (m.from === "palette") {
            endTrayMenuState();
            status = "";
            query = "";
            input.text = "";
            refresh(true);
        } else {
            close();
        }
    }

    // What leaving the mode clears: strata-core stops counting its changes,
    // a read still on its way included.
    function endTrayMenuState() {
        const m = trayMenu;
        trayMenu = null;
        trayMenuSeq++;
        if (m && m.id)
            StrataState.call("tray.menuClosed", { id: m.id }, () => {});
    }

    // The open menu's item: gone, it says so; changed, it is read again.
    readonly property var trayMenuItem: trayMenu && trayMenu.id ? ((StrataState.parts.tray?.items ?? []).find(i => i.id === trayMenu.id) ?? null) : null

    onTrayMenuItemChanged: {
        const m = trayMenu;
        if (!open || !m || !m.id || m.loading)
            return;
        if (!trayMenuItem)
            fail(m.name + " has gone from the tray");
        else if (m.revision >= 0 && trayMenuItem.menuRevision > m.revision)
            fetchTrayMenu(false);
    }

    // --- app views (#527) -------------------------------------------------

    // The pick of `command` opens a view: wait for the app to show it.
    // `known` is the part's views before the pick.
    function beginAppView(command, known) {
        appView = Commands.start(command, known);
        status = "";
        query = "";
        input.text = "";
        confirming = -1;
        appActions = null;
        appViewShown = "";
        appViewWait.restart();
        refresh(true);
        input.forceActiveFocus();
        Qt.callLater(syncAppView);
    }

    // A view the app filters (#528): what is typed goes to strata-core,
    // which sends it on to the app, spaced; the answer comes in the part.
    function appViewQuery(text) {
        const call = Commands.queryCall(appView, commandsPart, text);
        if (!call)
            return;
        appViewTyping++;
        // strata-core publishes the part before it answers.
        StrataState.call(call.method, call.params, () => {
            appViewTyping--;
        });
    }

    // The top view's items as rows: the app's order and its sections with
    // nothing typed (or when the app filters), else ranked by strata-core as
    // the search is.
    function refreshAppView(resetSelection) {
        const view = Commands.top(appView, commandsPart);
        if (appView.waiting || !view) {
            rankSeq++;
            rankPending = false;
            activateWhenRanked = false;
            resetOnRank = false;
            results = [];
            current = 0;
            confirming = -1;
            appActions = null;
            appViewShown = JSON.stringify(view);
            return;
        }
        const all = Commands.viewEntries(view, iconFor);
        const selected = results[current]?.entry ?? null;
        const wasConfirming = confirming >= 0 && confirming === current;
        appViewShown = JSON.stringify(view);
        const place = (rows, reset) => {
            results = rows;
            // The list stays on the same item of the same view, else goes.
            appActions = reset ? null : Commands.keepActions(appActions, view, rows);
            const at = !reset && selected && !selected.header ? rows.findIndex(r => !r.entry.header && r.entry.key === selected.key) : -1;
            current = appActions ? appActions.row : at >= 0 ? at : Commands.firstRow(rows);
            confirming = !appActions && at >= 0 && wasConfirming && rows[at].entry.confirm && !rows[at].entry.disabled ? at : -1;
        };
        if (query.trim() === "" || view.filter === "app") {
            rankSeq++;
            rankPending = false;
            activateWhenRanked = false;
            resetOnRank = false;
            place(Commands.viewRows(all, null, query, view.filter), resetSelection);
            return;
        }
        const seq = ++rankSeq;
        resetOnRank = resetOnRank || resetSelection;
        rankPending = true;
        const q = query;
        StrataState.call("palette.rank", { query: q, items: Commands.rankItems(all), limit: 200 }, (err, ranked) => {
            if (seq !== rankSeq || !appView)
                return;
            rankPending = false;
            const reset = resetOnRank;
            resetOnRank = false;
            place(Commands.viewRows(all, err ? null : ranked, q, view.filter), reset);
            if (activateWhenRanked) {
                activateWhenRanked = false;
                activate(current);
            }
        });
    }

    // The session against the part, after a change to it or an answer.
    function syncAppView() {
        if (!open || !appView || appViewCalls > 0 || !commandsPart)
            return;
        const r = Commands.sync(appView, commandsPart);
        if (r.ended) {
            leaveAppView(Commands.bar(appView, commandsPart).appName + " closed the view", true);
            return;
        }
        appView = r.state;
        if (!appView.waiting)
            appViewWait.stop();
        if (r.back) {
            appViewCalls++;
            StrataState.call("commands.back", { view: r.back }, () => {
                appViewCalls--;
                Qt.callLater(syncAppView);
            });
        }
        if (r.entered) {
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            appActions = null;
            refresh(true);
        } else if (JSON.stringify(Commands.top(appView, commandsPart)) !== appViewShown) {
            refresh(false);
        }
    }

    // The app did not show its view in time.
    function appViewTimedOut() {
        if (!appView || !appView.waiting)
            return;
        appView = Commands.expired(appView);
        refresh(true);
    }

    // Enter on an item of the view: choose it (a second Enter first when
    // the app asked for one). An item that opens waits for the app's next view.
    function activateAppItem(index) {
        const entry = results[index]?.entry;
        if (!entry || entry.header)
            return;
        appActions = null;
        const why = Commands.canChoose(appView, commandsPart, entry, appViewTyping > 0);
        if (why === "waiting" || why === "gone" || why === "pending")
            return;
        if (why === "disabled") {
            fail("Not available now");
            return;
        }
        if (entry.confirm && confirming !== index) {
            confirming = index;
            return;
        }
        const view = Commands.top(appView, commandsPart);
        const known = Commands.viewIds(commandsPart);
        appViewCalls++;
        StrataState.call("commands.choose", { view: view.id, item: entry.key }, (err, result) => {
            appViewCalls--;
            if (!open || !appView)
                return;
            if (err) {
                fail("Cannot choose " + entry.appItem.label + ": " + err.message);
                Qt.callLater(syncAppView);
                return;
            }
            if (result && result.opens) {
                appView = Commands.picked(appView, entry.appItem, known);
                appViewWait.restart();
                query = "";
                input.text = "";
                status = "";
                confirming = -1;
                refresh(true);
                Qt.callLater(syncAppView);
            } else {
                // strata-core ended the session; items are not remembered.
                appView = Object.assign({}, appView, { ended: true });
                close();
            }
        });
    }

    // Tab on the selected item: list its actions under the row, or close the
    // list.
    function toggleAppActions() {
        if (appActions) {
            appActions = null;
            return;
        }
        const entry = results[current]?.entry;
        if (!entry || entry.header)
            return;
        const why = Commands.canListActions(appView, commandsPart, entry, appViewTyping > 0);
        if (why === "disabled") {
            fail("Not available now");
            return;
        }
        if (why !== "")
            return;
        confirming = -1;
        appActions = Commands.openActions(appView, commandsPart, entry, current);
    }

    // Up or Down in the list of actions.
    function moveAppAction(delta) {
        const entry = results[appActions.row]?.entry;
        if (!entry) {
            appActions = null;
            return;
        }
        appActions = Commands.moveAction(appActions, entry, delta);
    }

    // Enter (or a click) on line `index` of the list of actions. "Enter:
    // default" is the row's own Enter; an action ends the session in
    // strata-core, with no view to wait for.
    function chooseAppAction(index) {
        if (!appActions)
            return;
        const list = Object.assign({}, appActions, { index: index });
        const entry = results[list.row]?.entry;
        if (!entry) {
            appActions = null;
            return;
        }
        const call = Commands.actionCall(list, entry);
        if (!call) {
            appActions = null;
            activateAppItem(list.row);
            return;
        }
        const why = Commands.canChoose(appView, commandsPart, entry, appViewTyping > 0);
        if (why === "waiting" || why === "gone" || why === "pending")
            return;
        if (why === "disabled") {
            fail("Not available now");
            return;
        }
        appViewCalls++;
        StrataState.call(call.method, call.params, err => {
            appViewCalls--;
            if (!open || !appView)
                return;
            if (err) {
                appActions = null;
                fail("Cannot choose " + entry.appItem.label + ": " + err.message);
                Qt.callLater(syncAppView);
                return;
            }
            // strata-core ended the session; an action never opens a view.
            appView = Object.assign({}, appView, { ended: true });
            close();
        });
    }

    // Esc (or Backspace on an empty line): back a view, then to the search.
    function appViewBack() {
        if (!appView || appViewCalls > 0)
            return;
        const r = Commands.back(appView, commandsPart);
        if (r.call) {
            appViewCalls++;
            StrataState.call(r.call.method, r.call.params, () => {
                appViewCalls--;
                if (appView)
                    Qt.callLater(syncAppView);
            });
        }
        if (r.toSearch) {
            // r.call has ended the session in strata-core already.
            leaveAppView("", false);
            return;
        }
        appView = r.state;
        status = "";
        query = "";
        input.text = "";
        confirming = -1;
        appActions = null;
        if (!appView.waiting)
            appViewWait.stop();
        refresh(true);
    }

    // Back to the search, saying why when `note` is set.
    function leaveAppView(note, dismiss) {
        endAppViewState(dismiss);
        query = "";
        input.text = "";
        confirming = -1;
        appActions = null;
        refresh(true);
        // After the input is cleared: its change clears the status.
        status = note;
    }

    // What leaving the mode clears; strata-core is told, unless it ended the
    // session itself (`dismiss` false, or a choice that closed it).
    function endAppViewState(dismiss) {
        const v = appView;
        appView = null;
        appActions = null;
        appViewWait.stop();
        appViewShown = "";
        if (v && !v.ended && dismiss !== false)
            StrataState.call("commands.dismiss", {}, () => {});
    }

    // strata-core restarted: its views are gone.
    function appViewResynced() {
        if (open && appView && Commands.restarted(appView, commandsPart))
            leaveAppView("strata restarted", true);
    }

    // --- app shortcuts ----------------------------------------------------

    // The rows: shortcuts.js's, named by their apps' desktop entries.
    function keyEntries() {
        const all = StrataState.parts.appShortcuts ?? [];
        const list = keysApp ? Shortcuts.forApp(all, keysApp) : all;
        const names = {};
        for (const s of list)
            if (s.appId && !(s.appId in names))
                names[s.appId] = (DesktopEntries.byId(s.appId) ?? DesktopEntries.heuristicLookup(s.appId))?.name ?? "";
        return Shortcuts.entries(list, names);
    }

    // "App shortcuts…" (`from` "palette"), or an app's ConfigureShortcuts
    // (`from` "app", only `app`'s; Esc closes).
    function showKeys(app, from) {
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingPermissions || listingDevices || listingBadges || listingWifi || clipping || searchingHistory || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        listingKeys = true;
        keysApp = app ?? "";
        keysFrom = from;
        if (open) {
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
    }

    // What leaving the mode clears; a key being taken is let go.
    function endKeysState() {
        endTaking();
        listingKeys = false;
        keysApp = "";
    }

    // Esc: back to the search, or closed.
    function endKeys() {
        if (keysFrom !== "palette") {
            close();
            return;
        }
        endKeysState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Enter: the next key pressed is the shortcut's new one.
    function takeKey(s) {
        keysTaking = s;
        keysHeld = 0;
        status = "";
        StrataState.call("shortcuts.capture", { on: true }, err => {
            if (err)
                fail("Cannot take a key: " + err.message);
        });
    }

    function endTaking() {
        if (!keysTaking)
            return;
        keysTaking = null;
        keysHeld = 0;
        StrataState.call("shortcuts.capture", { on: false }, err => {
            if (err)
                console.warn("strata: shortcuts.capture failed:", JSON.stringify(err));
        });
    }

    // A key while one is being taken: modifiers show as they are held, Esc
    // keeps the old key, anything else becomes the shortcut's.
    function takeKeyEvent(event) {
        const c = Shortcuts.captured(event.key, event.modifiers);
        if (c.cancel) {
            endTaking();
            return;
        }
        if (!c.done) {
            keysHeld = event.modifiers;
            return;
        }
        const s = keysTaking;
        endTaking();
        if (!c.key) {
            fail("That key can't be a shortcut");
            return;
        }
        StrataState.call("shortcuts.rebind", { name: s.name, key: c.key }, err => {
            if (err)
                fail(err.message);
        });
    }

    // Shift+Delete: the selected shortcut is removed; the row after it is
    // selected once the part says it is gone.
    function removeShortcut() {
        const item = results[current];
        if (!item || !item.entry.shortcut || rankPending)
            return;
        const s = item.entry.shortcut;
        StrataState.call("shortcuts.remove", { name: s.name }, err => {
            if (err)
                fail(err.message);
            else
                status = "";
        });
    }

    // --- pairing a Bluetooth device (#438) ---------------------------------

    function deviceEntries() {
        const icons = {};
        for (const d of system.bluetooth.nearbyDevices)
            if (d.icon && !(d.icon in icons))
                icons[d.icon] = iconFor(d.icon);
        const pairing = pairingAddress ? { address: pairingAddress } : null;
        return Bt.entries(system.bluetooth.nearbyDevices, pairing, pairErrors, icons);
    }

    // "Pair a Bluetooth device…" (`from` "palette": Esc goes back to the
    // search) or `palette bluetooth` (`from` "bind": Esc closes).
    function showDevices(from) {
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingKeys || listingPermissions || listingBadges || listingWifi || clipping || searchingHistory || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        listingDevices = true;
        devicesFrom = from;
        pairErrors = {};
        if (open) {
            focusFor = null;
            recordSound = false;
            opensFor = null;
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
    }

    // Enter on a device: pairs it, and closes once it is paired. A call
    // already out waits for its answer.
    function pairDevice(address) {
        if (pairingAddress !== "" || !address)
            return;
        const seq = ++pairSeq;
        pairingAddress = address;
        pairCancelled = false;
        const errors = Object.assign({}, pairErrors);
        delete errors[address];
        pairErrors = errors;
        StrataState.call("bluetooth.pair", { address: address }, err => {
            if (seq !== pairSeq)
                return;
            pairingAddress = "";
            if (!err) {
                close();
                return;
            }
            const why = Bt.failure(err, pairCancelled);
            pairCancelled = false;
            if (why !== "") {
                const next = Object.assign({}, pairErrors);
                next[address] = why;
                pairErrors = next;
            }
        });
    }

    // Esc while pairing, or leaving the mode with a pairing out.
    function cancelPairing() {
        if (pairingAddress === "")
            return;
        pairCancelled = true;
        StrataState.call("bluetooth.cancel", {}, err => {
            if (err)
                console.warn("strata: bluetooth.cancel failed:", JSON.stringify(err));
        });
    }

    // What leaving the mode clears: a pairing still out is cancelled, and
    // its answer, when it comes, is for nobody.
    function endDevicesState() {
        if (listingDevices)
            cancelPairing();
        listingDevices = false;
        pairingAddress = "";
        pairSeq++;
        pairCancelled = false;
        pairErrors = {};
    }

    // Esc: cancels the pairing in progress; else back to the search, or
    // closed when the IPC call opened it.
    function endDevices() {
        if (pairingAddress !== "") {
            cancelPairing();
            return;
        }
        if (devicesFrom !== "palette") {
            close();
            return;
        }
        endDevicesState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // --- every app badge (#563) ----------------------------------------------

    // The rows: badgelist.js's, with their apps' icons.
    function badgeEntries() {
        const part = StrataState.connected ? (StrataState.parts.badges ?? null) : null;
        const icons = {};
        for (const b of Badges.list(part))
            if (b.app && !(b.app in icons))
                icons[b.app] = iconFor(badgeEntryOf(b.app)?.icon);
        return BadgeRows.entries(part, icons);
    }

    function badgeEntryOf(id) {
        return id ? (DesktopEntries.byId(id) ?? DesktopEntries.heuristicLookup(id)) : null;
    }

    // The Apps box's "+N more" (`from` "overlay": Esc closes).
    function showBadges(from) {
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingKeys || listingPermissions || listingDevices || listingWifi || clipping || searchingHistory || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        listingBadges = true;
        badgesFrom = from;
        if (open) {
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
    }

    // Enter on a badge: as a click on its chip in the shade. The answer to
    // window.list comes later: a palette closed or moved on meanwhile is
    // left alone.
    function activateBadge(entry) {
        Badges.activate(entry.badge, StrataState.call, badgeEntryOf, acted => {
            if (!open || !listingBadges)
                return;
            if (acted)
                close();
            else
                fail("Can't open " + entry.label);
        });
    }

    function endBadgesState() {
        listingBadges = false;
    }

    // Esc: back to the search, or closed when the shade opened it.
    function endBadges() {
        if (badgesFrom !== "palette") {
            close();
            return;
        }
        endBadgesState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // --- joining a Wi-Fi network (#432) -------------------------------------

    // The rows: wifi.js's, from the palette's SystemInfo, with strata-core's
    // join under way and failures.
    function wifiEntries() {
        const errors = Object.assign({}, coreWifi?.errors ?? {}, wifiErrors);
        const joining = wifiWaiting || (coreWifi?.joining ?? "");
        return Wifi.entries(system.nearbyNetworks, joining, errors);
    }

    // "Join Wi-Fi network…" (`from` "palette": Esc goes back to the
    // search), `palette wifi` ("bind") or the shade ("overlay": Esc
    // closes). `target` is WifiJoin.show's: { ssid } goes straight to that
    // network's join, { other } to a hidden one's name.
    function showWifi(from, target) {
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingKeys || listingPermissions || listingDevices || listingBadges || clipping || searchingHistory || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        listingWifi = true;
        wifiFrom = from;
        wifiErrors = {};
        if (open) {
            focusFor = null;
            recordSound = false;
            opensFor = null;
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
        if (target?.other) {
            beginWifiName();
        } else if (target?.ssid) {
            const n = system.nearbyNetworks.find(x => x.name === target.ssid);
            if (n)
                joinNetwork(n);
            else
                startJoin(target.ssid, false);
        }
    }

    // Enter on a network (Wifi.action says what it takes).
    function joinNetwork(n) {
        switch (Wifi.action(n)) {
        case "current":
            return;
        case "saved":
            system.joinWifi(n.name);
            close();
            return;
        case "enterprise":
            status = n.name + " is an enterprise network: set it up with nmcli.";
            return;
        default:
            startJoin(n.name, false);
        }
    }

    // `wifi.join`: the palette waits in the list, and the password prompt
    // takes the input when NetworkManager asks (syncSecrets); once the
    // join is over (wifiJoinMoved) it closes, or the row says why not.
    function startJoin(ssid, hidden) {
        if (wifiWaiting !== "" || !ssid)
            return;
        const errors = Object.assign({}, wifiErrors);
        delete errors[ssid];
        wifiErrors = errors;
        wifiWaiting = ssid;
        wifiAttempt = 0;
        status = "Joining " + ssid + "…";
        StrataState.call("wifi.join", { ssid: ssid, hidden: hidden }, (err, result) => {
            if (wifiWaiting !== ssid)
                return;
            if (err) {
                wifiWaiting = "";
                status = "";
                const next = Object.assign({}, wifiErrors);
                next[ssid] = err.message;
                wifiErrors = next;
                return;
            }
            // The reply can come before the part's change, or after the
            // join's end: the attempt number tells which.
            wifiAttempt = result?.attempt ?? 0;
            wifiJoinMoved();
        });
        syncSecrets();
    }

    // The `wifi` part changed: the join waited on is under way, or over.
    function wifiJoinMoved() {
        if (wifiWaiting === "" || wifiAttempt === 0)
            return;
        // Not there yet, or still under way.
        if ((coreWifi?.attempt ?? 0) < wifiAttempt || (coreWifi?.joining ?? "") !== "")
            return;
        const ssid = wifiWaiting;
        const why = (coreWifi?.errors ?? {})[ssid] ?? "";
        wifiWaiting = "";
        wifiAttempt = 0;
        if (secretFor && secretFor.from === "join")
            endSecretState();
        if (why === "") {
            if (open && listingWifi)
                close();
            return;
        }
        status = "";
        if (open && listingWifi) {
            input.text = "";
            refresh(false);
        }
    }

    // "Other network…": the input takes a hidden network's name.
    function beginWifiName() {
        wifiNaming = true;
        status = "";
        input.text = "";
        input.forceActiveFocus();
    }

    function endWifiName() {
        wifiNaming = false;
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    function submitWifiName() {
        const name = input.text.trim();
        if (!name) {
            status = "Type the network's name first.";
            return;
        }
        endWifiName();
        startJoin(name, true);
    }

    // What leaving the mode clears. A join already out goes on: its
    // password, if NetworkManager asks, opens the palette again.
    function endWifiState() {
        listingWifi = false;
        wifiNaming = false;
        wifiWaiting = "";
        wifiAttempt = 0;
        wifiErrors = {};
    }

    // Esc in the list: back to the search, or closed when the shade or the
    // bind opened it.
    function endWifi() {
        if (wifiFrom !== "palette") {
            close();
            return;
        }
        endWifiState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // --- NetworkManager's secrets (#432) -----------------------------------

    // The `secrets` part changed (or the palette closed, or the screen
    // unlocked): say every request listed is shown, end the prompt whose
    // request is gone, and take the next one when the palette is free.
    function syncSecrets() {
        const list = secretRequests;
        const shown = {};
        const done = {};
        for (const r of list) {
            const id = String(r.id);
            if (secretsShown[id])
                shown[id] = true;
            else {
                shown[id] = true;
                // Shown, also while held behind the lock or another mode,
                // so it does not fail for waiting.
                StrataState.call(Drv.requestMethod(r, "shown"), { id: r.id }, err => {
                    if (err)
                        console.warn("strata: " + Drv.requestMethod(r, "shown") + " failed:", err.message);
                });
            }
            if (secretsDone[id])
                done[id] = true;
        }
        secretsShown = shown;
        secretsDone = done;
        if (secretFor) {
            if (list.some(r => r.id === secretFor.request.id))
                return;
            // Answered and over, or NetworkManager withdrew it. A wrong
            // answer comes back as a new request (`retry`), taken below
            // in its place.
            const from = secretFor.from;
            endSecretState();
            if (from === "network") {
                const again = Wifi.pending(list, done);
                if (again && open && !locked)
                    beginSecret(again, "network");
                else if (open)
                    close();
                return;
            }
            if (open)
                refresh(false);
        }
        if (locked)
            return;
        // The palette's own join waits for this one.
        if (open && listingWifi && wifiWaiting !== "") {
            const mine = Wifi.forJoin(list.filter(r => !done[String(r.id)]), wifiWaiting);
            if (mine)
                beginSecret(mine, "join");
            return;
        }
        // In use otherwise: the request waits until it closes.
        if (open)
            return;
        const next = Wifi.pending(list, done);
        if (next) {
            show();
            beginSecret(next, "network");
        }
    }

    function beginSecret(r, from) {
        secretFor = { request: r, step: 0, values: {}, from: from };
        secretShown = false;
        secretSending = false;
        status = "";
        input.text = "";
        input.forceActiveFocus();
    }

    // Enter: the field's value is kept and the next field taken; the last
    // sends them all.
    function submitSecretField() {
        if (!secretFor || secretSending)
            return;
        const r = secretFor.request;
        const field = r.fields[secretFor.step];
        const value = input.text;
        if (value === "") {
            status = "Type the " + field.label.toLowerCase() + " first.";
            return;
        }
        const values = Object.assign({}, secretFor.values);
        values[field.key] = value;
        input.text = "";
        status = "";
        if (secretFor.step + 1 < r.fields.length) {
            const step = secretFor.step + 1;
            secretFor = { request: r, step: step, values: values, from: secretFor.from };
            secretShown = false;
            const next = r.fields[step];
            if (!next.secret && values[next.key])
                input.text = values[next.key];
            return;
        }
        const params = Wifi.answer(r, values);
        // Not kept past the call.
        secretFor = { request: r, step: secretFor.step, values: {}, from: secretFor.from };
        if (!params)
            return;
        secretSending = true;
        status = r.kind === "wifi" ? "Joining " + Wifi.subject(r) + "…" : r.kind === "drive" ? "Unlocking " + r.subject + "…" : "Checking…";
        const done = Object.assign({}, secretsDone);
        done[String(r.id)] = true;
        secretsDone = done;
        StrataState.call(Drv.requestMethod(r, "respond"), params, err => {
            if (err && secretFor && secretFor.request.id === r.id) {
                secretSending = false;
                status = err.message;
            }
        });
    }

    // Shift+Tab: back to the field before, its value to type again (a
    // shown one is put back).
    function backSecretField() {
        if (!secretFor || secretFor.step === 0 || secretSending)
            return;
        const r = secretFor.request;
        const step = secretFor.step - 1;
        const values = Object.assign({}, secretFor.values);
        const field = r.fields[step];
        const prior = field.secret ? "" : (values[field.key] ?? "");
        delete values[field.key];
        secretFor = { request: r, step: step, values: values, from: secretFor.from };
        secretShown = false;
        input.text = prior;
        status = "";
    }

    // Esc: NetworkManager is told the user cancelled (closing does it).
    // In the Wi-Fi list, back to it: the join ends, and its row says so.
    function cancelSecret() {
        if (secretFor?.from === "join") {
            endSecretState();
            status = "";
            refresh(false);
            return;
        }
        close();
    }

    // What ending the prompt clears. A request not answered yet is
    // cancelled: NetworkManager is told no answer is coming.
    function endSecretState() {
        if (!secretFor)
            return;
        const r = secretFor.request;
        secretFor = null;
        secretShown = false;
        secretSending = false;
        input.text = "";
        if (secretsDone[String(r.id)])
            return;
        const done = Object.assign({}, secretsDone);
        done[String(r.id)] = true;
        secretsDone = done;
        StrataState.call(Drv.requestMethod(r, "cancel"), { id: r.id }, err => {
            if (err)
                console.warn("strata: " + Drv.requestMethod(r, "cancel") + " failed:", err.message);
        });
    }

    // The screen locked: what was typed goes, and the request waits for
    // the unlock (syncSecrets takes it again then).
    function holdSecret() {
        secretFor = null;
        secretShown = false;
        secretSending = false;
        input.text = "";
        close();
    }

    // --- permissions -------------------------------------------------------

    // The rows: permissions.js's, named and drawn from their apps' desktop
    // entries.
    function permissionEntries() {
        const names = {};
        const icons = {};
        for (const g of grants) {
            if (!g.app || g.app in names)
                continue;
            const d = DesktopEntries.byId(g.app) ?? DesktopEntries.heuristicLookup(g.app);
            names[g.app] = d?.name ?? "";
            icons[g.app] = iconFor(d?.icon);
        }
        return Permissions.entries(grants, names, icons);
    }

    // "Permissions…": the list replaces the search until Esc.
    function showPermissions() {
        focusFor = null;
        recordSound = false;
        opensFor = null;
        listingPermissions = true;
        grants = [];
        grantsError = false;
        permsNote = null;
        query = "";
        input.text = "";
        status = "";
        confirming = -1;
        refresh(true);
        input.forceActiveFocus();
        loadPermissions();
    }

    // Asked on opening, and again on each `permissions.changed`; only the
    // latest answer counts.
    function loadPermissions() {
        const seq = ++grantsSeq;
        grantsLoading = true;
        StrataState.call("permissions.list", {}, (err, result) => {
            if (!open || !listingPermissions || seq !== grantsSeq)
                return;
            grantsLoading = false;
            grantsError = !!err;
            grants = err ? [] : (result?.grants ?? []);
            refresh(false);
        });
    }

    function endPermissionsState() {
        listingPermissions = false;
        grants = [];
        grantsSeq++;
        grantsLoading = false;
        permsNote = null;
    }

    // Esc: back to the search.
    function endPermissions() {
        endPermissionsState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Tab ("next") or Shift+Delete ("remove") on the selected grant. The
    // row changes when the store says it did (permissions.changed).
    function changePermission(change) {
        const item = results[current];
        if (!item || !item.entry.grant || rankPending)
            return;
        const g = item.entry.grant;
        // Set in Nix: fixed, nothing to change here.
        if (g.nix)
            return;
        const value = change === "next" ? Permissions.next(g) : null;
        if (change === "next" && !value)
            return;
        const which = { table: g.table, id: g.id, app: g.app };
        const method = value ? "permissions.set" : "permissions.remove";
        if (value)
            which.value = value;
        const names = {};
        names[g.app] = item.entry.appName;
        const text = Permissions.note(g, value ?? "remove", names);
        StrataState.call(method, which, err => {
            if (err) {
                fail(err.message);
                return;
            }
            status = "";
            // A revoked row is gone: its note stays until the selection
            // moves.
            permsNote = text ? { key: item.entry.key, text: text, gone: !value } : null;
            if (open && listingPermissions)
                loadPermissions();
        });
    }

    // --- the design list --------------------------------------------------

    // The rows: designs.js's, with their project's colour.
    function designEntries() {
        const list = Designs.entries(designs, StrataState.projects, Date.now());
        for (const e of list) {
            const p = e.project;
            e.swatch = p && typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
        }
        return list;
    }

    // "Open design…": the list replaces the search until Esc.
    function showDesigns() {
        focusFor = null;
        recordSound = false;
        opensFor = null;
        listingDesigns = true;
        designs = [];
        designsLoading = true;
        designsError = false;
        query = "";
        input.text = "";
        status = "";
        confirming = -1;
        refresh(true);
        input.forceActiveFocus();
        StrataState.call("agent.design.list", {}, (err, list) => {
            if (!open || !listingDesigns)
                return;
            designsLoading = false;
            designsError = !!err;
            designs = err ? [] : (list ?? []);
            refresh(false);
        });
    }

    // Esc: back to the search.
    function endDesigns() {
        listingDesigns = false;
        designs = [];
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Enter: the design shown beside its session again. As the user's own
    // choice it opens straight away; a refusal stays on the status line.
    function openDesignRecord(d) {
        const refusal = Designs.refusal(d);
        if (refusal) {
            fail(refusal);
            return;
        }
        StrataState.call("agent.design.open", {
            agent: d.agent,
            design: d.id
        }, err => err ? fail(err.message) : close());
    }

    // Shift+Delete: the selected design is forgotten (its file stays); the
    // row after it is selected.
    function forgetDesign() {
        const item = results[current];
        if (!item || !item.entry.designRecord || rankPending)
            return;
        const d = item.entry.designRecord;
        StrataState.call("agent.design.forget", {
            agent: d.agent,
            design: d.id
        }, err => {
            if (err) {
                fail(err.message);
                return;
            }
            if (!open || !listingDesigns)
                return;
            const at = results.findIndex(r => r.entry.designRecord && r.entry.designRecord.id === d.id);
            if (at >= 0)
                current = at + 1 < results.length ? at + 1 : Math.max(at - 1, 0);
            status = "";
            designs = designs.filter(x => x.id !== d.id);
            refresh(false);
        });
    }

    // Group headers (picking an agent) are passed over.
    function move(delta) {
        if (results.length === 0)
            return;
        current = Send.step(results, current, delta);
        confirming = -1;
        appActions = null;
        permsNote = null;
    }

    // --- the conversation search ------------------------------------------

    // "Search conversations…" (`from` "palette": Esc goes back to the
    // search) or `palette conversations` (`from` "bind": Esc closes).
    function showConversations(from) {
        // Over another mode: that one is left the way closing would.
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingKeys || listingPermissions || listingDevices || listingBadges || listingWifi || clipping || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        searchingHistory = true;
        historyFrom = from;
        historyScope = Conversations.startScope(StrataState.projects.find(p => p.id === StrataState.hyprland?.activeProject) ?? null);
        historyAll = false;
        historyHits = [];
        historyLoading = true;
        historyError = false;
        if (open) {
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
    }

    // What leaving the mode clears.
    function endHistoryState() {
        searchingHistory = false;
        historyHits = [];
        historyLoading = false;
        historyTimer.stop();
    }

    // Esc: back to the search, or closed when the IPC call opened it.
    function endHistory() {
        if (historyFrom !== "palette") {
            close();
            return;
        }
        endHistoryState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Tab: the focused project's sessions, or every project's.
    function switchHistoryScope() {
        if (!historyScope)
            return;
        historyAll = !historyAll;
        status = "";
        refresh(true);
    }

    // A search after the typing stops; Enter meanwhile waits for it.
    function refreshHistory(resetSelection) {
        const seq = ++rankSeq;
        resetOnRank = resetOnRank || resetSelection;
        rankPending = true;
        historyTimer.seq = seq;
        historyTimer.restart();
    }

    Timer {
        id: historyTimer

        property int seq: 0

        interval: 120
        onTriggered: root.searchHistory(seq)
    }

    function searchHistory(seq) {
        if (seq !== rankSeq || !open || !searchingHistory)
            return;
        historyLoading = true;
        StrataState.call("agent.history.search", Conversations.params(query, historyScope, historyAll), (err, result) => {
            if (seq !== rankSeq || !open || !searchingHistory)
                return;
            historyLoading = false;
            historyError = !!err;
            historyHits = err ? [] : (result?.hits ?? []);
            showHistoryHits();
        });
    }

    // The hits as rows: an open session's dot coloured by its state, as
    // the session entries are; a closed one's faint, a discarded one's
    // fainter; a parked idea has its glyph.
    function showHistoryHits() {
        rankPending = false;
        const reset = resetOnRank;
        resetOnRank = false;
        const selected = results[current] ? results[current].entry : null;
        const agents = StrataState.parts.agents ?? [];
        const list = Conversations.entries(historyHits, query, historyAll || !historyScope, Date.now());
        for (const e of list) {
            const h = e.historyHit;
            if (h.kind === "idea")
                continue;
            const live = h.state === "open" ? agents.find(a => a.id === h.agent) : null;
            e.swatch = live ? stateColour(live) : h.state === "closed" ? Theme.subtle : Qt.alpha(Theme.subtle, 0.4);
        }
        results = list.map(e => ({ entry: e, positions: e.positions }));
        let at = -1;
        if (!reset && selected)
            at = results.findIndex(r => r.entry.key === selected.key);
        current = Math.max(at, 0);
        confirming = -1;
        if (activateWhenRanked) {
            activateWhenRanked = false;
            activate(current);
        }
    }

    // Enter on a hit: an open session's tab, a closed session reopened in
    // its tab, a parked idea resumed in its project's intake tab.
    function openHistoryHit(h) {
        const refusal = Conversations.refusal(h);
        if (refusal) {
            fail(refusal);
            return;
        }
        const openTab = agent => StrataState.call("agent.window.open", { agent: agent }, err => err ? fail(err.message) : close());
        if (h.kind === "idea") {
            StrataState.call("project.idea.resume", { id: h.idea }, (err, result) => {
                if (err)
                    fail(err.message);
                else
                    openTab(result.intake.agent);
            });
        } else if (h.state === "open") {
            const live = (StrataState.parts.agents ?? []).find(a => a.id === h.agent);
            if (live && live.hosted && typeof live.projectId === "number") {
                AgentWindows.open(live.projectId, live.id);
                close();
            } else {
                openTab(h.agent);
            }
        } else {
            StrataState.call("agent.reopen", { id: h.agent }, (err, result) => {
                if (err)
                    fail(err.message);
                else if (typeof result.project !== "number")
                    close();
                else
                    openTab(h.agent);
            });
        }
    }

    // --- clipboard history -------------------------------------------------

    function showClipboard(from) {
        // Mod+V over another mode leaves it the way closing would.
        if (open && (sending || sharing || choosing || filing || typing || listingDesigns || listingKeys || listingPermissions || listingDevices || listingBadges || listingWifi || searchingHistory || focusFor || recordSound || opensFor || trayMenu || appView))
            close();
        clipping = true;
        clipsFrom = from;
        clips = [];
        clipsLoading = true;
        clipsEnabled = true;
        clipsError = false;
        if (open) {
            query = "";
            input.text = "";
            status = "";
            confirming = -1;
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
        StrataState.call("clipboard.list", {}, (err, result) => {
            if (!open || !clipping)
                return;
            clipsLoading = false;
            if (err) {
                clipsError = true;
                clips = [];
            } else {
                clipsEnabled = result.enabled !== false;
                clips = result.entries ?? [];
            }
            refresh(false);
        });
    }

    // Esc after the "Clipboard history" action: back to the search.
    function endClipboard() {
        clipping = false;
        clips = [];
        endHistoryState();
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Shift+Delete: the selected clip is forgotten (and the clipboard
    // emptied, if it is still on it); the row after it is selected.
    function forgetSelected() {
        const item = results[current];
        if (!item || !item.entry.clip || rankPending)
            return;
        const id = item.entry.clip.id;
        StrataState.call("clipboard.forget", { id: id }, err => {
            if (err) {
                fail(err.message);
                return;
            }
            if (!open || !clipping)
                return;
            const at = results.findIndex(r => r.entry.clip && r.entry.clip.id === id);
            if (at >= 0)
                current = at + 1 < results.length ? at + 1 : Math.max(at - 1, 0);
            clips = clips.filter(c => c.id !== id);
            refresh(false);
        });
    }

    // --- send a screenshot to an agent -------------------------------------

    function beginSend(params) {
        if (!params || typeof params.shot !== "number")
            return;
        // Over a share or a chooser: that one is cancelled.
        if (open && (sharing || choosing || filing))
            close();
        // A pick replacing another: strata-core has offered that one's toast
        // again already, so it is not cancelled here.
        sending = {
            shot: params.shot,
            project: typeof params.project === "number" ? params.project : null,
            image: params.image ?? "",
            // A screen recording (#434): no preview.
            recording: params.recording === true,
            // Its types, for the apps' share targets (#574).
            mimes: Array.isArray(params.mimes) ? params.mimes : [params.recording === true ? "video/mp4" : "image/png"]
        };
        spawning = null;
        renaming = null;
        listingDesigns = false;
        designs = [];
        endKeysState();
        endPermissionsState();
        endDevicesState();
        endBadgesState();
        endWifiState();
        endSecretState();
        endTrayMenuState();
        endAppViewState();
        focusFor = null;
        recordSound = false;
        opensFor = null;
        // Over the clipboard history: the pick replaces it, keys and all.
        clipping = false;
        clips = [];
        endHistoryState();
        status = "";
        if (open) {
            query = "";
            input.text = "";
            refresh(true);
            input.forceActiveFocus();
        } else {
            show();
        }
    }

    function sendShot(to) {
        const shot = sending.shot;
        // Chosen: closing is no cancel.
        sending = null;
        close();
        // A refusal comes back as a toast from strata-core, with the file.
        StrataState.call("screenshot.send", Object.assign({ shot: shot }, to), err => {
            if (err)
                console.warn("strata: screenshot not sent:", err.message);
        });
    }

    // An app's share target (#574): strata-core offers the shot to the app.
    // One that opens a view says so with `sendto.opened`, which opens the
    // palette on it again.
    function shareShot(to) {
        const shot = sending.shot;
        // Chosen: closing is no cancel.
        sending = null;
        close();
        // A refusal comes back as a toast from strata-core, with the file.
        StrataState.call("screenshot.share", { shot: shot, app: to.app, target: to.target }, err => {
            if (err)
                console.warn("strata: screenshot not shared:", err.message);
        });
    }

    // `sendto.opened`: a share target that opens was picked (here or on the
    // toast). The palette waits for the app's view, as after a command that
    // opens one.
    function beginShareView(params) {
        if (!params || typeof params.app !== "string")
            return;
        // An app's view up already was replaced in strata-core by this
        // share's token: it is left without telling strata-core, which
        // would end the new session too.
        endAppViewState(false);
        if (open)
            close();
        const known = Commands.viewIds(commandsPart);
        if (!open)
            show();
        beginAppView({ app: params.app, appName: params.appName || params.app, label: params.label || "" }, known);
    }

    // As the overlay's Agents box colours them.
    function stateColour(a) {
        if (Send.waiting(a))
            return Theme.attention;
        switch (a.state) {
        case "running":
            return Theme.accent;
        case "done":
            return Theme.ok;
        case "failed":
            return Theme.error;
        default:
            return Theme.muted;
        }
    }

    // The agent each open window of a project shows, by project id.
    function shownSessions() {
        const out = {};
        for (const id of AgentWindows.projects)
            out[String(id)] = AgentWindows.selected[String(id)];
        return out;
    }

    function refreshSend(resetSelection) {
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
        confirming = -1;
        const selected = results[current] ? results[current].entry.key : null;
        const shown = shownSessions();
        const rows = Send.rows(StrataState.parts.agents, StrataState.projects, sending.project, shown, query).concat(Send.targets(sendtoPart, sending.mimes, query, iconFor, appIconFor));
        // Colours are the palette's: a header's project swatch, an agent's
        // state dot.
        for (const r of rows) {
            const p = r.entry.project;
            if (p)
                r.entry.swatch = typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
            else if (r.entry.agent)
                r.entry.swatch = stateColour(r.entry.agent);
        }
        results = rows;
        const kept = resetSelection || !selected ? -1 : rows.findIndex(r => r.entry.key === selected);
        current = kept >= 0 ? kept : Send.preselected(rows, sending.project, shown, query);
    }

    // --- share the screen ---------------------------------------------------

    function beginShare(params) {
        if (!params || typeof params.id !== "number")
            return;
        // Over another mode: that one is left as closing leaves it (a
        // screenshot pick's toast comes back).
        if (open)
            close();
        const cls = params.requester?.class ?? "";
        const app = cls ? (DesktopEntries.heuristicLookup(cls)?.name ?? "") : "";
        // A recording's pick (#434): what to record, and nothing to
        // remember (strata-core gives it no restore token).
        const recording = params.recording === true;
        sharing = { id: params.id, offer: params, app: recording ? "" : app, recording: recording, keys: Share.keysOffered(params) };
        shareRemember = !recording && params.allowToken === true;
        shareKeys = params.keys === true;
        show();
        // strata-core cancels the share if no shell says it is showing it.
        StrataState.call("share.shown", { id: params.id }, err => {
            if (err && sharing && sharing.id === params.id) {
                console.warn("strata: the share went away:", err.message);
                sharing = null;
                close();
            }
        });
    }

    // The share went away (the app or xdph gave up): closed, no cancel.
    function endShare(params) {
        if (sharing && params && sharing.id === params.id) {
            sharing = null;
            close();
        }
    }

    function chooseShare(target) {
        const id = sharing.id;
        const remember = shareRemember;
        const keys = sharing.keys && shareKeys;
        // Chosen: closing is no cancel. A region is drawn once it closes.
        sharing = null;
        close();
        StrataState.call("share.choose", Object.assign({ id: id, remember: remember, keys: keys }, target), err => {
            if (err)
                console.warn("strata: share not chosen:", err.message);
        });
    }

    // --- focus mode for a while (#248) -------------------------------------

    // "Turn focus mode on for … for…": the durations replace the search
    // until Esc.
    function showFocusDurations(target) {
        focusFor = { project: target.project, name: target.name };
        query = "";
        input.text = "";
        status = "";
        confirming = -1;
        refresh(true);
        input.forceActiveFocus();
    }

    // Esc: back to the search.
    function endFocusDurations() {
        focusFor = null;
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // The durations are not ranked: a typed one comes first, and other text
    // filters them by label (entries.js).
    function refreshFocus(resetSelection) {
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
        confirming = -1;
        const selected = results[current] ? results[current].entry.key : null;
        results = Entries.focusDurations(focusFor, query, Date.now(), clockText);
        const kept = resetSelection || !selected ? -1 : results.findIndex(r => r.entry.key === selected);
        current = Math.max(kept, 0);
    }

    // --- the sound to record (#494) -----------------------------------------

    // "Record the screen…": the sound replaces the search until Esc. It is
    // given to the recorder as it starts, before the share picker asks
    // what to record, so it is asked first.
    function showRecordSound() {
        recordSound = true;
        query = "";
        input.text = "";
        status = "";
        confirming = -1;
        refresh(true);
        input.forceActiveFocus();
    }

    // Esc: back to the search.
    function endRecordSound() {
        recordSound = false;
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Not ranked: the four in order, filtered by typed text, on
    // `recordings.audio` at first (entries.js).
    function refreshRecordSound(resetSelection) {
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
        confirming = -1;
        const part = StrataState.parts.recording ?? null;
        const selected = !resetSelection && results[current] ? results[current].entry.key : "record-sound:" + Entries.recordSoundDefault(part);
        results = Entries.recordSounds(part, query);
        current = Math.max(results.findIndex(r => r.entry.key === selected), 0);
    }

    // --- what a project opens with (#365) ---------------------------------

    // The daemon's default (programs.strata.projects.firstOpen), from the
    // `core` part; an older daemon's is the terminal.
    readonly property var firstOpenDefault: StrataState.core?.firstOpen ?? ["terminal"]

    function project(id) {
        return (StrataState.projects ?? []).find(p => p.id === id) ?? null;
    }

    function appsById() {
        const byId = {};
        for (const a of chooserApps())
            byId[a.id] = a;
        return byId;
    }

    // "<project> opens with…": the openers replace the search until Esc.
    function showOpeners(p) {
        opensFor = { project: p.id, name: p.name, ticked: FirstOpen.initialTicked(p), hidden: false };
        query = "";
        input.text = "";
        status = "";
        confirming = -1;
        refresh(true);
        input.forceActiveFocus();
    }

    // Esc: back to the search.
    function endOpeners() {
        opensFor = null;
        status = "";
        query = "";
        input.text = "";
        refresh(true);
    }

    // Tab: ticks the selected row, or unticks it.
    function tickOpener() {
        const entry = results[current]?.entry;
        if (!entry || entry.header || entry.opener === undefined)
            return;
        if (entry.opener === "default" || entry.opener === "nothing") {
            status = entry.label + " goes alone: Enter picks it";
            return;
        }
        status = "";
        opensFor = Object.assign({}, opensFor, { ticked: FirstOpen.toggle(opensFor.ticked, entry.opener) });
        refresh(false);
    }

    // Ctrl+H: hidden apps (NoDisplay) listed too, or not.
    function toggleHiddenApps() {
        opensFor = Object.assign({}, opensFor, { hidden: !opensFor.hidden });
        refresh(false);
    }

    // Enter: the row alone, or the ticked ones (project.firstOpen).
    function saveOpeners(entry) {
        const target = opensFor;
        const params = FirstOpen.params(target.project, entry.opener, target.ticked);
        StrataState.call("project.firstOpen", params, err => {
            if (err) {
                fail(err.message);
                return;
            }
            console.info("strata:", FirstOpen.savedText(target.name, params.firstOpen, firstOpenDefault, appsById()));
            close();
        });
    }

    // Ranked by strata-core (frecency with no query), as the search is;
    // the fixed rows stay first with no query.
    function refreshOpeners(resetSelection) {
        const p = project(opensFor.project);
        if (!p) {
            // Forgotten meanwhile.
            endOpeners();
            return;
        }
        const all = FirstOpen.entries(p, chooserApps(), firstOpenDefault, opensFor.hidden);
        for (const e of all)
            if (e.iconName)
                e.icon = iconFor(e.iconName);
        const seq = ++rankSeq;
        resetOnRank = resetOnRank || resetSelection;
        rankPending = true;
        confirming = -1;
        const selected = results[current] ? results[current].entry.key : null;
        const items = all.map(e => ({ kind: e.kind, key: e.key, label: e.label, extra: e.extra }));
        StrataState.call("palette.rank", { query: query, items: items, limit: 200 }, (err, ranked) => {
            if (seq !== rankSeq || !opensFor)
                return;
            rankPending = false;
            const reset = resetOnRank;
            resetOnRank = false;
            const rows = FirstOpen.rows(all, err ? null : ranked, query, opensFor.ticked);
            results = rows;
            const kept = reset || !selected ? -1 : rows.findIndex(r => !r.entry.header && r.entry.key === selected);
            current = kept >= 0 ? kept : query.trim() === "" ? FirstOpen.preselected(rows, p) : 0;
            if (activateWhenRanked) {
                activateWhenRanked = false;
                activate(current);
            }
        });
    }

    function refreshShare(resetSelection) {
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
        confirming = -1;
        const selected = results[current] ? results[current].entry.key : null;
        const rows = Share.rows(sharing.offer, StrataState.projects, monitors, query);
        // Colours and icons are the palette's: a project's swatch, a
        // window's app icon.
        for (const r of rows) {
            const p = r.entry.project;
            if (p)
                r.entry.swatch = typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
            else if (r.entry.windowClass)
                r.entry.icon = iconFor(DesktopEntries.heuristicLookup(r.entry.windowClass)?.icon);
        }
        results = rows;
        const kept = resetSelection || !selected ? -1 : rows.findIndex(r => r.entry.key === selected);
        current = kept >= 0 ? kept : Share.preselected(rows, query);
    }

    // --- open with… (#294) --------------------------------------------------

    // What the `portalDialogs` part asks of the palette: the oldest app
    // chooser opens it; the one shown is followed (UpdateChoices) and
    // closed, unanswered, once its call has ended.
    readonly property var portalDialogs: StrataState.parts.portalDialogs ?? []

    onPortalDialogsChanged: {
        syncChooser();
        Qt.callLater(ackChoosers);
    }
    // A shell that starts while an app waits shows its chooser.
    Component.onCompleted: {
        syncChooser();
        Qt.callLater(ackChoosers);
    }

    // What the palette tells strata-core of its portal dialogs (#463;
    // portal/dialogs.js, `acks`): every app and file chooser listed is
    // taken, also one waiting for the palette or the unlock, and the one
    // open in the palette is said to be on screen.
    readonly property int chooserOnScreen: open && !locked ? (choosing?.id ?? filing?.id ?? -1) : -1
    property var choosersAcked: ({})
    onChooserOnScreenChanged: Qt.callLater(ackChoosers)

    function ackChoosers() {
        const ids = StrataState.connected ? PortalAcks.idsOf(portalDialogs, ["appChooser", "fileChooser"]) : [];
        const result = PortalAcks.acks(ids, chooserOnScreen, choosersAcked);
        choosersAcked = result.acked;
        for (const c of result.calls)
            StrataState.call(c.method, c.params, err => {
                if (err)
                    console.warn("strata: " + c.method + " failed:", err.message);
            });
    }

    function syncChooser() {
        const list = portalDialogs;
        const done = {};
        for (const d of list)
            if (choosersDone[String(d.id)])
                done[String(d.id)] = true;
        choosersDone = done;
        if (choosing) {
            const mine = list.find(d => d.id === choosing.id && d.kind === "appChooser");
            if (!mine) {
                choosing = null;
                close();
            } else if (JSON.stringify(mine.body) !== JSON.stringify(choosing.body)) {
                choosing = { id: mine.id, body: mine.body };
                refresh(false);
            }
            return;
        }
        // The app gave up (the frontend closed the request).
        if (filing) {
            if (!list.find(d => d.id === filing.id && d.kind === "fileChooser")) {
                filing = null;
                close();
            }
            return;
        }
        // The palette in use (a search, a share being picked, a prompt
        // being written): the chooser waits until it closes.
        if (open)
            return;
        // The oldest of either kind.
        const next = Files.pending(list, choosersDone);
        if (next && next.kind === "fileChooser")
            beginFiles(next);
        else if (next)
            beginChooser(next);
    }

    function beginChooser(d) {
        choosing = { id: d.id, body: d.body ?? {} };
        chooseAlways = false;
        show();
        // On the asking app's monitor, as the portal's cards are.
        const screen = Quickshell.screens.find(s => s.name === d.monitor);
        if (screen)
            targetScreen = screen;
    }

    function answerChooser(params) {
        const done = Object.assign({}, choosersDone);
        done[String(params.id)] = true;
        choosersDone = done;
        StrataState.call("portal.dialog.answer", params, err => {
            if (err)
                console.warn("strata: the app chooser was not answered:", err.message);
        });
    }

    function chooseApp(entry) {
        const params = Chooser.answer(choosing.id, entry, chooseAlways && Chooser.alwaysLabel(choosing.body) !== "");
        // Chosen: closing is no cancel.
        choosing = null;
        answerChooser(params);
        done(entry);
    }

    // The desktop entries as chooser.js takes them.
    function chooserApps() {
        const out = [];
        for (const app of DesktopEntries.applications.values)
            out.push({
                id: app.id,
                name: app.name,
                genericName: app.genericName,
                comment: app.comment,
                keywords: app.keywords,
                icon: app.icon,
                noDisplay: app.noDisplay
            });
        return out;
    }

    // Ranked by strata-core (frecency with no query), as the search is.
    function refreshChooser(resetSelection) {
        const all = Chooser.entries(choosing.body, chooserApps());
        for (const e of all)
            e.icon = iconFor(e.iconName);
        const seq = ++rankSeq;
        resetOnRank = resetOnRank || resetSelection;
        rankPending = true;
        confirming = -1;
        const selected = results[current] ? results[current].entry.key : null;
        const items = all.map(e => ({ kind: e.kind, key: e.key, label: e.label, extra: e.extra }));
        StrataState.call("palette.rank", { query: query, items: items, limit: 200 }, (err, ranked) => {
            if (seq !== rankSeq || !choosing)
                return;
            rankPending = false;
            const reset = resetOnRank;
            resetOnRank = false;
            const rows = Chooser.rows(all, err ? null : ranked, query);
            results = rows;
            const kept = reset || !selected ? -1 : rows.findIndex(r => !r.entry.header && r.entry.key === selected);
            current = kept >= 0 ? kept : Chooser.preselected(rows);
            if (activateWhenRanked) {
                activateWhenRanked = false;
                activate(current);
            }
        });
    }

    // --- the file chooser (#299) ---------------------------------------------

    // Where the dialog starts: the focused project's agent window's
    // worktree, else the project (files.js startFolder).
    function fileContext() {
        const p = StrataState.projects.find(x => x.active) ?? null;
        if (!p || p.home)
            return { worktree: "", project: "" };
        const shown = AgentWindows.selected[String(p.id)] ?? "";
        const agent = (StrataState.parts.agents ?? []).find(a => a.id === shown) ?? null;
        return { worktree: agent?.worktree ?? "", project: p.path ?? "" };
    }

    function beginFiles(d) {
        const body = d.body ?? {};
        const entry = d.appId ? (DesktopEntries.byId(d.appId) ?? DesktopEntries.heuristicLookup(d.appId)) : null;
        filing = { id: d.id, body: body, app: entry?.name ?? "" };
        fileStart = Files.startFolder(body, fileContext());
        fileFolder = fileStart;
        filePlace = Files.placeFor(fileStart, filePlaceList);
        fileFilter = typeof body.currentFilter === "number" ? body.currentFilter : null;
        fileChoices = {};
        fileTicked = {};
        fileHidden = false;
        filePlaces = false;
        filePathFromPlaces = false;
        fileListing = null;
        fileListed = "";
        fileError = "";
        fileRecent = null;
        fileHits = [];
        fileHitsFor = "";
        fileStats = {};
        show();
        const screen = Quickshell.screens.find(s => s.name === d.monitor);
        if (screen)
            targetScreen = screen;
        // Saving: the app's name (else the name of the file it saves
        // over), its stem selected, so typing replaces it and keeps the
        // extension.
        const name = body.currentName || (body.currentFile ? Files.baseName(body.currentFile) : "");
        if (Files.method(body) === "save" && name) {
            input.text = name;
            const dot = name.lastIndexOf(".");
            input.select(0, dot > 0 ? dot : name.length);
        }
        loadRecent();
    }

    function endFilesState() {
        filing = null;
        filePlaces = false;
        filePathFromPlaces = false;
        fileListing = null;
        fileListed = "";
        fileRecent = null;
        fileHits = [];
        fileListSeq++;
        fileHitSeq++;
        fileSearchTimer.stop();
    }

    function loadFolder(folder) {
        const seq = ++fileListSeq;
        fileListed = folder;
        fileListing = null;
        fileListFailed = false;
        fileError = "";
        // Looked at again in the new folder (or with hidden files now).
        fileStats = {};
        StrataState.call("portal.files.list", {
            dialog: filing.id,
            folder: folder,
            hidden: fileHidden,
            filter: fileFilter ?? undefined
        }, (err, result) => {
            if (seq !== fileListSeq || !filing)
                return;
            fileListing = err ? [] : (result.entries ?? []);
            fileListFailed = !!err;
            fileError = err ? err.message : (result.truncated ? "Only the first " + result.entries.length + " are listed" : "");
            refresh(false);
        });
    }

    function loadRecent() {
        if (!filing || !filePlace)
            return;
        const dialog = filing.id;
        StrataState.call("portal.files.recent", {
            dialog: dialog,
            root: filePlace.path,
            filter: fileFilter ?? undefined
        }, (err, result) => {
            if (!filing || filing.id !== dialog)
                return;
            fileRecent = err ? null : result;
            refresh(false);
        });
    }

    // The project search, 120 ms after the typing stops.
    Timer {
        id: fileSearchTimer

        interval: 120
        onTriggered: root.searchFiles()
    }

    function searchFiles() {
        if (!filing || !filePlace)
            return;
        const q = query.trim();
        const seq = ++fileHitSeq;
        StrataState.call("portal.files.search", {
            dialog: filing.id,
            root: filePlace.path,
            query: q,
            filter: fileFilter ?? undefined
        }, (err, result) => {
            if (seq !== fileHitSeq || !filing)
                return;
            fileHits = err ? [] : (result.hits ?? []);
            fileHitsFor = q;
            refresh(false);
        });
    }

    function refreshFiles(resetSelection) {
        const body = filing.body;
        // A path typed in the places (`/etc/`, `~/x/`) is read as one: the
        // places are left, the text kept, and are back once it is deleted.
        const places = Files.placesFor({ inPlaces: filePlaces, pathFromPlaces: filePathFromPlaces }, query);
        filePlaces = places.inPlaces;
        filePathFromPlaces = places.pathFromPlaces;
        const sp = Files.split(query, fileFolder, body.home);
        if (!filePlaces && sp.folder !== fileListed)
            loadFolder(sp.folder);
        // A folder typed with its `/`, listed: into it, as Enter on its
        // row does, so Backspace on the empty line goes up again.
        const into = filePlaces ? null : Files.typedFolder(body, query, fileFolder, fileListed, fileListing, fileListFailed);
        if (into) {
            goIntoFolder(into.folder, into.clearName);
            return;
        }
        // From two characters, not saving, not a path from / or ~.
        const q = query.trim();
        const wantsHits = !filePlaces && !Files.saving(body) && sp.search.trim().length >= 2 && !q.startsWith("/") && !q.startsWith("~");
        if (!wantsHits) {
            fileSearchTimer.stop();
            fileHits = [];
            fileHitsFor = "";
        } else if (q !== fileHitsFor) {
            fileSearchTimer.restart();
        }
        const seq = ++rankSeq;
        resetOnRank = resetOnRank || resetSelection;
        // Saving: what the save would write over is looked at first, and
        // the rows (and an Enter meanwhile) wait for it.
        if (!filePlaces && Files.saving(body)) {
            const unseen = Files.saveTargets(body, query, fileFolder).filter(t => !fileStats[t]);
            if (unseen.length > 0) {
                rankPending = true;
                statFiles(unseen, seq);
                return;
            }
        }
        const selected = results[current] ? results[current].entry.key : null;
        const search = filePlaces ? q : sp.search.trim();
        const finish = (ranked, placeRanked) => {
            if (seq !== rankSeq || !filing)
                return;
            rankPending = false;
            const reset = resetOnRank;
            resetOnRank = false;
            confirming = -1;
            const rows = Files.rows({
                body: body,
                folder: fileFolder,
                place: filePlace,
                start: fileStart,
                query: filePlaces ? "" : query,
                listing: sp.folder === fileListed ? fileListing : null,
                ranked: ranked,
                recent: fileRecent,
                hits: fileHits,
                ticked: fileTicked,
                now: Date.now(),
                clock: ms => clockText(ms),
                inPlaces: filePlaces,
                placeList: filePlaceList,
                placeRanked: placeRanked,
                stats: fileStats
            });
            results = rows;
            const kept = reset || !selected ? -1 : rows.findIndex(r => !r.entry.header && r.entry.key === selected);
            current = kept >= 0 ? kept : Files.preselected(rows);
            if (activateWhenRanked) {
                activateWhenRanked = false;
                if (bringWhenRanked)
                    activateFile(results[current]?.entry ?? null, true);
                else
                    activate(current);
            }
        };
        rankPending = true;
        if (filePlaces) {
            if (search === "") {
                finish(null, null);
                return;
            }
            const items = filePlaceList.map(p => ({ kind: "place", key: p.path, label: p.name, extra: p.path }));
            StrataState.call("palette.rank", { query: search, items: items, limit: 200 }, (err, ranked) => finish(null, err ? null : ranked));
            return;
        }
        const listing = sp.folder === fileListed ? fileListing : null;
        if (search === "" || !listing) {
            finish(null, null);
            return;
        }
        const entries = listing.map(e => Files.entryFor(e, sp.folder, 0, null));
        StrataState.call("palette.rank", { query: search, items: Files.rankItems(entries), limit: 200 }, (err, ranked) => finish(err ? null : ranked, null));
    }

    function statFiles(paths, seq) {
        const dialog = filing.id;
        StrataState.call("portal.files.stat", { dialog: dialog, paths: paths }, (err, result) => {
            if (!filing || filing.id !== dialog)
                return;
            const next = Object.assign({}, fileStats);
            if (err) {
                // Not known: taken as there, so replacing still asks.
                for (const p of paths)
                    next[p] = { exists: true, dir: false, unknown: true };
                status = "Cannot check the name: " + err.message;
            } else {
                for (const st of result.stats ?? [])
                    next[st.path] = st;
            }
            fileStats = next;
            if (seq === rankSeq)
                refresh(false);
        });
    }

    // Into `folder`, keeping a name being typed for a save (`clearName`:
    // the name was the folder's, so the app's own comes back).
    function goIntoFolder(folder, clearName) {
        const body = filing.body;
        const typed = Files.saving(body) ? Files.split(query, fileFolder, body.home).search : "";
        const name = clearName ? (body.currentName || "") : typed;
        fileFolder = Files.normalize(folder);
        const place = Files.placeFor(fileFolder, filePlaceList);
        const moved = !filePlace || place.path !== filePlace.path;
        filePlace = place;
        filePlaces = false;
        filePathFromPlaces = false;
        input.text = Files.method(body) === "save" ? name : "";
        if (moved)
            loadRecent();
        refresh(true);
    }

    // Backspace on an empty line: up a folder, past a place's root as far
    // as /, and from / to the places (files.js up).
    function fileUp() {
        if (filePlaces)
            return;
        const next = Files.up(fileFolder);
        if (next === null)
            showFilePlaces();
        else
            goIntoFolder(next);
    }

    function showFilePlaces() {
        filePlaces = true;
        filePathFromPlaces = false;
        input.text = "";
        refresh(true);
    }

    function endFilePlaces() {
        filePlaces = false;
        filePathFromPlaces = false;
        input.text = "";
        refresh(true);
    }

    function goPlace(place) {
        filePlace = place;
        fileFolder = place.path;
        filePlaces = false;
        filePathFromPlaces = false;
        input.text = "";
        loadRecent();
        refresh(true);
    }

    function answerFiles(params) {
        filing = null;
        answerChooser(params);
        close();
    }

    // Enter (or Shift+Enter, `shift`) on a row of the file chooser.
    function activateFile(entry, shift) {
        if (!filing || !entry || entry.header || entry.inert)
            return;
        const body = filing.body;
        const id = filing.id;
        const filter = (body.filters ?? []).length > 0 ? fileFilter : null;
        if (entry.place) {
            goPlace(entry.place);
        } else if (entry.checking) {
            // Still being looked at: the Enter waits for it.
            activateWhenRanked = true;
            bringWhenRanked = false;
            refresh(false);
        } else if (shift && body.directory && entry.choose) {
            const ticked = Files.tickedPaths(fileTicked);
            answerFiles(Files.answerOpen(id, body.multiple && ticked.length > 0 ? ticked : [entry.choose], fileChoices, filter));
        } else if (shift && Files.saving(body) && entry.goTo && !entry.clearName) {
            // Save in the selected folder: in, then Enter on its save row
            // once what it would replace is known.
            goIntoFolder(entry.goTo, false);
            bringWhenRanked = false;
            if (rankPending)
                activateWhenRanked = true;
            else
                activate(current);
        } else if (entry.goTo) {
            goIntoFolder(entry.goTo, !!entry.clearName);
        } else if (entry.choose) {
            const ticked = Files.tickedPaths(fileTicked);
            answerFiles(Files.answerOpen(id, body.multiple && ticked.length > 0 ? ticked : [entry.choose], fileChoices, filter));
        } else if (entry.open) {
            const ticked = Files.tickedPaths(fileTicked);
            answerFiles(Files.answerOpen(id, body.multiple && ticked.length > 0 ? ticked : [entry.open], fileChoices, filter));
        } else if (entry.nameFrom) {
            // Saving over a file: its name, then Enter on the save row.
            const slash = query.lastIndexOf("/");
            input.text = query.slice(0, slash + 1) + entry.nameFrom;
        } else if (entry.saveTo !== undefined) {
            if (!entry.saveTo)
                fail("Type a name to save as");
            else
                answerFiles(Files.answerSave(id, entry.saveTo, fileChoices, filter));
        } else if (entry.saveFolder) {
            answerFiles(Files.answerSaveFiles(id, entry.saveFolder, fileChoices));
        }
    }

    // The file chooser's keys; false for a key it leaves to the palette.
    function fileKey(event) {
        const ctrl = event.modifiers & Qt.ControlModifier;
        const alt = event.modifiers & Qt.AltModifier;
        const shift = event.modifiers & Qt.ShiftModifier;
        const body = filing.body;
        if (event.key === Qt.Key_Escape) {
            if (filePlaces)
                endFilePlaces();
            else
                close();
            return true;
        }
        if (event.key === Qt.Key_Backspace && input.text === "" && !ctrl) {
            fileUp();
            return true;
        }
        if (ctrl && event.key === Qt.Key_G) {
            filePlaces ? endFilePlaces() : showFilePlaces();
            return true;
        }
        if (ctrl && event.key === Qt.Key_H) {
            fileHidden = !fileHidden;
            fileListed = "";
            refresh(false);
            return true;
        }
        if (ctrl && event.key === Qt.Key_F) {
            if (body.directory || Files.method(body) === "saveFiles")
                return true;
            const next = Files.nextFilter(body, fileFilter);
            if (next !== null && next !== fileFilter) {
                fileFilter = next;
                fileListed = "";
                fileHitsFor = "";
                loadRecent();
                refresh(false);
            }
            return true;
        }
        if (alt && event.key >= Qt.Key_1 && event.key <= Qt.Key_9) {
            fileChoices = Files.stepChoice(body, fileChoices, event.key - Qt.Key_1);
            return true;
        }
        if (body.multiple && !filePlaces && (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)) {
            const entry = results[current]?.entry;
            if (entry?.tick) {
                const next = Object.assign({}, fileTicked);
                if (next[entry.tick])
                    delete next[entry.tick];
                else
                    next[entry.tick] = true;
                fileTicked = next;
                refresh(false);
            }
            return true;
        }
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            if (shift && !filePlaces && (body.directory || Files.saving(body))) {
                if (rankPending) {
                    activateWhenRanked = true;
                    bringWhenRanked = true;
                } else {
                    activateFile(results[current]?.entry ?? null, true);
                }
            } else {
                activate(current);
            }
            return true;
        }
        return false;
    }

    // Agents come and go, and change state, while it is up.
    Connections {
        target: StrataState

        function onEvent(method, params) {
            if (method === "screenshot.pick")
                root.beginSend(params);
            else if (method === "share.pick")
                root.beginShare(params);
            else if (method === "sendto.opened")
                root.beginShareView(params);
            else if (method === "sendto.failed" && root.open && root.appView && root.appView.waiting && root.appView.app === params.app)
                root.leaveAppView(params.message ?? "", false);
            else if (method === "share.closed")
                root.endShare(params);
            else if (method === "shortcuts.configure")
                root.showKeys(params.appId ?? "", "app");
            else if (method === "permissions.changed" && root.open && root.listingPermissions)
                root.loadPermissions();
            else if (method === "shortcuts.captureEnded" && root.keysTaking) {
                // No key in time: strata-core has left capture already.
                root.keysTaking = null;
                root.keysHeld = 0;
            }
        }

        function onPartsChanged() {
            if (root.open && (root.sending || root.sharing || root.listingKeys))
                root.refresh(false);
        }

        // Events may have been lost: a `permissions.changed` among them.
        // And strata-core may have restarted: its dialog ids may be new ones
        // under old numbers, so no chooser is taken as answered.
        function onResynced() {
            if (root.open && root.listingPermissions)
                root.loadPermissions();
            root.choosersDone = {};
            root.syncChooser();
            root.choosersAcked = {};
            Qt.callLater(root.ackChoosers);
            root.appViewResynced();
        }
    }

    // The overlay's Bluetooth list opens the pairing mode here (#438).
    Connections {
        target: BluetoothPairing

        function onWanted() {
            root.showDevices("overlay");
        }
    }

    // The Apps box's "+N more" lists every badge here (#563).
    Connections {
        target: BadgeList

        function onWanted() {
            root.showBadges("overlay");
        }
    }

    // The shade's Wi-Fi list joins networks here (#432).
    Connections {
        target: WifiJoin

        function onJoinWanted(target) {
            root.showWifi("overlay", target);
        }
    }

    // The overlay's chips open a menu here.
    Connections {
        target: TrayMenus

        function onMenuWanted(target) {
            root.showTrayMenu(target, "overlay");
        }
    }

    // --- view ------------------------------------------------------------

    function highlighted(text, positions) {
        return Commands.markup(text, positions, Theme.accent);
    }

    // Closing is a click outside the box.
    MouseArea {
        anchors.fill: parent
        onClicked: root.close()
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.45)
        opacity: root.reveal
        z: -1
    }

    GlassPanel {
        id: box

        width: Math.min(parent.width * 0.62, Theme.paletteWidth)
        height: column.implicitHeight + 2 * border.width
        x: (parent.width - width) / 2
        y: parent.height * 0.09
        opacity: root.reveal
        radius: Theme.radiusPalette
        scale: 0.97 + 0.03 * Theme.moved(root.reveal)

        // Swallow clicks so the click-outside area behind does not see them.
        MouseArea {
            anchors.fill: parent
        }

        Column {
            id: column

            x: box.border.width
            y: box.border.width
            width: box.width - 2 * box.border.width

            // Choosing a file: which app asks, and its title.
            Text {
                visible: !!root.filing
                width: parent.width
                height: visible ? implicitHeight : 0
                topPadding: Theme.spaceM
                leftPadding: Theme.spaceL + Theme.spaceXs
                rightPadding: Theme.spaceL + Theme.spaceXs
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: root.filing ? Files.heading(root.filing.app, root.filing.body) : ""
                color: Theme.text2
                font: Theme.eyebrow
            }

            // An app's view (#527): who draws what is below. The name and icon
            // are those strata-core verified, never a view's own, and the
            // app's text is plain.
            Item {
                id: appBar

                readonly property var bar: root.appView ? Commands.bar(root.appView, root.commandsPart) : null

                visible: !!root.appView
                width: parent.width
                height: visible ? Theme.controlHeight : 0

                Rectangle {
                    x: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    width: 2 * Theme.hairline
                    height: parent.height - 2 * Theme.spaceXs
                    color: Theme.attention
                }

                Item {
                    id: barIcon

                    x: Theme.spaceL + Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.iconSize
                    height: Theme.iconSize

                    Image {
                        id: barImage

                        anchors.fill: parent
                        fillMode: Image.PreserveAspectFit
                        source: appBar.bar ? root.appIconFor(appBar.bar.app) : ""
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: barImage.status !== Image.Ready
                        textFormat: Text.PlainText
                        text: appBar.bar ? (appBar.bar.appName ?? "").charAt(0).toUpperCase() : ""
                        color: Theme.text2
                        font: Theme.label
                    }
                }

                Text {
                    id: barName

                    x: barIcon.x + barIcon.width + Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: appBar.bar ? appBar.bar.appName : ""
                    color: Theme.foreground
                    font: Theme.label
                }

                Text {
                    anchors.left: barName.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: barEyebrow.left
                    anchors.rightMargin: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.appView ? Commands.crumbText(root.appView, root.commandsPart) : ""
                    color: Theme.text2
                    font: Theme.label
                }

                Text {
                    id: barEyebrow

                    anchors.right: barSpinner.visible ? barSpinner.left : parent.right
                    anchors.rightMargin: barSpinner.visible ? Theme.spaceS : Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "APP VIEW"
                    color: Theme.attention
                    font: Theme.eyebrow
                }

                Spinner {
                    id: barSpinner

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !!appBar.bar && appBar.bar.busy
                    running: visible
                    color: Theme.attention
                }
            }

            Item {
                width: parent.width
                height: Theme.controlHeight + Theme.spaceS

                // Picking an agent: the screenshot, where the › would be.
                Image {
                    id: thumb

                    visible: !!root.sending && root.sending.image !== ""
                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    width: 2 * Theme.spaceXl
                    height: Theme.spaceXl + Theme.spaceS
                    source: root.sending ? root.sending.image : ""
                    sourceSize.width: 2 * width
                    fillMode: Image.PreserveAspectFit
                    asynchronous: true
                }

                // Sharing the screen or opening a file: a chip, where the
                // › would be.
                Rectangle {
                    id: shareChip

                    visible: !!root.sharing || !!root.choosing || !!root.filing
                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    width: shareLabel.implicitWidth + 2 * Theme.spaceS
                    height: shareLabel.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusChip
                    color: Theme.accent

                    Text {
                        id: shareLabel

                        anchors.centerIn: parent
                        text: root.filing ? Files.chip(root.filing.body, root.filePlaces) : root.choosing ? "OPEN WITH" : root.sharing?.recording ? "RECORD" : "SHARE"
                        color: Theme.background
                        font: Theme.eyebrow
                    }
                }

                // Searching conversations: where, where the › would be.
                Rectangle {
                    id: historyChip

                    visible: root.searchingHistory
                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    width: historyLabel.implicitWidth + 2 * Theme.spaceS
                    height: historyLabel.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusChip
                    color: Theme.accent

                    Text {
                        id: historyLabel

                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: "Conversations · " + Conversations.scopeLabel(root.historyScope, root.historyAll)
                        color: Theme.background
                        font: Theme.eyebrow
                    }
                }

                Text {
                    id: prompt
                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL + (root.sending ? (thumb.visible ? thumb.width + Theme.spaceS : 0) : root.sharing || root.choosing || root.filing ? shareChip.width + Theme.spaceS : root.searchingHistory ? historyChip.width + Theme.spaceS : 0)
                    anchors.verticalCenter: parent.verticalCenter
                    // Choosing a file: the folder's crumb, its start cut
                    // off when long.
                    width: root.filing ? Math.min(implicitWidth, box.width * 0.45) : implicitWidth
                    elide: root.filing ? Text.ElideLeft : Text.ElideNone
                    textFormat: Text.PlainText
                    text: root.filing ? (root.filePlaces ? "" : Files.crumb(Files.split(root.query, root.fileFolder, root.filing.body.home).folder, root.filePlace, root.filing.body.home)) : root.sending || root.sharing || root.choosing || root.searchingHistory ? "" : "›"
                    color: root.filing ? Theme.text3 : Theme.accent
                    font: Theme.withFont(Theme.title, { weight: Font.Normal })
                }

                TextInput {
                    id: input

                    anchors.left: prompt.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    font: Theme.withFont(Theme.title, { weight: Font.Normal })
                    clip: true
                    focus: true
                    // A secret NetworkManager asks for (#432) is masked,
                    // unless Tab shows it (never while the screen is
                    // shared). Masked, Qt copies and cuts nothing, so it
                    // never reaches the clipboard (or its history).
                    echoMode: root.secretFor && Wifi.masked(root.secretFor.request, root.secretFor.step, root.secretShown, root.screenShared) ? TextInput.Password : TextInput.Normal
                    inputMethodHints: root.secretFor ? Qt.ImhSensitiveData | Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase : Qt.ImhNone

                    onTextChanged: {
                        // Writing an agent's prompt or a new name: nothing
                        // to search.
                        if (root.typing)
                            return;
                        root.query = text;
                        root.status = "";
                        // An Enter waiting for the old query's ranking must
                        // not act on the rows of the new one.
                        root.activateWhenRanked = false;
                        if (root.appView)
                            root.appViewQuery(text);
                        root.appActions = null;
                        root.refresh(true);
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: (!!root.secretFor || root.wifiNaming || !!root.sending || !!root.sharing || !!root.choosing || !!root.filing || root.clipping || root.listingDesigns || root.listingKeys || root.listingPermissions || root.listingDevices || root.listingBadges || listingWifi || root.listingWifi || root.searchingHistory || !!root.focusFor || root.recordSound || !!root.opensFor || !!root.trayMenu || !!root.appView) && input.text === ""
                        anchors.verticalCenter: parent.verticalCenter
                        text: root.appView ? Commands.placeholder(root.appView, root.commandsPart) : root.secretFor ? Wifi.placeholder(root.secretFor.request, root.secretFor.step) : root.wifiNaming ? "Network name" : root.listingWifi ? "Search networks nearby…" : root.filing ? (root.filePlaces ? "Search projects and places" : Files.method(root.filing.body) === "save" ? "Type a name" : Files.method(root.filing.body) === "saveFiles" ? "Search for a folder" : "Search this folder, or type a path") : root.trayMenu ? "Search " + Tray.crumbs(root.trayMenu.name, root.trayMenu.path) + "…" : root.opensFor ? root.opensFor.name + " opens with…" : root.focusFor ? "Focus mode for " + root.focusFor.name + " for… (or type 45m, 2h)" : root.recordSound ? "Record with which sound…" : root.sending ? (root.sending.recording ? "Send recording to…" : "Send screenshot to…") : root.choosing ? Chooser.prompt(root.choosing.body) : root.sharing ? (root.sharing.recording ? "Choose what to record…" : root.sharing.app ? "Choose what " + root.sharing.app + " shares…" : "Choose what to share…") : root.listingDesigns ? "Search designs…" : root.listingKeys ? "Search app shortcuts…" : root.listingPermissions ? "Search permissions…" : root.listingDevices ? "Search devices nearby…" : root.listingBadges ? "Search badges…" : root.searchingHistory ? "Search what was said in " + (root.historyAll || !root.historyScope ? "any session" : root.historyScope.name) + "…" : "Search clipboard history…"
                        color: Theme.text3
                        font: parent.font
                    }

                    onActiveFocusChanged: {
                        if (activeFocus)
                            root.focusSeen = true;
                        else if (root.open && root.focusSeen)
                            root.close();
                    }

                    Keys.onPressed: event => {
                        const ctrl = event.modifiers & Qt.ControlModifier;
                        // Taking a shortcut's new key: every key is that.
                        if (root.keysTaking) {
                            if (!event.isAutoRepeat)
                                root.takeKeyEvent(event);
                            event.accepted = true;
                            return;
                        }
                        // Ctrl+U clears the line, as in a terminal, in every
                        // mode; the text change refilters or is stored as the
                        // spawn field like any typing.
                        if (ctrl && event.key === Qt.Key_U) {
                            input.remove(0, input.length);
                        } else if (root.secretFor) {
                            if (event.key === Qt.Key_Escape)
                                root.cancelSecret();
                            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                root.submitSecretField();
                            else if (event.key === Qt.Key_Backtab)
                                root.backSecretField();
                            else if (event.key === Qt.Key_Tab) {
                                if (!root.screenShared)
                                    root.secretShown = !root.secretShown;
                            } else
                                return;
                        } else if (root.wifiNaming) {
                            if (event.key === Qt.Key_Escape)
                                root.endWifiName();
                            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                root.submitWifiName();
                            else
                                return;
                        } else if (root.renaming) {
                            if (event.key === Qt.Key_Escape)
                                root.endRename();
                            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                root.submitRename();
                            else
                                return;
                        } else if (root.spawning) {
                            if (event.key === Qt.Key_Escape)
                                root.endSpawn();
                            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                root.submitSpawn();
                            else if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)
                                root.switchSpawnField();
                            else
                                return;
                        } else if (root.filing && root.fileKey(event)) {
                            // The file chooser's own keys (fileKey).
                        } else if (root.sharing && ctrl && event.key === Qt.Key_S) {
                            if (root.sharing.keys)
                                root.shareKeys = !root.shareKeys;
                        } else if (root.sharing && (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)) {
                            if (!root.sharing.recording)
                                root.shareRemember = !root.shareRemember;
                            else if (root.sharing.keys)
                                root.shareKeys = !root.shareKeys;
                        } else if (root.choosing && (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)) {
                            if (Chooser.alwaysLabel(root.choosing.body) !== "")
                                root.chooseAlways = !root.chooseAlways;
                        } else if (root.opensFor && (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)) {
                            root.tickOpener();
                        } else if (root.opensFor && ctrl && event.key === Qt.Key_H) {
                            root.toggleHiddenApps();
                        } else if (root.searchingHistory && (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab)) {
                            root.switchHistoryScope();
                        } else if (root.listingPermissions && event.key === Qt.Key_Tab) {
                            root.changePermission("next");
                        } else if ((root.sharing || root.choosing) && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
                            // Shift+Enter is "bring here" elsewhere: here, Enter.
                            root.activate(root.current);
                        } else if (root.appView && root.appActions && (event.key === Qt.Key_Escape || event.key === Qt.Key_Tab || (event.key === Qt.Key_Backspace && input.text === ""))) {
                            root.appActions = null;
                        } else if (root.appView && root.appActions && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
                            root.chooseAppAction(root.appActions.index);
                        } else if (root.appView && root.appActions && (event.key === Qt.Key_Down || (ctrl && (event.key === Qt.Key_N || event.key === Qt.Key_J)))) {
                            root.moveAppAction(1);
                        } else if (root.appView && root.appActions && (event.key === Qt.Key_Up || (ctrl && (event.key === Qt.Key_P || event.key === Qt.Key_K)))) {
                            root.moveAppAction(-1);
                        } else if (root.appView && event.key === Qt.Key_Tab) {
                            root.toggleAppActions();
                        } else if (root.appView && event.key === Qt.Key_Backspace && input.text === "") {
                            root.appViewBack();
                        } else if (root.trayMenu && event.key === Qt.Key_Backspace && input.text === "" && root.trayMenu.path.length > 0) {
                            root.trayBack();
                        } else if (event.key === Qt.Key_Escape) {
                            if (root.appView)
                                root.appViewBack();
                            else if (root.trayMenu)
                                root.trayBack();
                            else if (root.clipping && root.clipsFrom === "palette")
                                root.endClipboard();
                            else if (root.listingDesigns)
                                root.endDesigns();
                            else if (root.listingKeys)
                                root.endKeys();
                            else if (root.listingPermissions)
                                root.endPermissions();
                            else if (root.listingDevices)
                                root.endDevices();
                            else if (root.listingBadges)
                                root.endBadges();
                            else if (root.listingWifi)
                                root.endWifi();
                            else if (root.focusFor)
                                root.endFocusDurations();
                            else if (root.recordSound)
                                root.endRecordSound();
                            else if (root.opensFor)
                                root.endOpeners();
                            else if (root.searchingHistory)
                                root.endHistory();
                            else
                                root.close();
                        } else if (root.clipping && event.key === Qt.Key_Delete && (event.modifiers & Qt.ShiftModifier)) {
                            root.forgetSelected();
                        } else if (root.listingDesigns && event.key === Qt.Key_Delete && (event.modifiers & Qt.ShiftModifier)) {
                            root.forgetDesign();
                        } else if (root.listingKeys && event.key === Qt.Key_Delete && (event.modifiers & Qt.ShiftModifier)) {
                            root.removeShortcut();
                        } else if (root.listingPermissions && event.key === Qt.Key_Delete && (event.modifiers & Qt.ShiftModifier)) {
                            root.changePermission("remove");
                        } else if (!root.clipping && !root.listingDesigns && !root.listingKeys && !root.listingPermissions && !root.listingDevices && !root.listingBadges && !root.listingWifi && !root.searchingHistory && !root.trayMenu && !root.appView && !root.opensFor && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && (event.modifiers & Qt.ShiftModifier)) {
                            root.bringHere(root.current);
                        } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                            root.activate(root.current);
                        } else if (event.key === Qt.Key_Down || event.key === Qt.Key_Tab || (ctrl && (event.key === Qt.Key_N || event.key === Qt.Key_J))) {
                            root.move(1);
                        } else if (event.key === Qt.Key_Up || event.key === Qt.Key_Backtab || (ctrl && (event.key === Qt.Key_P || event.key === Qt.Key_K))) {
                            root.move(-1);
                        } else if (event.key === Qt.Key_PageDown) {
                            root.move(root.maxRows);
                        } else if (event.key === Qt.Key_PageUp) {
                            root.move(-root.maxRows);
                        } else {
                            return;
                        }
                        event.accepted = true;
                    }
                }
            }

            // Choosing a file: the app's filters and choices.
            Flow {
                id: fileStrip

                readonly property var chips: root.filing && !root.filePlaces ? Files.strip(root.filing.body, root.fileFilter, root.fileChoices) : []

                visible: chips.length > 0
                x: Theme.spaceL
                width: parent.width - 2 * Theme.spaceL
                height: visible ? implicitHeight + Theme.spaceS : 0
                spacing: Theme.spaceS

                Repeater {
                    model: fileStrip.chips

                    delegate: Rectangle {
                        required property var modelData

                        width: chipText.implicitWidth + 2 * Theme.spaceS
                        height: chipText.implicitHeight + Theme.spaceXs
                        radius: Theme.radiusChip
                        color: "transparent"
                        border.width: Theme.hairline
                        border.color: modelData.on ? Theme.accent : Theme.muted

                        Text {
                            id: chipText

                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            text: (modelData.hint ? modelData.hint + "  " : "") + modelData.label
                            color: modelData.on ? Theme.accent : Theme.text2
                            font: Theme.hint
                        }
                    }
                }
            }

            Rectangle {
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }

            ListView {
                id: list

                visible: !root.typing
                width: parent.width
                height: root.typing ? 0 : Math.min(count, root.maxRows) * Theme.rowHeight + root.endLines * root.endLineHeight + root.appActionLines * root.endLineHeight + (count > 0 ? 2 * Theme.spaceXs : 0)
                topMargin: Theme.spaceXs
                bottomMargin: Theme.spaceXs
                clip: true
                interactive: false
                model: root.results
                currentIndex: root.current
                highlightFollowsCurrentItem: true
                highlightMoveDuration: 0

                delegate: Item {
                    id: row

                    required property var modelData
                    required property int index

                    readonly property bool selected: index === root.current
                    readonly property bool confirming: index === root.confirming
                    // Strata's own red confirm; an app's item asks again with
                    // an amber outline instead (#527).
                    readonly property bool alarm: confirming && !modelData.entry.appItem
                    readonly property bool askAgain: confirming && !!modelData.entry.appItem
                    // A project's name over its agents (picking an agent).
                    readonly property bool header: !!modelData.entry.header
                    // The apps that asked to finish first, listed under it.
                    readonly property var askers: confirming && modelData.entry.key === root.endKey && root.endAskers.length > 1 ? root.endAskers : []
                    readonly property bool asked: confirming && modelData.entry.key === root.endKey && root.endAskers.length > 0

                    width: list.width
                    // The item actions listed under the selected row (#529).
                    readonly property var actionLines: root.appActions && index === root.appActions.row ? Commands.actionLines(modelData.entry) : []

                    height: Theme.rowHeight + askers.length * root.endLineHeight + actionLines.length * root.endLineHeight

                    Column {
                        y: Theme.rowHeight
                        x: Theme.spaceL + Theme.spaceXs + Theme.spaceXl + Theme.spaceM
                        width: parent.width - x - Theme.spaceL

                        Repeater {
                            model: row.actionLines

                            Item {
                                id: line

                                required property var modelData
                                required property int index

                                readonly property bool on: !!root.appActions && line.index === root.appActions.index

                                width: parent.width
                                height: root.endLineHeight

                                Rectangle {
                                    anchors.fill: parent
                                    radius: Theme.radiusRow
                                    color: line.on ? Theme.surfaceHigh : "transparent"
                                }
                                Text {
                                    x: Theme.spaceS
                                    width: parent.width - 2 * Theme.spaceS
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    elide: Text.ElideRight
                                    text: line.modelData.label
                                    color: line.on ? Theme.foreground : Theme.text2
                                    font: Theme.hint
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    onClicked: root.chooseAppAction(line.index)
                                }
                            }
                        }
                    }

                    Column {
                        y: Theme.rowHeight
                        x: Theme.spaceL + Theme.spaceXs + Theme.spaceXl + Theme.spaceM
                        width: parent.width - x - Theme.spaceL

                        Repeater {
                            model: row.askers

                            Row {
                                id: asker

                                required property var modelData

                                height: root.endLineHeight
                                spacing: Theme.spaceS

                                Rectangle {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Theme.spaceXs + 2
                                    height: width
                                    radius: width / 2
                                    color: Theme.error
                                }
                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    text: asker.modelData.app + (asker.modelData.reason ? ": " + asker.modelData.reason : "")
                                    color: Theme.text2
                                    font: Theme.hint
                                }
                            }
                        }
                    }

                    // The row itself.
                    Item {
                        width: parent.width
                        height: Theme.rowHeight

                        Rectangle {
                            anchors.fill: parent
                            anchors.leftMargin: Theme.spaceS
                            anchors.rightMargin: Theme.spaceS
                            radius: Theme.radiusRow
                            color: row.alarm ? Theme.error : row.selected && !row.header ? Theme.surfaceHigh : "transparent"
                            border.width: row.askAgain ? Theme.hairline : 0
                            border.color: Theme.warn
                        }

                        Row {
                            visible: row.header
                            x: Theme.spaceL + Theme.spaceXs
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: Theme.spaceS
                            spacing: Theme.spaceS

                            Rectangle {
                                anchors.verticalCenter: parent.verticalCenter
                                width: Theme.dotSize
                                height: Theme.dotSize
                                radius: Theme.radiusPill
                                color: row.modelData.entry.swatch ?? "transparent"
                            }

                            Text {
                                textFormat: Text.PlainText
                                text: row.header ? row.modelData.entry.label : ""
                                color: Theme.text3
                                font: Theme.eyebrow
                            }
                        }

                        // The entry's icon: the app's for apps and windows, the
                        // project's colour for projects, a glyph for actions.
                        Rectangle {
                            id: icon

                            readonly property var entry: row.modelData.entry

                            visible: !row.header
                            x: Theme.spaceL + Theme.spaceXs
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.spaceXl
                            height: Theme.spaceXl
                            radius: Theme.radiusChip
                            color: entry.swatch ? Qt.alpha(entry.swatch, 0.18) : appIcon.visible ? "transparent" : Theme.surfaceHigh
                            opacity: entry.disabled ? 0.5 : 1

                            Rectangle {
                                visible: !!icon.entry.swatch
                                anchors.centerIn: parent
                                width: Theme.dotSize
                                height: Theme.dotSize
                                radius: Theme.radiusPill
                                color: icon.entry.swatch ?? "transparent"
                            }

                            // A command's glyph: a known name, else path data.
                            Glyph {
                                id: rowGlyph

                                anchors.centerIn: parent
                                visible: !icon.entry.swatch && (known || (icon.entry.glyphPath ?? "") !== "")
                                name: icon.entry.glyphName ?? ""
                                path: icon.entry.glyphPath ?? ""
                                color: Theme.text2
                            }

                            Image {
                                id: appIcon

                                anchors.fill: parent
                                visible: !rowGlyph.visible && !!icon.entry.icon && status === Image.Ready
                                source: icon.entry.icon ?? ""
                                sourceSize.width: width
                                sourceSize.height: height
                                fillMode: Image.PreserveAspectFit
                                asynchronous: true
                            }

                            // Actions: the glyph. Apps and windows with no icon in
                            // the theme: their first letter.
                            Text {
                                anchors.centerIn: parent
                                visible: !icon.entry.swatch && !appIcon.visible && !rowGlyph.visible
                                text: icon.entry.glyph ?? (icon.entry.label ?? "").charAt(0).toUpperCase()
                                color: Theme.text2
                                font: icon.entry.glyph ? Theme.body : Theme.label
                            }
                        }

                        Text {
                            id: kind

                            visible: !row.header
                            x: icon.x + icon.width + Theme.spaceM
                            width: 2 * Theme.spaceXxl + Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            // A row ticked with Tab (what a project opens
                            // with, firstopen.js): a tick for its kind.
                            textFormat: Text.PlainText
                            text: row.modelData.entry.ticked ? "✓ " + row.modelData.entry.kind : row.modelData.entry.kind
                            color: row.alarm ? Theme.background : row.modelData.entry.ticked ? Theme.accent : Theme.text3
                            font: Theme.eyebrow
                        }

                        Text {
                            id: hint

                            visible: !row.header
                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, row.width * 0.3)
                            elide: Text.ElideRight
                            horizontalAlignment: Text.AlignRight
                            textFormat: Text.PlainText
                            text: row.confirming ? root.confirmHint(row.modelData.entry) : row.selected && root.canBringHere(row.modelData.entry) ? row.modelData.entry.hint + "  -  Shift+Enter here" : row.selected && row.modelData.entry.selectedHint ? row.modelData.entry.selectedHint : (row.modelData.entry.hint || "")
                            color: row.alarm ? Theme.background : row.askAgain ? Theme.warn : row.modelData.entry.failed ? Theme.error : Theme.text3
                            font: Theme.hint
                        }

                        // An app's badge (#561): its count, in the
                        // attention colour while it pulses.
                        Rectangle {
                            id: badgePill

                            readonly property var badge: row.header ? null : (row.modelData.entry.badge ?? null)
                            readonly property string count: badge ? Badges.countText(badge.count) : ""

                            visible: count !== ""
                            anchors.right: urgentDot.visible ? urgentDot.left : hint.left
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.max(height, badgeCount.implicitWidth + 2 * Theme.spaceXs)
                            height: badgeCount.implicitHeight + Theme.spaceXs / 2
                            radius: Theme.radiusPill
                            color: badge?.pulse ? Theme.attention : Theme.muted

                            Text {
                                id: badgeCount

                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: badgePill.count
                                color: badgePill.badge?.pulse ? Theme.background : Theme.foreground
                                font: Theme.hint
                            }
                        }

                        // A badge row (#563, badgelist.js): urgent, its pulse
                        // not approved (yet), as the shade's chip draws it.
                        Rectangle {
                            id: urgentDot

                            readonly property var badge: row.header || !row.modelData.entry.badgeApp ? null : row.modelData.entry.badge

                            visible: !!badge && badge.urgent === true && badge.pulse !== true
                            anchors.right: hint.left
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.dotSize
                            height: width
                            radius: Theme.radiusPill
                            color: Theme.subtle
                        }

                        // A badge row's progress, along the bottom edge.
                        Rectangle {
                            readonly property var badge: row.header || !row.modelData.entry.badgeApp ? null : row.modelData.entry.badge

                            visible: !!badge && Badges.progressText(badge.progress) !== ""
                            anchors {
                                left: parent.left
                                right: parent.right
                                bottom: parent.bottom
                                leftMargin: Theme.spaceL + Theme.spaceXs
                                rightMargin: Theme.spaceL + Theme.spaceXs
                                bottomMargin: Theme.spaceXs / 2
                            }
                            height: Theme.trackHeight
                            radius: Theme.radiusPill
                            color: Qt.alpha(Theme.muted, 0.6)

                            Rectangle {
                                width: parent.width * Math.max(0, Math.min(1, parent.badge?.progress ?? 0))
                                height: parent.height
                                radius: Theme.radiusPill
                                color: Theme.accent
                            }
                        }

                        Text {
                            visible: !row.header
                            anchors.left: kind.right
                            anchors.leftMargin: Theme.spaceM
                            anchors.right: badgePill.visible ? badgePill.left : urgentDot.visible ? urgentDot.left : hint.left
                            anchors.rightMargin: Theme.spaceM
                            anchors.verticalCenter: parent.verticalCenter
                            elide: Text.ElideRight
                            textFormat: Text.StyledText
                            text: row.asked ? root.highlighted(Ending.label(root.endAskers), []) : root.highlighted(row.modelData.entry.label, row.alarm ? [] : row.modelData.positions)
                            color: row.alarm ? Theme.background : row.modelData.entry.disabled ? Theme.text3 : Theme.foreground
                            font: Theme.body
                        }

                        MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: !row.header
                            // Only when the pointer moved: rows re-laid
                            // out under a still one, as you type, must not
                            // take the selection off the best match.
                            onPositionChanged: mouse => {
                                if (!root.pointer.moved(this, mouse.x, mouse.y))
                                    return;
                                if (row.index !== root.current)
                                    root.appActions = null;
                                root.current = row.index;
                                root.confirming = -1;
                            }
                            onClicked: root.activate(row.index)
                        }
                    }
                }
            }

            // Writing a new agent: which project, and the name it will get.
            Item {
                visible: root.spawning !== null
                width: parent.width
                height: visible ? 2 * Theme.rowHeight : 0

                Text {
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.spawning ? "New agent in " + root.spawning.name + (root.spawnBusy ? " - starting..." : "") : ""
                    color: Theme.text2
                    font: Theme.body
                }

                Text {
                    y: Theme.rowHeight
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.spawnField === "name" ? "Editing the branch name  -  Tab prompt  -  Enter start  -  Esc back" : "Branch " + (root.spawnNameEdited ? root.spawnName : root.slug(input.text)) + "  -  Tab edit name  -  Enter start  -  Esc back"
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // A secret NetworkManager asks for (#432): what for, and the
            // keys.
            Item {
                visible: root.secretFor !== null
                width: parent.width
                height: visible ? 2 * Theme.rowHeight : 0

                Text {
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.secretFor ? Wifi.title(root.secretFor.request) : ""
                    color: root.secretFor?.request.retry ? Theme.error : Theme.text2
                    font: Theme.body
                }

                Text {
                    y: Theme.rowHeight
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.secretFor ? Wifi.keys(root.secretFor.request, root.secretFor.step, root.screenShared) : ""
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // A hidden network's name: the keys.
            Item {
                visible: root.wifiNaming
                width: parent.width
                height: visible ? Theme.rowHeight : 0

                Text {
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: "A hidden network's name, exactly  -  Enter join  -  Esc back"
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // Renaming a project: which one, and the keys.
            Item {
                visible: root.renaming !== null
                width: parent.width
                height: visible ? 2 * Theme.rowHeight : 0

                Text {
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.renaming ? "Rename " + root.renaming.name + (root.renameBusy ? " - renaming..." : "") : ""
                    color: Theme.text2
                    font: Theme.body
                }

                Text {
                    y: Theme.rowHeight
                    x: Theme.spaceL + Theme.spaceXs
                    width: parent.width - 2 * x
                    height: Theme.rowHeight
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: "Only the name changes; the workspace stays  -  Enter rename  -  Esc back"
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // Picking an agent: the keys.
            Text {
                visible: !!root.sending && root.results.length > 0
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: "↑↓ choose  -  Enter send  -  Esc cancel (the toast comes back)"
                color: Theme.text3
                font: Theme.hint
            }

            Text {
                // What an app's view says about itself (#527): waiting,
                // silent or gone; shown even with rows (a gone view's).
                readonly property var notice: root.appView ? Commands.notice(root.appView, root.commandsPart) : null
                readonly property string emptyText: root.appView ? Commands.emptyText(root.appView, root.commandsPart, root.query, root.rankPending) : root.opensFor ? (root.rankPending ? "" : "No matches") : root.trayMenu ? (root.trayMenu.loading ? "Reading the menu…" : root.trayMenu.error ? root.trayMenu.error : root.query !== "" ? "No matches" : "Nothing in this menu") : root.focusFor ? "Not a duration: try 45, 45m, 2h or 1h30m (a week at most)" : root.clipping ? Clips.emptyText({
                    error: root.clipsError,
                    enabled: root.clipsEnabled,
                    loading: root.clipsLoading,
                    query: root.query
                }) : root.listingDesigns ? Designs.emptyText({
                    error: root.designsError,
                    loading: root.designsLoading,
                    query: root.query
                }) : root.listingPermissions ? Permissions.emptyText({
                    error: root.grantsError,
                    loading: root.grantsLoading,
                    query: root.query
                }) : root.listingWifi ? (root.query !== "" ? "No matches" : "") : root.listingBadges ? BadgeRows.emptyText({
                    query: root.query
                }) : root.listingDevices ? Bt.emptyText({
                    enabled: system.bluetooth.enabled,
                    agent: root.btAgent,
                    query: root.query
                }) : root.listingKeys ? (root.query !== "" ? "No matches" : root.keysApp ? "This app has no shortcuts" : "No app has asked for a shortcut") : root.searchingHistory ? Conversations.emptyText({
                    error: root.historyError,
                    loading: root.historyLoading || root.rankPending,
                    query: root.query,
                    scope: root.historyScope,
                    all: root.historyAll
                }) : root.sharing ? (root.query === "" ? "Nothing to share" : "No matches") : root.choosing ? (root.rankPending ? "" : root.query === "" ? "No apps" : "No matches") : root.filing ? (root.fileError !== "" ? root.fileError : root.fileListing === null || root.rankPending ? "" : root.query === "" ? "Nothing here" : "No matches") : root.query === "" ? "No agents or open projects" : "No matches"

                visible: root.status !== "" || (!!notice && notice.text !== "") || ((root.results.length === 0 || (!!root.filing && root.fileError !== "")) && (root.query !== "" || !!root.sending || !!root.sharing || !!root.choosing || !!root.filing || root.clipping || root.listingDesigns || root.listingKeys || root.listingPermissions || root.listingDevices || root.listingBadges || listingWifi || root.listingWifi || root.searchingHistory || !!root.focusFor || root.recordSound || !!root.opensFor || !!root.trayMenu || !!root.appView) && emptyText !== "")
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: root.status !== "" ? root.status : notice && notice.text !== "" ? notice.text : emptyText
                color: root.status !== "" || (notice && notice.alert) ? Theme.error : Theme.text3
                font: Theme.body
            }

            // A view the app filters (#528): who reads what is typed.
            Text {
                readonly property string said: root.appView ? Commands.typedTo(root.appView, root.commandsPart) : ""

                visible: said !== ""
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                rightPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: said
                color: Theme.text3
                font: Theme.hint
            }

            // Choosing a file in a folder with images: the selected one's
            // thumbnail, or what the file is. Always this tall while the
            // rows have an image, so moving never resizes the box.
            Item {
                id: filePreview

                readonly property var shown: Files.preview(root.results[root.current]?.entry ?? null)

                visible: !!root.filing && !root.filePlaces && Files.method(root.filing.body) === "open" && !root.filing.body.directory && Files.hasImages(root.results)
                width: parent.width
                height: visible ? 3 * Theme.rowHeight - Theme.spaceS : 0

                Rectangle {
                    x: Theme.spaceS
                    y: 0
                    width: parent.width - 2 * Theme.spaceS
                    height: parent.height - Theme.spaceXs
                    radius: Theme.radiusRow
                    color: Theme.surface

                    Image {
                        id: fileThumb

                        x: Theme.spaceM
                        anchors.verticalCenter: parent.verticalCenter
                        width: 2 * height
                        height: parent.height - 2 * Theme.spaceS
                        visible: filePreview.shown.image !== ""
                        source: filePreview.visible ? filePreview.shown.image : ""
                        sourceSize.width: 2 * width
                        sourceSize.height: 2 * height
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                    }

                    Column {
                        anchors.left: fileThumb.visible ? fileThumb.right : parent.left
                        anchors.leftMargin: Theme.spaceM
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.spaceM
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceXs

                        Repeater {
                            model: filePreview.shown.lines

                            delegate: Text {
                                required property var modelData
                                required property int index

                                width: parent.width
                                elide: Text.ElideMiddle
                                textFormat: Text.PlainText
                                text: modelData
                                color: index === 0 ? Theme.foreground : Theme.text3
                                font: index === 0 ? Theme.label : Theme.hint
                            }
                        }
                    }
                }
            }

            // The clipboard history: the selected clip, always this tall
            // (eight lines of text and a footer), whatever is selected.
            Item {
                visible: root.clipping
                width: parent.width
                height: visible ? previewBox.height + Theme.spaceXs : 0

                FontMetrics {
                    id: previewMetrics

                    font: Theme.hint
                }

                Rectangle {
                    id: previewBox

                    readonly property var selected: root.clipping ? (root.results[root.current]?.entry.clip ?? null) : null
                    readonly property string kind: selected ? selected.kind : ""
                    readonly property var foot: selected ? Clips.footer(selected) : ({
                            more: "",
                            info: ""
                        })

                    x: Theme.spaceS
                    width: parent.width - 2 * Theme.spaceS
                    height: previewBody.height + previewFoot.height
                    radius: Theme.radiusRow
                    color: Theme.surface

                    Item {
                        id: previewBody

                        width: parent.width
                        height: previewMetrics.lineSpacing * Clips.previewLines + 2 * Theme.spaceS
                        clip: true

                        Text {
                            id: previewText

                            // Wrapped lines can run past the pane before
                            // the eighth line does.
                            readonly property bool cut: implicitHeight > height

                            visible: previewBox.kind === "text"
                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            height: parent.height - Theme.spaceS
                            textFormat: Text.PlainText
                            wrapMode: Text.WrapAnywhere
                            text: visible ? previewBox.selected.preview : ""
                            color: Theme.text2
                            font: Theme.hint
                        }

                        // Text that goes on fades out at the bottom.
                        Rectangle {
                            visible: previewText.visible && (previewText.cut || previewBox.foot.more !== "")
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 2 * previewMetrics.lineSpacing
                            gradient: Gradient {
                                GradientStop {
                                    position: 0
                                    color: Qt.alpha(Theme.surface, 0)
                                }
                                GradientStop {
                                    position: 1
                                    color: Theme.surface
                                }
                            }
                        }

                        Image {
                            visible: previewBox.kind === "image"
                            anchors.fill: parent
                            anchors.margins: Theme.spaceS
                            source: visible ? "file://" + previewBox.selected.path : ""
                            sourceSize.width: width
                            sourceSize.height: height
                            fillMode: Image.PreserveAspectFit
                            asynchronous: true
                        }

                        Column {
                            visible: previewBox.kind === "files"
                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM

                            Repeater {
                                model: previewBox.kind === "files" ? previewBox.selected.files.slice(0, Clips.previewLines) : []

                                delegate: Row {
                                    required property var modelData

                                    spacing: Theme.spaceS

                                    Text {
                                        textFormat: Text.PlainText
                                        text: "▤ " + parent.modelData.name
                                        color: Theme.text2
                                        font: Theme.hint
                                    }

                                    Text {
                                        textFormat: Text.PlainText
                                        text: parent.modelData.dir
                                        color: Theme.text3
                                        font: Theme.hint
                                    }
                                }
                            }
                        }

                        Text {
                            visible: !previewBox.selected
                            anchors.centerIn: parent
                            text: "Nothing to preview"
                            color: Theme.text3
                            font: Theme.label
                        }
                    }

                    Item {
                        id: previewFoot

                        y: previewBody.height
                        width: parent.width
                        height: Theme.rowHeight - Theme.spaceS

                        Rectangle {
                            width: parent.width
                            height: Theme.hairline
                            color: Theme.surfaceHigh
                        }

                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: Theme.spaceM
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            text: previewBox.foot.more !== "" ? previewBox.foot.more : previewText.visible && previewText.cut ? "▾ continues" : ""
                            color: Theme.warn
                            font: Theme.hint
                        }

                        Text {
                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceM
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            text: previewBox.foot.info
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }
                }
            }

            // Sharing the screen: "don't ask again" and the Keys chip
            // (#495); opening a file: "always use this". And the keys.
            Item {
                id: footer

                readonly property bool ticked: root.choosing ? root.chooseAlways : root.shareRemember
                readonly property string label: root.choosing ? Chooser.alwaysLabel(root.choosing.body) : Share.rememberLabel(root.sharing?.app ?? "")

                visible: !!root.sharing || (!!root.choosing && label !== "")
                width: parent.width
                height: visible ? Theme.rowHeight : 0

                Rectangle {
                    width: parent.width
                    height: Theme.hairline
                    color: Theme.surfaceHigh
                }

                Rectangle {
                    id: rememberBox

                    // A recording's pick has nothing to remember.
                    visible: !root.sharing?.recording
                    x: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.dotSize * 2
                    height: width
                    radius: Theme.radiusChip / 2
                    color: footer.ticked ? Theme.ok : "transparent"
                    border.width: footer.ticked ? 0 : Theme.hairline * 1.5
                    border.color: Theme.subtle

                    Text {
                        anchors.centerIn: parent
                        visible: footer.ticked
                        text: "✓"
                        color: Theme.background
                        font: Theme.hint
                    }
                }

                Text {
                    anchors.left: rememberBox.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: keysChip.visible ? keysChip.left : keyHints.left
                    anchors.rightMargin: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    visible: rememberBox.visible
                    text: footer.label
                    color: Theme.text2
                    font: Theme.body
                }

                // The Keys chip (#495): the accent while on, an outline off.
                // First in a recording's footer, which has nothing to
                // remember; else before the keys.
                Rectangle {
                    id: keysChip

                    readonly property bool on: root.shareKeys

                    visible: !root.choosing && !!root.sharing?.keys
                    // Over the footer's own MouseArea: a click on the chip
                    // flips it, not "don't ask again".
                    z: 1
                    x: rememberBox.visible ? keyHints.x - Theme.spaceM - width : Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    width: keysText.implicitWidth + 2 * Theme.spaceM
                    height: keysText.implicitHeight + Theme.spaceXs * 2
                    radius: height / 2
                    color: on ? Qt.alpha(Theme.accent, 0.18) : "transparent"
                    border.width: Theme.hairline
                    border.color: on ? Qt.alpha(Theme.accent, 0.45) : Theme.subtle

                    Text {
                        id: keysText

                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: "⌨ " + Share.keysLabel(keysChip.on)
                        color: keysChip.on ? Theme.accent : Theme.text3
                        font: Theme.hint
                    }

                    MouseArea {
                        anchors.fill: parent
                        onClicked: root.shareKeys = !root.shareKeys
                    }
                }

                // The keys, at the right. Not `shareKeys`: an id would
                // shadow root's property of that name in its functions.
                Text {
                    id: keyHints

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: root.choosing ? "Tab toggle  -  Enter open  -  Esc cancel" : Share.footerKeys(!!root.sharing?.recording, !!root.sharing?.keys)
                    color: Theme.text3
                    font: Theme.hint
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: {
                        if (root.choosing)
                            root.chooseAlways = !root.chooseAlways;
                        else if (!root.sharing?.recording)
                            root.shareRemember = !root.shareRemember;
                    }
                }
            }

            // Choosing a file: the keys.
            Text {
                visible: !!root.filing
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                rightPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: root.filing ? Files.footer({
                    body: root.filing.body,
                    inPlaces: root.filePlaces,
                    ticked: Files.tickedPaths(root.fileTicked).length,
                    selected: root.results[root.current]?.entry ?? null,
                    back: Files.crumb(root.fileFolder, root.filePlace, root.filing.body.home)
                }) : ""
                color: Theme.text3
                font: Theme.hint
            }

            // What a project opens with: its setting now, and the keys.
            Text {
                visible: !!root.opensFor
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                rightPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: root.opensFor ? FirstOpen.nowText(root.project(root.opensFor.project), root.firstOpenDefault, root.appsById()) + "  -  " + FirstOpen.keysText(root.opensFor.ticked, root.opensFor.hidden) : ""
                color: Theme.text3
                font: Theme.hint
            }

            // The clipboard history: the keys.
            Text {
                visible: root.clipping
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: (root.results.length > 0 ? "↑↓ choose  -  Enter copy  -  Shift+Del forget  -  " : "") + "Esc " + (root.clipsFrom === "palette" ? "back" : "close")
                color: Theme.text3
                font: Theme.hint
            }

            // The conversation search: the selected hit's excerpt, always
            // three lines tall, whatever is selected.
            Item {
                visible: root.searchingHistory && root.results.length > 0
                width: parent.width
                height: visible ? historyPreview.height + Theme.spaceXs : 0

                FontMetrics {
                    id: historyMetrics

                    font: Theme.label
                }

                Rectangle {
                    id: historyPreview

                    readonly property var hit: root.searchingHistory ? (root.results[root.current]?.entry.historyHit ?? null) : null

                    x: Theme.spaceS
                    width: parent.width - 2 * Theme.spaceS
                    height: historyMetrics.lineSpacing * 3 + 2 * Theme.spaceS
                    radius: Theme.radiusRow
                    color: Theme.surface

                    Text {
                        x: Theme.spaceM
                        y: Theme.spaceS
                        width: parent.width - 2 * Theme.spaceM
                        height: parent.height - 2 * Theme.spaceS
                        // Escaped in conversations.js: only its own marks
                        // are markup.
                        textFormat: Text.StyledText
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        text: historyPreview.hit ? Conversations.excerptHtml(historyPreview.hit, Theme.accent) : ""
                        color: Theme.text2
                        font: Theme.label
                    }
                }
            }

            // The conversation search: the keys.
            Text {
                readonly property string tab: Conversations.tabHint(root.historyScope, root.historyAll)

                visible: root.searchingHistory
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: (root.results.length > 0 ? "↑↓ choose  -  Enter open  -  " : "") + (tab ? tab + "  -  " : "") + "Esc " + (root.historyFrom === "palette" ? "back" : "close")
                color: Theme.text3
                font: Theme.hint
            }

            // The Wi-Fi networks: the keys.
            Text {
                visible: root.listingWifi && !root.typing
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: (root.results.length > 0 ? "↑↓ choose  -  Enter join  -  " : "") + "Esc " + (root.wifiFrom === "palette" ? "back" : "close")
                color: Theme.text3
                font: Theme.hint
            }

            // Every badge: the keys.
            Text {
                visible: root.listingBadges
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: BadgeRows.keys({
                    rows: root.results.length,
                    from: root.badgesFrom
                })
                color: Theme.text3
                font: Theme.hint
            }

            // Pairing a Bluetooth device: the keys.
            Text {
                visible: root.listingDevices
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: Bt.keys({
                    pairing: root.pairingAddress !== "",
                    rows: root.results.length,
                    from: root.devicesFrom
                })
                color: Theme.text3
                font: Theme.hint
            }

            // The design list: the keys.
            Text {
                visible: root.listingDesigns
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: (root.results.length > 0 ? "↑↓ choose  -  Enter open  -  Shift+Del forget  -  " : "") + "Esc back"
                color: Theme.text3
                font: Theme.hint
            }

            // Permissions: the keys for the selected grant, or what the
            // change just made means for an app already using it.
            Text {
                readonly property var entry: root.listingPermissions ? (root.results[root.current]?.entry ?? null) : null
                readonly property bool noting: !!root.permsNote && (root.permsNote.gone || (!!entry && entry.key === root.permsNote.key))

                visible: root.listingPermissions
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                rightPadding: Theme.spaceL
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: noting ? root.permsNote.text : Permissions.footer(entry?.grant ?? null)
                color: noting ? Theme.accent : Theme.text3
                font: Theme.hint
            }

            // App shortcuts: the keys, or the key being taken.
            Text {
                visible: root.listingKeys
                width: parent.width
                height: visible ? Theme.rowHeight - Theme.spaceXs : 0
                leftPadding: Theme.spaceL + Theme.spaceXs
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: root.keysTaking ? "Press the new key for " + (root.keysTaking.description || root.keysTaking.id) + ": " + Shortcuts.held(root.keysHeld) + "  -  Esc keeps " + (root.keysTaking.display || "no key") : (root.results.length > 0 ? "↑↓ choose  -  Enter change key  -  Shift+Del remove  -  " : "") + "Esc " + (root.keysFrom === "palette" ? "back" : "close")
                color: root.keysTaking ? Theme.accent : Theme.text3
                font: Theme.hint
            }
        }
    }
}
