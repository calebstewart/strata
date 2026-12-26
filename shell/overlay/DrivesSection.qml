// The "Drives" box (#435): the removable drives plugged in, from
// strata-core's `drives` part, one chip per drive, three to a line
// (drives.js `chips`). The shade shows it only while there is one.
//
// A mounted drive's chip says its free space; a click opens the terminal
// at its mount point (`drives.open`). One not mounted is dimmed; a click
// mounts it (`drives.mount`), or, for a locked one, asks for its
// passphrase in the palette (`drives.unlock`). The ⏏ that shows on hover
// ejects it (`drives.eject`). What became of a call is a notification.
import Quickshell
import QtQuick
import ".."
import "../tray/tray.js" as Tray
import "../palette/drives.js" as Drv

Box {
    id: root

    // The overlay (OverlayWindow's `host`): a press keeps the shade.
    property var host: null

    readonly property int perLine: 3
    readonly property var chips: Drv.chips(StrataState.connected ? (StrataState.parts.drives ?? null) : null)
    readonly property string icon: Quickshell.iconPath("drive-removable-media", true)

    // A click that hands over to the palette (unlock) or a terminal
    // (open) closes the shade; mount and eject leave it, so the chip's
    // change shows.
    function run(c) {
        if (!c)
            return;
        if (c.method === "drives.unlock" || c.method === "drives.open")
            root.host?.close();
        StrataState.call(c.method, c.params, err => {
            if (err)
                console.warn("strata: " + c.method + " failed:", JSON.stringify(err));
        });
    }

    title: "Drives"
    emptyText: "No drives"
    rows: Tray.lines(chips, perLine)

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

                readonly property bool hovered: area.containsMouse || ejectArea.containsMouse
                readonly property bool dim: modelData.state !== "mounted"

                width: (line.width - (root.perLine - 1) * line.spacing) / root.perLine
                height: line.height
                radius: Theme.radiusRow
                color: chip.hovered && chip.modelData.click ? Qt.alpha(Theme.accent, 0.12) : "transparent"

                Image {
                    id: icon

                    x: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.iconSize
                    height: width
                    sourceSize.width: width
                    sourceSize.height: height
                    source: root.icon
                    fillMode: Image.PreserveAspectFit
                    asynchronous: true
                    opacity: chip.dim ? 0.5 : 1
                    visible: status === Image.Ready
                }
                // No icon: a dot holds its place.
                Rectangle {
                    visible: icon.status !== Image.Ready
                    anchors.centerIn: icon
                    width: Theme.dotSize
                    height: width
                    radius: Theme.radiusPill
                    color: chip.dim ? Theme.muted : Theme.accent
                }

                Text {
                    anchors {
                        left: icon.right
                        leftMargin: Theme.spaceS
                        right: eject.visible ? eject.left : parent.right
                        rightMargin: Theme.spaceXs
                        verticalCenter: parent.verticalCenter
                    }
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    color: chip.dim ? Theme.text3 : Theme.foreground
                    font: Theme.hint
                    text: chip.modelData.name + (chip.modelData.text ? " · " + chip.modelData.text : "")
                }

                Text {
                    id: eject

                    visible: chip.hovered && !!chip.modelData.eject
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    color: ejectArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.body
                    text: "⏏"

                    MouseArea {
                        id: ejectArea

                        anchors.fill: parent
                        hoverEnabled: true
                        onPressed: root.host?.interact()
                        onClicked: root.run(chip.modelData.eject)
                    }
                }

                MouseArea {
                    id: area

                    // Under the ⏏, which takes its own clicks.
                    z: -1
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: chip.modelData.click ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onPressed: root.host?.interact()
                    onClicked: root.run(chip.modelData.click)
                }
            }
        }
    }
}
