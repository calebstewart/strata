// The overlay's control block beside the clock (#196): a row of wide
// sliders (volume, strata's own sounds, #425, the mic, brightness) over rows of toggle tiles (Wi-Fi or
// the network, Bluetooth, keep awake, running timers, #436, spend, power mode
// and the charge limit, #244, the VPN, #255, night light, #252, location,
// #431, and the keyboard layout, #439), and
// below them, while media
// plays or is paused, the now-playing card (MediaCard). Which sliders and
// tiles show, and in what order, is
// `sliderNames` and `tileNames` (programs.strata.overlay.sliders and .tiles,
// #249). A tile whose device is absent (no backlight, no input device, no
// Bluetooth adapter) drops out and the next takes its place; at most
// `tileLimit` tiles show, four to a row, and a last row never holds one
// alone. The tiles in a row share its width. A tile whose service is merely
// down (no PipeWire, no NetworkManager, no strata-core) stays, as "--".
//
// External tiles (#367), which apps ask for over D-Bus, come from the
// `tiles` part (`external`). One is named `external:<app-id>/<tile-id>` in
// either list, and `external` stands for every approved one not named, in
// name order: sliders in the slider row (at most `sliderLimit`), the rest
// among the tiles. A tile not approved shows as a request row under the
// tiles (at most two), never as a tile. An external tile whose app left is
// dimmed, as "--", until strata-core drops it.
//
// The sliders take drag and wheel, the round buttons toggle, and a tile's
// list opens below the rows, as wide as the block (ListPanel), pushing the
// boxes down. One list is open at a time (`openList`): opening another swaps
// them, and opening any pins the shade (`host.pin()`); closing one leaves it
// pinned. The tiles take plain values and call plain functions, so the test
// drives them with a stand-in for SystemInfo and the overlay.
import QtQuick
import ".."
import "../capture.js" as Capture
import "../display.js" as Display
import "../nightlight.js" as NightLight
import "../timers.js" as Timers

