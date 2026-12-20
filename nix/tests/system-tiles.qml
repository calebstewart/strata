// The overlay's system tiles (shell/overlay/SystemTiles.qml); run by
// nix/tests/system-tiles.nix. `sys` stands in for SystemInfo; nothing reads
// real hardware or services.
import QtQuick
import QtTest
import "../overlay"
import ".."

Rectangle {
    width: 1000
    height: 300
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
        property bool wiredConnected: false
        property string wiredInterface: ""
        property int wiredSpeed: 0
        property bool hasVolume: true
        property int volumePercent: 62
        property bool muted: false
        property string sinkName: "Speakers"
        property bool hasBacklight: true
        property string backlightName: "intel_backlight"
        property int brightnessPercent: 40
    }

    SystemTiles {
        id: block

        width: 800
        system: sys
        projects: [
            { id: 1, name: "strata", color: 0 },
            { id: 2, name: "stewos", color: 1 }
        ]
    }

    Item {
        id: canvasHost

        width: Theme.iconSize * 2
        height: Theme.iconSize * 2
        y: 250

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

    function tiles() {
        return find(block, Tile, []);
    }

    function network() {
        return tiles()[0];
    }

    function spendTile() {
        return tiles()[1];
    }

    TestCase {
        name: "SystemTiles"
        when: windowShown

        function init() {
            sys.hasNetworkManager = true;
            sys.hasWifi = true;
            sys.wifiEnabled = true;
            sys.wifiConnected = true;
            sys.wiredConnected = false;
            sys.wiredInterface = "";
            sys.wiredSpeed = 0;
            sys.hasVolume = true;
            sys.muted = false;
            sys.hasBacklight = true;
            sys.brightnessPercent = 40;
            block.spend = null;
        }

        function test_two_rows_beside_the_clock() {
            compare(block.height, Theme.sliderHeight + Theme.spaceS + Theme.tileHeight);
            const [volume, brightness] = sliders();
            compare(volume.width, (block.width - Theme.spaceS) / 2);
            compare(brightness.width, volume.width);
            compare(network().width, volume.width);
            compare(spendTile().width, volume.width);
        }

        function test_wifi_connected_is_tinted_with_its_signal_and_band() {
            const t = network();
            compare(texts(t, []), ["Wi-Fi", "Home-5G", "5 GHz"]);
            verify(t.connected);
            compare(t.iconKind, "on");
            compare(t.glyph, "wifi");
            compare(t.bars, 3);
            verify(!t.chevron);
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
            compare(texts(t, []), ["Wi-Fi", "Off"]);
            compare(t.iconKind, "off");
            compare(t.glyph, "wifi-off");
            compare(t.valueColor, Theme.text3);
            verify(!t.connected);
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
            // No Wi-Fi device: no button, the link speed instead.
            sys.hasWifi = false;
            compare(texts(t, []), ["Network", "Wired", "enp3s0 · 1 Gb/s"]);
            compare(t.iconKind, "label");
            compare(t.glyph, "wired");
            sys.wiredSpeed = 100;
            compare(texts(t, [])[2], "enp3s0 · 100 Mb/s");
        }

        function test_no_network_manager_is_disabled() {
            sys.hasNetworkManager = false;
            const t = network();
            compare(texts(t, []), ["Network", "--", "no NetworkManager"]);
            compare(t.iconKind, "disabled");
            verify(!t.connected);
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
            sys.hasVolume = false;
            const v = sliders()[0];
            verify(v.visible);
            compare(texts(v, []), ["Volume", " · no PipeWire", "--"]);
            compare(v.iconKind, "disabled");
            compare(v.fillWidth, 0);
        }

        function test_brightness_is_a_label_and_absent_without_a_backlight() {
            const b = sliders()[1];
            compare(texts(b, []), ["Brightness", " · intel_backlight", "40%"]);
            compare(b.iconKind, "label");
            sys.hasBacklight = false;
            verify(!b.visible);
            // Volume spans the row alone.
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

        function test_a_chevron_only_when_asked() {
            const t = network();
            const v = sliders()[0];
            const chevrons = () => find(block, Glyph, []).filter(g => g.name === "chevron" && g.visible);
            compare(chevrons().length, 0);
            t.chevron = true;
            v.chevron = true;
            compare(chevrons().length, 2);
            t.chevron = false;
            v.chevron = false;
        }

        function test_a_glyph_draws() {
            tryVerify(() => {
                const img = grabImage(canvasHost);
                for (let x = 0; x < img.width; x++)
                    for (let y = 0; y < img.height; y++)
                        if (img.red(x, y) > 128)
                            return true;
                return false;
            });
        }
    }
}
