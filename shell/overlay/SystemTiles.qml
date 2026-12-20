// The overlay's control block beside the clock (#196): volume and brightness
// as wide sliders over a row of Wi-Fi (or the network), Bluetooth and spend.
// Each row divides its width among the tiles in it, so a tile that is absent
// (no backlight) leaves the others the room. A tile whose service is merely
// down (no PipeWire, no NetworkManager) stays, as "--".
//
// Display only for now: the issues after #197 add the pointer (drag, wheel,
// toggles) and the lists. The tiles take plain values, so the test drives
// them with a stand-in for SystemInfo.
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

    // The network tile, from the most to the least connected state.
    readonly property var network: {
        const s = system;
        if (!s.hasNetworkManager)
            return { eyebrow: "Network", glyph: "wifi", iconKind: "disabled", value: "--", valueColor: Theme.text3, detail: "no NetworkManager" };
        if (s.wifiConnected)
            return { eyebrow: "Wi-Fi", glyph: "wifi", iconKind: "on", value: s.wifiName, connected: true, bars: signalBars(s.wifiSignal), detail: s.wifiBand };
        if (s.wiredConnected) {
            const wifiOff = s.hasWifi && !s.wifiEnabled;
            const extra = wifiOff ? "Wi-Fi off" : linkSpeed(s.wiredSpeed);
            return {
                eyebrow: "Network",
                glyph: !s.hasWifi ? "wired" : s.wifiEnabled ? "wifi" : "wifi-off",
                iconKind: !s.hasWifi ? "label" : s.wifiEnabled ? "on" : "off",
                value: "Wired",
                connected: true,
                detail: [s.wiredInterface, extra].filter(x => x).join(" · ")
            };
        }
        if (s.hasWifi && s.wifiEnabled) {
            const n = s.wifiNearby;
            return { eyebrow: "Wi-Fi", glyph: "wifi", iconKind: "on", value: "Not connected", valueColor: Theme.text2, detail: n === 0 ? "no networks nearby" : n === 1 ? "1 network nearby" : n + " networks nearby" };
        }
        if (s.hasWifi)
            return { eyebrow: "Wi-Fi", glyph: "wifi-off", iconKind: "off", value: "Off", valueColor: Theme.text3, detail: "" };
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
            level: block.system.brightnessPercent >= 0 ? block.system.brightnessPercent / 100 : -1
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
}
