// Agent states, from the `agents` state part (docs/protocol.md). Absent part
// or an empty list: nothing is drawn, not even the heading.
import QtQuick
import ".."

Column {
    id: root

    readonly property var agents: StrataState.parts.agents ?? []

    function dotColour(state) {
        switch (state) {
        case "needs_permission":
        case "waiting_input":
            return Theme.attention;
        case "running":
            return Theme.accent;
        case "done":
            return Theme.ok;
        case "failed":
            return Theme.error;
        default:
            return Theme.muted;
        }
    }

    function stateText(state) {
        return state.replace("_", " ");
    }

    visible: agents.length > 0
    spacing: Theme.spaceS

    SectionTitle {
        text: "Agents"
    }

    Flow {
        width: parent.width
        spacing: Theme.spaceS

        Repeater {
            model: root.agents

            Rectangle {
                required property var modelData

                implicitHeight: row.implicitHeight + Theme.spaceM
                implicitWidth: row.implicitWidth + 2 * Theme.spaceM
                radius: Theme.radiusPill
                color: Theme.surfaceHigh

                Row {
                    id: row

                    anchors.centerIn: parent
                    spacing: Theme.spaceS

                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: width
                        radius: Theme.radiusPill
                        color: root.dotColour(modelData.state)
                    }
                    Text {
                        textFormat: Text.PlainText
                        anchors.verticalCenter: parent.verticalCenter
                        color: Theme.foreground
                        font: Theme.hint
                        text: modelData.name + " · " + (modelData.detail ?? root.stateText(modelData.state))
                    }
                }
            }
        }
    }
}
