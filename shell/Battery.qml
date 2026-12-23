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
    // Plugged in and not charging: held at the charge limit (#244), or
    // about to charge.
    readonly property bool pending: present && device.state === UPowerDeviceState.PendingCharge
    // UPower knows the state. The display device passes through Unknown
    // while it recomputes, which reads as neither charging nor full, so
    // as unplugged: the charging pill ignores those readings.
    readonly property bool known: present && device.state !== UPowerDeviceState.Unknown
    // Plugged in: charging or full.
    readonly property bool pluggedIn: charging || full
    readonly property bool low: present && !pluggedIn && charge < warnBelow
    readonly property bool critical: present && !pluggedIn && charge < criticalBelow

    // ok while plugged in, error when critical, warn when low, else `normal`.
    function color(normal) {
        return pluggedIn ? Theme.ok : critical ? Theme.error : low ? Theme.warn : normal;
    }
}
