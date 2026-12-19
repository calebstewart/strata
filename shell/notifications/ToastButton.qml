// An action button on a toast.
import QtQuick
import ".."

Rectangle {
    id: button

    property string label
    signal clicked

    implicitWidth: text.implicitWidth + 2 * Theme.spaceS
    implicitHeight: text.implicitHeight + 2 * Theme.spaceXs
    color: area.containsMouse ? Theme.surfaceHigh : Theme.background
    border.width: Theme.hairline
    border.color: Theme.surfaceHigh

    Text {
        id: text

        anchors.centerIn: parent
        text: button.label
        textFormat: Text.PlainText
        color: Theme.foreground
        font: Theme.label
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        onClicked: button.clicked()
    }
}
