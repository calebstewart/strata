// The overlay's control block beside the clock (#196): volume and brightness
// as wide sliders over a row of Wi-Fi (or the network), Bluetooth and spend.
// Each row divides its width among the tiles in it, so a tile that is absent
// (no backlight) leaves the others the room. A tile whose service is merely
// down (no PipeWire, no NetworkManager) stays, as "--".
//
// The sliders take drag and wheel, the round buttons toggle, and a tile's
// list opens below both rows, as wide as the block (ListPanel), pushing the
// boxes down. One list is open at a time (`openList`): opening another swaps
// them, and opening any pins the shade (`host.pin()`); closing one leaves it
// pinned. The tiles take plain values and call plain functions, so the test
// drives them with a stand-in for SystemInfo and the overlay.
import QtQuick
import ".."

Column {
    id: block

    // SystemInfo, or anything with its properties.
    required property var system
    // The `spend` part, or null before the first one.
    property var spend: null
    // The `projects` part, for the spend bar's hues.
    property var projects: []
    // The overlay (Overlay.qml: pin, interact, pointerPressed,
    // pointerReleased), or null.
    property var host: null

    // The list that is open below the rows: "output", "wifi", or "" for
    // none. #202 adds "bluetooth".
    property string openList: ""

    // Networks are looked for only while their list is open.
    onOpenListChanged: system.wifiScanning = openList === "wifi"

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

    // The open list's footer title and rows (ListPanel), and what a click on
    // a row does.
    readonly property var list: {
        switch (openList) {
        case "output":
            return outputList;
        case "wifi":
            return wifiList;
        default:
            return { title: "", rows: [] };
        }
    }

    function activate(name, row) {
        switch (name) {
        case "output":
            system.setDefaultSink(row.key);
            break;
        case "wifi":
            // The network in use does nothing: no accidental disconnect.
            if (!row.current)
                system.joinWifi(row.key);
            break;
        }
    }

    // The outputs, the default one checked.
    readonly property bool hasOutputList: system.hasVolume && (system.sinks ?? []).length >= 2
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

    // The networks, for a Wi-Fi radio that is on (and not turning off).
    readonly property bool hasWifiList: system.hasNetworkManager && system.hasWifi && system.wifiEnabled && (system.wifiPending ?? "") !== "off"
    // The one in use first (checked, with its signal), then the saved ones
    // (a click joins), then the rest (dimmed: they would need a password);
    // each group by signal.
    readonly property var wifiList: {
        const group = n => n.connected ? 0 : n.saved ? 1 : 2;
        const nets = (system.nearbyNetworks ?? []).slice().sort((a, b) => group(a) - group(b) || b.signal - a.signal || a.name.localeCompare(b.name));
        return {
            title: "Wi-Fi · " + (nets.length === 0 ? "no networks" : nets.length === 1 ? "1 network" : nets.length + " networks"),
            rows: nets.map(n => ({
                        key: n.name,
                        glyph: n.connected ? "check" : n.secure ? "lock" : "wifi",
                        name: n.name,
                        meta: n.connected ? "connected" : n.connecting ? "connecting…" : n.saved ? "saved" : "not saved",
                        bars: n.connected ? signalBars(n.signal) : 0,
                        hoverMeta: !n.connected && n.saved ? "connect" : "",
                        current: n.connected,
                        dim: !n.connected && !n.saved,
                        pending: n.connecting,
                        error: n.connected || n.connecting ? "" : n.error
                    }))
        };
    }

    onHasWifiListChanged: {
        if (!hasWifiList && openList === "wifi")
            closeList();
    }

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

    Row {
        id: sliders

        // The tiles in the row share its width.
        readonly property int shown: Array.prototype.filter.call(children, c => c.visible).length
        readonly property real cellWidth: (width - spacing * Math.max(0, shown - 1)) / Math.max(1, shown)

        width: block.width
        spacing: Theme.spaceS

        SliderTile {
            id: volume

            readonly property bool available: block.system.hasVolume

            width: sliders.cellWidth
            glyph: block.system.muted ? "mute" : "volume"
            iconKind: !available ? "disabled" : block.system.muted ? "off" : "neutral"
            eyebrow: "Volume"
            detail: available ? block.system.sinkName : "no PipeWire"
            level: available ? block.system.volumePercent / 100 : -1
            muted: available && block.system.muted
            host: block.host
            chevron: block.hasOutputList
            open: block.openList === "output"
            // A new level unmutes, so dragging a muted tile brings the
            // sound back.
            onMoved: level => {
                block.system.setVolume(level);
                if (block.system.muted)
                    block.system.setMuted(false);
            }
            onIconClicked: block.system.setMuted(!block.system.muted)
            onChevronClicked: block.toggleList("output")
        }

        // Absent with no backlight (an external monitor only): volume spans
        // the row alone.
        SliderTile {
            id: brightness

            visible: block.system.hasBacklight
            width: sliders.cellWidth
            glyph: "sun"
            eyebrow: "Brightness"
            detail: block.system.backlightName
            host: block.host
            // The panel never goes fully black from here.
            minimum: 0.01
            level: block.system.brightnessPercent >= 0 ? block.system.brightnessPercent / 100 : -1
            onMoved: level => block.system.setBrightness(level)
        }
    }

    Row {
        id: toggles

        // The tiles in the row share its width.
        readonly property int shown: Array.prototype.filter.call(children, c => c.visible).length
        readonly property real cellWidth: (width - spacing * Math.max(0, shown - 1)) / Math.max(1, shown)

        width: block.width
        spacing: Theme.spaceS

        Tile {
            id: networkTile

            width: toggles.cellWidth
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

        // #202 puts the Bluetooth tile here, between the network and spend,
        // visible only with an adapter; the row makes room for it.

        // What agents spent since Monday (the `spend` part): estimated from
        // API list prices, which on a subscription is a measure of usage,
        // not a bill; "est." says so.
        Tile {
            id: spendTile

            width: toggles.cellWidth
            glyph: "coin"
            eyebrow: "Spend · week"
            value: block.spend ? "$" + block.spend.costUsd.toFixed(2) : "--"
            valueColor: block.spend ? Theme.foreground : Theme.text3
            unit: block.spend ? "est." : ""
            detail: block.spend ? "" : "no spend yet"
            shares: block.spendShares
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
}
