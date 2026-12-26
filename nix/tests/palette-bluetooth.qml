// The palette's "Pair a Bluetooth device…" mode (shell/palette/
// bluetooth.js, #438); run by nix/tests/palette-bluetooth.nix. The devices
// are synthetic, shaped as BluetoothInfo's `nearbyDevices`.
import QtQuick
import QtTest
import "../palette/bluetooth.js" as Bt

TestCase {
    name: "PaletteBluetooth"

    readonly property var headset: ({ address: "AA:00:00:00:00:02", name: "WH-1000XM5", icon: "audio-headset" })
    readonly property var keys: ({ address: "AA:00:00:00:00:03", name: "MX Keys", icon: "input-keyboard" })
    readonly property var nameless: ({ address: "AA:00:00:00:00:01", name: "", icon: "" })
    readonly property var jabra: ({ address: "AA:00:00:00:00:04", name: "Jabra Elite", icon: "audio-headphones" })

    // Named devices first, by name; the nameless by address, last.
    function test_rows() {
        const list = Bt.entries([nameless, keys, headset, jabra], null, {}, { "audio-headset": "file:///h.png" });
        compare(list.map(e => e.label), ["Jabra Elite", "MX Keys", "WH-1000XM5", "AA:00:00:00:00:01"]);
        compare(list.map(e => e.kind), ["Headset", "Keyboard", "Headset", "Device"]);
        compare(list[2].key, "bt:AA:00:00:00:00:02");
        compare(list[2].pairDevice, "AA:00:00:00:00:02");
        compare(list[2].icon, "file:///h.png");
        compare(list[1].icon, "");
        compare(list[1].glyph, "⌨");
        compare(list[0].hint, "Enter to pair");
        compare(list[3].hint, "No name");
        verify(list[3].extra.indexOf("AA:00:00:00:00:01") >= 0);
        compare(Bt.entries(null, null, {}, {}), []);
    }

    // The device being paired comes first and says so; the others say
    // nothing meanwhile. A failure stays on its row, marked.
    function test_pairing_and_failures() {
        const errors = { "AA:00:00:00:00:04": "Rejected by the device" };
        let list = Bt.entries([keys, headset, jabra], { address: headset.address }, errors, {});
        compare(list.map(e => e.label), ["WH-1000XM5", "Jabra Elite", "MX Keys"]);
        compare(list[0].hint, "Pairing…");
        compare(list[1].hint, "Failed: Rejected by the device");
        verify(list[1].failed);
        compare(list[2].hint, "");
        verify(!list[2].failed);
        list = Bt.entries([jabra], null, errors, {});
        compare(list[0].hint, "Failed: Rejected by the device");
    }

    function test_kinds() {
        compare(Bt.kindLabel("audio-card"), "Speaker");
        compare(Bt.kindLabel("input-mouse"), "Mouse");
        compare(Bt.kindLabel("input-gaming"), "Gamepad");
        compare(Bt.kindLabel("phone"), "Phone");
        compare(Bt.kindLabel("computer"), "Computer");
        compare(Bt.kindLabel(undefined), "Device");
    }

    function test_empty_and_keys() {
        compare(Bt.emptyText({ enabled: false, agent: "registered", query: "" }), "Bluetooth is off");
        compare(Bt.emptyText({ enabled: true, agent: "unavailable", query: "" }), "strata cannot pair: its Bluetooth agent is not registered");
        compare(Bt.emptyText({ enabled: true, agent: "registered", query: "x" }), "No matches");
        compare(Bt.emptyText({ enabled: true, agent: "registered", query: "" }), "Scanning… Put the device in pairing mode");
        compare(Bt.keys({ pairing: true, rows: 3, from: "palette" }), "Esc cancel pairing");
        compare(Bt.keys({ pairing: false, rows: 3, from: "palette" }), "↑↓ choose  -  Enter pair  -  Esc back");
        compare(Bt.keys({ pairing: false, rows: 0, from: "bind" }), "Esc close");
    }

    // A pairing called off with Esc leaves no error on its row.
    function test_failure() {
        compare(Bt.failure({ message: "Rejected by the device" }, false), "Rejected by the device");
        compare(Bt.failure({ message: "Cancelled" }, true), "");
        compare(Bt.failure(null, false), "Pairing failed");
    }
}
