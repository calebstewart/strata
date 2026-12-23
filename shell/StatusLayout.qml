// Where each status line segment sits along the line, as plain numbers.
//
// Left to right: the project slots, then the unread, agent, battery and
// capture segments. The fixed segments take a share of the width each and are
// flush right; project slots share what is left. Absent segments take no
// space, and neighbours are `gap` apart. Nothing overlaps.
//
// It draws nothing, so the status line uses it to place its rectangles and
// anything that should line up with the line (the overlay's tabs) can
// instantiate one with the same inputs and read the same x and width.
import QtQuick

QtObject {
    // Inputs.
    property real totalWidth: 0
    property real gap: 0
    property int projectCount: 0
    property bool showUnread: false
    property bool showAgent: false
    property bool showBattery: false
    property bool showCapture: false
    // Width of each fixed segment, as a share of totalWidth.
    property real fixedShare: 0.1

    // Outputs. A segment's x and width; width is 0 when it is absent.
    readonly property int fixedCount: (showUnread ? 1 : 0) + (showAgent ? 1 : 0) + (showBattery ? 1 : 0) + (showCapture ? 1 : 0)
    readonly property real fixedWidth: totalWidth * fixedShare
    readonly property real projectWidth: projectCount > 0 ? Math.max(0, (totalWidth - fixedCount * fixedWidth - (projectCount + fixedCount - 1) * gap) / projectCount) : 0

    // x of project slot `i` (all of width projectWidth).
    function projectX(i) {
        return i * (projectWidth + gap);
    }

    // Fixed segments in order after the projects: the slot index counts
    // only those shown.
    readonly property real fixedStart: totalWidth - fixedCount * fixedWidth - Math.max(0, fixedCount - 1) * gap
    readonly property real unreadX: fixedStart
    readonly property real agentX: fixedStart + (showUnread ? fixedWidth + gap : 0)
    readonly property real batteryX: agentX + (showAgent ? fixedWidth + gap : 0)
    readonly property real captureX: batteryX + (showBattery ? fixedWidth + gap : 0)
    readonly property real unreadWidth: showUnread ? fixedWidth : 0
    readonly property real agentWidth: showAgent ? fixedWidth : 0
    readonly property real batteryWidth: showBattery ? fixedWidth : 0
    readonly property real captureWidth: showCapture ? fixedWidth : 0
}
