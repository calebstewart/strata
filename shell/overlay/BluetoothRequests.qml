// What the Bluetooth tile asked of BlueZ and has not heard back about
// (BluetoothInfo): turning the adapter on or off, and connecting or
// disconnecting a paired device. It reads only plain values, so the test
// drives it without BlueZ.
//
// A toggle is pending from the click until the adapter reports the state
// asked for. Quickshell sets the adapter's `enabled` at once, before BlueZ
// has done anything, so only its `state` (BlueZ's PowerState) counts. A
// toggle that BlueZ refuses (rfkill, or a state that goes back) or never
// answers stops being pending, and the tile snaps back.
//
// A device request is pending until the device is connected (or
// disconnected) as asked. Quickshell marks the device connecting (or
// disconnecting) when it sends the call and puts the state back when the
// call fails, so a request whose device has been through that state and
// settled the other way failed; so did one with no answer in
// `deviceTimeout`. The failure stays in the device's row until the next
// request for it, or until the overlay hides (`clearErrors`).
import QtQuick

QtObject {
    id: requests

    // The adapter as BlueZ reports it: "on", "off", "enabling",
    // "disabling" or "blocked" (rfkill).
    property string power: "off"
    // The paired devices: [{ address, connected, state }], where `state` is
    // "connected", "disconnected", "connecting" or "disconnecting".
    property var devices: []

    // How long BlueZ may take before a request counts as unanswered, in ms.
    property int powerTimeout: 10000
    property int deviceTimeout: 30000

    // The toggle asked for: "on", "off", or "" for none.
    property string target: ""
    property bool targetSeen: false
    property real targetSince: 0

    // "on" or "off" while the adapter is turning on or off, whether the tile
    // asked or something else did; "" otherwise.
    readonly property string pending: target !== "" ? target : power === "enabling" ? "on" : power === "disabling" ? "off" : ""

    // Device requests by address: { connect, seen, since, error }. Replaced,
    // never changed in place, so bindings on it update.
    property var byAddress: ({})

    // Ask to turn the adapter on or off. False if nothing should be sent:
    // a toggle is already pending, or BlueZ has already settled it (on
    // already, or blocked).
    function requestPower(on) {
        if (pending !== "")
            return false;
        target = on ? "on" : "off";
        targetSeen = false;
        targetSince = Date.now();
        settle();
        return target !== "";
    }

    // Ask to connect (or disconnect) a device. False if one is already
    // pending for it.
    function requestDevice(address, connect) {
        if (status(address).pending !== "")
            return false;
        const next = Object.assign({}, byAddress);
        next[address] = { connect: connect, seen: false, since: Date.now(), error: "" };
        byAddress = next;
        settle();
        return true;
    }

    // A device's request: { pending: "connect", "disconnect" or "", error }.
    function status(address) {
        const r = byAddress[address];
        if (!r)
            return { pending: "", error: "" };
        return { pending: r.error ? "" : r.connect ? "connect" : "disconnect", error: r.error };
    }

    function clearErrors() {
        const next = {};
        for (const a in byAddress)
            if (!byAddress[a].error)
                next[a] = byAddress[a];
        byAddress = next;
    }

    // Resolve what BlueZ has answered, and what it has taken too long to.
    function settle() {
        const now = Date.now();
        if (target !== "") {
            const on = target === "on";
            if (power === (on ? "enabling" : "disabling"))
                targetSeen = true;
            else if (power === target || power === "blocked" || targetSeen || now - targetSince > powerTimeout)
                target = "";
        }

        let changed = false;
        const next = {};
        for (const a in byAddress) {
            const r = byAddress[a];
            const d = (devices ?? []).find(x => x.address === a);
            if (!d) {
                changed = true;
                continue;
            }
            if (r.error) {
                next[a] = r;
                continue;
            }
            if (d.state === (r.connect ? "connecting" : "disconnecting")) {
                if (!r.seen) {
                    changed = true;
                    next[a] = Object.assign({}, r, { seen: true });
                } else {
                    next[a] = r;
                }
            } else if (d.connected === r.connect && d.state === (r.connect ? "connected" : "disconnected")) {
                changed = true;
            } else if (r.seen || now - r.since > deviceTimeout) {
                changed = true;
                next[a] = Object.assign({}, r, { error: r.connect ? "couldn't connect" : "couldn't disconnect" });
            } else {
                next[a] = r;
            }
        }
        if (changed)
            byAddress = next;
    }

    onPowerChanged: settle()
    onDevicesChanged: settle()

    // Checks for requests that have gone unanswered.
    readonly property Timer watchdog: Timer {
        interval: 500
        repeat: true
        running: requests.target !== "" || Object.keys(requests.byAddress).some(a => !requests.byAddress[a].error)
        onTriggered: requests.settle()
    }
}
