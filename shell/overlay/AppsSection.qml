// The Apps box (#561): one chip per app badge (strata-core's `badges`
// part, from the LauncherEntry signal apps send for docks), four to a line
// and at most two lines; past that the last place says "+N more". The
// shade shows it only while there is a badge.
//
// A chip has the app's icon and name (its desktop entry's, for the
// verified app id: nothing the app sent is drawn as text), and its count
// in a pill, in the attention colour while the badge pulses (urgent, and
// approved) and neutral otherwise. A grey dot marks an urgent badge whose
// pulse is not approved. A progress is the track along the chip's bottom
// edge, in the accent, with its percentage. The order is the part's: those
// that pulse first, then by when each appeared (badges.js).
//
// A click focuses the app's window (badges.js activate), or starts the
// app when it has none. A click on "+N more" closes the shade and opens
// the palette's list of every badge (BadgeList, #563).
import Quickshell
import QtQuick
import ".."
import "../badges.js" as Badges

Box {
    id: root

    // The overlay (OverlayWindow's `host`): a press keeps the shade.
    property var host: null

    readonly property int perLine: 4
    readonly property int maxLines: 2
    readonly property var badges: StrataState.connected ? Badges.list(StrataState.parts.badges) : []

    function entryOf(id) {
        return id ? (DesktopEntries.byId(id) ?? DesktopEntries.heuristicLookup(id)) : null;
    }

    function iconOf(app) {
        const entry = entryOf(app);
        return entry?.icon ? Quickshell.iconPath(entry.icon, true) : "";
    }

    function activate(badge) {
        Badges.activate(badge, StrataState.call, entryOf, acted => {
            if (acted)
                root.host?.close();
        });
    }

    // "+N more": the palette lists them all (#563).
    function showAll() {
        root.host?.close();
        BadgeList.show();
    }

    title: "Apps"
    emptyText: "No badges"
    rows: Badges.grid(badges, perLine, maxLines)

    delegate: Row {
        id: line

        required property var modelData

        width: root.listWidth
        height: root.rowHeight
        spacing: Theme.spaceXs

        Repeater {
            model: line.modelData.chips

            Rectangle {
                id: chip

                required property var modelData

                readonly property var badge: modelData.badge ?? null
                readonly property string countText: badge ? Badges.countText(badge.count) : ""
                readonly property string progressText: badge ? Badges.progressText(badge.progress) : ""

                width: (line.width - (root.perLine - 1) * line.spacing) / root.perLine
                height: line.height
                radius: Theme.radiusRow
                color: area.containsMouse ? Qt.alpha(Theme.accent, 0.12) : "transparent"

                Image {
                    id: icon

                    visible: !!chip.badge && status === Image.Ready
                    x: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.iconSize
                    height: width
                    sourceSize.width: width
                    sourceSize.height: height
                    source: chip.badge ? root.iconOf(chip.badge.app) : ""
                    fillMode: Image.PreserveAspectFit
                    asynchronous: true
                }
                // No icon: a dot holds its place.
                Rectangle {
                    visible: !!chip.badge && icon.status !== Image.Ready
                    anchors.centerIn: icon
                    width: Theme.dotSize
                    height: width
                    radius: Theme.radiusPill
                    color: Theme.muted
                }

                Text {
                    anchors {
                        left: chip.badge ? icon.right : parent.left
                        leftMargin: Theme.spaceS
                        right: marks.left
                        rightMargin: Theme.spaceXs
                        verticalCenter: parent.verticalCenter
                    }
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    color: chip.badge ? Theme.foreground : Theme.text3
                    font: Theme.hint
                    text: chip.badge ? (chip.badge.name || chip.badge.app) : "+" + chip.modelData.more + " more"
                }

                Row {
                    id: marks

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.spaceXs

                    Text {
                        visible: chip.progressText !== ""
                        anchors.verticalCenter: parent.verticalCenter
                        color: Theme.text2
                        font: Theme.hint
                        text: chip.progressText
                    }

                    // The count pill.
                    Rectangle {
                        visible: chip.countText !== ""
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(height, count.implicitWidth + 2 * Theme.spaceXs)
                        height: count.implicitHeight + Theme.spaceXs / 2
                        radius: Theme.radiusPill
                        color: chip.badge?.pulse ? Theme.attention : Theme.muted

                        Text {
                            id: count

                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            color: chip.badge?.pulse ? Theme.background : Theme.foreground
                            font: Theme.hint
                            text: chip.countText
                        }
                    }

                    // Urgent, its pulse not approved (yet).
                    Rectangle {
                        visible: !!chip.badge && chip.badge.urgent === true && chip.badge.pulse !== true
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: width
                        radius: Theme.radiusPill
                        color: Theme.subtle
                    }
                }

                // The progress, along the bottom edge.
                Rectangle {
                    visible: chip.progressText !== ""
                    anchors {
                        left: parent.left
                        right: parent.right
                        bottom: parent.bottom
                        leftMargin: Theme.spaceS
                        rightMargin: Theme.spaceS
                    }
                    height: Theme.trackHeight
                    radius: Theme.radiusPill
                    color: Qt.alpha(Theme.muted, 0.6)

                    Rectangle {
                        width: parent.width * Math.max(0, Math.min(1, chip.badge?.progress ?? 0))
                        height: parent.height
                        radius: Theme.radiusPill
                        color: Theme.accent
                    }
                }

                MouseArea {
                    id: area

                    z: -1
                    anchors.fill: parent
                    enabled: !!chip.badge || !!chip.modelData.more
                    hoverEnabled: true
                    onPressed: root.host?.interact()
                    onClicked: chip.badge ? root.activate(chip.badge) : root.showAll()
                }
            }
        }
    }
}
