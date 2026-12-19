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

    spacing: Theme.spaceS

    Text {
        visible: StrataState.projects.length === 0
        color: Theme.text3
        font: Theme.body
        text: StrataState.connected ? "No projects yet" : "strata-core is not running"
    }

    Repeater {
        model: StrataState.projects

        Rectangle {
            id: row

            required property var modelData
            readonly property color projectColor: Theme.projectColor(modelData.color ?? 0)

            width: root.width
            implicitHeight: Theme.rowHeight
            radius: Theme.radiusRow
            color: modelData.active ? projectColor : Theme.surfaceHigh
            opacity: modelData.open || modelData.active ? 1 : 0.6

            // The project's colour: the whole row when active, a dimmed dot
            // otherwise.
            Rectangle {
                id: dot

                visible: !row.modelData.active
                anchors {
                    left: parent.left
                    leftMargin: Theme.spaceL
                    verticalCenter: parent.verticalCenter
                }
                width: Theme.dotSize
                height: Theme.dotSize
                radius: Theme.radiusPill
                color: row.projectColor
                opacity: Theme.projectDimOpacity
            }

            Text {
                anchors {
                    left: dot.right
                    leftMargin: Theme.spaceS
                    verticalCenter: parent.verticalCenter
                }
                color: modelData.active ? Theme.background : Theme.foreground
                font: Theme.body
                text: modelData.name
            }
            Text {
                anchors {
                    right: parent.right
                    rightMargin: Theme.spaceL
                    verticalCenter: parent.verticalCenter
                }
                color: modelData.active ? Theme.background : Theme.text3
                font: Theme.hint
                text: root.counts(modelData)
            }

            MouseArea {
                anchors.fill: parent
                onClicked: StrataState.call("project.open", { project: String(modelData.id) })
            }
        }
    }
}
