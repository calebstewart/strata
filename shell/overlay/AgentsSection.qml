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
    spacing: 8 * Theme.scale

    SectionTitle {
        text: "Agents"
    }

    Flow {
        width: parent.width
        spacing: 8 * Theme.scale

        Repeater {
            model: root.agents

            Rectangle {
                required property var modelData

                implicitHeight: row.implicitHeight + 14 * Theme.scale
                implicitWidth: row.implicitWidth + 24 * Theme.scale
                radius: height / 2
                color: Theme.surfaceHigh

                Row {
                    id: row

                    anchors.centerIn: parent
                    spacing: 8 * Theme.scale

                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 8 * Theme.scale
                        height: width
                        radius: width / 2
                        color: root.dotColour(modelData.state)
                    }
                    Text {
                        textFormat: Text.PlainText
                        anchors.verticalCenter: parent.verticalCenter
                        color: Theme.foreground
                        font.pixelSize: 13 * Theme.scale
                        font.family: "monospace"
                        text: modelData.name + " · " + (modelData.detail ?? root.stateText(modelData.state))
                    }
                }
            }
        }
    }
}
