// The desktop's projects (#403), on Home: every project, open ones first,
// then the most recently opened, each in its colour with its agents, time
// today and its repository's open issues and pull requests (#407). A click
// opens it.
//
// The counts are asked for (projects.githubCounts) when the card comes
// into the columns, when the projects listed change and every 5 minutes
// while it is there, never while it is dropped for room or the desktop is
// hidden (`paused`; showing asks again); strata-core answers from its
// cache while that is fresh.
import QtQuick
import ".."
import "../overlay"
import "desktop.js" as Desktop

DesktopCard {
    id: card

    property real maxHeight: 0
    property int limit: 8
    // The desktop is hidden.
    property bool paused: false

    // projects.githubCounts' answer: {id: {issues, pulls}}, or null.
    property var counts: null
    readonly property var rows: Desktop.projectRows(StrataState.projects, StrataState.parts.agents, StrataState.parts.projectTime?.seconds, card.limit, card.counts)
    // The ids listed, as a string so that a new projects array with the
    // same rows asks nothing.
    readonly property string countedKey: Desktop.countedIds(rows).join(",")

    function readCounts() {
        const ids = Desktop.countedIds(rows);
        if (ids.length === 0 || !visible || paused)
            return;
        const asked = countedKey;
        StrataState.call("projects.githubCounts", {
            projects: ids
        }, (err, result) => {
            if (!err && asked === countedKey)
                counts = result;
        });
    }

    // Asked once the columns have settled: while the cards load, a first
    // layout may place this one for a moment before it drops for room.
    onCountedKeyChanged: settle.restart()
    // In the columns (its slot is placed), or back in them.
    onVisibleChanged: settle.restart()
    onPausedChanged: if (!paused)
        settle.restart()
    Component.onCompleted: settle.restart()

    Timer {
        id: settle

        interval: Theme.motionGrace
        onTriggered: card.readCounts()
    }

    Timer {
        running: card.visible && !card.paused
        repeat: true
        interval: Desktop.refreshMs
        onTriggered: card.readCounts()
    }

    padding: 0
    contentHeight: Math.min(box.implicitHeight, maxHeight)

    Box {
        id: box

        anchors.fill: parent
        color: "transparent"
        title: "Projects"
        emptyText: "No projects yet"
        rows: card.rows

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
