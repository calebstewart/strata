// An action button on a toast.
import QtQuick
import ".."

Rectangle {
    id: button

    property string label
    signal clicked

    implicitWidth: text.implicitWidth + 16 * Theme.scale
    implicitHeight: text.implicitHeight + 8 * Theme.scale
    color: area.containsMouse ? Theme.surfaceHigh : Theme.background
    border.width: 1
    border.color: Theme.surfaceHigh

    Text {
        id: text

        anchors.centerIn: parent
        text: button.label
        textFormat: Text.PlainText
        color: Theme.foreground
        font.pixelSize: 12 * Theme.scale
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        onClicked: button.clicked()
    }
}
