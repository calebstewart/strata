// The lock screen footer's data: counts, and only counts.
//
// This is a stub until the features behind it exist: agents come from the
// Claude Code adapter (#9) and unread notifications from the notification
// server (#5), both reported through strata-core (#3). Until then `available`
// is false and the footer draws nothing.
//
// Contract for whoever fills this in:
//
// - Keep the interface to these four properties, all integers or a bool.
//   The lock screen must never receive notification text, agent names,
//   project names or anything else with content, so do not widen it to
//   objects or strings; a type that cannot carry content cannot leak it.
// - Read-only from the lock screen's side. Nothing shown here is actionable:
//   agents cannot be approved from the lock screen.
// - If the source is unreachable, set `available` false rather than showing
//   stale or zero counts. The lock screen must keep working with strata-core
//   down, so this must never block or fail the lock.
pragma Singleton

import Quickshell
import QtQuick

Singleton {
    readonly property bool available: false
    readonly property int agentsRunning: 0
    readonly property int agentsWaiting: 0
    readonly property int unreadNotifications: 0
}
