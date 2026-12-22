// The agent host's chip: shown while the host runs another build than
// strata-core expects (the agentHost part, crates/strata-core/src/agents/
// upgrade.rs). The agent window puts it at the right end of its tab bar,
// and the inbox in its header.
//
//   ◜ host restarts when idle   stale: quiet, it clears by itself
//   ● host update failed        restarting it did not help (`gaveUp`)
//
// `compact` (the tab bar, when its tabs overflow) folds the stale chip to
// its Spinner alone, and the failed one to "● update failed": that one
// keeps a label, since it is when you have to act. A click asks for the
// popover (HostPopover), and so does a hover while the label is hidden.
import QtQuick
import ".."

Rectangle {
    id: chip

    readonly property var host: StrataState.parts.agentHost ?? null
    readonly property bool stale: !!host && host.stale === true
    readonly property bool gaveUp: stale && host.gaveUp === true
    property bool compact: false
    // Its popover is open: drawn pressed.
    property bool active: false
    readonly property bool hovered: area.containsMouse
    // Only the Spinner shows: a hover tells what it means.
    readonly property bool iconOnly: compact && !gaveUp
    // Its width with its full label, whatever `compact` is: what the tab bar
    // measures against to decide `compact`.
    readonly property real fullWidth: 2 * Theme.spaceS + mark.width + Theme.spaceXs + fullMetrics.advanceWidth

    signal clicked

    readonly property string fullLabel: gaveUp ? "host update failed" : "host restarts when idle"
    readonly property string label: !compact ? fullLabel : gaveUp ? "update failed" : ""

    Accessible.role: Accessible.Button
    Accessible.name: host?.notice ?? ""

    visible: stale
    implicitWidth: iconOnly ? implicitHeight + Theme.spaceXs : 2 * Theme.spaceS + mark.width + Theme.spaceXs + text.implicitWidth
    implicitHeight: text.implicitHeight + Theme.spaceXs
    width: implicitWidth
    height: implicitHeight
    radius: Theme.radiusChip
    color: gaveUp ? Qt.alpha(Theme.error, hovered || active ? 0.22 : 0.12) : hovered || active ? Theme.surfaceHigh : "transparent"
    border.width: Theme.hairline
    border.color: gaveUp ? Theme.error : Theme.surfaceHigh

    TextMetrics {
        id: fullMetrics

        font: Theme.hint
        text: chip.fullLabel
    }

    Item {
        id: mark

        x: chip.iconOnly ? (chip.width - width) / 2 : Theme.spaceS
        anchors.verticalCenter: parent.verticalCenter
        width: spin.implicitWidth
        height: spin.implicitHeight

        Spinner {
            id: spin

            anchors.centerIn: parent
            visible: !chip.gaveUp
            running: chip.visible && !chip.gaveUp
            color: chip.hovered || chip.active ? Theme.foreground : Theme.text3
        }

        Rectangle {
            visible: chip.gaveUp
            anchors.centerIn: parent
            width: Theme.dotSize
            height: Theme.dotSize
            radius: Theme.radiusPill
            color: Theme.error
        }
    }

    Text {
        id: text

        visible: !chip.iconOnly
        anchors.left: mark.right
        anchors.leftMargin: Theme.spaceXs
        anchors.verticalCenter: parent.verticalCenter
        textFormat: Text.PlainText
        text: chip.label
        color: chip.gaveUp ? Theme.error : chip.hovered || chip.active ? Theme.foreground : Theme.text3
        font: Theme.hint
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.clicked()
    }
}
