// The overlay's system tiles (shell/overlay/SystemTiles.qml); run by
// nix/tests/system-tiles.nix. `sys` stands in for SystemInfo and `host` for
// the overlay, and `daemon` for strata-core (keep awake), and `mediaStub`
// for MediaInfo (the now-playing card); nothing reads real hardware or
// services.
import QtQuick
import QtTest
import "../overlay/backlight.js" as Backlight
import "../overlay"
import "../overlay/MediaSelection.js" as Selection
import ".."

Rectangle {
    width: 1000
    height: 700
    color: Theme.background

    QtObject {
        id: sys

        property bool hasNetworkManager: true
        property bool hasWifi: true
        property bool wifiEnabled: true
        property bool wifiConnected: true
        property string wifiName: "Home-5G"
        property real wifiSignal: 0.7
        property int wifiNearby: 4
        property string wifiBand: "5 GHz"
        property string wifiPending: ""
        property bool wifiScanning: false
        property var nearbyNetworks: networks
        property bool wiredConnected: false
        property string wiredInterface: ""
        property int wiredSpeed: 0
        property bool hasSink: true
        property bool hasVolume: true
        property int volumePercent: 62
        property bool muted: false
        property string sinkName: "Speakers"
        property bool hasBacklight: true
        property string backlightName: "intel_backlight"
        property string backlightLabel: "Built-in display · eDP-1"
        property int brightnessPercent: 40
        property var sinks: twoSinks
        property bool pipewireReady: true
        property bool hasSource: true
        property bool hasMic: true
        property int micPercent: 70
        property bool micMuted: false
        property bool micNoLevelControl: false
        property string sourceName: "Digital Microphone"
        property var sources: twoSources
        property bool listingAudio: false
        property var bluetooth: bt
        property var media: mediaStub

        // What the tiles asked for, in order.
        property var calls: []

        function setVolume(level) {
            calls.push(["volume", level]);
            volumePercent = Math.round(level * 100);
        }
        function setBrightness(level) {
            calls.push(["brightness", level]);
            brightnessPercent = Math.round(level * 100);
        }
        function setMuted(m) {
            calls.push(["muted", m]);
            muted = m;
        }
        function setDefaultSink(id) {
            calls.push(["default", id]);
        }
        function setMicLevel(level) {
            calls.push(["mic", level]);
            micPercent = Math.round(level * 100);
        }
        function setMicMuted(m) {
            calls.push(["micMuted", m]);
            micMuted = m;
        }
        function setDefaultSource(id) {
            calls.push(["defaultSource", id]);
        }
        function setWifiEnabled(on) {
            calls.push(["wifi", on]);
        }
        function joinWifi(name) {
            calls.push(["join", name]);
        }
        function joinNew(name) {
            calls.push(["joinNew", name]);
        }
        function joinOther() {
            calls.push(["joinOther"]);
        }
    }

    // As SystemInfo lists them: in no order.
    readonly property var networks: [
        { name: "NETGEAR-71", signal: 0.5, saved: false, connected: false, secure: true, security: "psk", connecting: false, error: "" },
        { name: "Home-2.4", signal: 0.6, saved: true, connected: false, secure: true, security: "psk", connecting: false, error: "" },
        { name: "Library", signal: 0.9, saved: false, connected: false, secure: false, security: "open", connecting: false, error: "" },
        { name: "Home-5G", signal: 0.7, saved: true, connected: true, secure: true, security: "sae", connecting: false, error: "" },
        { name: "Café Lumen", signal: 0.8, saved: true, connected: false, secure: false, security: "open", connecting: false, error: "" }
    ]

    // BluetoothInfo, as the tiles see it.
    QtObject {
        id: bt

        property bool present: false
        property bool enabled: true
        property string pending: ""
        property var devices: []
        property var calls: []

        function setEnabled(on) {
            calls.push(["enabled", on]);
        }
        function toggleDevice(address) {
            calls.push(["toggle", address]);
        }
    }

    // Paired devices, in no order: two connected, one with its battery.
    readonly property var pairedDevices: [
        { address: "AA:01", name: "Kitchen speaker", icon: "audio-card", connected: false, state: "disconnected", battery: -1, pending: "", error: "" },
        { address: "AA:02", name: "WH-1000XM4", icon: "audio-headset", connected: true, state: "connected", battery: 80, pending: "", error: "" },
        { address: "AA:03", name: "Pixel Buds Pro", icon: "audio-headphones", connected: false, state: "disconnected", battery: -1, pending: "", error: "" },
        { address: "AA:04", name: "MX Master 3", icon: "input-mouse", connected: true, state: "connected", battery: -1, pending: "", error: "" }
    ]

    // Plain requests, with no BlueZ behind them.
    BluetoothRequests {
        id: requests

        powerTimeout: 300
        deviceTimeout: 300
    }

    readonly property var twoSinks: [
        { id: 41, name: "Speakers", kind: "built-in", bluetooth: false, isDefault: true },
        { id: 57, name: "WH-1000XM4", kind: "Bluetooth", bluetooth: true, isDefault: false }
    ]

    readonly property var twoSources: [
        { id: 44, name: "Digital Microphone", kind: "built-in", bluetooth: false, webcam: false, isDefault: true },
        { id: 58, name: "WH-1000XM4", kind: "Bluetooth", bluetooth: true, webcam: false, isDefault: false }
    ]

    // MediaInfo, as the now-playing card sees it: the players on the card,
    // in order, and what the card asked of them.
    QtObject {
        id: mediaStub

        property var players: []
        property var calls: []

        function previous(name) {
            calls.push(["previous", name]);
        }
        function next(name) {
            calls.push(["next", name]);
        }
        function toggle(name) {
            calls.push(["toggle", name]);
        }
        function raise(name) {
            calls.push(["raise", name]);
        }
        function dismiss(name) {
            calls.push(["dismiss", name]);
        }
    }

    // A player as MediaInfo lists it: Spotify playing, unless `fields` say
    // otherwise.
    function mediaPlayer(fields) {
        return Object.assign({
            name: "org.mpris.MediaPlayer2.spotify",
            identity: "Spotify",
            playing: true,
            stopped: false,
            title: "Midnight City",
            artist: "M83",
            album: "Hurry Up, We're Dreaming",
            artUrl: "",
            canPrevious: true,
            canNext: true,
            canToggle: true,
            canRaise: true
        }, fields);
    }

    readonly property var firefox: mediaPlayer({
        name: "org.mpris.MediaPlayer2.firefox.instance_1_84",
        identity: "Firefox",
        playing: false,
        title: "Lo-fi beats",
        artist: "Chillhop Music",
        album: "",
        canPrevious: false,
        canNext: false
    })

    // strata-core, as keep awake sees it: awake.set calls, recorded.
    QtObject {
        id: daemon

        property var calls: []

        function call(method, params) {
            calls.push([method, params]);
        }
    }

    // The overlay, as the tiles see it.
    QtObject {
        id: host

        property var calls: []

        function pin() {
            calls.push("pin");
        }
        function close() {
            calls.push("close");
        }
        function interact() {
            calls.push("interact");
        }
        function pointerPressed() {
            calls.push("pressed");
        }
        function pointerReleased() {
            calls.push("released");
        }
    }

    SystemTiles {
        id: block

        width: 800
        system: sys
        host: host
        daemon: daemon
        now: new Date(2026, 11, 20, 14, 27, 0)
        // One row of tiles here, for the now-playing card's tests: the
        // default list less location (#431), whose tile shows as "--"
        // without a part.
        tileNames: ["network", "bluetooth", "keep-awake", "timers", "spend", "power-mode", "charge-limit", "night-light"]
        power: ({ profiles: null, charge: null })
        projects: [
            { id: 1, name: "strata", color: 0 },
            { id: 2, name: "stewos", color: 1 }
        ]
    }

    SignalSpy {
        id: pairSpy

        target: block
        signalName: "pairWanted"
    }

    // A tile on its own, for what every tile does.
    Tile {
        id: bareTile

        x: 700
        y: 400
        width: 200
        glyph: "coin"
        eyebrow: "Bare"
        value: "1"
    }

    // A list on its own, with a row in every state.
    ListPanel {
        id: panel

        property var activations: []

        y: 400
        width: 600
        title: "Wi-Fi · 4 networks"
        rows: [
            { key: "a", glyph: "check", name: "Home-5G", meta: "connected", current: true },
            { key: "b", glyph: "wifi", name: "Home-2.4", meta: "saved", hoverMeta: "connect" },
            { key: "c", glyph: "wifi", name: "Café Lumen", meta: "connecting…", pending: true },
            { key: "d", glyph: "wifi", name: "NETGEAR-71", meta: "not saved", dim: true },
            { key: "e", glyph: "wifi", name: "Office", meta: "saved", error: "wrong password" },
            { key: "f", swatch: "#89b4fa", name: "strata", meta: "$30.00", metaColor: "#f9e2af", inert: true }
        ]
        onActivated: row => activations.push(row.key)
    }

    Item {
        id: canvasHost

        width: Theme.iconSize * 2
        height: Theme.iconSize * 2
        y: 640

        Glyph {
            id: glyph

            anchors.fill: parent
            name: "wifi"
            color: "#ffffff"
        }
    }

    function find(item, type, out) {
        for (const child of item.children) {
            if (child instanceof type)
                out.push(child);
            find(child, type, out);
        }
        return out;
    }

    // The visible text, in tree order.
    function texts(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child instanceof Text && child.text !== "")
                out.push(child.text);
            texts(child, out);
        }
        return out;
    }

    function sliders() {
        return find(block, SliderTile, []);
    }

    // In declaration order: volume, sounds, the mic, brightness, then
    // external ones.
    function soundsTile() {
        return sliders()[1];
    }

    function micTile() {
        return sliders()[2];
    }

    function brightnessTile() {
        return sliders()[3];
    }

    function tiles() {
        return find(block, Tile, []);
    }

    function network() {
        return tiles()[0];
    }

    function spendTile() {
        return tiles().find(t => t.glyph === "coin");
    }

    function bluetoothTile() {
        return tiles().find(t => t.eyebrow === "Bluetooth");
    }

    function awakeTile() {
        return tiles().find(t => t.eyebrow === "Keep awake");
    }

    // The `awake` part, on or off.
    // strata-idled's state, as strata-core folds it into the awake part.
    function idlePart(fields) {
        return Object.assign({ lockAfter: 180, screenOffAfter: 300, suspendAfter: 600, step: "", suspendWaiting: false, blocked: [] }, fields);
    }

    function awakePart(fields) {
        return Object.assign({ on: false, until: null, minutes: null, locked: false, inhibiting: false, error: null, idle: idlePart({}) }, fields);
    }

    TestCase {
        name: "SystemTiles"
        when: windowShown

        function init() {
            block.capture = [];
            sys.hasNetworkManager = true;
            sys.hasWifi = true;
            sys.wifiEnabled = true;
            sys.wifiConnected = true;
            sys.wifiPending = "";
            sys.wifiScanning = false;
            sys.nearbyNetworks = networks;
            sys.wiredConnected = false;
            sys.wiredInterface = "";
            sys.wiredSpeed = 0;
            sys.hasSink = true;
            sys.hasVolume = true;
            sys.muted = false;
            sys.hasBacklight = true;
            sys.brightnessPercent = 40;
            sys.volumePercent = 62;
            sys.sinks = twoSinks;
            sys.pipewireReady = true;
            sys.hasSource = true;
            sys.hasMic = true;
            sys.micPercent = 70;
            sys.micMuted = false;
            sys.micNoLevelControl = false;
            sys.sourceName = "Digital Microphone";
            sys.sources = twoSources;
            sys.calls = [];
            bt.present = false;
            bt.enabled = true;
            bt.pending = "";
            bt.devices = pairedDevices;
            bt.calls = [];
            block.canPair = false;
            pairSpy.clear();
            block.power = { profiles: null, charge: null };
            block.nightLight = null;
            block.nightLightOff = false;
            block.location = null;
            block.sound = null;
            block.battery = null;
            block.vpn = null;
            block.external = null;
            block.tileNames = ["network", "bluetooth", "keep-awake", "timers", "spend", "power-mode", "charge-limit"];
            block.sliderNames = ["volume", "mic", "brightness"];
            block.tileLimit = 8;
            host.calls = [];
            block.closeList();
            // The lists a test left open close on the next polish.
            tryCompare(block, "height", Theme.sliderHeight + Theme.spaceS + Theme.tileHeight);
            panel.activations = [];
            mouseMove(block, block.width / 2, block.height + 50);
            block.spend = null;
            block.limits = null;
            block.awake = null;
            block.timers = null;
            daemon.calls = [];
        }

        // Where on the volume tile the pointer sets `level`, at mid-height.
        function volumeX(v, level) {
            return v.trackStart + level * v.trackLength;
        }

        // PipeWire is not running: no nodes, no default, no level.
        function noPipewire() {
            sys.pipewireReady = false;
            sys.hasSink = false;
            sys.hasVolume = false;
            sys.sinks = [];
            sys.hasSource = false;
            sys.hasMic = false;
            sys.sources = [];
        }

        function chevronOf(v) {
            return find(v, ChevronButton, []).find(c => c.objectName === "chevron");
        }

        function knobOf(v) {
            return find(v, Rectangle, []).find(r => r.objectName === "knob");
        }

        // An adapter appears, and the row makes room for its tile on the
        // next polish.
        function showBluetooth() {
            bt.present = true;
            tryVerify(() => bluetoothTile().x > network().x + network().width && awakeTile().x > bluetoothTile().x + bluetoothTile().width && spendTile().x > awakeTile().x + awakeTile().width);
        }

        // The open list, once the column has laid it out below the rows.
        function openedList() {
            const list = find(block, ListPanel, [])[0];
            const closedHeight = Theme.sliderHeight + Theme.spaceS + Theme.tileHeight;
            tryVerify(() => list.visible && list.height > Theme.rowHeight && list.y > closedHeight && block.height === closedHeight + Theme.spaceS + list.height);
            return list;
        }

        function rowsOf(list) {
            return find(list, Text, []).filter(t => t.font.family === Theme.body.family && t.font.pixelSize === Theme.body.pixelSize).map(t => t.text);
        }

        function test_two_rows_beside_the_clock() {
            // The column lays out on the next polish.
            tryCompare(block, "height", Theme.sliderHeight + Theme.spaceS + Theme.tileHeight);
            const [volume, , mic, brightness] = sliders();
            compare(volume.width, (block.width - 2 * Theme.spaceS) / 3);
            compare(mic.width, volume.width);
            compare(brightness.width, volume.width);
            // Network, keep awake and spend share the toggle row.
            const third = (block.width - 2 * Theme.spaceS) / 3;
            compare(network().width, third);
            compare(awakeTile().width, third);
            compare(spendTile().width, third);
        }

        function test_wifi_connected_is_tinted_with_its_signal_and_band() {
            const t = network();
            compare(texts(t, []), ["Wi-Fi", "Home-5G", "5 GHz"]);
            verify(t.connected);
            compare(t.iconKind, "on");
            compare(t.glyph, "wifi");
            compare(t.bars, 3);
            verify(t.chevron);
            verify(t.clickable);
        }

        function test_wifi_on_but_not_connected() {
            sys.wifiConnected = false;
            const t = network();
            compare(texts(t, []), ["Wi-Fi", "Not connected", "4 networks nearby"]);
            verify(!t.connected);
            compare(t.iconKind, "on");
            compare(t.valueColor, Theme.text2);
            compare(t.bars, 0);
            sys.wifiNearby = 1;
            compare(texts(t, [])[2], "1 network nearby");
            sys.wifiNearby = 4;
        }

        function test_wifi_off_is_an_outlined_button() {
            sys.wifiConnected = false;
            sys.wifiEnabled = false;
            const t = network();
            compare(texts(t, []), ["Wi-Fi", "Off", "click the icon to turn on"]);
            compare(t.iconKind, "off");
            compare(t.glyph, "wifi-off");
            compare(t.valueColor, Theme.text3);
            verify(!t.connected);
            // Nothing to list.
            verify(!t.chevron);
            verify(!t.clickable);
        }

        function test_wired() {
            sys.wifiConnected = false;
            sys.wifiEnabled = false;
            sys.wiredConnected = true;
            sys.wiredInterface = "enp3s0";
            sys.wiredSpeed = 1000;
            const t = network();
            // The button still toggles Wi-Fi.
            compare(texts(t, []), ["Network", "Wired", "enp3s0 · Wi-Fi off"]);
            verify(t.connected);
            compare(t.iconKind, "off");
            verify(!t.clickable);
            mouseClick(find(t, TileIcon, [])[0]);
            compare(sys.calls, [["wifi", true]]);
            // Turning it on, then on: the Wi-Fi networks are a click away.
            sys.wifiPending = "on";
            compare(texts(t, []), ["Network", "Wired", "enp3s0 · turning Wi-Fi on…"]);
            compare(t.iconKind, "on");
            sys.wifiEnabled = true;
            sys.wifiPending = "";
            compare(texts(t, []), ["Network", "Wired", "enp3s0 · 1 Gb/s"]);
            verify(t.clickable);
            verify(t.chevron);
            // No Wi-Fi device: no button, no list, the link speed.
            sys.hasWifi = false;
            compare(texts(t, []), ["Network", "Wired", "enp3s0 · 1 Gb/s"]);
            compare(t.iconKind, "label");
            compare(t.glyph, "wired");
            verify(!t.clickable);
            verify(!t.chevron);
            sys.wiredSpeed = 100;
            compare(texts(t, [])[2], "enp3s0 · 100 Mb/s");
        }

        function test_no_network_manager_is_disabled() {
            sys.hasNetworkManager = false;
            const t = network();
            compare(texts(t, []), ["Network", "--", "no NetworkManager"]);
            compare(t.iconKind, "disabled");
            verify(!t.connected);
            verify(!t.clickable);
            verify(!t.chevron);
            mouseClick(t, t.width / 2, t.height / 2);
            mouseClick(find(t, TileIcon, [])[0]);
            compare(block.openList, "");
            compare(sys.calls, []);
        }

        function test_volume_fills_to_its_level() {
            const v = sliders()[0];
            compare(texts(v, []), ["Volume", " · Speakers", "62%"]);
            compare(v.iconKind, "neutral");
            compare(v.glyph, "volume");
            fuzzyCompare(v.fillWidth, v.width * 0.62, 0.01);
        }

        function test_muted_keeps_the_level_in_grey() {
            sys.muted = true;
            const v = sliders()[0];
            compare(texts(v, []), ["Volume", " · Speakers", "Muted", "62%"]);
            compare(v.iconKind, "off");
            compare(v.glyph, "mute");
            fuzzyCompare(v.fillWidth, v.width * 0.62, 0.01);
            verify(v.muted);
        }

        function test_no_pipewire_is_disabled_and_stays() {
            noPipewire();
            const v = sliders()[0];
            verify(v.visible);
            compare(texts(v, []), ["Volume", " · no PipeWire", "--"]);
            compare(v.iconKind, "disabled");
            compare(v.fillWidth, 0);
        }

        function test_brightness_is_a_label_and_absent_without_a_backlight() {
            const b = brightnessTile();
            compare(texts(b, []), ["Brightness", " · Built-in display · eDP-1", "40%"]);
            compare(b.iconKind, "label");
            sys.hasBacklight = false;
            verify(!b.visible);
            // Volume and the mic share the row; without an input too, volume
            // spans it alone.
            compare(sliders()[0].width, (block.width - Theme.spaceS) / 2);
            compare(micTile().width, sliders()[0].width);
            sys.hasSource = false;
            sys.sources = [];
            compare(sliders()[0].width, block.width);
            // The height still counts both rows.
            compare(block.height, Theme.sliderHeight + Theme.spaceS + Theme.tileHeight);
        }

        function test_no_spend_yet() {
            const t = spendTile();
            compare(texts(t, []), ["Spend · week", "--", "no spend yet"]);
            compare(t.valueColor, Theme.text3);
            compare(t.shownShares.length, 0);
        }

        function test_spend_with_its_projects_shares() {
            block.spend = {
                costUsd: 38.2,
                estimate: true,
                projects: [
                    { project: 1, projectName: "strata", costUsd: 23.3 },
                    { project: null, projectName: null, costUsd: 9.2 },
                    { project: 2, projectName: "stewos", costUsd: 5.7 },
                    { project: 3, projectName: "gone", costUsd: 0 }
                ]
            };
            const t = spendTile();
            compare(texts(t, []), ["Spend · week", "$38.20", "est."]);
            const shares = t.shownShares;
            compare(shares.length, 3);
            compare(shares[0].color, Theme.projectColor(0));
            compare(shares[1].color, Theme.subtle);
            compare(shares[2].color, Theme.projectColor(1));
            // Each as wide as its part of the whole.
            const bars = find(t, Rectangle, []).filter(r => r.parent && r.parent.visible && r.height === Theme.spaceXs && r.visible);
            compare(bars.length, 3);
            verify(bars[0].width > bars[1].width && bars[1].width > bars[2].width);
        }

        // The limits part, with the 5-hour window `fiveHour` and a weekly one.
        function limitsPart(fiveHour) {
            const now = block.now.getTime();
            return {
                windows: [Object.assign({ type: "five_hour", status: "allowed", utilization: 0.3, resetsAt: now + 48 * 60000, seenAt: now - 4 * 60000, stale: false }, fiveHour), { type: "seven_day", status: "allowed", utilization: 0.41, resetsAt: now + 3 * 24 * 3600000, seenAt: now - 4 * 60000, stale: false }],
                limited: null
            };
        }

        function test_usage_limits_take_the_spend_tile() {
            block.spend = { costUsd: 41.2, estimate: true, projects: [{ project: 1, projectName: "strata", costUsd: 30 }, { project: null, projectName: null, costUsd: 11.2 }] };
            block.limits = limitsPart({ status: "allowed_warning", utilization: 0.86 });
            const t = spendTile();
            const weekday = Qt.formatDate(new Date(block.now.getTime() + 3 * 24 * 3600000), Theme.weekdayFormat);
            compare(texts(t, []), ["Spend", "$41", "est.", "5h", "48m", "wk", weekday]);
            compare(t.meters.length, 2);
            compare(t.meters[0].level, 0.86);
            compare(t.meters[0].color, Theme.warn);
            compare(t.meters[1].color, null);
            // 80% used is amber too, whatever the status.
            block.limits = limitsPart({ utilization: 0.8 });
            compare(spendTile().meters[0].color, Theme.warn);
            // A limit in force: full, red, and its reset as a clock time.
            block.limits = limitsPart({ status: "rejected", utilization: 1, resetsAt: block.now.getTime() + 30 * 60000 });
            compare(spendTile().meters[0].color, Theme.error);
            compare(spendTile().meters[0].level, 1);
            compare(spendTile().meters[0].text, Qt.formatTime(new Date(block.now.getTime() + 30 * 60000), Theme.clockFormat));
            // Past its reset, a window reads so.
            block.limits = limitsPart({ stale: true, utilization: 0 });
            compare(spendTile().meters[0].text, "reset");

            // The tile opens the windows in full and the projects' shares.
            block.limits = limitsPart({ status: "allowed_warning", utilization: 0.86 });
            mouseClick(t, t.width / 2, t.height - Theme.spaceS);
            compare(block.openList, "spend");
            const rows = block.list.rows;
            compare(rows.map(r => r.name), ["5-hour window", "Weekly window", "strata", "outside projects"]);
            compare(rows[0].meta, "86% · resets " + Qt.formatTime(new Date(block.now.getTime() + 48 * 60000), Theme.clockFormat));
            compare(rows[0].metaColor, Theme.warn);
            compare(rows[2].meta, "$30.00");
            compare(rows[2].swatch, Theme.projectColor(0));
            verify(rows.every(r => r.inert));
            compare(block.list.title, "Spend since Monday · $41.20 est. · limits as of 4m ago");
            block.closeList();

            // One window: the projects still start a line of their own,
            // after an empty cell, so the window never sits beside one.
            block.limits = { windows: [limitsPart({}).windows[1]], limited: null };
            block.toggleList("spend");
            compare(block.list.rows.map(r => r.key), ["limit:seven_day", "gap", "project:1", "project:null"]);
            const listed = find(block, ListPanel, [])[0];
            const rowOf = name => find(listed, Text, []).find(x => x.text === name).parent;
            const y = name => rowOf(name).mapToItem(listed, 0, 0).y;
            // The grid lays out on the next polish.
            tryVerify(() => y("strata") > y("Weekly window"), 1000, "the first project is on the window's line");
            compare(y("outside projects"), y("strata"));
            compare(rowOf("strata").x, rowOf("Weekly window").x);
            const gap = find(listed, Rectangle, []).find(r => r.modelData && r.modelData.key === "gap");
            compare(gap.opacity, 0);
            verify(!gap.clickable);
            block.closeList();

            // No limits known: the tile as before.
            block.limits = null;
            compare(texts(spendTile(), []), ["Spend · week", "$41.20", "est."]);
            compare(spendTile().shownShares.length, 2);
        }

        function test_a_chevron_only_when_asked() {
            const chevrons = () => find(block, Glyph, []).filter(g => g.name === "chevron" && g.visible);
            // Volume's needs two outputs, the mic's two inputs, Wi-Fi's the
            // radio on.
            sys.sinks = [twoSinks[0]];
            sys.sources = [twoSources[0]];
            sys.wifiEnabled = false;
            compare(chevrons().length, 0);
            // Spend's needs something to list.
            block.spend = { costUsd: 1, estimate: true, projects: [{ project: 1, projectName: "strata", costUsd: 1 }] };
            compare(chevrons().length, 1);
            sys.sinks = twoSinks;
            compare(chevrons().length, 2);
            block.spend = null;
        }

        function test_drag_sets_the_volume_as_it_moves() {
            const v = sliders()[0];
            const y = v.height / 2;
            mousePress(v, volumeX(v, 0.3), y);
            compare(sys.calls, [["volume", 0.3]]);
            verify(v.dragging);
            mouseMove(v, volumeX(v, 0.84), y);
            compare(sys.calls, [["volume", 0.3], ["volume", 0.84]]);
            // Each move tells strata-core, which plays the volume sound
            // once after the last (#477).
            compare(daemon.calls, [["sound.volumeChanged", {}], ["sound.volumeChanged", {}]]);
            // The value follows in the accent, the knob on the track.
            compare(texts(v, [])[2], "84%");
            const value = find(v, Text, []).find(t => t.text === "84%");
            compare(value.color, Theme.accent);
            verify(knobOf(v).visible);
            fuzzyCompare(v.fillWidth, v.width * 0.84, 0.01);
            // Past the ends it stops at 0 and 100%.
            mouseMove(v, v.width + 40, y);
            mouseMove(v, -40, y);
            mouseRelease(v, -40, y);
            compare(sys.calls.slice(-2), [["volume", 1], ["volume", 0]]);
            verify(!v.dragging);
            // The shade is held through the drag.
            compare(host.calls[0], "pressed");
            compare(host.calls[host.calls.length - 1], "released");
        }

        function test_wheel_steps_five_percent() {
            const v = sliders()[0];
            mouseWheel(v, v.width / 2, v.height / 2, 0, 120);
            compare(sys.calls, [["volume", 0.67]]);
            mouseWheel(v, v.width / 2, v.height / 2, 0, -240);
            compare(sys.calls[1], ["volume", 0.57]);
            verify(host.calls.includes("interact"));
            // It stops at 100%, and at 100% asks for nothing more.
            sys.volumePercent = 98;
            mouseWheel(v, v.width / 2, v.height / 2, 0, 120);
            compare(sys.calls[2], ["volume", 1]);
            mouseWheel(v, v.width / 2, v.height / 2, 0, 120);
            compare(sys.calls.length, 3);
            // Boosted past 100% elsewhere: up leaves it, down comes to 100%.
            sys.volumePercent = 120;
            mouseWheel(v, v.width / 2, v.height / 2, 0, 120);
            compare(sys.calls.length, 3);
            mouseWheel(v, v.width / 2, v.height / 2, 0, -120);
            compare(sys.calls[3], ["volume", 1]);
        }

        function test_hover_shows_the_knob() {
            const v = sliders()[0];
            verify(!knobOf(v).visible);
            mouseMove(v, v.width / 2, v.height / 2);
            tryVerify(() => v.hovered);
            verify(knobOf(v).visible);
            // At the level, on the track.
            const k = knobOf(v);
            fuzzyCompare(k.x + k.width / 2, 0.62 * v.trackLength, 0.5);
            mouseMove(block, block.width / 2, block.height + 50);
            tryVerify(() => !v.hovered);
            verify(!knobOf(v).visible);
        }

        // strata's own sounds (#425): the `sound` part's level, its round
        // button and its drag go to strata-core as sound.level calls.
        function test_sounds_slider_follows_the_part_and_calls_core() {
            block.sliderNames = ["volume", "sounds", "mic", "brightness"];
            const s = soundsTile();
            verify(s.visible);
            // strata-core down: dimmed, as "--".
            compare(texts(s, []), ["Sounds", " · no strata-core", "--"]);
            compare(s.iconKind, "disabled");

            block.sound = { enabled: true, level: 0.8, muted: false };
            compare(texts(s, []), ["Sounds", " · alerts", "80%"]);
            compare(s.glyph, "bell");
            compare(s.width, (block.width - 3 * Theme.spaceS) / 4);
            fuzzyCompare(s.fillWidth, s.width * 0.8, 0.01);

            mouseClick(find(s, TileIcon, [])[0]);
            compare(daemon.calls, [["sound.level", { toggleMute: true }]]);
            daemon.calls = [];
            mousePress(s, s.trackStart + 0.5 * s.trackLength, s.height / 2);
            mouseRelease(s, s.trackStart + 0.5 * s.trackLength, s.height / 2);
            compare(daemon.calls, [["sound.level", { level: 0.5 }]]);

            block.sound = { enabled: true, level: 0.5, muted: true };
            compare(texts(s, []).slice(2), ["Muted", "50%"]);
            compare(s.glyph, "bell-off");
            compare(s.iconKind, "off");

            // Nothing heard with the output muted.
            block.sound = { enabled: true, level: 0.5, muted: false };
            sys.muted = true;
            compare(texts(s, [])[1], " · volume muted");

            // Sounds turned off: it drops out and the rest share the row.
            block.sound = { enabled: false, level: 0.5, muted: false };
            verify(!s.visible);
            compare(block.shownSliders, ["volume", "mic", "brightness"]);
        }

        function test_the_round_button_mutes_and_dragging_unmutes() {
            const v = sliders()[0];
            const icon = find(v, TileIcon, [])[0];
            mouseClick(icon);
            compare(sys.calls, [["muted", true]]);
            compare(v.iconKind, "off");
            compare(texts(v, []).slice(2), ["Muted", "62%"]);
            // The button is its own target: the level stays.
            compare(host.calls.slice(0, 2), ["pressed", "released"]);
            mouseClick(icon);
            compare(sys.calls[1], ["muted", false]);
            sys.muted = true;
            sys.calls = [];
            mousePress(v, volumeX(v, 0.5), v.height / 2);
            compare(sys.calls, [["volume", 0.5], ["muted", false]]);
            mouseRelease(v, volumeX(v, 0.5), v.height / 2);
            verify(!v.muted);
        }

        function test_no_pipewire_takes_no_input() {
            noPipewire();
            const v = sliders()[0];
            mouseClick(v, v.width / 2, v.height / 2);
            mouseWheel(v, v.width / 2, v.height / 2, 0, 120);
            mouseClick(find(v, TileIcon, [])[0]);
            compare(sys.calls, []);
            compare(host.calls, []);
            verify(!chevronOf(v).visible);
        }

        function test_an_untracked_output_reads_dashes_with_its_name() {
            // The first moments after show, before PipeWire's tracker binds.
            sys.hasVolume = false;
            const v = sliders()[0];
            compare(texts(v, []), ["Volume", " · Speakers", "--"]);
            compare(v.fillWidth, 0);
            verify(chevronOf(v).visible);
        }

        function test_a_default_left_out_of_the_list_still_offers_the_rest() {
            // The default is a node the list leaves out (a duplex or virtual
            // device): the one listed device is still there to switch to.
            sys.sinks = [{ id: 41, name: "Speakers", kind: "built-in", bluetooth: false, isDefault: false }];
            sys.sources = [{ id: 44, name: "Digital Microphone", kind: "built-in", bluetooth: false, webcam: false, isDefault: false }];
            verify(chevronOf(sliders()[0]).visible);
            verify(chevronOf(micTile()).visible);
        }

        function test_the_output_chevron_needs_two_outputs() {
            const v = sliders()[0];
            verify(chevronOf(v).visible);
            sys.sinks = [twoSinks[0]];
            verify(!chevronOf(v).visible);
            sys.sinks = [];
            verify(!chevronOf(v).visible);
        }

        function test_the_chevron_opens_the_output_list_and_pins() {
            const v = sliders()[0];
            const closedHeight = Theme.sliderHeight + Theme.spaceS + Theme.tileHeight;
            tryCompare(block, "height", closedHeight);
            mouseClick(chevronOf(v));
            compare(block.openList, "output");
            verify(v.open);
            verify(chevronOf(v).open);
            compare(host.calls, ["pressed", "released", "pin"]);
            // No level was set.
            compare(sys.calls, []);
            const list = find(block, ListPanel, [])[0];
            verify(list.visible);
            tryVerify(() => list.height > Theme.rowHeight && block.height === closedHeight + Theme.spaceS + list.height);
            compare(rowsOf(list), ["Speakers", "WH-1000XM4"]);
            compare(list.rows[0].glyph, "check");
            verify(list.rows[0].current);
            compare(list.rows[0].meta, "built-in · default");
            compare(list.rows[1].glyph, "headphones");
            compare(list.rows[1].meta, "Bluetooth");
            compare(list.title, "Output · 2 devices");
            // A row makes its output the default.
            const row = find(list, Text, []).find(t => t.text === "WH-1000XM4").parent;
            mouseClick(row);
            compare(sys.calls, [["default", 57]]);
            // A second click on the chevron collapses the list; nothing
            // unpins.
            host.calls = [];
            mouseClick(chevronOf(v));
            compare(block.openList, "");
            verify(!list.visible);
            tryCompare(block, "height", closedHeight);
            verify(!host.calls.includes("pin"));
        }

        function test_the_chevron_hits_wider_than_it_draws() {
            const v = sliders()[0];
            const c = chevronOf(v);
            // The tile's top right corner, outside the drawn chevron.
            const p = c.mapFromItem(v, v.width - 2, 2);
            verify(p.x > c.width || p.y < 0);
            mouseClick(v, v.width - 2, 2);
            compare(block.openList, "output");
            compare(sys.calls, []);
        }

        function test_outputs_coming_and_going_update_the_list() {
            block.toggleList("output");
            const list = find(block, ListPanel, [])[0];
            sys.sinks = twoSinks.concat([{ id: 60, name: "DELL U2723QE", kind: "HDMI", bluetooth: false, isDefault: false }]);
            compare(rowsOf(list), ["Speakers", "WH-1000XM4", "DELL U2723QE"]);
            compare(list.title, "Output · 3 devices");
            // Down to one output: no chevron, and the list closes.
            sys.sinks = [twoSinks[0]];
            compare(block.openList, "");
            verify(!list.visible);
        }

        function test_one_list_at_a_time() {
            block.toggleList("output");
            block.toggleList("wifi");
            compare(block.openList, "wifi");
            verify(!sliders()[0].open);
            compare(host.calls, ["pin", "pin"]);
            block.toggleList("wifi");
            compare(block.openList, "");
        }

        function test_the_mic_fills_to_its_level() {
            const m = micTile();
            verify(m.visible);
            compare(texts(m, []), ["Mic", " · Digital Microphone", "70%"]);
            compare(m.iconKind, "neutral");
            compare(m.glyph, "mic");
            fuzzyCompare(m.fillWidth, m.width * 0.7, 0.01);
        }

        function test_the_mic_muted_keeps_the_level_in_grey() {
            // As the mic-mute key leaves it.
            sys.micMuted = true;
            const m = micTile();
            compare(texts(m, []), ["Mic", " · Digital Microphone", "Muted", "70%"]);
            compare(m.iconKind, "off");
            compare(m.glyph, "mic-off");
            verify(m.muted);
            // Volume is not muted with it.
            verify(!sliders()[0].muted);
        }

        function test_the_mic_names_the_apps_reading_it() {
            block.capture = [{ kind: "mic", app: "Discord", class: "discord", project: null, device: "Digital Microphone", muted: false, target: null }];
            const m = micTile();
            compare(texts(m, []), ["Mic", " · Digital Microphone", " · Discord", "70%"]);
            compare(m.iconKind, "live");
            // Muted, the button says so first; the app is still named.
            sys.micMuted = true;
            compare(m.iconKind, "off");
            compare(texts(m, []), ["Mic", " · Digital Microphone", " · Discord", "Muted", "70%"]);
        }

        function shareRows() {
            return find(block, Rectangle, []).filter(r => r.objectName === "shareRow" && r.visible);
        }

        function test_share_rows_list_shares_and_cameras_only_while_in_use() {
            compare(shareRows().length, 0);
            block.capture = [
                { kind: "mic", app: "Discord", class: "discord", project: null, device: null, muted: false, target: null },
                { kind: "camera", app: "Discord", class: "discord", project: null, device: "Laptop Webcam Module", muted: false, target: null },
                { kind: "screen", app: "Firefox", class: "firefox", project: null, device: null, muted: false, target: { project: 1 } }
            ];
            const rows = shareRows();
            compare(rows.length, 2);
            compare(texts(rows[0], []), ["Screen", "Firefox", "strata"]);
            compare(texts(rows[1], []), ["Camera", "Discord", "Laptop Webcam Module"]);
            block.capture = [];
            compare(shareRows().length, 0);
        }

        // strata's own recording (#434) can be stopped from its row.
        function test_the_recordings_row_has_stop() {
            block.capture = [
                { kind: "screen", app: "strata", class: null, project: null, device: null, muted: false, target: { region: "DP-1" }, recording: 1000 },
                { kind: "screen", app: "Firefox", class: "firefox", project: null, device: null, muted: false, target: null, recording: null }
            ];
            const rows = shareRows();
            compare(rows.length, 2);
            compare(texts(rows[0], []), ["Stop", "Recording", "strata", "a region of DP-1"]);
            // Another app's share has none: strata cannot stop it.
            compare(texts(rows[1], []), ["Screen", "Firefox"]);
            daemon.calls = [];
            const stop = find(rows[0], Rectangle, []).filter(r => r.objectName === "stopRecording")[0];
            verify(stop.width > 0 && stop.height > 0);
            // The rows sit below the test window's edge: click it directly.
            find(stop, MouseArea, [])[0].clicked(null);
            compare(daemon.calls, [["recording.stop", {}]]);
            block.capture = [];
        }

        function test_no_input_device_drops_the_mic() {
            sys.hasSource = false;
            sys.hasMic = false;
            sys.sources = [];
            verify(!micTile().visible);
            const volume = sliders()[0];
            const brightness = brightnessTile();
            compare(volume.width, (block.width - Theme.spaceS) / 2);
            compare(brightness.width, volume.width);
        }

        function test_no_pipewire_the_mic_stays_and_takes_no_input() {
            sys.pipewireReady = false;
            sys.hasSource = false;
            sys.hasMic = false;
            sys.sources = [];
            const m = micTile();
            verify(m.visible);
            compare(texts(m, []), ["Mic", " · no PipeWire", "--"]);
            compare(m.iconKind, "disabled");
            compare(m.fillWidth, 0);
            mouseClick(m, m.width / 2, m.height / 2);
            mouseWheel(m, m.width / 2, m.height / 2, 0, 120);
            mouseClick(find(m, TileIcon, [])[0]);
            compare(sys.calls, []);
            verify(!chevronOf(m).visible);
        }

        function test_an_untracked_mic_reads_dashes_with_its_name() {
            // The first moments after show, before PipeWire's tracker binds.
            sys.hasMic = false;
            const m = micTile();
            verify(m.visible);
            compare(texts(m, []), ["Mic", " · Digital Microphone", "--"]);
            compare(m.fillWidth, 0);
            // The inputs are listed without tracking, so the list is there.
            verify(chevronOf(m).visible);
        }

        function test_a_virtual_default_input_says_it_has_no_level_control() {
            sys.hasMic = false;
            sys.micNoLevelControl = true;
            sys.sourceName = "EasyEffects Source";
            const m = micTile();
            verify(m.visible);
            compare(texts(m, []), ["Mic", " · EasyEffects Source · no level control", "--"]);
            compare(m.iconKind, "disabled");
            compare(m.fillWidth, 0);
            mouseClick(m, m.width / 2, m.height / 2);
            mouseWheel(m, m.width / 2, m.height / 2, 0, 120);
            mouseClick(find(m, TileIcon, [])[0]);
            compare(sys.calls, []);
            // The other inputs are still there to switch to.
            verify(chevronOf(m).visible);
        }

        function test_inputs_with_no_default_keep_the_mic_to_choose_one() {
            // The remembered default was unplugged; a USB mic is there.
            sys.hasSource = false;
            sys.hasMic = false;
            sys.sourceName = "";
            const usb = { id: 70, name: "Scarlett 2i2", kind: "USB", bluetooth: false, webcam: false, isDefault: false };
            sys.sources = [usb];
            const m = micTile();
            verify(m.visible);
            compare(texts(m, []), ["Mic", " · no default input", "--"]);
            verify(chevronOf(m).visible);
            // The new detail lays out before the click.
            waitForRendering(m);
            mouseClick(chevronOf(m));
            compare(block.openList, "input");
            const list = openedList();
            compare(rowsOf(list), ["Scarlett 2i2"]);
            compare(list.rows[0].glyph, "mic");
            mouseClick(find(list, Text, []).find(t => t.text === "Scarlett 2i2").parent);
            compare(sys.calls, [["defaultSource", 70]]);
        }

        function test_audio_devices_are_tracked_only_while_their_list_is_open() {
            verify(!sys.listingAudio);
            block.toggleList("input");
            verify(sys.listingAudio);
            block.toggleList("output");
            verify(sys.listingAudio);
            block.toggleList("wifi");
            verify(!sys.listingAudio);
            block.closeList();
            verify(!sys.listingAudio);
        }

        function test_the_mic_button_mutes_and_dragging_unmutes() {
            const m = micTile();
            mouseClick(find(m, TileIcon, [])[0]);
            compare(sys.calls, [["micMuted", true]]);
            compare(m.glyph, "mic-off");
            sys.calls = [];
            mousePress(m, volumeX(m, 0.4), m.height / 2);
            compare(sys.calls, [["mic", 0.4], ["micMuted", false]]);
            mouseRelease(m, volumeX(m, 0.4), m.height / 2);
            mouseWheel(m, m.width / 2, m.height / 2, 0, 120);
            compare(sys.calls.slice(-1), [["mic", 0.45]]);
            verify(!sys.calls.some(c => c[0] === "volume" || c[0] === "muted"));
        }

        function test_the_input_chevron_opens_the_input_list() {
            const m = micTile();
            sys.sources = twoSources.concat([{ id: 63, name: "C920 HD Pro Webcam", kind: "USB", bluetooth: false, webcam: true, isDefault: false }]);
            mouseClick(chevronOf(m));
            compare(block.openList, "input");
            verify(m.open);
            verify(!sliders()[0].open);
            compare(host.calls, ["pressed", "released", "pin"]);
            const list = openedList();
            compare(list.title, "Input · 3 devices");
            compare(rowsOf(list), ["Digital Microphone", "WH-1000XM4", "C920 HD Pro Webcam"]);
            compare(list.rows.map(r => r.glyph), ["check", "headphones", "webcam"]);
            compare(list.rows[0].meta, "built-in · default");
            compare(list.rows[1].meta, "Bluetooth");
            compare(list.rows[2].meta, "USB");
            const row = find(list, Text, []).find(t => t.text === "WH-1000XM4").parent;
            mouseClick(row);
            compare(sys.calls, [["defaultSource", 58]]);
            // Down to one input: no chevron, and the list closes.
            sys.sources = [twoSources[0]];
            verify(!chevronOf(m).visible);
            compare(block.openList, "");
        }

        function test_output_and_input_lists_swap() {
            block.toggleList("output");
            block.toggleList("input");
            compare(block.openList, "input");
            verify(!sliders()[0].open);
            verify(micTile().open);
            const list = find(block, ListPanel, [])[0];
            compare(list.title, "Input · 2 devices");
        }

        function test_brightness_drags_and_scrolls_with_a_floor() {
            const b = brightnessTile();
            compare(b.minimum, 0.01);
            mousePress(b, b.width / 2, b.height / 2);
            mouseMove(b, -40, b.height / 2);
            mouseRelease(b, -40, b.height / 2);
            compare(sys.calls.slice(-1), [["brightness", 0.01]]);
            mouseWheel(b, b.width / 2, b.height / 2, 0, 120);
            compare(sys.calls.slice(-1), [["brightness", 0.06]]);
            mouseWheel(b, b.width / 2, b.height / 2, 0, -120);
            mouseWheel(b, b.width / 2, b.height / 2, 0, -120);
            compare(sys.calls.slice(-1), [["brightness", 0.01]]);
        }

        function test_a_touchpad_scrolls_in_small_deltas() {
            const v = sliders()[0];
            // 62% now; 24 units (one percent) are due per step.
            for (let i = 0; i < 5; i++)
                mouseWheel(v, v.width / 2, v.height / 2, 0, 8);
            // Five of 8 is 40: one percent so far, 16 carried.
            compare(sys.calls, [["volume", 0.63]]);
            for (let i = 0; i < 3; i++)
                mouseWheel(v, v.width / 2, v.height / 2, 0, 8);
            compare(sys.calls, [["volume", 0.63], ["volume", 0.64]]);
            // Turning round drops what was carried.
            mouseWheel(v, v.width / 2, v.height / 2, 0, -8);
            compare(sys.calls.length, 2);
            for (let i = 0; i < 2; i++)
                mouseWheel(v, v.width / 2, v.height / 2, 0, -8);
            compare(sys.calls.slice(-1), [["volume", 0.63]]);
        }

        function test_a_minimum_level() {
            const b = brightnessTile();
            b.minimum = 0.01;
            compare(b.levelAt(0), 0.01);
            compare(b.levelAt(b.width), 1);
            compare(b.wheelLevel(0.04, -120), 0.01);
            compare(b.wheelLevel(0.04, 120), 0.09);
            b.minimum = 0;
            compare(b.levelAt(0), 0);
            b.minimum = 0.01;
        }

        function test_a_clickable_tile_and_its_button() {
            const t = bareTile;
            let clicks = 0;
            let iconClicks = 0;
            const onClick = () => clicks++;
            const onIcon = () => iconClicks++;
            t.clicked.connect(onClick);
            t.iconClicked.connect(onIcon);
            // Not clickable: nothing.
            mouseClick(t, t.width / 2, t.height / 2);
            compare(clicks, 0);
            t.clickable = true;
            mouseClick(t, t.width / 2, t.height / 2);
            compare(clicks, 1);
            // A label takes no click, nor does it pass one to the tile.
            const icon = find(t, TileIcon, [])[0];
            mouseClick(icon);
            compare(iconClicks, 0);
            t.iconKind = "on";
            mouseClick(icon);
            compare(iconClicks, 1);
            compare(clicks, 2);
            // A disabled button takes no click.
            t.iconKind = "disabled";
            mouseClick(icon);
            compare(iconClicks, 1);
            t.iconKind = "label";
            t.clickable = false;
            t.clicked.disconnect(onClick);
            t.iconClicked.disconnect(onIcon);
        }

        function test_list_rows_in_every_state() {
            compare(rowsOf(panel), ["Home-5G", "Home-2.4", "Café Lumen", "NETGEAR-71", "Office", "strata"]);
            verify(texts(panel, []).includes("Esc or click outside to close"));
            verify(texts(panel, []).includes("Wi-Fi · 4 networks"));
            const row = name => find(panel, Text, []).find(t => t.text === name).parent;
            const metaOf = name => row(name).meta;
            // Hovering a row adds its hover meta.
            compare(metaOf("Home-2.4"), "saved");
            mouseMove(row("Home-2.4"), 10, 10);
            tryCompare(row("Home-2.4"), "meta", "saved · connect");
            // An error shows in place of the meta, in the error colour.
            compare(metaOf("Office"), "wrong password");
            verify(find(row("Office"), Text, []).some(t => t.text === "wrong password" && t.color === Theme.error));
            // Dim and pending rows take no click; the rest do.
            // An inert row's meta takes its own colour.
            verify(find(row("strata"), Text, []).some(t => t.text === "$30.00" && Qt.colorEqual(t.color, "#f9e2af")));
            for (const n of ["Home-5G", "Home-2.4", "Café Lumen", "NETGEAR-71", "Office", "strata"])
                mouseClick(row(n));
            compare(panel.activations, ["a", "b", "e"]);
            verify(!row("NETGEAR-71").hovered);
        }

        // A row by its name, once the grid has placed it (a changed list's
        // rows are new); the old rows are out of the grid, waiting to be
        // deleted.
        function wifiRow(list, name) {
            const row = find(list, Text, []).find(t => t.text === name && t.parent.parent !== null).parent;
            waitForItemPolished(row.parent);
            return row;
        }

        function test_the_wifi_button_switches_the_radio_and_waits() {
            const t = network();
            const icon = find(t, TileIcon, [])[0];
            mouseClick(icon);
            compare(sys.calls, [["wifi", false]]);
            // The button is its own target: no list.
            compare(block.openList, "");
            compare(host.calls, ["pressed", "released", "interact"]);
            // Pending until NetworkManager reports it.
            sys.wifiPending = "off";
            compare(texts(t, []), ["Wi-Fi", "Turning off…"]);
            compare(t.iconKind, "off");
            compare(t.valueColor, Theme.text2);
            verify(!t.connected);
            verify(!t.clickable);
            sys.wifiEnabled = false;
            sys.wifiConnected = false;
            sys.wifiPending = "";
            compare(texts(t, []), ["Wi-Fi", "Off", "click the icon to turn on"]);
            mouseClick(icon);
            compare(sys.calls[1], ["wifi", true]);
            sys.wifiPending = "on";
            compare(texts(t, []), ["Wi-Fi", "Turning on…"]);
            compare(t.iconKind, "on");
            compare(t.glyph, "wifi");
            // Refused: it snaps back.
            sys.wifiPending = "";
            compare(texts(t, []), ["Wi-Fi", "Off", "click the icon to turn on"]);
            compare(t.iconKind, "off");
        }

        function test_the_wifi_tile_opens_its_list_and_pins() {
            const t = network();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "wifi");
            verify(t.open);
            compare(host.calls, ["pressed", "released", "pin"]);
            // Networks are looked for while it is open.
            verify(sys.wifiScanning);
            const list = openedList();
            compare(list.title, "Wi-Fi · 5 networks");
            // The one in use, the saved ones, the rest; each by signal.
            // "Other network…" last.
            compare(rowsOf(list), ["Home-5G", "Café Lumen", "Home-2.4", "Library", "NETGEAR-71", "Other network…"]);
            const rows = list.rows;
            compare(rows.map(r => r.glyph), ["check", "wifi", "lock", "wifi", "lock", "plus"]);
            compare(rows.map(r => r.meta), ["connected", "saved", "saved", "open", "not saved", ""]);
            compare(rows.map(r => !!r.dim), [false, false, false, false, false, false]);
            verify(rows[0].current);
            compare(rows[0].bars, 3);
            compare(rows.map(r => r.hoverMeta), ["", "connect", "connect", "connect", "join…", "hidden name"]);
            // Its signal shows beside "connected".
            verify(find(wifiRow(list, "Home-5G"), Rectangle, []).some(r => r.visible && r.height === Theme.spaceM));
            // The one in use does nothing; a saved network joins; an open
            // one joins through strata-core with the shade up; one with a
            // password goes to the palette, and the shade with it.
            for (const n of ["Home-5G", "Home-2.4", "Library"])
                mouseClick(wifiRow(list, n));
            compare(sys.calls, [["join", "Home-2.4"], ["joinNew", "Library"]]);
            verify(!host.calls.includes("close"));
            mouseClick(wifiRow(list, "NETGEAR-71"));
            compare(sys.calls[2], ["joinNew", "NETGEAR-71"]);
            verify(host.calls.includes("close"));
            // The body again collapses it, still pinned.
            host.calls = [];
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "");
            verify(!sys.wifiScanning);
            verify(!host.calls.includes("pin"));
        }

        function test_other_networks_and_enterprise_ones() {
            block.toggleList("wifi");
            const list = openedList();
            host.calls = [];
            mouseClick(wifiRow(list, "Other network…"));
            compare(sys.calls, [["joinOther"]]);
            compare(host.calls.filter(c => c === "close"), ["close"]);
            // An enterprise network is not set up here: dimmed, no click.
            sys.calls = [];
            sys.nearbyNetworks = networks.concat([{ name: "eduroam", signal: 0.4, saved: false, connected: false, secure: true, security: "enterprise", connecting: false, error: "" }]);
            const again = openedList();
            const row = again.rows.find(r => r.key === "eduroam");
            verify(row.dim);
            compare(row.meta, "enterprise");
            compare(row.hoverMeta, "");
            mouseClick(wifiRow(again, "eduroam"));
            compare(sys.calls, []);
        }

        function test_joining_shows_in_the_row() {
            block.toggleList("wifi");
            const list = openedList();
            const joining = networks.map(n => n.name === "Home-2.4" ? Object.assign({}, n, { connecting: true }) : n);
            sys.nearbyNetworks = joining;
            const row = list.rows.find(r => r.key === "Home-2.4");
            verify(row.pending);
            compare(row.meta, "connecting…");
            mouseClick(wifiRow(list, "Home-2.4"));
            compare(sys.calls, []);
            // A failure shows in its place, in the error colour, and a click
            // tries again.
            sys.nearbyNetworks = networks.map(n => n.name === "Home-2.4" ? Object.assign({}, n, { error: "wrong password" }) : n);
            verify(find(wifiRow(list, "Home-2.4"), Text, []).some(t => t.text === "wrong password" && t.color === Theme.error));
            mouseClick(wifiRow(list, "Home-2.4"));
            compare(sys.calls, [["join", "Home-2.4"]]);
        }

        function test_the_wifi_list_closes_with_the_radio() {
            block.toggleList("wifi");
            sys.wifiPending = "off";
            compare(block.openList, "");
            verify(!sys.wifiScanning);
            // An empty list still says so.
            sys.wifiPending = "";
            sys.nearbyNetworks = [];
            block.toggleList("wifi");
            compare(block.list.title, "Wi-Fi · no networks");
            sys.nearbyNetworks = [networks[0]];
            compare(block.list.title, "Wi-Fi · 1 network");
        }

        function test_the_wheel_does_nothing_on_wifi() {
            const t = network();
            mouseWheel(t, t.width / 2, t.height / 2, 0, 120);
            mouseWheel(t, t.width / 2, t.height / 2, 0, -120);
            compare(sys.calls, []);
            compare(host.calls, []);
            compare(block.openList, "");
        }

        function test_a_lock_draws() {
            glyph.name = "lock";
            compare(glyph.icons["lock"].length, 1);
            tryVerify(() => {
                const img = grabImage(canvasHost);
                for (let x = 0; x < img.width; x++)
                    for (let y = 0; y < img.height; y++)
                        if (img.red(x, y) > 128)
                            return true;
                return false;
            });
            glyph.name = "wifi";
        }

        function test_no_adapter_no_bluetooth_tile() {
            verify(!bluetoothTile().visible);
            const third = (block.width - 2 * Theme.spaceS) / 3;
            compare(network().width, third);
            // An adapter appears: four tiles share the row.
            showBluetooth();
            verify(bluetoothTile().visible);
            const quarter = (block.width - 3 * Theme.spaceS) / 4;
            compare(network().width, quarter);
            compare(bluetoothTile().width, quarter);
            compare(awakeTile().width, quarter);
            compare(spendTile().width, quarter);
            // Network, Bluetooth, keep awake, spend.
            verify(network().x < bluetoothTile().x && bluetoothTile().x < awakeTile().x && awakeTile().x < spendTile().x);
            bt.present = false;
            verify(!bluetoothTile().visible);
            compare(spendTile().width, third);
        }

        function test_bluetooth_connected_devices() {
            showBluetooth();
            const t = bluetoothTile();
            // The first connected device by name, then "+N".
            compare(texts(t, []), ["Bluetooth", "MX Master 3", "+1 device"]);
            verify(t.connected);
            compare(t.iconKind, "on");
            compare(t.glyph, "bt");
            verify(t.chevron);
            verify(t.clickable);
            // Its battery, when it reports one.
            const only = pairedDevices.filter(d => d.address !== "AA:04");
            bt.devices = only;
            compare(texts(t, []), ["Bluetooth", "WH-1000XM4", "80%"]);
            bt.devices = only.map(d => Object.assign({}, d, { connected: true, state: "connected" }));
            compare(texts(t, []), ["Bluetooth", "Kitchen speaker", "+2 devices"]);
            bt.devices = pairedDevices.map(d => d.address === "AA:04" ? Object.assign({}, d, { battery: 55 }) : d);
            compare(texts(t, []), ["Bluetooth", "MX Master 3", "+1 device · 55%"]);
        }

        function test_bluetooth_on_with_nothing_connected() {
            showBluetooth();
            bt.devices = pairedDevices.map(d => Object.assign({}, d, { connected: false, state: "disconnected" }));
            const t = bluetoothTile();
            compare(texts(t, []), ["Bluetooth", "On", "no devices connected"]);
            compare(t.valueColor, Theme.text2);
            verify(!t.connected);
            compare(t.iconKind, "on");
            verify(t.chevron);
        }

        function test_bluetooth_off_has_no_list() {
            showBluetooth();
            bt.enabled = false;
            const t = bluetoothTile();
            compare(texts(t, []), ["Bluetooth", "Off", "4 paired"]);
            compare(t.iconKind, "off");
            compare(t.glyph, "bt-off");
            compare(t.valueColor, Theme.text3);
            verify(!t.connected);
            verify(!t.chevron);
            mouseClick(t, t.width / 2, t.height / 2);
            compare(block.openList, "");
            compare(host.calls, []);
        }

        function test_bluetooth_turning_on_and_off() {
            showBluetooth();
            bt.enabled = false;
            bt.pending = "on";
            const t = bluetoothTile();
            compare(texts(t, []), ["Bluetooth", "Turning on…"]);
            compare(t.iconKind, "on");
            compare(t.glyph, "bt");
            compare(t.valueColor, Theme.text2);
            verify(!t.chevron);
            // The button waits for BlueZ.
            mouseClick(find(t, TileIcon, [])[0]);
            compare(bt.calls, []);
            bt.enabled = true;
            bt.pending = "off";
            compare(texts(t, []), ["Bluetooth", "Turning off…"]);
            compare(t.iconKind, "off");
            compare(t.glyph, "bt-off");
            verify(!t.connected);
            verify(!t.chevron);
        }

        function test_the_bluetooth_button_toggles_the_adapter() {
            showBluetooth();
            const t = bluetoothTile();
            mouseClick(find(t, TileIcon, [])[0]);
            compare(bt.calls, [["enabled", false]]);
            // The button is its own target: no list.
            compare(block.openList, "");
            compare(host.calls, ["pressed", "released", "interact"]);
            bt.enabled = false;
            mouseClick(find(t, TileIcon, [])[0]);
            compare(bt.calls[1], ["enabled", true]);
        }

        function test_the_bluetooth_list() {
            showBluetooth();
            const t = bluetoothTile();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "bluetooth");
            verify(t.open);
            compare(host.calls, ["pressed", "released", "pin"]);
            const list = openedList();
            // Connected first, then by name.
            compare(rowsOf(list), ["MX Master 3", "WH-1000XM4", "Kitchen speaker", "Pixel Buds Pro"]);
            compare(list.title, "Bluetooth · 4 paired");
            compare(list.rows.map(r => r.glyph), ["mouse", "headphones", "bt", "headphones"]);
            compare(list.rows.map(r => r.meta), ["connected", "80% · connected", "paired", "paired"]);
            compare(list.rows.map(r => r.current), [true, true, false, false]);
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseMove(row("Pixel Buds Pro"), 10, 10);
            tryCompare(row("Pixel Buds Pro"), "meta", "paired · connect");
            mouseMove(row("WH-1000XM4"), 10, 10);
            tryCompare(row("WH-1000XM4"), "meta", "80% · connected · disconnect");
            // A row connects or disconnects its device.
            mouseClick(row("Pixel Buds Pro"));
            mouseClick(row("WH-1000XM4"));
            compare(bt.calls, [["toggle", "AA:03"], ["toggle", "AA:02"]]);
            // The tile closes it again; nothing unpins.
            host.calls = [];
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "");
            verify(!list.visible);
            verify(!host.calls.includes("pin"));
        }

        // While strata can pair (#438), the list ends with "Pair a new
        // device…", which closes the shade and asks for the palette's mode.
        function test_the_bluetooth_list_offers_pairing() {
            showBluetooth();
            block.toggleList("bluetooth");
            compare(rowsOf(openedList()).indexOf("Pair a new device…"), -1);
            block.canPair = true;
            const list = openedList();
            compare(rowsOf(list)[rowsOf(list).length - 1], "Pair a new device…");
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            host.calls = [];
            mouseClick(row("Pair a new device…"));
            compare(pairSpy.count, 1);
            verify(host.calls.includes("close"));
            compare(bt.calls, []);
        }

        function test_bluetooth_rows_pending_and_failed() {
            showBluetooth();
            bt.devices = pairedDevices.map(d => {
                switch (d.address) {
                case "AA:01":
                    return Object.assign({}, d, { error: "couldn't connect" });
                case "AA:03":
                    return Object.assign({}, d, { pending: "connect", state: "connecting" });
                case "AA:04":
                    // Going by itself, not asked.
                    return Object.assign({}, d, { state: "disconnecting" });
                default:
                    return d;
                }
            });
            block.toggleList("bluetooth");
            const list = openedList();
            const rows = {};
            for (const r of list.rows)
                rows[r.name] = r;
            compare(rows["Pixel Buds Pro"].meta, "connecting…");
            verify(rows["Pixel Buds Pro"].pending);
            compare(rows["MX Master 3"].meta, "disconnecting…");
            verify(rows["MX Master 3"].pending);
            compare(rows["Kitchen speaker"].error, "couldn't connect");
            verify(!rows["Kitchen speaker"].pending);
            // Pending rows take no click; a failed one can try again.
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            for (const n of ["Pixel Buds Pro", "MX Master 3", "Kitchen speaker"])
                mouseClick(row(n));
            compare(bt.calls, [["toggle", "AA:01"]]);
            verify(find(row("Kitchen speaker"), Text, []).some(x => x.text === "couldn't connect" && x.color === Theme.error));
        }

        function test_the_bluetooth_list_closes_with_the_adapter() {
            showBluetooth();
            const list = () => find(block, ListPanel, [])[0];
            block.toggleList("bluetooth");
            bt.pending = "off";
            compare(block.openList, "");
            bt.pending = "";
            block.toggleList("bluetooth");
            bt.enabled = false;
            compare(block.openList, "");
            bt.enabled = true;
            block.toggleList("bluetooth");
            verify(list().visible);
            // The adapter goes away: no list, no tile.
            bt.present = false;
            compare(block.openList, "");
            verify(!list().visible);
            verify(!bluetoothTile().visible);
            // Another list stays open through Bluetooth changes.
            showBluetooth();
            block.toggleList("output");
            bt.enabled = false;
            compare(block.openList, "output");
        }

        function test_wifi_and_bluetooth_lists_swap() {
            showBluetooth();
            const w = network();
            const b = bluetoothTile();
            mouseClick(w, w.width / 2, w.height - 4);
            compare(block.openList, "wifi");
            verify(sys.wifiScanning);
            // Bluetooth's list takes its place, and pins too; the scan stops.
            mouseClick(b, b.width / 2, b.height - 4);
            compare(block.openList, "bluetooth");
            verify(!w.open);
            verify(b.open);
            verify(!sys.wifiScanning);
            compare(openedList().title, "Bluetooth · 4 paired");
            mouseClick(w, w.width / 2, w.height - 4);
            compare(block.openList, "wifi");
            verify(!b.open);
            verify(sys.wifiScanning);
            compare(openedList().title, "Wi-Fi · 5 networks");
            compare(host.calls.filter(c => c === "pin").length, 3);
        }

        function test_the_wheel_does_nothing_on_bluetooth() {
            showBluetooth();
            const t = bluetoothTile();
            mouseWheel(t, t.width / 2, t.height / 2, 0, 120);
            mouseWheel(t, t.width / 2, t.height / 2, 0, -120);
            compare(bt.calls, []);
            compare(sys.calls, []);
            compare(block.openList, "");
        }

        // --- keep awake ---------------------------------------------------

        function test_keep_awake_without_strata_core_is_disabled() {
            const t = awakeTile();
            compare(t.value, "--");
            compare(t.detail, "no strata-core");
            compare(t.iconKind, "disabled");
            verify(!t.chevron);
            verify(!t.clickable);
            mouseClick(find(t, TileIcon, [])[0]);
            mouseClick(t, t.width / 2, t.height - 4);
            compare(daemon.calls, []);
            compare(block.openList, "");
        }

        function test_keep_awake_off_says_what_idling_does_next() {
            block.awake = awakePart({});
            const t = awakeTile();
            compare(t.value, "Off");
            compare(t.valueColor, Theme.text3);
            compare(t.iconKind, "off");
            compare(t.detail, "locks after 3 min idle");
            verify(!t.connected);
            verify(t.chevron);
            compare(t.detailColor, Theme.text3);
            block.awake = awakePart({ idle: idlePart({ lockAfter: null, suspendAfter: 3600 }) });
            compare(t.detail, "screens off after 5 min idle");
            block.awake = awakePart({ idle: idlePart({ lockAfter: null, screenOffAfter: null, suspendAfter: 3600 }) });
            compare(t.detail, "suspends after 1 h idle");
            block.awake = awakePart({ idle: idlePart({ lockAfter: null, screenOffAfter: null, suspendAfter: null }) });
            compare(t.detail, "nothing happens on idle");
            block.awake = awakePart({ idle: idlePart({ step: "screens-off", suspendWaiting: true, blocked: ["sleep"] }) });
            compare(t.detail, "suspend waiting");
        }

        // strata-idled off the bus: nothing locks or suspends on idle, and
        // the tile says so in the error colour.
        function test_keep_awake_off_says_when_idle_is_not_running() {
            block.awake = awakePart({ idle: null });
            const t = awakeTile();
            compare(t.value, "Off");
            compare(t.detail, "idle is not running");
            compare(t.detailColor, Theme.error);
        }

        function test_keep_awake_on_is_tinted() {
            block.awake = awakePart({ on: true, inhibiting: true });
            const t = awakeTile();
            compare(t.value, "Awake");
            compare(t.iconKind, "on");
            verify(t.connected);
            compare(t.detail, "until turned off");
        }

        function test_keep_awake_counts_down() {
            const start = block.now.getTime();
            block.awake = awakePart({ on: true, until: start + 102 * 60000, minutes: 120, inhibiting: true });
            const t = awakeTile();
            compare(t.detail, "1 h 42 min left · until " + Qt.formatTime(new Date(start + 102 * 60000), Theme.clockFormat));
            block.awake = awakePart({ on: true, until: start + 30000, minutes: 30, inhibiting: true });
            verify(t.detail.startsWith("less than a minute left"));
            block.awake = awakePart({ on: true, until: start + 120 * 60000, minutes: 120, inhibiting: true });
            verify(t.detail.startsWith("2 h left"));
        }

        function test_keep_awake_refused() {
            block.awake = awakePart({ error: "access denied" });
            compare(awakeTile().value, "Off");
            compare(awakeTile().detail, "logind refused: access denied");
            block.awake = awakePart({ on: true, error: "access denied" });
            compare(awakeTile().value, "Awake");
            compare(awakeTile().detail, "logind refused: access denied");
        }

        function test_the_keep_awake_button_toggles() {
            block.awake = awakePart({});
            const t = awakeTile();
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls, [["awake.set", { on: true }]]);
            compare(block.openList, "");
            block.awake = awakePart({ on: true, until: block.now.getTime() + 3600000, minutes: 60 });
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls[1], ["awake.set", { on: false }]);
        }

        function test_the_keep_awake_list() {
            block.awake = awakePart({});
            const t = awakeTile();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "awake");
            verify(t.open);
            compare(host.calls, ["pressed", "released", "pin"]);
            const list = openedList();
            compare(list.title, "Keep awake · off");
            compare(rowsOf(list), ["For 30 minutes", "For 1 hour", "For 2 hours", "For 4 hours", "Until turned off"]);
            compare(list.rows.map(r => r.meta), ["until " + Qt.formatTime(new Date(2026, 11, 20, 14, 57), Theme.clockFormat), "until " + Qt.formatTime(new Date(2026, 11, 20, 15, 27), Theme.clockFormat), "until " + Qt.formatTime(new Date(2026, 11, 20, 16, 27), Theme.clockFormat), "until " + Qt.formatTime(new Date(2026, 11, 20, 18, 27), Theme.clockFormat), ""]);
            compare(list.rows.map(r => r.current), [false, false, false, false, false]);
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseClick(row("For 2 hours"));
            mouseClick(row("Until turned off"));
            compare(daemon.calls, [["awake.set", { on: true, minutes: 120 }], ["awake.set", { on: true }]]);

            // On for 2 h: that row is checked, with its time left, and off
            // is offered.
            block.awake = awakePart({ on: true, until: block.now.getTime() + 102 * 60000, minutes: 120, inhibiting: true });
            compare(list.title, "Keep awake · on");
            tryCompare(list, "rows", list.rows);
            compare(rowsOf(list), ["For 30 minutes", "For 1 hour", "For 2 hours", "For 4 hours", "Until turned off", "Turn off"]);
            compare(list.rows.map(r => r.current ?? false), [false, false, true, false, false, false]);
            compare(list.rows[2].glyph, "check");
            compare(list.rows[2].meta, "1 h 42 min left");
            daemon.calls = [];
            mouseClick(row("Turn off"));
            compare(daemon.calls, [["awake.set", { on: false }]]);

            // Until turned off: that row is checked.
            block.awake = awakePart({ on: true, inhibiting: true });
            compare(list.rows.map(r => r.current ?? false), [false, false, false, false, true, false]);
        }

        // Apps holding the machine up through the portal (#290).
        function holder(fields) {
            return Object.assign({ id: "h1", app: "Files", appId: "org.gnome.Nautilus", reason: "Copying 3 files", what: ["sleep"], since: block.now.getTime() - 12 * 60000, held: true }, fields);
        }

        function test_an_apps_hold_is_outlined_not_tinted() {
            block.awake = awakePart({ holders: [holder({})] });
            const t = awakeTile();
            compare(t.value, "Held");
            compare(t.detail, "by Files: Copying 3 files");
            // The outline, without the fill: the button is not what keeps it up.
            verify(t.held);
            verify(!t.connected);
            verify(!t.gradient);
            compare(t.border.width, Theme.hairline);
            compare(t.iconKind, "off");
            // The button still turns your own keep awake on.
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls, [["awake.set", { on: true }]]);
        }

        function test_several_holders_are_counted_and_named() {
            block.awake = awakePart({ holders: [holder({}), holder({ id: "h2", app: "Celluloid", reason: "Playing video", what: ["idle"] })] });
            compare(awakeTile().detail, "by 2 apps · Files, Celluloid");
        }

        function test_a_holder_not_holding_is_left_out() {
            // Idle only, behind the lock: it lets go, so it keeps nothing up.
            block.awake = awakePart({ locked: true, holders: [holder({ what: ["idle"], held: false })] });
            const t = awakeTile();
            compare(t.value, "Off");
            verify(!t.held);
        }

        function test_an_app_holding_off_only_logging_out_keeps_nothing_awake() {
            block.awake = awakePart({ holders: [holder({ what: ["shutdown"] })] });
            const t = awakeTile();
            compare(t.value, "Off");
            verify(!t.held);
            block.toggleList("awake");
            const list = openedList();
            compare(list.title, "Keep awake · off");
            verify(!list.rows.some(r => (r.key ?? "").startsWith("held")));
        }

        function test_your_keep_awake_wins_the_tile_and_counts_the_apps() {
            block.awake = awakePart({ on: true, inhibiting: true, holders: [holder({}), holder({ id: "h2", app: "Celluloid" })] });
            const t = awakeTile();
            compare(t.value, "Awake");
            verify(t.connected);
            compare(t.detail, "until turned off · +2 apps");
            block.awake = awakePart({ on: true, inhibiting: true, holders: [holder({})] });
            compare(t.detail, "until turned off · +1 app");
        }

        function test_the_list_names_who_holds_it() {
            block.awake = awakePart({ holders: [holder({}), holder({ id: "h2", app: "Celluloid", reason: "", what: ["idle", "shutdown"], since: block.now.getTime() - 2 * 3600000 })] });
            block.toggleList("awake");
            const list = openedList();
            compare(list.title, "Keep awake · off · held by 2 apps");
            const rows = list.rows;
            // Five durations, a pad to finish the line, the heading on its own.
            compare(rows.map(r => r.key), ["m30", "m60", "m120", "m240", "forever", "held-pad", "held-heading", "held-spacer", "holder-h1", "holder-h2"]);
            compare(rows[6].name, "Held by");
            compare(rows[8].name, "Files: Copying 3 files");
            compare(rows[8].meta, "suspend · 12 min");
            compare(rows[8].glyph, "moon");
            compare(rows[9].name, "Celluloid");
            compare(rows[9].meta, "lock, log out · 2 h");
            compare(rows[9].glyph, "lock");
            verify(rows[8].inert && rows[9].inert);
            // Only says so: a click on a holder does nothing.
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseClick(row("Files: Copying 3 files"));
            mouseClick(row("Held by"));
            compare(daemon.calls, []);
        }

        // A ScreenSaver caller and a script under systemd-inhibit (#491),
        // which strata-core reads from logind: held like a portal app's.
        function test_logind_holders_are_named() {
            block.awake = awakePart({ holders: [holder({ id: "l:1", source: "screensaver", app: "Chromium", appId: "chromium", reason: "Playing video", what: ["idle"] })] });
            const t = awakeTile();
            compare(t.value, "Held");
            compare(t.detail, "by Chromium: Playing video");
            verify(t.held);
            block.awake = awakePart({ holders: [holder({ id: "l:2", source: "logind", app: "restic", appId: null, reason: "backing up home", what: ["sleep"] })] });
            compare(t.detail, "by restic: backing up home");
        }

        // A window holding idle off (#433): held like an app's, with its own
        // glyph and words.
        function test_a_window_holding_idle_off_is_named() {
            const video = holder({ id: "w:firefox", source: "window", app: "Firefox", appId: "firefox", reason: null, what: ["idle"] });
            block.awake = awakePart({ holders: [video] });
            const t = awakeTile();
            compare(t.value, "Held");
            verify(t.held);
            compare(t.detail, "by Firefox");
            block.toggleList("awake");
            const rows = openedList().rows;
            const row = rows.find(r => r.key === "holder-w:firefox");
            compare(row.name, "Firefox");
            compare(row.meta, "screen on · 12 min");
            compare(row.glyph, "window");
            verify(row.inert);
        }

        function test_the_keep_awake_list_closes_without_strata_core() {
            block.awake = awakePart({});
            block.toggleList("awake");
            openedList();
            block.awake = null;
            compare(block.openList, "");
        }

        // --- timers (#436) ------------------------------------------------

        function timersTile() {
            return tiles().find(t => t.visible && (t.eyebrow === "Timer" || t.eyebrow === "Alarm" || t.eyebrow.startsWith("Timers")));
        }

        function timer(id, kind, label, untilIn, seconds) {
            return { id: id, kind: kind, label: label, seconds: seconds ?? null, until: block.now.getTime() + untilIn, started: block.now.getTime(), snoozed: false };
        }

        function test_no_timers_tile_while_none_runs() {
            block.awake = awakePart({});
            verify(!block.shownTiles.includes("timers"));
            block.timers = [];
            verify(!block.shownTiles.includes("timers"));
            compare(timersTile(), undefined);
        }

        function test_the_timers_tile_counts_down_the_soonest() {
            block.awake = awakePart({});
            block.timers = [timer(3, "timer", "tea", 9 * 60000 + 41000, 600)];
            compare(block.shownTiles.slice(0, 4), ["network", "keep-awake", "timers", "spend"]);
            const t = timersTile();
            compare(t.eyebrow, "Timer");
            compare(t.value, "9:41");
            compare(t.detail, "tea · rings at " + Qt.formatTime(new Date(block.now.getTime() + 9 * 60000 + 41000), Theme.clockFormat));
            verify(t.connected);
            block.timers = [timer(3, "timer", null, 102 * 60000, 7200), timer(4, "alarm", null, 200 * 60000)];
            compare(t.eyebrow, "Timers · 2");
            compare(t.value, "1 h 42 min");
            verify(t.detail.startsWith("2 h timer · rings at "));
            block.timers = [timer(4, "alarm", "wake", 60000)];
            compare(t.eyebrow, "Alarm");
            compare(t.value, "1:00");
        }

        function test_the_timers_list_cancels_one() {
            block.awake = awakePart({});
            block.timers = [timer(3, "timer", "tea", 9 * 60000, 600), timer(4, "alarm", null, 3 * 3600000)];
            const t = timersTile();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "timers");
            const list = openedList();
            compare(list.title, "Timers · 2 running");
            compare(rowsOf(list), ["tea", "Alarm"]);
            compare(list.rows[0].meta, "9 min left · " + Qt.formatTime(new Date(block.now.getTime() + 9 * 60000), Theme.clockFormat));
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseClick(row("Alarm"));
            compare(daemon.calls, [["timer.cancel", { id: 4 }]]);
            // The last one rung or cancelled: the tile and its list go.
            block.timers = [];
            compare(block.openList, "");
            compare(timersTile(), undefined);
        }


        // The power row (#244): the profile and the charge limit tiles.
        function profileTile() {
            return tiles().find(t => t.eyebrow === "Power mode");
        }

        function chargeTile() {
            return tiles().find(t => t.eyebrow === "Charge limit");
        }

        function profilesPart(fields) {
            return Object.assign({ active: "balanced", available: ["power-saver", "balanced", "performance"], degraded: "", holds: [], previous: "balanced" }, fields);
        }

        function chargePart(fields) {
            return Object.assign({ enabled: true, end: 80, once: false }, fields);
        }

        // The slider row and the tile rows, once laid out.
        function powerRowShown() {
            const n = block.tileRows.length;
            tryCompare(block, "height", Theme.sliderHeight + (Theme.tileHeight + Theme.spaceS) * n);
        }

        function test_no_power_row_without_either_daemon() {
            block.power = { profiles: null, charge: null };
            tryCompare(block, "height", Theme.sliderHeight + Theme.spaceS + Theme.tileHeight);
            verify(!profileTile().visible);
            verify(!chargeTile().visible);
        }

        function test_without_strata_core_power_mode_is_disabled() {
            block.power = null;
            powerRowShown();
            const t = profileTile();
            verify(t.visible);
            verify(!chargeTile().visible);
            // Without Bluetooth, four tiles: power mode joins the row.
            compare(block.tileRows, [4]);
            compare(t.width, (block.width - 3 * Theme.spaceS) / 4);
            compare(t.y, 0);
            compare(t.value, "--");
            compare(t.detail, "no strata-core");
            compare(t.iconKind, "disabled");
            verify(!t.clickable);
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls, []);
        }

        function test_power_mode_and_the_charge_limit_follow_the_rest() {
            // Five tiles without Bluetooth: 3 + 2, the two power tiles below.
            block.power = { profiles: profilesPart({}), charge: chargePart({}) };
            powerRowShown();
            compare(block.tileRows, [3, 2]);
            const half = (block.width - Theme.spaceS) / 2;
            compare(profileTile().width, half);
            compare(chargeTile().width, half);
            compare(profileTile().y, Theme.tileHeight + Theme.spaceS);
            verify(chargeTile().x > profileTile().x + half);
            // With Bluetooth, six: 4 + 2.
            showBluetooth();
            compare(block.tileRows, [4, 2]);
            powerRowShown();
            compare(profileTile().width, half);
            compare(network().width, (block.width - 3 * Theme.spaceS) / 4);
            bt.present = false;
            // The charge limit alone joins the first row.
            block.power = { profiles: null, charge: chargePart({}) };
            compare(block.tileRows, [4]);
            compare(chargeTile().y, 0);
            compare(chargeTile().width, (block.width - 3 * Theme.spaceS) / 4);
        }

        function test_power_mode_states() {
            block.power = { profiles: profilesPart({}), charge: null };
            const t = profileTile();
            compare(t.value, "Balanced");
            compare(t.glyph, "gauge");
            verify(!t.connected);
            compare(t.detail, "power saver · performance");
            verify(t.chevron);

            block.power = { profiles: profilesPart({ active: "power-saver", previous: "performance" }), charge: null };
            compare(t.value, "Power saver");
            compare(t.glyph, "leaf");
            verify(t.connected);
            compare(t.detail, "was performance");

            block.power = { profiles: profilesPart({ active: "performance", previous: "performance", degraded: "lap-detected" }), charge: null };
            compare(t.value, "Performance");
            compare(t.detail, "degraded · lap detected");
            compare(t.detailColor, Theme.warn);

            block.power = { profiles: profilesPart({ active: "performance", previous: "performance", holds: [{ application: "com.valvesoftware.Steam", profile: "performance", reason: "game" }] }), charge: null };
            compare(t.detail, "held by Steam");
            compare(t.detailColor, Theme.text3);
        }

        function test_the_power_mode_button_turns_power_saver_on_and_back() {
            block.power = { profiles: profilesPart({ active: "performance", previous: "performance" }), charge: null };
            powerRowShown();
            const icon = find(profileTile(), TileIcon, [])[0];
            mouseClick(icon);
            block.power = { profiles: profilesPart({ active: "power-saver", previous: "performance" }), charge: null };
            mouseClick(icon);
            // Back to balanced when the one before is unknown.
            block.power = { profiles: profilesPart({ active: "power-saver", previous: null }), charge: null };
            mouseClick(icon);
            compare(daemon.calls, [["power.setProfile", { profile: "power-saver" }], ["power.setProfile", { profile: "performance" }], ["power.setProfile", { profile: "balanced" }]]);
            compare(block.openList, "");
        }

        function test_the_power_mode_list() {
            block.power = { profiles: profilesPart({}), charge: null };
            powerRowShown();
            const t = profileTile();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "profile");
            verify(t.open);
            compare(host.calls, ["pressed", "released", "pin"]);
            const list = find(block, ListPanel, [])[0];
            tryVerify(() => list.visible && list.height > Theme.rowHeight);
            compare(list.title, "Power mode · balanced");
            compare(rowsOf(list), ["Performance", "Balanced", "Power saver"]);
            compare(list.rows.map(r => r.current), [false, true, false]);
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseClick(row("Balanced"));
            mouseClick(row("Power saver"));
            compare(daemon.calls, [["power.setProfile", { profile: "power-saver" }]]);

            // Without performance, it is not offered; without the daemon,
            // the list closes.
            block.power = { profiles: profilesPart({ available: ["power-saver", "balanced"] }), charge: null };
            tryCompare(list, "rows", list.rows);
            compare(list.rows.map(r => r.name), ["Balanced", "Power saver"]);
            block.power = { profiles: null, charge: null };
            compare(block.openList, "");
        }

        function test_charge_limit_states() {
            block.battery = { present: true, percent: 63, pluggedIn: false };
            block.power = { profiles: null, charge: chargePart({}) };
            const t = chargeTile();
            compare(t.value, "80%");
            verify(t.connected);
            compare(t.glyph, "battery-limit");
            compare(t.detail, "on battery · 63%");
            block.battery = { present: true, percent: 63, pluggedIn: true };
            compare(t.detail, "charging to 80%");
            block.battery = { present: true, percent: 79, pluggedIn: true };
            compare(t.detail, "held at 80%");
            // Turned on at 97%: plugged in, not charging, until it runs down.
            block.battery = { present: true, percent: 97, pluggedIn: true };
            compare(t.detail, "not charging · 97%");

            block.power = { profiles: null, charge: chargePart({ enabled: false, once: true }) };
            compare(t.value, "To 100% once");
            verify(t.connected);
            compare(t.detail, "limit back on unplug");

            block.power = { profiles: null, charge: chargePart({ enabled: false }) };
            compare(t.value, "Off");
            verify(!t.connected);
            compare(t.iconKind, "off");
            compare(t.detail, "charges to 100%");
        }

        function test_the_charge_limit_button() {
            const icon = () => find(chargeTile(), TileIcon, [])[0];
            block.power = { profiles: null, charge: chargePart({}) };
            powerRowShown();
            mouseClick(icon());
            block.power = { profiles: null, charge: chargePart({ enabled: false, once: true }) };
            mouseClick(icon());
            block.power = { profiles: null, charge: chargePart({ enabled: false }) };
            mouseClick(icon());
            compare(daemon.calls, [["power.setChargeLimit", { mode: "once" }], ["power.setChargeLimit", { mode: "on" }], ["power.setChargeLimit", { mode: "on" }]]);
        }

        function test_the_charge_limit_list() {
            block.power = { profiles: null, charge: chargePart({}) };
            powerRowShown();
            const t = chargeTile();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "charge");
            const list = find(block, ListPanel, [])[0];
            tryVerify(() => list.visible && list.height > Theme.rowHeight);
            compare(list.title, "Charge limit · 80%");
            compare(rowsOf(list), ["Limit to 80%", "Charge to 100% once", "No limit"]);
            compare(list.rows.map(r => r.current), [true, false, false]);
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseClick(row("Limit to 80%"));
            mouseClick(row("Charge to 100% once"));
            mouseClick(row("No limit"));
            compare(daemon.calls, [["power.setChargeLimit", { mode: "once" }], ["power.setChargeLimit", { mode: "off" }]]);
            block.power = { profiles: null, charge: chargePart({ enabled: false, once: true }) };
            compare(list.title, "Charge limit · 100% once");
            tryCompare(list, "rows", list.rows);
            compare(list.rows.map(r => r.current), [false, true, false]);
            block.power = { profiles: null, charge: null };
            compare(block.openList, "");
        }

        // The VPN tile (#255), opt-in.
        function vpnTile() {
            return tiles().find(t => t.eyebrow === "VPN");
        }

        function vpnConnection(fields) {
            return Object.assign({ uuid: "w", name: "work", kind: "OpenVPN", state: "off", lastUsed: 200, pending: "", error: "" }, fields);
        }

        function vpnPart(connections) {
            return { networkManager: true, connections: connections };
        }

        // work (used last) and home-wg, both off.
        function twoVpns(work, home) {
            return vpnPart([vpnConnection(Object.assign({}, work)), vpnConnection(Object.assign({ uuid: "h", name: "home-wg", kind: "WireGuard", lastUsed: 100 }, home))]);
        }

        function test_vpn_is_opt_in_and_absent_with_none_saved() {
            block.vpn = twoVpns({}, {});
            verify(!vpnTile().visible);
            block.tileNames = ["network", "vpn"];
            verify(vpnTile().visible);
            block.vpn = vpnPart([]);
            verify(!vpnTile().visible);
            compare(block.shownTiles, ["network"]);
        }

        function test_vpn_without_strata_core_or_network_manager_is_disabled() {
            block.tileNames = ["network", "vpn"];
            const t = vpnTile();
            verify(t.visible);
            compare(t.value, "--");
            compare(t.detail, "no strata-core");
            compare(t.iconKind, "disabled");
            verify(!t.clickable);
            block.vpn = { networkManager: false, connections: [] };
            verify(t.visible);
            compare(t.detail, "no NetworkManager");
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls, []);
        }

        function test_vpn_states() {
            block.tileNames = ["network", "vpn"];
            const t = vpnTile();
            block.vpn = twoVpns({}, {});
            compare(t.value, "Off");
            compare(t.iconKind, "off");
            compare(t.glyph, "shield-off");
            compare(t.detail, "work · 2 saved");
            verify(!t.connected);
            verify(t.chevron);

            block.vpn = twoVpns({ pending: "up" }, {});
            compare(t.value, "Connecting…");
            compare(t.iconKind, "on");
            compare(t.detail, "work");

            block.vpn = twoVpns({ state: "activated" }, {});
            compare(t.value, "work");
            verify(t.connected);
            compare(t.glyph, "shield");
            compare(t.detail, "OpenVPN");

            block.vpn = twoVpns({ state: "activated" }, { state: "activated" });
            compare(t.detail, "+1 more");

            block.vpn = twoVpns({ state: "deactivating" }, {});
            compare(t.value, "Disconnecting…");

            block.vpn = twoVpns({}, { error: "needs a password" });
            compare(t.value, "Off");
            compare(t.detail, "home-wg: needs a password");
            compare(t.detailColor, Theme.error);

            block.vpn = vpnPart([vpnConnection({})]);
            compare(t.detail, "work");
        }

        function test_the_vpn_button_brings_up_the_last_used_or_takes_all_down() {
            block.tileNames = ["network", "vpn"];
            const icon = () => find(vpnTile(), TileIcon, [])[0];
            block.vpn = twoVpns({ lastUsed: 50 }, {});
            powerRowShown();
            mouseClick(icon());
            compare(daemon.calls, [["vpn.up", { uuid: "h" }]]);
            daemon.calls = [];
            block.vpn = twoVpns({ state: "activated" }, { state: "activating" });
            mouseClick(icon());
            compare(daemon.calls, [["vpn.down", { uuid: "w" }], ["vpn.down", { uuid: "h" }]]);
            // A call already under way: nothing.
            daemon.calls = [];
            block.vpn = twoVpns({ pending: "up" }, {});
            mouseClick(icon());
            compare(daemon.calls, []);
            compare(block.openList, "");
        }

        function test_the_vpn_list() {
            block.tileNames = ["network", "vpn"];
            block.vpn = twoVpns({}, { state: "activated" });
            powerRowShown();
            const t = vpnTile();
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "vpn");
            verify(t.open);
            const list = find(block, ListPanel, [])[0];
            tryVerify(() => list.visible && list.height > Theme.rowHeight);
            compare(list.title, "VPN · 2 saved");
            // Up first, then by last used.
            compare(rowsOf(list), ["home-wg", "work"]);
            compare(list.rows.map(r => r.current), [true, false]);
            compare(list.rows.map(r => r.meta), ["WireGuard · connected", "OpenVPN"]);
            const row = name => find(list, Text, []).find(x => x.text === name).parent;
            mouseClick(row("home-wg"));
            mouseClick(row("work"));
            compare(daemon.calls, [["vpn.down", { uuid: "h" }], ["vpn.up", { uuid: "w" }]]);

            // Coming up: a click calls it off. Going down, or a call under
            // way: no click. A failure shows in its row.
            daemon.calls = [];
            block.vpn = twoVpns({ state: "deactivating" }, { state: "activating" });
            compare(rowsOf(list), ["home-wg", "work"]);
            compare(list.rows.map(r => r.meta), ["connecting…", "disconnecting…"]);
            compare(list.rows.map(r => r.pending), [false, true]);
            // The new rows, once laid out side by side.
            tryVerify(() => row("work").mapToItem(list, 0, 0).x > row("home-wg").mapToItem(list, 0, 0).x);
            mouseClick(row("home-wg"));
            mouseClick(row("work"));
            compare(daemon.calls, [["vpn.down", { uuid: "h" }]]);
            block.vpn = twoVpns({ error: "login failed" }, {});
            compare(list.rows.find(r => r.key === "w").error, "login failed");

            // NetworkManager going away closes it.
            block.vpn = { networkManager: false, connections: [] };
            compare(block.openList, "");
        }

        function test_a_shield_draws() {
            for (const name of ["shield", "shield-off"]) {
                glyph.name = name;
                verify(glyph.icons[name].length > 0, name);
                tryVerify(() => {
                    const img = grabImage(canvasHost);
                    for (let x = 0; x < img.width; x++)
                        for (let y = 0; y < img.height; y++)
                            if (img.red(x, y) > 128)
                                return true;
                    return false;
                });
            }
            glyph.name = "wifi";
        }

        // Chosen tiles and sliders (#249).
        function test_rows_of_four_never_one_alone() {
            compare([0, 1, 2, 3, 4, 5, 6, 7, 8].map(n => block.rowSizes(n)), [[], [1], [2], [3], [4], [3, 2], [4, 2], [4, 3], [4, 4]]);
        }

        function test_a_tile_left_out_of_the_list_is_gone() {
            block.tileNames = ["network", "keep-awake"];
            verify(!spendTile().visible);
            verify(network().visible && awakeTile().visible);
            const half = (block.width - Theme.spaceS) / 2;
            compare(network().width, half);
            compare(awakeTile().width, half);
            // Bluetooth appearing does not bring back a tile not listed.
            bt.present = true;
            verify(!bluetoothTile().visible);
            compare(block.shownTiles, ["network", "keep-awake"]);
        }

        function test_tiles_follow_the_list() {
            bt.present = true;
            block.tileNames = ["spend", "keep-awake", "bluetooth", "network"];
            const quarter = (block.width - 3 * Theme.spaceS) / 4;
            compare(spendTile().x, 0);
            compare(awakeTile().x, quarter + Theme.spaceS);
            compare(bluetoothTile().x, 2 * (quarter + Theme.spaceS));
            compare(network().x, 3 * (quarter + Theme.spaceS));
        }

        function test_unknown_and_repeated_names_are_left_out() {
            block.tileNames = ["network", "night-mode", "network", "spend"];
            compare(block.shownTiles, ["network", "spend"]);
            block.sliderNames = ["volume", "volume", "balance"];
            compare(block.shownSliders, ["volume"]);
        }

        // Night light (#252): hyprsunset's tint, with no list.
        function nightTile() {
            return tiles().find(t => t.eyebrow === "Night light");
        }

        function nightPart(fields) {
            return Object.assign({ available: true, on: false, temperature: 4000, schedule: null, scheduled: false, held: false, next: null, nextIfToggled: null, error: null }, fields);
        }

        function test_night_light_is_a_tile_when_listed() {
            block.tileNames = ["network", "keep-awake", "spend", "night-light"];
            block.nightLight = nightPart({});
            const t = nightTile();
            verify(t.visible);
            compare(block.tileRows, [4]);
            compare(t.glyph, "sunset");
            verify(!t.clickable);
            verify(!t.chevron);
            block.tileNames = ["network", "keep-awake", "spend"];
            verify(!nightTile().visible);
            // Listed, but strata-core has it turned off: the next takes
            // its place.
            block.tileNames = ["network", "keep-awake", "night-light", "spend"];
            block.nightLightOff = true;
            compare(block.shownTiles, ["network", "keep-awake", "spend"]);
            verify(!nightTile().visible);
        }

        function test_night_light_says_what_happens_next() {
            block.tileNames = ["network", "night-light"];
            const now = block.now;
            const sunrise = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 6, 48).getTime();
            block.nightLight = nightPart({ on: true, scheduled: true, schedule: { from: "sunset", to: "sunrise" }, next: sunrise });
            const t = nightTile();
            compare(t.value, "On");
            compare(t.iconKind, "on");
            verify(t.connected);
            compare(t.detail, "off tomorrow at " + Qt.formatTime(new Date(sunrise), Theme.clockFormat));

            const sunset = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 16, 31).getTime();
            block.nightLight = nightPart({ on: false, scheduled: true, schedule: { from: "sunset", to: "sunrise" }, next: sunset });
            compare(t.value, "Off");
            compare(t.iconKind, "off");
            verify(!t.connected);
            compare(t.valueColor, Theme.text3);
            compare(t.detail, "on at " + Qt.formatTime(new Date(sunset), Theme.clockFormat));

            // No schedule: the warmth while on, nothing while off.
            block.nightLight = nightPart({ on: true });
            compare(t.detail, "4000 K");
            block.nightLight = nightPart({ on: false });
            compare(t.detail, "");
            // A sun schedule with nowhere to reckon it for.
            block.nightLight = nightPart({ schedule: { from: "sunset", to: "sunrise" }, error: "no location" });
            compare(t.detail, "no location for the schedule");
        }

        function test_night_light_button_toggles_it() {
            block.tileNames = ["network", "night-light"];
            daemon.calls = [];
            block.nightLight = nightPart({ on: false });
            const icon = find(nightTile(), TileIcon, [])[0];
            mouseClick(icon);
            compare(daemon.calls, [["nightLight.set", { on: true }]]);
            block.nightLight = nightPart({ on: true });
            mouseClick(icon);
            compare(daemon.calls[1], ["nightLight.set", { on: false }]);
        }

        function test_night_light_down() {
            block.tileNames = ["network", "night-light"];
            daemon.calls = [];
            block.nightLight = null;
            const t = nightTile();
            compare(t.value, "--");
            compare(t.detail, "no strata-core");
            compare(t.iconKind, "disabled");
            block.nightLight = nightPart({ available: false, on: true });
            compare(t.value, "--");
            compare(t.detail, "hyprsunset is not running");
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls, []);
        }

        // Location (#431): GeoClue's agent, one switch over every app.
        function locationTile() {
            return tiles().find(t => t.eyebrow === "Location");
        }

        function locationPart(fields) {
            return Object.assign({ installed: true, available: true, enabled: true, inUse: false, error: null }, fields);
        }

        function test_location_is_a_tile_unless_geoclue_is_missing() {
            block.tileNames = ["network", "location", "spend"];
            block.location = locationPart({});
            const t = locationTile();
            verify(t.visible);
            compare(t.glyph, "pin");
            compare(t.value, "On");
            compare(t.detail, "apps may ask");
            verify(!t.connected);
            block.location = locationPart({ inUse: true });
            compare(t.detail, "in use");
            verify(t.connected);
            block.location = locationPart({ enabled: false });
            compare(t.value, "Off");
            compare(t.iconKind, "off");
            compare(t.detail, "apps get no location");
            // Not refused yet, but not registered: why.
            block.location = locationPart({ available: false, error: "agent not whitelisted" });
            compare(t.value, "--");
            compare(t.detail, "agent not whitelisted");
            // No GeoClue on this machine: the next takes its place.
            block.location = locationPart({ installed: false, available: false, error: "GeoClue is not installed" });
            compare(block.shownTiles, ["network", "spend"]);
            verify(!locationTile().visible);
            // strata-core down: "--", as the others.
            block.location = null;
            verify(locationTile().visible);
            compare(locationTile().detail, "no strata-core");
        }

        function test_location_button_toggles_it() {
            block.tileNames = ["network", "location"];
            daemon.calls = [];
            block.location = locationPart({ enabled: true });
            const icon = find(locationTile(), TileIcon, [])[0];
            mouseClick(icon);
            compare(daemon.calls, [["location.set", { enabled: false }]]);
            block.location = locationPart({ enabled: false });
            mouseClick(icon);
            compare(daemon.calls[1], ["location.set", { enabled: true }]);
            // Not registered: nothing to switch.
            block.location = locationPart({ available: false });
            mouseClick(icon);
            compare(daemon.calls.length, 2);
        }

        // The keyboard layout (#439): opt-in, and only with two layouts.
        function keyboardTile() {
            return tiles().find(t => t.eyebrow === "Keyboard");
        }

        function test_keyboard_shows_the_layout_and_switches_it() {
            block.tileNames = ["network", "keyboard", "spend"];
            block.keyboard = { keyboard: "kb", active: 0, name: "English (US)", layouts: [{ code: "us", variant: "", name: "English (US)" }] };
            compare(block.shownTiles, ["network", "spend"]);
            block.keyboard = { keyboard: "kb", active: 1, name: "German", layouts: [{ code: "us", variant: "", name: "English (US)" }, { code: "de", variant: "", name: "German" }] };
            compare(block.shownTiles, ["network", "keyboard", "spend"]);
            const t = keyboardTile();
            verify(t.visible);
            compare(t.glyph, "keyboard");
            compare(t.value, "German");
            compare(t.detail, "de · 2 of 2");
            daemon.calls = [];
            mouseClick(find(t, TileIcon, [])[0]);
            compare(daemon.calls, [["keyboard.setLayout", {}]]);
            block.keyboard = null;
            compare(block.shownTiles, ["network", "spend"]);
        }

        function test_never_more_than_the_limit_and_missing_ones_make_room() {
            block.power = { profiles: profilesPart({}), charge: chargePart({}) };
            block.tileLimit = 4;
            // No Bluetooth: the fifth listed (power mode) takes its place.
            compare(block.shownTiles, ["network", "keep-awake", "spend", "power-mode"]);
            verify(profileTile().visible);
            verify(!chargeTile().visible);
            powerRowShown();
            compare(block.tileRows, [4]);
            // With an adapter, Bluetooth is listed earlier and pushes power
            // mode out.
            bt.present = true;
            compare(block.shownTiles, ["network", "bluetooth", "keep-awake", "spend"]);
            verify(!profileTile().visible);
            verify(tiles().filter(t => t.visible).length <= block.tileLimit);
        }

        function test_no_tiles_leaves_the_sliders() {
            block.tileNames = [];
            tryCompare(block, "height", Theme.sliderHeight);
            verify(tiles().every(t => !t.visible));
        }

        function test_sliders_follow_their_list() {
            block.sliderNames = ["brightness", "volume"];
            verify(!micTile().visible);
            const half = (block.width - Theme.spaceS) / 2;
            compare(brightnessTile().x, 0);
            compare(sliders()[0].x, half + Theme.spaceS);
            compare(sliders()[0].width, half);
            // None: the row is left out and the tiles move up.
            block.sliderNames = [];
            tryCompare(block, "height", Theme.tileHeight);
            verify(sliders().every(v => !v.visible));
        }

        function test_an_open_list_closes_when_its_tile_is_taken_out() {
            block.toggleList("wifi");
            compare(block.openList, "wifi");
            block.tileNames = ["keep-awake", "spend"];
            compare(block.openList, "");
            block.toggleList("output");
            block.sliderNames = ["mic"];
            compare(block.openList, "");
        }

        function test_a_glyph_draws() {
            for (const name of ["wifi", "bt", "bt-off", "mouse", "cup", "moon", "clock", "bolt", "leaf", "gauge", "battery", "battery-full", "battery-limit", "plug"]) {
                glyph.name = name;
                tryVerify(() => {
                    const img = grabImage(canvasHost);
                    for (let x = 0; x < img.width; x++)
                        for (let y = 0; y < img.height; y++)
                            if (img.red(x, y) > 128)
                                return true;
                    return false;
                }, 5000, name);
            }
        }

        // External tiles (#367): the `tiles` part's entries.
        function extTile(key, fields) {
            const [app, id] = key.split("/");
            return Object.assign({ key: key, app: app, id: id, kind: "toggle", label: id, value: "", detail: "", glyph: "", glyphPath: "", icon: "", on: false, enabled: true, level: -1, step: 0.05, progress: -1, busy: false, items: [], itemsTitle: "", nix: false, gone: false, waiting: false }, fields);
        }

        function externalTiles() {
            return tiles().filter(t => t.objectName === "externalTile" && t.visible);
        }

        function externalSliders() {
            return sliders().filter(t => t.objectName === "externalSlider" && t.visible);
        }

        function test_external_names_and_where_they_go() {
            block.external = { server: "owned", requests: [], tiles: [
                    extTile("org.a.A/x", {}),
                    extTile("org.b.B/fan", { kind: "slider", level: 0.4 }),
                    extTile("org.c.C/y", { kind: "button" })
                ] };
            // Named, then the rest in name order where `external` is.
            block.tileNames = ["network", "external:org.c.C/y", "external", "keep-awake"];
            block.sliderNames = ["volume", "external"];
            compare(block.shownTiles, ["network", "external:org.c.C/y", "external:org.a.A/x", "keep-awake"]);
            compare(block.shownSliders, ["volume", "external:org.b.B/fan"]);
            // Without `external`, only the named ones; one not there, or of
            // the other row's kind, drops out quietly.
            block.tileNames = ["network", "external:org.gone.G/z", "external:org.b.B/fan", "external:org.a.A/x"];
            block.sliderNames = ["volume"];
            compare(block.shownTiles, ["network", "external:org.a.A/x"]);
            compare(block.shownSliders, ["volume"]);
            // A tile named in one list is not repeated by the other's
            // `external`.
            block.tileNames = ["external"];
            block.sliderNames = ["external:org.b.B/fan", "external"];
            compare(block.shownTiles, ["external:org.a.A/x", "external:org.c.C/y"]);
            compare(block.shownSliders, ["external:org.b.B/fan"]);
        }

        function test_external_tiles_keep_the_cap_and_rows() {
            const many = [];
            for (let i = 0; i < 6; i++)
                many.push(extTile("org.a.A/t" + i, {}));
            block.external = { server: "owned", requests: [], tiles: many };
            block.tileNames = ["network", "keep-awake", "spend", "external"];
            compare(block.shownTiles.length, 8);
            compare(block.tileRows, [4, 4]);
            block.tileNames = ["network", "keep-awake", "spend", "power-mode", "external"];
            block.external = { server: "owned", requests: [], tiles: many.slice(0, 1) };
            compare(block.shownTiles.length, 4);
            block.external = { server: "owned", requests: [], tiles: many.slice(0, 2) };
            // Five: 3 + 2, never a row of one.
            compare(block.tileRows, [3, 2]);
        }

        function test_an_external_toggle() {
            block.tileNames = ["network", "external"];
            block.external = { server: "owned", requests: [], tiles: [extTile("org.syncthing.Syncthing/sync", { label: "Sync", value: "Paused", detail: "3 folders", glyph: "check" })] };
            powerRowShown();
            const t = externalTiles()[0];
            compare(t.eyebrow, "Sync");
            compare(t.value, "Paused");
            compare(t.detail, "3 folders");
            compare(t.iconKind, "off");
            verify(!t.connected);
            verify(!t.chevron);
            const icon = find(t, TileIcon, [])[0];
            mouseClick(icon);
            compare(daemon.calls, [["tiles.action", { key: "org.syncthing.Syncthing/sync", action: "toggle", value: null }]]);
            // Waiting for the app: a ring, and no second click.
            daemon.calls = [];
            block.external = { server: "owned", requests: [], tiles: [extTile("org.syncthing.Syncthing/sync", { waiting: true })] };
            compare(t.iconKind, "waiting");
            mouseClick(icon);
            compare(daemon.calls, []);
            block.external = { server: "owned", requests: [], tiles: [extTile("org.syncthing.Syncthing/sync", { on: true })] };
            compare(t.iconKind, "on");
            verify(t.connected);
            // Its app left: dimmed, "--", no input.
            block.external = { server: "owned", requests: [], tiles: [extTile("org.syncthing.Syncthing/sync", { on: true, gone: true })] };
            compare(t.value, "--");
            compare(t.detail, "Syncthing closed");
            compare(t.iconKind, "disabled");
            verify(!t.connected);
            verify(t.opacity < 1);
            mouseClick(icon);
            compare(daemon.calls, []);
            // Disabled by the app.
            block.external = { server: "owned", requests: [], tiles: [extTile("org.syncthing.Syncthing/sync", { enabled: false })] };
            compare(t.iconKind, "disabled");
        }

        function test_an_external_menu() {
            block.tileNames = ["network", "external"];
            const rows = [{ id: "docs", label: "Documents", meta: "synced", current: true, glyph: "" }, { id: "music", label: "Music", meta: "12 MB left", current: false, glyph: "note" }];
            block.external = { server: "owned", requests: [], tiles: [extTile("org.a.A/m", { kind: "menu", label: "Sync", items: rows, itemsTitle: "Sync · 2 folders" })] };
            powerRowShown();
            const t = externalTiles()[0];
            verify(t.chevron);
            verify(t.clickable);
            compare(t.iconKind, "label");
            mouseClick(t, t.width / 2, t.height - 4);
            compare(block.openList, "ext:org.a.A/m");
            verify(t.open);
            compare(daemon.calls, [["tiles.action", { key: "org.a.A/m", action: "open", value: true }]]);
            const list = find(block, ListPanel, [])[0];
            tryVerify(() => list.visible && list.height > Theme.rowHeight);
            compare(list.title, "Sync · 2 folders");
            compare(rowsOf(list), ["Documents", "Music"]);
            compare(list.rows.map(r => r.glyph), ["check", "note"]);
            daemon.calls = [];
            mouseClick(find(list, Text, []).find(x => x.text === "Music").parent);
            compare(daemon.calls, [["tiles.action", { key: "org.a.A/m", action: "select", value: "music" }]]);
            // Its rows gone: the list closes, and the app hears it.
            daemon.calls = [];
            block.external = { server: "owned", requests: [], tiles: [extTile("org.a.A/m", { kind: "menu", label: "Sync" })] };
            compare(block.openList, "");
            compare(daemon.calls, [["tiles.action", { key: "org.a.A/m", action: "open", value: false }]]);
            // Closed by hand: the app hears that.
            block.external = { server: "owned", requests: [], tiles: [extTile("org.a.A/m", { kind: "menu", items: rows })] };
            block.toggleList("ext:org.a.A/m");
            daemon.calls = [];
            block.toggleList("ext:org.a.A/m");
            compare(daemon.calls, [["tiles.action", { key: "org.a.A/m", action: "open", value: false }]]);
        }

        function test_an_external_button_and_text() {
            block.tileNames = ["network", "external"];
            block.external = { server: "owned", requests: [], tiles: [
                    extTile("org.a.A/run", { kind: "button", label: "Backup", value: "Run now" }),
                    extTile("org.a.A/info", { kind: "text", label: "Brew", value: "3 updates" })
                ] };
            powerRowShown();
            const run = externalTiles().find(t => t.eyebrow === "Backup");
            const info = externalTiles().find(t => t.eyebrow === "Brew");
            compare(run.eyebrow, "Backup");
            verify(run.clickable);
            mouseClick(run, run.width / 2, run.height - 4);
            compare(daemon.calls, [["tiles.action", { key: "org.a.A/run", action: "press", value: null }]]);
            daemon.calls = [];
            verify(!info.clickable);
            mouseClick(info, info.width / 2, info.height - 4);
            mouseClick(find(info, TileIcon, [])[0]);
            compare(daemon.calls, []);
        }

        // #522: progress fills the tile from the left; none looks as before.
        function test_an_external_tile_with_progress() {
            block.tileNames = ["network", "external"];
            const tile = fields => ({ server: "owned", requests: [], tiles: [extTile("org.a.A/up", Object.assign({ kind: "menu", label: "Updates", value: "142 packages" }, fields))] });
            block.external = tile({});
            powerRowShown();
            const t = externalTiles()[0];
            const fill = findChild(t, "progressFill");
            verify(fill);
            compare(t.progress, -1);
            verify(!fill.visible);
            block.external = tile({ value: "Building 50%", progress: 0.5 });
            compare(t.progress, 0.5);
            tryVerify(() => fill.visible && fill.opacity === 1 && Math.abs(fill.width - t.width / 2) < 1);
            compare(fill.height, t.height);
            // It grows to the next level.
            block.external = tile({ progress: 0.8 });
            tryVerify(() => Math.abs(fill.width - t.width * 0.8) < 1);
            // Disabled by the app: still there, in text3.
            block.external = tile({ progress: 0.8, enabled: false });
            verify(t.progressMuted);
            verify(fill.visible);
            // Cleared: it fades out where it was, not back to the left.
            block.external = tile({ progress: -1 });
            verify(!t.progressMuted);
            verify(Math.abs(fill.width - t.width * 0.8) < 1);
            tryVerify(() => !fill.visible);
            // Hidden, it is back at 0 at once, so the next progress grows
            // from the left.
            compare(fill.level, 0);
            // Its app left: no stale progress.
            block.external = tile({ progress: 0.3 });
            tryVerify(() => fill.visible);
            block.external = tile({ progress: 0.3, gone: true });
            compare(t.progress, -1);
            tryVerify(() => !fill.visible);
        }

        // #532: busy sweeps a band across the tile while the shade is
        // shown; progress wins; reduced motion holds it still, centred.
        function test_an_external_tile_busy() {
            block.tileNames = ["network", "external"];
            const tile = fields => ({ server: "owned", requests: [], tiles: [extTile("org.a.A/build", Object.assign({ kind: "text", label: "Build", value: "Evaluating" }, fields))] });
            block.external = tile({});
            powerRowShown();
            const t = externalTiles()[0];
            const band = findChild(t, "busyBand");
            const fill = findChild(t, "progressFill");
            verify(band);
            try {
                verify(!t.busy);
                verify(!band.visible);
                // Hidden shade: there, but nothing moves.
                block.external = tile({ busy: true });
                verify(t.busy);
                tryVerify(() => band.visible && band.opacity === 1);
                verify(!t.animate);
                verify(!band.sweeping);
                compare(band.phase, 0);
                // Shown: it sweeps, from the left.
                block.shown = true;
                verify(band.sweeping);
                tryVerify(() => band.phase > 0.1);
                // Hidden again: it stops, back at the left.
                block.shown = false;
                verify(!band.sweeping);
                compare(band.phase, 0);
                block.shown = true;
                verify(band.sweeping);
                // Progress wins: the band fades out as the fill comes in.
                block.external = tile({ busy: true, progress: 0.4 });
                tryVerify(() => fill.visible && fill.opacity === 1);
                tryVerify(() => !band.visible);
                verify(!band.sweeping);
                // Cleared while still busy: the band is back.
                block.external = tile({ busy: true, progress: -1 });
                tryVerify(() => band.visible && band.opacity === 1 && band.sweeping);
                // Over the tint, stronger; disabled, in text3.
                const plain = band.peak;
                block.external = tile({ busy: true, on: true, kind: "toggle" });
                tryVerify(() => t.connected);
                verify(band.peak > plain);
                block.external = tile({ busy: true, enabled: false });
                verify(t.progressMuted);
                compare(band.tone, Theme.text3);
                verify(band.visible);
                // Its app left: no stale band.
                block.external = tile({ busy: true, gone: true });
                verify(!t.busy);
                tryVerify(() => !band.visible);
                // Reduced motion: still, in the middle, and wider.
                block.external = tile({ busy: true });
                tryVerify(() => band.visible);
                const span = band.span;
                Theme.reducedMotion = true;
                verify(!band.sweeping);
                compare(band.centre, 0.5);
                verify(band.span > span);
                // Clear at both edges, strongest in the middle.
                compare(band.alphaAt(0.5), 0);
                compare(band.alphaAt(-0.5), 0);
                verify(band.alphaAt(0) > 0);
                // Done: it fades out.
                block.external = tile({ busy: false });
                tryVerify(() => !band.visible);
            } finally {
                Theme.reducedMotion = false;
                block.shown = false;
            }
        }

        function test_an_external_slider() {
            block.sliderNames = ["volume", "external"];
            block.external = { server: "owned", requests: [], tiles: [extTile("org.b.B/fan", { kind: "slider", label: "Fan", detail: "quiet", level: 0.4 })] };
            const f = externalSliders()[0];
            tryVerify(() => f.width > 0);
            compare(f.eyebrow, "Fan");
            compare(f.level, 0.4);
            mouseClick(f, volumeX(f, 0.7), f.height / 2);
            compare(daemon.calls.length, 1);
            compare(daemon.calls[0][0], "tiles.action");
            compare(daemon.calls[0][1].action, "level");
            fuzzyCompare(daemon.calls[0][1].value, 0.7, 0.02);
            // Gone: no level, no input.
            daemon.calls = [];
            block.external = { server: "owned", requests: [], tiles: [extTile("org.b.B/fan", { kind: "slider", label: "Fan", level: 0.4, gone: true })] };
            compare(f.level, -1);
            compare(f.detail, "B closed");
            mouseClick(f, volumeX(f, 0.2), f.height / 2);
            compare(daemon.calls, []);
        }

        function test_tile_requests() {
            const req = (key, fields) => Object.assign({ key: key, app: key.split("/")[0], id: key.split("/")[1], kind: "toggle", label: "Sync", glyph: "", glyphPath: "", icon: "", items: true }, fields);
            block.external = { server: "owned", tiles: [], requests: [req("org.syncthing.Syncthing/sync", {}), req("org.b.B/fan", { kind: "slider", label: "Fan" }), req("org.c.C/z", {})] };
            const rows = () => find(block, TileRequest, []).filter(r => r.visible);
            tryCompare(rows(), "length", 2);
            const [first, second] = rows();
            tryVerify(() => first.width > 0 && second.y > first.y);
            waitForRendering(block);
            const t = texts(first, []);
            verify(t.includes("Syncthing wants a tile: “Sync”"), t);
            verify(t.includes("org.syncthing.Syncthing · toggle with a menu"), t);
            verify(texts(second, []).includes("org.b.B · slider"));
            const button = (r, name) => find(r, Rectangle, []).find(b => b.objectName === name);
            mouseClick(button(first, "allowButton"));
            mouseClick(button(second, "denyButton"));
            compare(daemon.calls, [["tiles.approve", { key: "org.syncthing.Syncthing/sync", allow: true }], ["tiles.approve", { key: "org.b.B/fan", allow: false }]]);
            // A request is never a tile.
            compare(externalTiles(), []);
            block.external = { server: "owned", tiles: [], requests: [] };
            tryCompare(rows(), "length", 0);
        }

        function test_a_path_glyph() {
            glyph.name = "not-a-glyph";
            glyph.path = "M4 4h16v16h-16z";
            verify(!glyph.known);
            glyph.name = "wifi";
            verify(glyph.known);
            glyph.path = "";
        }
    }

    TestCase {
        name: "BluetoothRequests"

        function init() {
            requests.target = "";
            requests.byAddress = {};
            requests.power = "off";
            requests.devices = [];
        }

        function device(state) {
            return { address: "AA:01", connected: state === "connected" || state === "disconnecting", state: state };
        }

        function test_a_toggle_is_pending_until_bluez_answers() {
            verify(requests.requestPower(true));
            compare(requests.pending, "on");
            // Asked again while it turns: nothing.
            verify(!requests.requestPower(false));
            requests.power = "enabling";
            compare(requests.pending, "on");
            requests.power = "on";
            compare(requests.pending, "");
            verify(requests.requestPower(false));
            compare(requests.pending, "off");
            requests.power = "off";
            compare(requests.pending, "");
        }

        function test_turning_by_itself_is_pending() {
            requests.power = "enabling";
            compare(requests.pending, "on");
            verify(!requests.requestPower(false));
            requests.power = "disabling";
            compare(requests.pending, "off");
        }

        function test_a_refused_toggle_snaps_back() {
            requests.requestPower(true);
            requests.power = "enabling";
            requests.power = "off";
            compare(requests.pending, "");
            // Blocked by rfkill: nothing to send.
            requests.power = "blocked";
            verify(!requests.requestPower(true));
            compare(requests.pending, "");
        }

        function test_an_unanswered_toggle_snaps_back() {
            requests.requestPower(true);
            compare(requests.pending, "on");
            tryCompare(requests, "pending", "", 3000);
        }

        function test_a_device_connects() {
            requests.devices = [device("disconnected")];
            verify(requests.requestDevice("AA:01", true));
            compare(requests.status("AA:01"), { pending: "connect", error: "" });
            verify(!requests.requestDevice("AA:01", true));
            requests.devices = [device("connecting")];
            compare(requests.status("AA:01").pending, "connect");
            requests.devices = [device("connected")];
            compare(requests.status("AA:01"), { pending: "", error: "" });
            compare(Object.keys(requests.byAddress), []);
            // And disconnects.
            verify(requests.requestDevice("AA:01", false));
            compare(requests.status("AA:01").pending, "disconnect");
            requests.devices = [device("disconnecting")];
            requests.devices = [device("disconnected")];
            compare(requests.status("AA:01"), { pending: "", error: "" });
        }

        function test_a_failed_connect_shows_until_tried_again() {
            requests.devices = [device("disconnected")];
            requests.requestDevice("AA:01", true);
            requests.devices = [device("connecting")];
            requests.devices = [device("disconnected")];
            compare(requests.status("AA:01"), { pending: "", error: "couldn't connect" });
            // Trying again clears it.
            verify(requests.requestDevice("AA:01", true));
            compare(requests.status("AA:01"), { pending: "connect", error: "" });
            requests.devices = [device("connecting")];
            requests.devices = [device("disconnected")];
            // The overlay hiding clears it.
            requests.clearErrors();
            compare(requests.status("AA:01"), { pending: "", error: "" });
        }

        function test_a_failed_disconnect() {
            requests.devices = [device("connected")];
            requests.requestDevice("AA:01", false);
            requests.devices = [device("disconnecting")];
            requests.devices = [device("connected")];
            compare(requests.status("AA:01"), { pending: "", error: "couldn't disconnect" });
        }

        function test_an_unanswered_connect_fails() {
            requests.devices = [device("disconnected")];
            requests.requestDevice("AA:01", true);
            tryVerify(() => requests.status("AA:01").error === "couldn't connect", 3000);
        }

        function test_a_device_that_goes_away_is_forgotten() {
            requests.devices = [device("disconnected")];
            requests.requestDevice("AA:01", true);
            requests.devices = [];
            compare(Object.keys(requests.byAddress), []);
        }
    }

    BacklightWriter {
        id: writer

        device: "intel_backlight"
        max: 96000
        property var writes: []
        onWrite: (device, raw) => writes.push([device, raw])
    }

    TestCase {
        name: "BacklightLabel"

        function test_a_connector_names_the_display() {
            compare(Backlight.labelFor("intel_backlight", "raw", "card1-eDP-1"), "Built-in display · eDP-1");
            compare(Backlight.labelFor("amdgpu_bl1", "raw", "card0-eDP-2"), "Built-in display · eDP-2");
            compare(Backlight.labelFor("acpi_video0", "firmware", "card0-LVDS-1"), "Built-in display · LVDS-1");
            compare(Backlight.labelFor("panel", "raw", "card0-DSI-1"), "Built-in display · DSI-1");
            // A connector that isn't a panel's is not called built in.
            compare(Backlight.labelFor("ddc", "raw", "card0-DP-3"), "Display · DP-3");
        }

        function test_without_a_connector_known_backlights_are_built_in() {
            // The link points at a PCI device, or isn't there.
            compare(Backlight.labelFor("intel_backlight", "raw", "0000:00:02.0"), "Built-in display");
            compare(Backlight.labelFor("intel_backlight", "", ""), "Built-in display");
            compare(Backlight.labelFor("amdgpu_bl0", "raw", "device"), "Built-in display");
            compare(Backlight.labelFor("nvidia_0", "raw", ""), "Built-in display");
            compare(Backlight.labelFor("acpi_video0", "", ""), "Built-in display");
            compare(Backlight.labelFor("dell_backlight", "firmware", ""), "Built-in display");
        }

        function test_an_unknown_backlight_shows_its_name() {
            compare(Backlight.labelFor("ddcci7", "raw", "7-0037"), "ddcci7");
            compare(Backlight.labelFor("", "", ""), "");
        }
    }

    TestCase {
        name: "BacklightWriter"

        function init() {
            writer.writes = [];
            writer.busy = false;
            writer.pending = -1;
        }

        function test_maps_percent_to_raw_with_a_floor() {
            compare(writer.rawFor(0.5), 48000);
            compare(writer.rawFor(1), 96000);
            compare(writer.rawFor(0.01), 960);
            // Never zero, never over max.
            compare(writer.rawFor(0), 1);
            compare(writer.rawFor(2), 96000);
        }

        function test_one_call_in_flight_and_the_last_value_wins() {
            writer.request(0.5);
            compare(writer.writes, [["intel_backlight", 48000]]);
            writer.request(0.6);
            writer.request(0.7);
            writer.request(0.8);
            compare(writer.writes.length, 1);
            verify(writer.active);
            writer.finished();
            compare(writer.writes, [["intel_backlight", 48000], ["intel_backlight", 76800]]);
            writer.finished();
            compare(writer.writes.length, 2);
            verify(!writer.active);
            // Idle again: the next request goes straight out.
            writer.request(0.1);
            compare(writer.writes.length, 3);
        }

        function test_nothing_without_a_device() {
            writer.device = "";
            writer.request(0.5);
            compare(writer.writes, []);
            writer.device = "intel_backlight";
        }
    }
    // The now-playing card, the block's last row (MediaCard), and the
    // order MediaInfo puts players in (MediaSelection).
    TestCase {
        name: "MediaCard"
        when: windowShown

        readonly property real baseHeight: Theme.sliderHeight + Theme.spaceS + Theme.tileHeight

        function card() {
            return find(block, MediaCard, [])[0];
        }

        // Every descendant of `item` with `objectName` `name`.
        function named(item, name, out) {
            for (const child of item.children) {
                if (child.objectName === name)
                    out.push(child);
                named(child, name, out);
            }
            return out;
        }

        function part(name) {
            return named(card(), name, [])[0];
        }

        function visibleDots() {
            return named(card(), "dot", []).filter(d => d.visible && d.parent.visible);
        }

        // Put `players` on the card and wait for the block to lay it out.
        function showPlayers(players) {
            mediaStub.players = players;
            tryCompare(block, "height", baseHeight + Theme.spaceS + Theme.tileHeight);
        }

        function init() {
            block.shown = false;
            mediaStub.players = [];
            mediaStub.calls = [];
            host.calls = [];
            block.reset();
            tryCompare(block, "height", baseHeight);
        }

        function cleanup() {
            block.shown = false;
            mediaStub.players = [];
            block.reset();
        }

        function test_order() {
            const p = (name, playing, extra) => Object.assign({ name: name, playing: playing, stopped: false }, extra);
            const players = [p("a", false), p("b", true), p("c", true), p("d", false), p("org.mpris.MediaPlayer2.playerctld", true), p("e", false, { stopped: true }), p("f", false), p("g", true)];
            const lastPlayed = { a: 50, b: 10, c: 30, d: 20, f: 60, g: 40 };
            // Playing first, then paused; each most recent first. playerctld
            // and the stopped player are left out.
            compare(Selection.order(players, lastPlayed, {}), ["g", "c", "b", "f", "a", "d"]);
            // A dismissed paused player is left out; a dismissed one that
            // plays again is back.
            compare(Selection.order(players, lastPlayed, { f: true, c: true }), ["g", "c", "b", "a", "d"]);
            // Never stamped: oldest.
            compare(Selection.order([p("x", true), p("y", true)], { y: 1 }, {}), ["y", "x"]);
            verify(Selection.isProxy("org.mpris.MediaPlayer2.playerctld"));
            verify(!Selection.isProxy("org.mpris.MediaPlayer2.spotify"));
        }

        function test_neighbour() {
            compare(Selection.neighbour(["a", "b", "c"], ["a", "c"], "b"), "c");
            compare(Selection.neighbour(["a", "b", "c"], ["a", "b"], "c"), "b");
            compare(Selection.neighbour(["a", "b"], ["z"], "b"), "z");
            compare(Selection.neighbour(["a"], [], "a"), "");
        }

        function test_text_and_art_helpers() {
            compare(Selection.title(mediaPlayer({})), "Midnight City");
            compare(Selection.title(mediaPlayer({ title: "" })), "Spotify");
            compare(Selection.detail(mediaPlayer({})), "M83 · Hurry Up, We're Dreaming");
            compare(Selection.detail(mediaPlayer({ artist: "" })), "Hurry Up, We're Dreaming");
            compare(Selection.detail(mediaPlayer({ artist: "", album: "" })), "");
            verify(Selection.loadableArt("file:///tmp/firefox-mpris/1.png"));
            verify(Selection.loadableArt("https://i.scdn.co/image/ab67"));
            verify(!Selection.loadableArt(""));
            verify(!Selection.loadableArt("data:image/png;base64,AAAA"));
        }

        function test_absent_without_players() {
            verify(!card().visible);
            compare(block.height, baseHeight);
        }

        function test_shown_full_size_while_closed() {
            // Closed, the card snaps: it drops already full size.
            mediaStub.players = [mediaPlayer({})];
            verify(card().visible);
            compare(card().height, Theme.tileHeight);
            tryCompare(block, "height", baseHeight + Theme.spaceS + Theme.tileHeight);
            const shown = texts(card(), []);
            verify(shown.includes("Spotify"), shown);
            verify(shown.includes("Midnight City"), shown);
            verify(shown.includes("M83 · Hurry Up, We're Dreaming"), shown);
            compare(part("playPause").glyph, "pause");
            verify(!part("dismiss").visible);
            compare(visibleDots().length, 0);
        }

        function test_grows_and_shrinks_while_open() {
            block.shown = true;
            mediaStub.players = [mediaPlayer({})];
            // Grows (the gap above it with it) rather than appearing.
            verify(card().reveal < 1);
            tryVerify(() => block.height > baseHeight && block.height < baseHeight + Theme.spaceS + Theme.tileHeight);
            tryCompare(block, "height", baseHeight + Theme.spaceS + Theme.tileHeight);
            mediaStub.players = [];
            // Still there while it shrinks, showing what it showed.
            verify(card().visible);
            compare(part("title").text, "Midnight City");
            tryCompare(card(), "visible", false);
            // The card hides as the height reaches its end, not after: under
            // load the last frame of the height can land a moment later
            // (152.0008 for 152).
            tryCompare(block, "height", baseHeight);
        }

        function test_paused() {
            showPlayers([mediaPlayer({ playing: false })]);
            compare(part("eyebrow").text, "Spotify · Paused");
            compare(part("playPause").glyph, "play");
            compare(part("playPause").kind, "neutral");
            verify(part("dismiss").visible);
            mouseClick(part("dismiss"));
            compare(mediaStub.calls, [["dismiss", "org.mpris.MediaPlayer2.spotify"]]);
        }

        function test_buttons_call_the_player() {
            showPlayers([mediaPlayer({})]);
            mouseClick(part("previous"));
            mouseClick(part("playPause"));
            mouseClick(part("next"));
            const name = "org.mpris.MediaPlayer2.spotify";
            compare(mediaStub.calls, [["previous", name], ["toggle", name], ["next", name]]);
            // Held through a release of the key, as the tiles are.
            compare(host.calls.filter(c => c === "pressed").length, 3);
            compare(host.calls.filter(c => c === "released").length, 3);
        }

        function test_buttons_follow_what_the_player_can_do() {
            showPlayers([mediaPlayer({ canPrevious: false, canNext: false, canToggle: false, canRaise: false })]);
            for (const n of ["previous", "playPause", "next"]) {
                verify(part(n).visible, n);
                verify(!part(n).enabled, n);
            }
            mouseClick(part("previous"));
            mouseClick(part("playPause"));
            mouseClick(part("next"));
            mouseClick(part("title"));
            compare(mediaStub.calls, []);
            compare(host.calls, []);
        }

        function test_raise() {
            showPlayers([mediaPlayer({})]);
            mouseClick(part("title"));
            compare(mediaStub.calls, [["raise", "org.mpris.MediaPlayer2.spotify"]]);
            verify(host.calls.includes("close"));
            mediaStub.calls = [];
            mouseClick(part("art"));
            compare(mediaStub.calls, [["raise", "org.mpris.MediaPlayer2.spotify"]]);
        }

        function test_long_text_elides() {
            mediaStub.players = [mediaPlayer({
                    title: "Symphony No. 9 in D minor, Op. 125 \"Choral\": IV. Presto – Allegro assai – Allegro molto assai – Andante maestoso",
                    artist: "Berliner Philharmoniker, Herbert von Karajan, Gundula Janowitz, Hilde Rössel-Majdan, Waldemar Kmentt, Walter Berry"
                })];
            const title = part("title");
            const detail = part("detail");
            verify(title.truncated);
            verify(detail.truncated);
            // The controls keep their place, right of the text.
            verify(title.mapToItem(card(), title.width, 0).x <= part("previous").mapToItem(card(), 0, 0).x);
        }

        function test_art_placeholder() {
            mediaStub.players = [mediaPlayer({ artUrl: "" })];
            const art = part("art");
            verify(!art.showArt);
            tryCompare(part("placeholder"), "opacity", 1);
            // A file that is not there: still the placeholder.
            ignoreWarning(new RegExp("Cannot open: file:///nonexistent/cover.png"));
            mediaStub.players = [mediaPlayer({ artUrl: "file:///nonexistent/cover.png" })];
            wait(50);
            verify(!art.showArt);
        }

        function test_art_loads_and_stays_across_tracks() {
            // A real image: the glyph canvas, saved.
            const path = Qt.resolvedUrl("cover.png").toString().replace("file://", "");
            grabImage(canvasHost).save(path);
            mediaStub.players = [mediaPlayer({ artUrl: "file://" + path })];
            const art = part("art");
            tryCompare(art, "showArt", true);
            tryCompare(part("placeholder"), "opacity", 0);
            // The next track's art fails to load: the placeholder, not the
            // old art.
            ignoreWarning(new RegExp("Cannot open: file:///nonexistent/next.png"));
            mediaStub.players = [mediaPlayer({ title: "Wait", artUrl: "file:///nonexistent/next.png" })];
            tryCompare(art, "showArt", false);
            // And back: loaded again.
            mediaStub.players = [mediaPlayer({ artUrl: "file://" + path })];
            tryCompare(art, "showArt", true);
        }

        function test_art_with_escapes_in_its_url() {
            // A player sends the path percent-escaped; Image reads it back
            // decoded.
            const path = Qt.resolvedUrl("Sigur Rós cover.png").toString().replace("file://", "");
            grabImage(canvasHost).save(decodeURIComponent(path));
            mediaStub.players = [mediaPlayer({ artUrl: "file://" + encodeURI(decodeURIComponent(path)) })];
            tryCompare(part("art"), "showArt", true);
        }

        function test_art_reloads_for_a_new_track_at_the_same_path() {
            const path = Qt.resolvedUrl("same.png").toString().replace("file://", "");
            grabImage(canvasHost).save(path);
            mediaStub.players = [mediaPlayer({ artUrl: "file://" + path })];
            const art = part("art");
            tryCompare(art, "showArt", true);
            const front = art.front;
            // The next track, its cover written over the same file.
            mediaStub.players = [mediaPlayer({ title: "Wait", artUrl: "file://" + path })];
            tryCompare(art, "front", 1 - front);
            verify(art.showArt);
        }

        function test_another_players_art_starts_from_the_placeholder() {
            const path = Qt.resolvedUrl("spotify.png").toString().replace("file://", "");
            grabImage(canvasHost).save(path);
            mediaStub.players = [mediaPlayer({ artUrl: "file://" + path }), Object.assign({}, firefox, { artUrl: "https://example.invalid/cover.png" })];
            const art = part("art");
            tryCompare(art, "showArt", true);
            // At once, not when Firefox's art fails or arrives.
            card().switchTo(1);
            compare(part("title").text, "Lo-fi beats");
            verify(!art.showArt);
            // A new track of the same player keeps its art meanwhile.
            card().switchTo(0);
            tryCompare(art, "showArt", true);
            mediaStub.players = [mediaPlayer({ title: "Wait", artUrl: "file://" + path + "?next" }), firefox];
            verify(art.showArt);
        }

        function test_switch_by_dot() {
            block.shown = true;
            showPlayers([mediaPlayer({}), firefox]);
            compare(visibleDots().length, 2);
            compare(card().index, 0);
            compare(part("title").text, "Midnight City");
            mouseClick(visibleDots()[1]);
            compare(card().index, 1);
            tryCompare(part("title"), "text", "Lo-fi beats");
            compare(part("eyebrow").text, "Firefox · Paused");
            // Firefox's tab can't skip.
            verify(!part("previous").enabled);
            verify(!part("next").enabled);
            mouseClick(visibleDots()[0]);
            tryCompare(part("title"), "text", "Midnight City");
        }

        function test_switch_by_horizontal_scroll() {
            block.shown = true;
            showPlayers([mediaPlayer({}), firefox]);
            const c = card();
            // Vertical scroll does nothing.
            mouseWheel(c, c.width / 2, Theme.tileHeight / 2, 0, -120);
            compare(c.index, 0);
            // A touchpad's small deltas add up to a notch.
            mouseWheel(c, c.width / 2, Theme.tileHeight / 2, -60, 0);
            compare(c.index, 0);
            mouseWheel(c, c.width / 2, Theme.tileHeight / 2, -60, 0);
            compare(c.index, 1);
            tryCompare(part("title"), "text", "Lo-fi beats");
            // No wrap past the end.
            mouseWheel(c, c.width / 2, Theme.tileHeight / 2, -120, 0);
            compare(c.index, 1);
            mouseWheel(c, c.width / 2, Theme.tileHeight / 2, 120, 0);
            compare(c.index, 0);
            tryCompare(part("title"), "text", "Midnight City");
        }

        function test_holds_the_shown_player_while_open() {
            block.shown = true;
            const spotify = mediaPlayer({});
            showPlayers([spotify, firefox]);
            mouseClick(visibleDots()[1]);
            tryCompare(part("title"), "text", "Lo-fi beats");
            // Firefox starts playing and moves first; another player starts:
            // the card stays on Firefox.
            const vlc = mediaPlayer({ name: "org.mpris.MediaPlayer2.vlc", identity: "VLC", title: "Clip" });
            mediaStub.players = [vlc, Object.assign({}, firefox, { playing: true }), spotify];
            compare(card().viewName, firefox.name);
            compare(card().index, 1);
            compare(visibleDots().length, 3);
            // Firefox goes (dismissed or quit): its neighbour after it.
            mediaStub.players = [vlc, spotify];
            tryCompare(part("title"), "text", "Midnight City");
            // The shade slides away: next time, the first player.
            block.shown = false;
            block.reset();
            compare(part("title").text, "Clip");
        }

        function test_follows_the_first_while_closed() {
            mediaStub.players = [mediaPlayer({}), firefox];
            compare(part("title").text, "Midnight City");
            mediaStub.players = [firefox, mediaPlayer({})];
            compare(part("title").text, "Lo-fi beats");
            // Opening holds what it shows.
            block.shown = true;
            mediaStub.players = [mediaPlayer({}), firefox];
            compare(part("title").text, "Lo-fi beats");
        }
    }
}
