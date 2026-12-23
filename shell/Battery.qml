pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// The battery, read once for every surface that shows it (the status line and
// the overlay), so they cannot disagree about the charge or when it is low.
//
// Thresholds: warn below 20%, critical below 10%, ok while charging.
import Quickshell
import Quickshell.Services.UPower
import QtQuick

Singleton {
    id: root

    readonly property real warnBelow: 0.2
    readonly property real criticalBelow: 0.1

    readonly property var device: UPower.displayDevice
    readonly property bool present: device !== null && device.ready && device.isPresent
    // Charge as 0..1; 0 with no battery. UPower reports 0..100 (some
    // versions 0..1), hence the guard.
    readonly property real charge: present ? Math.max(0, Math.min(1, device.percentage > 1 ? device.percentage / 100 : device.percentage)) : 0
    // -1 when there is no battery (a desktop).
    readonly property int percent: present ? Math.round(100 * charge) : -1
    readonly property bool full: present && device.state === UPowerDeviceState.FullyCharged
    readonly property bool charging: present && (device.state === UPowerDeviceState.Charging || device.state === UPowerDeviceState.PendingCharge)
    // Taking charge now (UPower's charging, not pending charge).
    readonly property bool chargingNow: present && device.state === UPowerDeviceState.Charging
    // UPower knows the state. The display device passes through Unknown
    // while it recomputes, when it is neither charging nor full: the
    // charging pill ignores those readings.
    readonly property bool known: present && device.state !== UPowerDeviceState.Unknown
    // Plugged in: the AC adapter is online (UPower's OnBattery is false).
    // Not from the battery's state alone: above the charge limit (#244) a
    // plugged-in battery is neither charging nor full, and may even read
    // as discharging. Charging or full count too, should UPower lack the
    // adapter.
    readonly property bool pluggedIn: present && (!UPower.onBattery || charging || full)
    readonly property bool low: present && !pluggedIn && charge < warnBelow
    readonly property bool critical: present && !pluggedIn && charge < criticalBelow

    // ok while plugged in, error when critical, warn when low, else `normal`.
    function color(normal) {
        return pluggedIn ? Theme.ok : critical ? Theme.error : low ? Theme.warn : normal;
    }
}
