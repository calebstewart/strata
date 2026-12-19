// Battery and network for the lock screen footer: `78% · Home-5G`.
//
// Both come from Quickshell's own D-Bus clients, as in the overlay
// (shell/overlay/SystemInfo.qml): UPower for the battery, the NetworkManager
// backend for the network. Neither is a dependency of the lock. If UPower or
// NetworkManager is not running, that part is simply left out.
//
// LockSurface loads this file through a Loader, so a Quickshell built
// without these modules costs the footer this text and nothing else.
import Quickshell.Networking
import Quickshell.Services.UPower
import QtQuick

Text {
    id: root

    readonly property var battery: UPower.displayDevice
    readonly property bool hasBattery: battery !== null && battery.ready && battery.isPresent
    readonly property string batteryText: {
        if (!hasBattery)
            return "";
        const percent = Math.round(100 * (battery.percentage > 1 ? battery.percentage / 100 : battery.percentage));
        const charging = battery.state === UPowerDeviceState.Charging || battery.state === UPowerDeviceState.PendingCharge;
        return percent + "%" + (charging ? " charging" : "");
    }

    // The first connected device, by its Wi-Fi network's name. With no
    // devices at all, NetworkManager is not there to ask: say nothing rather
    // than "offline".
    readonly property var devices: Networking.devices?.values ?? []
    readonly property var device: devices.find(d => d.connected) ?? null
    readonly property string networkText: {
        if (devices.length === 0)
            return "";
        if (!device)
            return "offline";
        if (device.type === DeviceType.Wifi) {
            const net = (device.networks?.values ?? []).find(n => n.connected);
            return net ? net.name : "Wi-Fi";
        }
        return "Wired";
    }

    text: [batteryText, networkText].filter(s => s.length > 0).join(" · ")
    color: Theme.text2
    font: Theme.hint
}
