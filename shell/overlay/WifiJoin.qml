pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Joining a Wi-Fi network through the palette (#432), and who wants the
// Wi-Fi device scanning.
//
//   WifiJoin.show({ ssid: "Café Lumen" })   // straight to its join
//   WifiJoin.show({ other: true })          // a hidden network's name
//   WifiJoin.show({})                       // the list of networks
//
// The shade's list has no palette of its own to open, and the palette is
// no singleton, so the shade asks here and the palette (Palette.qml,
// `listingWifi`) answers.
//
// Scanning: the shade's list and the palette's both want the networks
// current while they are up. Two Bindings on the device's scannerEnabled
// would overwrite each other, so each SystemInfo says here whether it
// wants a scan (`want`), and the one Binding below scans while any does.
import Quickshell
import Quickshell.Networking
import QtQuick

Singleton {
    id: root

    signal joinWanted(var target)

    function show(target) {
        joinWanted(target ?? {});
    }

    // Who wants a scan, by a key of their own.
    property var wanting: ({})
    readonly property bool scanning: Object.keys(wanting).length > 0

    function want(key, on) {
        const next = Object.assign({}, wanting);
        if (on)
            next[key] = true;
        else
            delete next[key];
        wanting = next;
    }

    readonly property var device: (Networking.devices?.values ?? []).find(d => d.type === DeviceType.Wifi) ?? null

    Binding {
        target: root.device
        property: "scannerEnabled"
        value: root.scanning
        when: root.device !== null && Networking.wifiEnabled
    }
}
