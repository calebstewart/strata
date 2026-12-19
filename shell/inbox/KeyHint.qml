// One key and what it does, as the inbox's rows show them: `[y] allow`.
// A key that does nothing right now is dimmed.
import QtQuick
import ".."

Row {
    id: hint

    property string key
    property string label
    property bool available: true

    spacing: Theme.spaceXs
    opacity: available ? 1 : 0.45

    Rectangle {
        anchors.verticalCenter: parent.verticalCenter
        width: Math.max(cap.implicitWidth + 2 * Theme.spaceXs, height)
        height: cap.implicitHeight + Theme.spaceXs
        radius: Theme.radiusChip
        color: "transparent"
        border.width: Theme.hairline
        border.color: Theme.subtle

        Text {
            id: cap

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: hint.key
            color: Theme.text2
            font: Theme.hint
        }
    }

    Text {
        anchors.verticalCenter: parent.verticalCenter
        textFormat: Text.PlainText
        text: hint.label
        color: Theme.text3
        font: Theme.hint
    }
}