Column {
    id: block

    // SystemInfo, or anything with its properties.
    required property var system
    // The `spend` part, or null before the first one.
    property var spend: null
    // The `limits` part (usage limit windows), or null.
    property var limits: null
    // The `capture` part's uses (#288): the mic tile names the apps reading
    // it, and the share row lists screen shares and cameras in use.
    property var capture: []
    // The `projects` part, for the spend bar's hues.
    property var projects: []
    // The `awake` part (keep awake), or null while strata-core is down.
    property var awake: null
    // The `timers` part (#436): running timers and alarms, soonest first,
    // or null while strata-core is down.
    property var timers: null
    // The `power` part (#244): power-profiles-daemon's profiles and the
    // battery's charge limit, or null while strata-core is down.
    property var power: null
    // The `vpn` part (#255): NetworkManager's saved VPN and WireGuard
    // connections, or null while strata-core is down.
    property var vpn: null
    // The `nightLight` part (#252): hyprsunset's tint and its schedule, or
    // null while strata-core is down.
    property var nightLight: null
    // strata-core is up and has night light turned off (no `nightLight`
    // part, as without the home-manager module): its tile drops out.
    property bool nightLightOff: false
    // The `location` part (#431): whether apps may have the location
    // through GeoClue, and whether one reads it; null while strata-core is
    // down. Without GeoClue (`installed` false) its tile drops out.
    property var location: null
    // The `keyboard` part (#439): the main keyboard's layouts and the
    // active one, or null while strata-core is down. Its tile, which is not
    // in the default list, shows only with more than one layout.
    property var keyboard: null
    // The `sound` part (#425): strata's own sound level and mute
    // ({enabled, level, muted}), or null while strata-core is down. With
    // sounds turned off (`enabled` false) the slider drops out.
    property var sound: null
    // The battery (Battery.qml, or anything with its present, percent and
    // pluggedIn), for the charge limit's detail; null for none.
    property var battery: null
    // Calls strata-core: anything with StrataState's call(method, params),
    // or null.
    property var daemon: null
    // The time, for keep awake's countdown (the overlay's clock).
    property var now: new Date()
    // The overlay (Overlay.qml: pin, close, interact, pointerPressed,
    // pointerReleased), or null.
    property var host: null
    // strata-core can pair a Bluetooth device (its agent is registered):
    // the Bluetooth list ends with "Pair a new device…", which asks for
    // the palette's mode (`pairWanted`) and closes the shade.
    property bool canPair: false
    signal pairWanted
    // The shade is on screen (open, or sliding away): the now-playing card
    // animates and holds the player it shows.
    property bool shown: false

    // The sliders and toggle tiles to show, in order (#249): ShellConfig's
    // overlaySliders and overlayTiles. Unknown names, and a name again, are
    // left out.
    property var sliderNames: ["volume", "sounds", "mic", "brightness"]
    property var tileNames: ["network", "bluetooth", "keep-awake", "timers", "spend", "power-mode", "charge-limit", "night-light", "location"]
    // The most tiles shown: two rows of four, so the shade grows no taller
    // than that whatever is listed. Fixed; a property so the test can
    // lower it below the catalogue.
    property int tileLimit: 8
    readonly property int tilesPerRow: 4
    // One row of sliders, however many external ones there are.
    readonly property int sliderLimit: 4

    // The `tiles` part (#367), or null.
    property var external: null
    // A theme icon's file (Quickshell.iconPath), and an app id's desktop
    // entry name: OverlayWindow's, since the test has no Quickshell.
    property var iconPath: name => ""
    property var appTitle: id => ""

    readonly property var externalTiles: external?.tiles ?? []
    // Each external tile by its name in the lists.
    readonly property var externalByName: {
        const out = {};
        for (const t of externalTiles)
            out["external:" + t.key] = t;
        return out;
    }
    function isExternal(name) {
        return name.startsWith("external:");
    }

    // Whether each one's device is there; a name not here is always there.
    readonly property var sliderPresent: ({
            "volume": true,
            "sounds": sound?.enabled ?? true,
            "mic": hasMicTile,
            "brightness": system.hasBacklight
        })
    readonly property var tilePresent: ({
            "network": true,
            "bluetooth": hasBluetooth,
            "keep-awake": true,
            "timers": hasTimers,
            "spend": true,
            "power-mode": hasProfileTile,
            "charge-limit": hasChargeTile,
            "vpn": hasVpnTile,
            "night-light": !nightLightOff,
            "location": location?.installed ?? true,
            "keyboard": (keyboard?.layouts?.length ?? 0) > 1
        })

    // The names with `external` spelled out: each approved external tile
    // of the row's kind (sliders or not) that neither list names.
    function expanded(names, sliders) {
        const named = (tileNames ?? []).concat(sliderNames ?? []);
        const out = [];
        for (const n of names ?? []) {
            if (n !== "external") {
                out.push(n);
                continue;
            }
            for (const t of externalTiles)
                if ((t.kind === "slider") === sliders && !named.includes("external:" + t.key))
                    out.push("external:" + t.key);
        }
        return out;
    }

    // The names listed, known, once each and present, in order.
    function chosen(names, present, sliders) {
        const out = [];
        for (const n of expanded(names, sliders)) {
            const ext = externalByName[n];
            const here = isExternal(n) ? ext !== undefined && (ext.kind === "slider") === sliders : n in present && present[n];
            if (here && !out.includes(n))
                out.push(n);
        }
        return out;
    }
    readonly property var shownSliders: chosen(sliderNames, sliderPresent, true).slice(0, sliderLimit)
    readonly property var shownTiles: chosen(tileNames, tilePresent, false).slice(0, tileLimit)

    // An external tile takes input: its app is there and it is enabled.
    function externalLive(t) {
        return t !== null && t !== undefined && !t.gone && t.enabled;
    }
    function externalIconKind(t) {
        if (!externalLive(t))
            return "disabled";
        if (t.kind !== "toggle")
            return "label";
        return t.waiting ? "waiting" : t.on ? "on" : "off";
    }
    // A theme icon, its symbolic variant first.
    function themedIcon(name) {
        if (!name)
            return "";
        return iconPath(name + "-symbolic") || iconPath(name) || "";
    }
    function appLabel(id) {
        return appTitle(id) || appName(id);
    }
    function externalAction(t, action, value) {
        daemon?.call("tiles.action", { key: t.key, action: action, value: value ?? null });
    }
    function externalHasList(t) {
        return externalLive(t) && (t.kind === "toggle" || t.kind === "menu") && (t.items ?? []).length > 0;
    }
    function externalList(key) {
        const t = externalByName["external:" + key];
        if (!t)
            return { title: "", rows: [] };
        return {
            title: t.itemsTitle || t.label,
            rows: (t.items ?? []).map(i => ({
                        key: i.id,
                        glyph: i.glyph || (i.current ? "check" : ""),
                        name: i.label,
                        meta: i.meta,
                        current: i.current
                    }))
        };
    }

    // How many tiles each row holds: rows of four, but a last row of one
    // takes one from the row above (5 is 3 + 2, 6 is 4 + 2).
    function rowSizes(n) {
        const rows = [];
        for (let left = n; left > 0; left -= tilesPerRow)
            rows.push(Math.min(tilesPerRow, left));
        if (rows.length > 1 && rows[rows.length - 1] === 1) {
            rows[rows.length - 2] -= 1;
            rows[rows.length - 1] += 1;
        }
        return rows;
    }
    readonly property var tileRows: rowSizes(shownTiles.length)

    // Where a tile sits in the tile rows, { x, y, width }, or null when it
    // is not shown.
    function tileSlot(name) {
        let i = shownTiles.indexOf(name);
        if (i < 0)
            return null;
        let row = 0;
        while (i >= tileRows[row]) {
            i -= tileRows[row];
            row += 1;
        }
        const n = tileRows[row];
        const w = (width - spacing * (n - 1)) / n;
        return { x: i * (w + spacing), y: row * (Theme.tileHeight + spacing), width: w };
    }

    // Where a slider sits in its row, as tileSlot.
    function sliderSlot(name) {
        const i = shownSliders.indexOf(name);
        if (i < 0)
            return null;
        const n = shownSliders.length;
        const w = (width - spacing * (n - 1)) / n;
        return { x: i * (w + spacing), y: 0, width: w };
    }

    // The tile or slider each list opens from: a list whose owner is not
    // shown (taken out, or its device gone) closes.
    readonly property var listOwner: ({
            "output": "volume",
            "input": "mic",
            "wifi": "network",
            "bluetooth": "bluetooth",
            "awake": "keep-awake",
            "timers": "timers",
            "spend": "spend",
            "profile": "power-mode",
            "charge": "charge-limit",
            "vpn": "vpn"
        })
    function ownerShown(list) {
        if (list.startsWith("ext:"))
            return shownTiles.includes("external:" + list.slice(4)) && externalHasList(externalByName["external:" + list.slice(4)]);
        const owner = listOwner[list];
        return owner === undefined || shownTiles.includes(owner) || shownSliders.includes(owner);
    }
    onShownTilesChanged: {
        if (openList !== "" && !ownerShown(openList))
            closeList();
    }
    onShownSlidersChanged: {
        if (openList !== "" && !ownerShown(openList))
            closeList();
    }
    // An external tile's rows can go while it stays.
    onExternalTilesChanged: {
        if (openList.startsWith("ext:") && !ownerShown(openList))
            closeList();
    }

    // The list that is open below the rows: "output", "input", "wifi",
    // "bluetooth", "awake", "timers", "spend", "profile", "charge", "vpn",
    // "ext:<app-id>/<tile-id>" (an external tile's menu), or "" for none.
    property string openList: ""
    // The one open before, so an external tile hears its menu close.
    property string lastOpenList: ""

    // Networks are looked for, and the audio devices tracked, only while
    // their list is open.
    onOpenListChanged: {
        system.wifiScanning = openList === "wifi";
        system.listingAudio = openList === "output" || openList === "input";
        if (lastOpenList.startsWith("ext:"))
            sendOpen(lastOpenList.slice(4), false);
        if (openList.startsWith("ext:"))
            sendOpen(openList.slice(4), true);
        lastOpenList = openList;
    }
    function sendOpen(key, open) {
        const t = externalByName["external:" + key];
        if (externalLive(t))
            externalAction(t, "open", open);
    }

    // Open a tile's list, swapping out any other, or close it if it is the
    // one open. Opening pins the shade; closing leaves it pinned.
    function toggleList(name) {
        if (openList === name) {
            openList = "";
            return;
        }
        openList = name;
        host?.pin();
    }

    function closeList() {
        openList = "";
    }

    // The shade has slid away: no list is open the next time, and the
    // now-playing card starts on the first player.
    function reset() {
        closeList();
        mediaCard.reset();
    }

    // The open list's footer title and rows (ListPanel), and what a click on
    // a row does.
    readonly property var list: {
        switch (openList) {
        case "output":
            return outputList;
        case "input":
            return inputList;
        case "wifi":
            return wifiList;
        case "bluetooth":
            return bluetoothList;
        case "awake":
            return awakeList;
        case "timers":
            return timersList;
        case "spend":
            return spendList;
        case "profile":
            return profileList;
        case "charge":
            return chargeList;
        case "vpn":
            return vpnList;
        default:
            return openList.startsWith("ext:") ? externalList(openList.slice(4)) : { title: "", rows: [] };
        }
    }

    function activate(name, row) {
        switch (name) {
        case "output":
            system.setDefaultSink(row.key);
            break;
        case "input":
            system.setDefaultSource(row.key);
            break;
        case "wifi":
            // The network in use does nothing: no accidental disconnect.
            // One not saved is joined through strata-core, and one with a
            // password or a hidden one through the palette, which takes the
            // keyboard: the shade goes.
            if (row.other) {
                host?.close();
                system.joinOther();
            } else if (row.current) {
                break;
            } else if (row.saved) {
                system.joinWifi(row.key);
            } else if (!row.dim) {
                // A dimmed row, an enterprise network, is not joined here.
                if (row.secure)
                    host?.close();
                system.joinNew(row.key);
            }
            break;
        case "bluetooth":
            if (row.key === "pair") {
                host?.close();
                pairWanted();
            } else {
                bluetooth.toggleDevice(row.key);
            }
            break;
        case "awake":
            if (row.key === "off")
                setAwake(false, 0);
            else
                setAwake(true, row.minutes);
            break;
        case "timers":
            daemon?.call("timer.cancel", { id: row.id });
            break;
        case "profile":
            if (!row.current)
                setProfile(row.key);
            break;
        case "charge":
            if (!row.current)
                setCharge(row.key);
            break;
        case "vpn":
            // Up or on its way: down (a connect that hangs can be called
            // off).
            daemon?.call(row.current || row.activating ? "vpn.down" : "vpn.up", { uuid: row.key });
            break;
        default:
            if (name.startsWith("ext:")) {
                const t = externalByName["external:" + name.slice(4)];
                if (externalLive(t))
                    externalAction(t, "select", row.key);
            }
            break;
        }
    }

    // The outputs, the default one checked. The list is there when it has an
    // output to switch to: one that is not the default (which may itself be
    // left out of the list).
    readonly property bool hasOutputList: (system.sinks ?? []).some(s => !s.isDefault)
    readonly property var outputList: {
        const sinks = system.sinks ?? [];
        return {
            title: "Output · " + sinks.length + (sinks.length === 1 ? " device" : " devices"),
            rows: sinks.map(s => ({
                        key: s.id,
                        glyph: s.isDefault ? "check" : s.bluetooth ? "headphones" : "volume",
                        name: s.name,
                        meta: [s.kind, s.isDefault ? "default" : ""].filter(x => x).join(" · "),
                        hoverMeta: s.isDefault ? "" : "make default",
                        current: s.isDefault
                    }))
        };
    }

    // A list whose tile loses it (the outputs down to one) closes.
    onHasOutputListChanged: {
        if (!hasOutputList && openList === "output")
            closeList();
    }

    // The mic tile is there with an input device, and stays as "--" without
    // PipeWire, like volume; with PipeWire up and no input it is absent. An
    // input with none of them the default still shows it, as "--", so one
    // can be chosen.
    readonly property bool hasMicTile: !system.pipewireReady || system.hasSource || (system.sources ?? []).length > 0

    // The inputs, the default one checked; there when it has an input to
    // switch to, as for the outputs.
    readonly property bool hasInputList: (system.sources ?? []).some(s => !s.isDefault)
    readonly property var inputList: {
        const sources = system.sources ?? [];
        return {
            title: "Input · " + sources.length + (sources.length === 1 ? " device" : " devices"),
            rows: sources.map(s => ({
                        key: s.id,
                        glyph: s.isDefault ? "check" : s.bluetooth ? "headphones" : s.webcam ? "webcam" : "mic",
                        name: s.name,
                        meta: [s.kind, s.isDefault ? "default" : ""].filter(x => x).join(" · "),
                        hoverMeta: s.isDefault ? "" : "make default",
                        current: s.isDefault
                    }))
        };
    }

    onHasInputListChanged: {
        if (!hasInputList && openList === "input")
            closeList();
    }

    // The networks, for a Wi-Fi radio that is on (and not turning off).
    readonly property bool hasWifiList: system.hasNetworkManager && system.hasWifi && system.wifiEnabled && (system.wifiPending ?? "") !== "off"
    // The one in use first (checked, with its signal), then the saved ones
    // (a click joins), then the rest (a click joins through strata-core,
    // and the palette asks for a password; an enterprise one is dimmed:
    // strata does not set those up), each group by signal. "Other
    // network…" last, for a hidden one.
    readonly property var wifiList: {
        const group = n => n.connected ? 0 : n.saved ? 1 : 2;
        const nets = (system.nearbyNetworks ?? []).slice().sort((a, b) => group(a) - group(b) || b.signal - a.signal || a.name.localeCompare(b.name));
        const open = n => n.security === "open" || n.security === "owe";
        const enterprise = n => n.security === "enterprise";
        return {
            title: "Wi-Fi · " + (nets.length === 0 ? "no networks" : nets.length === 1 ? "1 network" : nets.length + " networks"),
            rows: nets.map(n => ({
                        key: n.name,
                        glyph: n.connected ? "check" : n.secure ? "lock" : "wifi",
                        name: n.name,
                        meta: n.connected ? "connected" : n.connecting ? "connecting…" : n.saved ? "saved" : enterprise(n) ? "enterprise" : open(n) ? "open" : "not saved",
                        bars: n.connected ? signalBars(n.signal) : 0,
                        hoverMeta: n.connected || enterprise(n) ? "" : n.saved || open(n) ? "connect" : "join…",
                        current: n.connected,
                        saved: n.saved,
                        secure: !open(n),
                        dim: !n.connected && !n.saved && enterprise(n),
                        pending: n.connecting,
                        error: n.connected || n.connecting ? "" : n.error
                    })).concat([{
                        key: "",
                        other: true,
                        glyph: "plus",
                        name: "Other network…",
                        meta: "",
                        hoverMeta: "hidden name"
                    }])
        };
    }

    onHasWifiListChanged: {
        if (!hasWifiList && openList === "wifi")
            closeList();
    }

    // Bluetooth (BluetoothInfo), or null. The tile is absent with no
    // adapter; its list is there while the adapter is on and not turning.
    readonly property var bluetooth: system.bluetooth ?? null
    readonly property bool hasBluetooth: bluetooth?.present ?? false
    readonly property bool hasBluetoothList: hasBluetooth && bluetooth.enabled && (bluetooth.pending ?? "") === ""

    // The paired devices, connected first, then by name.
    readonly property var bluetoothDevices: (bluetooth?.devices ?? []).slice().sort((a, b) => (b.connected - a.connected) || a.name.localeCompare(b.name))

    onHasBluetoothListChanged: {
        if (!hasBluetoothList && openList === "bluetooth")
            closeList();
    }

    // The Bluetooth tile: turning on or off, off, on with nothing connected,
    // or the first connected device with "+N" more and its battery.
    readonly property var bluetoothState: {
        const b = bluetooth;
        const pending = b?.pending ?? "";
        if (pending === "on")
            return { glyph: "bt", iconKind: "on", value: "Turning on…", valueColor: Theme.text2, detail: "" };
        if (pending === "off")
            return { glyph: "bt-off", iconKind: "off", value: "Turning off…", valueColor: Theme.text2, detail: "" };
        if (!b?.enabled)
            return { glyph: "bt-off", iconKind: "off", value: "Off", valueColor: Theme.text3, detail: bluetoothDevices.length + " paired" };
        const connected = bluetoothDevices.filter(d => d.connected);
        if (connected.length === 0)
            return { glyph: "bt", iconKind: "on", value: "On", valueColor: Theme.text2, detail: "no devices connected" };
        const first = connected[0];
        const more = connected.length - 1;
        return {
            glyph: "bt",
            iconKind: "on",
            value: first.name,
            connected: true,
            detail: [more === 0 ? "" : "+" + more + (more === 1 ? " device" : " devices"), first.battery >= 0 ? first.battery + "%" : ""].filter(x => x).join(" · ")
        };
    }

    // The paired devices to connect or disconnect. A device turning by
    // itself (reconnecting on its own) is pending too. Then "Pair a new
    // device…", while strata can pair (#438).
    readonly property var bluetoothList: ({
            title: "Bluetooth · " + bluetoothDevices.length + " paired",
            rows: bluetoothDevices.map(d => {
                const pending = d.pending || (d.state === "connecting" ? "connect" : d.state === "disconnecting" ? "disconnect" : "");
                return {
                    key: d.address,
                    glyph: deviceGlyph(d.icon),
                    name: d.name,
                    meta: pending === "connect" ? "connecting…" : pending === "disconnect" ? "disconnecting…" : d.connected ? [d.battery >= 0 ? d.battery + "%" : "", "connected"].filter(x => x).join(" · ") : "paired",
                    hoverMeta: d.connected ? "disconnect" : "connect",
                    current: d.connected,
                    pending: pending !== "",
                    error: d.error ?? ""
                };
            }).concat(canPair ? [{
                        key: "pair",
                        glyph: "bt",
                        name: "Pair a new device…",
                        meta: "",
                        hoverMeta: "in the palette",
                        current: false,
                        pending: false,
                        error: ""
                    }] : [])
        })

    // A device's glyph from its freedesktop icon name ("audio-headset").
    function deviceGlyph(icon) {
        switch (icon) {
        case "audio-headset":
        case "audio-headphones":
            return "headphones";
        case "input-mouse":
            return "mouse";
        default:
            return "bt";
        }
    }

    // Keep awake: strata-core holds an idle inhibitor while it is on (and
    // the session unlocked), for a while or until turned off. The round
    // button turns it on until turned off, or off; the list picks a while.
    readonly property bool hasAwake: awake !== null
    readonly property bool awakeOn: awake?.on ?? false
    readonly property var awakeDurations: [30, 60, 120, 240]

    onHasAwakeChanged: {
        if (!hasAwake && openList === "awake")
            closeList();
    }

    // Turns keep awake on, for `minutes` (0: until turned off), or off.
    function setAwake(on, minutes) {
        const params = { on: on };
        if (on && minutes > 0)
            params.minutes = minutes;
        daemon?.call("awake.set", params);
    }

    // Seconds as "3 min", "2 h", "45 s".
    function idleSpan(seconds) {
        if (seconds < 60)
            return seconds + " s";
        if (seconds % 3600 === 0)
            return seconds / 3600 + " h";
        return Math.round(seconds / 60) + " min";
    }

    // Minutes as "1 h 42 min", "2 h", "5 min".
    function minutesSpan(minutes) {
        const h = Math.floor(minutes / 60), m = minutes % 60;
        return h === 0 ? m + " min" : m === 0 ? h + " h" : h + " h " + m + " min";
    }

    // What idling does next, while keep awake is off: the awake part's
    // `idle`, which strata-core reads from strata-idled (what is actually
    // counting), null while strata-idled is not on the bus.
    readonly property string idleNext: {
        const i = awake?.idle ?? null;
        if (i === null)
            return "idle is not running";
        if (i.suspendWaiting === true)
            return "suspend waiting";
        if (i.lockAfter > 0)
            return "locks after " + idleSpan(i.lockAfter) + " idle";
        if (i.screenOffAfter > 0)
            return "screens off after " + idleSpan(i.screenOffAfter) + " idle";
        if (i.suspendAfter > 0)
            return "suspends after " + idleSpan(i.suspendAfter) + " idle";
        return "nothing happens on idle";
    }
    readonly property bool idleRunning: (awake?.idle ?? null) !== null

    // Time left on a timed keep awake: "1 h 42 min left".
    function awakeLeft(until) {
        const ms = until - now.getTime();
        if (ms < 60000)
            return "less than a minute left";
        return minutesSpan(Math.ceil(ms / 60000)) + " left";
    }

    // Timers and alarms (#436): strata-core keeps and rings them. The tile
    // is there only while one runs, with the soonest one's countdown; its
    // list cancels one.
    readonly property bool hasTimers: (timers ?? []).length > 0
    function clockText(ms) {
        return Qt.formatTime(new Date(ms), Theme.clockFormat);
    }
    readonly property var timersState: Timers.tile(timers, now.getTime(), clockText)
    readonly property var timersList: ({
            title: "Timers · " + (timers ?? []).length + " running",
            rows: Timers.listRows(timers, now.getTime(), clockText)
        })

    // Apps holding the machine up through the portal (#290), and windows
    // holding idle off (#433): the awake part's holders that hold now (a
    // portal idle-only one lets go while locked) and stop the lock or
    // suspend. One that only holds off logging out
    // keeps nothing awake; the palette names it when you log out.
    // (The same rule as shell/palette/ending.js's awakeHolders.)
    readonly property var awakeHolders: (awake?.holders ?? []).filter(h => h.held && (h.what ?? []).some(k => k === "idle" || k === "sleep"))

    // "Files: copying 3 files", or the app alone.
    function holderText(h) {
        return h.reason ? h.app + ": " + h.reason : h.app;
    }

    // What a holder stops, in the words the list uses. A window's
    // inhibitor holds the screen on while it is shown; it is the window's to
    // let go (hide or close it).
    function holderStops(h) {
        if (h.source === "window")
            return "screen on";
        const words = { idle: "lock", sleep: "suspend", shutdown: "log out" };
        return (h.what ?? []).map(k => words[k] ?? k).join(", ");
    }

    // How long ago, from a unix ms: "12 min", "2 h".
    function holderFor(since) {
        return minutesSpan(Math.max(1, Math.floor((now.getTime() - since) / 60000)));
    }

    readonly property var awakeState: {
        const a = awake;
        if (!a)
            return { iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no strata-core" };
        const holders = awakeHolders;
        if (!a.on && holders.length > 0) {
            // Kept up, but not by the switch: outlined, the button off.
            return {
                iconKind: "off",
                value: "Held",
                held: true,
                detail: holders.length === 1 ? "by " + holderText(holders[0]) : "by " + holders.length + " apps · " + holders.map(h => h.app).join(", ")
            };
        }
        if (!a.on)
            return {
                iconKind: "off",
                value: "Off",
                valueColor: Theme.text3,
                detail: a.error ? "logind refused: " + a.error : idleNext,
                // Nothing locks or suspends on idle: worth the error colour.
                detailColor: a.error || !idleRunning ? Theme.error : Theme.text3
            };
        if (a.error)
            return { iconKind: "on", value: "Awake", connected: true, detail: "logind refused: " + a.error };
        const until = typeof a.until === "number" ? a.until : null;
        const more = holders.length === 0 ? "" : " · +" + holders.length + (holders.length === 1 ? " app" : " apps");
        return {
            iconKind: "on",
            value: "Awake",
            connected: true,
            detail: (until === null ? "until turned off" : awakeLeft(until) + " · until " + Qt.formatTime(new Date(until), Theme.clockFormat)) + more
        };
    }

    // A while to keep awake for (the one running checked), until turned
    // off, and, while on, off.
    readonly property var awakeList: {
        const a = awake ?? {};
        const on = a.on ?? false;
        const timed = typeof a.until === "number";
        const rows = awakeDurations.map(m => {
            const current = on && timed && a.minutes === m;
            return {
                key: "m" + m,
                minutes: m,
                glyph: current ? "check" : "clock",
                name: m < 60 ? "For " + m + " minutes" : m === 60 ? "For 1 hour" : "For " + m / 60 + " hours",
                meta: current ? awakeLeft(a.until) : "until " + Qt.formatTime(new Date(now.getTime() + m * 60000), Theme.clockFormat),
                current: current
            };
        });
        rows.push({
            key: "forever",
            minutes: 0,
            glyph: on && !timed ? "check" : "cup",
            name: "Until turned off",
            meta: "",
            current: on && !timed
        });
        if (on)
            rows.push({ key: "off", glyph: "moon", name: "Turn off", meta: "idle again" });
        // Who else keeps it up, and what each stops. Only says so: an app's
        // inhibitor is the app's to let go.
        const holders = awakeHolders;
        if (holders.length > 0) {
            if (rows.length % 2 === 1)
                rows.push({ key: "held-pad", spacer: true });
            rows.push({ key: "held-heading", heading: true, name: "Held by" });
            rows.push({ key: "held-spacer", spacer: true });
            for (const h of holders) {
                const what = h.what ?? [];
                rows.push({
                    key: "holder-" + h.id,
                    glyph: h.source === "window" ? "window" : what.includes("shutdown") ? "lock" : what.includes("sleep") ? "moon" : "sun",
                    name: holderText(h),
                    meta: holderStops(h) + " · " + holderFor(h.since),
                    inert: true
                });
            }
        }
        const by = holders.length === 0 ? "" : " · held by " + (holders.length === 1 ? holders[0].app : holders.length + " apps");
        return { title: "Keep awake · " + (on ? "on" : "off") + by, rows: rows };
    }

    // Power mode (#244): power-profiles-daemon's profile. The tile is there
    // with the daemon, and as "--" while strata-core is down (it cannot
    // tell); on a machine without the daemon it is absent. The round button
    // turns power saver on, and off again to the profile from before.
    readonly property var profiles: power?.profiles ?? null
    readonly property bool hasProfileTile: power === null || profiles !== null
    readonly property bool hasProfileList: profiles !== null && (profiles.available ?? []).length > 0

    onHasProfileListChanged: {
        if (!hasProfileList && openList === "profile")
            closeList();
    }

    function profileName(p) {
        switch (p) {
        case "power-saver":
            return "Power saver";
        case "balanced":
            return "Balanced";
        case "performance":
            return "Performance";
        default:
            return p;
        }
    }

    function profileGlyph(p) {
        return p === "power-saver" ? "leaf" : p === "performance" ? "bolt" : "gauge";
    }

    // Why performance is held back, as power-profiles-daemon says it.
    function degradedText(reason) {
        switch (reason) {
        case "lap-detected":
            return "lap detected";
        case "high-operating-temperature":
            return "running hot";
        default:
            return reason.replace(/-/g, " ");
        }
    }

    // An app's id as a name: "com.valvesoftware.Steam" as "Steam".
    function appName(id) {
        const last = (id ?? "").split(".").pop();
        return last === "" ? "an app" : last.charAt(0).toUpperCase() + last.slice(1);
    }

    function setProfile(p) {
        daemon?.call("power.setProfile", { profile: p });
    }

    // Where the round button goes: power saver, or back from it.
    readonly property string profileToggleTarget: {
        const p = profiles;
        if (!p)
            return "";
        const available = p.available ?? [];
        if (p.active !== "power-saver")
            return available.includes("power-saver") ? "power-saver" : "";
        const back = p.previous ?? "";
        return back !== "" && back !== "power-saver" && available.includes(back) ? back : available.includes("balanced") ? "balanced" : "";
    }

    readonly property var profileState: {
        const p = profiles;
        if (power === null)
            return { glyph: "gauge", iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no strata-core" };
        // No daemon: the tile is absent.
        if (!p)
            return { glyph: "gauge", iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "" };
        const active = p.active ?? "";
        const holds = p.holds ?? [];
        let detail;
        let detailColor = Theme.text3;
        if (active === "performance" && (p.degraded ?? "") !== "") {
            detail = "degraded · " + degradedText(p.degraded);
            detailColor = Theme.warn;
        } else if (holds.length > 0) {
            detail = "held by " + appName(holds[0].application) + (holds.length > 1 ? " +" + (holds.length - 1) : "");
        } else if (active === "power-saver" && (p.auto ?? "") !== "") {
            // Switched for the battery (#412): the profile it goes back to.
            detail = "battery low · was " + profileName(p.auto).toLowerCase();
        } else if (active === "power-saver" && (p.previous ?? "") !== "") {
            detail = "was " + profileName(p.previous).toLowerCase();
        } else {
            detail = (p.available ?? []).filter(x => x !== active).map(x => profileName(x).toLowerCase()).join(" · ");
        }
        return {
            glyph: profileGlyph(active),
            iconKind: active === "balanced" ? "label" : "on",
            value: profileName(active),
            connected: active !== "balanced",
            detail: detail,
            detailColor: detailColor
        };
    }

    // Fastest first, the one in use checked.
    readonly property var profileList: {
        const p = profiles ?? {};
        const order = ["performance", "balanced", "power-saver"];
        const offered = p.available ?? [];
        const available = order.filter(x => offered.includes(x)).concat(offered.filter(x => !order.includes(x)));
        const about = {
            "performance": "faster, louder fans",
            "balanced": "",
            "power-saver": "longer on battery"
        };
        return {
            title: "Power mode · " + profileName(p.active ?? "").toLowerCase(),
            rows: available.map(x => ({
                        key: x,
                        glyph: x === p.active ? "check" : profileGlyph(x),
                        name: profileName(x),
                        meta: x === p.active ? "current" : about[x] ?? "",
                        hoverMeta: x === p.active ? "" : "switch",
                        current: x === p.active
                    }))
        };
    }

    // Night light (#252): hyprsunset's tint. The round button turns it on
    // or off, against the schedule until its next change; the detail says
    // what happens next. No list: there is nothing to choose.
    readonly property var nightState: {
        const n = nightLight;
        if (!n)
            return { iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no strata-core" };
        if (!n.available)
            return { iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "hyprsunset is not running" };
        let detail = NightLight.next(n, now.getTime(), Theme);
        if (detail === "" && n.schedule && !n.scheduled)
            detail = "no location for the schedule";
        else if (detail === "" && n.on)
            detail = n.temperature + " K";
        return {
            iconKind: n.on ? "on" : "off",
            value: n.on ? "On" : "Off",
            valueColor: n.on ? Theme.foreground : Theme.text3,
            connected: n.on,
            detail: detail
        };
    }

    function setNightLight(on) {
        daemon?.call("nightLight.set", { on: on });
    }

    // Location (#431): the one switch over every app's location, GeoClue's
    // agent. Flatpaks are still asked on the Access card while it is on.
    readonly property var locationState: {
        const l = location;
        if (!l)
            return { iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no strata-core" };
        if (!l.available)
            return { iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: l.error || "GeoClue is not running" };
        if (!l.enabled)
            return { iconKind: "off", value: "Off", valueColor: Theme.text3, detail: "apps get no location" };
        return {
            iconKind: "on",
            value: "On",
            valueColor: Theme.foreground,
            connected: l.inUse,
            detail: l.inUse ? "in use" : "apps may ask"
        };
    }

    function setLocation(enabled) {
        daemon?.call("location.set", { enabled: enabled });
    }

    // The keyboard layout (#439): its name, and the round button switches
    // to the next one.
    readonly property var keyboardState: {
        const k = keyboard;
        const layouts = k?.layouts ?? [];
        const l = layouts[k?.active ?? -1];
        if (!l)
            return { value: "--", detail: "" };
        return {
            value: Display.activeLayout(k),
            detail: l.code + " · " + ((k.active ?? 0) + 1) + " of " + layouts.length
        };
    }

    function nextLayout() {
        daemon?.call("keyboard.setLayout", {});
    }

    // Charge limit (#244): UPower's charge threshold, for a battery that
    // has one. The round button charges to 100% once (until the next
    // unplug), or cancels that; with the limit off, it turns it on.
    readonly property var charge: power?.charge ?? null
    readonly property bool hasChargeTile: charge !== null

    onHasChargeTileChanged: {
        if (!hasChargeTile && openList === "charge")
            closeList();
    }

    function setCharge(mode) {
        daemon?.call("power.setChargeLimit", { mode: mode });
    }

    readonly property string chargeMode: !charge ? "" : charge.once ? "once" : charge.enabled ? "on" : "off"

    readonly property var chargeState: {
        const c = charge;
        if (!c)
            return { glyph: "battery", iconKind: "disabled", value: "--", detail: "" };
        if (c.once)
            return { glyph: "battery-full", iconKind: "on", value: "To 100% once", connected: true, detail: "limit back on unplug" };
        if (!c.enabled)
            return { glyph: "battery", iconKind: "off", value: "Off", valueColor: Theme.text3, detail: "charges to 100%" };
        const b = battery;
        let detail = "";
        if (b && b.present)
            detail = !b.pluggedIn ? "on battery · " + b.percent + "%" : b.percent > c.end + 2 ? "not charging · " + b.percent + "%" : b.percent >= c.end - 2 ? "held at " + c.end + "%" : "charging to " + c.end + "%";
        return { glyph: "battery-limit", iconKind: "on", value: c.end + "%", connected: true, detail: detail };
    }

    readonly property var chargeList: {
        const c = charge ?? { end: 80 };
        const mode = chargeMode;
        const rows = [
            { key: "on", glyph: "battery-limit", name: "Limit to " + c.end + "%", meta: "easier on the battery" },
            { key: "once", glyph: "battery-full", name: "Charge to 100% once", meta: "until unplugged" },
            { key: "off", glyph: "battery", name: "No limit", meta: "always 100%" }
        ];
        return {
            title: "Charge limit · " + (mode === "on" ? c.end + "%" : mode === "once" ? "100% once" : "off"),
            rows: rows.map(r => Object.assign(r, {
                    glyph: r.key === mode ? "check" : r.glyph,
                    current: r.key === mode
                }))
        };
    }

    // VPN (#255): NetworkManager's saved VPN and WireGuard connections,
    // through strata-core. The tile is there with one saved, and as "--"
    // while strata-core or NetworkManager is down; with none saved it is
    // absent. The round button takes down every connection that is up or on
    // its way, or else brings up the one used last.
    readonly property var vpnConnections: vpn?.connections ?? []
    readonly property bool hasVpnTile: vpn === null || !vpn.networkManager || vpnConnections.length > 0
    readonly property bool hasVpnList: vpn !== null && vpn.networkManager === true && vpnConnections.length > 0

    onHasVpnListChanged: {
        if (!hasVpnList && openList === "vpn")
            closeList();
    }

    function vpnUp(c) {
        return c.state === "activated" || c.state === "activating";
    }

    function vpnConnecting(c) {
        return c.pending === "up" || c.state === "activating";
    }

    function vpnDisconnecting(c) {
        return c.pending === "down" || c.state === "deactivating";
    }

    // Up first, then the one used last, then by name.
    readonly property var vpnSorted: vpnConnections.slice().sort((a, b) => (vpnUp(b) - vpnUp(a)) || (b.lastUsed - a.lastUsed) || a.name.localeCompare(b.name))

    // What the round button does now.
    function vpnSwitch() {
        if (!hasVpnList || vpnSorted.some(c => c.pending !== ""))
            return;
        const up = vpnSorted.filter(c => vpnUp(c));
        if (up.length > 0) {
            for (const c of up)
                daemon?.call("vpn.down", { uuid: c.uuid });
        } else {
            daemon?.call("vpn.up", { uuid: vpnSorted[0].uuid });
        }
    }

    readonly property var vpnState: {
        if (vpn === null)
            return { glyph: "shield-off", iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no strata-core" };
        if (!vpn.networkManager)
            return { glyph: "shield-off", iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no NetworkManager" };
        const all = vpnSorted;
        const up = all.filter(c => c.state === "activated" && c.pending === "");
        if (up.length > 0) {
            const more = up.length - 1;
            return { glyph: "shield", iconKind: "on", value: up[0].name, connected: true, detail: more === 0 ? up[0].kind : "+" + more + " more" };
        }
        const connecting = all.find(c => vpnConnecting(c));
        if (connecting)
            return { glyph: "shield", iconKind: "on", value: "Connecting…", valueColor: Theme.text2, detail: connecting.name };
        const leaving = all.find(c => vpnDisconnecting(c));
        if (leaving)
            return { glyph: "shield-off", iconKind: "off", value: "Disconnecting…", valueColor: Theme.text2, detail: leaving.name };
        const failed = all.find(c => (c.error ?? "") !== "");
        if (failed)
            return { glyph: "shield-off", iconKind: "off", value: "Off", valueColor: Theme.text3, detail: failed.name + ": " + failed.error, detailColor: Theme.error };
        const first = all[0];
        return { glyph: "shield-off", iconKind: "off", value: "Off", valueColor: Theme.text3, detail: !first ? "" : all.length === 1 ? first.name : first.name + " · " + all.length + " saved" };
    }

    // Each saved connection: a click on one up (checked) or coming up takes
    // it down; on any other, brings it up.
    readonly property var vpnList: ({
            title: "VPN · " + vpnConnections.length + " saved",
            rows: vpnSorted.map(c => {
                const on = c.state === "activated";
                const connecting = vpnConnecting(c);
                const leaving = vpnDisconnecting(c);
                return {
                    key: c.uuid,
                    glyph: on && !leaving ? "check" : "shield-off",
                    name: c.name,
                    meta: connecting ? "connecting…" : leaving ? "disconnecting…" : on ? c.kind + " · connected" : c.kind,
                    hoverMeta: connecting ? "cancel" : on ? "disconnect" : "connect",
                    current: on && !leaving,
                    activating: connecting,
                    pending: c.pending !== "" || leaving,
                    error: on || connecting || leaving ? "" : c.error ?? ""
                };
            })
        })

    // The network tile, from the most to the least connected state. A
    // switch of the radio in flight shows until NetworkManager reports it.
    readonly property var network: {
        const s = system;
        const pending = s.hasWifi ? (s.wifiPending ?? "") : "";
        if (!s.hasNetworkManager)
            return { eyebrow: "Network", glyph: "wifi", iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no NetworkManager" };
        if (s.wifiConnected && pending === "")
            return { eyebrow: "Wi-Fi", glyph: "wifi", iconKind: "on", value: s.wifiName, connected: true, bars: signalBars(s.wifiSignal), detail: s.wifiBand };
        if (s.wiredConnected) {
            const wifiOn = pending !== "" ? pending === "on" : s.wifiEnabled;
            const extra = pending !== "" ? "turning Wi-Fi " + pending + "…" : s.hasWifi && !wifiOn ? "Wi-Fi off" : linkSpeed(s.wiredSpeed);
            return {
                eyebrow: "Network",
                glyph: !s.hasWifi ? "wired" : wifiOn ? "wifi" : "wifi-off",
                iconKind: !s.hasWifi ? "label" : wifiOn ? "on" : "off",
                value: "Wired",
                connected: true,
                detail: [s.wiredInterface, extra].filter(x => x).join(" · ")
            };
        }
        if (pending !== "")
            return { eyebrow: "Wi-Fi", glyph: pending === "on" ? "wifi" : "wifi-off", iconKind: pending, value: pending === "on" ? "Turning on…" : "Turning off…", valueColor: Theme.text2, detail: "" };
        if (s.hasWifi && s.wifiEnabled) {
            const n = s.wifiNearby;
            return { eyebrow: "Wi-Fi", glyph: "wifi", iconKind: "on", value: "Not connected", valueColor: Theme.text2, detail: n === 0 ? "no networks nearby" : n === 1 ? "1 network nearby" : n + " networks nearby" };
        }
        if (s.hasWifi)
            return { eyebrow: "Wi-Fi", glyph: "wifi-off", iconKind: "off", value: "Off", valueColor: Theme.text3, detail: "click the icon to turn on" };
        return { eyebrow: "Network", glyph: "wired", iconKind: "label", value: "Offline", valueColor: Theme.text2, detail: "" };
    }

    // Usage limits (#241): the 5-hour and weekly windows, as the last hosted
    // turn reported them. A window turns amber at the API's warning or
    // WARN_AT used, and red while it refuses requests.
    readonly property real limitWarnAt: 0.8
    readonly property var limitWindows: (limits?.windows ?? []).filter(w => w.type !== "overage")
    readonly property var limitMeterWindows: ["five_hour", "seven_day"].map(t => limitWindows.find(w => w.type === t)).filter(w => !!w)
    readonly property bool hasLimits: limitMeterWindows.length > 0

    function limitColor(w) {
        if (w.status === "rejected")
            return Theme.error;
        if (w.status === "allowed_warning" || (w.utilization ?? 0) >= limitWarnAt)
            return Theme.warn;
        return null;
    }

    // When a window resets, short: "48m" within the hour, "14:30" within
    // the day (and always while it refuses requests), else "Mon".
    function resetShort(w) {
        if (typeof w.resetsAt !== "number" || w.stale)
            return w.stale ? "reset" : "";
        const ms = w.resetsAt - now.getTime();
        const at = new Date(w.resetsAt);
        if (ms < 60 * 60000 && w.status !== "rejected")
            return Math.max(1, Math.ceil(ms / 60000)) + "m";
        if (ms < 24 * 60 * 60000)
            return Qt.formatTime(at, Theme.clockFormat);
        return Qt.formatDate(at, Theme.weekdayFormat);
    }

    // When a window resets, in full: "14:30", "Mon 09:00".
    function resetLong(w) {
        if (typeof w.resetsAt !== "number")
            return "";
        const at = new Date(w.resetsAt);
        const sameDay = at.toDateString() === now.toDateString();
        return (sameDay ? "" : Qt.formatDate(at, Theme.weekdayFormat) + " ") + Qt.formatTime(at, Theme.clockFormat);
    }

    function windowName(type) {
        return ({
                five_hour: "5-hour window",
                seven_day: "Weekly window",
                seven_day_opus: "Weekly · Opus",
                seven_day_sonnet: "Weekly · Sonnet"
            })[type] ?? type;
    }

    readonly property var spendMeters: limitMeterWindows.map(w => ({
                label: w.type === "five_hour" ? "5h" : "wk",
                level: w.status === "rejected" ? 1 : (w.utilization ?? 0),
                text: resetShort(w),
                color: limitColor(w)
            }))

    // "4m ago", for how old the limit figures are.
    function ago(ms) {
        const m = Math.floor(Math.max(0, now.getTime() - ms) / 60000);
        if (m < 1)
            return "just now";
        if (m < 60)
            return m + "m ago";
        const h = Math.floor(m / 60);
        return h < 24 ? h + "h ago" : Math.floor(h / 24) + "d ago";
    }

    // The spend tile's list: the limit windows in full, then what each
    // project spent this week (the shares the tile shows without limits).
    readonly property bool hasSpendList: hasLimits || (spend?.projects ?? []).length > 0
    readonly property var spendList: {
        const rows = limitWindows.map(w => {
            const parts = [];
            if (w.status === "rejected")
                parts.push("limit reached");
            else if (typeof w.utilization === "number")
                parts.push(Math.round(w.utilization * 100) + "%");
            if (w.stale)
                parts.push("reset");
            else if (resetLong(w) !== "")
                parts.push("resets " + resetLong(w));
            return {
                key: "limit:" + w.type,
                glyph: "clock",
                name: windowName(w.type),
                meta: parts.join(" · "),
                metaColor: limitColor(w),
                inert: true
            };
        });
        // The projects start on a line of their own (ListPanel is two to a
        // line), so a limit never reads as a project's header.
        if (rows.length % 2 === 1 && (spend?.projects ?? []).length > 0)
            rows.push({ key: "gap", spacer: true });
        for (const share of (spend?.projects ?? []))
            rows.push({
                key: "project:" + share.project,
                swatch: projectColour(share.project),
                name: share.projectName ?? "outside projects",
                meta: "$" + share.costUsd.toFixed(2),
                inert: true
            });
        const seen = Math.max(0, ...limitWindows.map(w => w.seenAt ?? 0));
        const title = ["Spend since Monday", spend ? "$" + spend.costUsd.toFixed(2) + " est." : "", seen > 0 ? "limits as of " + ago(seen) : ""];
        return { title: title.filter(x => x).join(" · "), rows: rows };
    }

    onHasSpendListChanged: {
        if (!hasSpendList && openList === "spend")
            closeList();
    }

    // The spend bar: the most expensive shares (spend outside every project
    // in subtle), as many as there are project hues.
    readonly property var spendShares: (spend?.projects ?? []).slice(0, 5).map(share => ({
                weight: share.costUsd,
                color: projectColour(share.project)
            }))

    // 0..1 signal strength as 1 to 4 bars.
    function signalBars(signal) {
        return Math.max(1, Math.min(4, Math.round(signal * 4)));
    }

    // A link speed in Mb/s, as NetworkManager reports it.
    function linkSpeed(mbps) {
        if (!(mbps > 0))
            return "";
        return mbps >= 1000 ? +(mbps / 1000).toFixed(1) + " Gb/s" : mbps + " Mb/s";
    }

    function projectColour(id) {
        const p = typeof id === "number" ? (projects ?? []).find(q => q.id === id) : null;
        return p && typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
    }

    spacing: Theme.spaceS

    // The sliders, in `shownSliders` order, sharing the row.
    Item {
        id: sliders

        visible: block.shownSliders.length > 0
        width: block.width
        height: Theme.sliderHeight

        SliderTile {
            id: volume

            readonly property bool available: block.system.hasVolume
            readonly property var slot: block.sliderSlot("volume")

            visible: slot !== null
            x: slot?.x ?? 0
            width: slot?.width ?? 0
            glyph: block.system.muted ? "mute" : "volume"
            iconKind: !available ? "disabled" : block.system.muted ? "off" : "neutral"
            eyebrow: "Volume"
            detail: !block.system.pipewireReady ? "no PipeWire" : block.system.hasSink ? block.system.sinkName : "no output"
            level: available ? block.system.volumePercent / 100 : -1
            muted: available && block.system.muted
            host: block.host
            chevron: block.hasOutputList
            open: block.openList === "output"
            // A new level unmutes, so dragging a muted tile brings the
            // sound back. strata-core plays the volume keys' sound once,
            // shortly after the last move (#477), if that sound is on.
            onMoved: level => {
                block.system.setVolume(level);
                if (block.system.muted)
                    block.system.setMuted(false);
                block.daemon?.call("sound.volumeChanged", {});
            }
            onIconClicked: block.system.setMuted(!block.system.muted)
            onChevronClicked: block.toggleList("output")
        }

        // strata's own sounds (#425): a pw-play stream volume, so under the
        // output's. Each move goes to strata-core, which plays one preview
        // shortly after the last (the keys' are heard at each press,
        // #477); a new level unmutes there.
        SliderTile {
            id: sounds

            readonly property bool available: block.sound !== null
            readonly property bool soundsMuted: available && block.sound.muted === true
            readonly property var slot: block.sliderSlot("sounds")

            objectName: "soundsSlider"
            visible: slot !== null
            x: slot?.x ?? 0
            width: slot?.width ?? 0
            glyph: soundsMuted ? "bell-off" : "bell"
            iconKind: !available ? "disabled" : soundsMuted ? "off" : "neutral"
            eyebrow: "Sounds"
            // Nothing is heard with the output muted, whatever this says.
            detail: !available ? "no strata-core" : block.system.muted ? "volume muted" : "alerts"
            level: available ? block.sound.level : -1
            muted: soundsMuted
            host: block.host
            onMoved: level => block.daemon?.call("sound.level", {
                    level: level
                })
            onIconClicked: block.daemon?.call("sound.level", {
                toggleMute: true
            })
        }

        // The default input, as volume is for the output. The mic-mute key
        // toggles the same source, so either shows the other's change.
        SliderTile {
            id: mic

            readonly property bool available: block.system.hasMic
            readonly property var slot: block.sliderSlot("mic")

            visible: slot !== null
            x: slot?.x ?? 0
            width: slot?.width ?? 0
            glyph: block.system.micMuted ? "mic-off" : "mic"
            iconKind: !available ? "disabled" : block.system.micMuted ? "off" : user !== "" ? "live" : "neutral"
            eyebrow: "Mic"
            user: Capture.micApps(block.capture)
            detail: !block.system.pipewireReady ? "no PipeWire" : !block.system.hasSource ? "no default input" : block.system.micNoLevelControl ? block.system.sourceName + " · no level control" : block.system.sourceName
            level: available ? block.system.micPercent / 100 : -1
            muted: available && block.system.micMuted
            host: block.host
            chevron: block.hasInputList
            open: block.openList === "input"
            onMoved: level => {
                block.system.setMicLevel(level);
                if (block.system.micMuted)
                    block.system.setMicMuted(false);
            }
            onIconClicked: block.system.setMicMuted(!block.system.micMuted)
            onChevronClicked: block.toggleList("input")
        }

        // Absent with no backlight (an external monitor only): volume and
        // the mic share the row.
        SliderTile {
            id: brightness

            readonly property var slot: block.sliderSlot("brightness")

            visible: slot !== null
            x: slot?.x ?? 0
            width: slot?.width ?? 0
            glyph: "sun"
            eyebrow: "Brightness"
            detail: block.system.backlightLabel
            host: block.host
            // The panel never goes fully black from here.
            minimum: 0.01
            level: block.system.brightnessPercent >= 0 ? block.system.brightnessPercent / 100 : -1
            onMoved: level => block.system.setBrightness(level)
        }

        // External sliders (#367).
        Repeater {
            model: block.shownSliders.filter(n => block.isExternal(n))

            SliderTile {
                required property string modelData
                readonly property var t: block.externalByName[modelData] ?? null
                readonly property var slot: block.sliderSlot(modelData)
                readonly property bool live: block.externalLive(t)

                objectName: "externalSlider"
                visible: slot !== null && t !== null
                x: slot?.x ?? 0
                width: slot?.width ?? 0
                opacity: t?.gone ? 0.55 : 1
                glyph: t?.glyph ?? ""
                glyphPath: t?.glyphPath ?? ""
                iconImage: block.themedIcon(t?.icon ?? "")
                iconKind: live ? "label" : "disabled"
                eyebrow: t?.label ?? ""
                detail: t?.gone ? block.appLabel(t.app) + " closed" : t?.detail ?? ""
                level: live ? t.level : -1
                step: t?.step ?? 0.05
                host: block.host
                onMoved: level => block.externalAction(t, "level", level)
            }
        }
    }

    // The toggle tiles, in `shownTiles` order, in `tileRows`.
    Item {
        id: toggles

        visible: block.tileRows.length > 0
        width: block.width
        height: block.tileRows.length * Theme.tileHeight + Math.max(0, block.tileRows.length - 1) * block.spacing

        Tile {
            id: networkTile

            readonly property var slot: block.tileSlot("network")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: block.network.glyph
            iconKind: block.network.iconKind
            eyebrow: block.network.eyebrow
            value: block.network.value
            valueColor: block.network.valueColor ?? Theme.foreground
            detail: block.network.detail
            bars: block.network.bars ?? 0
            connected: block.network.connected ?? false
            host: block.host
            // The round button switches the radio (a Wi-Fi device's, even
            // on a wired network); the rest of the tile opens the list.
            clickable: block.hasWifiList
            chevron: block.hasWifiList
            open: block.openList === "wifi"
            onClicked: block.toggleList("wifi")
            onIconClicked: block.system.setWifiEnabled(!block.system.wifiEnabled)
        }

        // Absent with no adapter: the network and spend share the row. The
        // round button turns the adapter on and off; the tile opens the
        // paired devices while it is on.
        Tile {
            id: bluetoothTile

            readonly property var slot: block.tileSlot("bluetooth")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: block.bluetoothState.glyph
            iconKind: block.bluetoothState.iconKind
            eyebrow: "Bluetooth"
            value: block.bluetoothState.value
            valueColor: block.bluetoothState.valueColor ?? Theme.foreground
            detail: block.bluetoothState.detail
            connected: block.bluetoothState.connected ?? false
            chevron: block.hasBluetoothList
            clickable: block.hasBluetoothList
            open: block.openList === "bluetooth"
            host: block.host
            onClicked: block.toggleList("bluetooth")
            onIconClicked: {
                if ((block.bluetooth.pending ?? "") === "")
                    block.bluetooth.setEnabled(!block.bluetooth.enabled);
            }
        }

        // Keep awake. Always there; "--" with strata-core down.
        Tile {
            id: awakeTile

            readonly property var slot: block.tileSlot("keep-awake")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: "cup"
            iconKind: block.awakeState.iconKind
            eyebrow: "Keep awake"
            value: block.awakeState.value
            valueColor: block.awakeState.valueColor ?? Theme.foreground
            detail: block.awakeState.detail
            detailColor: block.awakeState.detailColor ?? Theme.text3
            connected: block.awakeState.connected ?? false
            held: block.awakeState.held ?? false
            chevron: block.hasAwake
            clickable: block.hasAwake
            open: block.openList === "awake"
            host: block.host
            onClicked: block.toggleList("awake")
            onIconClicked: block.setAwake(!block.awakeOn, 0)
        }

        // Running timers and alarms (#436): only while one runs. Its button
        // opens the list too: a click there cancels one.
        Tile {
            id: timersTile

            readonly property var slot: block.tileSlot("timers")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: "clock"
            iconKind: "on"
            eyebrow: block.timersState?.eyebrow ?? "Timer"
            value: block.timersState?.value ?? ""
            detail: block.timersState?.detail ?? ""
            connected: true
            chevron: true
            clickable: true
            open: block.openList === "timers"
            host: block.host
            onClicked: block.toggleList("timers")
            onIconClicked: block.toggleList("timers")
        }

        // What agents spent since Monday (the `spend` part): estimated from
        // API list prices, which on a subscription is a measure of usage,
        // not a bill; "est." says so. With usage limits known (the `limits`
        // part), the 5-hour and weekly windows take the tile's body and the
        // dollars move beside the eyebrow; the shares move to the list.
        Tile {
            id: spendTile

            readonly property var slot: block.tileSlot("spend")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: "coin"
            eyebrow: block.hasLimits ? "Spend" : "Spend · week"
            value: block.spend ? "$" + block.spend.costUsd.toFixed(2) : "--"
            valueColor: block.spend ? Theme.foreground : Theme.text3
            unit: block.spend ? "est." : ""
            detail: block.spend ? "" : "no spend yet"
            shares: block.spendShares
            meters: block.spendMeters
            aside: block.hasLimits ? "$" + (block.spend ? Math.round(block.spend.costUsd) : 0) : ""
            asideUnit: block.hasLimits ? "est." : ""
            chevron: block.hasSpendList
            clickable: block.hasSpendList
            open: block.openList === "spend"
            host: block.host
            onClicked: block.toggleList("spend")
        }

        // Power mode and the charge limit (#244), each with its daemon (or
        // battery).
        Tile {
            id: profileTile

            readonly property var slot: block.tileSlot("power-mode")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: block.profileState.glyph
            iconKind: block.profileState.iconKind
            eyebrow: "Power mode"
            value: block.profileState.value
            valueColor: block.profileState.valueColor ?? Theme.foreground
            detail: block.profileState.detail
            detailColor: block.profileState.detailColor ?? Theme.text3
            connected: block.profileState.connected ?? false
            chevron: block.hasProfileList
            clickable: block.hasProfileList
            open: block.openList === "profile"
            host: block.host
            onClicked: block.toggleList("profile")
            onIconClicked: {
                if (block.profileToggleTarget !== "")
                    block.setProfile(block.profileToggleTarget);
            }
        }

        Tile {
            id: chargeTile

            readonly property var slot: block.tileSlot("charge-limit")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: block.chargeState.glyph
            iconKind: block.chargeState.iconKind
            eyebrow: "Charge limit"
            value: block.chargeState.value
            valueColor: block.chargeState.valueColor ?? Theme.foreground
            detail: block.chargeState.detail
            connected: block.chargeState.connected ?? false
            chevron: block.hasChargeTile
            clickable: block.hasChargeTile
            open: block.openList === "charge"
            host: block.host
            onClicked: block.toggleList("charge")
            onIconClicked: block.setCharge(block.chargeMode === "on" ? "once" : "on")
        }

        // VPN (#255): opt-in (not in the default tiles).
        Tile {
            id: vpnTile

            readonly property var slot: block.tileSlot("vpn")

            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: block.vpnState.glyph
            iconKind: block.vpnState.iconKind
            eyebrow: "VPN"
            value: block.vpnState.value
            valueColor: block.vpnState.valueColor ?? Theme.foreground
            detail: block.vpnState.detail
            detailColor: block.vpnState.detailColor ?? Theme.text3
            connected: block.vpnState.connected ?? false
            chevron: block.hasVpnList
            clickable: block.hasVpnList
            open: block.openList === "vpn"
            host: block.host
            onClicked: block.toggleList("vpn")
            onIconClicked: block.vpnSwitch()
        }

        Tile {
            id: nightTile

            readonly property var slot: block.tileSlot("night-light")

            objectName: "nightTile"
            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: "sunset"
            iconKind: block.nightState.iconKind
            eyebrow: "Night light"
            value: block.nightState.value
            valueColor: block.nightState.valueColor ?? Theme.foreground
            detail: block.nightState.detail
            connected: block.nightState.connected ?? false
            host: block.host
            onIconClicked: {
                if (block.nightLight?.available)
                    block.setNightLight(!block.nightLight.on);
            }
        }

        Tile {
            id: locationTile

            readonly property var slot: block.tileSlot("location")

            objectName: "locationTile"
            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: "pin"
            iconKind: block.locationState.iconKind
            eyebrow: "Location"
            value: block.locationState.value
            valueColor: block.locationState.valueColor ?? Theme.foreground
            detail: block.locationState.detail
            connected: block.locationState.connected ?? false
            host: block.host
            onIconClicked: {
                if (block.location?.available)
                    block.setLocation(!block.location.enabled);
            }
        }

        Tile {
            id: keyboardTile

            readonly property var slot: block.tileSlot("keyboard")

            objectName: "keyboardTile"
            visible: slot !== null
            x: slot?.x ?? 0
            y: slot?.y ?? 0
            width: slot?.width ?? 0
            glyph: "keyboard"
            iconKind: "on"
            eyebrow: "Keyboard"
            value: block.keyboardState.value
            detail: block.keyboardState.detail
            host: block.host
            onIconClicked: block.nextLayout()
        }

        // External tiles (#367): a toggle's round button sends `toggle`
        // and waits for the app; a tile with rows opens them as a list; a
        // button is one press target; a text tile only shows.
        Repeater {
            model: block.shownTiles.filter(n => block.isExternal(n))

            Tile {
                required property string modelData
                readonly property var t: block.externalByName[modelData] ?? null
                readonly property var slot: block.tileSlot(modelData)
                readonly property bool live: block.externalLive(t)
                readonly property string listName: "ext:" + (t?.key ?? "")

                objectName: "externalTile"
                visible: slot !== null && t !== null
                x: slot?.x ?? 0
                y: slot?.y ?? 0
                width: slot?.width ?? 0
                opacity: t?.gone ? 0.55 : 1
                glyph: t?.glyph ?? ""
                glyphPath: t?.glyphPath ?? ""
                iconImage: block.themedIcon(t?.icon ?? "")
                iconKind: block.externalIconKind(t)
                eyebrow: t?.label ?? ""
                value: t?.gone ? "--" : t?.value ?? ""
                valueColor: live ? Theme.foreground : Theme.text3
                detail: t?.gone ? block.appLabel(t.app) + " closed" : t?.detail ?? ""
                connected: live && t.kind === "toggle" && t.on
                // A gone tile's progress would be stale.
                progress: t?.gone ? -1 : t?.progress ?? -1
                progressMuted: !live
                busy: !(t?.gone ?? true) && (t?.busy ?? false)
                animate: block.shown
                chevron: block.externalHasList(t)
                clickable: live && (t.kind === "button" || block.externalHasList(t))
                open: block.openList === listName
                host: block.host
                onClicked: {
                    if (t.kind === "button")
                        block.externalAction(t, "press");
                    else
                        block.toggleList(listName);
                }
                onIconClicked: {
                    if (live && t.kind === "toggle" && !t.waiting)
                        block.externalAction(t, "toggle");
                }
            }
        }
    }

    // External tiles waiting for the user's answer (#367), two at a time:
    // the rest wait their turn.
    Column {
        id: requestRows

        readonly property var rows: (block.external?.requests ?? []).slice(0, 2)

        visible: rows.length > 0
        width: block.width
        spacing: Theme.spaceXs

        Repeater {
            model: requestRows.rows

            TileRequest {
                required property var modelData

                objectName: "tileRequest"
                width: requestRows.width
                request: modelData
                appName: block.appLabel(modelData.app)
                iconImage: block.themedIcon(modelData.icon ?? "")
                host: block.host
                onAnswered: allow => block.daemon?.call("tiles.approve", {
                        key: modelData.key,
                        allow: allow
                    })
            }
        }
    }

    // Screen shares and cameras in use (#288), one line each: the app, and
    // what is shared (a project with its colour) or which camera. Only
    // there while something is; information only, as strata cannot stop
    // another app's capture. Its own screen recording (#434) has Stop
    // (recording.stop).
    Column {
        id: shareRows

        readonly property var rows: Capture.rows(block.capture, block.projects)

        visible: rows.length > 0
        width: block.width
        spacing: Theme.spaceXs

        Repeater {
            model: shareRows.rows

            Rectangle {
                id: shareRow

                required property var modelData

                objectName: "shareRow"
                width: shareRows.width
                implicitHeight: Math.max(shareLine.implicitHeight, stopButton.visible ? stopButton.implicitHeight : 0) + 2 * Theme.spaceS
                radius: Theme.radiusCard
                color: Qt.alpha(Theme.surfaceHigh, 0.6)

                Rectangle {
                    id: stopButton

                    objectName: "stopRecording"
                    visible: shareRow.modelData.recording === true
                    anchors {
                        right: parent.right
                        rightMargin: Theme.spaceM
                        verticalCenter: parent.verticalCenter
                    }
                    implicitWidth: stopLabel.implicitWidth + 2 * Theme.spaceM
                    implicitHeight: stopLabel.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusRow
                    color: stopArea.pressed || stopArea.containsMouse ? Qt.alpha(Theme.error, 0.25) : "transparent"
                    border.width: Theme.hairline
                    border.color: Theme.error

                    Text {
                        id: stopLabel

                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: "Stop"
                        font: Theme.label
                        color: Theme.error
                    }

                    MouseArea {
                        id: stopArea

                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: block.daemon?.call("recording.stop", {})
                    }
                }

                Row {
                    id: shareLine

                    anchors {
                        left: parent.left
                        right: stopButton.visible ? stopButton.left : parent.right
                        leftMargin: Theme.spaceM
                        rightMargin: Theme.spaceM
                        verticalCenter: parent.verticalCenter
                    }
                    spacing: Theme.spaceS

                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: Theme.dotSize
                        radius: Theme.radiusPill
                        color: Theme.error
                    }
                    Text {
                        anchors.baseline: appText.baseline
                        width: 4 * Theme.spaceL
                        textFormat: Text.PlainText
                        text: shareRow.modelData.kind
                        font: Theme.eyebrow
                        color: Theme.text3
                    }
                    Text {
                        id: appText

                        width: Math.min(implicitWidth, shareLine.width / 2)
                        textFormat: Text.PlainText
                        text: shareRow.modelData.app
                        font: Theme.body
                        color: Theme.foreground
                        elide: Text.ElideRight
                    }
                    Rectangle {
                        visible: shareRow.modelData.project !== null
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: Theme.dotSize
                        radius: Theme.radiusChip / 2
                        color: block.projectColour(shareRow.modelData.project?.id)
                    }
                    Text {
                        visible: shareRow.modelData.detail !== ""
                        anchors.baseline: appText.baseline
                        width: Math.max(0, Math.min(implicitWidth, shareLine.width - x))
                        textFormat: Text.PlainText
                        text: shareRow.modelData.detail
                        font: Theme.body
                        color: Theme.text2
                        elide: Text.ElideRight
                    }
                }
            }
        }
    }

    // The open list, below both rows.
    ListPanel {
        visible: block.openList !== ""
        width: block.width
        host: block.host
        title: block.list.title
        rows: block.list.rows
        onActivated: row => block.activate(block.openList, row)
    }

    // Last, so a list stays under the tile that opened it and the card
    // coming or going moves nothing above it.
    MediaCard {
        id: mediaCard

        width: block.width
        gap: block.spacing
        players: block.system.media?.players ?? []
        media: block.system.media ?? null
        host: block.host
        animate: block.shown
    }
}
