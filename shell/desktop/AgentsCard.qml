// The desktop's agents (#403): the overlay's Agents box, those waiting for
// you first; a line opens its session. On a project's workspace, only that
// project's. At most `maxHeight` tall: past that, "+N more".
import QtQuick
import ".."
import "../overlay"

DesktopCard {
    id: card

    // A project's id, or null for every project's agents.
    property var projectId: null
    property string projectName: ""
    property real maxHeight: 0
    // How many agents it lists.
    readonly property int count: section.rows.length

    padding: 0
    contentHeight: Math.min(section.implicitHeight, maxHeight)

    AgentsSection {
        id: section

        anchors.fill: parent
        color: "transparent"
        projectId: card.projectId
        title: card.projectId === null ? "Agents" : card.projectName + " · agents"
    }
}
