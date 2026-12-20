// Bluetooth for the overlay's system tiles (SystemTiles), as plain values:
// the default adapter from Quickshell's BlueZ service, its paired devices,
// and what the tile has asked of them (BluetoothRequests). SystemInfo has
// one as `bluetooth`.
//
// There is no scanning or pairing here: only paired devices are listed, and
// the tile turns the adapter on and off and connects or disconnects them.
import Quickshell
import Quickshell.Bluetooth
import QtQuick

Scope {
    id: root

    // While the overlay is up. A failed connect stays in its row until the
    // overlay hides.
    property bool active: false

    readonly property var adapter: Bluetooth.defaultAdapter
    // False with no adapter: the tile is absent.
    readonly property bool present: adapter !== null
    // "on", "off", "enabling", "disabling" or "blocked" (rfkill), as BlueZ
    // reports it.
    readonly property string power: adapter ? powerName(adapter.state) : "off"
    readonly property bool enabled: power === "on"
    // "on" or "off" while turning on or off; "" otherwise.
    readonly property string pending: requests.pending

    // The paired devices, as BlueZ lists them.
    readonly property var pairedDevices: (adapter?.devices?.values ?? []).filter(d => d && d.paired)
    readonly property var deviceStates: pairedDevices.map(d => ({
                address: d.address,
                name: d.name || d.deviceName || d.address,
                icon: d.icon ?? "",
                connected: d.connected,
                state: stateName(d.state),
                // Percent, or -1 if the device reports none.
                battery: d.batteryAvailable ? Math.round(d.battery * 100) : -1
            }))
    // Each with its request: { address, name, icon, connected, state,
    // battery, pending ("connect", "disconnect" or ""), error }.
    readonly property var devices: deviceStates.map(d => Object.assign({}, d, requests.status(d.address)))

    // Turn the adapter on or off, unless it is already turning.
    function setEnabled(on) {
        if (!adapter || !requests.requestPower(on))
            return;
        // Quickshell keeps the value it last wrote even when BlueZ refused
        // it, and drops a write of the value it holds: after a failed
        // toggle, write the other value first so the retry reaches BlueZ.
        if (adapter.enabled === on)
            adapter.enabled = !on;
        adapter.enabled = on;
    }

    // Connect a paired device, or disconnect a connected one.
    function toggleDevice(address) {
        const d = pairedDevices.find(x => x.address === address);
        if (!d || !enabled)
            return;
        const connect = !d.connected;
        if (!requests.requestDevice(address, connect))
            return;
        if (connect)
            d.connect();
        else
            d.disconnect();
    }

    function powerName(state) {
        switch (state) {
        case BluetoothAdapterState.Enabled:
            return "on";
        case BluetoothAdapterState.Enabling:
            return "enabling";
        case BluetoothAdapterState.Disabling:
            return "disabling";
        case BluetoothAdapterState.Blocked:
            return "blocked";
        default:
            return "off";
        }
    }

    function stateName(state) {
        switch (state) {
        case BluetoothDeviceState.Connected:
            return "connected";
        case BluetoothDeviceState.Connecting:
            return "connecting";
        case BluetoothDeviceState.Disconnecting:
            return "disconnecting";
        default:
            return "disconnected";
        }
    }

    onActiveChanged: {
        if (!active)
            requests.clearErrors();
    }

    BluetoothRequests {
        id: requests

        power: root.power
        devices: root.deviceStates
    }
}
