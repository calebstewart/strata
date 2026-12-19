// The projects from `StrataState.projects`, the focused one highlighted.
// Clicking one opens it (the pointer works without keyboard focus, which the
// overlay never takes).
import QtQuick
import ".."

Column {
    id: root

    function counts(p) {
        const parts = [];
        if (p.terminals > 0)
            parts.push(p.terminals + " term");
        if (p.windows > 0)
            parts.push(p.windows + " win");
        return parts.join(" · ");
    }

    spacing: 6 * Theme.scale

    Text {
        visible: StrataState.projects.length === 0
        color: Theme.subtle
        font.pixelSize: 13 * Theme.scale
        text: StrataState.connected ? "No projects yet" : "strata-core is not running"
    }

    Repeater {
        model: StrataState.projects

        Rectangle {
            required property var modelData

            width: root.width
            implicitHeight: 38 * Theme.scale
            radius: 8 * Theme.scale
            color: modelData.active ? Theme.accent : Theme.surfaceHigh
            opacity: modelData.open || modelData.active ? 1 : 0.6

            Text {
                anchors {
                    left: parent.left
                    leftMargin: 14 * Theme.scale
                    verticalCenter: parent.verticalCenter
                }
                color: modelData.active ? Theme.background : Theme.foreground
                font.pixelSize: 15 * Theme.scale
                text: modelData.name
            }
            Text {
                anchors {
                    right: parent.right
                    rightMargin: 14 * Theme.scale
                    verticalCenter: parent.verticalCenter
                }
                color: modelData.active ? Theme.background : Theme.subtle
                font.pixelSize: 12 * Theme.scale
                font.family: "monospace"
                text: root.counts(modelData)
            }

            MouseArea {
                anchors.fill: parent
                onClicked: StrataState.call("project.open", { project: String(modelData.id) })
            }
        }
    }
}
