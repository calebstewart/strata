// The "In the background" box (#297): the apps the portal frontend lists
// as running with no window (the `background` part, docs/protocol.md), each
// with its status message and a Stop button. The shade shows it only while
// there is one. Stop ends that instance (`background.stop`), and the row
// says "Stopping…" until the frontend drops it; it leaves the app's
// permission alone.
import Quickshell
import QtQuick
import ".."
import "../agents"
import "../portal/background.js" as Background

Box {
    id: root

    // The overlay (OverlayWindow's `host`): a press keeps the shade.
    property var host: null

    title: "In the background"
    emptyText: "Nothing in the background"
    rows: Background.apps(StrataState.parts.background, StrataState.connected)

    delegate: Item {
        id: line

        required property var modelData

        readonly property var entry: DesktopEntries.byId(modelData.appId) ?? DesktopEntries.heuristicLookup(modelData.appId)
        readonly property string name: entry?.name || modelData.appId || "An app"

        width: root.listWidth
        height: root.rowHeight

        Image {
            id: icon

            anchors.verticalCenter: parent.verticalCenter
            width: Theme.iconSize
            height: width
            sourceSize.width: width
            sourceSize.height: height
            source: line.entry?.icon ? Quickshell.iconPath(line.entry.icon, true) : ""
            fillMode: Image.PreserveAspectFit
            asynchronous: true
            visible: status === Image.Ready
        }
        // No icon: a dot holds its place.
        Rectangle {
            visible: icon.status !== Image.Ready
            anchors.centerIn: icon
            width: Theme.dotSize
            height: width
            radius: Theme.radiusPill
            color: Theme.muted
        }

        Text {
            anchors {
                left: icon.right
                leftMargin: Theme.spaceS
                right: stop.left
                rightMargin: Theme.spaceS
                verticalCenter: parent.verticalCenter
            }
            textFormat: Text.PlainText
            elide: Text.ElideRight
            maximumLineCount: 1
            color: Theme.foreground
            font: Theme.hint
            text: Background.line(line.name, line.modelData.message)
        }

        ChatButton {
            id: stop

            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            label: line.modelData.stopping ? "Stopping…" : "Stop"
            tone: Theme.error
            tinted: true
            available: !line.modelData.stopping
            onClicked: {
                root.host?.interact();
                StrataState.call("background.stop", { instance: line.modelData.instance }, err => {
                    if (err)
                        console.warn("strata: background.stop failed:", JSON.stringify(err));
                });
            }
        }
    }
}
