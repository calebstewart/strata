// The desktop's projects (#403), on Home: every project, open ones first,
// then the most recently opened, each in its colour with its agents and
// time today. A click opens it.
import QtQuick
import ".."
import "../overlay"
import "desktop.js" as Desktop

DesktopCard {
    id: card

    property real maxHeight: 0
    property int limit: 8

    padding: 0
    contentHeight: Math.min(box.implicitHeight, maxHeight)

    Box {
        id: box

        anchors.fill: parent
        color: "transparent"
        title: "Projects"
        emptyText: "No projects yet"
        rows: Desktop.projectRows(StrataState.projects, StrataState.parts.agents, StrataState.parts.projectTime?.seconds, card.limit)

        delegate: Item {
            id: line

            required property var modelData

            width: box.listWidth
            height: box.rowHeight

            Rectangle {
                x: -Theme.spaceS
                width: parent.width + 2 * Theme.spaceS
                height: parent.height
                radius: Theme.radiusRow
                color: area.containsMouse ? Theme.surfaceHigh : "transparent"
            }

            Rectangle {
                id: swatch

                anchors.verticalCenter: parent.verticalCenter
                width: Theme.trackHeight
                height: Theme.iconSize
                radius: Theme.radiusChip
                color: line.modelData.color === null || line.modelData.color === undefined ? Theme.muted : Theme.projectColor(line.modelData.color)
            }

            Text {
                anchors {
                    left: swatch.right
                    leftMargin: Theme.spaceS
                    right: detail.left
                    rightMargin: Theme.spaceS
                    verticalCenter: parent.verticalCenter
                }
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.foreground
                font: Theme.body
                text: line.modelData.name ?? ""
            }

            Text {
                id: detail

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                color: Theme.text3
                font: Theme.hint
                text: line.modelData.detail
            }

            MouseArea {
                id: area

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: StrataState.call("project.open", {
                    project: String(line.modelData.id)
                })
            }
        }
    }
}
